//! Columns of the block: ids, times and 32-bit numbers from all over a block, in lines that are split and in lines that are kept whole. Exact, for any level; damage gives an error.
use std::collections::BTreeSet;
mod sys;
use glasspack::{backend::Backend, block::{Parts, Worker}, view::{Columns, View}, transform::{lines::*, split::classify, Class, Input, Scratch, Step, Streams}};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x9E3779B97F4A7C15) }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 33) as usize % n.max(1) }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str { v[self.below(v.len())] }
}
/// FUZZ=n shifts all seeds, to try new data.
fn seed(n: u64) -> Rng { Rng(n + 1_000_003 * std::env::var("FUZZ").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)) }

fn hex(r: &mut Rng, n: usize, kind: usize) -> String {
    let s: String = (0..n).map(|_| char::from_digit(r.below(16) as u32, 16).unwrap()).collect();
    match kind { 0 => s, 1 => s.to_uppercase(), 2 => s.chars().map(|c| if r.below(2) == 0 { c.to_ascii_uppercase() } else { c }).collect(), _ => (0..n).map(|_| char::from(b'0' + r.below(10) as u8)).collect() }
}
fn uuid(r: &mut Rng, kind: usize) -> String { let h = hex(r, 32, kind); format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]) }
/// One kind of value: what a column holds.
fn values(r: &mut Rng) -> Box<dyn Fn(&mut Rng, usize) -> String> {
    let (k, n, pool) = (r.below(4), [8, 16, 17, 24, 32, 40, 64][r.below(7)], r.below(3) * 40); let old: Vec<String> = (0..pool).map(|_| hex(r, n, k)).collect(); let (t0, step) = (r.below(2_000_000_000) as i64, [0, 1, 90, 90_000][r.below(4)]);
    match r.below(14) {
        0 | 1 => Box::new(move |r, _| if old.is_empty() { hex(r, n, k) } else { old[r.below(old.len())].clone() }), 2 | 3 => Box::new(move |r, _| uuid(r, k)),
        4 => Box::new(move |r, _| match r.below(9) { 0 => hex(r, n - 1, k), 1 => uuid(r, k), 2 => String::new(), 3 => "0".repeat(n), 4 => format!("{}-{}", hex(r, 8, 0), hex(r, 8, 1)), _ => hex(r, n, k) }),
        5..=7 => { let look = r.below(8); let back = r.below(3) * 20; Box::new(move |r, i| { let t = t0 + i as i64 * step - if r.below(30) == 0 { r.below(back) as i64 * step.max(1) } else { 0 }; if r.below(200) == 0 { return r.pick(&["2026-02-30 25:61:61", "Feb 29 10:00:00", "", "-", "0000-00-00 00:00:00", "2026-12-31 23:59:60", "9999-12-31 23:59:59", "2026-1-2 3:4:5"]).into() } time(t, look, r.below(1000)) }) }
        8..=10 => { let (m, d) = ([1., 100., 1e-6, 1e12][r.below(4)], r.below(4) as i32); Box::new(move |r, _| match r.below(60) { 0 => r.pick(&["1e-7", "-0.0", "nan", "NaN", "inf", "0", "", "0.1", "1.0000000116860974e-07", "-0", "1e400", "3.4028234663852886e+38", "0.30000000000000004"]).into(), k => { let x = (r.below(1_000_000) as f64 - 5e5) / 1e5 * m; let x = if k % 2 == 0 { x } else { (x * 10f64.powi(d)).round() / 10f64.powi(d) }; format!("{:?}", x as f32 as f64) } }) }
        11 => { let t0 = 1_000_000_000 + r.below(900_000_000) as i64; let odd = r.below(3) * 9; Box::new(move |r, i| if r.below(100) < odd { (r.next() % 2_000_000_000).to_string() } else { (t0 + i as i64 * step).to_string() }) } // seconds since 1970
        12 => { let mut now = 300; let wide = 1 + r.below(300); let names = r.below(3); let now = std::cell::RefCell::new(move |r: &mut Rng| { if r.below(4) == 0 { now += r.below(wide) } now - r.below(9) }); Box::new(move |r, _| { let p = (now.borrow_mut())(r); let name = r.pick(&["sshd", "cron", "su(pam)"][..1 + names]); format!("{name}[{p}]:") }) } // processes
        _ => Box::new(|r, i| if r.below(2) == 0 { i.to_string() } else { r.next().to_string() }),
    }
}
fn time(t: i64, look: usize, ms: usize) -> String {
    let (d, s) = (t.div_euclid(86400), t.rem_euclid(86400)); let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let z = d + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097; let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153;
    let (mo, da) = (if mp < 10 { mp + 3 } else { mp - 9 }, doy - (153 * mp + 2) / 5 + 1); let y = yoe + era * 400 + (mo <= 2) as i64;
    let (mon, week) = (["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][mo as usize - 1], ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][d.rem_euclid(7) as usize]);
    match look { 0 => format!("{y}-{mo:02}-{da:02} {h:02}:{m:02}:{s:02},{ms:03}"), 1 => format!("{mon} {da:2} {h:02}:{m:02}:{s:02}"), 2 => format!("{week} {mon} {da:02} {h:02}:{m:02}:{s:02} {y}"), 3 => format!("{da:02}/{mon}/{y}:{h:02}:{m:02}:{s:02} +0000"),
        4 => format!("{y}{mo:02}{da:02}-{h}:{m}:{s}:{ms}"), 5 => format!("{y}-{mo:02}-{da:02}T{h:02}:{m:02}:{s:02}.{ms:03}456Z"), 6 => format!("{y}-{mo:02}-{da:02}T{h:02}:{m:02}:{s:02}Z"), _ => format!("{:02}{mo:02}{da:02} {h:02}{m:02}{s:02}", y % 100) }
}
/// Lines of a few shapes with values in them, some with none; two formats in one file; pieces of files that end without a line end.
fn block(r: &mut Rng) -> (Vec<u8>, Vec<u32>) {
    let shapes = ["@ sshd[@]: took @ ms", "@,@,@,@", "{\"id\": \"@\", \"at\": \"@\", \"v\": [@, @, @], \"text\": \"some words of @\"}", "@ - - [@] \"GET /@ HTTP/1.0\" 200", "[@] req-@ x=@", "@", "INFO:@:@", "@\t@", "plain words only", "", "\"@\";\"@\"", "say \u{1} @ and \u{1}A"];
    let n = [1, 9, 70, 900, 6000][r.below(5)]; let some: Vec<(&str, Vec<_>)> = (0..1 + r.below(4)).map(|_| (r.pick(&shapes), (0..6).map(|_| values(r)).collect())).collect(); let words = r.below(2) == 0;
    let (mut b, mut breaks, crlf) = (vec![], vec![], r.below(4) == 0); let (syslog, mut now) = (r.below(4) == 0, 700);
    for i in 0..n {
        if syslog { now += r.below(3) / 2; b.extend(format!("host {}[{}]: ", r.pick(&["sshd", "sshd", "cron"]), now - r.below(2)).bytes()) }
        let (shape, v) = &some[if r.below(3) == 0 { r.below(some.len()) } else { 0 }];
        for (k, part) in shape.split('@').enumerate() { if k > 0 { b.extend(v[k - 1](r, i).bytes()) } b.extend(part.bytes()) }
        if words { for _ in 0..r.below(40) { b.push(b' '); b.extend(r.pick(&["the", "of", "answer", "user", "a", "time", "long", "it", "was"]).bytes()) } }
        match r.below(60) { 0 if !b.is_empty() && b.last() != Some(&b'\n') && breaks.last() != Some(&(b.len() as u32)) => breaks.push(b.len() as u32), 1 => b.push(r.next() as u8), _ => { if crlf { b.push(b'\r') } b.push(b'\n') } }
    }
    if r.below(2) == 0 { b.pop(); while breaks.last().is_some_and(|&p| p as usize > b.len()) { breaks.pop(); } }
    (b, breaks)
}

fn lines(p: &Parts) -> Result<Vec<u8>, String> {
    let v = View::new(p).map_err(|e| e.to_string())?; let mut cols = Columns::default(); let mut o = vec![];
    let ends: Vec<usize> = v.h.no_end.iter().map(|&x| x as usize).collect(); for i in 0..v.h.lines { v.line(i, &mut cols, &mut o).map_err(|e| e.to_string())?; if !ends.contains(&i) { o.push(b'\n') } } Ok(o)
}
fn levels(n: u64, backend: &str, rounds: usize, want: &[u8]) {
    let (mut r, mut w) = (seed(n), Worker::new(&Backend::parse(backend).unwrap()).unwrap()); let mut seen = BTreeSet::new();
    for _ in 0..rounds {
        let (data, breaks) = block(&mut r); let class = classify(&data); let (mut p, mut out) = (vec![], vec![]);
        w.pack(Input { data: &data, breaks: &breaks, starts: &[], class, sample: false }, &mut p).unwrap(); w.unpack(&p, data.len(), &mut out).unwrap(); assert!(out == data, "{class:?}"); seen.insert(p[0] * p[1]);
        for _ in 0..15 {
            let mut q = p.clone(); out.clear();
            for _ in 0..1 + r.below(3) { let i = if r.below(2) == 0 { r.below(q.len().min(60)) } else { r.below(q.len()) }; q[i] = r.next() as u8 }
            if r.below(4) == 0 { q.truncate(r.below(q.len())) }
            let a = w.unpack(&q, data.len(), &mut out).is_ok(); assert!(!a || out.len() == data.len());
            // the same by columns, if it can be read so
            if let Ok(Some(x)) = w.open(&q) { match lines(&x) { Ok(b) => assert!(!a || b == out), Err(e) => assert!(!a, "only by columns: {e}") } }
        }
    }
    eprintln!("{backend}: steps used: {seen:?}"); assert!(want.iter().all(|s| seen.contains(s)), "{backend}: steps used: {seen:?}");
}
#[test] fn default() { levels(1, "zstd:9", 120, &[SHARED_CONTENT]) }
#[test] fn fast() { levels(2, "zstd:3", 200, &[]) }
#[test] fn small() { levels(3, "small", 60, &[]) }
#[test] fn others() { for b in ["xz:1", "lz4", "zstd:19"] { levels(4, b, 40, &[]) } }

/// Damage inside the streams, past the compressor, for every step.
fn streams(step: &dyn Step, n: u64) {
    let (mut r, mut s, mut o) = (seed(n), Scratch::default(), Streams::default()); let mut used = 0;
    for _ in 0..250 {
        let (b, breaks) = block(&mut r); let class = classify(&b); if class == Class::Binary { continue }
        if !step.encode(Input { data: &b, breaks: &breaks, starts: &[], class, sample: false }, &mut s, &mut o) { continue }
        used += (o.step >= SHARED) as usize; let step = glasspack::transform::step(o.step).unwrap(); let v: Vec<Vec<u8>> = o.iter().map(|x| x.to_vec()).collect();
        let decode = |v: &[Vec<u8>], s: &mut Scratch| { let mut out = vec![]; let x: Vec<&[u8]> = v.iter().map(|x| &x[..]).collect(); step.decode(&x, b.len(), s, &mut out).map(|_| out) };
        let back = decode(&v, &mut s).unwrap(); if back != b { let i = (0..b.len()).find(|&i| back[i] != b[i]).unwrap(); let from = b[..i].iter().rposition(|&c| c == b'\n').map_or(0, |k| k + 1); panic!("step {}, {class:?}, byte {i} of {}, breaks {:?}\n{:?}\n{:?}", o.step, b.len(), breaks.iter().filter(|&&p| (p as usize).abs_diff(i) < 300).collect::<Vec<_>>(), String::from_utf8_lossy(&b[from..(i + 200).min(b.len())]), String::from_utf8_lossy(&back[from..(i + 200).min(b.len())])) }
        for _ in 0..60 {
            let mut q = v.clone(); let k = r.below(q.len()); if q[k].is_empty() { continue }
            for _ in 0..1 + r.below(3) { let n = q[k].len(); let i = match r.below(3) { 0 => r.below(n.min(64)), 1 => n - 1 - r.below(n.min(200)), _ => r.below(n) }; q[k][i] = if r.below(3) == 0 { r.next() as u8 } else { r.below(40) as u8 } }
            if r.below(5) == 0 { let n = r.below(q[k].len()); q[k].truncate(n) }
            if let Ok(out) = decode(&q, &mut s) { assert_eq!(out.len(), b.len()) }
        }
    }
    assert!(used > 1, "{used}");
}
#[test] fn damaged_split() { streams(&Shared { content: false, whole: false }, 5); }
#[test] fn damaged_split_by_content() { streams(&Shared { content: true, whole: false }, 6); }
#[test] fn damaged_whole() { streams(&Shared { content: false, whole: true }, 7); }
#[test] fn damaged_whole_by_content() { streams(&Shared { content: true, whole: true }, 8); }

/// Bytes per line of 20,000 lines.
fn size(f: &mut dyn FnMut(usize) -> String) -> f64 {
    let d: String = (0..20_000).map(|i| f(i) + "\n").collect(); let mut w = Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap(); let (mut p, mut o) = (vec![], vec![]); let class = classify(d.as_bytes());
    w.pack(Input { data: d.as_bytes(), breaks: &[], starts: &[], class, sample: false }, &mut p).unwrap(); w.unpack(&p, d.len(), &mut o).unwrap(); assert!(o == d.as_bytes()); p.len() as f64 / 20_000.
}
/// Ids cost their bytes, in a table, in a log and in free text; one that comes again costs less.
#[test] fn ids_cost_their_bytes() {
    let mut r = seed(9); let old: Vec<String> = (0..500).map(|_| uuid(&mut r, 0)).collect();
    let s = [size(&mut |_| uuid(&mut r, 0)), size(&mut |i| format!("{i},{},{}", hex(&mut r, 16, 1), i % 5)), size(&mut |_| format!("GET /item/{} done", hex(&mut r, 40, 0))), size(&mut |_| old[r.below(500)].clone())];
    assert!(s[0] < 16.2 && s[1] < 8.3 && s[2] < 20.2 && s[3] < 1.7, "{s:?}");
}
/// 32-bit numbers cost four bytes, alone, in a table and in JSON; short decimals among them less; a number of 64 bits stays what it is.
#[test] fn floats_cost_four_bytes() {
    let mut r = seed(9); let f = |r: &mut Rng| format!("{:?}", (r.below(1 << 24) as f32 / 1234.5) as f64);
    let s = [size(&mut |_| f(&mut r)), size(&mut |i| format!("{i},{},x", f(&mut r))), size(&mut |i| format!("{{\"i\": {i}, \"v\": [{}, {}]}}", f(&mut r), f(&mut r))), size(&mut |_| format!("{:?}", (r.below(10_000) as f64 / 100.) as f32 as f64))];
    assert!(s[0] < 4.1 && s[1] < 4.2 && s[2] < 8.3 && s[3] < 2.0, "{s:?}");
}
/// A clock costs next to nothing, also if lines of other shapes stand between, and in lines of free text.
#[test] fn one_clock() {
    let mut r = seed(9); let text = "the quick fox and what came of it when nobody was there to see how it went on and on"; let mut words = |i: usize, clock: bool| { let (a, b) = (r.below(40), 40 + r.below(40)); format!("{} {}", if clock { time(1_700_000_000 + i as i64 * 7, 0, 0) } else { "x".into() }, &text[a..b]) };
    let t = [size(&mut |i| words(i, true)), size(&mut |i| words(i, false))]; assert!(t[0] < t[1] + 0.3, "{t:?}");
    let mut r = seed(10); let mut at = 1_700_000_000; let mut log = |look: usize| size(&mut |_| { at += r.below(9) as i64; let v = r.below(8); format!("{} {}", if look == 9 { at.to_string() } else { time(at, look, 0) }, ["login", "logout", "error 7 in x", "opened a file", "closed 3 files", "restart", "disk 2 is full", "user 5 asks"][v]) });
    for look in [1, 2, 6] { let s = log(look); assert!(s < 0.95, "{look}: {s}") }
}
/// The lines of one process stand close together, and the next process has the next number.
#[test] fn processes() {
    let mut r = seed(9); let mut now = 1000; let shapes = ["session opened for user a", "session closed", "Invalid user from 10.0.0.1 port 22", "check pass", "bye 7", "error 3 in 4"];
    let s = size(&mut |_| { if r.below(3) == 0 { now += 1 + r.below(2) } format!("host sshd[{}]: {}", now - r.below(2), shapes[r.below(6)]) }); assert!(s < 0.85, "{s}");
    // two in a line, and programs that keep their number
    size(&mut |i| format!("a[{}]: b[{}]: c[7]: {}", r.below(1 + i % 7), r.below(9), ["x", "y 1", "z[3]: 2"][r.below(3)])); size(&mut |i| if i % 3 == 0 { format!("b[{}]: a[5]: x", i % 5) } else { format!("a[{}]: y", 10 + i % 7) });
}
/// Eight digits after the point leave no room in 64 bits for the year 9999; after a comma they are no fraction, but the next cell.
#[test] fn far_times() {
    let mut w = Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap();
    for sep in [".", ","] { for y in ["9999", "0000", "2262", "1677"] {
        let d: String = (0..3000u64).map(|i| format!("{y}-12-31 23:{:02}:{:02}{sep}{:08},{}\n", i / 60 % 60, i % 60, i * 7919 % 100_000_000, i % 7)).collect(); let (mut p, mut o) = (vec![], vec![]);
        w.pack(Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut p).unwrap(); w.unpack(&p, d.len(), &mut o).unwrap(); assert!(o == d.as_bytes());
    } }
}
/// A search looks at each day only once for words without a digit: no line may be missed, and the block has to be searched by columns.
#[test] fn words_in_times() {
    use glasspack::grep::{How, Pattern}; let (mut r, mut by_columns) = (seed(10), 0); let mut w = Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap();
    for round in 0..24 {
        let (look, step) = (round % 8, [600, 7200, 90_000][r.below(3)]); let mut t = 1_100_000_000 + r.below(500_000_000) as i64; let mut d = String::new();
        for i in 0..3000 { t += r.below(step) as i64; let at = if r.below(50) == 0 { t - 400 * 86400 } else { t }; d += &format!("{} {}\n", time(at, look, r.below(1000)), match r.below(4) { 0 => format!("open {i}"), 1 => format!("user root{} left", r.below(9)), 2 => "Julia may sat".into(), _ => format!("took {} ms", r.below(500)) }) }
        let mut p = vec![]; w.pack(Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut p).unwrap(); let Some(x) = w.open(&p).unwrap() else { continue }; let v = View::new(&x).unwrap();
        for a in ["Jul", "jul", "Sun", "Dec|Tue", "Jul|sshd", "T", "Z", " ", "-", "/", "/Aug/", "Mar  ", "Feb 0", "Fri Jan", "[JF]an", "20", "ju"] { for ignore_case in [false, true] {
            let re = Pattern::new(a, How { ignore_case, ..Default::default() }).unwrap(); let Some(c) = re.candidates(&v).unwrap() else { continue }; by_columns += 1; assert!(c.windows(2).all(|w| w[0] < w[1]));
            let re = regex::bytes::RegexBuilder::new(a).case_insensitive(ignore_case).build().unwrap(); for (i, l) in d.lines().enumerate() { assert!(!re.is_match(l.as_bytes()) || c.binary_search(&(i as u32)).is_ok(), "{a} {look}: {l}") }
        } }
    }
    assert!(by_columns > 200, "{by_columns}");
}

