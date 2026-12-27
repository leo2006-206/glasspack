//! The letter rule: codes such as `\u0439` in JSON are stored as letters. Every byte comes back, also line by line, and a search misses nothing.
use glasspack::{backend::Backend, block::Worker, grep::{How, Pattern}, transform::{letters, Class, Input}, view::{Columns, View}};

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0.wrapping_mul(0x9E3779B97F4A7C15) >> 33) as usize % n.max(1) }
    fn pick<'a, T: ?Sized>(&mut self, v: &[&'a T]) -> &'a T { v[self.below(v.len())] }
}
/// FUZZ=n shifts all seeds, to try new data.
fn seed(n: u64) -> Rng { Rng(n + 1_000_003 * std::env::var("FUZZ").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)) }
const ODD: &[&[u8]] = &[b"\\\\u0439", b"\\\\\\u0439", b"\\u043", b"\\u", b"\\", b"\\\\", b"\\uD83D", b"\\ud83d", b"\\ude00", b"\\ud83d\\u0439", b"\\ude00\\ud83d", b"\\u0041", b"\\u0002", b"\\u007f", b"\\u0080", b"\\uffff", b"\\ufeff", b"\\u04Af", b"\\u04AF",
    "й".as_bytes(), "é€😀".as_bytes(), b"\xef\xbb\xbf", b"\xd0", b"\xb9", b"\xff\xfe", b"\xf0\x9f\x98", b"\xc0\x80", b"\xed\xa0\x80", b"\\\"", b"\\/", b"\\n", b"\x01A", b"\0", b"\r", b"\\\xd0\xb9", b"u0439", b"\"", b"{", b"\n", b"\\\n"];
fn codes(r: &mut Rng, o: &mut Vec<u8>, upper: bool) {
    let c = match r.below(9) { 0 => 0x1f600 + r.below(80) as u32, 1 => 0x4e00 + r.below(3000) as u32, 2 => 0xe0 + r.below(30) as u32, _ => 0x430 + r.below(32) as u32 };
    for u in char::from_u32(c).unwrap().encode_utf16(&mut [0; 2]) { o.extend_from_slice(if upper { format!("\\u{u:04X}") } else { format!("\\u{u:04x}") }.as_bytes()) }
}
/// JSON lines or something like it, and where pieces of files end.
fn block(r: &mut Rng) -> (Vec<u8>, Vec<u32>) {
    let (mut o, mut breaks) = (vec![], vec![]); let (upper, odd, n, cut, like) = (r.below(4) == 0, [0, 0, 3, 30][r.below(4)], [30, 300, 3000][r.below(3)], r.below(3) * 20, r.below(2) == 0);
    for i in 0..n {
        let part = |r: &mut Rng, o: &mut Vec<u8>| for _ in 0..r.below(12) { match r.below(100) { x if x < odd => o.extend_from_slice(r.pick(ODD)), x if x < 80 => { let other = r.below(200) == 0 && odd > 0; codes(r, o, upper != other) }, _ => o.extend_from_slice(r.pick(&[" ", "a", "fe", "city ", "u", "12"]).as_bytes()) } };
        o.extend_from_slice(format!("{{\"id\": {i}, \"").as_bytes()); if like { o.extend_from_slice(b"\\u0438\\u043c\\u044f") } else { part(r, &mut o) } o.extend_from_slice(b"\": \""); part(r, &mut o); o.extend_from_slice(if like { b"\"}\n" } else { r.pick(&[&b"\"}\n"[..], b"\"}\r\n", b"\"", b" \\u0439}\n"]) });
        if cut > 0 && r.below(cut) == 0 && !o.is_empty() { let k = r.below(o.len().min(14)); o.truncate(o.len() - k); if o.last().is_some_and(|&c| c != b'\n') && breaks.last().is_none_or(|&b| (b as usize) < o.len()) { breaks.push(o.len() as u32) } }
    }
    // pieces can end anywhere, also in a code or in a letter
    if cut > 0 { for _ in 0..r.below(40) { breaks.push(r.below(o.len()) as u32) } breaks.sort_unstable(); breaks.retain(|&b| b > 0 && o[b as usize - 1] != b'\n') }
    breaks.retain(|&b| (b as usize) < o.len()); breaks.dedup(); (o, breaks)
}
/// The lines of a block: a break ends one, too.
fn lines<'a>(d: &'a [u8], breaks: &[u32]) -> Vec<&'a [u8]> {
    let (mut o, mut at) = (vec![], 0); for i in 0..d.len() { if breaks.contains(&(i as u32)) && i > at { o.push(&d[at..i]); at = i } if d[i] == b'\n' { o.push(&d[at..i]); at = i + 1 } } if at < d.len() { o.push(&d[at..]) } o
}

