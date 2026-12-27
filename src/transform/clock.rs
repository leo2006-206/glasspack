//! Times as one number: seconds since 1970, or since 2000 if no year is written, times ten for every digit after the point.
//! How a time looks is text of its own, stored with the column, so that a reader needs to know no list of looks:
//! `Y m d H M S` have two digits (`Y` four), `y` is the year without its century, `b` Jan, `a` Mon, `e` the day with a blank in front, `h n s` have no zeros
//! in front, nor has `u`, thousandths; a digit n stands for n digits of a fraction. Everything else stands for itself.
use crate::util::*;

pub const LONGEST: usize = 40;
/// No time has more letters in a row: a search relies on it, for most words are longer.
pub const LETTERS: usize = 3;
const MONTHS: &[u8; 36] = b"JanFebMarAprMayJunJulAugSepOctNovDec";
const DAYS: &[u8; 21] = b"MonTueWedThuFriSatSun";
const DAY: i64 = 86400;

fn three(names: &[u8], t: &[u8]) -> Option<i64> { names.chunks_exact(3).position(|n| t.starts_with(n)).map(|i| i as i64) }
/// Days since 1970, and back (Howard Hinnant, "chrono-Compatible Low-Level Date Algorithms").
fn days(y: i64, m: i64, d: i64) -> i64 { let y = if m <= 2 { y - 1 } else { y }; let era = y.div_euclid(400); let yoe = y - era * 400; let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468 }
fn date(z: i64) -> (i64, i64, i64) {
    let z = z + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097; let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// The time that `t` begins with, if it has this look and would be printed the same, and its length.
pub fn read(look: &[u8], t: &[u8]) -> Option<(i64, usize)> {
    let mut i = 0; let (mut y, mut m, mut d, mut h, mut n, mut s, mut week, mut part, mut scale) = (2000, 1, 1, 0, 0, 0, None, 0, 1);
    let digits = |i: &mut usize, n: usize| -> Option<i64> { let v = t.get(*i..*i + n)?.iter().try_fold(0i64, |a, c| c.is_ascii_digit().then(|| a * 10 + (c - b'0') as i64))?; *i += n; Some(v) };
    let free = |i: &mut usize, most: usize| -> Option<i64> { let n = t.get(*i..)?.iter().take(most + 1).take_while(|c| c.is_ascii_digit()).count(); if n == 0 || n > most || n > 1 && t[*i] == b'0' { return None } digits(i, n) };
    for &c in look {
        match c {
            b'Y' => y = digits(&mut i, 4)?, b'y' => { y = digits(&mut i, 2)?; y += if y < 69 { 2000 } else { 1900 } } b'm' => m = digits(&mut i, 2)?, b'd' => d = digits(&mut i, 2)?,
            b'e' => if t.get(i) == Some(&b' ') { i += 1; d = digits(&mut i, 1)? } else { d = digits(&mut i, 2)?; if d < 10 { return None } },
            b'H' => h = digits(&mut i, 2)?, b'M' => n = digits(&mut i, 2)?, b'S' => s = digits(&mut i, 2)?, b'h' => h = free(&mut i, 2)?, b'n' => n = free(&mut i, 2)?, b's' => s = free(&mut i, 2)?, b'u' => { part = free(&mut i, 3)?; scale = 1000 }
            b'b' => { m = three(MONTHS, t.get(i..)?)? + 1; i += 3 } b'a' => { week = Some(three(DAYS, t.get(i..)?)?); i += 3 }
            b'1'..=b'9' => { part = digits(&mut i, (c - b'0') as usize)?; scale = 10i64.pow((c - b'0') as u32) }
            c => { if t.get(i) != Some(&c) { return None } i += 1 }
        }
    }
    if !(1..=12).contains(&m) || d < 1 || h > 23 || n > 59 || s > 59 { return None } let z = days(y, m, d);
    if d > 28 && date(z) != (y, m, d) || week.is_some_and(|w| w != (z + 3).rem_euclid(7)) { return None }
    (((z * 24 + h) * 60 + n) * 60 + s).checked_mul(scale)?.checked_add(part).map(|x| (x, i)) // with 8 or 9 digits after the point, 64 bits end after some centuries
}
/// The looks tried, by how the text begins. Fractions are added by `find`.
const DASH: [&[u8]; 3] = [b"Y-m-d H:M:S", b"Y-m-dTH:M:S", b"Y-m-d_H:M:S"];
const SLASH: [&[u8]; 1] = [b"Y/m/d H:M:S"];
const SHORT: [&[u8]; 4] = [b"d/b/Y:H:M:S", b"y/m/d H:M:S", b"m/d/Y H:M:S", b"m-d H:M:S"];
const JOINED: [&[u8]; 3] = [b"Ymd-h:n:s:u", b"Ymd H:M:S", b"YmdTHMS"];
const SIX: [&[u8]; 1] = [b"ymd HMS"];
/// Looks that begin with a name: with a blank in front of days below 10, and with a zero.
const NAMED: [[&[u8]; 2]; 3] = [[b"a b e H:M:S Y", b"a b d H:M:S Y"], [b"a b e H:M:S", b"a b d H:M:S"], [b"b e H:M:S", b"b d H:M:S"]];

/// Looks for times in a text. `zero`: do days below 10 have a zero in front? The first one tells.
#[derive(Default)]
pub struct Finder { zero: Option<bool> }
/// A look, and how many digits of a fraction follow after which sign.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Look { base: u8, frac: u8 }
const ALL: [&[u8]; 18] = [DASH[0], DASH[1], DASH[2], SLASH[0], SHORT[0], SHORT[1], SHORT[2], SHORT[3], JOINED[0], JOINED[1], JOINED[2], SIX[0], NAMED[0][0], NAMED[0][1], NAMED[1][0], NAMED[1][1], NAMED[2][0], NAMED[2][1]];
const PLAIN: u8 = ALL.len() as u8;
impl Look {
    pub fn text(self) -> Vec<u8> { let mut v = if self.base == PLAIN { b"H:M:S".to_vec() } else { ALL[self.base as usize].to_vec() }; if self.frac > 0 { v.push(if self.frac > 9 { b',' } else { b'.' }); v.push(b'0' + (self.frac - 1) % 9 + 1) } v }
    /// The same as a number, and back.
    pub fn code(self) -> u16 { self.base as u16 | (self.frac as u16) << 8 }
    pub fn from_code(c: u16) -> Look { Look { base: c as u8, frac: (c >> 8) as u8 } }
}
impl Finder {
    /// A time in `l` whose first digit is at `i`, and which begins no earlier than `from`: its start, end and look.
    #[inline] pub fn find(&mut self, l: &[u8], i: usize, from: usize) -> Option<(usize, usize, Look)> {
        let c = |k: usize| l.get(i + k).copied().unwrap_or(0); if l.len() < i + 7 || i > 0 && l[i - 1].is_ascii_digit() { return None }
        match (c(1), c(2), c(4), c(6), c(8)) {
            (_, _, b'-', ..) => self.any(l, i, 0, &DASH), (_, _, b'/', ..) => self.any(l, i, 3, &SLASH),
            (_, b'/', ..) | (_, b'-', ..) => self.any(l, i, 4, &SHORT),
            (_, _, _, _, b'-' | b' ' | b'T') if c(4).is_ascii_digit() && c(7).is_ascii_digit() => self.any(l, i, 8, &JOINED), (_, _, _, b' ', _) if c(5).is_ascii_digit() && c(13).wrapping_sub(b'0') > 9 => self.any(l, i, 11, &SIX),
            (_, b':', b':' | _, ..) if c(5) == b':' => self.any(l, i, PLAIN, &[b"H:M:S"]),
            (b' ', _, b':', b':' | _, _) | (_, b' ', _, ..) if c(4) == b':' || c(5) == b':' => self.named(l, i, from),
            _ => None,
        }
    }
    fn any(&mut self, l: &[u8], s: usize, base: u8, looks: &[&[u8]]) -> Option<(usize, usize, Look)> {
        looks.iter().enumerate().find_map(|(k, look)| read(look, &l[s..]).map(|(_, n)| (k, n))).and_then(|(k, n)| end(l, s, n, base + k as u8))
    }
    /// The day comes after the name of a month, and perhaps that of a weekday.
    fn named(&mut self, l: &[u8], i: usize, from: usize) -> Option<(usize, usize, Look)> {
        let one = !l.get(i + 1)?.is_ascii_digit(); let (at, zero) = if one { (i.checked_sub(1).filter(|&k| l[k] == b' ')?, Some(false)) } else { (i, (l[i] == b'0').then_some(true)) };
        if zero.is_some() { if self.zero.is_some_and(|z| Some(z) != zero) { return None } }
        let month = at.checked_sub(4).filter(|&k| k >= from && l[at - 1] == b' ')?; three(MONTHS, &l[month..])?; let style = self.zero.or(zero).unwrap_or(false) as usize;
        let mut found = None; if let Some(w) = month.checked_sub(4).filter(|&k| k >= from && l[month - 1] == b' ') { for k in 0..2 { if let Some((_, n)) = read(NAMED[k][style], &l[w..]) { found = Some((w, n, 12 + k * 2)); break } } }
        if found.is_none() { found = read(NAMED[2][style], &l[month..]).map(|(_, n)| (month, n, 16)) }
        let (s, n, base) = found?; if self.zero.is_none() { self.zero = zero } if s > 0 && l[s - 1].is_ascii_alphanumeric() { return None } end(l, s, n, (base + style) as u8)
    }
}
/// With the fraction that follows, if any; after a comma only thousandths, for it also stands between the cells of a table. Not if it goes on like something else.
fn end(l: &[u8], s: usize, n: usize, base: u8) -> Option<(usize, usize, Look)> {
    let e = s + n; let digit = |k: usize| l.get(k).is_some_and(|c| c.is_ascii_digit()); if digit(e) || l.get(e) == Some(&b':') && digit(e + 1) { return None }
    if ALL.get(base as usize).is_some_and(|x| !x.ends_with(b"S")) { return Some((s, e, Look { base, frac: 0 })) }
    if let Some(p @ (b'.' | b',')) = l.get(e) { let k = l[e + 1..].iter().take(10).take_while(|c| c.is_ascii_digit()).count(); let look = Look { base, frac: k as u8 + if *p == b',' { 9 } else { 0 } };
        if if *p == b',' { k == 3 } else { (1..=9).contains(&k) } && (k < 8 || read(&look.text(), &l[s..]).is_some()) { return Some((s, e + 1 + k, look)) } }
    Some((s, e, Look { base, frac: 0 }))
}

