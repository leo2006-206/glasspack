//! Columns of the block: values with a look of their own (ids, times, 32-bit numbers) from many places, in the order of the lines, left to right.
//! A slot whose values are there has the step `column::SHARED`. In a line that is kept whole a mark stands for each: the byte `SLOT` and a letter for the column.
//! Lines that hold this byte themselves are kept whole, too; a block with such a line has no columns of its own.
use super::{clock, float, ids, split::{KIND, SLOT, WORD, Val}, Summary};
use crate::util::*;

/// Columns a block may have: one for each letter.
pub const MOST: usize = 52;
/// Values that are cut out of text must be so many, or they stay there; and so many from places that look alike have a column of their own.
const FEWEST: u32 = 8;
const OWN: u32 = 16;
/// Every value that is cut out has at least so many characters: a search relies on it.
pub const SHORTEST: usize = 8;
const FOUND: usize = 200;
/// A block has no more shared values than this.
pub const fn most(block: usize) -> usize { block / 16 }
/// Upper bound on the lists made while packing.
pub const fn lists_max(block: usize) -> usize { most(block) * (12 + 8) }

pub fn letter(g: usize) -> u8 { if g < 26 { b'A' + g as u8 } else { b'a' + (g - 26) as u8 } }
pub fn column(letter: u8) -> Option<usize> { match letter { b'A'..=b'Z' => Some((letter - b'A') as usize), b'a'..=b'z' => Some((letter - b'a') as usize + 26), _ => None } }
/// The next mark in `t`: where it is, and its column. Every `SLOT` in a line kept whole is one.
#[inline] pub fn mark(t: &[u8]) -> Option<Result<(usize, usize)>> { let i = memchr::memchr(SLOT, t)?; Some(t.get(i + 1).and_then(|&c| column(c)).map(|g| (i, g)).ok_or_else(|| corrupt("bad mark in a line"))) }

/// What a value looks like, as one number: the sort in the upper half, its details in the lower.
pub type Look = u32;
const ID: u32 = 1;
const FLOAT: u32 = 2;
const TIME: u32 = 3;
/// A number like that of a process, `sshd[24200]:`. The lines of one process stand close together, and the next one has the next number.
const PROCESS: u32 = 4;
#[derive(Default)]
pub struct Scan { clock: clock::Finder }
impl Scan {
    /// A time or an id around the digit at `i`, but not before `from`: start, end, look.
    #[inline] pub fn special(&mut self, l: &[u8], i: usize, from: usize) -> Option<(usize, usize, Look)> {
        if let Some((a, b, k)) = self.clock.find(l, i, from) { return Some((a, b, TIME << 16 | k.code() as u32)) }
        if let Some((a, k)) = ids::find(l, i, from) { return Some((a, a + k.len(), ID << 16 | (k.digits as u32) << 8 | k.style as u32)) }
        if i > from && l[i - 1] == b'[' && l[i] != b'0' { let n = l[i..].iter().take(8).take_while(|c| c.is_ascii_digit()).count(); if n < 8 && l[i + n..].starts_with(b"]:") { return Some((i, i + n, PROCESS << 16)) } }
        None
    }
    /// All values worth cutting out of a line that is kept whole.
    pub fn cuts(&mut self, l: &[u8], f: &mut dyn FnMut(usize, usize, Look)) {
        let (mut i, mut from, n) = (0, 0, l.len());
        while i < n {
            i = digit(l, i); if i == n { break }
            let mut found = self.special(l, i, from);
            if found.is_some_and(|f| f.2 >> 16 == PROCESS) { found = None } // too short to cut out
            if found.is_none() { found = number(l, i, from).map(|(a, b, s)| (a, b, FLOAT << 16 | s as u32)) }
            match found.take() { Some((a, b, k)) => { f(a, b, k); from = b; i = b } None => while i < n && KIND[l[i] as usize] & WORD != 0 { i += 1 } }
        }
    }
}
/// A 32-bit number that begins with the digit at `i`: start, end, style.
fn number(l: &[u8], i: usize, from: usize) -> Option<(usize, usize, u8)> {
    let digits = |k: usize| l[k..].iter().take(float::LONGEST).take_while(|c| c.is_ascii_digit()).count(); let mut e = i + digits(i); if l.get(e) != Some(&b'.') { return None } let k = digits(e + 1); e += 1 + k; if e < i + float::LONG { return None }
    if l.get(e) == Some(&b'e') { let sign = matches!(l.get(e + 1), Some(b'-' | b'+')) as usize; let k = if e + 1 + sign < l.len() { digits(e + 1 + sign) } else { 0 }; if k == 0 { return None } e += 1 + sign + k }
    if l.get(e).is_some_and(|&c| KIND[c as usize] & WORD != 0) { return None } let s = i - (i > from && l[i - 1] == b'-') as usize; if s > 0 && KIND[l[s - 1] as usize] & WORD != 0 { return None }
    float::read(&l[s..e]).filter(|f| f.0 != 0. || s == i).map(|f| (s, e, f.1))
}
/// The first digit in `l` from `i` on, or its end: eight bytes at a time.
#[inline] fn digit(l: &[u8], mut i: usize) -> usize {
    const EACH: u64 = u64::MAX / 255;
    while let Some(b) = l.get(i..i + 8) {
        let x = u64::from_le_bytes(b.try_into().unwrap()) ^ EACH * 0x30; let digits = !(((x & EACH * 0x7f) + EACH * 0x76) | x) & EACH * 0x80; // 0 to 9 are now the bytes below 10
        if digits != 0 { return i + digits.trailing_zeros() as usize / 8 } i += 8
    }
    while i < l.len() && !l[i].is_ascii_digit() { i += 1 } i
}
/// What stands before a value: the last word in front of it, or how long the id there is. Values from places that look alike follow each other more closely.
fn place(l: &[u8], start: usize) -> u32 {
    let mut e = start; while e > 0 && start - e < 12 && !l[e - 1].is_ascii_alphanumeric() { if l[e - 1] == b'\n' { return 0 } e -= 1 }
    let word = l[..e].iter().rev().take(24).take_while(|c| c.is_ascii_alphanumeric()); let (mut n, mut h, mut hex) = (0u32, 0u32, true); for &c in word { n += 1; hex &= c.is_ascii_hexdigit(); if c.is_ascii_alphabetic() { h = (h ^ c as u32).wrapping_mul(0x01000193).wrapping_add(1) } }
    if n >= 12 && hex { n } else { h | 256 }
}

