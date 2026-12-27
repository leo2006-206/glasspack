//! Splitting a line into a skeleton (fixed text with a mark per slot) and the values that fill the slots.
use super::Class;
use memchr::{memchr2, memchr_iter};

/// Marks a slot in a skeleton. Lines that contain this byte are kept as they are.
pub const SLOT: u8 = 1;
/// A value: start and end in the block.
pub type Val = (u32, u32);

/// Compressed and other non-text files are recognised by content.
pub fn classify(head: &[u8]) -> Class {
    const MAGIC: [&[u8]; 17] = [b"\x1f\x8b", b"\x28\xb5\x2f\xfd", b"\xfd7zXZ", b"BZh", b"PK\x03\x04", b"\x89PNG", b"\xff\xd8\xff", b"GIF8",
        b"%PDF-", b"7z\xbc\xaf", b"\x04\x22\x4d\x18", b"\x7fELF", b"Rar!", b"RIFF",
        b"SQLite format 3\0", b"\xff\xfe", b"\xfe\xff"]; // the last two: UTF-16
    let head = &head[..head.len().min(65536)];
    if MAGIC.iter().any(|m| head.starts_with(m)) || head.get(257..262) == Some(b"ustar") { return Class::Binary }
    // logs may have NUL bytes, also many in one place after a power cut: a run of them counts once
    let mut before = 1u8; let odd = head.iter().filter(|&&c| { let again = c == 0 && before == 0; before = c; !again && c < 32 && !matches!(c, b'\n' | b'\r' | b'\t' | 0x1b | 0x0c | SLOT) }).count();
    if odd * 20 > head.len() { return Class::Binary }

    let lines: Vec<&[u8]> = head.split(|&c| c == b'\n').filter(|l| !l.is_empty()).take(200).collect();
    if lines.is_empty() { return Class::Text }
    let json = lines.iter().filter(|l| like_json(l)).count();
    if json * 10 >= lines.len() * 8 { return Class::Json }
    for d in [b',', b'\t', b';', b'|'] {
        let mut n: Vec<usize> = lines.iter().map(|l| separators(l, d)).collect();
        n.sort_unstable();
        let mid = n[n.len() / 2];
        if mid >= 1 && n.iter().filter(|&&x| x == mid).count() * 10 >= n.len() * 8 { return Class::Delimited(d) }
    }
    Class::Text
}

/// Could this be a line of JSON, laid out or not? `"a";"b"` is CSV, and `[12:30:01] started` a log.
fn like_json(l: &[u8]) -> bool {
    let l = l.trim_ascii(); let rest = |i: usize| l[i.min(l.len())..].trim_ascii_start();
    match l.first() {
        Some(b'{' | b'}' | b']') => true,
        Some(b'"') => { let mut i = 1; while let Some(k) = l.get(i..).and_then(|r| memchr2(b'"', b'\\', r)) { i += k; if l[i] == b'"' { break } i += 2 } matches!(rest(i + 1), [] | [b','] | [b':', ..]) }
        Some(b'[') => match rest(1) {
            [] | [b'{' | b'[' | b']' | b'"', ..] => true,
            r => { let n = r.iter().take_while(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)).count(); let (word, after) = (&r[..n], r[n..].trim_ascii_start());
                (matches!(word, b"null" | b"true" | b"false") || std::str::from_utf8(word).is_ok_and(|w| w.starts_with(|c: char| c == '-' || c.is_ascii_digit()) && w.parse::<f64>().is_ok()))
                    && match after { [b','] => true, [b',', x, ..] => x.is_ascii_whitespace() || b"\"-[{ntf0123456789".contains(x), [b']', r @ ..] => matches!(r.trim_ascii_start(), [] | [b',' | b']' | b'}', ..]), _ => false } }
        },
        _ => false,
    }
}
/// How often `d` stands between fields, not inside quotes.
pub fn separators(l: &[u8], d: u8) -> usize {
    if memchr_iter(b'"', l).count() % 2 == 1 { return memchr_iter(d, l).count() } // a quote that is only a character, as in 5" pipe
    l.split(|&c| c == b'"').step_by(2).map(|x| memchr_iter(d, x).count()).sum()
}
/// The separator of a CSV whose first line is `l`.
pub fn delimiter(l: &[u8]) -> u8 { let mut best = (0, b','); for d in [b',', b';', b'\t', b'|'] { let n = separators(l, d); if n > best.0 { best = (n, d) } } best.1 }

