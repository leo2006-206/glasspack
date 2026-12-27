//! Column encodings: constant, numbers (`number.rs`), dictionary, text. Numbers are stored as byte planes, in the form with the smallest
//! estimated size.
use super::{ids::Table, link::{self, Terms}, number::{self, Format, OddRows}, Summary};
use super::float;
use super::clock;
use crate::util::*;

pub const CONST: u8 = 16;
pub const INT: u8 = 17; // integer, or decimal with a fixed number of decimals
pub const INT_DELTA: u8 = 18;
pub const DIGITS: u8 = 19; // same number of digits everywhere, zeros in front allowed
pub const DIGITS_DELTA: u8 = 20;
pub const DICT: u8 = 21;
pub const TEXT: u8 = 22;
// Numbers with a byte for their form (`number::Choice`). 17 to 20 are the two oldest forms without it.
pub const NUMBER: u8 = 23; // written like INT
pub const PADDED: u8 = 24; // written like DIGITS
pub const PATTERN: u8 = 25; // digits in a fixed text
pub const VARYING: u8 = 26; // decimals of varying length
pub const VARYING_TEXT: u8 = 27; // the same, with a few rows that are not numbers
/// 28 to 32: 23 to 27 with a link. After the format come the other columns (`link::Terms`), then what they leave, in any form.
const LINKED: u8 = 5;
pub const HEX: u8 = 33; // ids: which one of the block's table (`ids.rs`)
pub const CLOCK: u8 = 34; // times of one look, as seconds or parts of them
pub const FLOAT: u8 = 35; // 32-bit numbers printed as 64-bit ones, perhaps with other rows between them
/// The values of this slot stand in a column of the block (`share.rs`); its number follows.
pub const SHARED: u8 = 36;
/// The step without the link.
pub fn unlinked(codec: u8) -> u8 { if linked(codec) { codec - LINKED } else { codec } }
pub fn linked(codec: u8) -> bool { (NUMBER + LINKED..=VARYING_TEXT + LINKED).contains(&codec) }
/// This column's slot, and the columns to take off, if any: `get(slot, row)` is a value's place in the source, `held` the numbers read so far.
pub struct Link<'a> { pub slot: usize, pub terms: Option<&'a Terms>, pub get: &'a dyn Fn(usize, usize) -> (u32, u32), pub held: &'a mut link::Held }

/// Character kinds for summaries, one bit each. The quote and the backslash are alone: without them CSV and JSON values need no parsing.
pub const CHARS: [u16; 256] = {
    let (mut t, mut i) = ([0u16; 256], 0);
    while i < 256 {
        let c = i as u8;
        t[i] = match c {
            b'0'..=b'9' => 1, b'a'..=b'f' => 2, b'g'..=b'z' => 4, b'A'..=b'F' => 8, b'G'..=b'Z' => 16, b'_' => 32, b'-' => MINUS, b'.' => DOT, b':' => 256, b'/' => 512,
            b'"' => QUOTE, b'\\' => BACKSLASH, b' ' => 4096, 33..=126 => 8192, 128.. => 1 << 14, _ => 1 << 15,
        };
        i += 1;
    }
    t
};
pub const MINUS: u16 = 64;
pub const DOT: u16 = 128;
pub const QUOTE: u16 = 1024;
pub const BACKSLASH: u16 = 2048;
pub fn chars(b: &[u8]) -> u16 { b.iter().fold(0, |a, &c| a | CHARS[c as usize]) }

/// Decimal text -> (scaled integer, decimals), only if printing it back gives the same bytes.
#[inline] pub fn number(t: &[u8]) -> Option<(i64, u8)> {
    let (neg, d) = match t { [b'-', r @ ..] => (true, r), _ => (false, t) };
    if d.is_empty() || d.len() > 18 { return None }
    let (mut x, mut dot) = (0i64, usize::MAX);
    for (i, &c) in d.iter().enumerate() {
        let k = c.wrapping_sub(b'0');
        if k < 10 { x = x * 10 + k as i64 } else if c == b'.' && dot == usize::MAX && i > 0 && i + 1 < d.len() { dot = i } else { return None }
    }
    let whole = dot.min(d.len());
    if (whole > 1 && d[0] == b'0') || (neg && x == 0) { return None }
    Some((if neg { -x } else { x }, if dot == usize::MAX { 0 } else { (d.len() - 1 - dot) as u8 }))
}
#[inline] pub fn digits(t: &[u8], width: usize) -> Option<i64> {
    if t.len() != width { return None }
    let mut x = 0i64;
    for &c in t { let k = c.wrapping_sub(b'0'); if k > 9 { return None } x = x * 10 + k as i64 }
    Some(x)
}

