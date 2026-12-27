//! Columns whose values are numbers written in one regular way. Two choices, independent of each other:
//! the *format*, how a number becomes text again; and the *form*, how the numbers themselves are stored.
use super::column::{chars, digits, number, planes, read_planes, skip_planes, Dict, DOT, MAX_KEYS, MINUS};
use super::float;
use crate::util::*;

/// How the numbers of a column are written.
#[derive(Debug, PartialEq, Clone)]
pub enum Format {
    /// A fixed number of decimals.
    Decimal(u8),
    /// A fixed number of digits, with zeros in front.
    Digits(u8),
    /// A fixed text with digits in it, such as `05.123456`; a 0 byte stands for a digit.
    Pattern(Vec<u8>),
    /// Decimals of varying length. The number is scaled to `most` decimals; how many a value had follows from the zeros at its end, but
    /// never fewer than `least`. The rows where that is wrong, or that hold something else, are listed.
    Varying { most: u8, least: u8, odd: Vec<Odd> },
    /// 32-bit numbers printed as 64-bit ones, and the rows that are something else.
    Float { look: super::float::Look, odd: Vec<Odd> },
    /// Times of one look (`clock.rs`).
    Clock(Vec<u8>),
}
/// A row whose decimals do not follow the rule; or, with `NOT_A_NUMBER`, one that holds this text (start and end in the source).
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Odd { pub row: u32, pub decimals: u8, pub text: (u32, u32) }
pub const NOT_A_NUMBER: u8 = 255;
pub const MAX_PATTERN: usize = 40;
/// At most one row in this many may be odd.
const ODD_SHARE: usize = 8;
/// Of the odd ones, at most one row in this many may hold no number at all.
const TEXT_SHARE: usize = 20;
const LARGEST: u64 = 1 << 60;

/// Reads all values as numbers into `x` (cleared first), if one format fits them.
pub fn parse<'a>(n: usize, get: impl Fn(usize) -> (u32, u32), src: &'a [u8], x: &mut Vec<u64>) -> Option<Format> {
    let text = |i: usize| -> &'a [u8] { let (a, b) = get(i); &src[a as usize..b as usize] };
    if let Some(f) = floats(n, &get, src, x) { return Some(f) }
    let mut all = |f: &dyn Fn(&[u8]) -> Option<i64>| { x.clear(); (0..n).all(|i| f(text(i)).map(|v| x.push(v as u64)).is_some()) };
    let first = text(0); let has_digit = first.iter().any(|c| c.is_ascii_digit());
    if let Some((_, d)) = number(first) { if all(&|t| number(t).filter(|v| v.1 == d).map(|v| v.0)) { return Some(Format::Decimal(d)) } }
    if has_digit && first.len() <= 18 && first.iter().all(|c| c.is_ascii_digit()) { let w = first.len(); if all(&|t| digits(t, w)) { return Some(Format::Digits(w as u8)) } }
    if has_digit && first.len() <= MAX_PATTERN && !first.contains(&0) { if let Some(p) = pattern(n, &text) { if all(&|t| Some(digits_at(&p, t))) { return Some(Format::Pattern(p)) } } }
    varying(n, &get, src, x)
}
/// The text all values share, with a 0 for every digit; digits at the start that never change stay text.
fn pattern<'a>(n: usize, text: &impl Fn(usize) -> &'a [u8]) -> Option<Vec<u8>> {
    let first = text(0); let l = first.len(); let mut change = [0u8; MAX_PATTERN]; let mut digit = [false; MAX_PATTERN];
    for (d, c) in digit.iter_mut().zip(first) { *d = c.is_ascii_digit() }
    for i in 1..n {
        let t = text(i); if t.len() != l { return None }
        for p in 0..l { let c = t[p]; if c != first[p] { if !digit[p] || !c.is_ascii_digit() { return None } change[p] = 1 } }
    }
    let from = change.iter().position(|&c| c != 0)?; let p: Vec<u8> = (0..l).map(|p| if p >= from && digit[p] { 0 } else { first[p] }).collect();
    if p.iter().filter(|&&c| c == 0).count() > 18 { None } else { Some(p) }
}
fn digits_at(p: &[u8], t: &[u8]) -> i64 { p.iter().zip(t).fold(0, |a, (&p, &c)| if p == 0 { a * 10 + (c - b'0') as i64 } else { a }) }

