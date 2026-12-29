//! What only macOS has: every case of the list of special cases, by its number, written from the wanted behaviour before the port. Archives with names or links that no Mac can have are made by `forge::made`.
//! Needs what every Mac has: `hdiutil` for disks of other kinds, `chflags`, `xattr`.
#![cfg(target_os = "macos")]
mod forge;
use forge::{made, What::*};
use std::{fs, os::unix::{ffi::OsStrExt, process::ExitStatusExt}, path::{Path, PathBuf}, process::{Output, Stdio}, time::Duration};
mod sys;
use sys::Command;
use sys::{clean, symlink};
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mac-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn get(&self, p: &str) -> String { fs::read_to_string(self.at(p)).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(program()); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// Ends with this code; what it says beside its result.
    fn says(&self, a: &[&str], code: i32) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(code), "{a:?} {} {e}", text(&o.stdout)); e }
    fn names(&self, d: &str) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(self.at(d)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != "home").collect(); v.sort(); v }
    /// A program of the system, in this folder.
    fn tool(&self, c: &str, a: &[&str]) -> String { let o = Command::new(c).args(a).current_dir(&self.0).output().unwrap(); assert!(o.status.success(), "{c} {a:?} {}{}", text(&o.stdout), text(&o.stderr)); text(&o.stdout) }
    /// A backend that takes its time, so that a run can be caught at work.
    fn slowly(&self) -> [&'static str; 4] { self.put("slow.sh", "sleep 0.2; exec gzip -1"); self.put("home/glasspack/config.toml", "[commands]\n\"sh slow.sh\" = \"gzip -d\"\n"); for i in 0..70 { self.put(&format!("d/{i}.txt"), noise(i, 300_000)) } ["--backend", "cmd:sh slow.sh", "-j", "1"] }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
/// The same as in `only_windows.rs`. One round of a test that has to meet a moment inside a run of `glass`, which it cannot see from outside: it came too early, too late, or met it.
enum Round { Early(&'static str), Late(&'static str), Noticed, Lost(String) } use Round::{Early, Late, Lost, Noticed};
/// Such a test has checked nothing if none of its rounds met the moment, and must not end green then: on another computer, with another disk or a quicker program, a fault could come back and nobody would see it. So all go through here: at least `least` rounds, then on until `enough` of them met it, `most` at the most; and none at all is a fault like one that was not noticed.
/// `one` says how long it waited. In the first `least` rounds that is its own choice; after them it is told, and that closes in on the moment from both sides, and opens again when a run takes longer or shorter than those before, for other tests run beside this one.
fn rounds(name: &str, (least, enough, most): (u32, u32, u32), bad: &mut Vec<String>, mut one: impl FnMut(u32, Option<Duration>) -> (Duration, Round)) {
    let (mut r, mut seen, mut lost, mut said, mut missed) = (0, 0, 0, String::new(), std::collections::BTreeMap::new()); let (mut from, mut to) = (Duration::from_millis(1), None::<Duration>); // too early, and too late if that is known
    while r < least || seen < enough && r < most {
        let part = r as f64 * 0.618034 % 1.0; let (wait, met) = one(r, (r >= least).then(|| to.map_or(from.mul_f64(1.1 + 0.3 * part), |to| from + to.saturating_sub(from).mul_f64(part))));
        match met {
            Early(why) => { *missed.entry(why).or_insert(0) += 1; from = wait; if to.is_some_and(|to| to <= wait.mul_f64(1.02)) { to = None } }
            Late(why) => { *missed.entry(why).or_insert(0) += 1; to = Some(wait); if from >= wait.mul_f64(0.98) { from = wait.mul_f64(0.6) } }
            met => { seen += 1; from = from.min(wait); to = to.map(|to| to.max(wait)); if let Lost(s) = met { lost += 1; said = format!("round {r}: {}", s.replace(['\r', '\n'], " ")) } }
        }
        r += 1
    }
    println!("{name}: {lost} of {seen} not noticed, in {r} rounds; the others: {missed:?}; {said}"); if lost > 0 { bad.push(format!("{name}: {lost} of {seen} not noticed: {said}")) } if seen == 0 { bad.push(format!("{name}: never at the right moment, in {r} rounds: {missed:?}")) }
}
fn program() -> std::ffi::OsString { std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into()) }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn noise(seed: u64, n: usize) -> String { let mut x = seed + 88172645463325252; (0..n / 17).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{x:016x}\n") }).collect() }
const T: (i64, u32) = (1_700_000_000, 0);
fn skipped(e: &str) -> Vec<&str> { e.lines().filter_map(|l| l.strip_prefix("not unpacked: ")).collect() }
/// A disk of its own, in a file, for as long as this lives: where it is seen, and its device.
struct Disk(PathBuf, std::cell::RefCell<String>);
impl Disk {
    fn new(t: &Dir, kind: &str, size: &str) -> Disk {
        let at = t.at("disk"); fs::create_dir(&at).unwrap(); for i in 0.. { let o = Command::new("hdiutil").args(["create", "-ov", "-size", size, "-fs", kind, "-volname", "glass-test"]).arg(t.at("disk.dmg")).output().unwrap(); if o.status.success() { break } println!("no disk, try {i}: {}{}", text(&o.stdout), text(&o.stderr)); assert!(i < 10, "hdiutil makes no disk"); std::thread::sleep(Duration::from_secs(2)) } // a busy Mac refuses now and then
        let d = Disk::attach(t); Disk(at, d.into())
    }
    fn attach(t: &Dir) -> String {
        let at = t.at("disk"); for i in 0.. { let o = Command::new("hdiutil").args(["attach", "-nobrowse", "-mountpoint"]).arg(&at).arg(t.at("disk.dmg")).output().unwrap(); if o.status.success() { let o = text(&o.stdout); let d = o.split_whitespace().next().unwrap_or(""); assert!(d.starts_with("/dev/disk"), "{o}"); return d.into() } assert!(i < 10, "{}", text(&o.stderr)); std::thread::sleep(Duration::from_secs(1)) }
        unreachable!()
    }
    /// Taken out and put in again: then it is seen what is really on it. By its device, for macOS can take the folder away and still keep the disk; never by force, but with patience, for macOS itself looks at new files for a while.
    fn again(&self, t: &Dir) {
        let d = self.1.borrow().clone(); for i in 0.. { let o = Command::new("hdiutil").args(["detach", &d]).output().unwrap(); if o.status.success() { break } if i == 0 || i == 60 { println!("{d} is not taken out, try {i}: {}{}", text(&o.stderr), text(&Command::new("lsof").arg("+f").arg("--").arg(&self.0).output().unwrap().stdout)) } assert!(i < 60, "it cannot be taken out"); std::thread::sleep(Duration::from_secs(1)) }
        *self.1.borrow_mut() = Disk::attach(t)
    }
}
impl Drop for Disk { fn drop(&mut self) { for _ in 0..10 { if Command::new("hdiutil").args(["detach", "-quiet", "-force"]).arg(&*self.1.borrow()).status().is_ok_and(|s| s.success()) { return } std::thread::sleep(Duration::from_millis(500)) } } }

/// 1. é as one letter, or as e with an accent after it: alone each comes back so that it opens under both.
#[test] fn n1_accents_open_again() {
    let t = Dir::new("accents"); for (i, n) in ["e\u{301}.txt", "\u{e9}.txt", "\u{1100}\u{1161}.txt", "\u{ac00}.txt", "\u{212b}"].iter().enumerate() {
        t.put("x.glass", made(&[(n.as_bytes(), 0o644, T, File(b"hi\n"))])); let o = format!("o{i}"); t.ok(&["unpack", "x.glass", "-o", &o]); assert_eq!(fs::read(t.at(&o).join(n)).unwrap(), b"hi\n"); assert_eq!(t.ok(&["cat", "x.glass", n]), "hi\n"); let v = t.run(&["verify", "x.glass", &o]); assert_eq!(v.status.code(), Some(0), "{n:?}: {}{}", text(&v.stdout), text(&v.stderr));
        // and what comes from the disk goes in and comes back
        t.ok(&["pack", &o]); fs::rename(t.at(&o), t.at("was")).unwrap(); t.ok(&["unpack", &format!("{o}.glass")]); assert_eq!(t.names(&o), t.names("was")); clean(&t.at("was"));
    }
}
/// Two names of an archive that are one here: the first in the archive is written, the second named, exit code 1; and the rest is there.
fn one_of_two(t: &Dir, first: &str, second: &str) {
    t.put("x.glass", made(&[(b"0", 0o644, T, File(b"zero\n")), (first.as_bytes(), 0o644, T, File(b"first\n")), (second.as_bytes(), 0o644, T, File(b"second\n")), (b"zz", 0o644, T, File(b"last\n"))])); let count = |d: &str| sys::files(&t.at(d)).len();
    for a in [&["unpack", "x.glass", "-o", "o"][..], &["unpack", "x.glass", "--partial", "-o", "o"], &["unpack", "x.glass", "-o", "there"], &["unpack", "x.glass", "**", "-o", "o"], &["unpack", "x.glass", "-o", "o", "-j", "1"]] {
        t.put("there/mine", "mine\n"); let e = t.says(a, 1); let s = skipped(&e); assert!(s.len() == 1 && s[0].starts_with(&format!("{second}: ")), "{a:?} {e}"); let d = a[a.iter().position(|x| *x == "-o").unwrap() + 1]; assert_eq!(fs::read(t.at(d).join(first)).unwrap(), b"first\n"); assert_eq!((t.get(&format!("{d}/0")), t.get(&format!("{d}/zz"))), ("zero\n".into(), "last\n".into())); assert_eq!(count(d), if d == "o" { 3 } else { 4 });
        clean(&t.at("o")); clean(&t.at("there"));
    }
    for (n, c) in [(first, "first\n"), (second, "second\n")] { assert_eq!(t.ok(&["cat", "x.glass", n]), c); t.ok(&["unpack", "x.glass", n, "-o", "o"]); assert_eq!(fs::read_to_string(t.at("o").join(n)).unwrap(), c); clean(&t.at("o")) } // one alone is no problem
}
#[test] fn n1_accents_that_meet() { let t = Dir::new("meet"); one_of_two(&t, "e\u{301}.txt", "\u{e9}.txt"); one_of_two(&t, "caf\u{e9}", "cafe\u{301}") }
/// 2. The usual disk takes upper and lower case for one.
#[test] fn n2_upper_and_lower_case() {
    let t = Dir::new("case"); one_of_two(&t, "File", "file"); one_of_two(&t, "README.md", "ReadMe.md"); one_of_two(&t, "\u{c4}rger", "\u{e4}rger"); one_of_two(&t, "a/In/x", "a/in/X");
    // a folder and a file; two folders: what is in both goes into one, and that is said
    t.put("x.glass", made(&[(b"Dir/a", 0o644, T, File(b"1\n")), (b"dir/A", 0o644, T, File(b"2\n")), (b"dir/b", 0o644, T, File(b"3\n")), (b"name", 0o644, T, File(b"4\n")), (b"Name/x", 0o644, T, File(b"5\n"))])); let e = t.says(&["unpack", "x.glass", "-o", "o"], 1); assert_eq!(skipped(&e).iter().map(|l| l.split(": ").next().unwrap()).collect::<Vec<_>>(), ["dir/A", "Name/x"], "{e}");
    assert_eq!((t.get("o/Dir/a"), t.get("o/Dir/b"), t.get("o/name")), ("1\n".into(), "3\n".into(), "4\n".into())); assert_eq!(t.names("o"), ["Dir", "name"]);
    t.put("y.glass", made(&[(b"Dir/a", 0o644, T, File(b"1\n")), (b"dir/b", 0o644, T, File(b"3\n"))])); let e = text(&t.run(&["unpack", "y.glass", "-o", "o2"]).stderr); assert!(skipped(&e).is_empty() && e.contains("Dir") && e.contains("dir"), "{e}"); assert_eq!((t.get("o2/Dir/a"), t.get("o2/dir/b")), ("1\n".into(), "3\n".into()));
}
/// 2. A link beside a folder of nearly its name: nothing is ever written through it.
#[test] fn n2_a_link_is_no_folder() {
    let t = Dir::new("way"); fs::create_dir(t.at("out")).unwrap(); for list in [[(&b"Way"[..], 0o777, T, Link(b"../out")), (b"way/x", 0o644, T, File(b"x\n")), (b"z", 0o644, T, File(b"z\n"))], [(b"Caf\xc3\xa9", 0o777, T, Link(b"../out")), (b"Cafe\xcc\x81/x", 0o644, T, File(b"x\n")), (b"z", 0o644, T, File(b"z\n"))], [(b"way/x", 0o644, T, File(b"x\n")), (b"Way", 0o777, T, Link(b"../out")), (b"z", 0o644, T, File(b"z\n"))]] {
        t.put("x.glass", made(&list)); for o in ["new", "there"] { t.put("there/mine", "mine\n"); let e = t.says(&["unpack", "x.glass", "-o", o], 1); assert_eq!(skipped(&e).len(), 1, "{e}"); assert_eq!(t.get(&format!("{o}/z")), "z\n"); assert!(t.names("out").is_empty(), "written through the link"); clean(&t.at(o)) }
    }
    // the link is there already, made by somebody else
    fs::create_dir(t.at("o")).unwrap(); symlink("../out", t.at("o/WAY")).unwrap(); let o = t.run(&["unpack", "x.glass", "way/x", "-o", "o"]); assert_ne!(o.status.code(), Some(0)); assert!(t.names("out").is_empty());
}
/// 2. A disk that keeps them apart gives both back.
#[test] fn n2_a_disk_that_tells_case_apart() {
    let t = Dir::new("apart"); let d = Disk::new(&t, "Case-sensitive APFS", "40m"); t.put("x.glass", made(&[(b"File", 0o644, T, File(b"1\n")), (b"file", 0o644, T, File(b"2\n")), (b"Dir/a", 0o644, T, File(b"3\n")), (b"dir/a", 0o644, T, File(b"4\n"))])); t.ok(&["unpack", "x.glass", "-o", "disk/o"]);
    assert_eq!(["File", "file", "Dir/a", "dir/a"].map(|n| t.get(&format!("disk/o/{n}"))), ["1\n", "2\n", "3\n", "4\n"]); t.ok(&["verify", "x.glass", "disk/o"]); let e = t.says(&["pack", "disk/o", "-o", "y.glass"], 0); assert_eq!(e, ""); assert_eq!(t.ok(&["ls", "y.glass"]).lines().count(), 4); t.says(&["unpack", "y.glass", "-o", "o"], 1); drop(d);
}
/// 3. The disk takes only UTF-8. Everything that reads the archive still reads it.
#[test] fn n3_names_that_are_no_text() {
    let t = Dir::new("latin"); t.put("x.glass", made(&[(b"a", 0o644, T, File(b"one\n")), (b"caf\xe9.txt", 0o644, T, File(b"two\n")), (b"d\xff/in", 0o644, T, File(b"three\n")), (b"z", 0o644, T, File(b"four\n"))]));
    for a in [&["unpack", "x.glass", "-o", "o"][..], &["unpack", "x.glass", "--partial", "-o", "o"]] { let e = t.says(a, 1); let s = skipped(&e); assert!(s.len() == 2 && s[0].starts_with("caf") && s[1].starts_with('d'), "{e}"); assert_eq!(t.names("o"), ["a", "z"]); clean(&t.at("o")) }
    let raw = |b: &'static [u8]| std::ffi::OsStr::from_bytes(b); let o = t.cmd(&["cat", "x.glass"]).arg(raw(b"caf\xe9.txt")).output().unwrap(); assert_eq!(o.stdout, b"two\n"); assert_eq!(t.run(&["ls", "x.glass"]).stdout, b"a\ncaf\xe9.txt\nd\xff/in\nz\n"); assert_eq!(t.run(&["grep", "t", "x.glass"]).stdout, b"caf\xe9.txt:1:two\nd\xff/in:1:three\n"); t.ok(&["verify", "x.glass"]);
    // alone: nothing to write, and no folder
    let o = t.cmd(&["unpack", "x.glass", "-o", "o"]).arg(raw(b"caf\xe9.txt")).output().unwrap(); assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr)); assert!(!t.at("o").exists());
}
/// 4. What the system puts on files by itself does not count; everything else beside the content does, and is named.
#[test] fn n4_attributes_keep_a_file() {
    let t = Dir::new("attributes"); t.put("d/plain", "1\n"); t.put("d/in/plain", "2\n"); eprintln!("on a new file: {:?}", t.tool("xattr", &["d/plain"])); assert_eq!(t.says(&["pack", "d", "--delete-originals"], 0), ""); assert!(!t.at("d").exists());
    let zero = "00".repeat(8) + "0040" + &"00".repeat(22); for (n, attr) in [("finder", "com.apple.FinderInfo"), ("tag", "com.apple.metadata:_kMDItemUserTags"), ("note", "user.note"), ("web", "com.apple.quarantine")] { t.put(&format!("e/{n}"), "x\n"); if n == "finder" { t.tool("xattr", &["-wx", attr, &zero, "e/finder"]); } else { t.tool("xattr", &["-w", attr, "0081;0;x;", &format!("e/{n}")]); } }
    t.put("e/fork", "x\n"); fs::write(t.at("e/fork/..namedfork/rsrc"), "resource").unwrap(); t.put("e/list", "x\n"); t.tool("chmod", &["+a", "everyone deny execute", "e/list"]); t.put("e/plain", "x\n");
    let e = t.says(&["pack", "e", "--delete-originals"], 1); for n in ["finder", "tag", "note", "web", "fork", "list"] { assert!(e.contains(&format!("kept {n}: it has ")), "{n}: {e}"); assert_eq!(t.get(&format!("e/{n}")), "x\n") } assert!(!t.at("e/plain").exists()); assert_eq!(fs::read(t.at("e/fork/..namedfork/rsrc")).unwrap(), b"resource"); t.ok(&["verify", "e.glass"]);
    // `compact` keeps those of an archive
    t.tool("xattr", &["-w", "user.note", "mine", "e.glass"]); t.tool("chmod", &["+a", "everyone deny execute", "e.glass"]); t.ok(&["rm", "e.glass", "plain"]); let n = sys::ino(t.at("e.glass")); t.ok(&["compact", "e.glass"]); assert_ne!(sys::ino(t.at("e.glass")), n); assert_eq!(t.tool("xattr", &["-p", "user.note", "e.glass"]).trim(), "mine"); assert!(t.tool("ls", &["-le", "e.glass"]).contains("everyone deny execute")); assert!(!t.tool("xattr", &["e.glass"]).contains("glass.compact"));
}
/// 5. A file that is locked (Finder: "Locked") cannot be deleted, renamed or replaced, not even by its owner.
#[test] fn n5_locked_files() {
    let t = Dir::new("flags"); let lock = |p: &str, on: bool| { t.tool("chflags", &[if on { "uchg" } else { "nouchg" }, p]); }; for n in ["a", "locked", "z", "in/locked", "in/b"] { t.put(&format!("d/{n}"), format!("{n}\n")) } for p in ["d/locked", "d/in/locked"] { lock(p, true) }
    let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(1), "{e}"); assert!(e.contains("locked") && e.contains("in/locked"), "{e}"); assert_eq!((t.get("d/locked"), t.get("d/in/locked")), ("locked\n".into(), "in/locked\n".into())); assert!(!t.at("d.glass-deleting").exists()); t.ok(&["verify", "d.glass"]); assert_eq!(t.ok(&["ls", "d.glass"]).lines().count(), 5); for p in ["d/locked", "d/in/locked"] { lock(p, false) }
    // an archive
    t.put("e/x", "x\n"); t.put("e/y", "y\n"); t.ok(&["pack", "e"]); t.ok(&["rm", "e.glass", "y"]); let old = fs::read(t.at("e.glass")).unwrap(); let names = t.names(""); lock("e.glass", true);
    for a in [&["pack", "e", "--force"][..], &["add", "e.glass", "d/."], &["rm", "e.glass", "x"], &["compact", "e.glass"]] { let e = t.says(a, 2); assert!(e.contains("error[io]") && e.contains("e.glass"), "{a:?} {e}"); assert!(fs::read(t.at("e.glass")).unwrap() == old && t.names("") == names, "{a:?} {:?}", t.names("")) } t.ok(&["cat", "e.glass", "x"]); lock("e.glass", false); t.ok(&["compact", "e.glass"]);
}
/// 6. A killed `pack` may leave one file; it is no archive for anybody, and the next run does its work. Ctrl-C leaves nothing.
#[test] fn n6_a_killed_pack() {
    let t = Dir::new("killed"); let how = t.slowly(); t.put("f", "f\n"); let names = t.names(""); let start = || { let c = t.cmd(&[&["pack", "d"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(1500)); c };
    let mut c = start(); assert!(!t.at("d.glass").exists()); c.kill().unwrap(); c.wait().unwrap(); let left: Vec<String> = t.names("").into_iter().filter(|n| !names.contains(n)).collect(); assert!(left.len() <= 1 && left.iter().all(|n| n.starts_with("d.glass.partial-")), "{left:?}");
    for n in &left { for a in [&["ls", n][..], &["verify", n], &["unpack", n, "-o", "o"], &["add", n, "f"]] { let o = t.run(a); assert_eq!(o.status.code(), Some(2), "{a:?} {}", text(&o.stdout)) } assert!(!t.at("o").exists()) }
    t.ok(&["pack", "f", "-o", "d.glass"]); assert_eq!(t.ok(&["ls", "d.glass"]), "f\n"); fs::remove_file(t.at("d.glass")).unwrap(); for n in &left { fs::remove_file(t.at(n)).unwrap() }
    let mut c = start(); sys::interrupt(&c); assert_eq!(c.wait().unwrap().signal(), Some(libc::SIGINT)); assert_eq!(t.names(""), names);
}
/// 7. Somebody makes a file at the very moment at which `unpack` puts its own there: whoever comes second gives way.
#[test] fn n7_never_over_a_file_that_comes_up() {
    let t = Dir::new("moment"); for i in 0..200 { t.put(&format!("d/{i}"), "archive\n") } t.ok(&["pack", "d"]); let (mut ours, mut theirs) = (0, 0);
    for round in 0..60 {
        t.put("o/mine", "m\n"); let mut c = t.cmd(&["unpack", "d.glass", "-o", "o"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); let mut made = vec![]; let mut k = round;
        while c.try_wait().unwrap().is_none() { k = (k * 7 + 3) % 200; let p = t.at(&format!("o/{k}")); if let Ok(mut f) = fs::File::options().write(true).create_new(true).open(&p) { std::io::Write::write_all(&mut f, b"theirs\n").unwrap(); made.push(k) } }
        for k in &made { assert_eq!(t.get(&format!("o/{k}")), "theirs\n", "round {round}: {k} was written over") } if c.wait().unwrap().success() { ours += 1; assert_eq!(sys::files(&t.at("o")).len(), 201) } else { theirs += 1 } assert_eq!(t.get("o/mine"), "m\n"); clean(&t.at("o"));
    }
    eprintln!("{ours} went through, {theirs} gave way");
}
/// 7. The same on a disk that knows no such step, as many USB sticks.
#[test] fn n7_a_disk_of_another_kind() {
    let t = Dir::new("fat"); let d = Disk::new(&t, "ExFAT", "40m"); t.put("d/a", "a\n"); t.put("d/in/b", "b\n"); t.ok(&["pack", "d", "-o", "disk/d.glass"]); t.ok(&["unpack", "disk/d.glass", "-o", "disk/o"]); assert_eq!((t.get("disk/o/a"), t.get("disk/o/in/b")), ("a\n".into(), "b\n".into())); assert!(t.says(&["unpack", "disk/d.glass", "-o", "disk/o"], 2).contains("error[exists]")); t.ok(&["unpack", "disk/d.glass", "a", "-o", "disk/o/new"]);
    assert!(t.says(&["pack", "d", "-o", "disk/d.glass"], 2).contains("error[exists]")); t.ok(&["add", "disk/d.glass", "d/a", "--at", "more"]); t.ok(&["rm", "disk/d.glass", "in"]); t.ok(&["compact", "disk/d.glass"]); t.ok(&["pack", "d", "-o", "disk/d.glass", "--force"]); assert!(!t.names("disk").iter().any(|n| n.contains("partial")), "{:?}", t.names("disk")); drop(d);
}
/// 8. A file like others: packed, listed, compared.
#[test] fn n8_ds_store() {
    let t = Dir::new("store"); t.put("d/.DS_Store", b"\0\0\0\x01Bud1"); t.put("d/in/.DS_Store", b"\0\0\0\x01Bud1"); t.put("d/a", "a\n"); t.ok(&["pack", "d"]); assert_eq!(t.ok(&["ls", "d.glass"]), ".DS_Store\na\nin/.DS_Store\n"); t.ok(&["unpack", "d.glass", "-o", "o"]); sys::same(&t.at("d"), &t.at("o")); t.ok(&["pack", "d", "-o", "e.glass", "--exclude", "**/.DS_Store"]); assert_eq!(t.ok(&["ls", "e.glass"]), "a\n");
}
/// 9. The codes a shell sees; a closed input is an error, an empty one is not.
#[test] fn n9_ends_as_a_shell_expects() {
    let t = Dir::new("ends"); t.put("big", noise(1, 9 << 20)); t.ok(&["pack", "big"]); let sh = |line: &str| sys::bash(line).current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")).env("G", program()).stdin(Stdio::null()).output().unwrap();
    for a in ["cat big.glass", "grep '' big.glass", "head big.glass -n 500000", "query big.glass --parse '{x}'"] { let o = sh(&format!("\"$G\" {a} | head -1; echo ${{PIPESTATUS[0]}}")); assert!(text(&o.stdout).ends_with("\n141\n") && o.stderr.is_empty(), "{a} {} {}", text(&o.stdout), text(&o.stderr)) }
    let o = sh("\"$G\" pack - -o x.glass <&-"); assert!(o.status.code() == Some(2) && text(&o.stderr).contains("cannot be read") && !t.at("x.glass").exists(), "{}", text(&o.stderr)); assert_eq!(sh("\"$G\" pack - -o x.glass < /dev/null").status.code(), Some(0)); assert_eq!(sh("\"$G\" cat big.glass >&-").status.code(), Some(0)); // as on Linux today
    let o = sh("\"$G\" ls /dev/stdin < big.glass"); assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), "big\n".into())); let o = sh("printf 'a\\nb\\n' | \"$G\" pack - --name n -o p.glass && \"$G\" cat p.glass"); assert!(text(&o.stdout).ends_with("a\nb\n"), "{}", text(&o.stderr));
}
/// 9. A disk that is full in the middle: an error, and nothing stays.
#[test] fn n9_a_full_disk() {
    let t = Dir::new("full"); let d = Disk::new(&t, "HFS+", "8m"); t.put("d/a", noise(3, 30_000_000)); t.put("d/b", "b\n"); t.ok(&["pack", "d"]); let before = t.names("disk"); for a in [&["unpack", "d.glass", "-o", "disk/o"][..], &["pack", "d", "-o", "disk/x.glass", "--backend", "store"]] { let e = t.says(a, 2); assert!(e.contains("error[io]") && e.contains("No space"), "{e}"); assert_eq!(t.names("disk"), before, "{a:?}") } t.ok(&["unpack", "d.glass", "b", "-o", "disk/o"]); drop(d);
}
/// 10. The limits hold, and the number that is told is not empty: pages of 16 KB, no /proc.
#[test] fn n10_memory() {
    let t = Dir::new("memory"); for i in 0..6 { t.put(&format!("d/{i}.log"), noise(i, 12 << 20)) } t.put("d/r.csv", (0..400_000u64).map(|i| format!("{i},{},{}\n", i * 7919 % 1003, i % 7)).collect::<String>()); let ram: f64 = t.tool("sysctl", &["-n", "hw.memsize"]).trim().parse::<f64>().unwrap() / 1048576.;
    let peak = |a: &[&str]| { let o = t.cmd(a).env("GLASS_STATS", "1").output().unwrap(); let e = text(&o.stderr); assert!(o.status.success(), "{a:?} {e}"); e.lines().rev().find_map(|l| l.strip_prefix("peak ")).unwrap().split_whitespace().next().unwrap().parse::<f64>().unwrap() / 1024. };
    for (m, most) in [(&[][..], ram / 4.), (&["--memory", "300M"], 300.), (&["--memory", "300M", "-j", "64"], 300.), (&["--memory", "1G"], 1024.)] { for a in [&["pack", "d", "--force"][..], &["verify", "d.glass"], &["cat", "d.glass", "**"], &["grep", "abc", "d.glass"], &["pack", "d", "--force", "--small"]] {
        if a.contains(&"--small") && most < 600. { continue } let mb = peak(&[a, m].concat()); assert!(mb > 1. && mb < most, "{a:?} {m:?}: {mb} MB of {most}") } }
}
/// Wherever a program came from: it can be asked while the archive is being changed by another. (Locks as on Linux: `flock`.)
#[test] fn locks_between_programs() {
    let t = Dir::new("locks"); t.put("d/a", "a\n"); t.put("b", "b\n"); t.ok(&["pack", "d"]); let f = fs::File::open(t.at("d.glass")).unwrap(); sys::lock(&f); assert!(t.says(&["add", "d.glass", "b"], 2).contains("error[busy]")); assert_eq!(t.ok(&["cat", "d.glass", "a"]), "a\n"); drop(f); t.ok(&["add", "d.glass", "b"]);
}
/// 1. Letters with rules of their own: whatever the disk takes for one, nothing is lost without a word. What it keeps apart comes back twice, else the second is named.
#[test] fn n1_letters_with_rules_of_their_own() {
    let t = Dir::new("letters"); for (i, (a, b)) in [("k", "\u{212a}"), ("s", "\u{17f}"), ("ss", "\u{df}"), ("fi", "\u{fb01}"), ("\u{3c3}", "\u{3c2}"), ("i", "\u{131}"), ("i", "\u{130}"), ("\u{8c48}", "\u{f900}"), (";", "\u{37e}"), ("a\u{200d}", "a"), ("\u{1e9e}", "\u{df}"), ("\u{390}", "\u{3b9}\u{308}\u{301}")].iter().enumerate() { for (a, b) in [(a, b), (b, a)] {
        t.put("x.glass", made(&[(format!("{a}/in").as_bytes(), 0o644, T, File(b"1\n")), (b"z/x", 0o644, T, File(b"2\n")), (format!("z/{a}").as_bytes(), 0o644, T, File(b"first\n")), (format!("z/{b}").as_bytes(), 0o644, T, File(b"second\n"))])); let o = t.run(&["unpack", "x.glass", "-o", "o"]); let e = text(&o.stderr); let s = skipped(&e);
        assert_eq!(fs::read_to_string(t.at(&format!("o/z/{a}"))).unwrap(), "first\n", "{i}"); let n = sys::files(&t.at("o")).len(); assert!(s.is_empty() && n == 4 && o.status.code() == Some(0) || s.len() == 1 && s[0].starts_with(&format!("z/{b}: ")) && n == 3 && o.status.code() == Some(1), "{i} {a} {b}: {n} {e}"); eprintln!("{a:?} {b:?}: {}", if n == 4 { "two files" } else { "one" }); clean(&t.at("o"));
    } }
    // nothing of the trial stays
    assert!(!t.names("").iter().any(|n| n.starts_with(".glass")), "{:?}", t.names(""));
}
/// 2. Folders that are one here, with entries of their own and folders in them; into a new folder, an empty one, and one that has something. Their permissions and times are those of the first.
#[test] fn n2_folders_that_meet() {
    let t = Dir::new("folders"); let far = (1_600_000_000, 0); t.put("x.glass", made(&[(b"Dir", 0o750, T, Folder), (b"Dir/a", 0o644, T, File(b"1\n")), (b"Dir/sub", 0o700, T, Folder), (b"Dir/sub/c", 0o644, T, File(b"2\n")), (b"dir", 0o500, far, Folder), (b"dir/b", 0o644, T, File(b"3\n")), (b"dir/sub", 0o500, far, Folder), (b"dir/sub/d", 0o644, T, File(b"4\n")), (b"dir/Sub/e", 0o644, T, File(b"5\n")), (b"dir/own/f", 0o644, T, File(b"6\n"))]));
    for o in ["new", "empty", "there", "same"] {
        match o { "empty" => fs::create_dir(t.at(o)).unwrap(), "there" => t.put("there/mine", "mine\n"), "same" => t.put("same/dIR/mine", "mine\n"), _ => {} }
        let e = t.says(&["unpack", "x.glass", "-o", o], 0); assert!(skipped(&e).is_empty() && e.contains("Dir and dir"), "{o} {e}"); for (n, c) in [("Dir/a", "1\n"), ("Dir/b", "3\n"), ("Dir/sub/c", "2\n"), ("Dir/sub/d", "4\n"), ("Dir/sub/e", "5\n"), ("Dir/own/f", "6\n")] { assert_eq!(t.get(&format!("{o}/{n}")), c, "{o}") }
        assert_eq!(t.names(o).len(), if o == "there" { 2 } else { 1 }); if o != "same" { use sys::Meta; let m = fs::metadata(t.at(&format!("{o}/Dir"))).unwrap(); assert_eq!((m.mode() & 0o777, m.mtime()), (0o750, T.0), "{o}") } assert!(!fs::read_dir(t.at(o)).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with('.')));
    }
    assert!(t.says(&["unpack", "x.glass", "-o", "there"], 2).contains("error[exists]")); assert_eq!(t.get("there/mine"), "mine\n"); t.says(&["unpack", "x.glass", "dir/b", "Dir/a", "-o", "two"], 0); assert_eq!(sys::files(&t.at("two")).len(), 2);
}
/// Times that no disk here can hold become the nearest that it can; those that it can hold come back. Never an error.
#[test] fn times_far_away() {
    use sys::Meta; let t = Dir::new("times"); let d = Disk::new(&t, "HFS+", "8m"); for (s, n) in [(0, 0), (-1, 999_999_999), (-2_000_000_000, 1), (4_000_000_000, 5), (-9_000_000_000, 0), (9_000_000_000, 0), (-20_000_000_000, 0), (253_402_300_799, 0), (i64::MIN, 0), (i64::MAX, 999_999_999)] {
        t.put("x.glass", made(&[(b"d", 0o755, (s, n), Folder), (b"d/f", 0o644, (s, n), File(b"x\n")), (b"d/l", 0o777, (s, n), Link(b"f"))]));
        for o in ["o", "disk/o"] { t.ok(&["unpack", "x.glass", "-o", o]); for f in ["d", "d/f", "d/l"] {
            let m = fs::symlink_metadata(t.at(o).join(f)).unwrap(); eprintln!("{o}/{f}: {s}.{n:09} is {}.{:09}", m.mtime(), m.mtime_nsec()); let (from, to) = if o == "o" { (-9_223_372_036, 9_223_372_035) } else { (-2_082_844_800, 2_212_122_495) }; if (from..=to).contains(&s) { assert_eq!(m.mtime(), s, "{o}/{f}"); if o == "o" { assert_eq!(m.mtime_nsec(), n as i64) } } else { assert_eq!(m.mtime().signum(), s.signum(), "{o}/{f}: {s} is {}", m.mtime()) }
        } clean(&t.at(o)) }
    } drop(d);
}
/// 6. `kill` and a window that is closed are as Ctrl-C; what `nohup` protects goes on.
#[test] fn n6_other_ways_to_end() {
    let t = Dir::new("signals"); let how = t.slowly(); let names = t.names(""); for s in [libc::SIGTERM, libc::SIGHUP] { let mut c = t.cmd(&[&["pack", "d"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(1500)); unsafe { libc::kill(c.id() as i32, s) }; assert_eq!(c.wait().unwrap().signal(), Some(s)); assert_eq!(t.names(""), names) }
    let mut c = t.cmd(&[&["pack", "d"], &how[..]].concat()); unsafe { c.pre_exec(|| { libc::signal(libc::SIGHUP, libc::SIG_IGN); Ok(()) }) }; let mut c = c.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(1500)); unsafe { libc::kill(c.id() as i32, libc::SIGHUP) }; std::thread::sleep(Duration::from_millis(300)); assert!(c.try_wait().unwrap().is_none()); assert!(c.wait().unwrap().success()); t.ok(&["verify", "d.glass", "d"]);
}
/// 3. APFS also refuses characters that its edition of Unicode does not have. Nothing else may be lost for that, and the reason is not "not UTF-8".
#[test] fn n1_letters_that_the_disk_does_not_know() {
    let t = Dir::new("unknown"); t.put("x.glass", made(&[(b"a", 0o644, T, File(b"1\n")), ("n\u{378}".as_bytes(), 0o644, T, File(b"2\n")), ("d\u{fdd0}/x".as_bytes(), 0o644, T, File(b"3\n")), (b"l", 0o777, T, Link(b"caf\xe9"))])); let e = t.says(&["unpack", "x.glass", "-o", "o"], 1); let s = skipped(&e); assert!(s.len() == 2 && s.iter().all(|l| l.contains("does not know one of its letters")), "{e}"); assert_eq!(t.names("o"), ["a", "l"]);
    assert_eq!(fs::read_link(t.at("o/l")).unwrap().as_os_str().as_bytes(), b"caf\xe9"); assert_eq!(t.ok(&["cat", "x.glass", "n\u{378}"]), "2\n"); t.ok(&["verify", "x.glass"]);
}
/// 1 to 3 on disks with rules of their own: every name is either there with its content, or named with a reason; none is lost, and none is there under a name that does not open it.
fn names_on(kind: &str, t: &Dir) {
    let d = Disk::new(t, kind, "40m"); let names = ["a:b", "q?", "s*", "p|", "l<g>", "q\"q", "b\\s", "dot.", "space ", "CON", "con.txt", "line\nbreak", "e\u{301}", "\u{e9}", "File", "file", "\u{c4}/x", "\u{e4}/y", "\u{4e2d}\u{6587}", "\u{1f438}", "good"];
    let text_of: Vec<String> = (0..names.len()).map(|i| format!("{i}\n")).collect(); let list: Vec<(&[u8], u32, (i64, u32), forge::What)> = names.iter().zip(&text_of).map(|(n, c)| (n.as_bytes(), 0o644, T, File(c.as_bytes()))).collect(); t.put("x.glass", made(&list));
    for (o, there) in [("disk/new", false), ("disk/there", true)] {
        if there { t.put("disk/there/mine", "mine\n") } let r = t.run(&["unpack", "x.glass", "-o", o]); let e = text(&r.stderr); let mut left = 0;
        for (n, c) in names.iter().zip(&text_of) {
            let said = e.contains(&format!("not unpacked: {}: ", n.replace('\n', "\\n"))) || e.contains(&format!("not unpacked: {n}: ")); let is = fs::read_to_string(t.at(o).join(n)).ok(); if said { left += 1; assert_ne!(is.as_ref(), Some(c), "{kind} {n:?}") } else { assert_eq!(is.as_ref(), Some(c), "{kind} {n:?}: {e}") }
        }
        assert_eq!(r.status.code(), Some((left > 0) as i32), "{kind} {e}"); let files: Vec<String> = sys::files(&t.at(o)).into_iter().filter(|f| !f.contains("._")).collect(); assert_eq!(files.len(), names.len() - left + there as usize, "{kind} {files:?} {e}"); eprintln!("{kind}: {left} left out: {e}"); assert_eq!(t.get(&format!("{o}/good")), format!("{}\n", names.len() - 1));
    } assert!(!t.names("disk").iter().any(|n| n.starts_with(".glass")), "{:?}", t.names("disk")); drop(d);
}
#[test] fn n3_names_on_exfat() { names_on("ExFAT", &Dir::new("names-exfat")) }
#[test] fn n3_names_on_fat() { names_on("MS-DOS FAT32", &Dir::new("names-fat")) }
#[test] fn n1_names_on_hfs() { names_on("HFS+", &Dir::new("names-hfs")) }
/// 7. FAT gives an empty file a number that is not its own for long: glasspack must still know its own archive in the folder that it packs, and leave out no file of the user, empty ones above all.
fn an_archive_in_its_own_folder(kind: &str, t: &Dir) {
    let d = Disk::new(t, kind, "40m"); for i in 0..60 { t.put(&format!("disk/d/empty{i:02}"), ""); t.put(&format!("disk/d/in/f{i:02}"), format!("{i}\n")) } let all = |a: &str| { let v: Vec<String> = t.ok(&["ls", a]).lines().filter(|l| !l.contains("._")).map(str::to_string).collect(); assert_eq!(v.iter().filter(|n| n.starts_with("empty")).count(), 60, "{kind} {v:?}"); assert_eq!(v.iter().filter(|n| n.starts_with("in/f")).count(), 60, "{kind} {v:?}"); assert!(!v.iter().any(|n| n.contains("partial") || n.contains("glass")), "{kind} {v:?}"); assert_eq!(v.len(), 120, "{kind} {v:?}") };
    t.ok(&["pack", "disk/d", "-o", "disk/d/own.glass"]); all("disk/d/own.glass"); t.ok(&["pack", "disk/d", "-o", "disk/d/own.glass", "--force"]); all("disk/d/own.glass"); t.ok(&["verify", "disk/d/own.glass", "disk/d"]);
    t.put("disk/d/in/new", ""); t.ok(&["add", "disk/d/own.glass", "disk/d/."]); assert!(t.ok(&["ls", "disk/d/own.glass"]).contains("in/new\n")); t.ok(&["rm", "disk/d/own.glass", "in/new"]); fs::remove_file(t.at("disk/d/in/new")).unwrap(); t.ok(&["compact", "disk/d/own.glass"]); all("disk/d/own.glass");
    t.ok(&["pack", "disk/d", "-o", "disk/e.glass", "--exclude", "*.glass"]); let r = t.run(&["pack", "disk/d", "-o", "disk/f.glass", "--exclude", "*.glass", "--delete-originals"]); let e = text(&r.stderr); all("disk/f.glass"); for i in 0..60 { let there = t.at(&format!("disk/d/empty{i:02}")).exists(); assert!(!there || e.contains(&format!("kept empty{i:02}")) || e.contains("kept"), "{kind} {i} {e}") } t.ok(&["verify", "disk/f.glass"]); eprintln!("{kind}: {:?} {e:.600}", r.status.code()); drop(d);
}
#[test] fn n7_own_archive_on_exfat() { an_archive_in_its_own_folder("ExFAT", &Dir::new("own-exfat")) }
#[test] fn n7_own_archive_on_fat() { an_archive_in_its_own_folder("MS-DOS FAT32", &Dir::new("own-fat")) }
/// 1. and 7. ExFAT keeps `é` as one letter if it came so, as from Windows, and lists it as two; to delete it by the listed name fails there, and on FAT to rename it. Nothing may be left of what glasspack makes, `--delete-originals` deletes, and an archive with such a name is replaced and not doubled.
fn accents_on(kind: &str, t: &Dir) {
    let d = Disk::new(t, kind, "40m"); let own = |at: &str| -> Vec<String> { t.names(at).into_iter().filter(|n| !n.starts_with("._") && n != ".fseventsd" && n != ".Trashes" && n != ".Spotlight-V100").collect() }; let (one, two) = ("\u{e9}", "e\u{301}");
    for (n, c) in [("\u{e9}t\u{e9}", "1\n"), ("\u{c4}/\u{e9}", "2\n"), ("\u{c4}/\u{ac00}/\u{f1}", "3\n"), ("plain", "4\n")] { t.put(&format!("disk/d/{n}"), c) }
    // the archive: replaced, added to and compacted under either form of its name
    for (n, a) in [(0, format!("disk/a{one}.glass")), (1, format!("disk/a{two}.glass")), (2, format!("disk/a{one}.glass"))] { let mut c = vec!["pack", "disk/d", "-o", &a]; if n > 0 { c.push("--force") } t.ok(&c); t.ok(&["verify", &a, "disk/d"]); t.put("more", "5\n"); t.ok(&["add", &a, "more"]); t.ok(&["rm", &a, "more"]); t.ok(&["compact", &a]); t.ok(&["verify", &a, "disk/d"]); assert_eq!(own("disk").iter().filter(|n| *n != "d").count(), 1, "{kind} {n} {:?}", own("disk")) }
    // the originals
    let r = t.run(&["pack", "disk/d", "-o", "disk/x.glass", "--delete-originals"]); let e = text(&r.stderr); eprintln!("{kind}: {:?} {e}", r.status.code()); assert!(!e.contains("No such file"), "{kind} {e}"); assert_eq!(r.status.code(), Some(0), "{kind} {e}"); assert!(!t.at("disk/d").exists(), "{kind} {:?}", own("disk/d")); t.ok(&["unpack", "disk/x.glass", "-o", "disk/d"]); t.ok(&["verify", "disk/x.glass", "disk/d"]);
    // a disk that gets full
    t.put("full/\u{c4}/\u{e9}", "1\n"); t.put("full/\u{e9}", "1\n"); t.put("full/\u{e9}z", vec![b'z'; 60_000_000]); t.ok(&["pack", "full"]); let was = own("disk"); for o in ["disk/new", "disk/there"] { if o == "disk/there" { t.put("disk/there/mine", "mine\n") } let r = t.run(&["unpack", "full.glass", "-o", o]); let e = text(&r.stderr); assert!(!r.status.success(), "{kind}"); eprintln!("{kind}: {e}"); if o == "disk/there" { assert_eq!(own(o), ["mine"], "{kind} {e}"); fs::remove_dir_all(t.at(o)).unwrap() } assert_eq!(own("disk"), was, "{kind} {e}") } drop(d);
}
#[test] fn n7_accents_on_exfat() { accents_on("ExFAT", &Dir::new("accents-exfat")) }
/// 1. ExFAT under macOS: `ς` and `σ` are one folder on the disk and two in the memory of the system, so a file made by way of the one is listed by the other and cannot be opened. `--delete-originals` may not delete what it could not read, and has to name it: when the disk is put in again, every file is there or in the archive.
#[test] fn n8_a_file_that_macos_hides() {
    let t = Dir::new("hidden"); let disk = Disk::new(&t, "ExFAT", "60m"); let (a, b) = ("disk/\u{3c2}", "disk/\u{3c3}"); fs::create_dir(t.at(a)).unwrap(); fs::write(t.at(a).join("one"), "1\n").unwrap(); fs::write(t.at(b).join("two"), "2\n").unwrap();
    let hidden = fs::symlink_metadata(t.at(a).join("two")).is_err(); let o = t.run(&["pack", a, "-o", "x.glass", "--delete-originals"]); let said = text(&o.stderr); println!("hidden {hidden}: ={:?} {said}", o.status.code()); if hidden { assert_eq!(o.status.code(), Some(1), "{said}"); assert!(said.contains("two"), "{said}") }
    disk.again(&t); let names = t.ok(&["ls", "x.glass"]); for (n, c) in [("one", "1\n"), ("two", "2\n")] { let there = fs::read_to_string(t.at(a).join(n)).is_ok_and(|s| s == c); let packed = names.lines().any(|l| l.ends_with(n)) && t.ok(&["cat", "x.glass", n]) == c; assert!(there || packed, "{n} is lost: {names} {said}") }
}
#[test] fn n7_accents_on_fat() { accents_on("MS-DOS FAT32", &Dir::new("accents-fat")) }