/// Does the first line of a delimited file name the columns? Then no cell is empty or starts like a number. Or, where names are dates, numbers or missing,
/// the next lines of its file, `rest`, tell: three with as many cells all have a number where this one has none, or decimals where it has a whole number.
/// A row that is taken for names costs a few bytes, and changes no answer.
pub fn is_header(c: Class, line: &[u8], rest: &[u8]) -> bool {
    let Class::Delimited(d) = c else { return false }; if line.len() >= super::lines::MAX_SPLIT { return true } // is kept whole anyway
    fn cells(l: &[u8], d: u8) -> impl Iterator<Item = &[u8]> { l.strip_suffix(b"\r").unwrap_or(l).split(move |&c| c == d) }
    if cells(line, d).all(|f| !f.is_empty() && !matches!(f.strip_prefix(b"\"").unwrap_or(f).first(), None | Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'"'))) { return true }
    // 0: no number, 1: a whole one, 2: with decimals
    let kinds = |l| cells(l, d).map(|f| super::column::number(f).map_or(0, |x| 1 + (x.1 > 0) as u8)); let own: Vec<u8> = kinds(line).collect(); let mut least = vec![2; own.len()]; let mut n = 0;
    for l in rest.split(|&c| c == b'\n').take(20).filter(|l| l.len() < super::lines::MAX_SPLIT && memchr_iter(d, l).count() + 1 == own.len()).take(3) { for (a, b) in least.iter_mut().zip(kinds(l)) { *a = b.min(*a) } n += 1 }
    n > 0 && own.iter().zip(&least).any(|(a, b)| a < b)
}

// Byte kinds for the free-text splitter: 0 = punctuation, WORD = part of a token, WORD | DIGIT = a digit.
pub(super) const WORD: u8 = 1;
pub(super) const DIGIT: u8 = 2;
pub(super) const KIND: [u8; 256] = {
    let (mut t, mut i) = ([0u8; 256], 0);
    while i < 256 {
        let c = i as u8;
        t[i] = if c.is_ascii_digit() { WORD | DIGIT } else if c.is_ascii_alphabetic() || c == b'_' || c == b'.' || c >= 128 { WORD } else { 0 };
        i += 1;
    }
    t
};

/// Splits line `l`, which starts at `base` in the block. Adds at most `l.len() + 1` values.
pub fn split(class: Class, l: &[u8], base: u32, sk: &mut Vec<u8>, v: &mut Vec<Val>) {
    sk.clear();
    match class { Class::Delimited(d) => delimited(d, l, base, sk, v), Class::Json => json(l, base, sk, v), _ => text(l, base, sk, v, None) }
}
/// Finds a value with a look of its own: gets the line, the place of a digit, the earliest place where the value may begin, and how many values came before; returns start and end.
pub type Special<'a> = &'a mut dyn FnMut(&[u8], usize, usize, usize) -> Option<(usize, usize)>;
/// Splits a line of free text, in which some values are found by `special`.
pub fn split_special(l: &[u8], base: u32, sk: &mut Vec<u8>, v: &mut Vec<Val>, special: Special) { sk.clear(); text(l, base, sk, v, Some(special)) }

fn delimited(d: u8, l: &[u8], base: u32, sk: &mut Vec<u8>, v: &mut Vec<Val>) {
    let (l, cr) = match l { [x @ .., b'\r'] => (x, true), _ => (l, false) };
    let mut s = 0;
    for p in memchr_iter(d, l) { v.push((base + s, base + p as u32)); sk.extend_from_slice(&[SLOT, d]); s = p as u32 + 1 }
    v.push((base + s, base + l.len() as u32)); sk.push(SLOT);
    if cr { sk.push(b'\r') }
}

/// Keys stay in the skeleton; string contents and bare words (numbers, true, null) become values.
fn json(l: &[u8], base: u32, sk: &mut Vec<u8>, v: &mut Vec<Val>) {
    let (mut i, n) = (0, l.len());
    while i < n {
        let c = l[i];
        if c == b'"' {
            let s = i + 1; let mut e = s;
            while let Some(k) = l.get(e..).and_then(|r| memchr2(b'"', b'\\', r)) { e += k; if l[e] == b'"' { break } e += 2 }
            let closed = l.get(e) == Some(&b'"'); if !closed { e = n }
            if closed && l.get(e + 1) == Some(&b':') { sk.extend_from_slice(&l[i..=e]) }
            else { v.push((base + s as u32, base + e as u32)); sk.extend_from_slice(if closed { &[b'"', SLOT, b'"'] } else { &[b'"', SLOT] }) }
            i = (e + 1).min(n);
        } else if c.is_ascii_alphanumeric() || c == b'-' {
            let s = i; while i < n && (l[i].is_ascii_alphanumeric() || matches!(l[i], b'-' | b'+' | b'.')) { i += 1 }
            v.push((base + s as u32, base + i as u32)); sk.push(SLOT);
        } else { sk.push(c); i += 1 }
    }
}