/// Pieces of a line: from inside one value over what is between to inside another, or up to more bytes than a search looks for.
fn piece(r: &mut Rng, l: &str) -> Option<String> {
    let b = l.as_bytes(); let word = |c: u8| c.is_ascii_alphanumeric() || b"-:._/,".contains(&c); let mut v = vec![]; let mut i = 0; // words with a digit in them
    while i < b.len() { let e = i + b[i..].iter().take_while(|c| word(**c)).count(); if b[i..e].iter().any(u8::is_ascii_digit) { v.push((i, e)) } i = e + 1 }
    let (a, e) = if v.len() > 1 && r.below(4) > 0 { let k = r.below(v.len() - 1); let m = (k + 1 + r.below(2)).min(v.len() - 1); (v[k].0 + r.below(v[k].1 - v[k].0), v[m].0 + 1 + r.below(v[m].1 - v[m].0)) } else { let a = r.below(b.len()); (a, a + 2 + r.below(90)) };
    l.get(a..e.min(b.len())).filter(|t| t.len() > 1).map(|t| t.to_string())
}
/// Whatever lies in a line, over one value, two or three, the search by columns finds the line; also for many texts at once.
#[test] fn over_edges() {
    use glasspack::grep::{How, Pattern}; let mut r = seed(11); let mut w = Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap(); let (mut by_columns, mut found) = (0, 0);
    // how many searches can use the columns is chance: with FUZZ=361005 and 361037 it was 874 and 884 after 150 rounds. So with FUZZ it goes on for up to twice as many; without it the same 150 rounds have to be enough, else a search that uses them less often would not be noticed
    let more = if std::env::var_os("FUZZ").is_some() { 300 } else { 150 };
    for round in 0..more { if round >= 150 && by_columns > 1000 && found > 1500 { break }
        let d = if round % 3 > 0 { block(&mut r).0 } else { // two shapes that are split, others that are kept whole
            let v: Vec<_> = (0..4).map(|_| values(&mut r)).collect(); let mid: Vec<&str> = (0..3).map(|_| r.pick(&[" to ", " ", " at ", ",", " - ", " x="])).collect(); let mut o = String::new();
            for i in 0..[40, 400, 4000][r.below(3)] { o += &if r.below(3) == 0 { format!("{}{}{}{}{}{}{} ok {}\n", "ab ".repeat(r.below(40)), v[0](&mut r, i), mid[0], v[1](&mut r, i), mid[1], v[2](&mut r, i), mid[2], "ef ".repeat(r.below(40))) } else { format!("{} took {} ms\n", v[3](&mut r, i), r.below(999)) } } o.into_bytes() };
        let class = if round % 2 == 0 { Class::Text } else { classify(&d) }; let mut p = vec![]; w.pack(Input { data: &d, breaks: &[], starts: &[], class, sample: false }, &mut p).unwrap(); let Some(x) = w.open(&p).unwrap() else { continue }; let v = View::new(&x).unwrap(); let lines: Vec<&[u8]> = d.split(|&c| c == b'\n').collect();
        for _ in 0..60 {
            let n = if r.below(12) == 0 { [2, 8, 32][r.below(3)] } else { 1 }; let other = n > 1 && r.below(2) == 0; let some: Vec<String> = (0..n * 3).filter_map(|_| { let l = std::str::from_utf8(lines[r.below(lines.len())]).ok().filter(|l| l.len() > 2)?; piece(&mut r, l) }).take(n).collect(); if some.is_empty() { continue }
            let some: Vec<String> = if other { some.iter().map(|t| t.chars().map(|c| if c.is_ascii_digit() { char::from(b'0' + r.below(10) as u8) } else { c }).collect()).collect() } else { some };
            let a = some.iter().map(|t| regex::escape(t)).collect::<Vec<_>>().join("|"); let ignore_case = r.below(6) == 0; let Some(c) = Pattern::new(&a, How { ignore_case, ..Default::default() }).unwrap().candidates(&v).unwrap() else { continue }; by_columns += 1; assert!(c.windows(2).all(|w| w[0] < w[1]));
            let re = regex::bytes::RegexBuilder::new(&a).case_insensitive(ignore_case).build().unwrap(); for (i, l) in lines.iter().enumerate() { if re.is_match(l) { found += 1; assert!(c.binary_search(&(i as u32)).is_ok(), "{class:?} {a}: {}", l.escape_ascii()) } }
        }
    }
    assert!(by_columns > 1000 && found > 1500, "{by_columns} {found}");
}
/// Tables and records of which some rows are not like the others, with times and numbers side by side: a query that reads columns gives the same rows as one that reads lines.
#[test] fn cells() {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cells-{}", std::env::var("FUZZ").unwrap_or_default())); std::fs::create_dir_all(&d).unwrap(); let mut r = seed(12); let mut rows = 0;
    let run = |a: &[&str]| { let o = sys::Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(&d).output().unwrap(); (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()) };
    for _ in 0..60 {
        let json = r.below(4) == 0; let sep = r.pick(&[",", ",", ",", ";", "\t"]); let n = [30, 300, 2000][r.below(3)]; let t0 = r.below(2_000_000_000) as i64; let kinds: Vec<usize> = (0..2 + r.below(4)).map(|_| r.below(9)).collect(); let (uneven, quote) = (r.below(3) * 30, r.pick(&["\"", ""]));
        let cell = |r: &mut Rng, k: usize, i: usize| match k { 0..=2 => { let t = time(t0 + i as i64, [1, 6, 7][k], 0); if json || r.below(2) == 0 { t } else { t.replace('T', " ").replace('Z', "") } }, 3..=5 => format!("{}", 100 + r.below(900)), 6 => uuid(r, 0), 7 => format!("a{}b7", r.below(999)), _ => String::new() };
        let mut o = String::new(); if !json { o += &(0..kinds.len()).map(|k| format!("c{k}")).collect::<Vec<_>>().join(sep); o += "\n" }
        for i in 0..n {
            if json { o += &if i % 3 > 0 { format!("{{\"c0\": {quote}{}{quote}, \"c1\": {}}}\n", cell(&mut r, kinds[0], i), 100 + r.below(900)) } else { format!("{}\n", r.pick(&["7", "\"a 5\"", "INFO 3 ms"])) }; continue }
            let mut v: Vec<String> = kinds.iter().map(|&k| cell(&mut r, k, i)).collect(); if r.below(100) < uneven { v.truncate(1 + r.below(v.len())) } o += &v.join(sep); o += "\n"
        }
        let name = if json { "a.jsonl" } else { "a.csv" }; std::fs::write(d.join(name), &o).unwrap(); let _ = std::fs::remove_file(d.join("a.glass")); assert_eq!(run(&["pack", name, "-o", "a.glass"]).0, Some(0));
        for q in [&["--select", "c0,c1"][..], &["--where", "c1 > 500", "--json"], &["--count-by", "c1"]] { let mut a = vec!["query", "a.glass", name]; a.extend(q); let x = run(&a); a.push("--plain"); assert_eq!(x, run(&a), "{q:?}\n{}", &o[..o.len().min(400)]); rows += x.1.lines().count() }
    }
    assert!(rows > 20_000, "{rows}"); let _ = std::fs::remove_dir_all(&d);
}
/// Prose with an id in each line gets 2% smaller if the ids are cut out, but slower to read: it stays plain. With 32-bit numbers instead it gets much smaller.
#[test] fn small_gains() {
    let mut r = seed(13); let words: Vec<String> = (0..3000).map(|_| (0..2 + r.below(7)).map(|_| r.pick(&["e", "t", "a", "o", "i", "n", "s", "h", "r", "d", "l", "u"])).collect()).collect();
    let mut step = |id: bool, backend: &str| {
        let mut d = String::new(); while d.len() < 800_000 { for _ in 0..1 + r.below(8) { d += &words[r.below(3000)]; d.push(' ') } d += &if id { uuid(&mut r, 0) } else { format!("{:?}", (r.below(1 << 24) as f32 / 1234.5) as f64) }; d += " x\n" }
        let mut p = vec![]; Worker::new(&Backend::parse(backend).unwrap()).unwrap().pack(Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut p).unwrap(); p[0]
    };
    assert_eq!([step(true, "zstd:9"), step(true, "zstd:3"), step(false, "zstd:9")], [0, 0, 1]);
}
/// 32-bit numbers in lines that share no values: they are still stored as such, not as text.
#[test] fn numbers_alone() {
    let mut r = seed(14); let mut d = String::new(); while d.len() < 700_000 { d += &format!("INFO:{:?}:{}[{}]: user {}\n", ((r.below(400) as f32 - 200.) / 100.) as f64, r.pick(&["alpha", "beta", "gamma"]), 296 + r.below(12), r.below(10_000)) }
    let mut p = vec![]; Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap().pack(Input { data: d.as_bytes(), breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut p).unwrap();
    let mut q = vec![]; let plain: String = d.lines().map(|l| { let (a, b) = l[5..].split_once(':').unwrap(); format!("INFO:{:.2}:{b}\n", a.parse::<f64>().unwrap()) }).collect();
    Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap().pack(Input { data: plain.as_bytes(), breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut q).unwrap();
    assert!(p.len() * 100 < q.len() * 110, "{} {}", p.len(), q.len());
}
