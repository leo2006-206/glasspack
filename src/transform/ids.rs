//! Ids of hexadecimal digits: UUIDs, hashes, keys. Each different one is stored once in a block, as bytes, in a table that is a stream of its own;
//! a column holds which one each row has, and the text around them if that is always the same.
//!
//! Table: number of groups, { digits, ids, layout }, then the bytes of each group. Layout 0: id after id. 1: all first bytes, all second bytes, ...
//! Column: digits, style, text before, text after (length, bytes), odd rows as in `number::write_odd`, numbers of the other rows.
use super::{column::{chars, hash}, number::{self, Odd, NOT_A_NUMBER}, Summary};
use crate::util::*;

const DASHES: u8 = 1;
const UPPER: u8 = 2;
/// Digits an id has to have: where a column holds nothing else, and where it stands in other text.
const FEWEST: usize = 8;
const IN_TEXT: usize = 16;
pub const MOST: usize = 128;
/// Longest text before and after.
const AROUND: usize = 64;
/// So far around an id is its line looked at.
const LINE: usize = 8 << 10;
/// The table is no longer than this many ids for a block.
const fn most_ids(block: usize) -> usize { block / 16 }

const HEX: [u8; 256] = { let mut t = [255u8; 256]; let mut i = 0; while i < 10 { t[48 + i] = i as u8; i += 1 } i = 0; while i < 6 { t[97 + i] = 10 + i as u8; t[65 + i] = 10 + i as u8; i += 1 } t };
/// An id: digits and style.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look { pub digits: u8, pub style: u8 }
impl Look { pub fn len(self) -> usize { self.digits as usize + if self.style & DASHES > 0 { 4 } else { 0 } } }

/// The id at the start of `t`, in one case and with nothing alike after it.
fn at(t: &[u8], fewest: usize) -> Option<Look> {
    let (mut low, mut up, mut digit) = (false, false, false); let mut see = |c: u8| { let h = HEX[c as usize]; if h == 255 { return false } if h > 9 { if c >= b'a' { low = true } else { up = true } } else { digit = true } true };
    let dashed = t.len() >= 36 && t[8] == b'-' && t[13] == b'-' && t[18] == b'-' && t[23] == b'-'; let end = |n: usize| t.get(n).is_none_or(|c| !c.is_ascii_alphanumeric());
    let digits = if dashed && end(36) && (0..36).all(|i| matches!(i, 8 | 13 | 18 | 23) || see(t[i])) { 32 } else if dashed { return None } else { let n = t.iter().take(MOST + 1).take_while(|&&c| see(c)).count(); if n < fewest || n > MOST || !end(n) { return None } n };
    if low && up || !(low || up) || !digit { None } else { Some(Look { digits: digits as u8, style: dashed as u8 * DASHES | up as u8 * UPPER }) }
}
/// An id in text around its first digit, at `i`, that begins no earlier than `from`: start and look.
#[inline] pub fn find(l: &[u8], i: usize, from: usize) -> Option<(usize, Look)> {
    let word = |c: &u8| c.is_ascii_alphanumeric(); if l.len() - i < 8 { return None } // the first digit of a UUID may stand in its second part
    let s = i - l[from..i].iter().rev().take(MOST).take_while(|c| word(c)).count(); if HEX[l[s] as usize] == 255 || HEX[l[(i + 1).min(l.len() - 1)] as usize] == 255 && l.get(s + 8) != Some(&b'-') { return None }
    if let Some(k) = at(&l[s..], IN_TEXT) { return Some((s, k)) }
    let k = s.checked_sub(9).filter(|&k| k >= from && l[s - 1] == b'-' && (k == 0 || !word(&l[k - 1])))?; at(&l[k..], IN_TEXT).filter(|x| x.style & DASHES > 0).map(|x| (k, x))
}
/// The digits of `t` as bytes, if it has this look; an odd last digit stands alone.
#[inline] fn bytes(t: &[u8], k: Look, o: &mut [u8; MOST / 2]) -> bool {
    if t.len() != k.len() { return false } let mut bad = 0u8; let wrong = if k.style & UPPER > 0 { b'a' } else { b'A' };
    let mut two = |t: &[u8], o: &mut [u8]| for (p, o) in t.chunks(2).zip(o) { let (a, b) = (HEX[p[0] as usize], if p.len() > 1 { HEX[p[1] as usize] } else { 0 }); bad |= (a | b) & 0x80; for &c in p { bad |= (c.wrapping_sub(wrong) < 6) as u8 } *o = a << 4 | b & 15 };
    if k.style & DASHES > 0 { if t[8] != b'-' || t[13] != b'-' || t[18] != b'-' || t[23] != b'-' { return false } two(&t[..8], &mut o[..4]); two(&t[9..13], &mut o[4..6]); two(&t[14..18], &mut o[6..8]); two(&t[19..23], &mut o[8..10]); two(&t[24..], &mut o[10..16]) } else { two(t, o) }
    bad == 0
}

