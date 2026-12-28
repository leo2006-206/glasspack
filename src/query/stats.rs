//! `--avg`, `--std` and `--percentile`: numbers made from the values of a column, for all rows or for each group of `--count-by`.
//! Values are 64-bit floats, as in pandas. Percentiles are those of NumPy's default, the standard deviation that of pandas (n - 1).
use super::{expr::{self, Col, Names}, value::*};
use crate::{plan::show, util::*};

/// `At`: a percentile, in hundredths: P99.9 is 9990.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What { Avg, Std, At(u32) }
/// `of`: which of `Stats::cols`.
pub struct Stat { pub of: usize, pub what: What, pub name: String }
/// `cols`: the columns (numbers in `Names`), and whether all their values have to be kept.
#[derive(Default)]
pub struct Stats { pub list: Vec<Stat>, pub cols: Vec<(usize, bool)> }

/// `P99.9` -> 9990
fn point(w: &str) -> Option<u32> {
    let w = w.strip_prefix(['P', 'p'])?; let (a, b) = w.split_once('.').unwrap_or((w, "0")); let digits = |s: &str, most: usize| (1..=most).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(a, 3) || !digits(b, 2) { return None } let n = a.parse::<u32>().ok()? * 100 + b.parse::<u32>().ok()? * if b.len() == 1 { 10 } else { 1 }; (n <= 10_000).then_some(n)
}
/// `ms P50 P99.9`: the column, as `--sort` takes it, and the percentiles after it, as they were typed.
fn percentile(s: &str) -> Result<(String, Vec<u32>)> {
    let bad = |m: String| Err(Error::new("percentile", m).fix("name the column, then percentiles from P0 to P100 with at most two decimals: --percentile 'ms P50 P99 P99.9'"));
    let (mut r, mut v) = (s.trim(), vec![]);
    loop {
        let (a, w) = r.rsplit_once(char::is_whitespace).unwrap_or(("", r)); if let Some(n) = point(w) { v.push(n); r = a.trim_end(); continue }
        let like = w.trim_start_matches(['P', 'p', '-', '+']); if (v.is_empty() || w.len() > like.len()) && like.starts_with(|c: char| c.is_ascii_digit()) && !a.is_empty() && !w.ends_with(['"', '\'', '`']) { return bad(format!("'{w}' is no percentile")) } break // `ms 50`, `ms P101`; but a column may be called 2026
    }
    v.reverse(); if r.is_empty() { return bad(format!("no column is named in '{s}'")) } if v.is_empty() { return bad(format!("no percentile is named in '{s}'")) }
    match &expr::list(r)?[..] { [n] if !n.is_empty() => Ok((n.clone(), v)), _ => bad(format!("'{r}' is not one column")) }
}
impl Stats {
    pub fn new(avg: Option<&str>, std: Option<&str>, at: &[String], names: &mut Names) -> Result<Stats> {
        let mut want = vec![];
        for (s, what) in [(avg, What::Avg), (std, What::Std)] { if let Some(s) = s { for n in expr::list(s)? { want.push((n, what)) } } }
        for s in at { let (n, v) = percentile(s)?; want.extend(v.into_iter().map(|p| (n.clone(), What::At(p)))) }
        let mut r = Stats::default();
        for (n, what) in want {
            let Col::Data(c) = names.col(&n)? else { return Err(Error::new("column", format!("{n} is no column of numbers")).fix("name one that the files have; glass schema shows them")) };
            let of = r.cols.iter().position(|x| x.0 == c).unwrap_or_else(|| { r.cols.push((c, false)); r.cols.len() - 1 }); r.cols[of].1 |= matches!(what, What::At(_));
            let head = match what { What::Avg => "avg".into(), What::Std => "std".into(), What::At(p) => { let t = format!("P{}.{:02}", p / 100, p % 100); t.trim_end_matches('0').trim_end_matches('.').to_string() } };
            let name = format!("{head}_{n}"); if !r.list.iter().any(|s| s.name == name) { r.list.push(Stat { of, what, name }) }
        }
        Ok(r)
    }
}

