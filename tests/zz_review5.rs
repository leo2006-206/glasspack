#![cfg(target_os = "windows")]
use std::{fs::{self, File}, os::windows::fs::MetadataExt, path::{Path, PathBuf}, process::Command, time::{Duration, Instant}};
use glasspack::os::{self, At};
fn text(seed: u64, len: usize) -> Vec<u8> { let mut x = seed + 88172645463325252; let mut v = Vec::with_capacity(len + 20); while v.len() < len { x ^= x << 13; x ^= x >> 7; x ^= x << 17; v.extend(format!("{x:016x}\n").bytes()) } v }
fn tops(sub: &str) -> Vec<(String, PathBuf)> {
    let t = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("zz5-{sub}")); let _ = fs::remove_dir_all(&t); let mut v = vec![];
    for (name, tool) in [("ntfs", None), ("compressed", Some(["compact", "/c"])), ("encrypted", Some(["cipher", "/e"]))] { let d = t.join(name); fs::create_dir_all(&d).unwrap(); if let Some(x) = tool { let _ = Command::new(x[0]).arg(x[1]).arg(&d).output(); } v.push((name.to_string(), d)) }
    let s = t.join("ntfs").to_str().unwrap().replace('/', "\\"); let sh = PathBuf::from(format!("\\\\localhost\\{}$\\{}\\share", &s[..1], &s[3..])); fs::create_dir_all(&sh).unwrap(); v.push(("share".into(), sh));
    for d in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let p = Path::new(d).join(sub); let _ = fs::remove_dir_all(&p); fs::create_dir_all(&p).unwrap(); v.push((d.into(), p)) } v
}
fn glass(d: &Path, a: &[&str]) -> (Option<i32>, String) { let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(d).output().unwrap(); (o.status.code(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))) }
fn stamp(p: &Path) -> os::Stamp { os::stamp_at(p, &fs::symlink_metadata(p).unwrap()).unwrap() }
/// Does the stamp move with each write of a program that keeps the file open?
#[test] fn a_times() { for (name, d) in tops("times") {
    let p = d.join("a.txt"); fs::write(&p, b"0000").unwrap(); let f = File::options().read(true).write(true).open(&p).unwrap(); let (mut m, mut c, mut any) = (0, 0, 0); let n = 40;
    for i in 0..n { let was = stamp(&p); std::thread::sleep(Duration::from_millis(30)); f.write_all_at(format!("{i:04}").as_bytes(), 0).unwrap(); let now = stamp(&p); m += (was.mtime != now.mtime) as i32; c += (was.ctime != now.ctime) as i32; any += (was != now) as i32; }
    println!("TIMES {name}: of {n} writes through an open file mtime moved {m}, ctime {c}, anything {any}"); drop(f);
    let (mut late, mut any) = (0, 0); for i in 0..n { fs::write(&p, format!("{i:04}")).unwrap(); let was = stamp(&p); std::thread::sleep(Duration::from_millis(20)); late += (stamp(&p) != was) as i32; fs::write(&p, format!("{:04}", i + 5000)).unwrap(); any += (stamp(&p) != was) as i32; std::thread::sleep(Duration::from_millis(30)); }
    println!("TIMES {name}: opened anew: {any} of {n} moved; moved by itself in 20 ms: {late}");
} }
/// Another program overwrites a small file, that it holds open, while the big ones are still compared.
#[test] fn e_overwritten() { for (name, d) in tops("over") {
    fs::create_dir_all(d.join("d")).unwrap(); let mb = if name.len() == 3 { 16 } else { 32 }; for i in 0..4 { fs::write(d.join(format!("d/z{i}.txt")), text(i, mb << 20)).unwrap() }
    for way in ["held", "anew"] { for del in [true, false] {
        let (mut lost, mut wrong, mut named, mut other, mut quiet, mut code) = (0, 0, 0, 0, 0, String::new()); let mut took = Duration::from_secs(1); for r in 0..7u32 {
            let p = d.join("d/a.txt"); let _ = fs::remove_file(&p); fs::write(&p, b"old content\n").unwrap(); for i in 0..4 { let z = d.join(format!("d/z{i}.txt")); if !z.exists() { fs::write(z, text(i, mb << 20)).unwrap() } }
            if del { let _ = fs::remove_file(d.join("x.glass")); let (c, s) = glass(&d, &["pack", "d", "-o", "x.glass"]); assert_eq!(c, Some(0), "{s}") }
            let keep = File::options().read(true).write(true).open(&p).unwrap(); if r % 2 == 1 { keep.write_all_at(b"old", 0).unwrap(); if del { let _ = fs::remove_file(d.join("x.glass")); glass(&d, &["pack", "d", "-o", "x.glass"]); } }
            let s = Instant::now(); let wait = took.mul_f64(0.3 + 0.09 * r as f64); let (q, h) = (p.clone(), keep.try_clone().unwrap()); let hold = way == "held"; let w = std::thread::spawn(move || { std::thread::sleep(wait); let r = if hold { h.write_all_at(b"NEW", 0) } else { drop(h); File::options().write(true).open(&q).and_then(|f| f.write_all_at(b"NEW", 0)) }; (r.is_ok(), Instant::now()) });
            let (keep, look) = if hold { (Some(keep), None) } else { drop(keep); (None, Some(())) }; let _ = look;
            let (c, o) = glass(&d, if del { &["add", "x.glass", "d/.", "--delete-originals"] } else { &["pack", "d", "-o", "y.glass", "--verify", "--force"] }); let end = Instant::now(); took = end - s; let (wrote, at) = w.join().unwrap(); let before = end.checked_duration_since(at).unwrap_or_default();
            let has = glass(&d, &["cat", if del { "x.glass" } else { "y.glass" }, "a.txt"]).1; let now = match &keep { Some(k) => { let mut b = [0u8; 12]; k.read_exact_at(&mut b, 0).map(|_| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default() } None => fs::read_to_string(&p).unwrap_or("(deleted)".into()) }; drop(keep);
            let differs = wrote && before > Duration::ZERO && now.starts_with("NEW") && !has.starts_with("NEW"); let bad = o.contains("a.txt");
            if !wrote || before == Duration::ZERO || has.starts_with("NEW") { quiet += 1 } else if differs && del && !p.exists() { lost += 1; println!("  LOST {name} {way}: written {before:?} before the end of {took:?}: {}", o.replace(['\r', '\n'], " | ")) } else if differs && !del && c == Some(0) { wrong += 1; println!("  SAME? {name} {way}: written {before:?} before the end of {took:?}: {}", o.replace(['\r', '\n'], " | ")) } else if bad { named += 1 } else { other += 1; code = format!("{c:?} {}", o.replace(['\r', '\n'], " | ")) }
        }
        println!("OVER {name} {way} {}: named {named}, lost {lost}, wrongly the same {wrong}, not in the window {quiet}, else {other} {code}", if del { "delete" } else { "verify" });
    } }
} }
/// Just written, then packed and compared at once: nothing changes, so nothing may be said to have changed.
#[test] fn c_nothing_changes() { for (name, d) in tops("quiet") { let (mut bad, mut notes, mut said) = (0, 0, String::new()); let n = 10; for r in 0..n {
    let e = d.join(format!("d{r}")); fs::create_dir_all(e.join("sub/empty")).unwrap(); for i in 0..60 { fs::write(e.join(format!("sub/{i}.log")), text(i + r, (i * 977) as usize)).unwrap() } fs::write(e.join("big.log"), text(r, 5 << 20)).unwrap();
    let dn = format!("d{r}"); let (c, o) = glass(&d, &["pack", &dn, "--verify"]); if c != Some(0) { bad += 1; said = o.clone() } notes += o.contains("disk itself") as i32; let (c, o) = glass(&d, &["pack", &dn, "-o", "again.glass", "--force", "--delete-originals"]); if c != Some(0) || e.exists() { bad += 1; said = o.clone() } notes += o.contains("disk itself") as i32; let _ = fs::remove_dir_all(&e); }
    println!("QUIET {name}: {bad} of {} runs bad, {notes} notes of the memory; {}", 2 * n, said.replace(['\r', '\n'], " | "));
} }
/// An archive that is there, and compressed by its owner.
#[test] fn d_compressed_by_its_owner() { let (_, d) = tops("own").swap_remove(0); fs::create_dir_all(d.join("d")).unwrap(); fs::write(d.join("d/a.txt"), vec![b'a'; 1 << 20]).unwrap(); fs::write(d.join("d/b.txt"), text(3, 3 << 20)).unwrap();
    let st = |p: &Path| fs::metadata(p).unwrap().file_attributes() & 0x800 != 0; println!("OWN pack {:?}", glass(&d, &["pack", "d"])); let _ = Command::new("compact").args(["/c", "d.glass"]).current_dir(&d).output(); println!("OWN compressed {}", st(&d.join("d.glass")));
    for a in [&["verify", "d.glass"][..], &["verify", "d.glass", "d"], &["ls", "d.glass"], &["add", "d.glass", "d/."], &["add", "d.glass", "d/.", "--delete-originals"]] { let r = glass(&d, a); println!("OWN {a:?}: compressed after it {}: {} {}", st(&d.join("d.glass")), r.0.unwrap_or(-1), r.1.replace(['\r', '\n'], " | ")) }
    fs::create_dir_all(d.join("d")).unwrap(); fs::write(d.join("d/c.txt"), b"c\n").unwrap(); let _ = Command::new("compact").args(["/c", "d.glass"]).current_dir(&d).output(); let mut m = fs::metadata(d.join("d.glass")).unwrap().permissions(); m.set_readonly(true); fs::set_permissions(d.join("d.glass"), m).unwrap(); for a in [&["verify", "d.glass"][..], &["add", "d.glass", "d/.", "--delete-originals"]] { let r = glass(&d, a); println!("OWN read only {a:?}: compressed after it {}: {} {}", st(&d.join("d.glass")), r.0.unwrap_or(-1), r.1.replace(['\r', '\n'], " | ")) }
}
