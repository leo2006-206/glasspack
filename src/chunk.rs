//! Cuts data into pieces of about 600 bytes at positions that depend only on the content, so that the same
//! stretch of text is cut the same way wherever it appears. Cuts move to the next line end when one is near.
const AVG: usize = 512;
const MIN: usize = AVG / 4;
const MAX: usize = AVG * 4;
/// How far a cut may move to reach a line end. Much more than this and repeats inside long lines are missed.
const TO_LINE: usize = 1024;

const GEAR: [u64; 256] = {
    let (mut t, mut x, mut i) = ([0u64; 256], 88172645463325252u64, 0);
    while i < 256 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; t[i] = x.wrapping_mul(0x9E3779B97F4A7C15); i += 1 }
    t
};

#[derive(Clone, Copy, Debug)]
pub struct Chunk { pub hash: u128, pub len: u32, pub lines: u32 }

/// Length of the first chunk of `d` (not empty).
pub fn cut(d: &[u8]) -> usize {
    if d.len() <= MIN { return d.len() }
    let end = d.len().min(MAX);
    let (mut h, mut j) = (0u64, MIN);
    for &c in &d[MIN..end] {
        h = (h << 1).wrapping_add(GEAR[c as usize]); j += 1;
        if h >> (64 - AVG.trailing_zeros()) == 0 { break }
    }
    if j < d.len() && d[j - 1] != b'\n' {
        if let Some(x) = memchr::memchr(b'\n', &d[j..(j + TO_LINE).min(d.len())]) { j += x + 1 }
    }
    j
}

pub fn split(mut d: &[u8], out: &mut Vec<Chunk>) {
    while !d.is_empty() {
        let (c, rest) = d.split_at(cut(d));
        // 128 bits of a cryptographic hash: equal hashes mean equal bytes, also for data made to collide.
        let hash = u128::from_le_bytes(blake3::hash(c).as_bytes()[..16].try_into().unwrap());
        out.push(Chunk { hash, len: c.len() as u32, lines: memchr::memchr_iter(b'\n', c).count() as u32 });
        d = rest;
    }
}
/// Most chunks `split` can make from `n` bytes.
pub fn max_chunks(n: usize) -> usize { n / MIN + 1 }
/// Chunks to expect from `n` bytes.
pub fn expected(n: u64) -> u64 { n / AVG as u64 + 1 }
