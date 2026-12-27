//! From packed bits back to the sorted text.
use crate::model::{Bits, Model};
use crate::Error;

/// Reads yes/no answers: a range coder with 64 bits, filled up 32 bits at a time.
pub struct Decoder<'a> {
    src: &'a [u8],
    code: u64,
    range: u64,
    /// Four-byte pieces read past the end.
    missing: u32,
}

impl<'a> Decoder<'a> {
    pub fn new(src: &'a [u8]) -> Decoder<'a> {
        let mut d = Decoder { src, code: 0, range: u64::MAX, missing: 0 };
        d.code = d.next() << 32;
        d.code |= d.next();
        d
    }
    #[inline(always)]
    fn next(&mut self) -> u64 {
        if let Some((a, b)) = self.src.split_first_chunk::<4>() {
            self.src = b;
            u32::from_be_bytes(*a) as u64
        } else {
            self.tail()
        }
    }
    #[cold]
    fn tail(&mut self) -> u64 {
        let mut x = [0; 4];
        x[..self.src.len()].copy_from_slice(self.src);
        self.src = &[];
        self.missing = self.missing.saturating_add(1);
        u32::from_be_bytes(x) as u64
    }
}

impl Bits for Decoder<'_> {
    #[inline(always)]
    fn bit(&mut self, p: u32, _: u32) -> u32 {
        if self.range < 1 << 32 {
            self.range <<= 32;
            self.code = (self.code << 32) | self.next();
        }
        let one = (self.range >> 16) * p as u64;
        if self.code < one {
            self.range = one;
            1
        } else {
            self.code -= one;
            self.range -= one;
            0
        }
    }
}

/// `list`: the letters in the order in which they first appear. Gives exactly `n` bytes.
pub fn read(src: &[u8], list: &[u8], n: usize) -> Result<Vec<u8>, Error> {
    let mut table = [0u8; 256];
    table[..list.len()].copy_from_slice(list);
    let mut d = Decoder::new(src);
    let mut m = Model::new(list.len());
    let mut out = vec![0u8; n];
    let mut i = 0;
    while i < n {
        let c = table[0];
        let rank = m.rank(&mut d, c, 1);
        let run = m.run(&mut d, c, rank, 1) as usize;
        back(&mut table, rank as usize & 255);
        if run <= 16 && n - i >= 16 {
            if let Some(o) = out[i..].first_chunk_mut::<16>() {
                *o = [c; 16];
            }
        } else if run <= n - i {
            out[i..i + run].fill(c);
        } else {
            return Err(Error::Damaged);
        }
        i += run;
        if d.missing > 0 {
            return Err(Error::Short);
        }
    }
    if !d.src.is_empty() {
        return Err(Error::Damaged);
    }
    Ok(out)
}

/// Moves the first letter to place `r`; those before it move up by one.
#[inline(always)]
fn back(t: &mut [u8; 256], r: usize) {
    if r < 8 {
        let Some(front) = t.first_chunk_mut::<8>() else { return };
        let x = u64::from_le_bytes(*front);
        let below = (1u64 << (8 * r)) - 1;
        let above = !below << 7 << 1;
        let y = ((x >> 8) & below) | ((x & 255) << (8 * r)) | (x & above);
        *front = y.to_le_bytes();
    } else {
        let c = t[0];
        t.copy_within(1..=r, 0);
        t[r] = c;
    }
}