/// Kept of one column in one group. `rest`: what `sum` lost by rounding (Neumaier); `mean`, `m2`: Welford's way to the deviation. `all`: every value, for percentiles.
/// `far`: a value came whose square, or a sum of such, may be more than a float can hold; from then on `sum`, `rest` and `mean` are kept times `SMALL`, and `m2` times its square. What is lost by that is far below the last digit.
#[derive(Default)]
struct Acc { n: u64, sum: f64, rest: f64, mean: f64, m2: f64, far: bool, all: Vec<f64> }
/// 2^-600: a power of two changes no digit.
const SMALL: f64 = f64::from_bits((1023 - 600) << 52);
impl Acc {
    fn add(&mut self, mut x: f64) {
        if x.abs() > 1e150 && !self.far { self.far = true; self.sum *= SMALL; self.rest *= SMALL; self.mean *= SMALL; self.m2 = self.m2 * SMALL * SMALL } if self.far { x *= SMALL }
        self.n += 1; let s = self.sum + x; self.rest += if self.sum.abs() >= x.abs() { (self.sum - s) + x } else { (x - s) + self.sum }; self.sum = s;
        let d = x - self.mean; self.mean += d / self.n as f64; self.m2 += d * (x - self.mean);
    }
    /// `all` is sorted.
    fn get(&self, w: What) -> Option<f64> {
        if self.n == 0 { return None } let back = |x: f64| if self.far { x / SMALL } else { x };
        match w {
            What::Avg => Some(back((self.sum + self.rest) / self.n as f64).clamp(f64::MIN, f64::MAX)), // a mean is never beyond its values; rounding could make it so
            What::Std => (self.n > 1).then(|| back((self.m2 / (self.n - 1) as f64).sqrt())),
            What::At(p) => { // as NumPy computes it, step by step, so that the last digit is the same
                let at = (self.all.len() - 1) as f64 * (p as f64 / 100. / 100.); let i = at.floor(); let t = at - i; let a = self.all[i as usize]; let b = self.all[(i as usize + 1).min(self.all.len() - 1)];
                let d = b - a; Some(if d.is_infinite() { a * (1. - t) + b * t } else if t >= 0.5 { b - d * (1. - t) } else { a + d * t })
            }
        }
    }
}
/// The groups' values. `room`: bytes that they may take. `none`, `other`: for each column, rows without a value, and with one that is no number; `such`: the first of those.
pub struct Groups { cols: Vec<bool>, acc: Vec<Acc>, held: usize, room: usize, none: Vec<u64>, other: Vec<u64>, such: Vec<String> }
impl Groups {
    pub fn new(s: &Stats, room: usize) -> Groups { let n = s.cols.len(); Groups { cols: s.cols.iter().map(|c| c.1).collect(), acc: vec![], held: 0, room, none: vec![0; n], other: vec![0; n], such: vec![String::new(); n] } }
    pub fn held(&self) -> usize { self.held }
    pub fn any(&self) -> bool { !self.cols.is_empty() }
    /// One more group; returns its number.
    pub fn open(&mut self) -> u32 { let n = self.cols.len(); if n == 0 { return 0 } self.acc.resize_with(self.acc.len() + n, Acc::default); self.held += n * 2 * std::mem::size_of::<Acc>(); (self.acc.len() / n - 1) as u32 }
    pub fn add<'v>(&mut self, group: u32, vals: impl Iterator<Item = Val<'v>>, besides: usize) -> Result<()> {
        let k = self.cols.len();
        for (i, (kind, t)) in vals.enumerate() {
            let Some(x) = number(kind, t) else { if kind == Kind::None || t.is_empty() { self.none[i] += 1 } else { if self.other[i] == 0 { self.such[i] = String::from_utf8_lossy(&t[..t.len().min(30)]).into_owned() } self.other[i] += 1 } continue };
            let a = &mut self.acc[group as usize * k + i]; a.add(x); if !self.cols[i] { continue }
            if a.all.len() == a.all.capacity() { // while it moves, it is there twice
                let more = (a.all.len() / 2).max(4); if self.held + besides + (a.all.len() + more) * 8 > self.room { return Err(Error::new("memory", format!("the values for --percentile do not fit in the {} kept for them", show(self.room as u64))).fix("leave rows out with --where, or give a larger --memory")) }
                a.all.reserve_exact(more); self.held += more * 8;
            }
            a.all.push(x);
        }
        Ok(())
    }
    pub fn done(&mut self) { for a in &mut self.acc { a.all.sort_unstable_by(f64::total_cmp) } }
    pub fn get(&self, group: u32, s: &Stat) -> Option<f64> { self.acc.get(group as usize * self.cols.len() + s.of)?.get(s.what) }
    /// How many rows could not be used for each column.
    pub fn notes(&self, s: &Stats, names: &Names) -> Vec<String> {
        (0..self.cols.len()).filter(|&i| self.none[i] + self.other[i] > 0).map(|i| { let (a, b) = (self.none[i], self.other[i]);
            let why = match (a, b) { (_, 0) => "no value there".into(), (0, _) => format!("text there, such as '{}'", self.such[i]), _ => format!("no value in {a}, and text in {b}, such as '{}'", self.such[i]) };
            format!("{} left out, for {} no number in '{}': {why}", if a + b == 1 { "1 row was".into() } else { format!("{} rows were", a + b) }, if a + b == 1 { "it has" } else { "they have" }, names.0[s.cols[i].0]) }).collect()
    }
}
/// What glasspack takes for a number elsewhere, too; not `inf` or `nan`, nor one that is too large for a float.
fn number(k: Kind, t: &[u8]) -> Option<f64> {
    let t = t.trim_ascii(); if k == Kind::Json || !matches!(t.strip_prefix(b"-").or(t.strip_prefix(b"+")).unwrap_or(t).first(), Some(b'0'..=b'9' | b'.')) { return None } std::str::from_utf8(t).ok()?.parse().ok().filter(|x: &f64| x.is_finite())
}
/// The shortest text that gives this number again.
pub fn text(x: f64) -> String { if x == 0. { "0".into() } else if (1e-4..1e16).contains(&x.abs()) || !x.is_finite() { format!("{x}") } else { format!("{x:e}") } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn asked() {
        let p = |s: &str| percentile(s).ok(); let some = |n: &str, v: &[u32]| Some((n.to_string(), v.to_vec()));
        assert_eq!(p("ms P50 P99 P99.9"), some("ms", &[5000, 9900, 9990])); assert_eq!(p(" ms  p0 P100 P0 P5.05 P5.5 P05.50 "), some("ms", &[0, 10_000, 0, 505, 550, 550])); assert_eq!(p("\"size, MB\" P1"), some("size, MB", &[100])); assert_eq!(p("size MB P1"), some("size MB", &[100])); assert_eq!(p("2026 P50"), some("2026", &[5000])); assert_eq!(p("'ms P101' P50"), some("ms P101", &[5000])); assert_eq!(p("ms.P50 P1"), some("ms.P50", &[100]));
        for s in ["", "ms", "P50", "ms 50", "ms P101", "ms P100.01", "ms P50 P101", "ms P101 P50", "ms P-1", "ms P50.123", "ms P1e1", "ms P50,P99", "ms P50. P99", "ms P", "ms P.5", "a,b P50", "ms P50 x", "ms P1000", "P50 P99", "ms 99.9 P50.5x"] { let e = percentile(s).unwrap_err(); assert!(e.fix.unwrap().contains("ms P50 P99"), "{s}") }
    }
    /// From the test on Windows 11: sums, squares and distances that are beyond a float, of values that are not.
    #[test] fn far_numbers() {
        let of = |v: &[f64]| { let mut a = Acc::default(); for &x in v { a.add(x); a.all.push(x) } a.all.sort_unstable_by(f64::total_cmp); a }; let near = |a: f64, b: f64| (a - b).abs() <= b.abs() * 1e-15; let m = f64::MAX;
        let a = of(&[1e308, 1e308]); assert_eq!((a.get(What::Avg), a.get(What::Std)), (Some(1e308), Some(0.)));
        let a = of(&[-1e308, 1e308]); assert_eq!((a.get(What::Avg), a.get(What::At(0)), a.get(What::At(5000)), a.get(What::At(10_000))), (Some(0.), Some(-1e308), Some(0.), Some(1e308))); for (p, want) in [(1000, -8e307), (9900, 9.8e307)] { assert!(near(a.get(What::At(p)).unwrap(), want), "{p}") } assert!(near(a.get(What::Std).unwrap(), 2f64.sqrt() * 1e308));
        assert_eq!(of(&[m; 7]).get(What::Avg), Some(m)); assert_eq!(of(&[-m; 3]).get(What::Avg), Some(-m)); assert_eq!(of(&[m, -m, 5.]).get(What::At(5000)), Some(5.));
        let a = of(&[1., 2., 3., 1e200, -1e200, 6.]); assert!(a.get(What::Avg).unwrap().abs() < 1e185); assert!(near(a.get(What::Std).unwrap(), (0.4f64).sqrt() * 1e200)); // the square of 1e200 is beyond a float, too
        for v in [vec![1., 2., 4.], vec![1e149, -3e149, 2.5e149], vec![0.1; 9]] { let (a, k) = (of(&v), 2f64.powi(40)); let b = of(&v.iter().map(|x| x * k).collect::<Vec<_>>()); for w in [What::Avg, What::Std, What::At(3300)] { assert_eq!(a.get(w).unwrap() * k, b.get(w).unwrap(), "{v:?} {w:?}") } } // the same digits on both ways
        let mut last = f64::MIN; let a = of(&[-m, -1e300, 0., 1e300, m]); for p in 0..=10_000 { let x = a.get(What::At(p)).unwrap(); assert!(x.is_finite() && x >= last, "{p}: {x} after {last}"); last = x }
    }
    /// From the third hostile review, 54: 0.1.0 gives 3.3333333333333334e-151. Times 2^-600 a value under about 1e-143 is nothing, and where the large ones cancel out, it was all there was.
    #[test] fn review_small_beside_far() { let mut a = Acc::default(); for x in [1e200, -1e200, 1e-150] { a.add(x) } assert_eq!(a.get(What::Avg), Some(1e-150 / 3.)) }
    /// 55. Values up to 1e150 are not "far", but the sum of so many squares is: 1.8e8 rows, less than 2 GB of text.
    #[test] fn review_many_that_are_almost_far() { let mut a = Acc::default(); for i in 0..180_000_000u64 { a.add(if i % 2 == 0 { 1e150 } else { -1e150 }) } let s = a.get(What::Std).unwrap(); assert!((s / 1e150 - 1.).abs() < 1e-6, "{s}") }
    /// 56. The other end, in 0.1.0 too: the squares of very small numbers are nothing, so their deviation is 0.
    #[test] fn review_very_small_numbers() { let mut a = Acc::default(); for x in [1e-200, 3e-200] { a.add(x) } let s = a.get(What::Std).unwrap(); assert!((s / (2f64.sqrt() * 1e-200) - 1.).abs() < 1e-12, "{s}") }
    /// What came before the first far value counts as before; nothing noticed when the change to the other scale forgot it.
    #[test] fn review_far_in_the_middle() {
        let of = |v: &[f64]| { let mut a = Acc::default(); for &x in v { a.add(x) } (a.get(What::Avg).unwrap(), a.get(What::Std).unwrap()) }; let v = [9e149, -4e149, 7e149, 2e150, 1e149, 3e150]; let k = 2f64.powi(-40); let (a, s) = of(&v); let (b, t) = of(&v.map(|x| x * k)); assert!((a * k / b - 1.).abs() < 1e-15 && (s * k / t - 1.).abs() < 1e-15, "{a} {s}");
    }
    #[test] fn in_text() { for (x, t) in [(0., "0"), (-0., "0"), (5., "5"), (0.1 + 0.2, "0.30000000000000004"), (1e16, "1e16"), (1e-5, "1e-5"), (0.0001, "0.0001"), (-2.5e-300, "-2.5e-300"), (123456789012345., "123456789012345")] { assert_eq!(text(x), t) } }
}