fn varying(n: usize, get: &impl Fn(usize) -> (u32, u32), src: &[u8], x: &mut Vec<u64>) -> Option<Format> {
    x.clear(); let mut decimals = Vec::with_capacity(n); let (mut most, mut least, mut texts) = (0, u8::MAX, 0);
    for i in 0..n {
        let (a, b) = get(i);
        match number(&src[a as usize..b as usize]) {
            Some((v, d)) => { most = most.max(d); least = least.min(d); x.push(v as u64); decimals.push(d) }
            None => { texts += 1; if texts * TEXT_SHARE > n { return None } x.push(0); decimals.push(NOT_A_NUMBER) }
        }
    }
    let (mut odd, mut last) = (vec![], 0);
    for (i, (x, &d)) in x.iter_mut().zip(&decimals).enumerate() {
        if d == NOT_A_NUMBER { odd.push(Odd { row: i as u32, decimals: d, text: get(i) }) } // the number before stands in
        else {
            let v = *x as i64; // after scaling, `decimals_of` finds d again unless the last digit was a 0 already
            if d > least && v % 10 == 0 { odd.push(Odd { row: i as u32, decimals: d, text: (0, 0) }) }
            last = v.checked_mul(10i64.pow((most - d) as u32)).filter(|v| v.unsigned_abs() <= LARGEST)?;
        }
        if odd.len() * ODD_SHARE > n { return None }
        *x = last as u64;
    }
    Some(Format::Varying { most, least, odd })
}
/// Of so many rows one at least must be a 32-bit number, and in all 16: a list with prices may have many empty cells.
const FLOAT_SHARE: usize = 8;
/// 32-bit numbers as their bits. Only a column with a long decimal among its first values is looked at.
fn floats(n: usize, get: &impl Fn(usize) -> (u32, u32), src: &[u8], x: &mut Vec<u64>) -> Option<Format> {
    let text = |i: usize| { let (a, b) = get(i); &src[a as usize..b as usize] }; let style = (0..n).step_by((n / 16).max(1)).filter(|&i| float::long(text(i))).find_map(|i| float::read(text(i)))?.1;
    x.clear(); let (mut odd, mut long) = (vec![], 0);
    for i in 0..n {
        let t = text(i); match float::read(t).filter(|f| f.1 == style || { let mut o = [b'0'; float::ROOM]; let n = float::print(f.0, style, &mut o); &o[..n] == t }).map(|f| float::rank(f.0)).filter(|&r| r != 0 || t[0] != b'-') {
            Some(r) => { x.push(r as u64); long += float::long(t) as usize }
            None => { odd.push(Odd { row: i as u32, decimals: NOT_A_NUMBER, text: get(i) }); if i == 511 && odd.len() > 500 { return None } }
        }
    }
    if x.len() < 16.max(n / FLOAT_SHARE) || long * 2 < x.len() { return None } Some(Format::Float { look: float::Look { style, decimals: None }, odd })
}
/// The same numbers as short decimals, if all have one that is exact enough.
pub fn shorten(x: &[u64]) -> Option<(Vec<u64>, u8)> {
    let v = x.iter().map(|&x| float::short(float::from_rank(x as i64))).collect::<Option<Vec<_>>>()?; let most = v.iter().map(|x| x.1).max()?;
    let v = v.into_iter().map(|(n, d)| n.checked_mul(10i64.pow((most - d) as u32)).filter(|n| (*n as f64).abs() <= float::WHOLE).map(|n| n as u64)).collect::<Option<Vec<_>>>()?; Some((v, most))
}
/// The number without the zeros at its end, and how many decimals are left.
#[inline] pub fn decimals_of(mut x: i64, most: u8, least: u8) -> (i64, u8) { let mut d = most; while d > least && x % 10 == 0 { x /= 10; d -= 1 } (x, d) }

