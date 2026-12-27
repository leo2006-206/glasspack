// Single-thread speed of the parts of packing: cargo run --release --example parts -- FILE...
use std::{hint::black_box, time::Instant};
use glasspack::{backend::Backend, block::Worker, chunk, transform::{split, Input, BLOCK}};
fn t(name: &str, bytes: usize, mut f: impl FnMut()) { let mut best = f64::MAX; for _ in 0..5 { let s = Instant::now(); f(); best = best.min(s.elapsed().as_secs_f64()) } print!("{name} {:.0}  ", bytes as f64 / 1e6 / best) }
fn main() {
    for p in std::env::args().skip(1) {
        let d = std::fs::read(&p).unwrap(); let d = &d[..d.len().min(4 * BLOCK)]; let n = d.len();
        let mut c = vec![]; chunk::split(d, &mut c);
        print!("{:>30} MB/s: ", &p[p.len().saturating_sub(30)..]);
        t("split", n, || { c.clear(); chunk::split(d, &mut c); });
        t("cut", n, || { let mut x = d; let mut k = 0; while !x.is_empty() { let j = chunk::cut(x); x = &x[j..]; k += 1 } black_box(k); });
        t("blake3", n, || { let mut at = 0; for k in &c { black_box(blake3::hash(&d[at..at + k.len as usize])); at += k.len as usize } });
        t("crc", n, || { black_box(crc32fast::hash(d)); });
        t("lines", n, || { black_box(memchr::memchr_iter(b'\n', d).count()); });
        let class = split::classify(d); let (mut w, mut o) = (Worker::new(&Backend::parse("zstd:9").unwrap()).unwrap(), vec![]);
        let e = memchr::memrchr(b'\n', &d[..n.min(BLOCK)]).unwrap_or(n.min(BLOCK) - 1) + 1; let b = &d[..e];
        t("pack", e, || w.pack(Input { data: b, breaks: &[], starts: &[], class, sample: false }, &mut o).unwrap());
        for (name, v) in w.phases(Input { data: b, breaks: &[], starts: &[], class, sample: false }) { print!("{name} {v:.0}  ") }
        println!("{} chunks of {}, {}", c.len(), n / c.len(), class.name());
    }
}
