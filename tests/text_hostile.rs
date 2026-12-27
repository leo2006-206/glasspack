//! Damaged and made-up blocks: an error or the right bytes, within the memory bound and in time. FUZZ=N: N inputs.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;
use glasspack::text::{pack::pack, read::*};
mod speed;
thread_local!(static USED: Cell<(isize, isize)> = const { Cell::new((0, 0)) });
struct Count;
fn add(n: isize) {
    let _ = USED.try_with(|u| { let (a, top) = u.get(); u.set((a + n, top.max(a + n))); });
}
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { add(l.size() as isize); System.alloc(l) }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 { add(l.size() as isize); System.alloc_zeroed(l) }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { add(-(l.size() as isize)); System.dealloc(p, l) }
}
#[global_allocator]
static A: Count = Count;

struct Rng(u64);
impl Rng {
    fn n(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        ((self.0 >> 11) % below.max(1) as u64) as usize
    }
}
fn sample(r: &mut Rng) -> Vec<u8> {
    let n = [r.n(40), r.n(3000), r.n(40_000), if r.n(20) == 0 { r.n(600_000) } else { r.n(9000) }][r.n(4)];
    match r.n(6) {
        0 => (0..n).map(|_| r.n(256) as u8).collect(),
        1 => vec![r.n(256) as u8; n],
        2 => (0..n).map(|_| b"ab"[r.n(2)]).collect(),
        3 => { let p: Vec<u8> = (0..1 + r.n(3000)).map(|_| r.n(200) as u8).collect(); p.iter().cycle().take(n).copied().collect() }
        _ => { let mut t = Vec::new(); while t.len() < n { let w = r.n(40) * r.n(40); t.extend(format!("w{w}{} ", if r.n(9) == 0 { "\n" } else { "" }).bytes()); if r.n(300) == 0 && t.len() > 2000 { let a = r.n(t.len() - 1500); t.extend_from_within(a..a + 1500); } } t.truncate(n); t }
    }
}
fn check(p: &[u8], len: usize, right: Option<&[u8]>, slowest: &mut f64) -> bool {
    let before = USED.with(|u| { let (a, _) = u.get(); u.set((a, a)); a });
    let t = Instant::now();
    let r = unpack(p, len);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    let top = USED.with(|u| u.get().1) - before;
    assert!(top <= memory(len) as isize, "memory {top} for {len}");
    assert!(ms < (200.0 + len as f64 / 1000.0) * speed::slack() as f64, "{ms} ms for {len}");
    *slowest = slowest.max(ms);
    if let Ok(x) = &r {
        assert_eq!(x.len(), len);
        if let Some(y) = right { assert!(x == y, "wrong bytes and no error"); }
    }
    r.is_ok()
}
#[test]
fn damaged() {
    let total: usize = std::env::var("FUZZ").map_or(8000, |x| x.parse().unwrap());
    let threads = 14;
    std::thread::scope(|s| for t in 0..threads { s.spawn(move || {
        let mut r = Rng(0x1234_5678_9ABC_DEF1 ^ (t as u64 + 1) << 40);
        let (mut slowest, mut fine, mut done) = (0.0, 0, 0);
        let (mut a, mut pa) = (vec![], pack(b"").unwrap());
        while done < total / threads {
            let b = sample(&mut r);
            let pb = pack(&b).unwrap();
            assert!(check(&pb, b.len(), Some(&b), &mut slowest));
            for _ in 0..20 {
                let mut p = pb.clone();
                let mut len = b.len();
                let mut right = Some(&b[..]);
                let mut whole = false;
                match r.n(9) {
                    0 => { let i = r.n(p.len()); p[i] ^= 1 << r.n(8); }
                    1 => for _ in 0..1 + r.n(20) { let i = r.n(p.len()); p[i] = r.n(256) as u8; },
                    2 => p.truncate(r.n(p.len())),
                    3 => for _ in 0..1 + r.n(9) { p.push(r.n(256) as u8); },
                    // Values of the head: kinds, lengths, starting points, letters.
                    4 => { let i = r.n(p.len().min(180)); p[i] = [0, 1, 2, 127, 128, 255][r.n(6)]; }
                    5 => { let i = r.n(p.len().saturating_sub(4).min(180)); let v = [0u32, 1, len as u32, len as u32 + 1, 1 << 24, u32::MAX][r.n(6)]; if p.len() >= i + 4 { p[i..i + 4].copy_from_slice(&v.to_le_bytes()); } }
                    // Two halves joined.
                    6 => { p.truncate(r.n(p.len())); p.extend_from_slice(&pa[r.n(pa.len())..]);
                        // Nothing of b left and all of a: that is a's own block, not a damaged one.
                        if p == pa { whole = true; right = Some(&a[..]); len = a.len(); } }
                    // Noise behind a good head, with a length of its own.
                    7 => { len = r.n(50_000); right = None; let m = r.n(4000); p = vec![VERSION, r.n(3) as u8]; p.extend((len as u32).to_le_bytes()); p.extend((0..m).map(|_| r.n(256) as u8)); if p[1] == REPEATS && p.len() > 60 { p[10..14].copy_from_slice(&(r.n(40) as u32).to_le_bytes()); } }
                    _ => { len = [len + 1, len.saturating_sub(1), 0, MAX_BLOCK + 1][r.n(4)]; right = None; }
                }
                if len > 1 << 23 { assert!(unpack(&p, len).is_err()); } else { fine += check(&p, len, right, &mut slowest) as usize; }
                assert!(!whole || unpack(&p, len).is_ok());
                done += 1;
            }
            (a, pa) = (b, pb);
        }
        println!("{done} inputs, {fine} still right, slowest {slowest:.1} ms, last {}", a.len());
    });});
}