/// Byte planes: all lowest bytes, then all second bytes, ... as many as the largest value needs.
pub fn planes(o: &mut Vec<u8>, v: &[u64]) {
    let all = v.iter().fold(0, |a, b| a | b);
    let w = (71 - (all | 1).leading_zeros() as usize) / 8;
    o.push(w as u8);
    let (at, n) = (o.len(), v.len());
    o.resize(at + w * n, 0);
    for (k, d) in o[at..].chunks_exact_mut(n.max(1)).enumerate() { for (d, x) in d.iter_mut().zip(v) { *d = (x >> (8 * k)) as u8 } }
}
pub fn skip_planes(c: &mut Cur, n: usize) -> Result<()> { let w = c.u8()? as usize; if w > 8 { return Err(corrupt("bad column width")) } c.take(w * n)?; Ok(()) }
/// Appends `n` values to `out`.
pub fn read_planes(c: &mut Cur, n: usize, out: &mut Vec<u64>) -> Result<()> {
    let w = c.u8()? as usize; if w == 0 || w > 8 { return Err(corrupt("bad column width")) }
    let d = c.take(w * n)?;
    out.extend(d[..n].iter().map(|&x| x as u64));
    let at = out.len() - n;
    for k in 1..w { for (x, &b) in out[at..].iter_mut().zip(&d[k * n..(k + 1) * n]) { *x |= (b as u64) << (8 * k) } }
    Ok(())
}

pub const MAX_KEYS: usize = 1 << 16;
/// Dictionary builder: open addressing, cleared by touching only what was used.
#[derive(Default)]
pub struct Dict { slots: Vec<u32>, keys: Vec<(u32, u32, u64)>, pub counts: number::Counts }
#[inline] pub fn hash(b: &[u8]) -> u64 {
    const K: u64 = 0x9E3779B97F4A7C15;
    let mix = |h: u64, w: u64| { let x = (h ^ w).wrapping_mul(K); x ^ (x >> 32) };
    let n = b.len(); let mut h = (n as u64).wrapping_mul(K);
    let word = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    if n >= 8 { let mut i = 0; while i + 8 < n { h = mix(h, word(i)); i += 8 } return mix(h, word(n - 8)) }
    if n >= 4 { let w = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as u64; return mix(h, w(0) | w(n - 4) << 32) }
    if n > 0 { return mix(h, b[0] as u64 | (b[n / 2] as u64) << 8 | (b[n - 1] as u64) << 16) }
    h
}
impl Dict {
    fn clear(&mut self) {
        if self.slots.is_empty() { self.slots = vec![0; MAX_KEYS * 2]; self.keys.reserve_exact(MAX_KEYS + 1) }
        let mask = self.slots.len() - 1;
        if self.keys.len() > MAX_KEYS / 8 { self.slots.fill(0) }
        else { for i in 0..self.keys.len() { let mut p = self.keys[i].2 as usize & mask; while self.slots[p] != 0 { self.slots[p] = 0; p = (p + 1) & mask } } }
        self.keys.clear();
    }
    #[inline] fn id(&mut self, src: &[u8], (a, b): (u32, u32)) -> u32 {
        let t = &src[a as usize..b as usize]; let h = hash(t); let mask = self.slots.len() - 1; let mut p = h as usize & mask;
        loop {
            let s = self.slots[p];
            if s == 0 { self.keys.push((a, b, h)); self.slots[p] = self.keys.len() as u32; return self.keys.len() as u32 - 1 }
            let k = self.keys[s as usize - 1];
            if k.2 == h && &src[k.0 as usize..k.1 as usize] == t { return s - 1 }
            p = (p + 1) & mask;
        }
    }
    /// The different numbers in `x`, sorted, if there are few enough; `y` then says which of them each one is.
    pub fn numbers(&mut self, x: &[u64], y: &mut [u64]) -> Option<Vec<i64>> {
        self.clear(); let (limit, mask) = (most_keys(x.len()), self.slots.len() - 1);
        for (i, (&v, y)) in x.iter().zip(y.iter_mut()).enumerate() {
            let h = v.wrapping_mul(0x9E3779B97F4A7C15); let h = h ^ (h >> 32); let (a, b) = (v as u32, (v >> 32) as u32); let mut p = h as usize & mask;
            *y = loop {
                let s = self.slots[p];
                if s == 0 { self.keys.push((a, b, h)); self.slots[p] = self.keys.len() as u32; break self.keys.len() as u64 - 1 }
                let k = self.keys[s as usize - 1]; if (k.0, k.1) == (a, b) { break s as u64 - 1 }
                p = (p + 1) & mask;
            };
            if self.keys.len() > limit || (i == 1023 && self.keys.len() > 896) { return None }
        }
        let mut keys: Vec<(i64, u32)> = self.keys.iter().enumerate().map(|(i, k)| ((k.0 as u64 | (k.1 as u64) << 32) as i64, i as u32)).collect(); keys.sort_unstable();
        let mut place = vec![0u32; keys.len()]; for (new, k) in keys.iter().enumerate() { place[k.1 as usize] = new as u32 }
        for y in y { *y = place[*y as usize] as u64 }
        Some(keys.into_iter().map(|k| k.0).collect())
    }
}
/// Upper bound on `Dict`, with the lists `numbers` makes.
pub const DICT_MAX: usize = MAX_KEYS * (2 * 4 + 16 + 40) + 4096;
/// A list of values pays only if they repeat.
fn most_keys(n: usize) -> usize { (n / 3).min(MAX_KEYS) }

