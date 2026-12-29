//! The working folder of `unpack`: only what glasspack can prove to be its own left-over is deleted, however it is called.
//! `GLASS_BIN=/path/to/other/glass` runs them on another build: on the one before, each fails.
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, process::{Child, Output, Stdio}, time::{Duration, Instant}};

mod sys;
use sys::Command;
use sys::{go_on, pause, symlink, Meta};
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("partial-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// The same, but returns what it says beside its result.
    fn notes(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stderr) }
    fn err(&self, a: &[&str], code: &str) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {} {e}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
    fn names(&self, d: &str) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(self.at(d)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); v.sort(); v }
    /// The folder `s` and its archive, large enough to be caught at work.
    fn large(&self) { for i in 0..400 { self.put(&format!("s/d{}/f{i}.log", i % 20), (0..1500).map(|j| format!("{i} line {j} took {} ms\n", (i * 7919 + j * 104729) % 9973)).collect::<String>()) } self.ok(&["pack", "s"]); }
    /// The folder `dest` before the first try, kept beside it; false if there is none.
    fn keep(&self, dest: &str) -> bool { clean(&self.at("kept")); let is = self.at(dest).exists(); if is { sys::copy_all(&self.at(dest), &self.at("kept")) } is }
    /// Before another try: `dest` as it was. If it is only deleted, `unpack` finds no folder and works in `dest.glass-partial`, where nobody looks.
    fn again(&self, dest: &str, was: bool) { clean(&self.at(dest)); if was { sys::copy_all(&self.at("kept"), &self.at(dest)) } }
    /// An `unpack` stopped while it works in the folder `p`.
    fn stopped(&self, a: &[&str], p: &str) -> Child {
        let dest = a.last().unwrap(); let was = self.keep(dest);
        for _ in 0..50 {
            let mut c = self.cmd(a).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); let files = self.at(p).join("files");
            while c.try_wait().unwrap().is_none() { if fs::read_dir(&files).is_ok_and(|mut d| d.next().is_some()) { pause(&c); std::thread::sleep(Duration::from_millis(5)); if files.exists() { return c } go_on(&c) } }
            self.again(dest, was); // it was too quick
        }
        panic!("{a:?} was never seen at work in {p}")
    }
    /// The same, killed there.
    fn killed(&self, a: &[&str], p: &str) { let mut c = self.stopped(a, p); c.kill().unwrap(); c.wait().unwrap(); }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
use sys::clean;
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
/// Everything below a folder: permissions, time, inode, content.
fn state(p: &Path) -> BTreeMap<PathBuf, (u32, i64, i64, u64, Vec<u8>)> {
    let mut v = BTreeMap::new(); let mut todo = vec![p.to_path_buf()];
    while let Some(d) = todo.pop() { let m = fs::symlink_metadata(&d).unwrap(); let ino = sys::ino(&d); let b = if m.is_dir() { todo.extend(fs::read_dir(&d).unwrap().map(|e| e.unwrap().path())); vec![] } else { fs::read(&d).unwrap_or_default() }; v.insert(d, (m.mode(), m.mtime(), m.mtime_nsec(), ino, b)); } v
}

