//! Links: a number column stored as what is left after up to three other columns of the same lines, each times a power of ten.
//! `done_us` = `free_us` + 1000 x `net_ms` leaves almost nothing. The columns are found on a sample of the rows.
//! All arithmetic wraps, in writer and reader alike, so no number is too large for it.
use super::{column::{self, Dict, Reader}, number::{self, Format}, Summary};
use crate::util::*;

const MAX_TERMS: usize = 3;
/// Opening one column opens at most this many, itself among them.
pub const MAX_OPEN: usize = 6;
/// A link must be estimated at no more than this share of the column alone. The estimate does not see repeats, so small gains are often none.
pub const MARGIN: f64 = 0.8;
/// Linked columns get a stream of their own from this size on: in the first stream every reader would have to open them.
pub const SEPARATE: usize = 8 << 10;
/// Columns with fewer or more rows are not linked. The second limit bounds memory.
const ROWS: std::ops::RangeInclusive<usize> = 32..=1 << 18;
/// A column estimated smaller than this is left alone.
const MIN_BYTES: f64 = 512.;
/// The sample: this many runs of rows, each of a quarter of the rows they stand for, but not shorter or longer than this. So small columns cost less.
const RUNS: usize = 8;
const RUN: std::ops::RangeInclusive<usize> = 16..=64;
const PART: usize = 4;
/// Rows for the first look at a pair of columns.
const LOOK: usize = 128;
/// Columns searched together.
pub const WINDOW: usize = 64;
/// How many candidates go on to the next round: as many as the column is longer than its sample, within these limits. So the work follows the size of the column.
const BEAM: std::ops::RangeInclusive<usize> = 3..=8;
/// Goes on only if the best candidate leaves at most this share of the variance.
const WORTH: f64 = 0.8;
/// Gets the real estimate only if it leaves at most this share of the column's own variance, and numbers so small that, stored in this many bits less than their
/// spread asks for (they may be spread unevenly), they would pass `MARGIN`.
const HALF: f64 = 0.5;
const SLACK: f64 = 3.;
/// Below this share the variance is taken from the rows again: differences of large sums are not exact.
const FINE: f64 = 1e-5;
/// A variance, in units of the last digit, that no further column can make much smaller.
const NOTHING: f64 = 0.1;
/// Powers of ten tried beyond the one that follows from the decimals: thousands and millions, for units such as ms and us.
const SHIFTS: [(i8, f64); 5] = [(0, 1.), (3, 1e3), (-3, 1e-3), (6, 1e6), (-6, 1e-6)];
/// Powers of ten.
const TEN: [f64; 19] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];
const MAX_POW: i8 = 18;

/// The column in this slot, times 10^`pow`, taken off or (`minus`) added.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Term { pub slot: u32, pub pow: i8, pub minus: bool }
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Terms { n: u8, t: [Term; MAX_TERMS] }
impl std::ops::Deref for Terms { type Target = [Term]; fn deref(&self) -> &[Term] { &self.t[..self.n as usize] } }
impl Terms {
    fn with(mut self, t: Term) -> Terms { self.t[self.n as usize] = t; self.n += 1; self }
    pub fn write(&self, o: &mut Vec<u8>) { o.push(self.n); for t in self.iter() { vint(o, t.slot as u64); o.push(((t.pow + MAX_POW) as u8) << 1 | t.minus as u8) } }
    pub fn read(c: &mut Cur) -> Result<Terms> {
        let n = c.u8()? as usize; if n == 0 || n > MAX_TERMS { return Err(corrupt("bad link")) } let mut q = Terms::default();
        for _ in 0..n { let slot = c.below(u32::MAX as usize)? as u32; let b = c.u8()?; let pow = (b >> 1) as i8 - MAX_POW; if pow > MAX_POW { return Err(corrupt("bad link")) } q = q.with(Term { slot, pow, minus: b & 1 == 1 }) }
        Ok(q)
    }
}