impl Format {
    /// Kinds of characters and longest value; `min` and `max` are the numbers' range.
    pub fn looks(&self, src: &[u8], min: i64, longest: u32) -> (u16, u32) {
        let minus = if min < 0 { MINUS } else { 0 };
        match self {
            Format::Decimal(d) => (1 | minus | if *d > 0 { DOT } else { 0 }, longest), Format::Digits(w) => (1, *w as u32),
            Format::Pattern(p) => (p.iter().fold(1, |a, &c| if c == 0 { a } else { a | chars(&[c]) }), p.len() as u32),
            Format::Float { odd, .. } => (odd.iter().fold(1 | DOT | minus, |a, o| a | chars(&src[o.text.0 as usize..o.text.1 as usize])), longest),
            Format::Clock(look) => (super::clock::kinds(look), longest),
            Format::Varying { odd, .. } => (odd.iter().fold(1 | DOT | minus, |a, o| a | chars(&src[o.text.0 as usize..o.text.1 as usize])), longest),
        }
    }
    /// Digits after the point: the number stands for itself / 10^this.
    pub fn decimals(&self) -> u8 {
        match self {
            Format::Decimal(d) => *d, Format::Digits(_) => 0, Format::Varying { most, .. } => *most,
            Format::Float { .. } => 0,
            Format::Clock(_) => 0,
            Format::Pattern(p) => p.iter().rposition(|&c| c == b'.').filter(|&k| p[k + 1..].iter().all(|&c| c == 0)).map_or(0, |k| (p.len() - 1 - k) as u8),
        }
    }
    pub fn write(&self, src: &[u8], o: &mut Vec<u8>) {
        match self {
            Format::Decimal(x) | Format::Digits(x) => o.push(*x),
            Format::Pattern(p) => { o.push(p.len() as u8); o.extend_from_slice(p) }
            Format::Varying { most, least, odd } => { o.push(*most); o.push(*least); write_odd(odd, src, o) }
            Format::Float { look, odd } => { look.write(o); write_odd(odd, src, o) }
            Format::Clock(look) => { o.push(look.len() as u8); o.extend_from_slice(look) }
        }
    }
}
pub fn write_odd(odd: &[Odd], src: &[u8], o: &mut Vec<u8>) {
    vint(o, odd.len() as u64); let mut at = 0;
    for x in odd { vint(o, (x.row - at) as u64); at = x.row; o.push(x.decimals); if x.decimals == NOT_A_NUMBER { vint(o, (x.text.1 - x.text.0) as u64); o.extend_from_slice(&src[x.text.0 as usize..x.text.1 as usize]) } }
}
/// The odd rows of a column being read: row, decimals, text.
pub type OddRows<'a> = Vec<(u32, u8, &'a [u8])>;
/// Reads what `Format::Varying` wrote.
pub fn read_varying<'a>(c: &mut Cur<'a>, n: usize) -> Result<(u8, u8, OddRows<'a>)> {
    let (most, least) = (c.u8()?, c.u8()?); if most > 18 || least > most { return Err(corrupt("bad number format")) }
    Ok((most, least, read_odd(c, n, n / ODD_SHARE, least, most)?))
}
/// In a column that has no numbers for its odd rows, one of these stands among the numbers instead: `ODD`, and the place and length of the text in the list of odd rows. The numbers there are smaller.
pub const ODD: u64 = 1 << 61;
const PLACE: u32 = 30;
/// The text of such a row.
#[inline] pub fn odd_text(list: &[u8], x: u64) -> Result<&[u8]> { let part = |x: u64| x as usize & ((1 << PLACE) - 1); let from = part(x >> PLACE); list.get(from..from + part(x)).ok_or_else(|| corrupt("bad row number")) }
/// The odd rows of such a column, and then its numbers: afterwards there is one for each of the `n` rows. Returns the list.
pub fn read_with_odd<'a>(c: &mut Cur<'a>, n: usize, nums: &mut Vec<u64>) -> Result<&'a [u8]> {
    let (k, list) = odd_list(c, n)?; let at = nums.len(); nums.resize(at + k, 0); read(c, n - k, nums)?; let v = &mut nums[at..]; let (mut c, mut row) = (Cur(list), 0); // the numbers move forward to their rows
    for i in 0..k {
        let gap = c.below(n)?; let to = row + gap - (i > 0 && gap > 0) as usize; if i > 0 && gap == 0 || to - i > n - k { return Err(corrupt("bad row number")) } let ahead = k - i; // four at once, mostly too many: that is faster than to see how many
        if let (4.., Some(x)) = (ahead, v.get(row + ahead..row + ahead + 4)) { let x: [u64; 4] = x.try_into().unwrap(); v[row..row + 4].copy_from_slice(&x); row += 4 } for r in row..to { v[r] = v[r + ahead] }
        c.u8()?; let l = c.below(list.len())?; v[to] = ODD | ((list.len() - c.0.len()) as u64) << PLACE | l as u64; c.take(l)?; row = to + 1;
    }
    Ok(list)
}
/// How many odd rows there are, and their list.
fn odd_list<'a>(c: &mut Cur<'a>, n: usize) -> Result<(usize, &'a [u8])> {
    let k = c.below(n.saturating_sub(1))?; let all = c.0; for _ in 0..k { c.vint()?; if c.u8()? != NOT_A_NUMBER { return Err(corrupt("bad number format")) } let l = c.below(c.0.len())?; c.take(l)?; } Ok((k, &all[..all.len() - c.0.len()]))
}
pub fn skip_with_odd(c: &mut Cur, n: usize) -> Result<()> { let k = odd_list(c, n)?.0; skip(c, n - k) }
/// Up to `limit` odd rows of `n`; their decimals must be within `least..=most`.
pub fn read_odd<'a>(c: &mut Cur<'a>, n: usize, limit: usize, least: u8, most: u8) -> Result<OddRows<'a>> {
    let k = c.below(limit)?; let mut odd = Vec::with_capacity(k); let mut row = 0;
    for i in 0..k {
        let gap = c.below(n)?; row += gap; if row >= n || (i > 0 && gap == 0) { return Err(corrupt("bad row number")) }
        let d = c.u8()?; let t = if d == NOT_A_NUMBER { let l = c.below(c.0.len())?; c.take(l)? } else if (least..=most).contains(&d) { &[][..] } else { return Err(corrupt("bad number format")) };
        odd.push((row as u32, d, t));
    }
    Ok(odd)
}
pub fn read_pattern<'a>(c: &mut Cur<'a>) -> Result<&'a [u8]> { let l = c.below(MAX_PATTERN)?; c.take(l) }

