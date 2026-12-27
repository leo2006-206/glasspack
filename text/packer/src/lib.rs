//! Packs plain text into blocks that `text-reader` reads. Same input, same bytes, on every computer.
mod encoder;
mod repeats;
mod sort;

pub use encoder::Encoder;
pub use text_reader as reader;
use text_reader::{crc32, model::{Bits, Model}, HEAD, MAX_BLOCK, REPEATS, SORTED, STORED, VERSION};

/// The most memory `pack` takes for a block of `len` bytes, the result included.
pub const fn memory(len: usize) -> usize {
    // The runs (8 bytes each, at worst one a letter), the text without its repeats, the result; the counters and what libsais takes.
    // Sorting before that needs less: the text, the sorted text and 4 bytes a letter.
    10 * len + (3 << 20)
}

/// Packs one block. `None` if it is longer than [`MAX_BLOCK`].
pub fn pack(src: &[u8]) -> Option<Vec<u8>> {
    if src.len() > MAX_BLOCK {
        return None;
    }
    let mut out = Vec::with_capacity(src.len() + src.len() / 32 + 4096); // at once: growing would need the old and the new one together
    out.push(VERSION);
    out.push(STORED);
    out.extend_from_slice(&(src.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32(src).to_le_bytes());
    if src.len() >= 16 {
        match repeats::take_out(src) {
            Some((text, list)) => {
                out[1] = REPEATS;
                out.extend_from_slice(&(list.len() as u32).to_le_bytes());
                out.extend_from_slice(&list);
                out.extend_from_slice(&(text.len() as u32).to_le_bytes());
                sorted(&text, &mut out);
            }
            None => {
                out[1] = SORTED;
                sorted(src, &mut out);
            }
        }
    }
    if out[1] == STORED || out.len() >= HEAD + src.len() {
        out.truncate(HEAD);
        out[1] = STORED;
        out.extend_from_slice(src);
    }
    Some(out)
}

fn sorted(text: &[u8], out: &mut Vec<u8>) {
    if text.is_empty() {
        return;
    }
    let (sorted, from) = sort::sort(text);
    for f in from {
        out.extend_from_slice(&f.to_le_bytes());
    }
    let runs = Runs::new(&sorted);
    drop(sorted);
    out.push((runs.list.len() - 1) as u8);
    out.extend_from_slice(&runs.list);
    let mut e = Encoder::new(out);
    runs.code(&mut Model::new(runs.list.len()), &mut e);
    e.finish();
}

/// The sorted text as runs: how long each is, and at which place its letter goes back into the list of letters.
pub struct Runs {
    /// Letter, rank, length; the last run first.
    runs: Vec<(u8, u8, u32)>,
    pub list: Vec<u8>,
}
impl Runs {
    pub fn new(sorted: &[u8]) -> Runs {
        // From the end to the start the list always holds the letters in the order of their next use.
        let mut list: Vec<u8> = Vec::with_capacity(256);
        let mut runs = Vec::with_capacity(sorted.len() / 2 + 1);
        let mut i = sorted.len();
        while i > 0 {
            let c = sorted[i - 1];
            let end = i;
            i -= 1;
            while i > 0 && sorted[i - 1] == c {
                i -= 1;
            }
            let r = match list.iter().position(|&x| x == c) {
                Some(r) => {
                    list.copy_within(0..r, 1);
                    list[0] = c;
                    r
                }
                None => {
                    list.insert(0, c);
                    list.len() - 1
                }
            };
            runs.push((c, r.max(1) as u8, (end - i) as u32));
        }
        Runs { runs, list }
    }
    pub fn code<B: Bits>(&self, m: &mut Model, b: &mut B) {
        for &(c, rank, run) in self.runs.iter().rev() {
            m.rank(b, c, rank as u32);
            m.run(b, c, rank as u32, run);
        }
    }
}
