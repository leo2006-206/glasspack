//! Finding values in JSON text by name, in one pass, without building anything. The same code reads the skeleton of a transformed line,
//! where values are only marked: then it says which slot a value is in.
use super::value::Kind;
use crate::transform::split::SLOT;
use memchr::memchr2;

/// Where a value is: its bytes (for text: between the quotes), and the number of slots before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found { pub kind: Kind, pub a: usize, pub b: usize, pub slot: usize }
pub const MISSING: Found = Found { kind: Kind::None, a: 0, b: 0, slot: 0 };
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bad { Ends, Syntax }

struct Scan<'a> { b: &'a [u8], i: usize, skeleton: bool, slots: usize, names: &'a [String], at: [u16; 64], out: &'a mut [Found] }

/// Reads one value from position `i`; fills `out` for each name (`a.b`, `list[0].x`). Returns the position after it.
pub fn find(b: &[u8], i: usize, skeleton: bool, names: &[String], out: &mut [Found]) -> Result<usize, Bad> {
    out.fill(MISSING);
    let mut s = Scan { b, i, skeleton, slots: 0, names, at: [0; 64], out };
    let all = if names.len() >= 64 { u64::MAX } else { (1 << names.len()) - 1 };
    s.value(all, 0)?; Ok(s.i)
}
pub fn space(b: &[u8], mut i: usize) -> usize { while matches!(b.get(i), Some(b' ' | b'\t' | b'\r' | b'\n')) { i += 1 } i }

impl Scan<'_> {
    fn peek(&mut self) -> Result<u8, Bad> { self.i = space(self.b, self.i); self.b.get(self.i).copied().ok_or(Bad::Ends) }
    /// Moves past a string; returns the range between its quotes.
    fn string(&mut self) -> Result<(usize, usize), Bad> {
        let s = self.i + 1; let mut e = s;
        loop { match self.b.get(e..).and_then(|r| memchr::memchr2(b'"', b'\\', r)) { None => return Err(Bad::Ends), Some(k) => { e += k; if self.b[e] == b'"' { break } e += 2 } } }
        self.i = e + 1; Ok((s, e))
    }
    /// Goes into a member: the names in `act` that go on with `key`, moved forward. The old positions are returned to be put back.
    fn enter(&mut self, act: u64, key: &[u8], index: bool) -> (u64, [u16; 64]) {
        let old = self.at; let (mut sub, mut left) = (0, act);
        while left != 0 {
            let w = left.trailing_zeros() as usize; left &= left - 1; let name = self.names[w].as_bytes(); let rest = &name[self.at[w] as usize..];
            let mut k = if index && rest.first() == Some(&b'[') && rest[1..].starts_with(key) && rest.get(1 + key.len()) == Some(&b']') { key.len() + 2 } else if !key.is_empty() && rest.starts_with(key) { key.len() } else { continue };
            match rest.get(k) { None => {} Some(b'.') => k += 1, Some(b'[') => {} _ => continue }
            self.at[w] += k as u16; sub |= 1 << w;
        }
        (sub, old)
    }
    fn value(&mut self, act: u64, depth: u32) -> Result<(), Bad> {
        if depth > 200 { return Err(Bad::Syntax) }
        let c = self.peek()?; let (from, slot) = (self.i, self.slots);
        let mut f = Found { kind: Kind::Json, a: from, b: 0, slot };
        match c {
            b'{' => {
                self.i += 1;
                if self.peek()? == b'}' { self.i += 1 } else { loop {
                    if self.peek()? != b'"' { return Err(Bad::Syntax) }
                    let (a, b) = self.string()?; let key = &self.b[a..b]; if self.skeleton && key.contains(&SLOT) { return Err(Bad::Syntax) }
                    if self.peek()? != b':' { return Err(Bad::Syntax) } self.i += 1;
                    if act == 0 { self.value(0, depth + 1)? } else {
                        let plain; let key = if key.contains(&b'\\') { plain = unescape(key); &plain[..] } else { key };
                        let (sub, old) = self.enter(act, key, false); self.value(sub, depth + 1)?; self.at = old;
                    }
                    match self.peek()? { b',' => self.i += 1, b'}' => { self.i += 1; break } _ => return Err(Bad::Syntax) }
                } }
            }
            b'[' => {
                self.i += 1; let mut n = 0u64;
                if self.peek()? == b']' { self.i += 1 } else { loop {
                    if act == 0 { self.value(0, depth + 1)? } else { let (sub, old) = self.enter(act, n.to_string().as_bytes(), true); self.value(sub, depth + 1)?; self.at = old; }
                    n += 1;
                    match self.peek()? { b',' => self.i += 1, b']' => { self.i += 1; break } _ => return Err(Bad::Syntax) }
                } }
            }
            b'"' => { let (a, b) = self.string()?; f = Found { kind: Kind::Text, a, b, slot }; if self.skeleton { if self.b[a..b] != [SLOT] { return Err(Bad::Syntax) } self.slots += 1 } }
            SLOT if self.skeleton => { self.i += 1; self.slots += 1; f.kind = Kind::Bare }
            _ => {
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')) { self.i += 1 }
                let t = &self.b[from..self.i];
                // other words than JSON knows, above all the NaN and Infinity of many programs: a skeleton does not show what stands there, so inside a record they are values in every kind of block
                f.kind = match t { b"null" => Kind::None, _ if known(t) => Kind::Bare, _ if self.i == self.b.len() && !t.is_empty() => return Err(Bad::Ends), [b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'-', ..] if depth > 0 => Kind::Bare, _ => return Err(Bad::Syntax) };
            }
        }
        if f.b == 0 { f.b = self.i }
        let mut left = act; while left != 0 { let w = left.trailing_zeros() as usize; left &= left - 1; if self.at[w] as usize == self.names[w].len() { self.out[w] = f } }
        Ok(())
    }
}

