//! `--sort` and `--count-by`: rows are held until all were seen. Of a sorted list only the rows that will be printed are kept; how much memory
//! that may take is fixed beforehand, and more is an error.
use super::{stats::{Groups, Stat, Stats}, value::{exact, Kind, Num, Val}};
use crate::util::*;
use std::{cmp::Ordering, collections::HashMap};

/// Numbers come first, by their value; then text, byte by byte; then rows without a value: in both directions.
#[derive(Clone, PartialEq, Debug)]
pub enum Key { Num(i128, i128, Option<Box<(bool, Vec<u8>)>>), Text(Box<[u8]>), None }
impl Key {
    pub fn new(k: Kind, t: &[u8]) -> Key {
        if k == Kind::None || t.is_empty() { return Key::None }
        match Num::parse(t).filter(|_| k != Kind::Json) { Some(Num::Dec(m, s)) => Key::num(m, s), Some(Num::Long) => Key::long(t), None => Key::Text(t.into()) }
    }
    /// Whole part, the rest in units of 1e-30, and rarely the digits after that, with whether they count downwards: comparing these one after another is exact
    /// and never contradicts itself. `s`: up to 30.
    pub fn num(m: i128, s: u32) -> Key { let d = 10i128.pow(s); Key::Num(m / d, m % d * 10i128.pow(30 - s), None) }
    fn long(t: &[u8]) -> Key {
        let (neg, exp, d) = exact(t); let turn = |x: i128| if neg { -x } else { x };
        if exp > 36 { return Key::Num(turn(i128::MAX), turn(exp as i128), Some((neg, d).into())) } // the number of digits, then the digits
        let part = |from: i64, n: i64| (from..from + n).fold(0i128, |a, i| a * 10 + if i < 0 { 0 } else { d.get(i as usize).map_or(0, |c| (c - b'0') as i128) });
        let (whole, rest) = (if exp > 0 { part(0, exp) } else { 0 }, part(exp.max(-31), 30)); let from = exp.saturating_add(30);
        let mut more = vec![]; if from < d.len() as i64 { more.extend_from_slice(&from.min(0).to_be_bytes()); more[0] ^= 0x80; more.extend_from_slice(&d[from.max(0) as usize..]) } // fewer zeros, then the digits
        Key::Num(turn(whole), turn(rest), (!more.is_empty()).then(|| (neg, more).into()))
    }
    pub fn cmp(&self, o: &Key, down: bool) -> Ordering {
        let turn = |x: Ordering| if down { x.reverse() } else { x };
        match (self, o) {
            (Key::Num(a, b, c), Key::Num(x, y, z)) => turn(a.cmp(x).then(b.cmp(y)).then_with(|| match (c, z) { // no digits lie between those below and those above 0
                (None, None) => Ordering::Equal, (Some(c), None) => if c.0 { Ordering::Less } else { Ordering::Greater }, (None, Some(z)) => if z.0 { Ordering::Greater } else { Ordering::Less },
                (Some(c), Some(z)) => z.0.cmp(&c.0).then_with(|| if c.0 { z.1.cmp(&c.1) } else { c.1.cmp(&z.1) }) })),
            (Key::Text(a), Key::Text(b)) => turn(a.cmp(b)), _ => self.rank().cmp(&o.rank()),
        }
    }
    fn rank(&self) -> u8 { match self { Key::Num(..) => 0, Key::Text(_) => 1, Key::None => 2 } }
    fn size(&self) -> usize { match self { Key::Text(t) => t.len() + 16, Key::Num(_, _, Some(x)) => x.1.len() + 64, _ => 0 } }
}

/// `n`: its number in the order of the archive, which decides between equal keys. `head`: number of the CSV schema that a whole line belongs to.
pub struct Kept { key: Key, n: u64, down: bool, pub head: Option<u32>, pub text: Box<[u8]> }
impl Ord for Kept { fn cmp(&self, o: &Self) -> Ordering { self.key.cmp(&o.key, self.down).then(self.n.cmp(&o.n)) } }
impl PartialOrd for Kept { fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) } }
impl PartialEq for Kept { fn eq(&self, o: &Self) -> bool { self.cmp(o).is_eq() } }
impl Eq for Kept {}

fn too_much(room: usize, what: &str) -> Error { Error::new("memory", format!("{what} do not fit in the {} kept for them", crate::plan::show(room as u64))) }

/// The first `most` rows in order. At twice as many the list is cut back; from then on `bar` is the last key that can still be among them.
pub struct Sorted { pub down: bool, pub most: usize, pub room: usize, held: usize, list: Vec<Kept>, bar: Option<Key> }
impl Sorted {
    pub fn new(down: bool, most: usize, room: usize) -> Sorted { Sorted { down, most, room, held: 0, list: vec![], bar: None } }
    pub fn add(&mut self, key: Key, n: u64, head: Option<u32>, text: &[u8]) -> Result<()> {
        if self.most == 0 || self.bar.as_ref().is_some_and(|b| key.cmp(b, self.down).is_ge()) { return Ok(()) } // a later row must be really less
        let k = Kept { key, n, down: self.down, head, text: text.into() }; self.held += size(&k);
        // a list that grows is copied: for a moment it is there twice
        if self.held + (self.list.len() + 1).next_power_of_two() * 3 / 2 * std::mem::size_of::<Kept>() > self.room { return Err(too_much(self.room, "the rows to sort").fix("ask for fewer rows with -m N or --where, or fewer columns with --select, or give a larger --memory")) }
        self.list.push(k);
        if self.list.len() >= self.most.saturating_mul(2).max(1000) {
            self.list.select_nth_unstable(self.most - 1); self.bar = Some(self.list[self.most - 1].key.clone()); self.list.truncate(self.most); self.held = self.list.iter().map(size).sum();
        }
        Ok(())
    }
    pub fn done(mut self) -> Vec<Kept> { self.list.sort_unstable(); self.list.truncate(self.most); self.list }
}
fn size(k: &Kept) -> usize { k.text.len() + 16 + k.key.size() }