/// Encodes the `n` values `get(0..n)` of `src`, appending to `o`; fills in the summary, including the codec.
pub fn encode(src: &[u8], n: usize, get: impl Fn(usize) -> (u32, u32), link: Option<Link>, nums: &mut Vec<u64>, dict: &mut Dict, o: &mut Vec<u8>, sum: &mut Summary) {
    let text = |i: usize| { let (a, b) = get(i); &src[a as usize..b as usize] };
    let first = text(0);
    if (1..n).all(|i| text(i) == first) {
        *sum = Summary { codec: CONST, chars: chars(first), longest: first.len() as u32, ..Default::default() };
        vint(o, first.len() as u64); o.extend_from_slice(first); return;
    }
    let mut rival = None; // numbers with odd rows between them: only if that is smaller than text
    let format = match link.as_ref().and_then(|l| l.held.here(l.slot)) { Some((f, x)) => { nums.clear(); nums.extend_from_slice(x); Some(f.clone()) } None => number::parse(n, &get, src, nums) };
    let link = link.filter(|_| !matches!(format, Some(Format::Float { .. })));
    if let Some(Format::Float { look, odd }) = format {
        let longest = (0..n).map(|i| { let (a, b) = get(i); b - a }).max().unwrap(); let from = o.len(); let cost; (*sum, cost) = floats(src, n, look, odd, longest, nums, dict, o); rival = Some((from, o.len(), cost));
    } else
    if let Some(f) = format {
        nums.resize(n * 2, 0); let (x, y) = nums.split_at_mut(n); let mut c = number::choose(x, y, dict);
        let (min, max) = (c.min, x.iter().fold(i64::MIN, |a, &b| a.max(b as i64))); let mut terms = None;
        if let Some((l, q)) = link.and_then(|l| l.terms.map(|q| (l, q))) {
            for t in q.iter() { link::take_off(x, l.held.get(src, n, t.slot as usize, l.get).expect("only number columns are linked"), t) }
            let k = number::choose(x, y, dict);
            if k.cost + 4. <= c.cost * link::MARGIN { c = k; terms = Some(q) } else { x.copy_from_slice(l.held.get(src, n, l.slot, l.get).expect("these are numbers")); c = number::choose(x, y, dict) }
        }
        let old = c.form <= number::DELTA && terms.is_none();
        let codec = match &f {
            Format::Decimal(_) => if old { INT + c.form } else { NUMBER }, Format::Digits(_) => if old { DIGITS + c.form } else { PADDED }, Format::Pattern(_) => PATTERN,
            Format::Clock(_) => CLOCK,
            Format::Float { .. } => FLOAT,
            Format::Varying { odd, .. } => if odd.iter().any(|x| x.decimals == number::NOT_A_NUMBER) { VARYING_TEXT } else { VARYING },
        } + if terms.is_some() { LINKED } else { 0 };
        let longest = (0..n).map(|i| { let (a, b) = get(i); b - a }).max().unwrap(); let (chars, longest) = f.looks(src, min, longest);
        let mut s = Summary { codec, chars, longest, ..Default::default() };
        if numeric(codec) { s.min = min; s.max = max; s.decimals = match f { Format::Decimal(d) => d, Format::Varying { most, .. } => most, _ => 0 } }
        let from = o.len(); f.write(src, o); if let Some(t) = terms { t.write(o) } let head = o.len() - from; c.write(y, !(old && codec < NUMBER), o); *sum = s;
        if unlinked(codec) < VARYING { return }
        rival = Some((from, o.len(), c.cost + head as f64));
    }
    let from = o.len(); let s = words(src, n, get, nums, dict, o); let ok = s.codec == DICT;
    if let Some((start, end, cost)) = rival {
        let k = dict.counts.cost(o[from..].iter().copied(), 1.) + if ok { number::cost(nums, 1., &mut dict.counts) } else { 0. };
        if cost < k { o.truncate(end); return } o.drain(start..end);
    }
    if ok { planes(o, nums) }
    *sum = s;
}