/// Values that go together: one column in the end, or none.
struct Group { look: Look, place: u32, n: u32, slot: bool }
#[derive(Default)]
pub struct Groups { list: Vec<Group>, last: usize }
impl Groups {
    /// The group of a value with this look that starts at `start` in `l`. `slot`: `n` values from a slot; it needs a column in any case. None: there are too many.
    /// `again`: the line has a value of the same look before it.
    pub fn of(&mut self, l: &[u8], start: usize, look: Look, again: bool, n: u32, slot: bool) -> Option<u8> {
        let place = match look >> 16 { TIME => again as u32, FLOAT => 0, _ => place(l, start) };
        let i = self.get(look, place).or_else(|| self.get(look, 0))?; self.list[i].n += n; self.list[i].slot |= slot; Some(i as u8)
    }
    fn get(&mut self, look: Look, place: u32) -> Option<usize> {
        if self.list.get(self.last).is_some_and(|g| (g.look, g.place) == (look, place)) { return Some(self.last) }
        let i = self.list.iter().position(|g| (g.look, g.place) == (look, place)).or_else(|| (self.list.len() < FOUND).then(|| { self.list.push(Group { look, place, n: 0, slot: false }); self.list.len() - 1 }))?; self.last = i; Some(i)
    }
    /// Are these the numbers of processes?
    pub fn process(&self, g: u8) -> bool { self.list[g as usize].look >> 16 == PROCESS }
    /// This group gets no column.
    pub fn leave(&mut self, g: u8) { let g = &mut self.list[g as usize]; (g.n, g.slot) = (0, false) }
    /// For each group its column, if it gets one; and for each column its look and how many values it has. None: too many for one block.
    /// Not for a value in every 128th line or less: that saves nothing.
    pub fn columns(&self, lines: usize) -> Option<(Vec<Option<u8>>, Vec<(Look, u32)>)> {
        if self.list.iter().map(|g| g.n as usize).sum::<usize>() * 128 < lines { return Some((vec![None; self.list.len()], vec![])) }
        let mut own = OWN;
        loop {
            // small groups join the others of their look
            let mut all: Vec<(Look, u32, u32, bool)> = vec![]; let mut to = vec![0; self.list.len()];
            for (t, g) in to.iter_mut().zip(&self.list) { let place = if g.n < own { 0 } else { g.place }; *t = match all.iter().position(|c| (c.0, c.1) == (g.look, place)) { Some(i) => { all[i].2 += g.n; all[i].3 |= g.slot; i } None => { all.push((g.look, place, g.n, g.slot)); all.len() - 1 } } }
            let mut n = 0; let number: Vec<Option<u8>> = all.iter().map(|c| (c.3 || c.2 >= FEWEST).then(|| { n += 1; n as u8 - 1 })).collect();
            if n <= MOST { return Some((to.into_iter().map(|i| number[i]).collect(), all.iter().filter(|c| c.3 || c.2 >= FEWEST).map(|c| (c.0, c.2)).collect())) }
            if own > 1 << 24 { return None } own *= 4;
        }
    }
}
/// Makes the column of these values, which all have this look. Appends it to `o`.
pub fn encode(src: &[u8], v: &[Val], look: Look, ids: &mut ids::Ids, nums: &mut Vec<u64>, dict: &mut super::column::Dict, o: &mut Vec<u8>) -> Summary {
    match look >> 16 {
        ID => ids.found(src, v, ids::Look { digits: (look >> 8) as u8, style: look as u8 }, nums, dict, o),
        FLOAT => { let text = |i: usize| &src[v[i].0 as usize..v[i].1 as usize]; nums.clear(); nums.extend((0..v.len()).map(|i| float::rank(float::known(text(i))) as u64));
            super::column::floats(src, v.len(), float::Look { style: look as u8, decimals: None }, vec![], v.iter().map(|x| x.1 - x.0).max().unwrap_or(0), nums, dict, o).0 }
        TIME => super::column::times(src, v, clock::Look::from_code(look as u16).text(), nums, dict, o),
        PROCESS => super::column::given(src, v, nums, dict, o),
        _ => unreachable!("no such look"),
    }
}

#[cfg(test)]
mod tests {
    #[test] fn digits() {
        let all: Vec<u8> = (0..=255u8).chain(0..=255).collect(); for from in 0..all.len() { assert_eq!(super::digit(&all, from), (from..all.len()).find(|&i| all[i].is_ascii_digit()).unwrap_or(all.len())) }
        for k in 0..20 { let mut t = vec![0xb5u8; 20]; t[k] = b'7'; assert_eq!(super::digit(&t, 0), k); assert_eq!(super::digit(&t, k + 1), 20) }
    }
}