// ---- writing -------------------------------------------------------------------------------------------------------------
#[derive(Default)]
struct Group { digits: u8, n: u32, bytes: Vec<u8>, slots: Vec<u32> }
/// The table being made.
#[derive(Default)]
pub struct Ids { groups: Vec<Group>, n: usize, room: usize }
/// Upper bound on it, and on what `write` takes.
pub const fn table_max(block: usize) -> usize { block / 2 + most_ids(block) * 4 * 4 + block / 2 }
impl Ids {
    pub fn clear(&mut self, block: usize) { self.groups.clear(); self.n = 0; self.room = most_ids(block) }
    fn group(&mut self, digits: u8) -> usize { self.groups.iter().position(|g| g.digits == digits).unwrap_or_else(|| { self.groups.push(Group { digits, slots: vec![0; 256], ..Default::default() }); self.groups.len() - 1 }) }
    /// The number of an id, which may be new. There is room for it: `takes` has been asked.
    fn number(&mut self, g: usize, id: &[u8]) -> u32 {
        let g = &mut self.groups[g]; let w = id.len(); let mut mask = g.slots.len() - 1; let mut p = hash(id) as usize & mask;
        loop { let s = g.slots[p]; if s == 0 { break } if &g.bytes[(s as usize - 1) * w..s as usize * w] == id { return s - 1 } p = (p + 1) & mask }
        g.bytes.extend_from_slice(id); g.n += 1; g.slots[p] = g.n; self.n += 1;
        if g.n as usize * 2 > g.slots.len() { mask = g.slots.len() * 2 - 1; g.slots.clear(); g.slots.resize(mask + 1, 0); for (i, x) in g.bytes.chunks_exact(w).enumerate() { let mut p = hash(x) as usize & mask; while g.slots[p] != 0 { p = (p + 1) & mask } g.slots[p] = i as u32 + 1 } }
        g.n - 1
    }
    /// Is there room for the ids of `n` more rows?
    pub fn takes(&self, n: usize) -> bool { self.n + n <= self.room }
    /// Writes a column of ids that all have this look, but for `odd` rows. The text around them has been seen to be the same everywhere.
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, src: &[u8], n: usize, get: &impl Fn(usize) -> (u32, u32), look: Look, around: (&[u8], &[u8]), odd: &[Odd], nums: &mut Vec<u64>, dict: &mut super::column::Dict, o: &mut Vec<u8>) -> Summary {
        let g = self.group(look.digits); let w = (look.digits as usize).div_ceil(2); let mut id = [0; MOST / 2]; nums.clear(); let mut rest = odd.iter().peekable();
        for i in 0..n { if rest.next_if(|x| x.row as usize == i).is_some() { continue } let (a, b) = get(i); bytes(&src[a as usize + around.0.len()..b as usize - around.1.len()], look, &mut id); nums.push(self.number(g, &id[..w]) as u64) }
        o.extend_from_slice(&[look.digits, look.style]); for t in [around.0, around.1] { vint(o, t.len() as u64); o.extend_from_slice(t) } number::write_odd(odd, src, o);
        let n = nums.len(); nums.resize(n * 2, 0); let (x, y) = nums.split_at_mut(n); let c = number::choose_from(x, y, dict, true); c.write(y, true, o);
        let letters = if look.style & UPPER > 0 { b'A' } else { b'a' }; let text = odd.iter().fold(0, |a, x| a | chars(&src[x.text.0 as usize..x.text.1 as usize]));
        Summary { codec: super::column::HEX, chars: text | chars(around.0) | chars(around.1) | chars(&[b'0', letters]) | if look.style & DASHES > 0 { super::column::MINUS } else { 0 }, longest: odd.iter().map(|x| x.text.1 - x.text.0).max().unwrap_or(0).max((around.0.len() + around.1.len() + look.len()) as u32), ..Default::default() }
    }
    /// A column of ids that were found with `find`.
    pub fn found(&mut self, src: &[u8], v: &[(u32, u32)], look: Look, nums: &mut Vec<u64>, dict: &mut super::column::Dict, o: &mut Vec<u8>) -> Summary { self.put(src, v.len(), &|i| v[i], look, (b"", b""), &[], nums, dict, o) }
    /// The column that `col` holds as text or as a list of values, as ids instead, if it is one and that is estimated smaller. Then `col` is replaced.
    #[allow(clippy::too_many_arguments)]
    pub fn column(&mut self, src: &[u8], n: usize, get: &impl Fn(usize) -> (u32, u32), nums: &mut Vec<u64>, dict: &mut super::column::Dict, col: &mut Vec<u8>, sum: &mut Summary) {
        if (sum.longest as usize) < FEWEST || sum.longest as usize > MOST + 2 * AROUND { return } let text = |i: usize| { let (a, b) = get(i); &src[a as usize..b as usize] };
        // the first id tells how the others must look
        let Some((first, from, look)) = (0..n.min(32)).find_map(|i| { let t = text(i); let mut s = 0; while s < t.len().min(AROUND + 1) { if let Some(k) = at(&t[s..], FEWEST) { return Some((i, s, k)) } while s < t.len() && t[s].is_ascii_alphanumeric() { s += 1 } s += 1 } None }) else { return };
        let t = text(first); let (before, after) = (&t[..from], &t[from + look.len()..]); if after.len() > AROUND { return }
        let mut id = [0; MOST / 2]; let mut odd: Vec<Odd> = vec![]; let len = t.len();
        for i in 0..n { let t = text(i); if t.len() != len || !t.starts_with(before) || !t.ends_with(after) || !bytes(&t[from..len - after.len()], look, &mut id) { odd.push(Odd { row: i as u32, decimals: NOT_A_NUMBER, text: get(i) }); if i == 1023 && odd.len() > 1000 { return } } }
        // what the digits of one id and the end of its line cost as text, by how often each comes; repeats cost much the same in both forms
        let kinds = if sum.codec == super::column::DICT { Cur(col).vint().unwrap_or(0) as usize } else { n - odd.len() }; if kinds < 64 { return }
        // rows without an id cost more here than as text: many empty ones are fine, many long ones are not
        if odd.iter().map(|o| (o.text.1 - o.text.0) as usize + 1).sum::<usize>() * 4 > (n - odd.len()) * len { return }
        let step = (n / 2048).max(1); let mut some = vec![]; for i in (0..n).step_by(step) { let t = text(i); if t.len() == len { some.extend_from_slice(&t[from..len - after.len()]); some.push(b'\n') } } let ids = some.len() / (look.len() + 1); let each = dict.counts.cost(some.iter().copied(), 1.) / ids as f64;
        // ids with a pattern, such as the same beginning, are cheaper as text than that
        let row = look.len() + 1; let by_place: f64 = (0..row).map(|k| dict.counts.cost(some[k..].iter().step_by(row).copied().collect::<Vec<_>>().into_iter(), 1.)).sum::<f64>() / ids as f64; let each = if by_place < look.digits as f64 / 2. * 0.97 { each * 0.88 } else { each };
        if each < (look.digits as usize).div_ceil(2) as f64 || !self.takes(n) { return }
        // an id that stands in its line a second time, as in a link, costs next to nothing there, but only as long as the first one is text, too
        let twice = |i: usize| { let (a, b) = (get(i).0 as usize + from, get(i).0 as usize + from + look.len()); if b > src.len() { return false } let line = src[..a].iter().rev().take(LINE).take_while(|c| **c != b'\n').count(); let rest = src[b..].iter().take(LINE).take_while(|c| **c != b'\n').count(); let t = &src[a..b]; let has = |l: &[u8]| memchr::memmem::find(l, t).is_some(); has(&src[a - line..a]) || has(&src[b..b + rest]) };
        let some = (0..n).step_by((n / 16).max(1)); if some.clone().filter(|&i| get(i).1 - get(i).0 == len as u32 && twice(i)).count() * 4 > some.len() { return }
        col.clear(); *sum = self.put(src, n, get, look, (before, after), &odd, nums, dict, col);
    }
    /// The table, if there is one.
    pub fn write(&self, dict: &mut super::column::Dict, o: &mut Vec<u8>) -> bool {
        if self.n == 0 { return false } vint(o, self.groups.len() as u64); let mut by = vec![];
        for g in &self.groups {
            let (n, w) = (g.n as usize, (g.digits as usize).div_ceil(2)); let planes: f64 = (0..w).map(|k| dict.counts.cost(g.bytes[k..].iter().step_by(w).copied().collect::<Vec<_>>().into_iter(), 1.)).sum(); // often some bytes are always the same
            by.push(planes < (n * w) as f64 * 0.97); o.push(g.digits); vint(o, n as u64); o.push(*by.last().unwrap() as u8);
        }
        for (g, &by) in self.groups.iter().zip(&by) { let w = (g.digits as usize).div_ceil(2); if by { for k in 0..w { o.extend(g.bytes[k..].iter().step_by(w)) } } else { o.extend_from_slice(&g.bytes) } }
        true
    }
}