// ---- forms ---------------------------------------------------------------------------------------------------------------
pub const PLAIN: u8 = 0;
pub const DELTA: u8 = 1;
/// Distance from the smallest.
const ABOVE: u8 = 2;
/// Difference from the difference before.
const DELTA2: u8 = 3;
/// `ABOVE` and `DELTA`, with a common factor taken out.
const FACTOR: u8 = 4;
const FACTOR_DELTA: u8 = 5;
/// The different values, sorted, and for each row which of them.
const LIST: u8 = 6;
/// Distance from the largest number so far: for numbers given out one after another, new ones and old ones mixed. Before the first row that is the first number less one, which is written in front.
const TOP: u8 = 7;
/// Shorter columns are not tried as a list.
const MIN_LIST: usize = 32;
/// Longer columns are judged by a part of their rows.
const SAMPLED: usize = 1024;

/// The form with the smallest estimated size, and what it needs.
pub struct Choice { pub form: u8, pub cost: f64, pub min: i64, factor: u64, keys: Vec<i64> }

/// The numbers `x` as `form` stores them.
fn fill(form: u8, x: &[u64], min: i64, factor: u64, y: &mut [u64]) {
    let v = |i: usize| x[i] as i64; let n = x.len();
    let delta = |y: &mut [u64], v: &dyn Fn(u64) -> i64| { let mut p = 0; for (y, &a) in y.iter_mut().zip(x) { let a = v(a); *y = zig(a.wrapping_sub(p)); p = a } };
    match form {
        PLAIN => for (y, &a) in y.iter_mut().zip(x) { *y = zig(a as i64) },
        DELTA => { y[0] = zig(v(0)); for i in 1..n { y[i] = zig(v(i).wrapping_sub(v(i - 1))) } }
        ABOVE => for (y, &a) in y.iter_mut().zip(x) { *y = (a as i64).wrapping_sub(min) as u64 },
        DELTA2 => { let (mut p, mut d) = (0i64, 0i64); for (y, &a) in y.iter_mut().zip(x) { let e = (a as i64).wrapping_sub(p); *y = zig(e.wrapping_sub(d)); d = e; p = a as i64 } }
        TOP => { let mut top = v(0).wrapping_sub(1); for (y, &a) in y.iter_mut().zip(x) { *y = zig((a as i64).wrapping_sub(top)); top = top.max(a as i64) } }
        FACTOR => for (y, &a) in y.iter_mut().zip(x) { *y = (a as i64).wrapping_sub(min) as u64 / factor },
        _ => delta(y, &|a| ((a as i64).wrapping_sub(min) as u64 / factor) as i64),
    }
}
fn gcd(mut a: u64, mut b: u64) -> u64 { while b > 0 { (a, b) = (b, a % b) } a }

