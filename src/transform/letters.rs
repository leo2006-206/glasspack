//! Step 7, "letters": in JSON, `\u0439` becomes the letter itself. It stands in front of another step, or alone. Only letters are turned back, so whatever would not
//! come back the same stays as it is: codes below U+0080, half a pair, hex digits in the other case. What was no code, a raw letter or a byte that is
//! no UTF-8, has `RAW` in front. So any line can be turned back alone.
use super::Input;

pub const ID: u8 = 7;
pub const RAW: u8 = 2;
/// The text has to become shorter by one part in this many: printing the codes again makes reading a tenth slower.
const WORTH: usize = 10;

/// How many of these eight bytes are plain text: neither above U+007F nor `RAW`; nor `\`, if asked for.
#[inline(always)] fn plain(b: [u8; 8], slash: bool) -> usize {
    const ONE: u64 = u64::MAX / 255; let zero = |x: u64| x.wrapping_sub(ONE) & !x; let x = u64::from_le_bytes(b);
    ((x | zero(x ^ ONE * RAW as u64) | if slash { zero(x ^ ONE * b'\\' as u64) } else { 0 }) & ONE * 128).trailing_zeros() as usize / 8
}
/// The next byte that is not.
#[inline] fn next(t: &[u8], mut i: usize, slash: bool) -> usize {
    while let Some(b) = t.get(i..i + 8) { let k = plain(b.try_into().unwrap(), slash); if k < 8 { return i + k } i += 8 }
    while i < t.len() && t[i] < 128 && t[i] != RAW && !(slash && t[i] == b'\\') { i += 1 } i
}
/// The character above U+007F that begins here, and its length.
#[inline(always)] fn letter(t: &[u8]) -> Option<(u32, usize)> {
    if let [a @ 0xc2..=0xdf, b @ 0x80..=0xbf, ..] = *t { return Some(((a as u32 & 31) << 6 | b as u32 & 63, 2)) }
    long(t)
}
fn long(t: &[u8]) -> Option<(u32, usize)> {
    let n = match t.first()? { 0xe0..=0xef => 3, 0xf0..=0xf4 => 4, _ => return None }; Some((std::str::from_utf8(t.get(..n)?).ok()?.chars().next()? as u32, n))
}
/// The code `\u....` that begins here, with digits in this case.
fn code(t: &[u8], upper: bool) -> Option<u32> {
    let t = t.get(..6)?; if t[..2] != *b"\\u" { return None }
    t[2..].iter().try_fold(0, |a, &c| Some(a << 4 | match c { b'0'..=b'9' => c - b'0', b'a'..=b'f' if !upper => c - b'a' + 10, b'A'..=b'F' if upper => c - b'A' + 10, _ => return None } as u32))
}

/// `x` with letters, `upper`, and its breaks and starts; None if there are too few codes.
pub fn read(x: &Input) -> Option<(Vec<u8>, bool, [Vec<u32>; 2])> {
    let d = x.data; let (mut n, mut up) = (0, 0); for i in memchr::memmem::find_iter(d, b"\\u") { n += 1; up += d[i..d.len().min(i + 6)].iter().any(|c| c.is_ascii_uppercase()) as usize }
    if n * 4 * WORTH < d.len() || n < 16 || memchr::memchr(RAW, d).is_some() { return None }
    let (upper, mut o, mut i) = (up * 2 > n, Vec::with_capacity(d.len() + d.len() / 64), 0); let (from, mut to, mut at) = ([x.breaks, x.starts], [vec![], vec![]], [0; 2]);
    while i < d.len() {
        let j = next(d, i, true); let (mut e, mut l) = (j, None); // plain text up to `j`, then `e - j` bytes that are the letter `l`, or stay as they are
        if j < d.len() && d[j] == b'\\' {
            e = d.len().min(j + 2); while e > j + 1 && d[e - 1] >= 128 { e -= 1 }
            if let Some(c) = code(&d[j..], upper).filter(|&c| c >= 128) {
                let pair = code(&d[(j + 6).min(d.len())..], upper).filter(|b| c >> 10 == 54 && b >> 10 == 55).map(|b| 0x10000 + ((c & 1023) << 10 | b & 1023)); let end = j + if pair.is_some() { 12 } else { 6 };
                if (0..2).all(|k| from[k][at[k]..].iter().find(|&&p| p as usize > j).is_none_or(|&p| p as usize >= end)) { if let Some(c) = char::from_u32(pair.unwrap_or(c)) { (e, l) = (end, Some(c)) } }
            }
        }
        let raw = j < d.len() && d[j] >= 128; if raw { e = j + letter(&d[j..]).map_or(1, |c| c.1) }
        // a break in a raw letter stays where it is; none lies in a code
        for k in 0..2 { while let Some(&p) = from[k].get(at[k]).filter(|&&p| p as usize <= e) { at[k] += 1; let p = p as usize; to[k].push((o.len() + if p == e && l.is_some() { j - i + l.unwrap().len_utf8() } else { p - i + (raw && p > j) as usize }) as u32) } }
        o.extend_from_slice(&d[i..j]); if let Some(c) = l { o.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()) } else { if raw { o.push(RAW) } o.extend_from_slice(&d[j..e]) } i = e;
        if o.len() > d.len() + d.len() / 64 { return None }
    }
    (o.len() + d.len() / WORTH <= d.len()).then_some((o, upper, to))
}

