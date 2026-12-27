//! The text coder of `--small`: block sorting, written by us (format in `docs/TEXT-FORMAT.md`). Nobody else in glasspack knows which coder it is:
//! another one takes the place of this folder, with a new number.
//! `read` has no unsafe code and needs no library; `pack` calls libsais.
use crate::util::*;

pub mod pack;
pub mod read;

/// Its number before a stream (`backend.rs`).
pub const ID: u8 = 3;
/// Longer streams are left to the other compressors.
pub const MAX: usize = read::MAX_BLOCK;

/// Appends `src`, at most `MAX` bytes, packed.
pub fn pack(src: &[u8], dst: &mut Vec<u8>) -> Result<()> {
    dst.extend_from_slice(&pack::pack(src).ok_or_else(|| Error::new("backend", "too long for the text coder"))?); Ok(())
}
/// Appends the `raw_len` bytes. A version or kind of block that is not known is damage too: a new one would get a new number. The reader takes no more memory than `memory` says, whatever `src` is.
pub fn unpack(src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> {
    dst.extend_from_slice(&read::unpack(src, raw_len).map_err(|e| corrupt(&e.to_string()))?); Ok(())
}
/// Upper bounds for streams of up to `n` bytes: to pack, to read.
pub const fn memory(n: usize) -> (usize, usize) { let n = if n < MAX { n } else { MAX }; (pack::memory(n), read::memory(n)) }
