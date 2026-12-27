//! The model: how the runs of a sorted block become yes/no questions, and the chance of each answer.
//!
//! One piece of code for both directions. A [`Bits`] either writes the answer it is handed or reads it and
//! returns it, so packer and reader cannot differ. Whole numbers only.
//!
//! The three ideas (code a run when its letter is already known; ask yes/no questions; average a chance per
//! letter, one per recent history and a common one) are those of libbsc's QLFC coder by Ilya Grebnov. The code,
//! the contexts and the rates are our own.

pub trait Bits {
    /// `p`: chance of the answer 1, in 1/65536. `want` is the answer when writing; a reader ignores it.
    fn bit(&mut self, p: u32, want: u32) -> u32;
}

/// How one kind of question learns: rate and weight for history, letter, common.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    pub rate: [i32; 3],
    pub weight: [i32; 3],
}
pub const KINDS: usize = 6;
const fn k(rate: [i32; 3], weight: [i32; 3]) -> Kind {
    Kind { rate, weight }
}
/// Rank: first question, size, detail. Run: first question, size, detail. Rates in 1/65536, weights in 1/32.
pub const SETTINGS: [Kind; KINDS] = [
    k([1706, 4666, 20328], [13, 17, 2]),
    k([1023, 4840, 20325], [5, 22, 5]),
    k([602, 2417, 9995], [8, 17, 7]),
    k([1552, 3960, 10909], [14, 17, 1]),
    k([2384, 5783, 12533], [11, 15, 6]),
    k([426, 3196, 2437], [16, 8, 8]),
];
/// A chance never gets closer to 0 or 1 than this.
const EDGE: i32 = 24;

const RANK_STATES: usize = 2048;
const RUN_STATES: usize = 1024;

/// All counters, about 600 kB, the same for every block size.
pub struct Model {
    rank1_s: Box<[u16; RANK_STATES]>,
    rank1_c: Box<[u16; 256]>,
    rank1_a: u16,
    rank_e_s: Box<[[u16; 8]; RANK_STATES]>,
    rank_e_c: Box<[[u16; 8]; 256]>,
    rank_e_a: [u16; 8],
    rank_m_s: Box<[[u16; 256]; 64]>,
    rank_m_c: Box<[[u16; 256]; 256]>,
    rank_m_a: Box<[u16; 256]>,
    run1_s: Box<[u16; RUN_STATES]>,
    run1_c: Box<[u16; 256]>,
    run1_a: u16,
    run_e_s: Box<[[u16; 32]; RUN_STATES]>,
    run_e_c: Box<[[u16; 32]; 256]>,
    run_e_a: [u16; 32],
    run_m_s: Box<[[u16; 1024]; 16]>,
    run_m_c: Box<[[u16; 1024]; 256]>,
    run_m_a: Box<[u16; 1024]>,
    rank_hist: [u8; 256],
    run_hist: [u8; 256],
    ranks: u32,
    runs: u32,
    /// Highest size of a rank, from the number of letters.
    top: u32,
}

const HALF: u16 = 1 << 15;

#[inline(always)]
fn ask<B: Bits>(b: &mut B, k: &Kind, s: &mut u16, c: &mut u16, a: &mut u16, want: u32) -> u32 {
    let (x, y, z) = (*s as i32, *c as i32, *a as i32);
    let p = (x * k.weight[0] + y * k.weight[1] + z * k.weight[2]) >> 5;
    let bit = b.bit(p as u32, want);
    let goal = if bit != 0 { 65536 - EDGE } else { EDGE };
    *s = (x + (((goal - x) * k.rate[0]) >> 16)) as u16;
    *c = (y + (((goal - y) * k.rate[1]) >> 16)) as u16;
    *a = (z + (((goal - z) * k.rate[2]) >> 16)) as u16;
    bit
}

#[inline(always)]
fn log2(x: u32) -> u32 {
    31 - (x | 1).leading_zeros()
}

