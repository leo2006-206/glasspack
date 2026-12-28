//! Random blocks must come back exactly; damaged ones must give an error, never a crash.
use glasspack::{backend::Backend, block::Worker, transform::{split::classify, Class, Input}};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x9E3779B97F4A7C15) }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 33) as usize % n }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str { v[self.below(v.len())] }
}
const CLASSES: [Class; 6] = [Class::Text, Class::Json, Class::Delimited(b','), Class::Delimited(b'\t'), Class::Delimited(b';'), Class::Delimited(b'|')];

fn value(r: &mut Rng) -> String {
    match r.below(12) {
        0 => format!("{}", r.next() as i64), 1 => format!("{}", r.below(100)), 2 => format!("-{}", r.below(3)), 3 => format!("{:06}", r.below(1000)),
        4 => format!("{}.{:02}", r.below(50), r.below(100)), 5 => "".into(), 6 => format!("{:x}", r.next()), 7 => r.pick(&["true", "null", "-0", "0.0", "1.", ".5", "00", "1e9", "NaN"]).into(),
        8 => format!("{}", 1_700_000_000 + r.below(9999)), 9 => r.pick(&["\"", "\\", "\\\"", "a\\", "\u{1}", "é", "\r", "{", "}", ",", "\t", "|"]).into(), 10 => "9".repeat(r.below(25)), _ => r.pick(&["om1", "om2", "rs1"]).into(),
    }
}
fn block(r: &mut Rng) -> (Vec<u8>, Vec<u32>) {
    let shapes = ["took @ ms on @", "@,@,@,@", "@\t@", "{\"a\": @, \"b\": \"@\", \"c\": [@, @]}", "2026-12-@T@:@:@.@Z [@] x=@", "@", "", "}", "plain words only", "@;@|@"];
    let (mut b, mut breaks) = (vec![], vec![]);
    let n = [3, 50, 700, 9000][r.below(4)]; let some: Vec<&str> = (0..1 + r.below(4)).map(|_| r.pick(&shapes)).collect();
    for _ in 0..n {
        for (i, part) in r.pick(&some).split('@').enumerate() { if i > 0 { b.extend(value(r).bytes()) } b.extend(part.bytes()) }
        match r.below(30) { 0 => { if !b.is_empty() && b.last() != Some(&b'\n') && breaks.last() != Some(&(b.len() as u32)) { breaks.push(b.len() as u32) } } 1 => b.extend(b"\r\n"), 2 => b.push(r.next() as u8), _ => b.push(b'\n') }
    }
    if r.below(2) == 0 { b.pop(); while breaks.last().is_some_and(|&p| p as usize > b.len()) { breaks.pop(); } }
    (b, breaks)
}

fn round_trip(w: &mut Worker, data: &[u8], breaks: &[u32], class: Class) -> Vec<u8> {
    let (mut p, mut out) = (vec![], vec![]);
    w.pack(Input { data, breaks, starts: &[], class, sample: false }, &mut p).unwrap();
    w.unpack(&p, data.len(), &mut out).unwrap(); assert!(out == data, "{class:?}"); p
}

/// FUZZ=n shifts all seeds, to try new data.
fn seed(n: u64) -> Rng { Rng(n + 1_000_003 * std::env::var("FUZZ").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)) }

fn random(n: u64) { random_on(n, "zstd:1") }
fn random_on(n: u64, backend: &str) {
    let shaped = blocks(seed(n), backend);
    // `small` packs both forms in full, and in such short blocks the plain one mostly wins
    assert!(shaped > 5 || backend == "small" && (shaped > 0 || std::env::var_os("FUZZ").is_some()), "the transform was hardly used: {shaped}");
}
/// Every block comes back, and a damaged one gives no more than its length. Returns for how many the transform was used.
fn blocks(mut r: Rng, backend: &str) -> usize {
    let mut w = Worker::new(&Backend::parse(backend).unwrap()).unwrap(); let mut shaped = 0;
    for _ in 0..150 {
        let (b, breaks) = block(&mut r); let class = if r.below(3) == 0 { CLASSES[r.below(6)] } else { classify(&b) };
        let p = round_trip(&mut w, &b, &breaks, class); shaped += p[0] as usize;
        for _ in 0..12 {
            let mut q = p.clone(); let mut out = vec![];
            for _ in 0..1 + r.below(3) { let i = if r.below(2) == 0 { r.below(q.len().min(40)) } else { r.below(q.len()) }; q[i] = r.next() as u8 }
            if r.below(4) == 0 { q.truncate(r.below(q.len())) }
            let _ = w.unpack(&q, b.len(), &mut out); assert!(out.len() <= b.len() + 1);
        }
    }
    shaped
}
/// `random_small` with FUZZ=328702, found on a real Windows 11: `small` takes the plain form for all 150 blocks. That is allowed, for it is the smaller one, and everything comes back; with zstd the same blocks do get their shapes.
#[test] fn random_small_all_plain() { let r = || Rng(8 + 1_000_003 * 328_702); let n = blocks(r(), "small"); println!("small: {n}"); assert!(blocks(r(), "zstd:1") > 5) }
#[test] fn random_1() { random(1) }
#[test] fn random_2() { random(22) }
#[test] fn random_3() { random(333) }
#[test] fn random_4() { random(4444) }
#[test] fn random_xz() { random_on(5, "xz:0") }
#[test] fn random_lz4() { random_on(6, "lz4") }
#[test] fn random_small() { random_on(8, "small") }
#[test] fn random_store() { random_on(7, "store") }

