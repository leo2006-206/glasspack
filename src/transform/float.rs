//! Decimals that a program printed from 32-bit numbers by way of 64-bit ones: `0.1` became `0.10000000149011612`. The 32 bits say it all.
//! Printing is done here, with whole numbers only, so that it gives the same text everywhere and always.
use crate::util::*;

/// How such numbers look when they are very small, very large or whole: as Python prints them, with an exponent below 1e-4 and from 1e16 on, or as JavaScript does, below 1e-6 and from 1e21 on.
pub const PYTHON: u8 = 0;
pub const SCRIPT: u8 = 1;
/// Shorter decimals are no reason to believe in 32 bits.
pub const LONG: usize = 12;
/// Is this number one? Whole ones are not: many large round numbers fit into 32 bits, too.
pub fn long(t: &[u8]) -> bool { t.len() >= LONG && t.iter().rev().position(|&c| c == b'.').is_some_and(|k| k > 2) }

/// The bits as a number that rises with the value.
pub fn rank(f: f32) -> i64 { let b = f.to_bits() as i64; if b >> 31 == 1 { -(b & 0x7fff_ffff) } else { b } }
pub fn from_rank(x: i64) -> f32 { let b = (x.unsigned_abs() as u32) & 0x7fff_ffff; f32::from_bits(if x < 0 { b | 1 << 31 } else { b }) }
/// The fewest decimals that name this number among the 32-bit ones, and the number with its point moved so far.
pub fn short(f: f32) -> Option<(i64, u8)> {
    for d in 0..=MOST { let n = (f as f64 * TEN[d as usize]).round(); if n.abs() > WHOLE { return None } if from_short(n as i64, d).to_bits() == f.to_bits() { return Some((n as i64, d)) } } None
}
pub fn from_short(n: i64, decimals: u8) -> f32 { (n as f64 / TEN[decimals.min(MOST) as usize]) as f32 }
pub const MOST: u8 = 18;
/// Whole numbers up to this are exact as 64-bit numbers with a point.
pub const WHOLE: f64 = 9007199254740992.;
const TEN: [f64; 19] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];
const TENS: [u128; 32] = { let mut t = [1u128; 32]; let mut i = 1; while i < 32 { t[i] = t[i - 1] * 10; i += 1 } t };