/// A folder of the user's that has the name of the working folder was deleted with all that was in it.
/// Where the index of an archive begins, and the middle of the blocks that stand between it and its copy.
fn at_index(b: &[u8]) -> usize { u64::from_le_bytes(b[b.len() - 56..b.len() - 48].try_into().unwrap()) as usize }
#[allow(dead_code)] fn in_block(b: &[u8]) -> usize { (u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize + at_index(b)) / 2 }
#[test] fn a_folder_of_the_user_stays() {
    let t = Dir::new("mine"); t.put("d/a.log", "one\n"); t.put("d/in/b.log", "two\n"); t.ok(&["pack", "d"]);
    for (old, dest) in [("o/.glass-partial", "o"), ("new.glass-partial", "new"), ("far/new.glass-partial", "far/new/")] {
        t.put(&format!("{old}/precious.txt"), "mine\n"); t.put(&format!("{old}/files/deep/x"), "mine too\n"); t.put(&format!("{old}-2/also"), "mine\n"); sys::chmod(t.at(old), 0o750).unwrap();
        let before = (state(&t.at(old)), state(&t.at(&format!("{old}-2")))); let e = sys::slashes(t.notes(&["unpack", "d.glass", "-o", dest])); assert!(e.contains(&format!("{old} stays as it is")) && e.contains(".glass-partial-2 stays"), "{e}");
        assert!(before == (state(&t.at(old)), state(&t.at(&format!("{old}-2"))))); assert_eq!(fs::read(t.at(dest).join("in/b.log")).unwrap(), b"two\n"); assert!(!t.at(&format!("{old}-3")).exists());
    }
    assert_eq!(t.names("o"), [".glass-partial", ".glass-partial-2", "a.log", "in"]); assert_eq!(t.names("far"), ["new", "new.glass-partial", "new.glass-partial-2"]);
    // without -o; and an unpack that fails
    fs::rename(t.at("d"), t.at("was")).unwrap(); t.put("d.glass-partial/x", "mine\n"); let before = state(&t.at("d.glass-partial")); t.ok(&["unpack", "d.glass"]); assert!(before == state(&t.at("d.glass-partial")));
    let mut b = fs::read(t.at("d.glass")).unwrap(); let copy = u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize; let mut c = b.clone(); c[copy + 2] ^= 0x55; t.put("lost.glass", c); let i = at_index(&b); b[i + 2] ^= 0x55; b[copy - 60] ^= 0x55; t.put("bad.glass", b); let before = state(&t.at("o")); t.err(&["unpack", "bad.glass", "-o", "o/sub"], "damaged"); t.err(&["unpack", "bad.glass", "-o", "far"], "damaged"); assert!(before == state(&t.at("o"))); assert_eq!(t.names("far").len(), 3); let names = t.names("o"); t.err(&["unpack", "lost.glass", "-o", "o/sub"], "damaged"); assert_eq!(t.names("o"), names);
}
/// Files, links, empty folders and copies of a left-over prove nothing either.
#[test] fn what_only_looks_like_a_left_over() {
    let t = Dir::new("alike"); t.put("d/a", "1\n"); t.ok(&["pack", "d"]); t.large(); t.put("k/mine", "m"); t.killed(&["unpack", "s.glass", "-o", "k"], "k/.glass-partial");
    t.put("away/x", "far\n"); t.put("file/.glass-partial", "a file\n"); fs::create_dir_all(t.at("empty/.glass-partial")).unwrap(); fs::create_dir(t.at("link")).unwrap(); symlink("../away", t.at("link/.glass-partial")).unwrap();
    sys::copy_all(&t.at("k"), &t.at("copy")); t.put("text/.glass-partial/glass-unpack.txt", "working folder of glass unpack, inode 1\n"); fs::create_dir_all(t.at("pipe/.glass-partial")).unwrap(); let pipe = sys::fifo(t.at("pipe/.glass-partial/glass-unpack.txt"));
    for d in ["file", "empty", "link", "copy", "text"] { let p = t.at(d).join(".glass-partial"); let before = state(&p); t.ok(&["unpack", "d.glass", "-o", d]); assert!(before == state(&p), "{d}"); assert_eq!(fs::read(t.at(d).join("a")).unwrap(), b"1\n"); }
    t.ok(&["unpack", "d.glass", "-o", "pipe"]); assert!(!pipe || t.at("pipe/.glass-partial/glass-unpack.txt").exists()); assert_eq!(fs::read(t.at("away/x")).unwrap(), b"far\n");
}
/// The helper itself: one try that comes too late must not spoil those after it, as on a busy Mac.
#[test] fn caught_after_a_miss() {
    let t = Dir::new("miss"); t.large(); t.put("o/mine", "m\n"); let was = t.keep("o"); t.ok(&["unpack", "s.glass", "-o", "o"]); t.again("o", was); assert_eq!(t.names("o"), ["mine"]);
    t.killed(&["unpack", "s.glass", "-o", "o"], "o/.glass-partial"); assert_eq!(fs::read(t.at("o/mine")).unwrap(), b"m\n");
}
/// What a killed run left is removed by the next one; but nothing that somebody put beside it.
#[test] fn a_left_over_of_ours_goes() {
    let t = Dir::new("ours"); t.large();
    for (p, dest) in [("o/.glass-partial", "o"), ("n.glass-partial", "n")] {
        if dest == "o" { t.put("o/mine", "m\n") } t.killed(&["unpack", "s.glass", "-o", dest], p); assert!(t.at(p).join("files").exists()); assert!(fs::read_to_string(t.at(p).join("glass-unpack.txt")).unwrap().contains("keep nothing in here"));
        t.put(&format!("{p}/put-here.txt"), "mine\n"); t.ok(&["unpack", "s.glass", "-o", dest]); assert_eq!(t.names(p), ["put-here.txt"]); assert!(!t.at(&format!("{p}-2")).exists());
        let v = text(&t.run(&["verify", "s.glass", dest, "--json"]).stdout); assert!(["\"changed\":0", "\"missing\":0"].iter().all(|x| v.lines().last().unwrap().contains(x)), "{v}"); clean(&t.at(dest)); clean(&t.at(p)); if dest == "o" { t.put("o/mine", "m\n") }
        t.killed(&["unpack", "s.glass", "-o", dest], p); t.ok(&["unpack", "s.glass", "-o", dest]); assert!(!t.at(p).exists());
    }
    assert_eq!(fs::read(t.at("o/mine")).unwrap(), b"m\n"); assert!(t.names("").iter().chain(&t.names("o")).all(|n| !n.contains("partial")));
}
/// `pack`, `add` and `verify` left out every folder of that name, and advised to delete it.
#[test] fn a_folder_of_the_user_is_packed() {
    let t = Dir::new("packed"); t.put("d/a", "1\n"); t.put("d/.glass-partial/precious", "mine\n"); t.put("d/x/y.glass-partial/z", "too\n"); let all = ".glass-partial/precious\na\nx/y.glass-partial/z\n";
    let sorted = |s: String| { let mut v: Vec<&str> = s.lines().collect(); v.sort_unstable(); v.join("\n") + "\n" }; let said = |e: String| assert!(e.contains(".glass-partial: taken for a folder of yours") && e.contains("x/y.glass-partial: taken"), "{e}");
    said(t.notes(&["pack", "d"])); assert_eq!(sorted(t.ok(&["ls", "d.glass"])), all); said(t.notes(&["verify", "d.glass", "d"]));
    t.put("e/q", "q\n"); t.ok(&["pack", "e", "-o", "f.glass"]); said(t.notes(&["add", "f.glass", "d/."])); assert_eq!(sorted(t.ok(&["ls", "f.glass"])), all.replace("a\n", "a\nq\n"));
    // it comes back, into a new folder and into one that is there, also beside what is there under that name
    let same = |o: &str| assert_eq!(fs::read(t.at(o).join(".glass-partial/precious")).unwrap(), b"mine\n", "{o}"); t.ok(&["unpack", "d.glass", "-o", "new"]); same("new"); t.put("there/k", "k\n"); t.ok(&["unpack", "d.glass", "-o", "there"]); same("there"); assert_eq!(t.names("there"), [".glass-partial", "a", "k", "x"]);
    t.put("both/.glass-partial/other", "o\n"); t.ok(&["unpack", "d.glass", "-o", "both"]); same("both"); assert_eq!(t.names("both/.glass-partial"), ["other", "precious"]); assert_eq!(t.names("both"), [".glass-partial", "a", "x"]);
    assert!(t.err(&["unpack", "d.glass", "-o", "both"], "exists").contains("would be overwritten"));
    // where an interrupted run left something under that name, that goes first
    t.large(); fs::create_dir(t.at("k")).unwrap(); t.put("k/k", "k\n"); t.killed(&["unpack", "s.glass", "-o", "k"], "k/.glass-partial"); t.ok(&["unpack", "d.glass", "-o", "k"]); same("k"); assert_eq!(t.names("k/.glass-partial"), ["precious"]);
    // a real left-over is still no data, and then no original is deleted
    t.killed(&["unpack", "s.glass", "-o", "e"], "e/.glass-partial"); let o = t.run(&["pack", "e", "--delete-originals"]); assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stderr).contains(".glass-partial: left by a glass unpack"), "{}", text(&o.stderr)); assert_eq!(t.ok(&["ls", "e.glass"]), "q\n"); assert!(t.at("e/q").exists());
}
/// Two runs into one place: the second stops, and the first ends as if it had been alone.
#[test] fn two_at_once() {
    let t = Dir::new("two"); t.large(); t.put("d/a", "1\n"); t.put("d/.glass-partial/p", "p\n"); t.ok(&["pack", "d"]); t.put("e/b", "2\n"); t.ok(&["pack", "e"]);
    for (p, dest) in [("o/.glass-partial", "o"), ("n.glass-partial", "n"), ("m/.glass-partial-2", "m")] {
        if dest != "n" { t.put(&format!("{dest}/mine"), "m\n") } if dest == "m" { t.put("m/.glass-partial/precious", "mine\n") } // here both have to take another name
        let mut c = t.stopped(&["unpack", "s.glass", "-o", dest], p); let was = t.names(p);
        for a in ["e.glass", "d.glass", "s.glass"] { let e = t.err(&["unpack", a, "-o", dest], "busy"); assert!(e.contains("wait until it is done"), "{e}"); } assert_eq!(t.names(p), was);
        go_on(&c); assert!(c.wait().unwrap().success()); let v = t.run(&["verify", "s.glass", dest, "--json"]); assert!(text(&v.stdout).lines().last().unwrap().contains("\"changed\":0"), "{}", text(&v.stdout)); assert!(!t.at(p).exists());
        if dest != "n" { assert_eq!(fs::read(t.at(dest).join("mine")).unwrap(), b"m\n") }
    }
    assert_eq!(fs::read(t.at("m/.glass-partial/precious")).unwrap(), b"mine\n");
    // many small ones at the same moment: each has done all of its work, or none and says why
    for i in 0..12 { for k in 0..40 { t.put(&format!("x{i}/shared/{i}-{k}"), format!("{i} {k}\n")) } t.ok(&["pack", &format!("x{i}")]); }
    for round in 0..15 {
        let dest = format!("r{round}"); if round % 2 == 0 { t.put(&format!("{dest}/mine"), "m\n") }
        let c: Vec<Child> = (0..12).map(|i| t.cmd(&["unpack", &format!("x{i}.glass"), "-o", &dest]).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap()).collect(); let mut done = 0;
        for (i, c) in c.into_iter().enumerate() {
            let o = c.wait_with_output().unwrap(); let e = text(&o.stderr); let n = (0..40).filter(|k| fs::read(t.at(&format!("{dest}/shared/{i}-{k}"))).is_ok_and(|b| b == format!("{i} {k}\n").as_bytes())).count();
            if o.status.success() { assert_eq!(n, 40, "{i} {e}"); done += 1 } else { assert_eq!(n, 0, "{i} {e}"); assert!(e.contains("error[busy]") || e.contains("error[exists]"), "{e}") }
        }
        assert!(done > 0); assert!(t.names(&dest).iter().chain(&t.names("")).all(|n| !n.contains("partial")), "{:?} {:?}", t.names(&dest), t.names("")); if round % 2 == 0 { assert_eq!(fs::read(t.at(&dest).join("mine")).unwrap(), b"m\n") }
    }
}
/// Killed at any moment: what was in the folder is as it was, and the next run works, or names the files that are already in their place.
#[test] fn killed_at_any_moment() {
    let t = Dir::new("kill"); t.large(); let start = Instant::now(); t.ok(&["unpack", "s.glass", "-o", "time"]); let mut whole = start.elapsed().as_micros() as u64; let mut x = 20261225u64;
    let seed = |o: &str| { t.put(&format!("{o}/d1/mine"), "m\n"); t.put(&format!("{o}/.glass-partial/precious"), "p\n"); }; seed("o"); let mut before = state(&t.at("o"));
    let (mut i, mut killed, mut done) = (0, 0, 0); while i < 60 || i < 180 && (killed < 5 || done == 0) { if i >= 60 && done == 0 { whole += whole / 10 } // on until some were killed and one was done before
        x ^= x << 13; x ^= x >> 7; x ^= x << 17; let into = i % 2 == 0; let o = if into { "o" } else { "n" };
        let mut c = t.cmd(&["unpack", "s.glass", "-o", o]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_micros(x % (whole * 11 / 10))); c.kill().unwrap(); if c.wait().unwrap().success() { done += 1 } else { killed += 1 }
        if into { let now = state(&t.at("o")); for (p, s) in &before { if s.4.is_empty() { continue } assert!(now.get(p) == Some(s), "round {i}: {p:?}") } }
        let r = t.run(&["unpack", "s.glass", "-o", o]); let e = text(&r.stderr); // a folder that is complete, or has some finished files, is not touched
        if !r.status.success() { assert!(e.contains("error[exists]"), "round {i}: {e}"); if !into { assert!(t.ok(&["verify", "s.glass", "n"]).contains("400")) } }
        assert!(t.at(o).join("d1/f1.log").exists() || !r.status.success()); if into { assert_eq!(fs::read(t.at("o/.glass-partial/precious")).unwrap(), b"p\n"); assert_eq!(fs::read(t.at("o/d1/mine")).unwrap(), b"m\n") }
        clean(&t.at(o)); if into { seed("o"); before = state(&t.at("o")) } i += 1
    }
    assert!(killed > 0 && done > 0, "never at the right moment: {killed} killed, {done} done before");
}
/// A folder that its owner cannot write to, and long names: the working folder must not be in the way of them.
#[test] fn odd_folders() {
    let t = Dir::new("odd"); t.put("d/a", "1\n"); sys::chmod(t.at("d"), 0o555).unwrap(); t.ok(&["pack", "d"]); t.ok(&["unpack", "d.glass", "-o", "new"]); assert_eq!(fs::metadata(t.at("new")).unwrap().mode() & 0o777, if cfg!(windows) { 0o755 } else { 0o555 }); assert!(!t.at("new.glass-partial").exists());
    let long = "n".repeat(255); t.ok(&["unpack", "d.glass", "-o", &long]); assert_eq!(fs::read(t.at(&long).join("a")).unwrap(), b"1\n"); assert!(t.names("").iter().all(|n| !n.contains("partial")));
    fs::create_dir(t.at("shut")).unwrap(); sys::chmod(t.at("shut"), 0o555).unwrap(); if sys::rights() { let e = t.err(&["unpack", "d.glass", "-o", "shut/x"], "io"); assert!(e.contains("shut/x.glass-partial"), "{e}") }
}
