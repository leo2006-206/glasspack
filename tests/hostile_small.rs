//! Damaged and made-up blocks of `small`: the right bytes or an error, never a panic, never more memory than is reserved, never long. The checksum of a block is not asked here: whoever makes an archive can make that, too.
//! Alone in its file, for it measures the memory of the whole process. A longer run: FUZZ=400000 cargo test --test hostile_small -- --nocapture
use std::{sync::Mutex, time::Instant};
use glasspack::{backend::Backend, block::{reader_memory, Worker}, transform::{split::classify, Class, Input}, util::{vint, Cur}};
mod speed;

#[global_allocator] static MEMORY: glasspack::mem::Alloc = glasspack::mem::Alloc; // as the program

struct Rng(u64);
impl Rng { fn below(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0.wrapping_mul(0x9E3779B97F4A7C15) >> 33) as usize % n.max(1) } }
const WORDS: [&str; 24] = ["the ", "a ", "night ", "of ", "king ", "and ", "when ", "he ", "came ", "to ", "river ", "she ", "said ", "nothing ", "but ", "looked ", "at ", "old ", "house ", "with ", "its ", "windows, ", "dark.\n", "again. "];
fn prose(r: &mut Rng, n: usize) -> Vec<u8> { let mut b = vec![]; while b.len() < n { let k = r.below(24) * r.below(24) / 24; b.extend_from_slice(WORDS[k].as_bytes()); if r.below(9) == 0 { b.extend(format!("w{} ", r.below(4000)).bytes()) } } b.truncate(n); b }
fn log(r: &mut Rng, n: usize) -> Vec<u8> { (0..n).flat_map(|i| format!("2026-12-25 {:02}:{:02} host{} took {} ms\n", i / 3600 % 24, i / 60 % 60, r.below(5), r.below(9000)).into_bytes()).collect() }
fn csv(r: &mut Rng, n: usize) -> Vec<u8> { let mut s = b"id,host,ms\n".to_vec(); for i in 0..n { s.extend(format!("{i},h{},{}\n", r.below(4), r.below(500)).bytes()) } s }
const SMALL: usize = 8 << 20;
fn small() -> (Backend, Worker) { let b = Backend::parse("small").unwrap(); assert_eq!(b.block, SMALL); let w = Worker::new(&b).unwrap(); (b, w) }
fn packed(w: &mut Worker, d: &[u8], class: Class) -> Vec<u8> { let (mut p, mut o) = (vec![], vec![]); w.pack(Input { data: d, breaks: &[], starts: &[], class, sample: false }, &mut p).unwrap(); w.unpack(&p, d.len(), &mut o).unwrap(); assert!(o == d); p }
/// What stands before the streams, and the streams: raw length, bytes.
fn cut(p: &[u8]) -> (Vec<u8>, Vec<(usize, Vec<u8>)>) {
    let mut c = Cur(p); for _ in 0..c.vint().unwrap() { c.u8().unwrap(); let n = c.vint().unwrap() as usize; c.take(n).unwrap(); } let head = p[..p.len() - c.0.len()].to_vec();
    let n = c.vint().unwrap(); let sizes: Vec<(usize, usize)> = (0..n).map(|_| (c.vint().unwrap() as usize, c.vint().unwrap() as usize)).collect(); (head, sizes.into_iter().map(|(p, r)| (r, c.take(p).unwrap().to_vec())).collect())
}
fn join(head: &[u8], s: &[(usize, Vec<u8>)]) -> Vec<u8> { let mut o = head.to_vec(); vint(&mut o, s.len() as u64); for (r, b) in s { vint(&mut o, b.len() as u64); vint(&mut o, *r as u64) } for (_, b) in s { o.extend_from_slice(b) } o }
/// One damaged block: its bytes, the length that is asked for, and what was in it before.
struct Bad { q: Vec<u8>, len: usize, was: usize }
fn damage(r: &mut Rng, head: &[u8], s: &[(usize, Vec<u8>)], other: &[(usize, Vec<u8>)], len: usize) -> (Vec<u8>, usize) {
    let mut v = s.to_vec(); let i = r.below(v.len()); let mut head = head.to_vec(); let mut len = len;
    match r.below(10) {
        0 | 1 => if let Some(x) = v[i].1.first_mut() { *x = [0, 1, 2, 3, 3, 4, 255][r.below(7)] }, // another coder
        2 => v[i].0 = [0, 1, v[i].0 + 1, v[i].0.saturating_sub(1), v[i].0 * 2, SMALL, SMALL + SMALL / 4, SMALL * 5][r.below(8)], // a length that lies
        3 => { let z = other[r.below(other.len())].clone(); if r.below(2) == 0 { v[i] = z } else { v[i].1 = z.1 } } // a stream of another block
        4 => { let k = r.below(v[i].1.len()); v[i].1.truncate(k) }
        5 => { let n = v[i].1.len(); if n > 12 { let at = 1 + r.below(24.min(n - 5)); let x = [0u32, 1, v[i].0 as u32, v[i].0 as u32 + 1, 1 << 24, u32::MAX][r.below(6)]; let e = (at + 4).min(n); v[i].1[at..e].copy_from_slice(&x.to_le_bytes()[..e - at]) } } // numbers in the head of a text block
        6 => { // made up, half of them with a head that looks right
            let made: Vec<u8> = (0..r.below(3000)).map(|_| r.below(256) as u8).collect(); let n = if r.below(3) == 0 { SMALL } else { r.below(90_000) }; let mut x = vec![1 + r.below(3) as u8];
            if r.below(2) == 0 { x.extend([1, r.below(3) as u8]); x.extend((n as u32).to_le_bytes()) } x.extend(made); v[i] = (n, x)
        }
        7 => len = [len + 1, len.saturating_sub(1), 0, SMALL][r.below(4)], 8 => head = [vec![0], vec![1, 1, 0], vec![1, 2, 0]][r.below(3)].clone(),
        _ => for _ in 0..1 + r.below(4) { let n = v[i].1.len(); if n > 0 { let k = r.below(n); v[i].1[k] = r.below(256) as u8 } },
    }
    (join(&head, &v), len)
}
fn peak() -> usize { std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() << 10 }