fn levels(n: u64, backend: &str, rounds: usize) {
    let mut r = seed(n); let mut w = Worker::new(&Backend::parse(backend).unwrap()).unwrap(); let (mut used, mut seen) = (0, 0);
    for _ in 0..rounds {
        let (d, breaks) = block(&mut r); let x = Input { data: &d, breaks: &breaks, starts: &[], class: Class::Json, sample: false }; let mut p = vec![]; w.pack(x, &mut p).unwrap(); let mut o = vec![]; w.unpack(&p, d.len(), &mut o).unwrap(); assert!(o == d);
        let with = p[1] == letters::ID && p[0] > 0; assert!(!with || letters::read(&x).is_some()); used += with as usize;
        let mut q = vec![]; w.pack(Input { class: Class::Text, ..x }, &mut q).unwrap(); assert!(q[0] < 2 && (q[0] == 0 || q[1] != letters::ID)); // only in JSON
        if let Some(x) = w.open(&p).unwrap() {
            let v = View::new(&x).unwrap(); let mut cols = Columns::default(); let l = lines(&d, &breaks); assert_eq!(l.len(), v.h.lines); let mut o = vec![]; seen += with as usize;
            for (i, l) in l.iter().enumerate() { o.clear(); v.line(i, &mut cols, &mut o).unwrap(); assert_eq!(&o, l) }
            for a in ["\\\\u04", "u04", "043", "\\\\u0439", "й", "ity", "city \\\\u", "1 a", "u12", "😀", "fe", "\\\\"] { for ignore_case in [false, true] {
                let re = Pattern::new(a, How { ignore_case, ..Default::default() }).unwrap(); let Some(c) = re.candidates(&v).unwrap() else { continue }; for (i, l) in l.iter().enumerate() { assert!(!re.is_match(l) || c.contains(&(i as u32)), "{a}: {}", l.escape_ascii()) }
            } }
        }
        // damage: an error or other bytes, never a crash or more than asked for
        for _ in 0..6 { let mut q = p.clone(); let i = if r.below(2) == 0 { r.below(q.len().min(12)) } else { r.below(q.len()) }; q[i] ^= 1 << r.below(8); o.clear(); if w.unpack(&q, d.len(), &mut o).is_ok() { assert_eq!(o.len(), d.len()) } if let Ok(Some(x)) = w.open(&q) { if let Ok(v) = View::new(&x) { let mut c = Columns::default(); for i in 0..v.h.lines { o.clear(); if v.line(i, &mut c, &mut o).is_err() { break } } } } }
    }
    eprintln!("{backend}: {used} of {rounds} with letters, {seen} read by columns"); assert!(used > 0 && (seen > 0 || rounds < 100));
}
#[test] fn default() { levels(1, "zstd:9", 120) }
#[test] fn fast() { levels(2, "zstd:3", 200) }
#[test] fn small() { levels(3, "small", 40) }
#[test] fn others() { levels(4, "lz4", 40); levels(5, "xz:1", 30) }

/// Whatever is part of a line as it was, what `need` makes of it is part of the line with letters.
#[test] fn needed() {
    let mut r = seed(6); let mut n = 0;
    for _ in 0..200 {
        let (d, breaks) = block(&mut r); let Some((t, upper, [b, _])) = letters::read(&Input { data: &d, breaks: &breaks, starts: &[], class: Class::Json, sample: false }) else { continue };
        let (l, m) = (lines(&d, &breaks), lines(&t, &b)); assert_eq!(l.len(), m.len());
        for (l, m) in l.iter().zip(&m) {
            let mut o = vec![]; letters::print(m, upper, usize::MAX, &mut o); assert_eq!(&o, l); let has = |x: &[u8]| m.windows(x.len()).any(|w| w == x);
            for _ in 0..20 { let a = r.below(l.len()); let e = a + r.below((l.len() - a).min(24) + 1); if let Some(x) = letters::need(&l[a..e]) { n += 1; assert!(has(&x), "{} in {}", l[a..e].escape_ascii(), l.escape_ascii()) } }
        }
    }
    assert!(n > 10_000, "{n}");
}