/// As a dictionary, if values repeat enough, else as text; `planes` of `nums` still have to follow a dictionary.
pub fn words(src: &[u8], n: usize, get: impl Fn(usize) -> (u32, u32), nums: &mut Vec<u64>, dict: &mut Dict, o: &mut Vec<u8>) -> Summary {
    // a look at the first 1024 saves hashing hopeless columns
    dict.clear(); nums.clear();
    let limit = most_keys(n);
    let ok = (0..n).all(|i| { nums.push(dict.id(src, get(i)) as u64); dict.keys.len() <= limit && !(i == 1023 && dict.keys.len() > 896) });
    let mut s = Summary { codec: if ok { DICT } else { TEXT }, ..Default::default() };
    if ok {
        vint(o, dict.keys.len() as u64);
        for k in &dict.keys { s.longest = s.longest.max(k.1 - k.0); vint(o, (k.1 - k.0) as u64) }
        for k in &dict.keys { let t = &src[k.0 as usize..k.1 as usize]; s.chars |= chars(t); o.extend_from_slice(t) }
    } else { for i in 0..n { let (a, b) = get(i); let t = &src[a as usize..b as usize]; s.longest = s.longest.max(t.len() as u32); s.chars |= chars(t); o.extend_from_slice(t); o.push(b'\n') } }
    s
}

/// 32-bit numbers, as their bits or as short decimals, whichever is estimated smaller. Appends them; returns the summary and the estimate.
#[allow(clippy::too_many_arguments)]
pub fn floats(src: &[u8], n: usize, look: float::Look, odd: Vec<number::Odd>, longest: u32, nums: &mut Vec<u64>, dict: &mut Dict, o: &mut Vec<u8>) -> (Summary, f64) {
    let n = n - odd.len(); let short = number::shorten(&nums[..n]); nums.resize(n * 2, 0); let (x, y) = nums.split_at_mut(n); let mut c = number::choose(x, y, dict); let mut look = look;
    if let Some((v, d)) = short { let mut z = vec![0; n]; let k = number::choose(&v, &mut z, dict); if k.cost < c.cost { c = k; y.copy_from_slice(&z); look.decimals = Some(d) } }
    let min = x.iter().map(|&x| x as i64).min().unwrap_or(0); let power = x.iter().any(|&x| { let v = float::from_rank(x as i64).abs(); v != 0. && !(1e-4..1e16).contains(&v) }); // then there may be an exponent
    let f = Format::Float { look, odd }; let (mut chars, longest) = f.looks(src, min, longest); if power { chars |= self::chars(b"e+-") } let from = o.len(); f.write(src, o); let head = o.len() - from; c.write(y, true, o); (Summary { codec: FLOAT, chars, longest, ..Default::default() }, c.cost + head as f64)
}
/// Times that all have this look, as `clock::Finder` found them.
pub fn times(src: &[u8], v: &[(u32, u32)], look: Vec<u8>, nums: &mut Vec<u64>, dict: &mut Dict, o: &mut Vec<u8>) -> Summary {
    nums.clear(); nums.extend(v.iter().map(|&(a, b)| clock::read(&look, &src[a as usize..b as usize]).expect("a time was found here").0 as u64)); nums.resize(v.len() * 2, 0);
    let (x, y) = nums.split_at_mut(v.len()); let c = number::choose(x, y, dict); let f = Format::Clock(look); let (chars, longest) = f.looks(src, 0, v.iter().map(|x| x.1 - x.0).max().unwrap_or(0)); f.write(src, o); c.write(y, true, o);
    Summary { codec: CLOCK, chars, longest, ..Default::default() }
}

/// Whole numbers without zeros in front, which may have been given out one after another.
pub fn given(src: &[u8], v: &[(u32, u32)], nums: &mut Vec<u64>, dict: &mut Dict, o: &mut Vec<u8>) -> Summary {
    nums.clear(); nums.extend(v.iter().map(|&(a, b)| number(&src[a as usize..b as usize]).expect("a number was found here").0 as u64)); nums.resize(v.len() * 2, 0); let (x, y) = nums.split_at_mut(v.len());
    let max = x.iter().copied().max().unwrap_or(0) as i64; let c = number::choose_from(x, y, dict, true); o.push(0); c.write(y, true, o); Summary { codec: NUMBER, chars: 1, longest: v.iter().map(|x| x.1 - x.0).max().unwrap_or(0), decimals: 0, min: x.iter().copied().min().unwrap_or(0) as i64, max }
}

