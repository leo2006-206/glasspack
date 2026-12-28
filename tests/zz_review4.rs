#![cfg(target_os = "windows")]
use std::{fs::{self, File}, io::Read, os::windows::{fs::OpenOptionsExt, process::CommandExt}, path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};
use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
use glasspack::os::{self, At};
fn noise(seed: u64, n: usize) -> Vec<u8> { let mut x = seed + 88172645463325252; (0..n / 8 + 1).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).take(n).collect() }
fn text(n: u64, len: usize) -> String { noise(n, len / 2).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().chunks(8).map(|c| c.concat() + "\n").collect() }
/// Not a test: a program that ends by itself after 6 s; with CHURN it runs one short program after the other, as `glass` does with a command as its backend.
#[test] fn leader() {
    let Some(k) = std::env::var_os("LEADER") else { return }; let s = Instant::now(); let k = k.into_string().unwrap();
    while s.elapsed() < Duration::from_secs(6) { if k.starts_with("churn") { let _ = Command::new("cmd").creation_flags(if k == "churn-apart" { 0x200 } else { 0 }).args(["/d", "/c", "exit"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status(); } else { std::thread::sleep(Duration::from_millis(50)) } }
    std::process::exit(0)
}
#[test] fn breaks() {
    if std::env::var_os("LEADER").is_some() { return } let secs: u64 = std::env::var("SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(300); let top = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::thread::scope(|s| for (w, kind) in ["plain", "plain", "plain", "churn", "churn", "churn", "churn-apart", "churn-apart", "churn-apart"].into_iter().enumerate() { s.spawn(move || {
        let d = top.join(format!("zz-{kind}-{w}")); let _ = fs::remove_dir_all(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); fs::create_dir_all(d.join("d")).unwrap();
        if let Some(w) = kind.strip_prefix("glass-") { fs::write(d.join("slow.sh"), format!("sleep {w}; exec gzip -1")).unwrap(); fs::write(d.join("home/glasspack/config.toml"), "[commands]\n\"sh slow.sh\" = \"gzip -d\"\n").unwrap(); for i in 0..70 { fs::write(d.join(format!("d/{i}.txt")), text(i, 300_000)).unwrap() } }
        let (start, mut n, mut lost, mut late, mut second, mut hang, mut early, mut most) = (Instant::now(), 0, 0, 0, 0, 0, 0, 0u128); let mut i = 0u64;
        while start.elapsed().as_secs() < secs {
            i += 1; let mut c = if kind.starts_with("glass") { let mut c = Command::new(env!("CARGO_BIN_EXE_glass")); c.args(["pack", "d", "--force", "--backend", "cmd:sh slow.sh", "-j", "1"]).env("XDG_CONFIG_HOME", d.join("home")); c } else { let mut c = Command::new(std::env::current_exe().unwrap()); c.args(["leader", "--exact"]).env("LEADER", kind); c };
            let mut c = c.current_dir(&d).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x200).spawn().unwrap(); std::thread::sleep(Duration::from_millis(700 + i * 37 % 600)); if c.try_wait().unwrap().is_some() { early += 1; continue }
            n += 1; let sent = Instant::now(); let r = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, c.id()) }; let mut state = None; let mut again = false;
            loop {
                if let Some(s) = c.try_wait().unwrap() { state = Some(s); break }
                if !again && sent.elapsed() > Duration::from_millis(1500) { again = true; unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, c.id()) }; }
                if sent.elapsed() > Duration::from_secs(60) { break } std::thread::sleep(Duration::from_millis(5));
            }
            let ms = sent.elapsed().as_millis();
            match state { None => { hang += 1; println!("HANG {kind} round {i}"); let o = Command::new("powershell").args(["-NoProfile", "-Command", &format!("Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -eq {0} -or $_.ParentProcessId -eq {0} }} | ForEach-Object {{ '{{0}} of {{1}} threads {{2}} {{3}}' -f $_.ProcessId, $_.ParentProcessId, $_.ThreadCount, $_.CommandLine }}", c.id())]).output().unwrap(); println!("{}", String::from_utf8_lossy(&o.stdout)); let _ = c.kill(); let _ = c.wait(); }
                Some(s) if !again && !s.success() => { most = most.max(ms); if s.code() != Some(0xC000013Au32 as i32) { late += 1; println!("OTHER END {kind} round {i}: {s} after {ms} ms") } }
                Some(s) => { lost += 1; second += !s.success() as usize; println!("LOST {kind} round {i}: sent {r}, ended {s} after {ms} ms") } }
        }
        println!("SUM {kind}: {lost} of {n} breaks lost, {second} of these ended by a second one; other ends {late}, hangs {hang}, over before {early}; the slowest took {most} ms");
    }); });
}
fn count() -> u64 { let o = Command::new("powershell").args(["-NoProfile", "-Command", "(Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk -Filter \"Name='_Total'\").DiskReadBytesPersec"]).output().unwrap(); String::from_utf8_lossy(&o.stdout).trim().parse().unwrap() }
#[test] fn from_disk() {
    if std::env::var_os("LEADER").is_some() { return } let t = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zz-disk"); let _ = fs::remove_dir_all(&t); let mut tops: Vec<(String, PathBuf)> = vec![];
    for (name, tool) in [("ntfs", None), ("ntfs compressed", Some(["compact", "/c"])), ("ntfs encrypted", Some(["cipher", "/e"]))] { let d = t.join(name.replace(' ', "-")); fs::create_dir_all(&d).unwrap(); if let Some(x) = tool { let o = Command::new(x[0]).arg(x[1]).arg(&d).output().unwrap(); println!("{name}: {} {}", o.status, String::from_utf8_lossy(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" ")) } tops.push((name.into(), d)) }
    let share = t.join("ntfs").to_str().unwrap().replace('/', "\\"); tops.push(("share".into(), PathBuf::from(format!("\\\\localhost\\{}$\\{}", &share[..1], &share[3..])))); for d in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { tops.push((d.into(), d.into())) }
    for (name, d) in &tops {
        // half of it can be made smaller, so that a compressed folder has something to do
        const MB: usize = 1 << 20; let mut big = noise(7, 128 * MB); for k in 0..128 { big[k * MB..k * MB + MB / 2].fill(k as u8) }
        let p = d.join("big.bin"); if let Err(e) = fs::write(&p, &big) { println!("{name}: {e}"); continue } let f = File::options().read(true).write(true).open(&p).unwrap(); os::sync(&f).unwrap(); let g = os::from_disk(&f).unwrap(); let n = count(); let s = Instant::now(); let mut b = vec![0; 777_777]; let mut at = 0; while at < big.len() { let k = b.len().min(big.len() - at); g.read_exact_at(&mut b[..k], at as u64).unwrap(); assert!(b[..k] == big[at..at + k], "{name} at {at}"); at += k } let took = s.elapsed(); println!("{name}: {} of 128 MB came from the disk, {took:?}", (count() - n) >> 20);
        let s = Instant::now(); for i in 0..5000usize { g.read_exact_at(&mut b[..100], (i * 26_000) as u64).unwrap(); assert!(b[..100] == big[i * 26_000..i * 26_000 + 100]) } let slow = s.elapsed(); let s = Instant::now(); for i in 0..5000usize { f.read_exact_at(&mut b[..100], (i * 26_000) as u64).unwrap() } println!("{name}: 5000 small reads {slow:?}, from the memory {:?}", s.elapsed());
        drop((f, g)); let mut seed = 3u64; let mut bad = 0;
        for size in [0usize, 1, 511, 512, 513, 4095, 4096, 4097, 65535, 65536, 65537, 1048575, 1048576, 1048577, 1114111, 1114112, 1114113, 3000001] {
            let p = d.join("s.bin"); fs::write(&p, &big[big.len() - size..]).unwrap(); let want = &big[big.len() - size..]; let f = File::options().read(true).write(true).open(&p).unwrap(); os::sync(&f).unwrap(); let g = os::from_disk(&f).unwrap();
            for r in 0..60 { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; let at = if r % 3 == 0 { size.saturating_sub((seed % 5000) as usize) } else { (seed % (size as u64 + 1)) as usize }; let len = ((seed >> 20) as usize % 2_500_000).min(if r % 2 == 0 { size - at } else { usize::MAX }); let mut b = vec![1u8; len]; let r = g.read_exact_at(&mut b, at as u64);
                let fine = if at + len <= size { r.is_ok() && b == want[at..at + len] } else { r.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::UnexpectedEof) }; if !fine { bad += 1; if bad < 5 { println!("{name}: size {size} at {at} len {len}: {r:?}") } } }
        }
        println!("{name}: {bad} wrong reads"); let _ = fs::remove_file(&p); let _ = fs::remove_file(d.join("s.bin"));
        // somebody else has the archive open, and lets nobody write
        let e = d.join("e"); let _ = fs::remove_dir_all(&e); fs::create_dir_all(e.join("d")).unwrap(); fs::write(e.join("d/a"), &big[..3_000_000]).unwrap(); let glass = |a: &[&str]| { let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(&e).output().unwrap(); format!("{:?} {}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) };
        println!("{name}: {}", glass(&["pack", "d", "--verify"])); let held = File::options().read(true).share_mode(1).open(e.join("d.glass")); println!("{name}, held {}: {}", held.is_ok(), glass(&["verify", "d.glass", "d"])); drop(held); println!("{name}: {}", glass(&["pack", "d", "-o", "x.glass", "--verify", "--delete-originals"])); let _ = fs::remove_dir_all(&e);
    }
    let _ = Read::read(&mut &b""[..], &mut []);
}