/// `y` plus (or, with `minus`, less) `x` times 10^`pow`, row by row. Negative powers round down.
fn add(y: &mut [u64], x: &[u64], pow: i8, minus: bool) {
    let mut go = |f: &dyn Fn(i64) -> i64| if minus { for (y, &x) in y.iter_mut().zip(x) { *y = y.wrapping_sub(f(x as i64) as u64) } } else { for (y, &x) in y.iter_mut().zip(x) { *y = y.wrapping_add(f(x as i64) as u64) } };
    let m = 10i64.pow(pow.unsigned_abs() as u32);
    // dividing small numbers as 32 bits is much cheaper
    match pow { 0 => go(&|x| x), 1.. => go(&|x| x.wrapping_mul(m)), _ => go(&|x| if m <= u32::MAX as i64 && x >= 0 && x <= u32::MAX as i64 { (x as u32 / m as u32) as i64 } else { x.div_euclid(m) }) }
}
/// Writer: what the column `x` of slot `t.slot` leaves of `y`.
pub fn take_off(y: &mut [u64], x: &[u64], t: &Term) { add(y, x, t.pow, !t.minus) }
/// Reader: the way back.
pub fn put_back(y: &mut [u64], x: &[u64], t: &Term) { add(y, x, t.pow, t.minus) }

/// Reader: completes the linked columns of one skeleton. `cols[slot]` is its column, all with `n` rows in `nums`; `links` is in the order of slots.
pub fn resolve(cols: &[Reader], links: &[(usize, Terms)], n: usize, nums: &mut [u64]) -> Result<()> {
    fn one(i: usize, depth: usize, done: &mut [bool], cols: &[Reader], links: &[(usize, Terms)], n: usize, nums: &mut [u64]) -> Result<()> {
        if done[i] { return Ok(()) } if depth >= MAX_OPEN { return Err(too_deep()) }
        let to = cols[links[i].0].numbers().ok_or_else(no_number)?;
        for t in links[i].1.iter() {
            let slot = t.slot as usize; let from = cols.get(slot).and_then(|c| c.numbers()).ok_or_else(no_number)?;
            if let Ok(j) = links.binary_search_by_key(&slot, |l| l.0) { one(j, depth + 1, done, cols, links, n, nums)? }
            if from == to { return Err(too_deep()) }
            let (a, b) = nums.split_at_mut(from.max(to)); if to < from { put_back(&mut a[to..to + n], &b[..n], t) } else { put_back(&mut b[..n], &a[from..from + n], t) }
        }
        done[i] = true; Ok(())
    }
    let mut done = vec![false; links.len()]; for i in 0..links.len() { one(i, 0, &mut done, cols, links, n, nums)? } Ok(())
}
pub fn too_deep() -> Error { corrupt("columns linked in a circle, or too many") }
pub fn no_number() -> Error { corrupt("a link to a column that is not of numbers") }

// ---- the search ----------------------------------------------------------------------------------------------------------
/// The numbers of the columns that links name, as many as there is room for: at most as many numbers as one column may have rows.
#[derive(Default)]
pub struct Held(Vec<(usize, Format, Vec<u64>)>);
impl Held {
    /// None if the column in `slot` does not hold numbers. `get(slot, row)` is a value's place in `src`.
    pub fn get(&mut self, src: &[u8], n: usize, slot: usize, get: &dyn Fn(usize, usize) -> (u32, u32)) -> Option<&[u64]> {
        if let Some(i) = self.0.iter().position(|h| h.0 == slot) { return Some(&self.0[i].2) }
        if (self.0.len() + 1) * n > *ROWS.end() && !self.0.is_empty() { self.0.remove(0); }
        let mut x = Vec::with_capacity(n); let f = number::parse(n, |r| get(slot, r), src, &mut x)?; self.0.push((slot, f, x)); self.0.last().map(|h| &h.2[..])
    }
    /// The same, if it is there already.
    pub fn here(&self, slot: usize) -> Option<(&Format, &[u64])> { self.0.iter().find(|h| h.0 == slot).map(|h| (&h.1, &h.2[..])) }
}
/// Working memory of the search. `work` counts the numbers it has looked at: the limit of the search is on work, never on time, so that archives are the same everywhere.
#[derive(Default)]
pub struct Finder { sample: Vec<u64>, look: Vec<f64>, cov: Vec<f64>, rest: Vec<f64>, y: Vec<u64>, pub work: usize }
/// Upper bound on `Finder`, and on the numbers of one other column while a link is written.
pub const FIND_MAX: usize = (WINDOW * (RUNS * *RUN.end() + LOOK + WINDOW * 2) + RUNS * *RUN.end() * 2 + LOOK) * 8 + (1 << 19) + (*ROWS.end() * 8);
/// A column in the search: its slot and decimals.
pub struct Col { slot: u32, decimals: i8 }