/// The values are numbers, all of them, and the summary has their range.
pub fn numeric(codec: u8) -> bool { matches!(unlinked(codec), INT..=DIGITS_DELTA | NUMBER | PADDED | VARYING) }
/// Moves past a column of `n` values; returns its bytes.
pub fn skip<'a>(codec: u8, c: &mut Cur<'a>, n: usize) -> Result<&'a [u8]> {
    let all = c.0; let number_skip = |c: &mut Cur| { if linked(codec) { Terms::read(c)?; } number::skip(c, n) };
    match unlinked(codec) {
        CONST => { let l = c.below(c.0.len())?; c.take(l)?; }
        INT..=DIGITS_DELTA => { c.u8()?; skip_planes(c, n)? }
        NUMBER | PADDED => { c.u8()?; number_skip(c)? }
        PATTERN => { number::read_pattern(c)?; number_skip(c)? }
        VARYING | VARYING_TEXT => { number::read_varying(c, n)?; number_skip(c)? }
        HEX => super::ids::skip(c, n)?,
        CLOCK => { look(c)?; number::skip(c, n)? }
        FLOAT => { float::Look::read(c)?; number::skip_with_odd(c, n)? }
        SHARED => { c.vint()?; }
        DICT => { let k = c.below(MAX_KEYS)?; let mut l = 0; for _ in 0..k { l += c.below(super::MAX_BLOCK)? } c.take(l)?; skip_planes(c, n)? }
        TEXT => { let mut p = 0; for _ in 0..n { p += memchr::memchr(b'\n', &c.0[p..]).ok_or_else(|| corrupt("text column"))? + 1 } c.take(p)?; }
        _ => return Err(unknown(codec)),
    }
    Ok(&all[..all.len() - c.0.len()])
}
/// The look of a column of times, which begins with it.
pub fn look<'a>(c: &mut Cur<'a>) -> Result<&'a [u8]> { let l = c.below(clock::LONGEST)?; c.take(l) }
pub fn count(text: &[u8]) -> usize { memchr::memchr_iter(b'\n', text).count() }
fn unknown(codec: u8) -> Error { Error::new("newer", format!("the archive uses column step {codec}, which this glasspack does not know")).fix("update glasspack") }