/// A value without quotes that JSON allows.
pub fn known(t: &[u8]) -> bool { matches!(t, b"null" | b"true" | b"false") || number(t) }
/// Is this a number as JSON writes it?
pub fn number(t: &[u8]) -> bool {
    let digits = |t: &[u8]| t.iter().take_while(|c| c.is_ascii_digit()).count();
    let t = t.strip_prefix(b"-").unwrap_or(t); let n = digits(t); if n == 0 || (n > 1 && t[0] == b'0') { return false }
    let mut t = &t[n..];
    if let Some(r) = t.strip_prefix(b".") { let n = digits(r); if n == 0 { return false } t = &r[n..] }
    if let [b'e' | b'E', r @ ..] = t { let r = match r { [b'+' | b'-', r @ ..] => r, _ => r }; let n = digits(r); if n == 0 { return false } t = &r[n..] }
    t.is_empty()
}

const WORD: [bool; 256] = { let (mut t, mut i) = ([false; 256], 0); while i < 256 { let c = i as u8; t[i] = c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'); i += 1 } t };
/// Inside a string, what is more than a plain character.
const STOP: [bool; 256] = { let (mut t, mut i) = ([false; 256], 0); while i < 256 { t[i] = i < 32 || i > 127 || i == 34 || i == 92; i += 1 } t };

/// Text that `find` has accepted, as JSON that everybody accepts. Files hold what is not allowed inside strings: bytes that are not UTF-8,
/// control characters as they are, and escapes that do not exist; and outside them words such as NaN. The first become U+FFFD, the escapes
/// what `unescape` makes of them, and the words strings. Line ends between values become spaces, so that it stays one line.
pub fn clean(t: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let known = |i: usize| match t.get(i + 1) { Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => true, Some(b'u') => t.get(i + 2..i + 6).is_some_and(|h| h.iter().all(|c| c.is_ascii_hexdigit())), _ => false };
    let word = |i: usize| i + t[i..].iter().take_while(|c| WORD[**c as usize]).count();
    // almost every record is fine: one pass to see that
    let fine = || {
        let (mut i, mut high) = (0, false);
        while i < t.len() {
            if t[i] == b'"' {
                i += 1;
                while let Some(&c) = t.get(i) {
                    if !STOP[c as usize] { i += 1; while let Some(x) = t.get(i..i + 32) { if x.iter().fold(false, |a, &c| a | ((c as i8) < 32) | (c == b'"') | (c == b'\\')) { break } i += 32 } while t.get(i).is_some_and(|&c| !STOP[c as usize]) { i += 1 } continue }
                    match c { b'"' => break, b'\\' => { if !known(i) { return false } i += 2 } c if c < 32 => return false, _ => { high = true; i += 1 } }
                }
                i += 1; continue
            }
            if !WORD[t[i] as usize] { if t[i] < 32 { return false } high |= t[i] > 127; i += 1; continue }
            let e = word(i); if !self::known(&t[i..e]) { return false } i = e;
        }
        !high || std::str::from_utf8(t).is_ok()
    };
    if fine() { return t.into() }
    let mut o = Vec::with_capacity(t.len() + 16); let (mut i, mut inside) = (0, false);
    while i < t.len() {
        let c = t[i];
        if !inside {
            let e = word(i);
            if e > i { let word = self::known(&t[i..e]); if !word { o.push(b'"') } o.extend_from_slice(&t[i..e]); if !word { o.push(b'"') } i = e } else { inside = c == b'"'; o.push(if matches!(c, b'\n' | b'\r') { b' ' } else { c }); i += 1 } continue
        }
        match c {
            b'"' => { inside = false; o.push(c); i += 1 }
            b'\\' if known(i) => { o.extend_from_slice(&t[i..i + 2]); i += 2 }
            b'\\' => { i += 1; if matches!(t.get(i), None | Some(b'u')) { o.extend_from_slice(b"\\\\") } }
            _ => { let e = memchr2(b'"', b'\\', &t[i..]).map_or(t.len(), |k| i + k); let mut s = vec![]; crate::out::string(&mut s, &t[i..e]); o.extend_from_slice(&s[1..s.len() - 1]); i = e }
        }
    }
    o.into()
}

/// The characters of a string, from the text between its quotes.
pub fn unescape(t: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(t.len()); let mut i = 0;
    let hex = |i: usize| t.get(i..i + 4).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u32::from_str_radix(h, 16).ok());
    while i < t.len() {
        if t[i] != b'\\' { let e = memchr::memchr(b'\\', &t[i..]).map_or(t.len(), |k| i + k); o.extend_from_slice(&t[i..e]); i = e; continue }
        let c = t.get(i + 1).copied().unwrap_or(b'\\'); i += 2;
        match c {
            b'n' => o.push(b'\n'), b't' => o.push(b'\t'), b'r' => o.push(b'\r'), b'b' => o.push(8), b'f' => o.push(12),
            b'u' => {
                let Some(mut x) = hex(i) else { o.extend_from_slice(b"\\u"); continue }; i += 4;
                if (0xD800..0xDC00).contains(&x) && t.get(i..i + 2) == Some(b"\\u") { if let Some(y @ 0xDC00..=0xDFFF) = hex(i + 2) { x = 0x10000 + ((x - 0xD800) << 10) + (y - 0xDC00); i += 6 } }
                o.extend_from_slice(char::from_u32(x).unwrap_or('\u{fffd}').encode_utf8(&mut [0; 4]).as_bytes());
            }
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn get(j: &str, n: &str) -> Option<String> { let mut f = [MISSING]; let e = find(j.as_bytes(), 0, false, &[n.to_string()], &mut f).unwrap(); assert_eq!(e, j.len()); (f[0].kind != Kind::None).then(|| j[f[0].a..f[0].b].to_string()) }
    #[test] fn finds() {
        let j = r#"{"a": 1, "b": {"c": "x\"y", "d": [10, {"e": true}], "": 5}, "b.f": 7, "n": null, "k\u0041": 2, "a2": [[3]]}"#;
        for (n, v) in [("a", "1"), ("b.c", "x\\\"y"), ("b.d[0]", "10"), ("b.d[1].e", "true"), ("b.d.1.e", "true"), ("b.d", "[10, {\"e\": true}]"), ("b.f", "7"), ("kA", "2"), ("a2[0][0]", "3")] { assert_eq!(get(j, n).as_deref(), Some(v), "{n}") }
        for n in ["n", "c", "b.x", "a.b", "b.d[2]", "b.d[1", "ab", "a[0]"] { assert_eq!(get(j, n), None, "{n}") }
    }
    #[test] fn refuses() {
        let f = |j: &str| find(j.as_bytes(), 0, false, &[], &mut []);
        for j in ["{", "[1,", "\"a", "{\"a\"", "{\"a\":tr", "", "[1, 2"] { assert_eq!(f(j), Err(Bad::Ends), "{j}") }
        for j in ["}", "{a:1}", "{\"a\" 1}", "[1 2]", "[.1]", "{\"a\":+1}", "{\"a\":1,}"] { assert_eq!(f(j), Err(Bad::Syntax), "{j}") }
        assert!(f(&"[".repeat(100_000)).is_err());
    }
    #[test] fn cleans() {
        for x in [&b"{\"a\":\t\"x\\u00e9\\\\\"}"[..], b"[1, \"\"]", "\"\u{e9}\"".as_bytes()] { assert_eq!(clean(x), x) }
        for (x, y) in [(&b"\"a\tb\""[..], "\"a\\tb\""), (b"{\"caf\xe9\":\t1}", "{\"caf\u{fffd}\":\t1}"), (b"{\n \"a\": \"b\nc\"\r\n}", "{  \"a\": \"b\\nc\"  }"), (b"\"\\x\"", "\"x\""), (b"\"\\u12\"", "\"\\\\u12\""), (b"[NaN, 01, -1.5e3,null]", "[\"NaN\", \"01\", -1.5e3,null]"), (b"\"\\\x01z\\\"\"", "\"\\u0001z\\\"\"")] { assert_eq!(clean(x), y.as_bytes()) }
    }
    #[test] fn escapes() { assert_eq!(unescape(br#"a\n\u00e9\ud83d\ude00\\\"\/"#), "a\n\u{e9}\u{1f600}\\\"/".as_bytes()) }
}