/// Two hex digits for each byte.
const fn digits(ten: u8) -> [u16; 256] { let (mut t, mut i) = ([0; 256], 0); while i < 256 { let (a, b) = (i as u8 >> 4, i as u8 & 15); t[i] = u16::from_le_bytes([if a > 9 { ten + a - 10 } else { b'0' + a }, if b > 9 { ten + b - 10 } else { b'0' + b }]); i += 1 } t }
static HEX: [[u16; 256]; 2] = [digits(b'a'), digits(b'A')];
/// Appends the text as it was; stops when that is longer than `most`.
pub fn print(t: &[u8], upper: bool, most: usize, o: &mut Vec<u8>) {
    let hex = &HEX[upper as usize]; let (start, mut i, mut b, mut n) = (o.len(), 0, [0u8; 512], 0); let marks = memchr::memchr(RAW, t).is_some(); // `b[..n]` goes to `o` next
    while i < t.len() && o.len() - start <= most {
        if n > b.len() - 24 { o.extend_from_slice(&b[..n]); n = 0 }
        if t[i] >= 128 { if let Some((c, k)) = letter(&t[i..]) {
            let mut put = |c: u32| { let x = u16::from_le_bytes(*b"\\u") as u64 | (hex[c as usize >> 8 & 255] as u64) << 16 | (hex[c as usize & 255] as u64) << 32; b[n..n + 8].copy_from_slice(&x.to_le_bytes()); n += 6 };
            if c < 1 << 16 { put(c) } else { put(0xd800 + (c - 0x10000 >> 10)); put(0xdc00 + (c & 1023)) } i += k; continue
        } }
        let k = if t[i] == RAW { i += 1; letter(&t[i..]).map_or(1, |c| c.1).min(t.len() - i) } else if t[i] >= 128 { 1 } else {
            let k = t.get(i..i + 8).map_or(8, |x| { b[n..n + 8].copy_from_slice(x); plain(x.try_into().unwrap(), false) }); if k < 8 { n += k; i += k; continue }
            let mut j = i; if !marks { while let Some(x) = t.get(j..j + 32) { let x: &[u8; 32] = x.try_into().unwrap(); if x.iter().fold(0, |a, c| a | c) > 127 { break } j += 32 } } next(t, j, false) - i // a long stretch
        };
        o.extend_from_slice(&b[..n]); n = 0; o.extend_from_slice(&t[i..i + k]); i += k;
    }
    o.extend_from_slice(&b[..n])
}
/// Turns back what stands in `o` from `at` on.
pub fn print_from(o: &mut Vec<u8>, at: usize, upper: bool) { if next(&o[at..], 0, false) < o.len() - at { let t = o.split_off(at); print(&t, upper, usize::MAX, o) } }

/// What a text with letters must contain if a line that is printed from it contains `l`. A line can hold more of a code than `l` does: `l` begins in it, or has its backslash.
pub fn need(l: &[u8]) -> Option<Vec<u8>> {
    l.split(|&c| c == b'\\').filter_map(|p| {
        let u = matches!(p.first(), Some(b'u' | b'U')) as usize; let h = p[u..].iter().take(4).take_while(|c| c.is_ascii_hexdigit()).count(); let p = if u == 0 || u + h == p.len().min(5) { &p[u + h..] } else { p };
        let mut o = vec![]; for c in std::str::from_utf8(p).ok()?.chars() { if c as u32 >= 128 { o.push(RAW) } o.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()) } Some(o)
    }).max_by_key(|p| p.len()).filter(|p| p.len() > 1)
}