impl Model {
    pub fn new(letters: usize) -> Model {
        fn b<const N: usize>() -> Box<[u16; N]> {
            Box::new([HALF; N])
        }
        fn bb<const M: usize, const N: usize>() -> Box<[[u16; M]; N]> {
            match vec![[HALF; M]; N].into_boxed_slice().try_into() {
                Ok(x) => x,
                Err(_) => unreachable!("the length is N"),
            }
        }
        Model {
            rank1_s: b(), rank1_c: b(), rank1_a: HALF,
            rank_e_s: bb(), rank_e_c: bb(), rank_e_a: [HALF; 8],
            rank_m_s: bb(), rank_m_c: bb(), rank_m_a: b(),
            run1_s: b(), run1_c: b(), run1_a: HALF,
            run_e_s: bb(), run_e_c: bb(), run_e_a: [HALF; 32],
            run_m_s: bb(), run_m_c: bb(), run_m_a: b(),
            rank_hist: [0; 256], run_hist: [0; 256],
            ranks: 0, runs: 0,
            top: log2(letters.max(2) as u32 - 1),
        }
    }

    #[inline(always)]
    fn kind(&self, i: usize) -> Kind {
        SETTINGS[i]
    }

    /// The rank of letter `c`: where it goes back into the list, 1 to 255.
    #[inline(always)]
    pub fn rank<B: Bits>(&mut self, b: &mut B, c: u8, want: u32) -> u32 {
        let c = c as usize;
        let hist = (self.rank_hist[c] & 7) as usize;
        let state = (hist | ((self.ranks as usize & 63) << 3) | ((self.runs as usize & 3) << 9)) & (RANK_STATES - 1);
        let k = self.kind(0);
        let rank;
        if ask(b, &k, &mut self.rank1_s[state], &mut self.rank1_c[c], &mut self.rank1_a, (want != 1) as u32) == 0 {
            self.rank_hist[c] = 0;
            rank = 1;
        } else {
            let k = self.kind(1);
            let size = log2(want);
            let mut e = 1;
            let (es, ec) = (&mut self.rank_e_s[state], &mut self.rank_e_c[c]);
            while e < self.top {
                let i = (e & 7) as usize;
                if ask(b, &k, &mut es[i], &mut ec[i], &mut self.rank_e_a[i], (size > e) as u32) == 0 {
                    break;
                }
                e += 1;
            }
            self.rank_hist[c] = e as u8;
            let k = self.kind(2);
            let (ms, mc) = (&mut self.rank_m_s[hist | ((self.ranks as usize & 7) << 3)], &mut self.rank_m_c[c]);
            // The questions form a tree; node r of size e is number 2^e + r - 1.
            let mut r = 1u32;
            for i in (0..e).rev() {
                let n = (((1 << e) + r - 1) & 255) as usize;
                r += r + ask(b, &k, &mut ms[n], &mut mc[n], &mut self.rank_m_a[n], (want >> i) & 1);
            }
            rank = r;
        }
        self.ranks = (self.ranks << 2) | (rank - 1).min(3);
        rank
    }

    /// How often letter `c` stands here in a row, at least 1.
    #[inline(always)]
    pub fn run<B: Bits>(&mut self, b: &mut B, c: u8, rank: u32, want: u32) -> u32 {
        let c = c as usize;
        let hist = self.run_hist[c] as usize & 7;
        let state = (hist | (((rank - 1).min(7) as usize) << 3) | ((self.runs as usize & 15) << 6)) & (RUN_STATES - 1);
        let k = self.kind(3);
        if ask(b, &k, &mut self.run1_s[state], &mut self.run1_c[c], &mut self.run1_a, (want != 1) as u32) == 0 {
            self.run_hist[c] = (self.run_hist[c] + 2) >> 2;
            self.runs = (self.runs << 1) | 1;
            return 1;
        }
        let k = self.kind(4);
        let size = log2(want);
        let mut e = 1;
        let (es, ec) = (&mut self.run_e_s[state], &mut self.run_e_c[c]);
        while e < 24 {
            let i = (e & 31) as usize;
            if ask(b, &k, &mut es[i], &mut ec[i], &mut self.run_e_a[i], (size > e) as u32) == 0 {
                break;
            }
            e += 1;
        }
        self.run_hist[c] = ((self.run_hist[c] as u32 + 3 * e + 3) >> 2) as u8;
        let k = self.kind(5);
        let (ms, mc) = (&mut self.run_m_s[hist], &mut self.run_m_c[c]);
        let mut r = 1u32;
        for i in (0..e).rev() {
            // A full tree for the first five questions, then one node for each place.
            let done = e - 1 - i;
            let n = if done < 5 { r } else { 32 + i };
            let n = ((e.min(15) << 6) | (n & 63)) as usize & 1023;
            r += r + ask(b, &k, &mut ms[n], &mut mc[n], &mut self.run_m_a[n], (want >> i) & 1);
        }
        self.runs = (self.runs << 1) | (r < 3) as u32;
        r
    }
}