/// Damage inside the transformed streams, past the compressor: feed the decoder directly.
fn streams(n: u64) { use glasspack::transform::lines::{Content, Lines}; streams_of(&Lines, n); streams_of(&Content, n) }
fn streams_of(step: &dyn glasspack::transform::Step, n: u64) {
    use glasspack::transform::{Scratch, Streams};
    let (mut r, mut s, mut o) = (seed(n), Scratch::default(), Streams::default()); let mut used = 0;
    for _ in 0..400 {
        let (b, breaks) = block(&mut r); let class = classify(&b); if class == Class::Binary { continue }
        if !step.encode(Input { data: &b, breaks: &breaks, starts: &[], class, sample: false }, &mut s, &mut o) { continue }
        used += 1; let v: Vec<Vec<u8>> = o.iter().map(|x| x.to_vec()).collect();
        let decode = |v: &[Vec<u8>], s: &mut Scratch| { let mut out = vec![]; let x: Vec<&[u8]> = v.iter().map(|x| &x[..]).collect(); step.decode(&x, b.len(), s, &mut out).map(|_| out) };
        assert!(decode(&v, &mut s).unwrap() == b);
        for _ in 0..40 {
            let mut q = v.clone(); let k = r.below(q.len()); if q[k].is_empty() { continue }
            for _ in 0..1 + r.below(3) { let n = q[k].len(); let i = if r.below(2) == 0 { r.below(n.min(64)) } else { r.below(n) }; q[k][i] = r.next() as u8 }
            if r.below(5) == 0 { let n = r.below(q[k].len()); q[k].truncate(n) }
            if let Ok(out) = decode(&q, &mut s) { assert_eq!(out.len(), b.len()) }
        }
    }
    assert!(used > 100, "{used}");
}
#[test] fn damaged_streams_1() { streams(5) }
#[test] fn damaged_streams_2() { streams(66) }

#[test] fn extremes_zstd() { extremes(Backend::parse("zstd:3").unwrap()) }
#[test] fn extremes_large_blocks() { extremes(Backend { block: glasspack::transform::MAX_BLOCK, ..Backend::parse("zstd:1").unwrap() }) }
#[test] fn extremes_xz() { extremes(Backend::parse("xz:0").unwrap()) }
#[test] fn extremes_lz4() { extremes(Backend::parse("lz4").unwrap()) }
#[test] fn extremes_small() { extremes(Backend { block: 1 << 20, ..Backend::parse("small").unwrap() }) }
#[test] fn extremes_store() { extremes(Backend::parse("store").unwrap()) }
fn extremes(b: Backend) {
    let mut w = Worker::new(&b).unwrap(); let mut r = Rng(7);
    let n = b.block; let rep = |s: &str| s.bytes().cycle().take(n).collect::<Vec<u8>>();
    let mut cases = vec![vec![], b"\n".to_vec(), b"x".to_vec(), rep("\n"), rep("1\n"), rep("1,"), rep(",,,,,,,\n"), rep("1,2,3\n"), rep("a"), rep("\"\n"), rep("{\"a\":1}\n"), rep("\u{1}\n"), rep("9999999999999999999\n"), rep("1 \n22\n")];
    cases.push((0..n).map(|_| r.next() as u8).collect()); cases.push((0..n).map(|_| b"0123456789\n"[r.below(11)]).collect()); cases.push((0..n).map(|_| b"\",:{}[]\\ 1a\n"[r.below(12)]).collect());
    cases.push((0..400_000).flat_map(|i| format!("{i}\n").into_bytes()).take(n).collect());
    cases.push((0..70_000).flat_map(|i| format!("k{i} v{}\n", i * 7919 % 70_001).into_bytes()).take(n).collect());
    for d in &cases { for c in [classify(d), Class::Text, Class::Json, Class::Delimited(b',')] { round_trip(&mut w, d, &[], c); } }
}