/// Plain text of any length, between letters and at the end, with and without raw letters.
#[test] fn lengths() {
    for n in 0..140 { for z in ["", "й", "é€"] {
        let d = format!("{0}{1}{2}{1}{0}{z}{1}", "\\u0439\\ud83d\\ude00".repeat(20), "x".repeat(n), "\\u6771"); let (t, upper, _) = letters::read(&Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Json, sample: false }).unwrap();
        let mut o = vec![]; letters::print(&t, upper, d.len(), &mut o); assert_eq!(o, d.as_bytes()); for i in 0..t.len() { letters::print(&t[i..], upper, 50, &mut o); letters::print(&t[..i], upper, 50, &mut o) }
    } }
}

/// What is turned into letters, and what is not.
#[test] fn turned() {
    let read = |s: &str| { let d = format!("{s}{}", "\\u0439".repeat(40)); letters::read(&Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Json, sample: false }).map(|x| String::from_utf8(x.0).unwrap().trim_end_matches('й').to_string()) };
    for (a, b) in [("\\u0436\\u00e9", "жé"), ("\\ud83d\\ude00", "😀"), ("\\\\u0436", "\\\\u0436"), ("\\\\\\u0436", "\\\\ж"), ("\\u0041\\u000a\\/\\\"", "\\u0041\\u000a\\/\\\""), ("\\u04AF", "\\u04AF"), ("\\ud83d x \\ude00", "\\ud83d x \\ude00"), ("ж", "\u{2}ж")] { assert_eq!(read(a).as_deref(), Some(b), "{a}") }
    assert_eq!(read("\u{2}"), None); assert_eq!(read(&"text ".repeat(5000)), None);
    for (l, x) in [("apples", Some("pples")), ("u0439", None), ("u04", None), ("cafe", None), ("under", Some("under")), ("name\\\": ", Some("name")), ("йод", Some("\u{2}й\u{2}о\u{2}д")), ("u0439abc", Some("abc")), ("\\u0439abc", Some("abc")), ("Paris", Some("Paris"))] { assert_eq!(letters::need(l.as_bytes()).map(|x| String::from_utf8(x).unwrap()).as_deref(), x, "{l}") }
}

/// Long texts in which letters stand as they are, between ones with codes: each letter takes a byte more there, and the text to look for must still not be too long.
#[test] fn long_and_raw() {
    let mut r = seed(7); let mut w = Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap(); let (mut n, mut seen) = (0, 0);
    for _ in 0..100 {
        let base = [0x430, 0x4e00, 0x1f600][r.below(3)]; let words: Vec<String> = (0..8).map(|_| (0..2 + r.below(6)).map(|_| char::from_u32(base + r.below(24) as u32).unwrap()).chain([' ']).collect()).collect(); let mut d = String::new(); let mut raw = vec![];
        for i in 0..1500 {
            let t: String = (0..1 + r.below(6)).map(|_| words[r.below(8)].as_str()).collect(); let mut o = vec![]; for c in t.encode_utf16() { if c < 128 { o.push(c as u8) } else { o.extend_from_slice(format!("\\u{c:04x}").as_bytes()) } }
            let l = format!("{{\"id\": {i}, \"text\": \"{}\", \"city\": \"x\"}}", if r.below(40) == 0 { raw.push(i); t } else { String::from_utf8(o).unwrap() }); d += &l; d += "\n"
        }
        let mut p = vec![]; w.pack(Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Json, sample: false }, &mut p).unwrap(); seen += (p[0] == 2) as usize; let Some(x) = w.open(&p).unwrap() else { continue }; let v = View::new(&x).unwrap(); let l: Vec<&str> = d.lines().collect(); if raw.is_empty() { continue }
        for _ in 0..40 {
            let t: Vec<char> = l[raw[r.below(raw.len())]].chars().collect(); let a = r.below(t.len() - 2); let a: String = t[a..t.len().min(a + 2 + r.below(50))].iter().collect(); let re = Pattern::new(&regex::escape(&a), How { ignore_case: r.below(5) == 0, ..Default::default() }).unwrap();
            let Some(c) = re.candidates(&v).unwrap() else { continue }; n += 1; for (i, l) in l.iter().enumerate() { assert!(!re.is_match(l.as_bytes()) || c.contains(&(i as u32)), "{a}: {l}") }
        }
    }
    assert!(seen > 50 && n > 150, "{seen} {n}");
}
