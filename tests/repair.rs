//! `glass compact A.glass` repairs a damaged list of files in place (045b): only if every block is good, and never so that a killed run leaves something else than the old file or the new one.
//! `GLASS_BIN=/path/to/other/glass` runs the tests on another build.
mod forge;
use forge::forge;
use std::{collections::BTreeMap, fs, os::unix::{fs::{MetadataExt, PermissionsExt}, process::CommandExt}, path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};
mod speed;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("repair-{name}")); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn get(&self, p: &str) -> Vec<u8> { fs::read(self.at(p)).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> (i32, String, String) { let o = self.cmd(a).output().unwrap(); (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned()) }
    fn ok(&self, a: &[&str]) -> (String, String) { let (c, o, e) = self.run(a); assert_eq!(c, 0, "{a:?} {o} {e}"); (o, e) }
    fn err(&self, a: &[&str], code: &str) -> String { let (c, o, e) = self.run(a); assert!(c == 2 && e.contains(&format!("error[{code}]")), "{a:?} ={c} {o} {e}"); e }
    /// What the archive holds.
    fn tree(&self, a: &str) -> BTreeMap<String, Vec<u8>> { let _ = fs::remove_dir_all(self.at("tree")); self.ok(&["unpack", a, "-o", "tree"]); let mut v = BTreeMap::new(); walk(&self.at("tree"), "", &mut v); v }
    /// Nothing but the archives and folders that belong here.
    fn beside(&self) -> Vec<String> { fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.contains(".partial")).collect() }
    /// It is refused, and nothing is changed.
    fn refused(&self, a: &[&str], code: &str) -> String { let (b, i) = (self.get("x.glass"), fs::metadata(self.at("x.glass")).unwrap().ino()); let e = self.err(a, code); assert!(self.get("x.glass") == b && fs::metadata(self.at("x.glass")).unwrap().ino() == i && self.beside().is_empty(), "{a:?} {e}"); e }
}
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn walk(d: &Path, at: &str, v: &mut BTreeMap<String, Vec<u8>>) { for e in fs::read_dir(d).unwrap() { let e = e.unwrap(); let n = format!("{at}{}", e.file_name().to_str().unwrap()); if e.path().is_dir() { walk(&e.path(), &format!("{n}/"), v) } else { v.insert(n, fs::read(e.path()).unwrap()); } } }
/// `d.glass`: packed, or also changed by two `add`s and an `rm`.
fn project(name: &str, changed: bool) -> Dir {
    let t = Dir::new(name); t.put("d/a.txt", "a text\n".repeat(50)); t.put("d/b.csv", (0..3000).map(|i| format!("{i},{}\n", i * i)).collect::<String>()); t.put("d/sub/n.bin", (0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect::<Vec<_>>());
    t.put("c.log", (0..3000).map(|i| format!("line {i} ok\n")).collect::<String>()); t.put("new.txt", "new\n"); t.ok(&["pack", "d"]); if changed { t.ok(&["add", "d.glass", "c.log"]); t.ok(&["add", "d.glass", "new.txt"]); t.ok(&["rm", "d.glass", "a.txt"]); } t
}
fn u64_at(b: &[u8], at: usize) -> usize { u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) as usize }
/// Where they lie in an archive of format 4: header, copy with its end, index, footer.
fn places(b: &[u8]) -> [(&'static str, usize, usize); 4] {
    let n = b.len(); let (at, len, copy, diff) = (u64_at(b, n - 56), u64_at(b, n - 48), u64_at(b, n - 32), u32::from_le_bytes(b[n - 24..n - 20].try_into().unwrap()) as usize);
    [("header", 0, 8), ("copy", copy - 56 - if diff > 0 { diff } else { len }, copy), ("index", at, n - 56), ("footer", n - 56, n)]
}
fn flip(b: &[u8], at: usize) -> Vec<u8> { let mut b = b.to_vec(); b[at] ^= 1 << (at % 8); b }
const AGAIN: &str = "good again";

/// A changed byte anywhere in the header, the list, its copy or the end: every command but `compact` leaves the archive alone, `compact` makes it whole and says so once, and then it is as good as new.
#[test] fn every_place() {
    for changed in [false, true] {
        let t = project(if changed { "changed" } else { "fresh" }, changed); let b = t.get("d.glass"); let want = t.tree("d.glass"); let list = t.ok(&["ls", "-l", "d.glass"]).0;
        for (what, from, to) in places(&b) { let step = ((to - from) / 12).max(1); for at in (from..to).step_by(step) {
            t.put("x.glass", flip(&b, at)); let e = t.refused(&["verify", "x.glass"], "damaged"); assert!(e.contains("glass compact x.glass") && !e.contains("NEW.glass"), "{what} {at} {e}");
            if what != "copy" { for a in [&["add", "x.glass", "d/a.txt", "--at", "z"][..], &["rm", "x.glass", "b.csv"], &["merge", "x.glass", "-o", "m.glass"]] { let e = t.refused(a, "damaged"); assert!(e.contains("glass compact x.glass") && !e.contains("NEW.glass"), "{e}") } }
            let (_, e) = t.ok(&["compact", "x.glass"]); assert!(e.matches(AGAIN).count() == 1 && e.lines().filter(|l| !l.is_empty()).count() <= 2, "{what} {at} {e}"); let says = if e.contains("the second copy of the list of files was damaged") { "copy" } else if e.contains("the list of files was damaged") { "index" } else if e.contains("the first bytes of the archive were damaged") { "header" } else if e.contains("the last bytes of the archive were damaged") { "footer" } else { "" }; assert!(says == what || what == "footer" && says == "index", "{what} {at} {e}");
            let (_, e) = t.ok(&["verify", "x.glass"]); assert!(e.is_empty(), "{e}"); assert_eq!(t.ok(&["ls", "-l", "x.glass"]), (list.clone(), String::new())); assert!(t.beside().is_empty());
            let (o, e) = t.ok(&["compact", "x.glass"]); assert!(o.contains("nothing to gain") && e.is_empty(), "{o} {e}");
        }
        assert!(t.tree("x.glass") == want, "{what}"); t.ok(&["add", "x.glass", "d/a.txt", "--at", "z"]); t.ok(&["rm", "x.glass", "z"]); t.ok(&["verify", "x.glass"]); assert!(t.tree("x.glass") == want) }
    }
}
/// With `-o` the damaged one stays as it is, as before.
#[test] fn elsewhere() {
    let t = project("elsewhere", true); let b = t.get("d.glass"); let want = t.tree("d.glass");
    for (what, from, to) in places(&b) { let x = flip(&b, (from + to) / 2); t.put("x.glass", &x); let _ = fs::remove_file(t.at("y.glass")); let (_, e) = t.ok(&["compact", "x.glass", "-o", "y.glass"]); assert!(!e.contains(AGAIN), "{what} {e}"); assert!(t.get("x.glass") == x && t.tree("y.glass") == want); t.ok(&["verify", "y.glass"]); }
}
/// A bad block too, or one that this glasspack does not know, or an end that is not complete: refused, and the file is not touched.
#[test] fn refuses() {
    for changed in [false, true] {
        let t = project(if changed { "bad-changed" } else { "bad" }, changed); let b = t.get("d.glass"); let p = places(&b);
        let used = t.tree("d.glass"); let blocks: Vec<(usize, usize)> = forge::Parts::of(&b).blocks().iter().map(|k| (if k.off < p[1].1 { k.off } else { k.off + p[1].2 - p[1].1 }, k.len)).collect(); assert!(blocks.len() > 2); let mut loose = 0;
        for (at, len) in blocks { for (what, from, to) in p { let mut x = flip(&b, (from + to) / 2); x[at + len / 2] ^= 4; t.put("x.glass", &x);
            let e = t.refused(&["compact", "x.glass"], "damaged");
            if e.contains("no file uses") { loose += 1; assert!(e.contains("glass compact x.glass -o NEW.glass"), "{e}"); let _ = fs::remove_file(t.at("y.glass")); t.ok(&["compact", "x.glass", "-o", "y.glass"]); assert!(t.tree("y.glass") == used && t.get("x.glass") == x) }
            else { assert!(e.contains("checksum of block") && e.contains("glass unpack"), "{what} {e}"); assert_eq!(t.run(&["unpack", "x.glass", "-o", "part"]).0, 1); let _ = fs::remove_dir_all(t.at("part")); }
        } }
        assert_eq!(loose > 0, changed);
        for k in 0..forge::Parts::of(&b).blocks().len() { let y = forge(&b, &[&format!("step:{k}")]); for (_, from, to) in places(&y) { t.put("x.glass", flip(&y, (from + to) / 2)); t.refused(&["compact", "x.glass"], "newer"); } }
        for cut in [1, 30, 57] { t.put("x.glass", &b[..b.len() - cut]); let (c, _, e) = t.run(&["compact", "x.glass"]); if changed { assert!(c == 2 && e.contains("error[unfinished]") && e.contains("--drop-unfinished"), "{e}") } else { assert!(c == 2, "{e}") } assert!(t.get("x.glass") == b[..b.len() - cut] && t.beside().is_empty());
            let mut x = b[..b.len() - cut].to_vec(); x[3] ^= 1; t.put("x.glass", &x); assert_eq!(t.run(&["compact", "x.glass"]).0, 2); assert!(t.get("x.glass") == x) }
        // the list and its copy: nothing is left to repair it with
        let mut x = flip(&b, p[1].1 + 3); x[p[2].1 + 3] ^= 1; t.put("x.glass", x); let e = t.refused(&["compact", "x.glass"], if changed { "unfinished" } else { "damaged" }); assert!(!changed || e.contains("damaged or not complete") && e.contains("copy the archive again"), "{e}");
    }
    // a part that this glasspack must not change
    let t = project("mark", false); let y = forge(&t.get("d.glass"), &["extra:7:2:20"]); let n = y.len(); t.put("x.glass", flip(&y, n - 60)); t.refused(&["compact", "x.glass"], "newer");
    let y = forge(&t.get("d.glass"), &["extra:7:1:20"]); let n = y.len(); t.put("x.glass", flip(&y, n - 60)); t.ok(&["compact", "x.glass"]); assert!(t.ok(&["verify", "x.glass"]).1.contains("does not know (number 7)"));
}
/// An archive of format 3 has no copy, but a damaged header harms nothing: it becomes a whole one of format 4.
#[test] fn format_3() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved"); let mut n = 0;
    for f in fs::read_dir(dir).unwrap() { let f = f.unwrap().path(); if f.extension().is_none_or(|e| e != "glass") { continue } let b = fs::read(&f).unwrap(); if b[6] != 3 { continue }
        let t = Dir::new("three"); t.put("d.glass", &b); if t.run(&["verify", "d.glass"]).0 != 0 { continue } n += 1; let want = t.tree("d.glass");
        for at in [0, 3, 6, 7] { t.put("x.glass", flip(&b, at)); let e = t.refused(&["verify", "x.glass"], "damaged"); assert!(e.contains("glass compact x.glass"), "{e}"); let (_, e) = t.ok(&["compact", "x.glass"]); assert!(e.contains("the first bytes of the archive were damaged and are good again"), "{e}"); assert_eq!(t.get("x.glass")[..8], *b"\x89tfs\r\n\x04\n"); assert!(t.ok(&["verify", "x.glass"]).1.is_empty()); assert!(t.tree("x.glass") == want); }
        t.put("x.glass", flip(&b, b.len() - 50)); let (c, _, e) = t.run(&["compact", "x.glass"]); assert!(c == 2 && (e.contains("error[damaged]") || e.contains("error[unfinished]") && e.contains("damaged or not complete")), "{e}"); assert!(t.get("x.glass")[..8] == b[..8]);
    }
    assert!(n > 1, "{n}");
}
/// What `compact` in place respects holds here too: links, rights, a lock, room on the disk, `--memory`.
#[test] fn respects() {
    let t = project("respects", true); let b = t.get("d.glass"); let bad = flip(&b, b.len() - 60); let mode = |m| fs::set_permissions(t.at("x.glass"), fs::Permissions::from_mode(m)).unwrap(); let is = || fs::metadata(t.at("x.glass")).unwrap();
    std::os::unix::fs::symlink("x.glass", t.at("l.glass")).unwrap(); for m in [0o600, 0o640, 0o664] { t.put("x.glass", &bad); mode(m); let i = is().ino(); t.ok(&["compact", "l.glass"]); assert!(is().mode() & 0o7777 == m && is().ino() != i && fs::symlink_metadata(t.at("l.glass")).unwrap().is_symlink()); t.ok(&["verify", "x.glass"]); }
    t.put("x.glass", &bad); mode(0o444); if fs::File::options().write(true).open(t.at("x.glass")).is_err() { t.refused(&["compact", "x.glass"], "io"); } mode(0o644);
    fs::hard_link(t.at("x.glass"), t.at("hard.glass")).unwrap(); let e = t.ok(&["compact", "x.glass"]).1; assert!(e.contains("other names") && e.contains(AGAIN), "{e}"); assert!(t.get("hard.glass") == bad);
    t.put("x.glass", &bad); { use std::os::fd::AsRawFd; let f = fs::File::open(t.at("x.glass")).unwrap(); assert_eq!(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) }, 0); t.refused(&["compact", "x.glass"], "busy"); }
    t.refused(&["compact", "x.glass", "--memory", "1M"], "memory");
    let size = t.get("d.glass").len() as u64; for n in [100, size / 4, size / 2] { let mut c = t.cmd(&["compact", "x.glass"]); unsafe { c.pre_exec(move || { libc::signal(libc::SIGXFSZ, libc::SIG_IGN); let l = libc::rlimit { rlim_cur: n, rlim_max: n }; libc::setrlimit(libc::RLIMIT_FSIZE, &l); Ok(()) }) }; let o = c.output().unwrap(); assert!(o.status.code() == Some(2) && String::from_utf8_lossy(&o.stderr).contains("error[io]"), "{n} {}", String::from_utf8_lossy(&o.stderr)); assert!(t.get("x.glass") == bad && t.beside().is_empty()) }
    let j = t.ok(&["compact", "x.glass", "--json"]).0; assert!(j.contains("\"changed\":true"), "{j}");
    // what only reads never writes
    t.put("x.glass", &bad); let i = is(); for a in [&["ls", "x.glass"][..], &["cat", "x.glass", "b.csv"], &["grep", "ok", "x.glass"], &["info", "x.glass"], &["unpack", "x.glass", "-o", "o"], &["query", "x.glass", "b.csv", "--count"], &["schema", "x.glass"], &["wc", "x.glass"]] { t.ok(a); } t.err(&["verify", "x.glass"], "damaged"); assert!(t.get("x.glass") == bad && is().ino() == i.ino() && is().modified().unwrap() == i.modified().unwrap());
}
/// Killed at any moment: the damaged one as it was, or the whole one.
#[test] fn killed() {
    let t = Dir::new("killed"); for k in 0..4 { t.put(&format!("d/{k}.log"), (0..60_000).map(|i| format!("{k} line {i} took {} ms\n", (i * 7919 + k) % 5003)).collect::<String>()) } for i in 0..2000 { t.put(&format!("d/s/{i}"), format!("{i}\n")) } t.ok(&["pack", "d"]); t.put("n.txt", "n\n"); t.ok(&["add", "d.glass", "n.txt"]);
    let b = t.get("d.glass"); let bad = flip(&b, b.len() - 60); t.put("x.glass", &bad); let s = Instant::now(); t.ok(&["compact", "x.glass"]); let whole = s.elapsed().as_micros() as u64; let new = t.get("x.glass"); let (mut old, mut done, mut r) = (0, 0, 88172645463325252u64);
    for _ in 0..80 {
        t.put("x.glass", &bad); r ^= r << 13; r ^= r >> 7; r ^= r << 17; let mut c = t.cmd(&["compact", "x.glass"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_micros(r % (whole * 12 / 10))); c.kill().unwrap(); c.wait().unwrap();
        loop { use std::os::fd::AsRawFd; let f = fs::File::open(t.at("x.glass")).unwrap(); assert_eq!(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) }, 0); if f.metadata().unwrap().ino() == fs::metadata(t.at("x.glass")).unwrap().ino() { break } } // the last step is a process of its own, which holds the lock until it is done
        assert!(t.beside().is_empty()); let x = t.get("x.glass"); if x == bad { old += 1 } else { assert!(x == new, "neither the old one nor the new one"); done += 1 }
    }
    assert!(old > 10 || !speed::strict(), "{old} {done}"); t.put("x.glass", &bad); t.ok(&["compact", "x.glass"]); t.ok(&["verify", "x.glass"]); assert!(t.get("x.glass") == new);
}

