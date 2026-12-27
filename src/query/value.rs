//! Values and comparing them. The same rules hold for every kind of file:
//! - A missing key, a JSON null and an empty CSV field are "no value". A comparison with no value is neither true nor false, as in SQL.
//! - Against a number, a value is compared as a number, also when it is text (`"500"`). Text that is no number differs from every number,
//!   and whether it is less or more is unknown.
//! - Against quoted text, a value is compared byte by byte; but `< '400'` with a number in quotes compares numbers. `= ''` is true for no value and for empty text, `!= ''` for the rest.
use std::cmp::Ordering;

pub const NO: u8 = 0;
pub const YES: u8 = 1;
pub const UNKNOWN: u8 = 2;

/// `Text`: characters, already without escapes. `Bare`: a JSON number, true or false. `Json`: an object or array as written.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { None, Text, Bare, Json }
pub type Val<'a> = (Kind, &'a [u8]);

#[derive(Clone, Copy, Debug)]
pub enum Num { Dec(i128, u32), Long } // digits and how many of them are decimals; or a number too long for that: see `exact`

impl Num {
    /// `12`, `-1.50`, `1e9`, `.5`; spaces around it do not matter.
    pub fn parse(t: &[u8]) -> Option<Num> {
        let t = t.trim_ascii(); let (neg, d) = match t { [b'-', r @ ..] => (true, r), [b'+', r @ ..] => (false, r), _ => (false, t) };
        if !matches!(d.first(), Some(b'0'..=b'9' | b'.')) { return None }
        let (mut m, mut s, mut n, mut dot, mut long, mut exp) = (0i128, 0u32, 0, false, false, None);
        for (i, &c) in d.iter().enumerate() {
            match c {
                b'0'..=b'9' => { n += 1; if n > 30 { long = true } else { m = m * 10 + (c - b'0') as i128; s += dot as u32 } }
                b'.' if !dot => dot = true,
                b'e' | b'E' if n > 0 && matches!(d.get(i + 1), Some(b'0'..=b'9' | b'+' | b'-')) => { exp = Some(std::str::from_utf8(&d[i + 1..]).ok().filter(|e| !e.ends_with(['+', '-']) && e[1..].bytes().all(|c| c.is_ascii_digit()))?.parse::<i64>().unwrap_or(i64::MAX)); break }
                _ => return None,
            }
        }
        if n == 0 { return None }
        if long { return Some(Num::Long) }
        // 1.5e3 is 15000 with one decimal: with an exponent it stays a number that is not called an integer
        if let Some(e) = exp { let to = (s as i64).saturating_sub(e); let up = 10i128.checked_pow(to.max(1).abs_diff(to).min(99) as u32); match up.and_then(|u| m.checked_mul(u)) { Some(x) if to <= 30 && x < 10i128.pow(36) => { m = x; s = to.max(1) as u32 } _ => return Some(Num::Long) } }
        Some(Num::Dec(if neg { -m } else { m }, s))
    }
    /// The same without zeros at the end of its decimals.
    pub fn short(self) -> Num { match self { Num::Dec(mut m, mut s) => { while s > 0 && m % 10 == 0 { m /= 10; s -= 1 } Num::Dec(m, s) } x => x } }
    /// None: these cannot be compared as they are, but with `compare`.
    pub fn cmp(self, o: Num) -> Option<Ordering> {
        if let (Num::Dec(a, s), Num::Dec(b, t)) = (self, o) {
            let up = |x: i128, k: u32| 10i128.checked_pow(k).and_then(|p| x.checked_mul(p)); let m = s.max(t);
            if let (Some(a), Some(b)) = (up(a, m - s), up(b, m - t)) { return Some(a.cmp(&b)) }
        }
        None
    }
}
/// A number, however long: whether it is less than 0, and its digits after `0.`, without zeros at the ends, times 10 to a power. No digits: 0.
pub fn exact(t: &[u8]) -> (bool, i64, Vec<u8>) {
    let t = t.trim_ascii(); let neg = t.first() == Some(&b'-'); let t = t.strip_prefix(b"-").or(t.strip_prefix(b"+")).unwrap_or(t);
    let k = t.iter().position(|c| matches!(c, b'e' | b'E')).unwrap_or(t.len()); let (m, e) = (&t[..k], t.get(k + 1..).unwrap_or(b""));
    let exp = if e.is_empty() { 0 } else { std::str::from_utf8(e).ok().and_then(|e| e.parse::<i64>().ok()).unwrap_or(if e[0] == b'-' { i64::MIN } else { i64::MAX }) };
    let whole = m.iter().position(|&c| c == b'.').unwrap_or(m.len()); let mut d: Vec<u8> = m.iter().copied().filter(|&c| c != b'.').collect();
    while d.last() == Some(&b'0') { d.pop(); } let zeros = d.iter().take_while(|&&c| c == b'0').count(); d.drain(..zeros);
    if d.is_empty() { (false, 0, d) } else { (neg, exp.saturating_add(whole as i64 - zeros as i64), d) }
}
pub fn compare(a: &[u8], b: &[u8]) -> Ordering {
    let ((n, e, d), (m, f, g)) = (exact(a), exact(b)); let sign = |n: bool, d: &[u8]| if d.is_empty() { 0 } else if n { -1 } else { 1 };
    sign(n, &d).cmp(&sign(m, &g)).then_with(|| { let o = if d.is_empty() { Ordering::Equal } else { e.cmp(&f).then_with(|| d.cmp(&g)) }; if n { o.reverse() } else { o } })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmp { Eq, Ne, Lt, Le, Gt, Ge }
impl Cmp { pub fn holds(self, o: Ordering) -> bool { match self { Cmp::Eq => o.is_eq(), Cmp::Ne => o.is_ne(), Cmp::Lt => o.is_lt(), Cmp::Le => o.is_le(), Cmp::Gt => o.is_gt(), Cmp::Ge => o.is_ge() } } }
/// `Num`: also as it was written. `Like`: an expression for text; what is not UTF-8 counts as characters that nobody knows.
#[derive(Clone, Debug)]
pub enum Test { Num(Cmp, Num, Vec<u8>), Text(Cmp, Vec<u8>), Bool(Cmp, bool), Match(regex::bytes::Regex, bool), Like(regex::Regex, bool), Null(bool) }

impl Test {
    pub fn on(&self, (k, t): Val) -> u8 {
        if let Test::Null(want) = self { return ((k == Kind::None) == *want) as u8 }
        if let Test::Text(c @ (Cmp::Eq | Cmp::Ne), x) = self { if x.is_empty() { return ((k == Kind::None || t.is_empty()) == (*c == Cmp::Eq)) as u8 } } // = '' asks for "nothing there"
        if k == Kind::None { return UNKNOWN }
        (match self {
            Test::Num(c, n, x) => match (Num::parse(t).filter(|_| k != Kind::Json).map(|y| y.cmp(*n).unwrap_or_else(|| compare(t, x))), c) { (Some(o), _) => c.holds(o), (None, Cmp::Eq | Cmp::Ne) => *c == Cmp::Ne, _ => return UNKNOWN },
            Test::Text(c, x) => c.holds(t.cmp(&x[..])),
            Test::Bool(c, b) => { let same = t.eq_ignore_ascii_case(if *b { b"true" } else { b"false" }); if *c == Cmp::Eq { same } else { !same } }
            Test::Match(re, want) => re.is_match(t) == *want,
            Test::Like(re, want) => re.is_match(&String::from_utf8_lossy(t)) == *want,
            Test::Null(_) => unreachable!(),
        }) as u8
    }
}