/// Tokens that contain a digit become values; a number followed by letters (`31ms`) keeps the letters in the skeleton.
fn text(l: &[u8], base: u32, sk: &mut Vec<u8>, v: &mut Vec<Val>, mut special: Option<Special>) {
    let (mut lit, mut i, n) = (0, 0, l.len()); // l[lit..] is not yet in the skeleton
    while i < n {
        // find the next digit, remembering where its token starts
        let mut s = i; let mut k = 0;
        while i < n { k = KIND[l[i] as usize]; if k & DIGIT != 0 { break } i += 1; if k == 0 { s = i } }
        if i == n { break }
        // times and ids are one value, whatever is in them
        if let Some(f) = &mut special { if let Some((a, b)) = f(l, i, lit, v.len()) {
            sk.extend_from_slice(&l[lit..a]); sk.push(SLOT); v.push((base + a as u32, base + b as u32)); lit = b; i = b; continue
        } }
        debug_assert!(k & DIGIT != 0);
        let mut e = i; let mut last = i; // end of the token, last digit in it
        while e < n { let k = KIND[l[e] as usize]; if k == 0 { break } if k & DIGIT != 0 { last = e } e += 1 }
        let mut end = e;
        if s == i { // starts with a digit: is it digits[.digits] and then only letters?
            let mut p = s; let mut dot = false;
            while p < e && (l[p].is_ascii_digit() || (l[p] == b'.' && !dot)) { dot |= l[p] == b'.'; p += 1 }
            if last < p { end = last + 1 }
        }
        sk.extend_from_slice(&l[lit..s]); sk.push(SLOT);
        v.push((base + s as u32, base + end as u32));
        lit = end; i = e;
    }
    sk.extend_from_slice(&l[lit..]);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn show(c: Class, l: &str) -> (String, Vec<String>) {
        let (mut sk, mut v) = (vec![], vec![]);
        split(c, l.as_bytes(), 0, &mut sk, &mut v);
        (String::from_utf8(sk).unwrap().replace('\x01', "_"), v.iter().map(|&(a, b)| l[a as usize..b as usize].to_string()).collect())
    }
    fn is(got: (String, Vec<String>), sk: &str, v: &[&str]) { assert_eq!((got.0.as_str(), got.1.iter().map(|s| s.as_str()).collect::<Vec<_>>()), (sk, v.to_vec())) }
    #[test] fn free_text() {
        is(show(Class::Text, "took 31 ms on om2"), "took _ ms on _", &["31", "om2"]);
        is(show(Class::Text, "took 31.5ms, a1b2 v2."), "took _ms, _ _", &["31.5", "a1b2", "v2."]);
        is(show(Class::Text, "no digits"), "no digits", &[]);
        is(show(Class::Text, "1.2.3 7. 8"), "_ _. _", &["1.2.3", "7", "8"]);
    }
    #[test] fn json_values() {
        is(show(Class::Json, r#"{"a": 1, "b": "x\"y", "c": [true, -2.5e+3]}"#), r#"{"a": _, "b": "_", "c": [_, _]}"#, &["1", r#"x\"y"#, "true", "-2.5e+3"]);
        is(show(Class::Json, r#""open\"#), r#""_"#, &["open\\"]);
    }
    #[test] fn fields() { is(show(Class::Delimited(b','), "a,,3\r"), "_,_,_\r", &["a", "", "3"]) }
    #[test] fn classes() {
        assert_eq!(classify(b"a,b\n1,2\n3,4\n"), Class::Delimited(b','));
        assert_eq!(classify(b"{\"a\":1}\n"), Class::Json);
        assert_eq!(classify(b"plain words\nhere\n"), Class::Text);
        assert_eq!(classify(b"\x1f\x8bxx"), Class::Binary);
        assert_eq!(classify(b""), Class::Text);
        for x in ["[1, 2]\n[3]\n[null, {}]", "[\n\"x\",\n\"y\"\n]", "[[1,2],[3]]\n", "[-1.5e3,2]", "\"a \\\"b\\\"\""] { assert_eq!(classify(x.as_bytes()), Class::Json, "{x}") }
        for x in ["[2026-12-22 10:00:01] INFO x\n", "[12:30:01] up\n", "[INFO] x\n", "[1234] pid says\n", "[17.25] usb 1-1: new\n", "\"Well,\" he said\n"] { assert_ne!(classify(x.repeat(9).as_bytes()), Class::Json, "{x}") }
        assert_eq!(classify(b"\"a\";\"1,5\"\n\"b\";\"2,5\"\n"), Class::Delimited(b';')); assert_eq!(classify(b"a\0b c\nd e f g h i j k\n"), Class::Text); assert_eq!(classify(b"\0a\0b\0c"), Class::Binary);
    }
}
