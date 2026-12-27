//! Reads blocks of packed plain text. The format is described in docs/TEXT-FORMAT.md.
//!
//! No unsafe code, no other crate. Any input gives the original bytes or an [`Error`]: never a panic, never more
//! than the length asked for, and memory within [`memory`].
#![forbid(unsafe_code)]

mod crc;
pub mod model;
mod repeats;
mod runs;
mod unsort;

pub use crc::crc32;
pub use runs::Decoder;

/// Version of the format, the first byte of every block.
pub const VERSION: u8 = 1;
/// The largest block: a place in it must fit in 24 bits.
pub const MAX_BLOCK: usize = (1 << 24) - 2;
/// Second byte of a block.
pub const STORED: u8 = 0;
pub const SORTED: u8 = 1;
/// Sorted, after long repeats were taken out.
pub const REPEATS: u8 = 2;
/// Version, kind, length and checksum of the original.
pub const HEAD: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The block ends too early.
    Short,
    /// A version or kind this reader does not know.
    Unknown,
    /// The block says another length than the caller, or one over [`MAX_BLOCK`].
    Length,
    /// The content contradicts itself.
    Damaged,
    /// Everything could be read, but the checksum differs.
    Checksum,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Error::Short => "text block ends too early",
            Error::Unknown => "text block of an unknown version or kind",
            Error::Length => "text block has another length than expected",
            Error::Damaged => "text block is damaged",
            Error::Checksum => "text block has a wrong checksum",
        })
    }
}
impl std::error::Error for Error {}

/// The most memory `unpack` takes for a block of `len` bytes, the result included.
pub const fn memory(len: usize) -> usize {
    // Sorted text, the table to sort back (4 bytes a letter) and the text; the counters.
    6 * len + (1 << 20)
}

/// Bytes of the lengths and starting points: how far apart the starts are, and how many there are.
pub fn starts(n: usize) -> (usize, usize) {
    let mut step = 1024;
    while n > step * unsort::LANES {
        step *= 2;
    }
    (step, n.div_ceil(step))
}

pub(crate) struct Input<'a>(pub &'a [u8]);
impl<'a> Input<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.0.len() {
            return Err(Error::Short);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    pub fn u32(&mut self) -> Result<usize, Error> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }
    pub fn varint(&mut self) -> Result<usize, Error> {
        let mut x = 0;
        for i in 0..4 {
            let b = self.take(1)?[0] as usize;
            x |= (b & 127) << (7 * i);
            if b < 128 {
                return Ok(x);
            }
        }
        Err(Error::Damaged)
    }
}

/// Unpacks one block whose original is `len` bytes long.
pub fn unpack(src: &[u8], len: usize) -> Result<Vec<u8>, Error> {
    let mut s = Input(src);
    let head = s.take(2)?;
    if head[0] != VERSION {
        return Err(Error::Unknown);
    }
    let kind = head[1];
    let n = s.u32()?;
    if n != len || n > MAX_BLOCK {
        return Err(Error::Length);
    }
    let sum = s.u32()? as u32;
    let out = match kind {
        STORED if s.0.len() == n => s.0.to_vec(),
        STORED => return Err(Error::Length),
        SORTED => sorted(&mut s, n)?,
        REPEATS => {
            let list = s.u32()?;
            let list = s.take(list)?;
            let m = s.u32()?;
            if m > n {
                return Err(Error::Damaged);
            }
            let text = sorted(&mut s, m)?;
            repeats::put_back(&text, list, n)?
        }
        _ => return Err(Error::Unknown),
    };
    if crc32(&out) != sum {
        return Err(Error::Checksum);
    }
    Ok(out)
}

fn sorted(s: &mut Input, n: usize) -> Result<Vec<u8>, Error> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let (step, count) = starts(n);
    let mut from = [0u32; unsort::LANES];
    for f in &mut from[..count] {
        *f = s.u32()? as u32;
        if *f == 0 || *f as usize > n {
            return Err(Error::Damaged);
        }
    }
    let letters = s.take(1)?[0] as usize + 1;
    let list = s.take(letters)?;
    let text = runs::read(s.0, list, n)?;
    Ok(unsort::unsort(&text, &from[..count], step))
}