/// A column being read value by value. Numbers and dictionary ids sit in a shared `nums` buffer from `at`.
#[derive(Clone)]
pub enum Reader<'a> {
    Const(&'a [u8]),
    Int { at: usize, decimals: u8 },
    Digits { at: usize, width: u8 },
    Dict { at: usize, keys: Vec<&'a [u8]> },
    Text(&'a [u8]),
    /// `text` with a digit for every 0 byte.
    Pattern { at: usize, text: &'a [u8] },
    /// `next`: the first odd row not yet passed.
    Varying { at: usize, most: u8, least: u8, odd: OddRows<'a>, next: usize },
    Hex { at: usize, ids: super::ids::Reader<'a> },
    Clock { at: usize, print: clock::Printer<'a> },
    /// `odd`: the list of the odd rows (`number::odd_text`).
    Float { at: usize, look: float::Look, odd: &'a [u8] },
    /// The values stand in this column of the block; the caller goes there.
    Shared(usize),
}
/// The text of row `row` if it is an odd one. `next` is moved to the first odd row after it.
#[inline] fn odd_row<'a>(odd: &OddRows<'a>, next: &mut usize, row: u32) -> Option<(u8, &'a [u8])> {
    while *next > 0 && odd[*next - 1].0 >= row { *next -= 1 } while odd.get(*next).is_some_and(|x| x.0 < row) { *next += 1 }
    odd.get(*next).filter(|x| x.0 == row).map(|x| { *next += 1; (x.1, x.2) })
}
impl<'a> Reader<'a> {
    /// Reads the header of a column of `n` values. `rest` is left just after the column. If `terms` come back, the numbers are only what these
    /// columns leave: the caller adds them (`link::put_back`).
    pub fn open(codec: u8, c: &mut Cur<'a>, n: usize, nums: &mut Vec<u64>, terms: &mut Option<Terms>) -> Result<Reader<'a>> { Reader::open_with(codec, c, n, nums, terms, &Default::default()) }
    /// `ids`: the block's table.
    pub fn open_with(codec: u8, c: &mut Cur<'a>, n: usize, nums: &mut Vec<u64>, terms: &mut Option<Terms>, ids: &Table<'a>) -> Result<Reader<'a>> {
        let at = nums.len(); *terms = None; let mut read = |c: &mut Cur, nums: &mut Vec<u64>| { if linked(codec) { *terms = Some(Terms::read(c)?) } number::read(c, n, nums) };
        Ok(match unlinked(codec) {
            CONST => { let l = c.below(c.0.len())?; Reader::Const(c.take(l)?) }
            INT | INT_DELTA | DIGITS | DIGITS_DELTA => {
                let p = c.u8()?; if p > 18 { return Err(corrupt("bad number format")) }
                read_planes(c, n, nums)?;
                let v = &mut nums[at..];
                if codec == INT_DELTA || codec == DIGITS_DELTA { number::sum(v) }
                else { for x in v { *x = unzig(*x) as u64 } }
                if codec <= INT_DELTA { Reader::Int { at, decimals: p } } else { Reader::Digits { at, width: p } }
            }
            NUMBER | PADDED => {
                let p = c.u8()?; if p > 18 { return Err(corrupt("bad number format")) }
                read(c, nums)?;
                if unlinked(codec) == NUMBER { Reader::Int { at, decimals: p } } else { Reader::Digits { at, width: p } }
            }
            PATTERN => { let text = number::read_pattern(c)?; read(c, nums)?; Reader::Pattern { at, text } }
            VARYING | VARYING_TEXT => {
                let (most, least, odd) = number::read_varying(c, n)?; if unlinked(codec) == VARYING && odd.iter().any(|x| x.1 == number::NOT_A_NUMBER) { return Err(corrupt("text between numbers")) }
                read(c, nums)?; Reader::Varying { at, most, least, odd, next: 0 }
            }
            HEX => Reader::Hex { at, ids: super::ids::Reader::open(c, n, nums, ids)? },
            CLOCK => { let print = clock::Printer::new(look(c)?)?; number::read(c, n, nums)?; Reader::Clock { at, print } }
            FLOAT => { let look = float::Look::read(c)?; let odd = number::read_with_odd(c, n, nums)?; Reader::Float { at, look, odd } }
            SHARED => Reader::Shared(c.below(super::share::MOST)?),
            DICT => {
                let k = c.below(MAX_KEYS)?;
                let lens = (0..k).map(|_| c.below(super::MAX_BLOCK)).collect::<Result<Vec<_>>>()?;
                let keys = lens.into_iter().map(|l| c.take(l)).collect::<Result<Vec<_>>>()?;
                read_planes(c, n, nums)?;
                if nums[at..].iter().any(|&x| x >= k as u64) { return Err(corrupt("bad dictionary id")) }
                Reader::Dict { at, keys }
            }
            TEXT => {
                let mut p = 0;
                for _ in 0..n { p += memchr::memchr(b'\n', &c.0[p..]).ok_or_else(|| corrupt("text column"))? + 1 }
                Reader::Text(c.take(p)?)
            }
            _ => return Err(unknown(codec)),
        })
    }
    /// Where the numbers of a number column begin.
    pub fn numbers(&self) -> Option<usize> { match self { Reader::Int { at, .. } | Reader::Digits { at, .. } | Reader::Pattern { at, .. } | Reader::Varying { at, .. } => Some(*at), _ => None } }
    /// Appends value number `i`. Text must be read with 0, 1, 2, ... in order. Never lets `o` grow beyond `cap`.
    #[inline] pub fn next(&mut self, i: usize, nums: &[u64], cap: usize, o: &mut Vec<u8>) -> Result<()> {
        let t = match self {
            Reader::Const(t) => *t,
            Reader::Dict { at, keys } => keys[nums[*at + i] as usize],
            Reader::Int { at, decimals } => return print(nums[*at + i] as i64, *decimals, 0, cap, o),
            Reader::Digits { at, width } => return print(nums[*at + i] as i64, 0, *width, cap, o),
            Reader::Text(t) => { let k = memchr::memchr(b'\n', t).ok_or_else(|| corrupt("text column"))?; let v = &t[..k]; *t = &t[k + 1..]; v }
            Reader::Pattern { at, text } => {
                let mut b = [0u8; number::MAX_PATTERN]; let b = &mut b[..text.len()]; b.copy_from_slice(text); let mut x = nums[*at + i];
                for c in b.iter_mut().rev() { if *c == 0 { *c = b'0' + (x % 10) as u8; x /= 10 } }
                return put(b, cap, o)
            }
            Reader::Varying { at, most, least, odd, next } => {
                let x = nums[*at + i] as i64;
                match odd_row(odd, next, i as u32) {
                    Some((number::NOT_A_NUMBER, t)) => t,
                    Some((d, _)) => return print(x / 10i64.pow((*most - d) as u32), d, 0, cap, o),
                    _ => { let (x, d) = number::decimals_of(x, *most, *least); return print(x, d, 0, cap, o) }
                }
            }
            Reader::Hex { at, ids } => { let x = nums[*at + i]; if x < number::ODD { return ids.print(x, cap, o) } number::odd_text(ids.odd, x)? }
            Reader::Clock { at, print } => print.print(nums[*at + i] as i64),
            Reader::Float { at, look, odd } => { let x = nums[*at + i] as i64; if x >= number::ODD as i64 { number::odd_text(odd, x as u64)? } else {
                if o.capacity() - o.len() < float::ROOM { let mut b = [b'0'; float::ROOM]; let l = float::print(look.number(x), look.style, &mut b); return put(&b[..l], cap, o) }
                let at = o.len(); o.extend_from_slice(&[b'0'; float::ROOM]); let l = float::print(look.number(x), look.style, (&mut o[at..]).try_into().unwrap()); o.truncate(at + l); return if at + l > cap { Err(corrupt("block too long")) } else { Ok(()) } } }
            Reader::Shared(_) => return Err(corrupt("a column of the block, where there is none")),
        };
        put(t, cap, o)
    }
    /// The same column, for rows that are chosen from it: their numbers are put at the start of another list. None: not possible for this kind.
    pub fn regroup(&self) -> Option<(Reader<'a>, usize)> {
        let mut r = self.clone();
        let from = match &mut r {
            Reader::Int { at, .. } | Reader::Digits { at, .. } | Reader::Dict { at, .. } | Reader::Pattern { at, .. } => std::mem::take(at),
            Reader::Hex { at, ids, .. } if ids.odd.is_empty() => std::mem::take(at),
            Reader::Clock { at, .. } => std::mem::take(at),
            Reader::Float { at, odd, .. } if odd.is_empty() => std::mem::take(at),
            _ => return None,
        };
        Some((r, from))
    }
}
#[inline] pub fn put(t: &[u8], cap: usize, o: &mut Vec<u8>) -> Result<()> {
    if o.len() + t.len() > cap { return Err(corrupt("block too long")) }
    if let [c] = t { o.push(*c) } else { o.extend_from_slice(t) } Ok(())
}
pub(super) const PAIRS: [u8; 200] = { let (mut t, mut i) = ([0u8; 200], 0); while i < 100 { t[i * 2] = b'0' + (i / 10) as u8; t[i * 2 + 1] = b'0' + (i % 10) as u8; i += 1 } t };
/// Prints `x` with `decimals` digits after the point, or padded with zeros to `width`.
#[inline] fn print(x: i64, decimals: u8, width: u8, cap: usize, o: &mut Vec<u8>) -> Result<()> {
    let mut b = [b'0'; 48]; let mut i = 48; let mut u = x.unsigned_abs();
    if decimals > 0 {
        for _ in 0..decimals { i -= 1; b[i] = b'0' + (u % 10) as u8; u /= 10 }
        i -= 1; b[i] = b'.';
    }
    while u >= 100 { let d = (u % 100) as usize * 2; u /= 100; i -= 2; b[i..i + 2].copy_from_slice(&PAIRS[d..d + 2]) }
    if u >= 10 { let d = u as usize * 2; i -= 2; b[i..i + 2].copy_from_slice(&PAIRS[d..d + 2]) } else { i -= 1; b[i] = b'0' + u as u8 }
    i = i.min(48 - width as usize);
    if x < 0 { i -= 1; b[i] = b'-' }
    put(&b[i..], cap, o)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Encodes, reads back, compares. Returns the column step and its bytes.
    fn pack(v: &[&str]) -> (Summary, Vec<u8>) {
        let src = v.concat().into_bytes(); let mut at = 0;
        let vals: Vec<(u32, u32)> = v.iter().map(|s| { let r = (at, at + s.len() as u32); at = r.1; r }).collect();
        let mut o = vec![7]; let mut s = Summary::default(); // the encoder appends
        encode(&src, v.len(), |i| vals[i], None, &mut vec![], &mut Dict::default(), &mut o, &mut s); o.remove(0);
        assert_eq!(s.longest as usize, v.iter().map(|s| s.len()).max().unwrap());
        assert_eq!(s.chars & chars(&src), chars(&src), "{v:?}");
        let mut c = Cur(&o); assert_eq!(skip(s.codec, &mut c, v.len()).unwrap().len(), o.len());
        assert_eq!(read(s.codec, &o, v.len(), src.len()).unwrap(), src, "{v:?}"); (s, o)
    }
    fn read(codec: u8, o: &[u8], n: usize, cap: usize) -> Result<Vec<u8>> {
        let mut c = Cur(o); let mut nums = vec![9]; let mut r = Reader::open(codec, &mut c, n, &mut nums, &mut None)?; if !c.0.is_empty() { return Err(corrupt("bytes left")) }
        let mut out = vec![]; for i in 0..n { r.next(i, &nums, cap, &mut out)? } Ok(out)
    }
    fn trip(v: &[&str]) -> u8 { pack(v).0.codec }
    #[test] fn codecs() {
        assert_eq!(trip(&["x", "x"]), CONST); assert_eq!(trip(&["", ""]), CONST);
        assert_eq!(trip(&["5", "-7", "0", "999999999999999999", "-999999999999999999"]), INT);
        let v: Vec<String> = (0..300).map(|i| format!("{}", i * 40 + i * 7919 % 1009 % 30)).collect(); assert_eq!(trip(&v.iter().map(|x| &x[..]).collect::<Vec<_>>()), INT_DELTA);
        for v in [["9223372036854775807", "-9223372036854775808"], ["999999999999999999", "-999999999999999999"], ["0", "1000000000000000000"], ["0.000000000000000001", "1"], ["99999999999999999.5", "0.55"]] { trip(&v); }
        assert_eq!(trip(&["0.50", "-1.25", "10.00", "-0.01"]), INT);
        assert_eq!(trip(&["01", "59", "00", "07"]), DIGITS);
        assert!(matches!(trip(&["000000000000000001", "999999999999999999"]), DIGITS | DIGITS_DELTA | PADDED));
        for odd in [["-0", "1"], ["1", "01"], ["1.", "2"], [".5", "1"], ["1", ""], ["1e5", "2"], ["-", "1"], ["1.5", "1.25"], ["1000000000000000000", "9999999999999999999"], ["\u{e9}", "-0.0"]] { trip(&odd); }
        assert_eq!(trip(&["a", "b", "a", "b", "a", "b"]), DICT);
        assert_eq!(trip(&["a", "b", "c", "d"]), TEXT);
    }
    /// Columns that reach every way to store numbers: the step expected, the form (if it has one), the values.
    fn columns() -> Vec<(u8, Option<u8>, Vec<String>)> {
        let mut r = 1u64; let mut rnd = move |n: u64| { r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (r >> 33) % n };
        let mut col = |step, form, n: usize, f: &mut dyn FnMut(i64, &mut dyn FnMut(u64) -> u64) -> String| (step, form, (0..n as i64).map(|i| f(i, &mut rnd)).collect::<Vec<_>>());
        vec![
            col(NUMBER, Some(2), 3000, &mut |_, r| format!("{}", 1_000_000 + r(200))), // distance from the smallest
            col(NUMBER, Some(2), 3000, &mut |_, r| format!("{}", r(250) as i64 - 125)),
            col(NUMBER, Some(3), 3000, &mut |i, _| format!("{}", i * (i + 1) / 2 + 5)), // difference of differences
            col(NUMBER, Some(4), 3000, &mut |_, r| format!("{}", 5 + 4096 * r(250))), // common factor
            col(NUMBER, Some(5), 3000, &mut |i, r| format!("{}", 1000 * (i * 90 + r(80) as i64))),
            col(NUMBER, Some(6), 3000, &mut |_, r| format!("{}.125", [3, 70000, 12345678, 5, 99, 1234567][r(6) as usize])), // list of values
            col(PADDED, Some(2), 3000, &mut |_, r| format!("{:09}", 500_000 + r(200))),
            col(PATTERN, None, 3000, &mut |_, r| format!("{:02}.{:06}", r(60), r(1_000_000))),
            col(PATTERN, None, 3000, &mut |i, _| format!("2026-12-23T{:02}:{:02}:{:02}Z", i / 3600, i / 60 % 60, i % 60)),
            col(PATTERN, None, 20, &mut |i, _| format!("a\"{:018}", 999_999_999_999_999_000 + i * 7)),
            col(VARYING, None, 3000, &mut |_, r| { let x = format!("{}.{:03}", r(90), r(1000)); x.trim_end_matches('0').trim_end_matches('.').to_string() }),
            col(VARYING, None, 3000, &mut |i, r| if i % 9 == 0 { format!("-{}.50", r(90)) } else { format!("{}.{:02}{}", r(90), r(100), 1 + r(9)) }),
            col(VARYING_TEXT, None, 3000, &mut |i, r| match i % 100 { 7 => "".into(), 50 => ["nan", "-0", "1e5", "+1.23", "007", ".5", "12.", "1000000000000000000000"][r(8) as usize].into(), _ => format!("{}.{}", r(90), r(1000)) }),
        ]
    }
    #[test] fn every_form() {
        for (step, form, v) in columns() {
            let v: Vec<&str> = v.iter().map(|x| &x[..]).collect(); let (s, o) = pack(&v); assert_eq!(s.codec, step, "{:?}", &v[..5]);
            if let Some(f) = form { assert_eq!(o[1], f, "{:?}", &v[..5]) }
            // the range is that of the numbers, as a search needs it
            if numeric(step) { let x: Vec<f64> = v.iter().map(|x| x.parse().unwrap()).collect(); let p = 10f64.powi(s.decimals as i32); for (a, b) in [(s.min, x.iter().fold(f64::MAX, |a, &b| a.min(b))), (s.max, x.iter().fold(f64::MIN, |a, &b| a.max(b)))] { assert!((a as f64 / p - b).abs() < 1e-6, "{a} {b}") } }
            let text: usize = v.iter().map(|x| x.len() + 1).sum(); assert!(o.len() < text, "{} {text}", o.len());
        }
    }
    /// Damaged bytes give an error or some text of allowed length, never a crash.
    #[test] fn damaged() {
        let mut r = 77u64; let mut rnd = move |n: usize| { r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (r >> 33) as usize % n };
        for (_, _, v) in columns() {
            let v: Vec<&str> = v.iter().map(|x| &x[..]).take(400).collect(); let (s, o) = pack(&v); let cap: usize = v.iter().map(|x| x.len()).sum();
            for i in 0..4000 {
                let mut q = o.clone(); for _ in 0..1 + rnd(3) { let n = q.len(); let k = if rnd(3) > 0 { rnd(n.min(24)) } else { rnd(n) }; q[k] = if rnd(2) == 0 { [0, 1, 127, 128, 255][rnd(5)] } else { rnd(256) as u8 } }
                if rnd(5) == 0 { let n = rnd(q.len()); q.truncate(n) }
                let step = if i % 4 == 0 { 16 + rnd(19) as u8 } else { s.codec }; // also bytes of one step read as another
                if let Ok(t) = read(step, &q, v.len(), cap) { assert!(t.len() <= cap) }
                let _ = skip(step, &mut Cur(&q), v.len()); if let Ok(t) = read(step, &q, 0, cap) { assert!(t.is_empty()) }
            }
        }
        for step in 0..=255 { assert!(read(step, &[], 5, 10).is_err()); assert!(read(step, &[255; 40], 5, 1000).is_err(), "{step}") }
    }
}