/// What a mantissa is multiplied with to have 17 digits before the point: a whole number and a fraction in 64 bits. `near`: half the distance to the next 64-bit number, for a mantissa of 1, in 2^-60 of the last digit.
#[derive(Clone, Copy)]
struct Power { whole: u64, part: u64, near: u64, point: i32 }
/// For each exponent of 32 bits two of them, and the mantissa from which on the second one is right. Those that `slow` has to do have none.
static POWERS: [([Power; 2], u32); 256] = {
    let (mut t, mut b) = ([([Power { whole: 0, part: 0, near: 0, point: 0 }; 2], 0); 256], 24);
    while b < 150 {
        let shift = 150 - b as u32; let mut k = 30; while (TENS[k] << 23) >> shift >= TENS[17] { k -= 1 }
        if (TENS[k] << 23) >> shift >= TENS[16] {
            let (mut low, mut high) = (1u32 << 23, 1u32 << 24); while low < high { let m = (low + high) / 2; if (m as u128 * TENS[k]) >> shift >= TENS[17] { high = m } else { low = m + 1 } } t[b].1 = low;
            let mut i = 0; while i < 2 { let ten = TENS[k - i]; let rest = ten & ((1 << shift) - 1); t[b].0[i] = Power { whole: (ten >> shift) as u64, part: (if shift > 64 { rest >> (shift - 64) } else { rest << (64 - shift) }) as u64, near: (if shift > 30 { ten >> (shift - 30) } else { ten << (30 - shift) }) as u64, point: 17 - (k - i) as i32 }; i += 1 }
        } b += 1;
    } t
};
/// The shortest digits that name `f` among the 64-bit numbers, 17 with the zeros at the end, and the place of the point: 0.d1d2d3... x 10^this. `f` is above 0 and finite.
#[inline] fn digits(f: f32) -> (u64, i32) {
    let b = f.to_bits(); let m = (b & 0x7f_ffff | 1 << 23) as u64; let (two, least) = &POWERS[(b >> 23) as usize & 255]; let p = &two[(m as u32 >= *least) as usize]; if p.whole == 0 { return slow(f) }
    let low = m as u128 * p.part as u128; let (q, rest) = (m * p.whole + (low >> 64) as u64, low as u64); // 17 digits, and what is after them; it lacks less than `LOST`
    // is the number so many higher or lower, one that ends with a zero, or two, near enough? A power of two has a neighbour below that is only half as far
    const LOST: u64 = 1 << 21; let (rest, half) = (rest >> 4, rest); let near = [p.near >> (m == 1 << 23) as u32, p.near]; let mut unsure = half.abs_diff(1 << 63) <= LOST << 4; let mut to = |r: i64, ten: i64| { let above = r * 2 >= ten; let up = if above { ten - r } else { -r }; let far = (up.unsigned_abs() << 60).wrapping_add(if above { rest.wrapping_neg() } else { rest }); let near = near[above as usize]; let less = up.abs() <= 12; unsure |= less & (far.abs_diff(near) <= LOST); (up, less & (far <= near)) };
    let r = (q % 100) as i64; let (one, two) = (to(r % 10, 10), to(r, 100)); if unsure || m == 1 << 23 && !one.1 { return slow(f) }
    let up = if one.1 { one.0 } else { (half >> 63) as i64 }; let up = if two.1 { two.0 } else { up }; (q.wrapping_add_signed(up), p.point)
}
/// The same for numbers that are too large or too small for that.
#[cold] #[inline(never)] fn slow(f: f32) -> (u64, i32) {
    let b = f.to_bits(); let e = b >> 23 & 255; if (150..180).contains(&e) { let n = ((b & 0x7f_ffff | 1 << 23) as u64) << (e - 150); let l = n.ilog10() + 1; return (n * 10u64.pow(17 - l), l as i32) } // whole, and exact
    let s = format!("{:e}", f as f64); let (d, e) = s.split_once('e').unwrap(); let n: String = d.chars().filter(|c| *c != '.').collect(); (n.parse::<u64>().unwrap() * 10u64.pow(17 - n.len() as u32), e.parse::<i32>().unwrap() + 1)
}
/// Eight digits as bytes, the first one lowest.
#[inline] fn eight(x: u64) -> u64 {
    let v = x / 10_000 | x % 10_000 << 32; let a = v * 10_486 >> 20 & 0x7f_0000_007f; let v = a | (v - a * 100) << 16; let a = v * 103 >> 10 & 0xf_000f_000f_000f; a | (v - a * 10) << 8
}
/// No number has a text as long, and the room `print` needs to write it.
pub const LONGEST: usize = 32;
pub const ROOM: usize = 48;
/// Writes `f` into `o`, which is full of zeros (the digit), as a 64-bit number in this style; returns the length. What stands after it has no meaning.
#[inline] pub fn print(f: f32, style: u8, o: &mut [u8; ROOM]) -> usize {
    if !f.is_finite() || f == 0. { let t: &[u8] = if f.is_nan() { b"nan" } else if f == f32::INFINITY { b"inf" } else if f < 0. { b"-inf" } else if style != PYTHON { b"0" } else if f.is_sign_negative() { b"-0.0" } else { b"0.0" }; o[..t.len()].copy_from_slice(t); return t.len() }
    let n = f.is_sign_negative() as usize; o[0] = if n > 0 { b'-' } else { b'0' }; let (d, point) = digits(f.abs());
    // the first of 17 digits, the other 16 as bytes, and how many there are without the zeros at the end
    let (first, d) = (b'0' + (d / 10u64.pow(16)) as u8, d % 10u64.pow(16)); let rest = eight(d / 100_000_000) as u128 | (eight(d % 100_000_000) as u128) << 64; let l = 17 - rest.leading_zeros() as usize / 8; let rest = rest | u128::MAX / 255 * b'0' as u128;
    let (low, high) = if style == PYTHON { (-3, 16) } else { (-5, 21) };
    if point < low || point > high {
        o[n] = first; let mut n = n + 1; if l > 1 { o[n] = b'.'; o[n + 1..n + 17].copy_from_slice(&rest.to_le_bytes()); n += l }
        o[n] = b'e'; o[n + 1] = if point < 1 { b'-' } else { b'+' }; n += 2; let e = (point - 1).unsigned_abs() as u8; if e >= 10 || style == PYTHON { o[n] = b'0' + e / 10; n += 1 } o[n] = b'0' + e % 10; return n + 1
    }
    if point <= 0 { o[n + 1] = b'.'; let n = n + 2 + -point as usize; o[n] = first; o[n + 1..n + 17].copy_from_slice(&rest.to_le_bytes()); return n + l }
    let p = point as usize; o[n] = first; if l <= p { o[n + 1..n + 17].copy_from_slice(&rest.to_le_bytes()); if style != PYTHON { return n + p } o[n + p] = b'.'; o[n + p + 1] = b'0'; return n + p + 2 }
    // the point goes between them: what is after it moves on by one
    let k = 8 * (p as u32 - 1); let under = (1u128 << k) - 1; let t = rest & under | (b'.' as u128) << k | (rest & !under) << 8; o[n + 1..n + 17].copy_from_slice(&t.to_le_bytes()); o[n + 17] = (rest >> 120) as u8; n + l + 1
}
/// The 32-bit number that prints as this text, and in which style.
pub fn read(t: &[u8]) -> Option<(f32, u8)> {
    if t.len() >= LONGEST || !t.last()?.is_ascii_digit() || !matches!(t[0], b'0'..=b'9' | b'-') { return None }
    let x: f64 = std::str::from_utf8(t).ok()?.parse().ok()?; let f = x as f32; if f as f64 != x || !f.is_finite() { return None }
    let mut o = [b'0'; ROOM]; (0..2).find(|&s| { let n = print(f, s, &mut o); &o[..n] == t }).map(|s| (f, s))
}
/// The same for a text that `read` has accepted.
pub fn known(t: &[u8]) -> f32 { std::str::from_utf8(t).unwrap().parse::<f64>().expect("a number was found here") as f32 }
/// How a column of such numbers is written. `decimals`: the numbers are the short decimals with so many places; None, written as 255: they are `rank`s.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Look { pub style: u8, pub decimals: Option<u8> }
impl Look {
    pub fn number(&self, x: i64) -> f32 { match self.decimals { Some(d) => from_short(x, d), None => from_rank(x) } }
    pub fn write(&self, o: &mut Vec<u8>) { o.push(self.style); o.push(self.decimals.map_or(255, |d| d)) }
    pub fn read(c: &mut Cur) -> Result<Look> { let (style, d) = (c.u8()?, c.u8()?); if style > SCRIPT || d > MOST && d != 255 { return Err(corrupt("bad number format")) } Ok(Look { style, decimals: (d != 255).then_some(d) }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(f: f32, s: u8) -> String { let mut o = [b'0'; ROOM]; let n = print(f, s, &mut o); String::from_utf8(o[..n].to_vec()).unwrap() }
    #[test] fn looks() {
        for (f, p, j) in [(0.1f32, "0.10000000149011612", "0.10000000149011612"), (25., "25.0", "25"), (0., "0.0", "0"), (-0., "-0.0", "0"), (1e-7, "1.0000000116860974e-07", "1.0000000116860974e-7"), (1.5e-5, "1.4999999621068127e-05", "0.000014999999621068127"),
            (1e10, "10000000000.0", "10000000000"), (1e22, "9.999999778196308e+21", "9.999999778196308e+21"), (1e17, "9.999999843067494e+16", "99999998430674940"), (-84.0195, "-84.01950073242188", "-84.01950073242188"), (0.0001, "9.999999747378752e-05", "0.00009999999747378752"), (0.5, "0.5", "0.5"), (f32::NAN, "nan", "nan"), (f32::MIN_POSITIVE, "1.1754943508222875e-38", "1.1754943508222875e-38")] {
            assert_eq!(text(f, PYTHON), p); assert_eq!(text(f, SCRIPT), j); if f.is_finite() && f.to_bits() != 1 << 31 { assert_eq!(read(p.as_bytes()).unwrap().0.to_bits(), f.to_bits()) }
        }
        for x in ["0.1", "1e-7", "", "-", "1.", ".5", "nan", "inf", "+1.5", "0x1p3", "1e400", "00.5", "0.50"] { assert!(read(x.as_bytes()).is_none(), "{x}") }
    }
    /// The same digits as the standard library, over all sizes; and back.
    #[test] fn as_the_library() {
        let mut r = 7u64;
        for i in 0..400_000u32 {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); let f = if i % 4 == 0 { f32::from_bits((r >> 32) as u32) } else { ((r >> 40) as f32) / 10f32.powi((i % 23) as i32) }.abs(); if !f.is_finite() || f == 0. { continue }
            assert_eq!(digits(f), slow(f), "{f:e}");
            let t = format!("{:e}", f as f64); let (d, e) = t.split_once('e').unwrap(); let (n, p) = slow(f); assert_eq!((n.to_string().trim_end_matches('0'), p), (&d.replace('.', "")[..], e.parse::<i32>().unwrap() + 1));
            assert_eq!(from_rank(rank(f)), f); assert_eq!(from_rank(rank(-f)), -f); if let Some((n, d)) = short(f) { assert_eq!(from_short(n, d), f) }
        }
        for b in 0..255u32 { for m in [0, 1, 0x40_0000, 0x7f_ffff] { let f = f32::from_bits(b << 23 | m); if f != 0. { assert_eq!(digits(f), slow(f), "{f:e}") } } } // powers of two have a nearer neighbour below
    }
}