/// `y` is room for as many numbers as `x`. Afterwards it holds them in the chosen form.
pub fn choose(x: &[u64], y: &mut [u64], dict: &mut Dict) -> Choice { choose_from(x, y, dict, false) }
/// `given`: the numbers may have been given out one after another.
pub fn choose_from(x: &[u64], y: &mut [u64], dict: &mut Dict, given: bool) -> Choice {
    let min = x.iter().fold(i64::MAX, |a, &b| a.min(b as i64));
    let mut factor = 0; for &a in x { factor = gcd((a as i64).wrapping_sub(min) as u64, factor); if factor == 1 { break } }
    let mut best = Choice { form: PLAIN, cost: f64::MAX, min, factor, keys: vec![] };
    let head = |x: u64| (64 - (x | 1).leading_zeros() as usize).div_ceil(7) as f64;
    let forms: &[u8] = if factor > 1 { &[PLAIN, DELTA, FACTOR, FACTOR_DELTA] } else { &[PLAIN, DELTA, ABOVE, DELTA2] };
    // long columns are judged by a quarter of their rows, in runs, so that differences stay what they are
    let n = x.len(); let run = 128.max(n / 32); let mut some = vec![];
    let look = if n >= SAMPLED { for r in x.chunks(run * 4) { some.extend_from_slice(&r[..run.min(r.len())]) } &some[..] } else { x };
    let share = n as f64 / look.len() as f64;
    for &f in forms.iter().chain(given.then_some(&TOP)) {
        let y = &mut y[..look.len()]; fill(f, look, min, factor, y);
        let k = cost(y, share, &mut dict.counts) * if matches!(f, ABOVE | FACTOR) { 1. } else { SIGNED } + match f { PLAIN | DELTA => 0., DELTA2 => 1., ABOVE => 1. + head(zig(min)), _ => 1. + head(zig(min)) + head(factor) };
        if k < best.cost { best.cost = k; best.form = f }
    }
    // a list of the values: first on the same rows, then on all
    let mut list = |x: &[u64], share: f64, best: f64| {
        let keys = dict.numbers(x, &mut y[..x.len()])?; let mut d: Vec<u64> = keys.iter().scan(0, |p, &k| { let d = zig(k.wrapping_sub(*p)); *p = k; Some(d) }).collect(); d.rotate_left(1); // the first is unlike the others
        let k = cost(&y[..x.len()], share, &mut dict.counts) + cost(&d, 1., &mut dict.counts) + 3.; if k < best { Some((k, keys)) } else { None }
    };
    if n >= MIN_LIST && (n < SAMPLED || list(look, share, best.cost).is_some()) { if let Some((k, keys)) = list(x, 1., best.cost) { return Choice { form: LIST, cost: k, keys, ..best } } }
    fill(best.form, x, min, factor, y); if best.form == TOP { best.min = (x[0] as i64).wrapping_sub(1) }
    best
}

/// The smaller estimate of two forms only, for comparing many candidates.
pub fn quick(x: &[u64], y: &mut [u64], dict: &mut Dict) -> f64 {
    let min = x.iter().fold(i64::MAX, |a, &b| a.min(b as i64)); fill(ABOVE, x, min, 1, y); let a = cost(y, 1., &mut dict.counts); fill(DELTA, x, min, 1, y); a.min(cost(y, 1., &mut dict.counts) * SIGNED)
}

