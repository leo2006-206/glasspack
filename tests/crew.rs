//! Threads that help with a block never change its bytes, whoever takes which piece.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use glasspack::{backend::Backend, block::Worker, crew::Crew, transform::{Class, Input}, util::Result};

struct Rng(u64);
impl Rng { fn below(&mut self, n: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0.wrapping_mul(0x9E3779B97F4A7C15) >> 20) % n } }

/// By turns: helpers and owner at the same time, the helpers alone (nothing is left for the owner), the owner alone.
struct Crowd { b: Backend, calls: AtomicUsize }
impl Crew for Crowd {
    fn many(&self) -> bool { true }
    fn share(&self, most: usize, help: &(dyn Fn(&mut Worker) + Sync), own: &mut dyn FnMut()) -> Result<()> {
        let turn = self.calls.fetch_add(1, Relaxed) % 3; let go = |s: &dyn Fn()| for _ in 0..if turn < 2 { most } else { 0 } { s() };
        let one = || help(&mut Worker::new(&self.b).unwrap());
        std::thread::scope(|s| { go(&|| { s.spawn(one); }); if turn == 0 { own() } }); if turn > 0 { own() } Ok(())
    }
}

/// `long`: one number per column is very long, so that the columns take more room than the text.
fn table(r: &mut Rng, cols: u64, rows: u64, long: bool) -> String {
    let kinds: Vec<u64> = (0..cols).map(|_| r.below(9)).collect(); let mut t: String = (0..cols).map(|i| format!("c{i},")).collect(); t.push_str("end\n"); let mut up = 0;
    for row in 0..rows {
        let (mut a, mut b) = (0u64, 0u64); up += r.below(9000);
        for (i, k) in kinds.iter().enumerate() {
            if long { t += &if row == i as u64 % rows { 999_999_999_999_999_999 - r.below(9) } else { r.below(10) }.to_string(); t.push(','); continue }
            let v = match k { 0 => { a = r.below(1 << 30); a } 1 => { b = r.below(1 << 20); b } 2 => a + 1000 * b, 3 => a.wrapping_sub(b), 4 => up + r.below(40), _ => 0 };
            match k { 5 => t += ["", "x", "long text here"][r.below(3) as usize], 6 => t += &format!("{:x}", r.below(u64::MAX)), 7 => t += "same", 8 => t += &format!("{:.3}", r.below(1 << 20) as f64 / 1e3), _ => t += &(v as i64).to_string() } t.push(',');
        }
        t += "e\n";
    }
    t
}

#[test] fn same_bytes() {
    let mut r = Rng(4711); let mut shaped = [0, 0];
    let mut all: Vec<(Class, String)> = [(65, 1100, false), (300, 400, false), (900, 300, false), (128, 520, false), (2500, 40, false), (3000, 25, false), (300, 400, true)].map(|(c, n, long)| (Class::Delimited(b','), table(&mut r, c, n, long))).into();
    all.push((Class::Text, (0..40_000).map(|i| format!("{i} took {} ms, {:x} of {} by user{}\n", r.below(100_000), r.below(1 << 50), r.below(1 << 40), r.below(900))).collect()));
    all.push((Class::Text, (0..40_000).map(|_| format!("{:x}{:x}\n", r.below(u64::MAX), r.below(u64::MAX))).collect()));
    for (k, name) in ["zstd:9", "zstd:1", "xz:0", "lz4", "store", "small"].into_iter().enumerate() {
        let b = Backend::parse(name).unwrap(); let crowd = Crowd { b: Backend::parse(name).unwrap(), calls: AtomicUsize::new(k) }; let (mut one, mut many) = (Worker::new(&b).unwrap(), Worker::new(&b).unwrap());
        for (i, (class, t)) in all.iter().enumerate() {
            let x = Input { data: t.as_bytes(), breaks: &[], starts: &[0], class: *class, sample: false }; let (mut want, mut got, mut back) = (vec![], vec![], vec![]); one.pack(x, &mut want).unwrap(); shaped[want[0] as usize] += 1;
            for turn in 0..3 { many.pack_with(x, &mut got, &crowd).unwrap(); assert!(got == want, "{name}, input {i}, turn {turn}") }
            many.unpack(&got, t.len(), &mut back).unwrap(); assert!(back == t.as_bytes());
        }
        assert!(crowd.calls.load(Relaxed) > 12, "{name}: hardly any help");
    }
    assert!(shaped[0] > 0 && shaped[1] > 9, "{shaped:?}");
}
