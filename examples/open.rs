// Time to open an archive, and to unpack blocks of one thread: cargo run --release --example open -- ARCHIVE
use std::time::Instant;
use glasspack::{plan::Limits, read::Archive, walk};
fn main() {
    let p = std::env::args().nth(1).unwrap(); let l = Limits { threads: 1, memory: 8 << 30, free: false, held: glasspack::plan::Held::Bytes(0) };
    let t = |n: &str, f: &mut dyn FnMut()| { let mut b = f64::MAX; for _ in 0..7 { let s = Instant::now(); f(); b = b.min(s.elapsed().as_secs_f64()) } println!("{n:24} {:.2} ms", b * 1e3) };
    t("open", &mut || { Archive::open(p.as_ref(), l.memory).unwrap(); });
    let a = Archive::open(p.as_ref(), l.memory).unwrap(); let files: Vec<u32> = (0..a.index.entries.len() as u32).filter(|&i| walk::is_text(a.index.entries[i as usize].kind)).collect();
    t("uses", &mut || { std::hint::black_box(walk::uses(&a.index, &files)); });
    for threads in [1, 8, 32] { t(&format!("walk, no work, -j {threads}"), &mut || { walk::walk(&a, walk::uses(&a.index, &files), &Limits { threads, memory: 8 << 30, free: false, held: glasspack::plan::Held::Bytes(0) }, (0, 0, 0), &|_, _, _| Ok(((), 0)), &mut |_, _| Ok(walk::Flow::More)).unwrap(); }) }
    for threads in [1, 8, 16, 32] { t(&format!("walk, unpack, -j {threads}"), &mut || { walk::walk(&a, walk::uses(&a.index, &files), &Limits { threads, memory: 8 << 30, free: false, held: glasspack::plan::Held::Bytes(0) }, (0, 0, 0), &|t, u, m| { t.unpack(u[m[0] as usize].block)?; Ok(((), 0)) }, &mut |_, _| Ok(walk::Flow::More)).unwrap(); }) }
}