/// Rows counted by the text of their columns. With each count: its number in `stats`.
pub struct Counted { pub room: usize, held: usize, map: HashMap<Box<[u8]>, (u64, u32, Key)>, pub stats: Groups }
/// A group: its text, how many rows, and its number in `stats`.
pub type Group = (Box<[u8]>, u64, u32);
impl Counted {
    pub fn new(room: usize, s: &Stats) -> Counted { Counted { room, held: 0, map: HashMap::new(), stats: Groups::new(s, room) } }
    /// `vals`: the row's values for the statistics.
    pub fn add<'v>(&mut self, text: &[u8], key: impl FnOnce() -> Key, vals: impl Iterator<Item = Val<'v>>) -> Result<()> {
        if let Some(x) = self.map.get_mut(text) { x.0 += 1; return if self.stats.any() { self.stats.add(x.1, vals, self.held) } else { Ok(()) } }
        let k = key(); self.held += text.len() + 16 + k.size();
        if self.held + self.stats.held() + (self.map.len() + 1).next_power_of_two() * 3 * std::mem::size_of::<(Box<[u8]>, (u64, u32, Key))>() > self.room { return Err(too_much(self.room, "the different values").fix("choose columns with fewer different values, leave rows out with --where, or give a larger --memory")) }
        let n = self.stats.open(); self.map.insert(text.into(), (1, n, k)); self.stats.add(n, vals, self.held)
    }
    /// By the sorted column, then the largest count; or by the count, then the column. `by`: by a statistic, groups without one last; then by the count.
    pub fn done(mut self, by_count: bool, down: bool, by: Option<(&Stat, bool)>) -> (Vec<Group>, Groups) {
        let mut v: Vec<_> = self.map.into_iter().collect(); self.stats.done();
        v.sort_unstable_by(|(a, (n, _, k)), (b, (m, _, l))| (if by_count { (if down { m.cmp(n) } else { n.cmp(m) }).then_with(|| k.cmp(l, false)) } else { k.cmp(l, down).then(m.cmp(n)) }).then_with(|| a.cmp(b)));
        if let Some((s, down)) = by { v.sort_by(|a, b| match (self.stats.get(a.1.1, s), self.stats.get(b.1.1, s)) { (Some(x), Some(y)) => if down { y.total_cmp(&x) } else { x.total_cmp(&y) }, (x, y) => y.is_some().cmp(&x.is_some()) }) }
        (v.into_iter().map(|(t, (n, g, _))| (t, n, g)).collect(), self.stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn order() {
        let k = |t: &str| Key::new(Kind::Text, t.as_bytes());
        let up = ["-1e300", "-1e40", "-12.50000000000000000000000000000000000001", "-12.5", "-12", "-0.5", "-0.25", "-1e-40", "0", "1e-9999999999999", "1e-50", "1e-41", "1.1e-41", "1e-40", "1e-31", "1e-30", "1e-3", "0.5", "7", "007.5", "12345678901234567890123", "12345678901234567890124", "99999999999999999999999999999999", "1e32", "123456789012345678901234567890123456789", "1.2345678901234567890123456789012345678900001e38", "1e300", "1.01e300", "1e99999", "2026-12-01", "2026-12-02", "a", "b"];
        for (i, a) in up.iter().enumerate() { for (j, b) in up.iter().enumerate() {
            assert_eq!(k(a).cmp(&k(b), false), i.cmp(&j), "{a} {b}"); let same_sort = (i < up.len() - 4) == (j < up.len() - 4); assert_eq!(k(a).cmp(&k(b), true), if same_sort { j.cmp(&i) } else { i.cmp(&j) }, "{a} {b} down");
        } for d in [false, true] { assert_eq!(k("").cmp(&k(a), d), Ordering::Greater) } }
        for (a, b) in [("1.50", "1.5"), ("7e-2", "0.07"), ("1e23", "100000000000000000000000"), ("1e40", "10000000000000000000000000000000000000000"), ("-0", "0"), ("0e99999", "0.0"), ("0.00000000000000000000000000000000000000010", "1e-40"), ("12e-1", "+1.2")] { assert_eq!(k(a).cmp(&k(b), false), Ordering::Equal, "{a}") }
    }
    #[test] fn first_ones() {
        let mut x = 7u64; let v: Vec<u64> = (0..2000).map(|_| { x = x * 48271 % 2147483647; x % 300 }).collect();
        for (down, most) in [(false, 1), (true, 10), (false, 700), (true, 5000)] {
            let mut s = Sorted::new(down, most, 1 << 20); for (i, x) in v.iter().enumerate() { s.add(Key::new(Kind::Bare, x.to_string().as_bytes()), i as u64, None, i.to_string().as_bytes()).unwrap() }
            let mut want: Vec<usize> = (0..v.len()).collect(); want.sort_by(|&a, &b| if down { v[b].cmp(&v[a]) } else { v[a].cmp(&v[b]) }); want.truncate(most); // stable: the archive's order
            assert_eq!(s.done().iter().map(|k| String::from_utf8(k.text.to_vec()).unwrap().parse::<usize>().unwrap()).collect::<Vec<_>>(), want);
        }
        let mut s = Sorted::new(false, usize::MAX, 10_000); assert_eq!((0..1000).find_map(|i| s.add(Key::None, i, None, b"some text").err()).unwrap().code, "memory");
    }
}
