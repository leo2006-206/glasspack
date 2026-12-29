#![cfg(target_os = "windows")]
use std::{fs::{self, File}, os::windows::fs::FileExt, path::{Path, PathBuf}, process::Command, time::{Duration, Instant}};
fn text(seed: u64, len: usize) -> Vec<u8> { let mut x = seed + 88172645463325252; let mut v = Vec::with_capacity(len + 20); while v.len() < len { x ^= x << 13; x ^= x >> 7; x ^= x << 17; v.extend(format!("{x:016x}\n").bytes()) } v }
fn glass(d: &Path, a: &[&str]) -> (i32, String) { let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(d).output().unwrap(); (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout)).replace(['\r', '\n'], " | ")) }
#[test] fn rounds() {
    let mut tops = vec![Path::new(env!("CARGO_TARGET_TMPDIR")).join("zz9")]; for d in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { tops.push(PathBuf::from(d).join("zz9")) } let big: Vec<Vec<u8>> = (0..4).map(|i| text(i, 24 << 20)).collect();
    for d in &tops { for look in [true, false] { let mut took = Duration::from_millis(250); let (mut lost, mut kept) = (0, 0); for r in 0..10u32 {
        let _ = fs::remove_dir_all(d); fs::create_dir_all(d.join("d")).unwrap(); let p = d.join("d/a.txt"); fs::write(&p, b"old content\n").unwrap(); for (i, b) in big.iter().enumerate() { fs::write(d.join(format!("d/z{i}.txt")), b).unwrap() } let (c, s) = glass(d, &["pack", "d", "-o", "x.glass"]); assert_eq!(c, 0, "{s}");
        let f = File::options().read(true).write(true).open(&p).unwrap(); let (g, q) = (f.try_clone().unwrap(), p.clone()); let wait = took.mul_f64(0.35 + 0.06 * r as f64); let start = Instant::now();
        let w = std::thread::spawn(move || { std::thread::sleep(wait); let first = if look { q.exists() } else { true }; g.seek_write(b"NEW", 0).unwrap(); let at = start.elapsed(); if look { std::thread::sleep(Duration::from_millis(3)) } (at, first, if look { Some(q.exists()) } else { None }) });
        let (c, s) = glass(d, &["add", "x.glass", "d/.", "--delete-originals", "-j", "1"]); took = start.elapsed(); let (at, first, after) = w.join().unwrap(); let left = fs::read_dir(d.join("d")).map(|v| v.count()).unwrap_or(0);
        if after != Some(false) && c == 0 { lost += 1 } else { kept += 1 } println!("ROUND {} look {look}: written at {at:?} of {took:?}, there before {first}, after {after:?}; exit {c}, {left} files left: {}", d.display(), &s[..s.len().min(170)]);
    } println!("ROUNDS {} look {look}: deleted with exit 0 after the write {lost}, else {kept}", d.display()) } }
}