#[test] fn hostile() {
    let total: usize = std::env::var("FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(6000); let threads = 8; let round = 2000; let b = Backend::parse("small").unwrap(); let bound = reader_memory(SMALL) + b.read_memory() + SMALL;
    let (mut most, mut done, mut fine, mut wrong, mut slowest) = (0, 0, 0, 0, 0f64); let state = Mutex::new((0..threads).map(|k| Rng(0x1234_5678 + 977 * k as u64 + total as u64)).collect::<Vec<_>>());
    while done < total {
        // first all blocks are made, then the packers go and the memory is measured from there
        let list = Mutex::new((vec![], vec![])); // damaged blocks, originals
        std::thread::scope(|s| for _ in 0..threads { s.spawn(|| {
            let mut r = state.lock().unwrap().pop().unwrap(); let (_, mut w) = small(); let mut other = vec![(1, vec![b'x'])]; let mut mine = vec![]; let mut real = vec![];
            while mine.len() < round / threads {
                let n = [30, 400, 5000, 60_000][r.below(4)]; let d = match r.below(5) { 0 => prose(&mut r, n), 1 => log(&mut r, n / 30 + 1), 2 => csv(&mut r, n / 10 + 1), 3 => (0..n).map(|_| b"0123456789\n"[r.below(11)]).collect(), _ => { let mut p = prose(&mut r, n / 4 + 40); for _ in 0..3 { p.extend_from_within(..n / 5 + 1) } p } };
                let p = packed(&mut w, &d, classify(&d)); let (head, s) = cut(&p); assert!(join(&head, &s) == p); for _ in 0..25 { let (q, len) = damage(&mut r, &head, &s, &other, d.len()); mine.push(Bad { q, len, was: real.len() }) } other = s; real.push(d);
            }
            let mut l = list.lock().unwrap(); let n = l.1.len(); l.0.extend(mine.into_iter().map(|x| Bad { was: x.was + n, ..x })); l.1.extend(real); state.lock().unwrap().push(Rng(r.0));
        }); });
        let (bad, real) = list.into_inner().unwrap(); std::fs::write("/proc/self/clear_refs", "5").unwrap(); let before = peak(); let next = std::sync::atomic::AtomicUsize::new(0); let sums = Mutex::new((0, 0, 0f64));
        std::thread::scope(|s| for _ in 0..threads { s.spawn(|| {
            let mut w = Worker::new(&b).unwrap(); let mut n = (0, 0, 0f64);
            while let Some(x) = bad.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                let now = Instant::now(); let mut o = vec![]; let e = w.unpack(&x.q, x.len, &mut o); n.2 = n.2.max(now.elapsed().as_secs_f64() * 1e3); assert!(o.len() <= x.len + 1 || e.is_err());
                if e.is_ok() { assert_eq!(o.len(), x.len); if o == real[x.was] { n.0 += 1 } else { n.1 += 1 } } // other bytes: the checksum of the block stops damage before this, that of the file (`unpack`, `verify`) what somebody made
            }
            let mut a = sums.lock().unwrap(); *a = (a.0 + n.0, a.1 + n.1, a.2.max(n.2));
        }); });
        let s = sums.into_inner().unwrap(); fine += s.0; wrong += s.1; slowest = slowest.max(s.2); most = most.max(peak() - before); done += bad.len(); assert!(most <= threads * bound, "memory {most} over {}", threads * bound); assert!(slowest < 5000. * speed::slack() as f64, "{slowest} ms");
    }
    println!("{done} blocks, {fine} still right, {wrong} with other bytes (left to the checksums), memory of {threads} threads {} MB of {} MB, slowest {slowest:.0} ms", most >> 20, threads * bound >> 20);
}
