//! What packing and reading really take, libsais included, beside what `memory` promises. Alone in its file: it measures the whole process.
//! It stands here and not beside the coder, for glasspack has its own way to ask the system for memory and to give it back (`mem.rs`).
//! Only Linux tells the highest memory anew after a while. What the reader takes is counted on every system by `text_hostile.rs`, what the program takes by the tests with `--memory`.
#![cfg(target_os = "linux")]
use glasspack::text::{self, memory};

#[global_allocator]
static MEMORY: glasspack::mem::Alloc = glasspack::mem::Alloc; // as the program

fn peak() -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() << 10
}
/// The peak starts again from what is held now.
fn reset() -> usize {
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    peak()
}
#[test]
fn promise() {
    let mut x = 88172645463325252u64;
    let mut below = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 20) as usize % n
    };
    let n = 10 << 20;
    let noise: Vec<u8> = (0..n).map(|_| below(256) as u8).collect();
    let words: Vec<u8> = (0..n).map(|_| b"etaoin shrdlu\n"[below(14) * below(14) / 14]).collect();
    // hardly shorter without its repeats, and then noise again
    let mut repeat = noise.clone();
    repeat.copy_within(..3000, n - 3000);
    // the copies into the caller's own lists come on top
    let most = (memory(n).0 + n + n / 64, memory(n).1 + n);
    for (name, d) in [("noise", noise), ("words", words), ("repeat", repeat), ("one letter", vec![b'x'; n])] {
        let before = reset();
        let mut p = Vec::new();
        text::pack(&d, &mut p).unwrap();
        let packing = peak() - before;
        let before = reset();
        let mut o = Vec::new();
        text::unpack(&p, n, &mut o).unwrap();
        assert!(o == d);
        drop(o);
        let reading = peak() - before;
        println!("{name}: packing {} of {} MiB, reading {} of {} MiB", packing >> 20, most.0 >> 20, reading >> 20, most.1 >> 20);
        assert!(packing <= most.0 && reading <= most.1, "{name}: {packing}, {reading}");
    }
}