// ---- From the hostile review of the port

/// `X.GLASS` typed for `x.glass`: it is the archive itself, and no hard link.
#[test] fn review_the_archive_typed_in_other_letters() {
    let t = Dir::new("r-itself"); t.put("a.log", "a\n"); t.ok(&["pack", ".", "-o", "x.glass", "--exclude", "home"]); t.put("b.log", "b\n"); let o = t.run(&["add", "X.GLASS", ".", "--exclude", "home"]); let e = text(&o.stderr); assert_eq!((o.status.code(), e.contains("hard link")), (Some(0), false), "{e}"); assert_eq!(t.ok(&["ls", "x.glass"]), "a.log\nb.log\n");
}
/// A file typed in other letters than the disk has goes in under the name that it has.
#[test] fn review_a_file_typed_in_other_letters() {
    let t = Dir::new("r-typed"); t.put("d/app.log", "a\n"); t.ok(&["pack", "d/APP.LOG", "-o", "y.glass"]); assert_eq!(t.ok(&["ls", "y.glass"]), "app.log\n");
}
/// A new version of a file, typed in other letters, takes the place of the old one; or its original stays. Never is the new one deleted, and `unpack` brings back the old one.
#[test] fn review_a_new_version_typed_in_other_letters() {
    let t = Dir::new("r-version"); t.put("d/app.log", "old\n"); t.ok(&["pack", "d"]); t.put("d/app.log", "new and longer\n"); let o = t.run(&["add", "d.glass", "d/App.log", "--force", "--delete-originals"]); let deleted = !t.at("d/app.log").exists(); let e = text(&t.run(&["unpack", "d.glass", "-o", "o"]).stderr);
    assert!(!deleted || t.get("o/app.log") == "new and longer\n", "add ={:?} deleted the new version, and unpack brings back {:?}: {e}", o.status.code(), t.get("o/app.log"));
}
/// `--at` with a folder in other letters: a file that `unpack` would leave out here, for another one has its place, is not deleted.
#[test] fn review_a_folder_typed_in_other_letters() {
    let t = Dir::new("r-at"); t.put("logs/new.log", "one\n"); t.ok(&["pack", "logs", "-o", "x.glass"]); t.ok(&["pack", "logs/new.log", "logs", "-o", "y.glass"]); t.put("b/new.log", "two\n"); let o = t.run(&["add", "y.glass", "b/new.log", "--at", "LOGS", "--delete-originals"]); let deleted = !t.at("b/new.log").exists(); let e = text(&t.run(&["unpack", "y.glass", "-o", "o"]).stderr); assert!(!deleted || skipped(&e).is_empty(), "add ={:?} deleted it, and unpack: {e}", o.status.code());
}
/// The same file by two ways, once in other letters: what `--exclude` leaves out by one of them stays, as it does where every file has only one name.
#[test] fn review_exclude_in_other_letters() {
    let t = Dir::new("r-exclude"); t.put("d/a.log", "a\n"); t.put("d/b.log", "b\n"); let o = t.run(&["pack", "d", "D/A.LOG", "-o", "x.glass", "--exclude", "d/a.log", "--delete-originals"]); assert!(t.at("d/a.log").exists(), "={:?} {}", o.status.code(), text(&o.stderr));
}
/// Two files that go in under names that are one here: what `unpack` cannot bring back is not deleted.
#[test] fn review_two_files_that_become_one() {
    let t = Dir::new("r-two"); for (i, (a, b)) in [("a/x.log", "b/X.LOG"), ("a/caf\u{e9}", "b/cafe\u{301}")].iter().enumerate() { t.put(a, "one\n"); t.put(b, "two\n"); let x = format!("x{i}.glass"); let o = t.run(&["pack", a, b, "-o", &x, "--delete-originals"]);
        if !t.at(a).exists() && !t.at(b).exists() { let out = format!("o{i}"); let e = t.run(&["unpack", &x, "-o", &out]); assert_eq!(e.status.code(), Some(0), "both originals were deleted (={:?}), and unpack: {}", o.status.code(), text(&e.stderr)); assert_eq!(sys::files(&t.at(&out)).len(), 2) } }
}
/// Names longer than this disk takes (Windows and HFS+ count letters, and there 255 of three bytes are fine), and paths longer than the system takes: left out and named, the rest is there.
#[test] fn review_names_too_long() {
    let t = Dir::new("r-long"); let wide = "\u{65e5}".repeat(100); let mixed = format!("{}x.txt", "\u{e9}".repeat(200)); let deep = vec!["d".repeat(200); 7].join("/"); let mut bad = vec![];
    for n in [wide, mixed, "n".repeat(256), format!("{deep}/x")] { t.put("x.glass", made(&[(b"a", 0o644, T, File(b"one\n")), (n.as_bytes(), 0o644, T, File(b"long\n")), (b"z", 0o644, T, File(b"last\n"))])); for o in ["new", "there"] { t.put("there/mine", "mine\n");
        let r = t.run(&["unpack", "x.glass", "-o", o]); let e = text(&r.stderr); let short: String = n.chars().take(9).collect(); let come = fs::read(t.at(o).join(&n)).is_ok(); eprintln!("{short} {o}: {:?} {come}", r.status.code());
        if !(t.at(o).join("a").exists() && t.at(o).join("z").exists() && (come && r.status.code() == Some(0) || r.status.code() == Some(1) && skipped(&e).len() == 1)) { bad.push(format!("{short}... {o}: ={:?} {}", r.status.code(), e.chars().take(300).collect::<String>())) } clean(&t.at(o)); } } assert!(bad.is_empty(), "{bad:#?}");
}
/// A path that this system takes for something inside a file: its second part.
#[test] fn review_the_second_part_of_a_file() {
    let t = Dir::new("r-fork"); for n in ["a/..namedfork/rsrc", "..namedfork/rsrc", "z/..namedfork/data"] { t.put("x.glass", made(&[(b"a", 0o644, T, File(b"one\n")), (n.as_bytes(), 0o644, T, File(b"fork\n")), (b"zz", 0o644, T, File(b"last\n"))])); let o = t.run(&["unpack", "x.glass", "-o", "o"]); let e = text(&o.stderr); eprintln!("{n}: {:?} {e}", o.status.code());
        assert!(o.status.code() == Some(1) && skipped(&e).len() == 1 || o.status.code() == Some(0) && t.names("o").len() == 3, "{n}: {e}"); assert_eq!((t.get("o/a"), t.get("o/zz")), ("one\n".into(), "last\n".into())); clean(&t.at("o")) }
}
/// Paths typed in other letters than the disk has, on APFS and on ExFAT: files go in under their own names, `--exclude` means what the disk means, and an archive is known.
#[test] fn n1_typed_in_other_letters() {
    let t = Dir::new("typed-letters"); let _disk = Disk::new(&t, "ExFAT", "60m"); let last = |s: &str| s.trim_end().rsplit('\n').next().unwrap().to_string();
    assert_eq!(fs::canonicalize({ t.put("d/a.log", "a\n"); t.at("D/A.LOG") }).unwrap().strip_prefix(fs::canonicalize(&t.0).unwrap()).unwrap(), Path::new("d/a.log")); // `twins` and others count on it
    for (k, top) in ["", "disk/"].iter().enumerate() {
        let at = |n: &str| format!("{top}{n}"); let x = |n: &str| format!("x{k}-{n}.glass"); for (n, s) in [("d/a.log", "a\n"), ("d/b.log", "b\n"), ("e/c.log", "c\n"), ("e/cafe\u{301}", "d\n"), ("e/empty", "")] { t.put(&at(n), s) }
        for (typed, is) in [("D/A.log", "a.log"), ("e/CAFE\u{301}", "cafe\u{301}"), ("e/caf\u{e9}", "cafe\u{301}"), ("E/Empty", "empty"), ("d/a.log", "a.log")] { let a = x("one"); t.ok(&["pack", &at(typed), "-o", &a, "--force"]); assert_eq!(last(&t.ok(&["ls", &a])), is, "{top}{typed}") }
        t.ok(&["pack", &at("D/"), &at("e"), "-o", &x("two"), "--exclude", "D/A.LOG"]); assert_eq!(t.ok(&["ls", &x("two")]), "d/b.log\ne/c.log\ne/cafe\u{301}\ne/empty\n"); t.ok(&["pack", &at("d"), "-o", &x("three"), "--exclude", "A.LOG"]); assert_eq!(t.ok(&["ls", &x("three")]), "b.log\n");
        t.ok(&["pack", &at("e"), &at("d"), "-o", &x("four"), "--exclude", "d/A.LOG", "--delete-originals"]); assert!(t.at(&at("d/a.log")).exists() && !t.at(&at("d/b.log")).exists() && !t.at(&at("e")).exists());
        t.ok(&["pack", &at("d"), "-o", &at("d.glass")]); let e = t.says(&["add", &at("D.GLASS"), &at("D")], 2); assert!(e.contains("has the name of the archive"), "{e}");
    }
    fs::hard_link(t.at("d/a.log"), t.at("d/other.log")).unwrap(); t.ok(&["pack", "d/A.LOG", "-o", "h.glass"]); assert_eq!(t.ok(&["ls", "h.glass"]), "a.log\n"); t.ok(&["pack", "d/OTHER.LOG", "-o", "h.glass", "--force"]); assert_eq!(t.ok(&["ls", "h.glass"]), "other.log\n");
}
/// Letters beyond ASCII that this disk takes for those of `.glass-partial`: nothing goes into the working folder and is deleted with it.
#[test] fn n1_the_working_folder_in_odd_letters() {
    let t = Dir::new("odd"); for n in [".gla\u{17f}\u{17f}-partial", ".gla\u{df}-partial", ".GLA\u{1e9e}-partial", ".glas\u{17f}-PARTIAL"] { let one = fs::create_dir(t.at("try/.glass-partial")).or_else(|_| fs::create_dir_all(t.at("try/.glass-partial"))).is_ok() && t.at("try").join(n).exists(); println!("{n}: the same here: {one}");
        t.put("x.glass", made(&[(format!("{n}/files/x").as_bytes(), 0o644, T, File(b"theirs\n")), (b"good", 0o644, T, File(b"good\n"))])); t.put("there/mine", "mine\n"); t.ok(&["unpack", "x.glass", "-o", "there"]); assert_eq!((t.get(&format!("there/{n}/files/x")), t.get("there/good")), ("theirs\n".into(), "good\n".into())); assert_eq!(sys::files(&t.at("there")).len(), 3); clean(&t.at("there")); }
}
/// What `unpack` would leave out here is kept by `--delete-originals`, and named; the rest goes.
#[test] fn n1_originals_that_do_not_come_back() {
    let t = Dir::new("stay"); let _disk = Disk::new(&t, "MS-DOS FAT32", "60m"); for top in ["", "disk/"] { let at = |n: &str| format!("{top}{n}"); for (n, s) in [("a/x.log", "one\n"), ("b/X.LOG", "two\n"), ("b/y.log", "y\n")] { t.put(&at(n), s) } let x = at("x.glass");
        let e = t.says(&["pack", &at("a/x.log"), &at("b/X.LOG"), &at("b/y.log"), "-o", &x, "--delete-originals"], 1); assert!(e.contains("kept x.log: here unpack would leave it out: on this disk x.log is the same name as X.LOG, which comes first in the archive"), "{e}"); assert_eq!((t.at(&at("a/x.log")).exists(), t.at(&at("b/X.LOG")).exists(), t.at(&at("b/y.log")).exists()), (true, false, false)); assert_eq!(t.ok(&["cat", &x, "x.log"]), "one\n"); }
}
/// Several programs change one archive at once, and one makes it small again and again: what was said to be done is there. On APFS, and on disks without locks or numbers of their own.
#[test] fn review_many_at_once() {
    let t = Dir::new("r-many"); let mut disks = vec![]; fs::create_dir(t.at("own")).unwrap(); let mut tops = vec!["own".to_string()]; for (i, k) in ["ExFAT", "MS-DOS FAT32"].iter().enumerate() { let u = Dir::new(&format!("r-many-{i}")); disks.push((Disk::new(&u, k, "60m"), u)) } for (_, u) in &disks { tops.push(u.at("disk").to_str().unwrap().into()) }
    for top in &tops {
        let at = |n: &str| format!("{top}/{n}"); let a = at("d.glass"); fs::write(t.at(&at("first")), noise(9, 100_000)).unwrap(); t.ok(&["pack", &at("first"), "-o", &a]); let stop = AtomicBool::new(false); let done = std::sync::Mutex::new(vec![]); use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        std::thread::scope(|s| { for _ in 0..2 { s.spawn(|| while !stop.load(Relaxed) { let o = t.run(&["compact", &a]); assert!(matches!(o.status.code(), Some(0 | 2)), "{}", text(&o.stderr)) }); }
            let v: Vec<_> = (0..3).map(|w| { let (done, at, a, t) = (&done, &at, &a, &t); s.spawn(move || for i in 0..12 { let n = format!("{w}-{i}"); fs::write(t.at(&at(&n)), noise(100 * w + i, 20_000)).unwrap(); for _ in 0..40 { if t.run(&["add", a, &at(&n)]).status.success() { done.lock().unwrap().push(n); break } } }) }).collect(); let r: Vec<_> = v.into_iter().map(|v| v.join()).collect(); stop.store(true, Relaxed); for r in r { r.unwrap() } });
        let done = done.into_inner().unwrap(); eprintln!("{top}: {} added", done.len()); t.ok(&["verify", &a]); let ls = t.ok(&["ls", &a]); for n in &done { assert!(ls.lines().any(|l| l == n), "{top}: add said that {n} is in the archive, and it is not") } assert!(done.len() > 10, "{top}: {}", done.len());
    }
}
/// The last file cannot be put in its place: all is taken back, and files in two folders that this disk calls the same are not taken for those of somebody else. No test noticed when they were.
#[test] fn review_all_is_taken_back() {
    let t = Dir::new("r-undo"); t.put("x.glass", made(&[(b"LOGS/x", 0o644, T, File(b"1\n")), (b"logs/y", 0o644, T, File(b"2\n")), (b"z/f", 0o644, T, File(b"3\n"))])); fs::create_dir_all(t.at("there/z")).unwrap(); let z = t.at("there/z"); fs::set_permissions(&z, std::os::unix::fs::PermissionsExt::from_mode(0o555)).unwrap();
    let o = t.run(&["unpack", "x.glass", "-o", "there"]); let e = text(&o.stderr); fs::set_permissions(&z, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap(); let left: Vec<_> = fs::read_dir(t.at("there")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); assert!(o.status.code() == Some(2) && !e.contains("meanwhile") && left == ["z"], "={:?} {left:?} {e}", o.status.code());
}
/// A locked file (`chflags uchg`, or "Locked" in Finder) comes back without its lock: with `--delete-originals` it stays, and why is said. No test noticed when that was not looked at.
#[test] fn review_a_locked_file_stays() {
    let t = Dir::new("r-locked"); t.put("d/f", "f\n"); t.put("d/held", "h\n"); t.tool("chflags", &["uchg", "d/held"]); let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); let there = t.at("d/held").exists(); if there { t.tool("chflags", &["nouchg", "d/held"]); } println!("{e}");
    assert!(there && !t.at("d/f").exists(), "={:?} {e}", o.status.code()); assert!(e.contains("held") && e.contains("locked"), "{e}");
}
/// 6. A stick that was taken out and put in again: each file still has its own time, however it got its place: with its folder, by itself, or alone. On FAT32 a file gets the time of the renaming, and sometimes that is seen only then.
#[test] fn n6_times_when_the_stick_was_out() {
    use sys::Meta; let mut bad = vec![]; for kind in ["MS-DOS FAT32", "ExFAT", "HFS+"] { let t = Dir::new(&format!("times-{}", &kind[..2])); let disk = Disk::new(&t, kind, "60m"); let large = noise(7, 3 << 20); let f = |n: &'static str, mode, s: i64, c: &str| (n, mode, s, c.to_string());
        let list = [f("small", 0o644, 1_700_000_000, "x\n"), f("closed", 0o444, 1_650_000_000, "y\n"), f("empty", 0o644, 1_600_000_000, ""), f("large", 0o644, 1_500_000_000, &large), f("d/in", 0o644, 1_400_000_000, "z\n")]; let v: Vec<(&[u8], u32, (i64, u32), forge::What)> = list.iter().map(|(n, m, s, c)| (n.as_bytes(), *m, (*s, 0), File(c.as_bytes()))).collect();
        t.put("x.glass", made(&v)); t.put("large.glass", made(&v[3..4])); t.put("small.glass", made(&v[..1])); t.put("disk/there/mine", "mine\n"); for a in [&["unpack", "x.glass", "-o", "disk/new"][..], &["unpack", "x.glass", "-o", "disk/there"]] { t.ok(a); } for a in ["../small.glass", "../large.glass"] { assert!(t.cmd(&["unpack", a]).current_dir(t.at("disk")).status().unwrap().success()) }
        for when in ["at once", "put in again"] { if when != "at once" { disk.again(&t) } for (top, n, s) in list.iter().flat_map(|x| [("disk/new", x.0, x.2), ("disk/there", x.0, x.2)]).chain([("disk", "small", 1_700_000_000), ("disk", "large", 1_500_000_000)]) { let is = fs::metadata(t.at(top).join(n)).unwrap().mtime(); if (is - s).abs() > 2 { bad.push(format!("{kind}, {when}: {top}/{n} is {} s later", is - s)) } } } }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// `pack --verify` and `--delete-originals` promise to read the new archive back from the disk. The system counts for each program what was read from the disks for it: what comes from the memory of the system does not count.
