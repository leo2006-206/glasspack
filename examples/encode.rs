// Where encoding time goes: line splitting alone, then with skeleton lookup, then everything.
use std::{hint::black_box, time::Instant};
use glasspack::transform::{column, lines::Lines, split, Input, Scratch, Step, Streams, BLOCK};
fn t(name: &str, n: usize, mut f: impl FnMut()) { let mut b = f64::MAX; for _ in 0..7 { let s = Instant::now(); f(); b = b.min(s.elapsed().as_secs_f64()) } print!("{name} {:.2} ms  ", b * 1e3 / (n as f64 / BLOCK as f64)) }
fn main() {
    for p in std::env::args().skip(1) {
        let d = std::fs::read(&p).unwrap(); let e = memchr::memrchr(b'\n', &d[..d.len().min(BLOCK)]).unwrap() + 1; let d = &d[..e]; let class = split::classify(d);
        let (mut sk, mut v, mut n) = (vec![], Vec::with_capacity(BLOCK / 2), 0);
        print!("{:>28} per 4 MiB: ", &p[p.len().saturating_sub(28)..]);
        t("lines", e, || { n = 0; let mut i = 0; while let Some(k) = memchr::memchr(b'\n', &d[i..]) { i += k + 1; n += 1 } });
        t("+split", e, || { v.clear(); let mut i = 0; while let Some(k) = memchr::memchr(b'\n', &d[i..]) { split::split(class, &d[i..i + k], i as u32, &mut sk, &mut v); i += k + 1 } });
        t("+hash", e, || { v.clear(); let mut i = 0; let mut h = 0; while let Some(k) = memchr::memchr(b'\n', &d[i..]) { split::split(class, &d[i..i + k], i as u32, &mut sk, &mut v); h ^= column::hash(&sk); i += k + 1 } black_box(h); });
        let (mut s, mut o) = (Scratch::default(), Streams::default());
        let mut ok = false; t("encode", e, || ok = Lines.encode(Input { data: d, breaks: &[], starts: &[], class, sample: false }, &mut s, &mut o));
        println!("{} lines, {} values, {} {ok}", n, v.len(), class.name());
    }
}