impl Finder {
    /// The links worth having between the next columns of one skeleton, from slot `*next` on: (slot, terms), without circles. `*next` is then the first slot not looked at. `get(slot, row)` is a value's place in `src`.
    /// `held` keeps the columns they name; `nums`, `dict` and `col` are room to work in.
    pub fn find(&mut self, src: &[u8], n: usize, next: &mut usize, slots: usize, get: &impl Fn(usize, usize) -> (u32, u32), held: &mut Held, nums: &mut Vec<u64>, dict: &mut Dict, col: &mut Vec<u8>) -> Vec<(u32, Terms)> {
        let cols = self.sample(src, n, next, slots, get, nums); self.links(&cols, src, n, get, held, nums, dict, col)
    }
    /// The first step of `find`: the number columns it is about. Only this has to be done in order.
    pub fn sample(&mut self, src: &[u8], n: usize, next: &mut usize, slots: usize, get: &impl Fn(usize, usize) -> (u32, u32), nums: &mut Vec<u64>) -> Vec<Col> {
        let mut cols: Vec<Col> = vec![]; self.sample.clear(); let from = std::mem::replace(next, slots); if slots < 2 || !ROWS.contains(&n) { return cols }
        let run = (n / RUNS / PART).clamp(*RUN.start(), *RUN.end()); let rows = n.min(RUNS * run);
        let row = |i: usize| if n <= RUNS * run { i } else { i / run * (n - run) / (RUNS - 1) + i % run };
        for slot in from..slots {
            let Some(f) = number::parse(rows, |i| get(slot, row(i)), src, nums) else { continue };
            if matches!(f, Format::Float { .. }) { continue } // nothing adds up with these
            if nums.iter().all(|x| *x == nums[0]) { continue }
            self.sample.extend_from_slice(nums); cols.push(Col { slot: slot as u32, decimals: f.decimals() as i8 });
            if cols.len() == WINDOW { *next = slot + 1; break }
        }
        cols
    }
    /// The second: the links between `cols`, right after `sample` gave them.
    pub fn links(&mut self, cols: &[Col], src: &[u8], n: usize, get: &impl Fn(usize, usize) -> (u32, u32), held: &mut Held, nums: &mut Vec<u64>, dict: &mut Dict, col: &mut Vec<u8>) -> Vec<(u32, Terms)> {
        let mut out = vec![]; held.0.clear(); self.window(cols, n, dict, &mut out); if out.is_empty() { return out }
        // what the sample says of a column must hold for all of it, before anything refers to it: is it stored as numbers in the end?
        let mut known: Vec<(u32, bool)> = vec![];
        let mut number = |slot: u32| {
            if let Some(k) = known.iter().find(|k| k.0 == slot) { return k.1 } let at = slot as usize;
            let mut ok = held.get(src, n, at, get).is_some_and(|x| x.iter().any(|v| *v != x[0]));
            ok &= !matches!(held.here(at), Some((Format::Float { .. }, _)));
            if ok && matches!(held.here(at), Some((Format::Varying { .. }, _))) { // the only format that text may still beat
                let mut s = Summary::default(); col.clear(); column::encode(src, n, |r| get(at, r), None, nums, dict, col, &mut s); col.clear(); ok = matches!(s.codec, column::VARYING | column::VARYING_TEXT);
            }
            known.push((slot, ok)); ok
        };
        out.retain(|(_, q)| q.iter().all(|t| number(t.slot)));
        out
    }
    /// Candidates are compared by their variance. With the covariance of every pair of columns at hand, that of `y - f x` takes three products, however many rows there are.
    fn window(&mut self, cols: &[Col], n: usize, dict: &mut Dict, out: &mut Vec<(u32, Terms)>) {
        let m = cols.len(); if m < 2 { return } let rows = self.sample.len() / m; let share = n as f64 / rows as f64;
        let Finder { sample, look, cov, rest, y, work } = self; let sample = &sample[..]; let col = |k: usize| &sample[k * rows..(k + 1) * rows];
        let most = (n / rows).clamp(*BEAM.start(), *BEAM.end()); let step = rows.div_ceil(LOOK); let few = rows.div_ceil(step); let size = few as f64;
        look.clear(); cov.clear(); cov.resize(m * m, 0.);
        for (k, c) in cols.iter().enumerate() {
            let at = look.len(); centred(col(k).iter().step_by(step), c, look);
            for j in 0..=k { let v = dot(&look[j * few..(j + 1) * few], &look[at..]) / size; cov[k * m + j] = v; cov[j * m + k] = v }
        }
        *work += m * rows + m * (m + 1) / 2 * few; y.clear(); y.resize(rows * 2, 0);
        // slots stand for places in `cols` until the end
        let mut found: Vec<(f64, usize, Terms)> = vec![];
        for (t, c) in cols.iter().enumerate() {
            let own = cov[t * m + t]; if own <= 0. { continue } let unit = TEN[c.decimals as usize]; let mut alone = 0.;
            // what is left of the column after some others: its variance, these others, and its covariance with every column
            let mut beam = vec![(own, Terms::default(), cov[t * m..(t + 1) * m].to_vec())]; let mut before = own;
            for round in 0..MAX_TERMS {
                let mut next: Vec<(f64, usize, Term)> = Vec::with_capacity(most + 1); // the best so far, best first
                for (i, (v, q, with)) in beam.iter().enumerate() { for (k, d) in cols.iter().enumerate() {
                    if k == t || q.iter().any(|y| y.slot as usize == k) { continue } let (w, g) = (with[k].abs(), cov[k * m + k]);
                    let (mut less, mut shift) = (f64::MAX, 0); for (s, f) in SHIFTS { let l = f * (f * g - 2. * w); if l < less { less = l; shift = s } }
                    let left = v + less; if next.len() == most && left >= next[most - 1].0 { continue }
                    let pow = c.decimals - d.decimals + shift; if pow.abs() > MAX_POW { continue }
                    let at = next.partition_point(|n| n.0 <= left); next.insert(at, (left, i, Term { slot: k as u32, pow, minus: with[k] < 0. })); next.truncate(most);
                } }
                *work += beam.len() * m * SHIFTS.len();
                if next.first().is_none_or(|n| n.0 > before * WORTH) { break }
                if round == 0 { alone = number::quick(col(t), &mut y[..rows], dict); *work += rows * 2; if alone * share <= MIN_BYTES { break } }
                beam = next.into_iter().map(|(mut left, i, x)| {
                    let (_, q, with) = &beam[i]; let q = q.with(x); let k = x.slot as usize;
                    let e = x.pow - c.decimals + cols[k].decimals; let f = TEN[e.unsigned_abs() as usize]; let f = if e < 0 { 1. / f } else { f }; let f = if x.minus { -f } else { f };
                    let mut with: Vec<f64> = with.iter().zip(&cov[k * m..]).map(|(a, b)| a - f * b).collect();
                    if left < own * FINE {
                        let (l, r) = y.split_at_mut(few); let pick = |to: &mut [u64], k: usize| for (a, b) in to.iter_mut().zip(col(k).iter().step_by(step)) { *a = *b };
                        pick(l, t); for x in q.iter() { pick(r, x.slot as usize); take_off(l, &r[..few], x) }
                        rest.clear(); centred(l.iter(), c, rest); left = dot(rest, rest) / size; *work += few * (q.len() + 2);
                        if round + 1 < MAX_TERMS && left * unit * unit > NOTHING { for (k, w) in with.iter_mut().enumerate() { *w = dot(rest, &look[k * few..(k + 1) * few]) / size } *work += m * few }
                    }
                    let bits = (left.max(0.).sqrt() * unit).max(1.).log2() - SLACK;
                    if left <= own * HALF && bits * rows as f64 / 8. <= alone * MARGIN {
                        let (x, y) = y.split_at_mut(rows); x.copy_from_slice(col(t)); for t in q.iter() { take_off(x, col(t.slot as usize), t) }
                        let k = number::quick(x, y, dict); *work += rows * (q.len() + 2); if k + 4. + 2. * round as f64 <= alone * MARGIN { found.push((alone - k, t, q)) }
                    }
                    (left, q, with)
                }).collect();
                before = beam.iter().fold(f64::MAX, |a, b| a.min(b.0)); if before * unit * unit <= NOTHING { break }
            }
        }
        // the largest savings first, as long as no circle comes about and no column needs too many others
        found.sort_by(|a, b| b.0.total_cmp(&a.0)); let mut links: Vec<Option<Terms>> = vec![None; m];
        for (_, t, q) in found { if links[t].is_none() { links[t] = Some(q); if !opens(t, &links) || (0..m).any(|i| links[i].is_some() && !opens(i, &links)) { links[t] = None } } }
        for (t, q) in links.iter().enumerate() { if let Some(mut q) = *q { for x in &mut q.t[..q.n as usize] { x.slot = cols[x.slot as usize].slot } out.push((cols[t].slot, q)) } }
    }
}
/// Appends the numbers as what they stand for, less their mean.
fn centred<'a>(x: impl Iterator<Item = &'a u64> + Clone, c: &Col, o: &mut Vec<f64>) {
    let min = x.clone().fold(i64::MAX, |a, &b| a.min(b as i64)) as u64; let unit = TEN[c.decimals as usize]; let at = o.len();
    o.extend(x.map(|x| x.wrapping_sub(min) as f64 / unit)); let o = &mut o[at..]; let mean = o.iter().sum::<f64>() / o.len() as f64; for x in o { *x -= mean }
}
/// The sum of products, in four parts, so that the processor can work on several at once. The order is fixed: the same result everywhere.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = [0.; 4]; let (x, y) = (a.chunks_exact(4), b.chunks_exact(4)); let rest: f64 = x.remainder().iter().zip(y.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in x.zip(y) { for i in 0..4 { s[i] += a[i] * b[i] } } s[0] + s[1] + (s[2] + s[3]) + rest
}
/// Column `i` can be opened: with `MAX_OPEN` columns at most, and without a circle.
fn opens(i: usize, links: &[Option<Terms>]) -> bool {
    let mut seen = [usize::MAX; MAX_OPEN]; let mut n = 0;
    fn visit(i: usize, links: &[Option<Terms>], path: &mut Vec<usize>, seen: &mut [usize; MAX_OPEN], n: &mut usize) -> bool {
        if path.contains(&i) { return false } if seen[..*n].contains(&i) { return true } if *n == MAX_OPEN { return false } seen[*n] = i; *n += 1;
        path.push(i); let ok = links[i].is_none_or(|q| q.iter().all(|t| visit(t.slot as usize, links, path, seen, n))); path.pop(); ok
    }
    visit(i, links, &mut vec![], &mut seen, &mut n)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The work of the search on a table of `cols` columns, per column, and the links found.
    fn work(cols: usize, rows: usize, cell: &mut dyn FnMut(usize, &[u64]) -> u64) -> (usize, usize) {
        let (mut src, mut at) = (vec![], vec![]);
        for _ in 0..rows { let mut v = vec![]; for i in 0..cols { let x = cell(i, &v); v.push(x); let from = src.len() as u32; src.extend_from_slice(x.to_string().as_bytes()); at.push((from, src.len() as u32)) } }
        let mut f = Finder::default(); let (mut next, mut links) = (0, 0);
        while next < cols { links += f.find(&src, rows, &mut next, cols, &|s, r| at[r * cols + s], &mut Held::default(), &mut vec![], &mut Dict::default(), &mut vec![]).len() }
        (f.work / cols, links)
    }
    /// A wide table must not cost more per column than a narrow one, whatever is in it. At first the look at the pairs alone was 40,000 numbers per column.
    #[test] fn bounded_work() {
        let mut r = 5u64; let mut rnd = move |n: u64| { r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (r >> 33) % n };
        for (cols, rows) in [(100, 5000), (600, 1200), (2000, 300), (3000, 80)] {
            let (w, l) = work(cols, rows, &mut |_, _| rnd(1_000_000)); assert!(w < 7_000 && l == 0, "nothing adds up, {cols} x {rows}: {w}, {l} links");
            let (w, l) = work(cols, rows, &mut |i, v| if i % 3 == 2 { v[i - 1] + v[i - 2] } else { rnd(1_000_000_000) }); assert!(w < 15_000 && (rows < 200 || l > cols / 4), "sums, {cols} x {rows}: {w}, {l} links");
            let mut base = 0; let (w, _) = work(cols, rows, &mut |i, _| { if i == 0 { base = rnd(1 << 31) << 20 } base + rnd(10_000) }); assert!(w < if rows < 2000 { 50_000 } else { 110_000 }, "every column like every other, {cols} x {rows}: {w}");
        }
    }
}
