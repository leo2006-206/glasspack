//! Puts long repeats back into the text.
use super::{Error, Input};

/// `list`: triples of numbers: letters to copy from `text`, length of the repeat, how far back it stands.
pub fn put_back(text: &[u8], list: &[u8], n: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(n);
    let mut text = Input(text);
    let mut list = Input(list);
    while !list.0.is_empty() {
        let (plain, len, back) = (list.varint()?, list.varint()?, list.varint()?);
        if plain > n - out.len() {
            return Err(Error::Damaged);
        }
        out.extend_from_slice(text.take(plain)?);
        if back == 0 || back > out.len() || len > n - out.len() {
            return Err(Error::Damaged);
        }
        // A repeat may overlap itself; each round doubles what can be copied.
        let from = out.len() - back;
        let mut left = len;
        while left > 0 {
            let k = left.min(out.len() - from);
            out.extend_from_within(from..from + k);
            left -= k;
        }
    }
    if text.0.len() != n - out.len() {
        return Err(Error::Damaged);
    }
    out.extend_from_slice(text.0);
    Ok(out)
}