/// The kinds of characters in such a time (`column::CHARS`).
pub fn kinds(look: &[u8]) -> u16 {
    use super::column::chars; look.iter().fold(chars(b"0"), |a, c| a | match c { b'b' => chars(MONTHS), b'a' => chars(DAYS), b'e' => chars(b" "), b'Y' | b'y' | b'm' | b'd' | b'H' | b'M' | b'S' | b'h' | b'n' | b's' | b'u' => 0, c => chars(&[*c]) })
}

/// Prints times of one look. The text of the last one is kept: mostly only the time of day is new.
#[derive(Clone)]
pub struct Printer<'a> { look: &'a [u8], scale: i64, day: i64, text: [u8; LONGEST], len: usize, /** Is there a day in it? */ dated: bool, /** Where hour, minute, second and fraction stand, if they always have as many digits. */ at: Option<[u8; 4]>, frac: u8 }
/// The most that any part of a look prints.
fn width(c: u8) -> usize { match c { b'Y' => 4, b'b' | b'a' | b'u' => 3, b'y' | b'm' | b'd' | b'e' | b'H' | b'M' | b'S' | b'h' | b'n' | b's' => 2, b'1'..=b'9' => (c - b'0') as usize, _ => 1 } }
impl<'a> Printer<'a> {
    pub fn new(look: &'a [u8]) -> Result<Printer<'a>> {
        if look.iter().map(|&c| width(c)).sum::<usize>() > LONGEST || look.is_empty() { return Err(corrupt("bad time format")) }
        if look.iter().try_fold(0, |n, &c| { let n = match c { b'a' | b'b' => n + 3, c if c.is_ascii_alphabetic() && width(c) == 1 => n + 1, _ => 0 }; (n <= LETTERS).then_some(n) }).is_none() { return Err(corrupt("bad time format")) }
        let frac = look.iter().find(|c| c.is_ascii_digit()).map_or(0, |c| c - b'0'); let scale = if look.contains(&b'u') { 1000 } else { 10i64.pow(frac as u32) };
        let place = |x: u8| { let k = look.iter().position(|&c| c == x)?; if look.iter().filter(|&&c| c == x).count() > 1 { return None } Some(look[..k].iter().map(|&c| width(c)).sum::<usize>() as u8) };
        let at = if look.iter().any(|c| b"hnsu".contains(c)) { None } else { (|| Some([place(b'H')?, place(b'M')?, place(b'S')?, if frac > 0 { place(b'0' + frac)? } else { 0 }]))() };
        Ok(Printer { look, scale, day: i64::MIN, text: [0; LONGEST], len: 0, dated: look.iter().any(|c| b"Yymdeb".contains(c)), at, frac })
    }
    pub fn look(&self) -> &'a [u8] { self.look }
    /// Times of the same day differ in digits only.
    pub fn day(&self, x: i64) -> i64 { x.div_euclid(self.scale).div_euclid(DAY) }
    pub fn print(&mut self, x: i64) -> &[u8] {
        let (sec, mut part) = (x.div_euclid(self.scale), x.rem_euclid(self.scale)); let (day, of) = (sec.div_euclid(DAY), sec.rem_euclid(DAY)); let (h, n, s) = (of / 3600, of / 60 % 60, of % 60);
        if let (Some(at), true) = (self.at, day == self.day) {
            for (p, v) in at.into_iter().zip([h, n, s]) { self.text[p as usize] = b'0' + (v / 10) as u8; self.text[p as usize + 1] = b'0' + (v % 10) as u8 }
            for p in (0..self.frac as usize).rev() { self.text[at[3] as usize + p] = b'0' + (part % 10) as u8; part /= 10 }
            return &self.text[..self.len]
        }
        self.day = day; let mut i = 0; let t = &mut self.text; let (y, m, d) = if self.dated && day.abs() < 1 << 24 { date(day) } else { (0, 1, 1) }; // damaged numbers only have to print something
        fn digits(t: &mut [u8], i: &mut usize, mut v: i64, n: usize) { for k in (0..n).rev() { t[*i + k] = b'0' + (v % 10).unsigned_abs() as u8; v /= 10 } *i += n } let free = |v: i64| if v > 99 { 3 } else if v > 9 { 2 } else { 1 };
        let word = |t: &[u8]| t.iter().fold(0, |a, &c| a << 8 | c as i64);
        for &c in self.look { match c {
            b'Y' => digits(t, &mut i, y, 4), b'y' => digits(t, &mut i, y % 100, 2), b'm' => digits(t, &mut i, m, 2), b'd' => digits(t, &mut i, d, 2), b'H' => digits(t, &mut i, h, 2), b'M' => digits(t, &mut i, n, 2), b'S' => digits(t, &mut i, s, 2), b'h' => digits(t, &mut i, h, free(h)), b'n' => digits(t, &mut i, n, free(n)), b's' => digits(t, &mut i, s, free(s)), b'u' => digits(t, &mut i, part, free(part)),
            b'1'..=b'9' => digits(t, &mut i, part, (c - b'0') as usize), b'e' if d > 9 => digits(t, &mut i, d, 2),
            c => { let (w, l) = match c { b'e' => (word(&[b' ', b'0' + d as u8]), 2), b'b' => (word(&MONTHS[(m as usize - 1) * 3..][..3]), 3), b'a' => (word(&DAYS[(day + 3).rem_euclid(7) as usize * 3..][..3]), 3), c => (c as i64, 1) }; for k in 0..l { t[i + k] = (w >> (8 * (l - 1 - k))) as u8 } i += l }
        } }
        self.len = i; &self.text[..i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(l: &str) -> Option<(String, String, i64)> {
        let mut f = Finder::default(); let i = l.bytes().position(|c| c.is_ascii_digit())?; let (s, e, look) = f.find(l.as_bytes(), i, 0)?; let k = look.text(); let (x, n) = read(&k, &l.as_bytes()[s..]).unwrap(); assert_eq!(s + n, e);
        assert_eq!(Printer::new(&k).unwrap().print(x), l[s..e].as_bytes()); assert_eq!(Look::from_code(look.code()), look); Some((l[s..e].into(), String::from_utf8(k).unwrap(), x))
    }
    #[test] fn looks() {
        for (l, t, k) in [("2017-05-16 00:14:47.687 x", "2017-05-16 00:14:47.687", "Y-m-d H:M:S.3"), ("a [2015-07-29T19:18:24,433Z]", "2015-07-29T19:18:24,433", "Y-m-dTH:M:S,3"), ("[Fri Jun 24 19:47:42 2005] x", "Fri Jun 24 19:47:42 2005", "a b e H:M:S Y"), ("Jul  9 12:16:51 combo", "Jul  9 12:16:51", "b e H:M:S"),
            ("Dec 10 11:04:45 LabSZ", "Dec 10 11:04:45", "b e H:M:S"), ("x - - [01/Aug/1995:01:16:48 -0400]", "01/Aug/1995:01:16:48", "d/b/Y:H:M:S"), ("20171224-1:2:35:789|", "20171224-1:2:35:789", "Ymd-h:n:s:u"), ("081109 203615 143 INFO", "081109 203615", "ymd HMS"), ("17/06/09 20:10:40 INFO", "17/06/09 20:10:40", "y/m/d H:M:S"), ("03-17 16:13:38.811 1702", "03-17 16:13:38.811", "m-d H:M:S.3"),
            ("at 23:59:59.", "23:59:59", "H:M:S"), ("Jun 09 06:07:04 x", "Jun 09 06:07:04", "b d H:M:S"), ("Feb 29 06:07:04 x", "Feb 29 06:07:04", "b e H:M:S"), ("2026-12-31 23:59:59.123456789", "2026-12-31 23:59:59.123456789", "Y-m-d H:M:S.9")] { let f = find(l).unwrap_or_else(|| panic!("{l}")); assert_eq!((&f.0[..], &f.1[..]), (t, k)) }
        for l in ["2017-02-30 00:14:47", "Feb 30 06:07:04 x", "24:00:00", "12:60:00", "12:34:56:78:9a", "2017-13-01 00:00:00", "31ms", "1.2.3.4", "123:45:67", "2017-05-16", "12:3:4", "Mai  9 12:16:51"] { assert!(find(l).is_none(), "{l} {:?}", find(l)) }
        assert_eq!(find("Fri Jul  9 12:16:51 2005").unwrap().0, "Jul  9 12:16:51"); // it was a Saturday
        assert_eq!(find("1970-01-01 00:00:01.5").unwrap().2, 15);
    }
    #[test] fn every_day() {
        for z in -800_000..800_000 { let (y, m, d) = date(z); assert_eq!(days(y, m, d), z) }
        let mut p = Printer::new(b"a b e H:M:S Y").unwrap(); let mut q = Printer::new(b"Y-m-d H:M:S.3").unwrap();
        for i in 0..200_000i64 { let x = (i * 7919 % 97 - 40) * 12_345_678 + i; let (a, b) = (p.print(x).to_vec(), q.print(x).to_vec()); if a[20] != b'-' { let y = x; if (0..4_000_000_000).contains(&y) { assert_eq!(read(b"a b e H:M:S Y", &a).unwrap(), (y, a.len())); assert_eq!(read(b"Y-m-d H:M:S.3", &b).unwrap(), (y, b.len())) } } }
    }
    /// Any look and any number: some text, no crash.
    #[test] fn damaged() {
        for look in [&b"Y"[..], b"HH:MM", b"hnsu", b"999", b"aaaaaaaaaaaaa", b"5H5", b"u9", b"\0\xff"] { if let Ok(mut p) = Printer::new(look) { for x in [0, 1, -1, i64::MAX, i64::MIN, 86_400_000_000_000, -5_000_000] { assert!(p.print(x).len() <= LONGEST) } } }
        assert!(Printer::new(&[b'Y'; 11]).is_err()); assert!(Printer::new(b"").is_err());
    }
}