impl Choice {
    /// `named`: with the byte that says which form it is.
    pub fn write(&self, y: &[u64], named: bool, o: &mut Vec<u8>) {
        if named { o.push(self.form) }
        match self.form {
            FACTOR | FACTOR_DELTA => { vint(o, self.factor); vint(o, zig(self.min)) }
            ABOVE | TOP => vint(o, zig(self.min)),
            LIST => { vint(o, self.keys.len() as u64); let mut p = 0; planes(o, &self.keys.iter().map(|&k| { let d = zig(k.wrapping_sub(p)); p = k; d }).collect::<Vec<_>>()) }
            _ => {}
        }
        planes(o, y);
    }
}
/// Moves past the numbers of a column.
pub fn skip(c: &mut Cur, n: usize) -> Result<()> {
    match c.u8()? { PLAIN | DELTA | DELTA2 => {} ABOVE | TOP => { c.vint()?; } FACTOR | FACTOR_DELTA => { c.vint()?; c.vint()?; } LIST => { let k = c.below(MAX_KEYS)?; skip_planes(c, k)? } _ => return Err(corrupt("bad number form")) }
    skip_planes(c, n)
}
/// Appends the `n` numbers of a column to `nums`.
pub fn read(c: &mut Cur, n: usize, nums: &mut Vec<u64>) -> Result<()> {
    let at = nums.len();
    match c.u8()? {
        PLAIN => { read_planes(c, n, nums)?; for x in &mut nums[at..] { *x = unzig(*x) as u64 } }
        DELTA => { read_planes(c, n, nums)?; sum(&mut nums[at..]) }
        DELTA2 => { read_planes(c, n, nums)?; let (mut p, mut d) = (0i64, 0i64); for x in &mut nums[at..] { d = d.wrapping_add(unzig(*x)); p = p.wrapping_add(d); *x = p as u64 } }
        ABOVE => { let m = unzig(c.vint()?); read_planes(c, n, nums)?; for x in &mut nums[at..] { *x = x.wrapping_add(m as u64) } }
        TOP => { let mut top = unzig(c.vint()?); read_planes(c, n, nums)?; for x in &mut nums[at..] { let a = top.wrapping_add(unzig(*x)); top = top.max(a); *x = a as u64 } }
        f @ (FACTOR | FACTOR_DELTA) => {
            let g = c.vint()?; let m = unzig(c.vint()?) as u64; read_planes(c, n, nums)?;
            if f == FACTOR_DELTA { sum(&mut nums[at..]) }
            for x in &mut nums[at..] { *x = x.wrapping_mul(g).wrapping_add(m) }
        }
        LIST => {
            let k = c.below(MAX_KEYS)?; let mut keys = vec![]; read_planes(c, k, &mut keys)?; sum(&mut keys); read_planes(c, n, nums)?;
            for x in &mut nums[at..] { *x = *keys.get(*x as usize).ok_or_else(|| corrupt("bad dictionary id"))? }
        }
        _ => return Err(corrupt("bad number form")),
    }
    Ok(())
}
/// Differences back to numbers.
pub fn sum(v: &mut [u64]) { let mut a = 0i64; for x in v { a = a.wrapping_add(unzig(*x)); *x = a as u64 } }

// ---- the estimate --------------------------------------------------------------------------------------------------------
/// Numbers with a sign bit come out about this much larger than estimated, against `ABOVE`. Without this the choice loses 1% on csv.
const SIGNED: f64 = 1.05;
/// Estimated packed size of numbers stored as byte planes: per plane the bytes' entropy, and a fixed cost for its table.
pub fn cost(v: &[u64], share: f64, h: &mut Counts) -> f64 {
    let (any, all) = v.iter().fold((0, u64::MAX), |(a, b), &x| (a | x, b & x)); let w = (71 - (any | 1).leading_zeros() as usize) / 8;
    (0..w).map(|k| if (any ^ all) >> (8 * k) & 255 == 0 { SAME } else { h.cost(v.iter().map(|x| (x >> (8 * k)) as u8), share) }).sum()
}
/// A plane that holds one byte value only.
const SAME: f64 = 6.;
/// How often each byte occurs; all zero between uses.
pub struct Counts([u32; 256]);
impl Default for Counts { fn default() -> Self { Counts([0; 256]) } }
impl Counts {
    pub fn cost(&mut self, v: impl ExactSizeIterator<Item = u8> + Clone, share: f64) -> f64 {
        let n = v.len(); let h = &mut self.0; for c in v.clone() { h[c as usize] += 1 }
        let table = &*LOG; let log = |k: u32| table.get(k as usize).copied().unwrap_or_else(|| k as f64 * (k as f64).log2());
        let (mut bits, mut kinds) = (log(n as u32), 0u32);
        if n < 200 { for c in v { let k = &mut h[c as usize]; kinds += (*k > 0) as u32; bits -= table[*k as usize]; *k = 0 } }
        else if n < table.len() { for k in h.iter_mut() { kinds += (*k > 0) as u32; bits -= table[*k as usize]; *k = 0 } } // no branch to guess: twice as fast; a count of 0 takes nothing off
        else { for k in h { if *k > 0 { kinds += 1; bits -= log(*k); *k = 0 } } }
        if kinds <= 1 { SAME } else { bits / 8. * share + kinds as f64 * 0.6 + 8. }
    }
}
/// k log2 k
static LOG: std::sync::LazyLock<Vec<f64>> = std::sync::LazyLock::new(|| (0..4096u32).map(|k| k as f64 * (k.max(1) as f64).log2()).collect());