#[test] fn the_new_archive_is_read_from_the_disk() {
    const MB: u64 = 1 << 20; let t = Dir::new("from-disk"); let mut x = 9u64; let noise: Vec<u8> = (0..256 * MB / 8).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect();
    // it is looked at when it has ended, and before it is gone
    let read = |a: &[&str]| unsafe {
        let mut c = t.cmd(a).spawn().unwrap(); let (mut s, mut r): (libc::siginfo_t, libc::rusage_info_v2) = (std::mem::zeroed(), std::mem::zeroed()); assert_eq!(libc::waitid(libc::P_PID, c.id(), &mut s, libc::WEXITED | libc::WNOWAIT), 0);
        assert_eq!(libc::proc_pid_rusage(c.id() as i32, libc::RUSAGE_INFO_V2, (&raw mut r).cast()), 0, "{}", std::io::Error::last_os_error()); assert!(c.wait().unwrap().success(), "{a:?}"); r.ri_diskio_bytesread / MB
    };
    // the source holds the noise twice, and the archive has it once: reading the archive costs 256 MB, and reading the source instead would cost 512. The source is read just before each run, so that it comes from the memory: once it did not, and a plain `pack` had 189 MB.
    // It is no measurement if the plain one read much all the same, or one of the others clearly more than the archive: then all again, and after five times it is red. One that read less than the archive is not measured again: that is the fault
    use std::io::{Read, Write}; let mut all = vec![];
    for _ in 0..5 {
        fs::create_dir_all(t.at("d")).unwrap(); { let mut f = fs::File::create(t.at("d/a.bin")).unwrap(); for _ in 0..2 { f.write_all(&noise).unwrap() } }
        let run = |a: &[&str], made: &str| { for n in ["p.glass", "v.glass", "d.glass"] { let _ = fs::remove_file(t.at(n)); } { let mut f = fs::File::open(t.at("d/a.bin")).unwrap(); let mut b = vec![0; 1 << 20]; while f.read(&mut b).unwrap() > 0 {} } let n = read(a); let len = fs::metadata(t.at(made)).unwrap().len() / MB; assert!((256..320).contains(&len), "the archive has {len} MB"); n };
        let (plain, verified, deleted) = (run(&["pack", "d", "-o", "p.glass"], "p.glass"), run(&["pack", "d", "-o", "v.glass", "--verify"], "v.glass"), run(&["pack", "d", "--delete-originals"], "d.glass")); all.push(format!("MB read from the disk: pack {plain}, with --verify {verified}, with --delete-originals {deleted}")); let said = all.join("\n"); println!("{}", all.last().unwrap()); assert!(!t.at("d").exists(), "{said}");
        if plain < 50 && verified.max(deleted) < plain + 384 { assert!(verified > plain + 200 && deleted > plain + 200, "{said}"); return }
    }
    panic!("no measurement in five: the source was read from the disk too:\n{}", all.join("\n"));
}
/// 74 on macOS, measured on real disks: in what steps does a disk count times, does a file get the time at which the step begins or that at which it ends, and is a second write in the same step noticed?
fn steps_of_time(kind: &str, t: &Dir) {
    use std::{io::Write, os::unix::fs::MetadataExt, time::{Instant, SystemTime, UNIX_EPOCH}}; let d = Disk::new(t, kind, "60m"); let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64; let time = |m: fs::Metadata| m.mtime() * 1_000_000_000 + m.mtime_nsec();
    let (mut least, mut most, mut slowest, mut times, mut open_moves) = (i64::MAX, i64::MIN, 0, vec![], 0); // against the clock after the write: on a busy machine a write once took 2 s, and against the clock before it a time that is rounded down looked like one that is rounded up
    let p = t.at("disk/t.txt"); fs::write(&p, "old\n").unwrap();
    for _ in 0..90 { let before = now(); fs::write(&p, "new\n").unwrap(); let m = time(fs::metadata(&p).unwrap()); let after = now(); least = least.min(m - after); most = most.max(m - after); slowest = slowest.max(after - before); times.push(m); std::thread::sleep(Duration::from_millis(71)) }
    times.dedup(); let step = times.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(0);
    { let mut f = fs::File::options().write(true).open(&p).unwrap(); for _ in 0..3 { let m = time(fs::metadata(&p).unwrap()); std::thread::sleep(Duration::from_millis(2100)); f.write_all(b"n").unwrap(); open_moves += (time(fs::metadata(&p).unwrap()) != m) as u32 } }
    println!("{kind}: steps of {:.3} s; the time of a file is {:.3} to {:.3} s ahead of the clock, the slowest write took {:.3} s; {open_moves} of 3 writes move it while the file is open", step as f64 / 1e9, least as f64 / 1e9, most as f64 / 1e9, slowest as f64 / 1e9);
    // the same, by the program
    for i in 0..4 { t.put(&format!("disk/d/z{i}.txt"), noise(i, 6 << 20)) } let (a, b) = (t.at("disk/d/a.txt"), t.at("disk/d/b.txt")); fs::write(&a, "old\n").unwrap(); fs::write(&b, "b\n").unwrap(); std::thread::sleep(Duration::from_millis(4100));
    let pack = || t.run(&["pack", "disk/d", "-o", "x.glass", "--verify", "--force", "-j", "1"]); let start = Instant::now(); let o = pack(); assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr)); let took = start.elapsed(); let mut bad = vec![];
    rounds(&format!("{kind}, a run takes {took:?}"), (24, 5, 70), &mut bad, |r, told| {
        while now() / 1_000_000 % 2000 > 60 { std::thread::sleep(Duration::from_millis(5)) } fs::write(&a, "old\n").unwrap(); fs::write(&b, "b\n").unwrap(); let (a, b) = (a.clone(), b.clone());
        let wait = told.unwrap_or(if r < 12 { took.mul_f64(0.4 + 0.05 * r as f64) } else { Duration::from_millis(2010 + 25 * (r as u64 - 12)) }); let w = std::thread::spawn(move || { std::thread::sleep(wait); fs::File::options().write(true).open(&a).unwrap().write_all(b"NEW\n").unwrap(); fs::File::options().append(true).open(&b).unwrap().write_all(b"more\n").unwrap() });
        let o = pack(); w.join().unwrap(); let e = text(&o.stderr) + &text(&o.stdout); if o.status.code() == Some(2) { return (wait, Early("before it was compared")) } if !e.contains("b.txt is longer") { return (wait, Late("too late")) } if t.run(&["cat", "x.glass", "a.txt"]).stdout.starts_with(b"NEW") { return (wait, Early("before it was packed")) } (wait, if !e.contains("a.txt") { Lost(format!("{:?} {e}", o.status.code())) } else { Noticed })
    });
    drop(d); assert!(bad.is_empty(), "written to after it was compared, and called the same:\n{}", bad.join("\n"));
    if step == 2_000_000_000 { assert_eq!(most > 100_000_000, glasspack::os::COARSE_TIMES_AHEAD, "{kind}: rounded the other way than the program believes") }
}
#[test] fn review_steps_of_time_on_fat() { steps_of_time("MS-DOS FAT32", &Dir::new("steps-fat")) }
#[test] fn review_steps_of_time_on_exfat() { steps_of_time("ExFAT", &Dir::new("steps-exfat")) }
/// 75 on macOS: a program keeps a file open, or mapped, and writes over a part of it at the same length after `glass` has compared it. Does the time move, and when; and what do the three commands say that call a file the same or delete it?
fn written_meanwhile(kind: &str, map: bool, t: &Dir) {
    use std::{io::Write, os::{fd::AsRawFd, unix::fs::{FileExt, MetadataExt}}, time::Instant}; let disk = if kind == "APFS" { fs::create_dir_all(t.at("disk")).unwrap(); None } else { Some(Disk::new(t, kind, "60m")) }; let how = if map { "through a map" } else { "through an open file" };
    let time = |p: &Path| { let m = fs::symlink_metadata(p).unwrap(); (m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()) };
    struct Writer { f: fs::File, at: usize } impl Writer {
        fn new(p: &Path, map: bool) -> Writer { let f = fs::File::options().read(true).write(true).open(p).unwrap(); let at = if map { let m = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) }; assert!(m != libc::MAP_FAILED); m as usize } else { 0 }; Writer { f, at } }
        fn put(&self, s: &[u8; 3]) { if self.at > 0 { for (k, c) in s.iter().enumerate() { unsafe { ((self.at + k) as *mut u8).write_volatile(*c) } } } else { self.f.write_all_at(s, 0).unwrap() } }
    } impl Drop for Writer { fn drop(&mut self) { if self.at > 0 { unsafe { libc::munmap(self.at as *mut libc::c_void, 4); } } } }
    // the time alone
    let p = t.at("disk/t.txt"); fs::write(&p, "old content\n").unwrap(); std::thread::sleep(Duration::from_millis(2200)); let w = Writer::new(&p, map); w.put(b"one"); let (mut at_once, mut last) = (0, time(&p));
    for k in 0..5 { std::thread::sleep(Duration::from_millis(2200)); last = time(&p); w.put(if k % 2 == 0 { b"two" } else { b"new" }); at_once += (time(&p) != last) as u32 }
    let start = Instant::now(); let mut later = None; if time(&p) == last { while start.elapsed().as_secs() < 40 { if time(&p) != last { later = Some(start.elapsed()); break } std::thread::sleep(Duration::from_millis(100)) } } let before = time(&p); drop(w); let closed = time(&p) != before;
    println!("{kind}, {how}: {at_once} of 5 writes moved the time at once; the last one after that: {later:?}; closing moves it: {closed}");
    // by the program
    for i in 0..4 { t.put(&format!("z{i}.txt"), noise(i, 6 << 20)) } let (a, b) = (t.at("disk/d/a.txt"), t.at("disk/d/b.txt")); let mut bad = vec![];
    for (name, from) in [("pack --verify", 0.45), ("verify ARCHIVE FOLDER", 0.15), ("--delete-originals", 0.15)] {
        let mut took = Duration::from_millis(700);
        rounds(&format!("{kind}, {how}, {name}"), (14, 5, 60), &mut bad, |r, told| {
            for i in 0..4 { let z = t.at(&format!("disk/d/z{i}.txt")); if !z.exists() { fs::create_dir_all(z.parent().unwrap()).unwrap(); fs::copy(t.at(&format!("z{i}.txt")), z).unwrap(); } } fs::write(&a, "old content\n").unwrap(); fs::write(&b, "b\n").unwrap(); let _ = fs::remove_file(t.at("x.glass"));
            let w = Writer::new(&a, map); w.put(b"old"); std::thread::sleep(Duration::from_millis(if disk.is_some() { 2100 } else { 100 })); if name != "pack --verify" { t.ok(&["pack", "disk/d", "-o", "x.glass"]); }
            let wait = told.unwrap_or(took.mul_f64(from + (0.95 - from) / 14.0 * r as f64)); let (a2, b2) = (a.clone(), b.clone());
            // a moment after the write the file is still there, so it was not deleted before; then the other file gets a line: if that is noticed, the last look came after all this
            let h = std::thread::spawn(move || { std::thread::sleep(wait); w.put(b"NEW"); std::thread::sleep(Duration::from_millis(3)); let there = a2.exists(); if name != "--delete-originals" { let _ = fs::File::options().append(true).open(&b2).and_then(|mut f| f.write_all(b"more\n")); } (w, there) });
            let start = Instant::now(); let o = match name { "pack --verify" => t.run(&["pack", "disk/d", "-o", "x.glass", "--verify", "-j", "1"]), "--delete-originals" => t.run(&["add", "x.glass", "disk/d/.", "--delete-originals", "-j", "1"]), _ => t.run(&["verify", "x.glass", "disk/d", "-j", "1"]) }; took = start.elapsed();
            let (w, there) = h.join().unwrap(); drop(w); let e = text(&o.stderr) + &text(&o.stdout); if !there { return (wait, Late("already deleted")) } if name != "--delete-originals" && !e.contains("b.txt") { return (wait, if o.status.code() == Some(2) { Early("while it was packed") } else { Late("too late") }) } if t.run(&["cat", "x.glass", "a.txt"]).stdout.starts_with(b"NEW") { return (wait, Early("before it was packed")) }
            (wait, if if name == "--delete-originals" { !a.exists() } else { !e.contains("a.txt") } { Lost(format!("{:?} {e}", o.status.code())) } else { Noticed })
        });
    }
    drop(disk); assert!(bad.is_empty(), "{kind}, {how}: written to after it was compared, and called the same or deleted:\n{}", bad.join("\n"));
}
// The ignored ones are known limits of 0.2.0, decided 2026-12-29: they fail, and stay as they are until glass can tell. All of them: cargo test --test only_macos -- --ignored
#[test] fn review_an_open_file_on_apfs() { written_meanwhile("APFS", false, &Dir::new("open-apfs")) }
#[test] #[ignore = "known limit, see HELP.md: on FAT32 and exFAT the time moves later, and macOS does not tell who has a file open"] fn review_an_open_file_on_fat() { written_meanwhile("MS-DOS FAT32", false, &Dir::new("open-fat")) }
#[test] #[ignore = "known limit, see HELP.md: on FAT32 and exFAT the time moves later, and macOS does not tell who has a file open"] fn review_an_open_file_on_exfat() { written_meanwhile("ExFAT", false, &Dir::new("open-exfat")) }
#[test] #[ignore = "known limit, see HELP.md: macOS does not tell of a memory map"] fn review_a_map_on_apfs() { written_meanwhile("APFS", true, &Dir::new("map-apfs")) }
#[test] #[ignore = "known limit, see HELP.md: macOS does not tell of a memory map"] fn review_a_map_on_fat() { written_meanwhile("MS-DOS FAT32", true, &Dir::new("map-fat")) }
#[test] #[ignore = "known limit, see HELP.md: macOS does not tell of a memory map"] fn review_a_map_on_exfat() { written_meanwhile("ExFAT", true, &Dir::new("map-exfat")) }