// --- Found in a second review ---

fn foot(at: u64, len: u64, copy: u64, diff: u32, hash: u64, mark: &[u8; 8]) -> Vec<u8> { let mut b = vec![]; for x in [at, len, 100, copy] { b.extend_from_slice(&x.to_le_bytes()) } b.extend_from_slice(&diff.to_le_bytes()); b.extend_from_slice(&[4, 0, 0, 0]); b.extend_from_slice(&hash.to_le_bytes()); b.extend_from_slice(mark); b }
/// A file full of ends and copies that fit their places but have wrong checksums, or a right one and nonsense behind it: the error comes at once.
#[test] fn false_marks() {
    use xxhash_rust::xxh3::Xxh3; let t = Dir::new("marks"); let n = 3_000_000usize;
    for kind in ["copies of this length", "copies of a shorter length", "ends", "copies with a right checksum", "ends with a right checksum", "both"] {
        let mut b = b"\x89tfs\r\n\x04\n".to_vec(); b.resize(400, 0); let mut k = 0;
        while b.len() + 56 <= n - 200 {
            let e = b.len() as u64 + 56; k += 1; let whole = (e - 64) as u32; b.extend(match kind {
                "copies of this length" => foot(n as u64 - 64, 8, e, whole, 7, b"tfs-copy"), "copies of a shorter length" => foot(n as u64 - 100, 8, e, whole, 7, b"tfs-copy"), "ends" => foot(e / 2 + 80, e - 56 - e / 2 - 80, e / 2 + 80, 0, 7, b"tfs-end\n"),
                "both" if k % 2 == 0 => foot(e / 2 + 80, e - 56 - e / 2 - 80, e / 2 + 80, 0, 7, b"tfs-end\n"), "both" => foot(n as u64 - 100, 8, e, whole, 7, b"tfs-copy"),
                _ => { let end = kind.starts_with("ends"); let len = 40u64; let mut f = if end { foot(e - 56 - len, len, 104, 0, 0, b"tfs-end\n") } else { foot(n as u64 - 64 - 100, len, e, 0, 0, b"tfs-copy") }; let mut h = Xxh3::new(); h.update(&b[b.len() - len as usize..]); h.update(&f[..40]); f[40..48].copy_from_slice(&h.digest().to_le_bytes()); f }
            });
        }
        b.resize(n, 0); t.put("x.glass", &b); for a in [&["ls", "x.glass"][..], &["verify", "x.glass"], &["add", "x.glass", "x.glass"]] { let s = Instant::now(); t.err(a, "damaged"); assert!(s.elapsed() < Duration::from_millis(1500) * speed::slack(), "{kind} {a:?} {:?}", s.elapsed()); }
    }
}
/// The names of an answer, and whether it says that it is not the present state.
fn listed(t: &Dir, a: &str) -> Option<(Vec<String>, bool)> { let (c, o, e) = t.run(&["ls", a]); if c != 0 { assert!(c == 2 && e.contains("error["), "{e}"); return None } Some((o.lines().map(|l| l.to_string()).collect(), e.contains("not complete"))) }
/// One bad sector anywhere in a small archive that was changed: as long as one list or copy is whole something can be read, and an older state is never shown as the present one.
#[test] fn a_bad_sector() {
    for rows in [30, 3000, 40_000] { for changes in [1, 3] {
        let t = Dir::new(&format!("sector-{rows}-{changes}")); let mut r = 88172645463325252u64; let mut dice = move || { r ^= r << 13; r ^= r >> 7; r ^= r << 17; r };
        for f in ["a.csv", "b.log", "c.txt"] { t.put(&format!("d/{f}"), (0..rows).map(|i| format!("{i},{}\n", dice() % 1_000_003)).collect::<String>()) } for i in 0..150 { t.put(&format!("d/s/{i}"), format!("{i}\n")) } t.ok(&["pack", "d"]);
        let first = t.get("d.glass").len(); let mut states = vec![t.tree("d.glass")]; for k in 0..changes { t.put(&format!("n{k}.txt"), format!("new {k}\n")); t.ok(&["add", "d.glass", &format!("n{k}.txt")]); states.push(t.tree("d.glass")) }
        let b = t.get("d.glass"); let now = states.pop().unwrap(); let (_, _, whole) = places(&b[..first])[1]; let mut older = 0;
        for at in (first.saturating_sub(5000)..b.len()).step_by(((b.len() - first + 5000) / 40).max(1)).chain([b.len() / 4096 * 4096, b.len() - 4096.min(b.len()), first - 56]) {
            let mut x = b.clone(); let end = (at + 4096).min(b.len()); x[at..end].fill(0); t.put("x.glass", &x); let got = listed(&t, "x.glass");
            let Some((names, old)) = got else { assert!(at < whole, "{rows} {changes}: nothing can be read with zeros from {at} of {}, though the first copy ends at {whole}", b.len()); continue };
            if !old { assert_eq!(names, now.keys().cloned().collect::<Vec<_>>(), "an older state without a word: {at}"); continue } older += 1;
            assert!(states.iter().any(|s| names == s.keys().cloned().collect::<Vec<_>>()), "{at}"); let _ = fs::remove_dir_all(t.at("o")); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); assert!(c == 1 && (e.contains("older state") || e.contains("as it was before") || e.contains("could not be restored")) || c == 2 && e.contains("no file is whole"), "{at} {c} {e}"); let mut o = BTreeMap::new(); if t.at("o").is_dir() { walk(&t.at("o"), "", &mut o) } assert!(o.iter().all(|(k, v)| now.get(k) == Some(v)), "{at}");
            for a in [&["add", "x.glass", "n0.txt", "--at", "z"][..], &["rm", "x.glass", "s/1"], &["compact", "x.glass"], &["compact", "x.glass", "-o", "y.glass"], &["merge", "x.glass", "-o", "y.glass"]] { let e = t.refused(a, "unfinished"); assert!(e.contains("not complete"), "{e}"); } let (c, _, e) = t.run(&["verify", "x.glass"]); assert!(c == 2 && (e.contains("error[unfinished]") || e.contains("error[damaged]")), "{e}");
        }
        assert!(older > 0, "{rows} {changes}");
    } }
}
/// The state that only a copy still knows: it says that later changes are missing, and after `--drop-unfinished` the archive is whole again, with a second copy that holds.
#[test] fn a_lone_copy() {
    for rm in [false, true] {
        let t = project(if rm { "lone-rm" } else { "lone-add" }, false); let first = t.get("d.glass"); let want = t.tree("d.glass"); t.ok(&["add", "d.glass", "c.log"]); let mut x = t.get("d.glass"); x[first.len() - 200..].fill(0); t.put("x.glass", &x);
        let e = t.ok(&["ls", "x.glass"]).1; assert!(e.contains("not complete") && e.contains("later changes are missing"), "{e}"); let e = t.err(&["verify", "x.glass"], "unfinished"); assert!(e.contains("glass compact x.glass --drop-unfinished") && !e.contains("glass add or"), "{e}");
        if rm { t.ok(&["rm", "x.glass", "a.txt", "--drop-unfinished"]); } else { t.ok(&["add", "x.glass", "new.txt", "--drop-unfinished"]); }
        let mut want = want; if rm { want.remove("a.txt"); } else { want.insert("new.txt".into(), b"new\n".to_vec()); } assert!(t.tree("x.glass") == want); t.ok(&["verify", "x.glass"]); let y = t.get("x.glass"); t.put("x.glass", flip(&y, y.len() - 60)); assert!(t.tree("x.glass") == want, "its copy");
        t.put("x.glass", &y); t.ok(&["add", "x.glass", "c.log"]); t.ok(&["verify", "x.glass"]); t.ok(&["compact", "x.glass"]); t.ok(&["verify", "x.glass"]); want.insert("c.log".into(), t.get("c.log")); assert!(t.tree("x.glass") == want);
    }
}
/// Advice that can be followed.
#[test] fn advice() {
    let t = project("advice", true); let b = t.get("d.glass"); t.put("x.glass", &b[..b.len() - 9]); let _ = fs::remove_dir_all(t.at("o")); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); assert!(c == 1 && e.contains("glass compact x.glass --drop-unfinished") && !e.contains("glass add or"), "{e}");
    // a part marked read only
    t.put("x.glass", forge(&b, &["extra:7:2:20"])); t.ok(&["ls", "x.glass"]); for a in [&["rm", "x.glass", "b.csv"][..], &["add", "x.glass", "new.txt", "--at", "z"], &["compact", "x.glass"]] { let e = t.refused(a, "newer"); assert!(e.contains("can be read, but not changed") && e.contains("number 7") && !e.contains("must be understood"), "{e}"); }
    // more unknown parts than anybody wants to read
    let many: Vec<String> = (7..507).map(|i| format!("extra:{i}:0:2")).collect(); t.put("x.glass", forge(&b, &many.iter().map(|s| &s[..]).collect::<Vec<_>>())); for a in ["verify", "info"] { let e = t.ok(&[a, "x.glass"]).1; assert!(e.contains("holds 500 parts") && e.contains("7, 8, 9, ...") && e.len() < 300, "{e}"); }
    // `verify` names the command that works: a bad block that no file uses is in the way of a repair in place
    let p = places(&b); let mut loose = 0; for k in forge::Parts::of(&b).blocks() { let at = if k.off < p[1].1 { k.off } else { k.off + p[1].2 - p[1].1 }; for i in [b.len() - 60, p[1].1 + 5, 3] {
        let mut x = flip(&b, i); x[at + k.len / 2] ^= 4; t.put("x.glass", &x); let (c, o, e) = t.run(&["verify", "x.glass"]); assert_eq!(c, 2); if o.contains("damaged:") { continue } loose += 1; assert!(e.contains("glass compact x.glass -o NEW.glass"), "{e}"); let _ = fs::remove_file(t.at("NEW.glass")); t.ok(&["compact", "x.glass", "-o", "NEW.glass"]); t.ok(&["verify", "NEW.glass"]); } } assert!(loose > 0);
    // nothing to gain is not the same as good
    t.ok(&["compact", "d.glass"]); let b = t.get("d.glass"); let k = &forge::Parts::of(&b).blocks()[0]; t.put("x.glass", flip(&b, k.off + if k.off < places(&b)[1].1 { 0 } else { places(&b)[1].2 - places(&b)[1].1 } + 3)); t.err(&["verify", "x.glass"], "damaged"); let (o, _) = t.ok(&["compact", "x.glass"]); assert!(o.contains("nothing to gain") && o.contains("not checked") && o.contains("glass verify x.glass"), "{o}"); assert!(t.ok(&["compact", "x.glass", "--json"]).0.contains("\"checked\":false"));
}