// ---- reading -------------------------------------------------------------------------------------------------------------
/// The ids with one number of digits: byte `k` of number `i` is at `i * step.0 + k * step.1`.
#[derive(Clone, Copy)]
struct Part<'a> { digits: u8, n: usize, bytes: &'a [u8], step: (usize, usize) }
#[derive(Clone, Default)]
pub struct Table<'a>(Vec<Part<'a>>);
impl<'a> Table<'a> {
    pub fn read(t: &'a [u8]) -> Result<Table<'a>> {
        let mut c = Cur(t); let k = c.below(MOST)?; let mut v = Vec::with_capacity(k);
        for _ in 0..k { let digits = c.u8()?; let n = c.below(t.len())?; let w = (digits as usize).div_ceil(2); if digits == 0 || digits as usize > MOST || n == 0 { return Err(corrupt("bad table of ids")) } v.push(Part { digits, n, bytes: &[], step: match c.u8()? { 0 => (w, 1), 1 => (1, n), _ => return Err(corrupt("bad table of ids")) } }) }
        for p in &mut v { p.bytes = c.take(p.n * (p.digits as usize).div_ceil(2))? } Ok(Table(v))
    }
}
/// A column of ids, but for its numbers.
#[derive(Clone)]
pub struct Reader<'a> { look: Look, before: &'a [u8], after: &'a [u8], part: Part<'a>, /** The list of the odd rows. */ pub odd: &'a [u8] }
fn head<'a>(c: &mut Cur<'a>) -> Result<(Look, &'a [u8], &'a [u8])> {
    let look = Look { digits: c.u8()?, style: c.u8()? }; if look.style > 3 || look.digits == 0 || look.digits as usize > MOST || look.style & DASHES > 0 && look.digits != 32 { return Err(corrupt("bad ids")) }
    let mut text = || { let l = c.below(AROUND)?; c.take(l) }; Ok((look, text()?, text()?))
}
pub fn skip(c: &mut Cur, n: usize) -> Result<()> { head(c)?; number::skip_with_odd(c, n) }
const PAIRS: [[u8; 512]; 2] = { let mut t = [[0; 512]; 2]; let mut i = 0; while i < 256 { let mut u = 0; while u < 2 { let d = if u == 0 { b"0123456789abcdef" } else { b"0123456789ABCDEF" }; t[u][i * 2] = d[i >> 4]; t[u][i * 2 + 1] = d[i & 15]; u += 1 } i += 1 } t };
impl<'a> Reader<'a> {
    /// Its numbers go to `nums`.
    pub fn open(c: &mut Cur<'a>, n: usize, nums: &mut Vec<u64>, table: &Table<'a>) -> Result<Reader<'a>> {
        let (look, before, after) = head(c)?; let part = *table.0.iter().find(|p| p.digits == look.digits).ok_or_else(|| corrupt("no such ids"))?; let at = nums.len(); let odd = number::read_with_odd(c, n, nums)?;
        if nums[at..].iter().any(|&x| x >= part.n as u64 && x < number::ODD) { return Err(corrupt("no such id")) } Ok(Reader { look, before, after, part, odd })
    }
    #[inline] pub fn print(&self, x: u64, cap: usize, o: &mut Vec<u8>) -> Result<()> {
        let len = self.look.len(); if o.len() + self.before.len() + len + self.after.len() > cap { return Err(corrupt("block too long")) }
        o.extend_from_slice(self.before); let at = o.len(); o.resize(at + len, b'-'); let d = &mut o[at..]; let pairs = &PAIRS[(self.look.style >> 1) as usize]; let p = &self.part; let from = x as usize * p.step.0;
        let two = |k: usize, to: &mut [u8]| { let v = p.bytes[from + k * p.step.1] as usize * 2; to[..2].copy_from_slice(&pairs[v..v + 2]) };
        if self.look.style & DASHES > 0 { for k in 0..16 { let i = k * 2 + (k >= 4) as usize + (k >= 6) as usize + (k >= 8) as usize + (k >= 10) as usize; two(k, &mut d[i..i + 2]) } }
        else { for (k, to) in d.chunks_exact_mut(2).enumerate() { two(k, to) } if len % 2 == 1 { d[len - 1] = pairs[p.bytes[from + len / 2 * p.step.1] as usize * 2] } }
        o.extend_from_slice(self.after); Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn found() {
        let f = |l: &str| find(l.as_bytes(), l.bytes().position(|c| c.is_ascii_digit()).unwrap(), 0).map(|(s, k)| (l[s..s + k.len()].to_string(), k.style));
        for (l, t, k) in [("[req-dd237280-5bc8-41cb-a035-26c8e64d49fc 1]", "dd237280-5bc8-41cb-a035-26c8e64d49fc", 1), ("x abcdefab-1bc8-41cb-a035-26c8e64d49fc", "abcdefab-1bc8-41cb-a035-26c8e64d49fc", 1), ("113d3a99c3da401fbd62cc2caa5b96d2 x", "113d3a99c3da401fbd62cc2caa5b96d2", 0),
            ("k=ABCDEF0123456789A", "ABCDEF0123456789A", 2), ("7bcdefabcdefabcd", "7bcdefabcdefabcd", 0)] { assert_eq!(f(l), Some((t.to_string(), k)), "{l}") }
        for l in ["1234567890123456789", "abcdef0123456789Z", "aBcdef0123456789a", "abc0", "deadbeef-0000", "dd237280-5bc8-41cb-a035-26c8e64d49fcc", "Dd237280-5bc8-41cb-a035-26c8e64d49fc"] { assert_eq!(f(l), None, "{l}") }
    }
}
