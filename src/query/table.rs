//! Columns under each other, for people. For `--format table` in a pipe every value stands there as it is in the file, however long. The first rows are held
//! to find the widths; the others are printed as they come, so a longer value among them only moves the rest of its own row.
//! In a terminal the table fits the window: long texts are cut, and columns at the right are left out if that is not enough; `short` and `gone` tell it.
use super::{rows::{field, fields, trim_cr}, value::Num};
use crate::{screen, util::printable};

/// So many rows, or so many bytes of them, are looked at for the widths.
const ROWS: usize = 1000;
const BYTES: usize = 4 << 20;
/// A longer value does not make its column wider: else one of them would fill every other row with spaces.
const WIDEST: usize = 60;
/// No text is cut to less than this, the length of a time such as 2024-01-31T23:58:02.440Z.
const LEAST: usize = 24;

/// `d`: what stands between the cells of the rows it gets. `widths`: of each column, and whether it stands to the right (numbers); None: still looking.
#[derive(Default)]
pub struct Table { d: u8, names: Vec<Vec<u8>>, held: Vec<Vec<Vec<u8>>>, bytes: usize, widths: Option<Vec<(usize, bool)>>, open: bool, any: bool, /** Columns of the window. */ fit: Option<usize>, /** So many columns at the end are calculated numbers, and which they are with how many digits after the point. */ calc: usize, digits: Vec<(usize, usize)>, /** The window has no room for all columns. */ over: bool, /** A text was cut. */ pub short: bool, /** Columns that were left out. */ pub gone: Vec<String> }
impl Table {
    /// For a window of this width, or None: whole.
    pub fn new(fit: Option<usize>, calc: usize) -> Table { Table { fit, calc, ..Default::default() } }
    /// Ends the table before, and begins one with these columns.
    pub fn start<'n>(&mut self, names: impl Iterator<Item = &'n [u8]>, d: u8, o: &mut Vec<u8>) { self.end(o); if self.any { o.push(b'\n') } *self = Table { d, names: names.map(|n| n.to_vec()).collect(), open: true, any: true, short: self.short, gone: std::mem::take(&mut self.gone), ..Table::new(self.fit, self.calc) } }
    /// `t`: a row as CSV.
    pub fn row(&mut self, t: &[u8], o: &mut Vec<u8>) { let mut f = vec![]; let t = trim_cr(t); fields(t, self.d, &mut f); self.cells(f.iter().map(|&x| field(t, x).1.into_owned()).collect(), o) }
    pub fn cells(&mut self, cells: Vec<Vec<u8>>, o: &mut Vec<u8>) {
        if let (Some(w), None) = (&self.widths, self.fit) { return line(&cells, w, chars, o) } if self.widths.is_some() { return self.data(cells, o) }
        self.bytes += cells.iter().map(|c| c.len() + 24).sum::<usize>(); self.held.push(cells); if self.held.len() >= ROWS || self.bytes >= BYTES { self.settle(o) }
    }
    pub fn end(&mut self, o: &mut Vec<u8>) { if self.open && self.widths.is_none() { self.settle(o) } self.open = false }
    fn settle(&mut self, o: &mut Vec<u8>) {
        let n = self.held.iter().map(|r| r.len()).max().unwrap_or(0).max(self.names.len()); // a row may have more values than there are names
        let calc = self.names.len() - self.calc.min(self.names.len()); self.digits = if self.fit.is_none() { vec![] } else { (calc..self.names.len()).map(|i| (i, digits(self.held.iter().filter_map(|r| std::str::from_utf8(r.get(i)?).ok()?.parse().ok())))).collect() };
        if self.fit.is_some() { let mut h = std::mem::take(&mut self.held); for r in h.iter_mut().chain([&mut self.names]) { tidy(r, &self.digits) } self.held = h }
        let mut w: Vec<(usize, bool)> = (0..n).map(|i| { let col = || self.held.iter().filter_map(|r| r.get(i)); let mut some = col().filter(|c| !c.is_empty()).peekable(); let right = i < self.names.len() && i >= calc || some.peek().is_some() && some.all(|c| Num::parse(c).is_some());
            (col().chain(self.names.get(i)).map(|c| if self.fit.is_some() { cols(c) } else { chars(c) }).filter(|&w| w <= WIDEST || self.fit.is_some()).max().unwrap_or(0).max(1), right) }).collect();
        if let Some(room) = self.fit {
            let total = |w: &[(usize, bool)], most: usize| w.iter().map(|&(n, right)| if right { n } else { n.min(most) } + 2).sum::<usize>() - 2;
            let mut keep = w.len(); if total(&w, LEAST) > room { while keep > 1 && total(&w[..keep], LEAST) + 5 > room { keep -= 1 } } let left = room - if keep < w.len() { 5.min(room) } else { 0 };
            let most = (LEAST..=w.iter().map(|w| w.0).max().unwrap_or(0)).rev().find(|&m| total(&w[..keep], m) <= left).unwrap_or(LEAST); for x in &mut w { if !x.1 { x.0 = x.0.min(most) } }
            if keep < w.len() { for i in keep..n { let n = self.names.get(i).map_or(format!("column {}", i + 1), |n| String::from_utf8_lossy(n).into_owned()); if !self.gone.contains(&n) { self.gone.push(n) } } self.names.truncate(keep); w.truncate(keep); self.over = true; self.names.push(b"...".into()) }
        }
        self.widths = Some(w); let w = self.widths.as_ref().unwrap(); let rule = w.iter().take(self.names.len()).map(|w| vec![b'-'; w.0]).collect::<Vec<_>>(); let names = self.names.clone(); self.print(names, o); self.print(rule, o);
        for r in std::mem::take(&mut self.held) { self.data(r, o) }
    }
    fn data(&mut self, mut r: Vec<Vec<u8>>, o: &mut Vec<u8>) { if self.fit.is_some() { tidy(&mut r, &self.digits) } if let (true, Some(w)) = (self.over, &self.widths) { r.truncate(w.len()) } self.print(r, o) }
    fn print(&mut self, mut cells: Vec<Vec<u8>>, o: &mut Vec<u8>) {
        let w = self.widths.as_deref().unwrap_or_default();
        if self.fit.is_some() { for (c, &(most, right)) in cells.iter_mut().zip(w) { if !right && cols(c) > most { *c = screen::cut(&String::from_utf8_lossy(c), most).into(); self.short = true } } }
        if self.fit.is_some() { line(&cells, w, cols, o) } else { line(&cells, w, chars, o) }
    }
}
fn line(cells: &[Vec<u8>], w: &[(usize, bool)], width: impl Fn(&[u8]) -> usize, o: &mut Vec<u8>) {
    for (i, c) in cells.iter().enumerate() {
        let (most, right) = w.get(i).copied().unwrap_or((0, false)); let room = most.saturating_sub(width(c)); if i > 0 { o.extend_from_slice(b"  ") }
        if right { o.resize(o.len() + room, b' ') } o.extend_from_slice(c); if !right && i + 1 < cells.len() { o.resize(o.len() + room, b' ') }
    }
    o.push(b'\n');
}
/// Characters; bytes that are no UTF-8 count one each time.
fn chars(c: &[u8]) -> usize { c.utf8_chunks().map(|p| p.valid().chars().count() + !p.invalid().is_empty() as usize).sum() }
/// Columns of a screen.
fn cols(c: &[u8]) -> usize { screen::width(&String::from_utf8_lossy(c)) }
/// For the screen: nothing `harmful`, and of calculated numbers only so many digits after the point.
fn tidy(r: &mut [Vec<u8>], digits: &[(usize, usize)]) {
    for c in r.iter_mut().filter(|c| c.iter().any(|&b| b < 32 || b >= 127)) { // a value of several lines on one, without what only moves them to the right
        let mut t = vec![]; let mut gap = None; for &b in c.iter() { if matches!(b, b' ' | b'\n' | b'\r' | b'\t') { let g = gap.get_or_insert((t.len(), false)); g.1 |= b != b' '; t.push(b' ') } else { if let Some((at, true)) = gap { t.truncate(at); if at > 0 { t.push(b' ') } } gap = None; t.push(b) } }
        if let Some((at, true)) = gap { t.truncate(at) } *c = printable(&t, true).into_owned()
    }
    for &(i, d) in digits { let Some(c) = r.get_mut(i) else { continue }; let Some(x) = std::str::from_utf8(c).ok().and_then(|t| t.parse::<f64>().ok()).filter(|x| x.abs() < 1e15) else { continue };
        let t = format!("{x:.d$}"); *c = if x != 0. && t.bytes().all(|b| matches!(b, b'0' | b'.' | b'-')) { format!("{x:.1e}") } else { t }.into() }
}
/// Digits after the point for a column of calculated numbers: about 4 in all for the largest, and at least 2 for the smallest, if that takes no more than 6 after the point; a smaller one is written as 1.2e-9. None that would all be 0.
fn digits(v: impl Iterator<Item = f64>) -> usize {
    let (mut most, mut least, mut need) = (0f64, f64::MAX, 0); for x in v.map(f64::abs).filter(|&x| x > 0.) { most = most.max(x); if x > 1e-5 { least = least.min(x) } let t = format!("{x}"); need = need.max(t.split_once('.').map_or(0, |p| p.1.len())) } if most == 0. { return 0 }
    let e = |x: f64| x.log10().floor() as i32; ((3 - e(most)).max(1).max((1 - e(least)).min(6)).min(9) as usize).min(need)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn show(fit: Option<usize>, calc: usize, rows: &[&str]) -> (String, bool, Vec<String>) { let mut t = Table::new(fit, calc); let mut o = vec![]; t.start(rows[0].split(',').map(|x| x.as_bytes()), b',', &mut o); for r in &rows[1..] { t.row(r.as_bytes(), &mut o) } t.end(&mut o); (String::from_utf8(o).unwrap(), t.short, t.gone) }
    #[test] fn in_a_window() {
        let long = format!("1,{},9", "x".repeat(70)); let r = ["a,text,last", &long, "22,y,10"]; let whole = show(None, 0, &r); assert!(whole.0.contains(&"x".repeat(70)) && !whole.1);
        let (t, short, gone) = show(Some(50), 0, &r); assert!(short && gone.is_empty() && t.lines().all(|l| l.len() == 50), "{t}"); assert!(t.contains(&format!(" 1  {}...     9\n", "x".repeat(37))), "{t}");
        let (t, _, gone) = show(Some(30), 0, &r); assert_eq!(gone, ["text", "last"]); assert_eq!(t, " a  ...\n--\n 1\n22\n"); assert_eq!(show(Some(80), 0, &["a,b", "1,中文", "2,x\ty"]).0, "a  b\n-  ----\n1  中文\n2  x y\n");
        assert_eq!(show(Some(80), 0, &["a", "\"[\n    1,\n    2\n]\n\""]).0, "a\n--------\n[ 1, 2 ]\n");
        assert_eq!(show(Some(4), 0, &["number", "123456789"]).0, "   number\n---------\n123456789\n"); assert_eq!(show(Some(80), 0, &["a,b"]).0, "a  b\n-  -\n");
    }
    #[test] fn calculated() {
        let d = |v: &[f64]| digits(v.iter().copied()); assert_eq!(d(&[1.6815493857028883]), 3); assert_eq!(d(&[423.456789, 7.123456]), 1); assert_eq!(d(&[4., 5.]), 0); assert_eq!(d(&[4., 4.5]), 1); assert_eq!(d(&[123456.789]), 1); assert_eq!(d(&[0.0123456]), 5); assert_eq!(d(&[]), 0); assert_eq!(d(&[0.]), 0); assert_eq!(d(&[1234.5678, 0.0123]), 3);
        assert_eq!(show(Some(80), 2, &["g,avg_a,std_a", "x,1.6815493857028883,", "y,12.5,0.1000000001"]).0, "g  avg_a   std_a\n-  -----  ------\nx   1.68        \ny  12.50  0.1000\n");
        assert_eq!(show(Some(80), 1, &["avg_a", "5000.25", "1e-9", "1e300"]).0, " avg_a\n------\n5000.2\n1.0e-9\n 1e300\n");
    }
}