// --- A new user tried it ---

/// An archive whose end is missing: every message ends its sentence; `verify` says which files went with the end, and that the others are good.
#[test] fn says_what_is_missing() {
    let t = project("missing", false); t.ok(&["add", "d.glass", "new.txt"]); let b = t.get("d.glass"); t.put("x.glass", &b[..b.len() - 9]);
    for a in [&["ls", "x.glass"][..], &["grep", "a", "x.glass"], &["wc", "x.glass"]] { let e = t.ok(a).1; assert!(e.contains("not complete") && !e.contains("what was there before is\n") && e.contains("the archive as it was before"), "{e}"); }
    let e = t.refused(&["verify", "x.glass"], "unfinished"); assert!(e.contains("not complete") && e.contains("held 1 file: new.txt") && e.contains("all 3 files from before are good") && e.contains("glass compact x.glass --drop-unfinished"), "{e}");
    let e = t.refused(&["compact", "x.glass"], "unfinished"); assert!(e.contains("held 1 file: new.txt") && e.contains("nothing was changed") && e.contains("glass compact x.glass --drop-unfinished"), "{e}");
    let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); assert!(c == 1 && e.contains("held 1 file: new.txt") && e.contains("glass compact x.glass --drop-unfinished"), "{e}");
    // a damaged block as well: then `verify` does not call the others good, and names both
    t.ok(&["pack", "d", "-o", "f.glass"]); let f = t.get("f.glass"); let p = places(&f); let k = &forge::Parts::of(&f).blocks()[0]; let mut x = b[..b.len() - 9].to_vec(); x[if k.off < p[1].1 { k.off } else { k.off + p[1].2 - p[1].1 } + 3] ^= 1; t.put("x.glass", &x);
    let e = t.refused(&["verify", "x.glass"], "damaged"); assert!(e.contains("not complete") && e.contains("held 1 file: new.txt") && !e.contains("from before are good"), "{e}");
    // the state of a lone copy: nobody knows what came later
    let mut x = b.clone(); let n = t.get("f.glass").len(); x[n - 200..].fill(0); t.put("x.glass", &x); let e = t.refused(&["verify", "x.glass"], "unfinished"); assert!(e.contains("later changes are missing") && e.contains("cannot be known") && e.contains("all 3 files") && e.contains("glass compact x.glass --drop-unfinished"), "{e}");
}
/// `compact --drop-unfinished` gives up the end and says what was in it, in place or to a new archive; without the option, or with a damaged block, nothing is changed.
#[test] fn drops_the_end() {
    for (name, back) in [("drop-cut", 9), ("drop-more", 60), ("drop-lone", 0)] {
        let t = project(name, false); let want = t.tree("d.glass"); let first = t.get("d.glass"); t.ok(&["add", "d.glass", "new.txt"]); let b = t.get("d.glass"); let mut x = b[..b.len() - back].to_vec(); if back == 0 { x[first.len() - 200..].fill(0) } t.put("x.glass", &x); let held = if back == 0 { "cannot be known" } else { "held 1 file: new.txt" };
        let (_, e) = t.ok(&["compact", "x.glass", "--drop-unfinished", "-o", "y.glass"]); assert!(e.contains(held) && t.get("x.glass") == x, "{e}"); assert!(t.tree("y.glass") == want); assert!(t.ok(&["verify", "y.glass"]).1.is_empty());
        let (o, e) = t.ok(&["compact", "x.glass", "--drop-unfinished"]); assert!(e.contains(held) && e.contains("not complete") && o.contains(" -> "), "{o} {e}"); assert!(t.tree("x.glass") == want && t.beside().is_empty()); assert!(t.ok(&["verify", "x.glass"]).1.is_empty()); let c = t.get("x.glass"); t.put("x.glass", flip(&c, c.len() - 60)); assert!(t.tree("x.glass") == want, "its copy");
        // on a sound archive the option does nothing of its own
        t.put("x.glass", &c); assert!(t.ok(&["compact", "x.glass", "--drop-unfinished"]).0.contains("nothing to gain") && t.get("x.glass") == c);
        let p = places(&first); let k = &forge::Parts::of(&first).blocks()[0]; let mut y = x.clone(); y[if k.off < p[1].1 { k.off } else { k.off + p[1].2 - p[1].1 } + 3] ^= 1; t.put("x.glass", &y); let e = t.refused(&["compact", "x.glass", "--drop-unfinished"], "damaged"); assert!(e.contains("nothing was changed") && e.contains("glass verify"), "{e}");
    }
    let t = project("drop-rm", false); let e = t.err(&["rm", "d.glass", "--drop-unfinished"], "usage"); assert!(e.contains("run: glass compact d.glass --drop-unfinished"), "{e}");
    // an interrupted rm: no file is lost with it
    let b = { t.ok(&["rm", "d.glass", "a.txt"]); t.get("d.glass") }; t.put("x.glass", &b[..b.len() - 9]); let e = t.ok(&["compact", "x.glass", "--drop-unfinished"]).1; assert!(e.contains("held no other files"), "{e}"); assert_eq!(t.tree("x.glass").len(), 3);
}
/// Reading over a hole names the good lines nearest to what was asked for, and how to save all that is good.
#[test] fn near_a_hole() {
    let t = Dir::new("hole"); let mut r = 88172645463325252u64; let line = |i: usize, r: &mut u64| { *r ^= *r << 13; *r ^= *r >> 7; *r ^= *r << 17; format!("{i} {:016x}{:016x}\n", *r, r.wrapping_mul(2654435761)) }; let text: Vec<String> = (1..=400_000).map(|i| line(i, &mut r)).collect(); t.put("d/a.log", text.concat()); t.put("d/b.txt", "fine\n"); t.put("n.txt", "n\n"); t.ok(&["pack", "d", "--fast"]);
    let mut b = t.get("d.glass"); let k = b.len() / 3; b[k] ^= 1; t.put("x.glass", &b); let (_, o, _) = t.run(&["verify", "x.glass"]); let n: Vec<usize> = o.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect(); let (from, to) = (n[0], n[1]); assert!(from > 100 && to < 399_000, "{o}");
    let good = |e: &str| { let c = e.split("glass slice x.glass a.log -L ").nth(1).unwrap_or_else(|| panic!("{e}")); let v: Vec<usize> = c.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).take(2).collect(); assert_eq!(t.ok(&["slice", "x.glass", "a.log", "-L", &format!("{}:{}", v[0], v[1])]).0, text[v[0] - 1..v[1]].concat()); (v[0], v[1]) };
    for (a, near) in [(vec!["slice", "x.glass", "a.log", "-L", "A:B"], (from - 3, from - 1)), (vec!["slice", "x.glass", "a.log", "-L", "C:D"], (from - 10, from - 1)), (vec!["slice", "x.glass", "a.log", "-L", "E:F"], (to + 1, to + 4))] {
        let (x, y) = match a[4] { "A:B" => (from - 3, from + 5), "C:D" => (from + 2, from + 3), _ => (to - 2, to + 4) }; let l = format!("{x}:{y}"); let mut a = a.clone(); a[4] = &l; let e = t.err(&a, "damaged"); assert_eq!(good(&e), near, "{e}"); assert!(e.contains("a.log") && e.contains("are lost, the others are good") && e.contains("glass unpack x.glass --partial"), "{e}");
    }
    let head = (to + 10).to_string(); let tail = (400_000 - from + 10).to_string(); for a in [&["cat", "x.glass", "a.log"][..], &["cat", "x.glass", "a.log", "b.txt"], &["head", "x.glass", "a.log", "-n", &head], &["tail", "x.glass", "a.log", "-n", &tail]] { let e = t.err(a, "damaged"); good(&e); assert!(e.contains("--partial"), "{e}"); }
    let (c, _, e) = t.run(&["cat", "x.glass", "a.log", "--json"]); assert!(c == 2 && e.contains("\"error\":\"damaged\"") && e.contains("glass slice x.glass a.log -L"), "{e}");
    let e = t.refused(&["add", "x.glass", "n.txt"], "damaged"); assert!(e.contains("nothing was changed"), "{e}");
    // a file that is not text has no lines
    t.put("e/x.bin", (0..60_000u64).flat_map(|i| i.wrapping_mul(0x9e3779b97f4a7c15).to_le_bytes()).collect::<Vec<_>>()); t.ok(&["pack", "e"]); let mut b = t.get("e.glass"); let k = b.len() / 2; b[k] ^= 1; t.put("x.glass", &b); let e = t.err(&["cat", "x.glass", "x.bin"], "damaged"); assert!(e.contains("x.bin") && !e.contains("glass slice"), "{e}");
}
/// The damaged file was taken off the list: `compact` in place does not throw its good lines away, `-o` leaves them in the old archive.
#[test] fn a_removed_file() {
    let t = project("removed", false); let b = t.get("d.glass"); let p = places(&b); let mut seen = 0;
    for k in forge::Parts::of(&b).blocks() { let mut x = b.clone(); x[if k.off < p[1].1 { k.off } else { k.off + p[1].2 - p[1].1 } + k.len / 2] ^= 4; t.put("x.glass", &x); let (_, o, _) = t.run(&["verify", "x.glass"]); let bad: Vec<String> = o.lines().filter_map(|l| Some(l.strip_prefix("damaged: ")?.split("  ").next()?.to_string())).collect(); if bad.is_empty() || bad.len() == 3 { continue } seen += 1;
        t.ok(&[&["rm", "x.glass"], &bad.iter().map(|s| &s[..]).collect::<Vec<_>>()[..]].concat()); let left = t.tree("x.glass"); let e = t.refused(&["compact", "x.glass"], "damaged"); assert!(e.contains("glass unpack --partial") && e.contains("nothing was changed") && e.contains("glass compact x.glass -o NEW.glass"), "{e}");
        let _ = fs::remove_file(t.at("NEW.glass")); t.ok(&["compact", "x.glass", "-o", "NEW.glass"]); t.ok(&["verify", "NEW.glass"]); assert!(t.tree("NEW.glass") == left); }
    assert!(seen > 0); assert!(t.ok(&["rm", "--help"]).0.contains("--partial"));
}
/// No speed for so little that it says nothing; and what `--force` of `add` is for.
#[test] fn small_things() {
    let t = project("small", false); let o = [t.ok(&["pack", "d", "-f"]).0, t.ok(&["add", "d.glass", "new.txt"]).0, t.ok(&["verify", "d.glass"]).0, t.ok(&["unpack", "d.glass", "-o", "o"]).0]; for o in o { assert!(!o.contains("MB/s") && o.trim_end().ends_with(" s"), "{o}") }
    t.put("big.log", "one line of this file\n".repeat(20_000_000 / 22)); let o = t.ok(&["pack", "big.log"]).0; let s: f64 = o.split(" in ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap(); assert!(o.contains(" MB/s") || s <= 0.1, "{o}"); assert!(t.ok(&["add", "--help"]).0.contains("Bring changed files up to date"));
}
