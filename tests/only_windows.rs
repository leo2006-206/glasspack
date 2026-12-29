//! What only Windows has: every case of the list of special cases, by its number, written from the wanted behaviour before the port. Archives with names, links, permissions and times that no Windows can have are made by `forge::made`.
//! Number 17 (lines with CR LF) is `line_ends.rs`, for it holds everywhere. Number 1 through Python: `python/test_glasspack.py`.
//! An administrator runs them, as on the machines of GitHub: links, junctions, `\\localhost\C$`.
#![cfg(target_os = "windows")]
mod forge;
use forge::{made, What::{File as File_, Folder, Link}};
use std::{cell::{Cell, RefCell}, sync::{RwLock, RwLockReadGuard, RwLockWriteGuard}, ffi::{OsStr, OsString}, fs::{self, File}, io::Read, os::windows::{ffi::{OsStrExt, OsStringExt}, fs::{MetadataExt, OpenOptionsExt}}, path::{Path, PathBuf}, process::{Output, Stdio}, time::Duration};
mod sys;
use sys::Command;
use sys::{clean, symlink, Meta};
struct Dir(PathBuf);
/// Two tests read the counter of the whole disk: nothing of this file may run beside them. So whoever makes a folder with `Dir::new` stands in this lock until his thread ends, and those two take it for themselves alone.
static DISK: RwLock<()> = RwLock::new(()); #[allow(dead_code)] enum Turn { Beside(RwLockReadGuard<'static, ()>), Alone(RwLockWriteGuard<'static, ()>) } thread_local! { static TURN: RefCell<Option<Turn>> = const { RefCell::new(None) } }
fn beside() { TURN.with(|t| { let mut t = t.borrow_mut(); if t.is_none() { *t = Some(Turn::Beside(DISK.read().unwrap_or_else(|e| e.into_inner()))) } }) }
fn alone() { TURN.with(|t| { let mut t = t.borrow_mut(); *t = None; *t = Some(Turn::Alone(DISK.write().unwrap_or_else(|e| e.into_inner()))) }) }
impl Dir {
    fn new(name: &str) -> Dir { beside(); let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("win-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn get(&self, p: &str) -> String { fs::read_to_string(self.at(p)).unwrap_or_else(|e| panic!("{p}: {e}")) }
    fn cmd<S: AsRef<OsStr>>(&self, a: &[S]) -> Command { let mut c = Command::new(program()); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// Ends with this code; what it says beside its result.
    fn says(&self, a: &[&str], code: i32) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(code), "{a:?} {} {e}", text(&o.stdout)); e }
    fn names(&self, d: &str) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(self.at(d)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != "home").collect(); v.sort(); v }
    /// A line for cmd.exe, in this folder; `glass` is the program under test.
    fn shell(&self, line: &str) -> Output { let mut c = Command::new("cmd"); c.raw_arg(format!("/d /s /c \"{line}\"")).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).env("PATH", path()).stdin(Stdio::null()); c.output().unwrap() }
    fn junction(&self, at: &str, to: &str) { let o = self.shell(&format!("mklink /J \"{}\" \"{}\"", self.at(at).display().to_string().replace('/', "\\"), self.at(to).display().to_string().replace('/', "\\"))); assert!(o.status.success(), "{}", text(&o.stderr)) }
    /// A backend that takes its time, so that a run can be caught at work.
    fn slowly(&self) -> [&'static str; 4] { self.put("slow.sh", "sleep 0.2; exec gzip -1"); self.put("home/glasspack/config.toml", "[commands]\n\"sh slow.sh\" = \"gzip -d\"\n"); for i in 0..70 { self.put(&format!("d/{i}.txt"), noise(i, 300_000)) } ["--backend", "cmd:sh slow.sh", "-j", "1"] }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
/// One round of a test that has to meet a moment inside a run of `glass`, which it cannot see from outside: it came too early, too late, or met it.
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
fn program() -> OsString { std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into()) }
/// The folder of the program first.
fn path() -> OsString { let mut v = vec![Path::new(&program()).parent().unwrap().to_path_buf()]; v.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap())); std::env::join_paths(v).unwrap() }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn noise(seed: u64, n: usize) -> String { let mut x = seed + 88172645463325252; (0..n / 17).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{x:016x}\n") }).collect() }
const T: (i64, u32) = (1_700_000_000, 0);
fn skipped(e: &str) -> Vec<&str> { e.lines().filter_map(|l| l.strip_prefix("not unpacked: ")).collect() }

// ---- Names out of an archive

/// An archive in which `bad` stands between two good files: the good ones come out, `bad` is named with a reason, exit code 1, and nothing is anywhere but in the folder. By every way to unpack.
fn refuses(t: &Dir, bad: &str) {
    t.put("in/x.glass", made(&[(b"a.txt", 0o644, T, File_(b"one\n")), (bad.as_bytes(), 0o644, T, File_(b"BAD\n")), (b"z/z.txt", 0o644, T, File_(b"last\n"))])); t.put("in/there/mine", "mine\n"); let before = sys::listing(&t.0);
    for (a, d, n) in [(&["unpack", "x.glass"][..], "x", 2), (&["unpack", "x.glass", "-o", "new"], "new", 2), (&["unpack", "x.glass", "-o", "there"], "there", 3), (&["unpack", "x.glass", "--partial", "-o", "new"], "new", 2), (&["unpack", "x.glass", "--partial", "-o", "there"], "there", 3), (&["unpack", "x.glass", "**", "-o", "new", "-j", "1"], "new", 2)] {
        let o = t.cmd(a).current_dir(t.at("in")).output().unwrap(); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(1), "{bad:?} {a:?} {e}"); assert_eq!(skipped(&e).len(), 1, "{bad:?} {a:?} {e}"); assert!(skipped(&e)[0].contains(": ") && !e.contains("panicked"), "{e}");
        let d = format!("in/{d}"); let mut want = vec!["a.txt", "z/z.txt"]; if n == 3 { want.insert(1, "mine") } assert_eq!(sys::files(&t.at(&d)), want, "{bad:?} {a:?}"); assert_eq!((t.get(&format!("{d}/a.txt")), t.get(&format!("{d}/z/z.txt"))), ("one\n".into(), "last\n".into())); assert_eq!(streams(&t.at(&format!("{d}/a.txt"))), 1);
        clean(&t.at(&d)); t.put("in/there/mine", "mine\n"); outside(t, &before, bad);
    }
    // asked for alone: nothing to write, and no folder
    let o = t.cmd(&["unpack", "x.glass", &format!("/{bad}"), "-o", "new"]).current_dir(t.at("in")).output().unwrap(); assert!(matches!(o.status.code(), Some(1 | 2)), "{bad:?} {:?}", o.status); assert!(!t.at("in/new").exists(), "{bad:?}"); outside(t, &before, bad);
    // an archive of one file goes beside the archive, under the name that it has inside
    t.put("in/one.txt.glass", made(&[(bad.as_bytes(), 0o644, T, File_(b"BAD\n"))])); let o = t.cmd(&["unpack", "one.txt.glass"]).current_dir(t.at("in")).output().unwrap(); assert!(matches!(o.status.code(), Some(1 | 2)), "{bad:?} {:?} {}", o.status, text(&o.stdout)); fs::remove_file(t.at("in/one.txt.glass")).unwrap(); if t.at("in/one.txt").exists() { clean(&t.at("in/one.txt")) } outside(t, &before, bad);
    // reading is no danger
    assert_eq!(t.run(&["cat", "in/x.glass", &format!("/{bad}")]).stdout, b"BAD\n", "{bad:?}"); assert!(t.ok(&["grep", "-h", "BAD", "in/x.glass"]).contains("BAD")); assert_eq!(t.ok(&["ls", "in/x.glass", "--json"]).lines().count(), 3); assert_eq!(t.ok(&["query", "in/x.glass", "--parse", "{w}", "--count"]).trim(), "3"); t.ok(&["verify", "in/x.glass"]);
}
fn outside(t: &Dir, before: &[u8], bad: &str) { let now = sys::listing(&t.0); let drop_time = |b: &[u8]| text(b).split('\0').map(|l| l.split(' ').take(3).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(); assert_eq!(drop_time(&now), drop_time(before), "{bad:?}: something was written outside"); for p in [r"C:\glass-hostile", r"C:\Windows\glass-hostile", r"C:\Users\Public\glass-hostile"] { assert!(!Path::new(p).exists(), "{bad:?} wrote {p}") } }
/// How many streams a file has: 1 is its content.
fn streams(p: &Path) -> usize { let o = Command::new("powershell").args(["-NoProfile", "-Command", &format!("@(Get-Item -Force -LiteralPath '{}' -Stream *).Count", p.display())]).output().unwrap(); text(&o.stdout).trim().parse().unwrap() }
/// 1. Security: whatever a name looks like, nothing is written outside the folder.
#[test] fn n1_out_of_the_folder() {
    let t = Dir::new("outside"); for bad in [r"..\..\glass-hostile", r"a\..\..\glass-hostile", r"..\glass-hostile", r"C:\glass-hostile", "C:glass-hostile", "C:/glass-hostile", r"\\localhost\C$\glass-hostile", r"\\?\C:\glass-hostile", r"\\.\C:\glass-hostile", r"\??\C:\glass-hostile", r"\glass-hostile", r"z\glass-hostile", r"z/..\..\glass-hostile", r"z/..\glass-hostile", "z/.. /glass-hostile", "z/... /glass-hostile", ". ./glass-hostile", "z/C:/glass-hostile"] { refuses(&t, bad) }
}
/// 2. Names that Windows takes for something else, or cannot have.
#[test] fn n2_impossible_names() {
    let t = Dir::new("impossible"); for bad in ["a.txt:b", "b:c", "a.txt::$DATA", "z::$INDEX_ALLOCATION/x", "CON", "con", "con.txt", "Con.tar.gz", "z/con", "con/x", "con .txt", "PRN", "AUX", "NUL", "nul.log", "COM1", "com9.x", "COM\u{b9}", "LPT1", "lpt\u{b3}.txt", "CONIN$", "CONOUT$", "name.", "name ", "name..", "name. .", "folder./x", "folder /x", "a<b", "a>b", "a\"b", "a|b", "a?b", "a*b", "tab\there", "line\nbreak", "\x01", "bell\x07", "\x1f"] { refuses(&t, bad) } refuses(&t, &"n".repeat(256));
    // what only looks like them is fine
    let good = ["CONSOLE", "con1", "COM", "COM10", "COM0x", "nul_", "xcon", "a.con", ".hidden", "..x", "...x", " space", "a b", "#$%&'()+,;=@[]^_`{}~!-", "\u{fc}\u{4f60}\u{1f600}", "\u{200b}", "\u{7f}\u{80}"]; let list: Vec<_> = good.iter().map(|n| (n.as_bytes(), 0o644, T, File_(n.as_bytes()))).collect(); t.put("g.glass", made(&list)); t.ok(&["unpack", "g.glass", "-o", "g"]); for n in good { assert_eq!(t.get(&format!("g/{n}")), n) } t.ok(&["verify", "g.glass", "g"]);
}
/// 2. A name that is no text.
#[test] fn n2_names_that_are_no_text() {
    let t = Dir::new("latin"); t.put("x.glass", made(&[(b"a", 0o644, T, File_(b"one\n")), (b"caf\xe9.txt", 0o644, T, File_(b"two\n")), (b"\xed\xa0\x80\xff", 0o644, T, File_(b"three\n")), (b"z", 0o644, T, File_(b"four\n"))])); let e = t.says(&["unpack", "x.glass", "-o", "o"], 1); assert_eq!(skipped(&e).len(), 2, "{e}"); assert_eq!(t.names("o"), ["a", "z"]); assert_eq!(t.run(&["ls", "x.glass"]).stdout, b"a\ncaf\xe9.txt\nz\n\xed\xa0\x80\xff\n"); assert_eq!(t.ok(&["cat", "x.glass", "caf?.txt"]), "two\n");
}
/// 3. Upper and lower case: the first of two in the archive is written, the second is named.
/// 2. A name that Windows cuts when it is asked in the usual way is there all the same: it is skipped for its name, not as "not found". Found by the test on Windows 11.
#[test] fn n2_names_with_an_end_that_windows_drops() {
    let t = Dir::new("ends"); t.put("d/ok", "ok\n"); let at = |n: &str| format!("\\\\?\\{}\\d\\{n}", t.0.display().to_string().replace('/', "\\")); let names = ["dot.", "space ", "both. "]; for n in names { fs::write(at(n), "x\n").unwrap() }
    let e = t.says(&["pack", "d"], 1); for n in names { assert!(e.contains(&format!("{n}: Windows drops a dot or a space at the end of a name")), "{n:?} {e}") } assert_eq!(t.ok(&["ls", "d.glass"]), "ok\n");
    let o = t.run(&["pack", "d", "-o", "e.glass", "--delete-originals"]); assert_eq!(o.status.code(), Some(1)); for n in names { assert_eq!(fs::read(at(n)).unwrap(), b"x\n", "{n:?}"); fs::remove_file(at(n)).unwrap() }
}
#[test] fn n3_upper_and_lower_case() {
    let t = Dir::new("case"); for (first, second) in [("File", "file"), ("README.md", "ReadMe.md"), ("\u{c4}rger", "\u{e4}rger"), ("In/x", "in/X")] {
        t.put("x.glass", made(&[(b"0", 0o644, T, File_(b"zero\n")), (first.as_bytes(), 0o644, T, File_(b"first\n")), (second.as_bytes(), 0o644, T, File_(b"second\n")), (b"zz", 0o644, T, File_(b"last\n"))]));
        for a in [&["unpack", "x.glass", "-o", "o"][..], &["unpack", "x.glass", "--partial", "-o", "o"], &["unpack", "x.glass", "-o", "there"], &["unpack", "x.glass", "-o", "o", "-j", "1"]] {
            t.put("there/mine", "mine\n"); let e = t.says(a, 1); let s = skipped(&e); assert!(s.len() == 1 && s[0].starts_with(&format!("{second}: ")), "{a:?} {e}"); let d = a[a.iter().position(|x| *x == "-o").unwrap() + 1]; assert_eq!((t.get(&format!("{d}/{first}")), t.get(&format!("{d}/0")), t.get(&format!("{d}/zz"))), ("first\n".into(), "zero\n".into(), "last\n".into())); clean(&t.at("o")); clean(&t.at("there"));
        }
        for (n, c) in [(first, "first\n"), (second, "second\n")] { assert_eq!(t.ok(&["cat", "x.glass", n]), c); t.ok(&["unpack", "x.glass", n, "-o", "o"]); assert_eq!(t.get(&format!("o/{n}")), c); clean(&t.at("o")) }
    }
    // letters written with other code points are other names here
    t.put("x.glass", made(&[("e\u{301}".as_bytes(), 0o644, T, File_(b"1\n")), ("\u{e9}".as_bytes(), 0o644, T, File_(b"2\n"))])); t.ok(&["unpack", "x.glass", "-o", "o"]); assert_eq!((t.get("o/e\u{301}"), t.get("o/\u{e9}")), ("1\n".into(), "2\n".into())); clean(&t.at("o"));
    // two folders become one, and that is said; a file and a folder cannot
    t.put("x.glass", made(&[(b"Dir/a", 0o644, T, File_(b"1\n")), (b"dir/b", 0o644, T, File_(b"3\n"))])); let e = text(&t.run(&["unpack", "x.glass", "-o", "o"]).stderr); assert!(skipped(&e).is_empty() && e.contains("Dir") && e.contains("dir"), "{e}"); assert_eq!((t.get("o/Dir/a"), t.get("o/dir/b")), ("1\n".into(), "3\n".into())); clean(&t.at("o"));
    t.put("x.glass", made(&[(b"name", 0o644, T, File_(b"4\n")), (b"Name/x", 0o644, T, File_(b"5\n"))])); let e = t.says(&["unpack", "x.glass", "-o", "o"], 1); assert_eq!(skipped(&e).len(), 1, "{e}"); assert_eq!(t.get("o/name"), "4\n"); clean(&t.at("o"));
    // a folder can be set to tell them apart: then both come back, if the program sees that; never one over the other
    fs::create_dir(t.at("apart")).unwrap(); if t.shell(&format!("fsutil file setCaseSensitiveInfo \"{}\" enable", t.at("apart").display())).status.success() { t.put("x.glass", made(&[(b"File", 0o644, T, File_(b"1\n")), (b"file", 0o644, T, File_(b"2\n"))])); let o = t.run(&["unpack", "x.glass", "-o", "apart"]); assert_eq!(t.get("apart/File"), "1\n"); if o.status.success() { assert_eq!(t.get("apart/file"), "2\n"); assert_eq!(t.names("apart").len(), 2) } else { assert_eq!((o.status.code(), skipped(&text(&o.stderr)).len()), (Some(1), 1)) } } else { eprintln!("no folders here that tell case apart: not tested") }
}
/// 3. A link or a junction in the way: nothing is written through it.
#[test] fn n3_links_are_no_folders() {
    let t = Dir::new("way"); t.put("out/keep", "k\n"); let untouched = || assert_eq!(t.names("out"), ["keep"], "written through the link");
    for to in [&b"../out"[..], b"..\\out", b"/", b"C:/", t.at("out").to_str().unwrap().as_bytes()] { t.put("x.glass", made(&[(b"Way", 0o777, T, Link(to)), (b"way/x", 0o644, T, File_(b"x\n")), (b"z", 0o644, T, File_(b"z\n"))])); for o in ["new", "there"] { t.put("there/mine", "mine\n"); let e = t.says(&["unpack", "x.glass", "-o", o], 1); assert!(!skipped(&e).is_empty(), "{e}"); assert_eq!(t.get(&format!("{o}/z")), "z\n"); untouched(); clean(&t.at(o)) } }
    // there already, made by somebody else
    fs::create_dir(t.at("o")).unwrap(); t.junction("o/way", "out"); symlink("../out", t.at("o/link")).unwrap(); t.put("y.glass", made(&[(b"way/x", 0o644, T, File_(b"x\n")), (b"link/x", 0o644, T, File_(b"x\n"))])); for a in [&["unpack", "y.glass", "-o", "o"][..], &["unpack", "y.glass", "way/x", "-o", "o"], &["unpack", "y.glass", "link/x", "-o", "o"], &["unpack", "y.glass", "--partial", "-o", "o"]] { let o = t.run(a); assert_ne!(o.status.code(), Some(0), "{a:?}"); untouched() }
}

// ---- Names into an archive

/// 4. The same names as on every system; and nothing is changed in silence.
#[test] fn n4_names_go_in_with_slashes() {
    let t = Dir::new("slashes"); for f in ["a.txt", "in/b.txt", "in/deep er/c.txt"] { t.put(&format!("d/{f}"), format!("{f}\n")) } fs::create_dir(t.at("d/empty")).unwrap(); t.ok(&["pack", "d"]); let list = "a.txt\nempty\nin/b.txt\nin/deep er/c.txt\n"; let ls = t.ok(&["ls", "d.glass"]); assert!(!ls.contains('\\')); assert_eq!(ls.replace("empty/\n", "empty\n").lines().filter(|l| *l != "empty").collect::<Vec<_>>(), list.lines().filter(|l| *l != "empty").collect::<Vec<_>>());
    for a in ["d\\.", "d/.", ".\\d\\.", "d\\in"] { t.put("base/x", "x"); t.ok(&["pack", "base", "--force"]); t.ok(&["add", "base.glass", a]); assert!(!t.ok(&["ls", "base.glass"]).contains('\\'), "{a}") } t.ok(&["add", "base.glass", "d\\a.txt", "--at", "x1\\y"]); assert_eq!(t.ok(&["cat", "base.glass", "x1/y/a.txt"]), "a.txt\n");
    assert!(t.ok(&["pack", "d", "-o", "e.glass", "--exclude", "in/deep er"]).contains("left out")); assert_eq!(t.ok(&["ls", "e.glass", "in"]), "in/b.txt\n");
}
#[test] fn n4_half_a_letter() {
    let t = Dir::new("half"); let n = OsString::from_wide(&[0x61, 0xd800, 0x62]); t.put("d/good", "g\n"); fs::write(t.at("d").join(&n), "half\n").unwrap(); let o = t.run(&["pack", "d"]); t.ok(&["verify", "d.glass"]);
    match o.status.code() { Some(0) => { t.ok(&["unpack", "d.glass", "-o", "o"]); assert_eq!(fs::read(t.at("o").join(&n)).unwrap(), b"half\n"); assert_eq!(t.names_raw("o").len(), 2) } Some(1) => { assert!(text(&o.stderr).contains("skipped"), "{}", text(&o.stderr)); assert_eq!(t.ok(&["ls", "d.glass"]), "good\n") } c => panic!("{c:?} {}", text(&o.stderr)) }
}
impl Dir { fn names_raw(&self, d: &str) -> Vec<OsString> { fs::read_dir(self.at(d)).unwrap().map(|e| e.unwrap().file_name()).collect() } }
/// 5. Longer than 260 characters, in a folder and on the command line.
#[test] fn n5_long_paths() {
    let t = Dir::new("long"); let deep = ["d".repeat(100), "e".repeat(100), "f".repeat(100), "g".repeat(100)].join("/"); t.put(&format!("s/{deep}/x.txt"), "deep\n"); t.put("s/y", "y\n"); assert_eq!(t.says(&["pack", "s"], 0), ""); t.ok(&["verify", "s.glass", "s"]); t.ok(&["unpack", "s.glass", "-o", "o"]); assert_eq!(t.get(&format!("o/{deep}/x.txt")), "deep\n"); t.put("there/mine", "m"); t.ok(&["unpack", "s.glass", "-o", "there"]); assert_eq!(t.get(&format!("there/{deep}/x.txt")), "deep\n");
    let far = format!("s/{deep}/a.glass"); t.ok(&["pack", "s/y", "-o", &far]); assert_eq!(t.ok(&["cat", &far]), "y\n"); t.ok(&["add", &far, "s/y", "--at", "more"]); t.ok(&["unpack", &far, "-o", &format!("s/{deep}/out")]); assert_eq!(t.get(&format!("s/{deep}/out/more/y")), "y\n"); t.ok(&["pack", "o", "--delete-originals"]); assert!(!t.at("o").exists());
}
/// 5. Every way to write a path: `\\?\`, a drive, a share, both slashes, an archive and a file in one word.
#[test] fn n5_ways_to_write_a_path() {
    let t = Dir::new("paths"); t.put("d/a.csv", "id,k\n1,x\n2,y\n"); t.put("d/in/b.log", "b\n"); t.ok(&["pack", "d"]); let full = t.0.display().to_string().replace('/', "\\"); let share = format!("\\\\localhost\\{}$\\{}", &full[..1], &full[3..]);
    for base in [full.clone(), full.replace('\\', "/"), format!("\\\\?\\{full}"), share, ".".into(), ".\\d\\..".into()] {
        let (d, a) = (format!("{base}\\d"), format!("{base}\\d.glass")); let (d, a) = if base.contains('/') { (d.replace('\\', "/"), a.replace('\\', "/")) } else { (d, a) }; t.ok(&["pack", &d, "-o", "x.glass", "--force"]); assert_eq!(t.ok(&["ls", "x.glass"]), "a.csv\nin/b.log\n", "{base}"); assert_eq!(t.ok(&["cat", &a, "in/b.log"]), "b\n", "{base}"); assert_eq!(t.ok(&["cat", &format!("{a}:a.csv"), "--lines", "2"]), "1,x\n", "{base}"); assert_eq!(t.ok(&["query", &format!("{a}:a.csv"), "--where", "id = 2"]), "id,k\n2,y\n");
        let o = format!("{base}\\o"); t.ok(&["unpack", &a, "-o", &o]); sys::same(&t.at("d"), &t.at("o")); clean(&t.at("o")); t.ok(&["verify", &a, &d]);
    }
    for n in ["in/b.log", "in\\b.log", "/in/b.log"] { assert_eq!(t.ok(&["cat", "d.glass", n]), "b\n", "{n}") } assert_eq!(t.ok(&["ls", "d.glass", "in\\*"]), "in/b.log\n"); assert_eq!(t.ok(&["grep", "b", "d.glass", "in\\b.log", "-c"]).trim(), "in/b.log:1"); t.ok(&["pack", "d", "-o", "less.glass", "--exclude", "in\\b.log"]); assert_eq!(t.ok(&["ls", "less.glass"]), "a.csv\n"); t.ok(&["unpack", "d.glass", ".\\in\\b.log", "-o", "one"]); assert_eq!(t.get("one/in/b.log"), "b\n"); clean(&t.at("one")); t.ok(&["pack", "d", "-o", "rm.glass"]); t.ok(&["rm", "rm.glass", "in\\"]); assert_eq!(t.ok(&["ls", "rm.glass"]), "a.csv\n"); assert!(t.says(&["cat", "d.glass:nope"], 2).contains("error[no-file]")); assert!(t.says(&["cat", "f.glass:a"], 2).contains("f.glass"));
    // a drive of its own: its root has no name to call an archive by
    let drive = (b'P'..=b'Y').map(|c| format!("{}:", c as char)).find(|d| !Path::new(&format!("{d}\\")).exists()).unwrap(); assert!(t.shell(&format!("subst {drive} \"{full}\\d\"")).status.success()); let (a, b) = (t.run(&["pack", &format!("{drive}\\"), "-o", "drive.glass"]), t.run(&["pack", &format!("{drive}\\")])); let at = t.run(&["unpack", "d.glass", "a.csv", "-o", &format!("{drive}\\new")]); t.shell(&format!("subst {drive} /d"));
    assert_eq!(a.status.code(), Some(0), "{}", text(&a.stderr)); assert_eq!(t.ok(&["ls", "drive.glass"]), "a.csv\nin/b.log\n"); assert_eq!(b.status.code(), Some(2)); assert!(text(&b.stderr).contains("-o"), "{}", text(&b.stderr)); assert_eq!(at.status.code(), Some(0), "{}", text(&at.stderr)); assert_eq!(t.get("d/new/a.csv"), "id,k\n1,x\n2,y\n");
    assert_ne!(t.run(&["pack", "d", "-o", "d.glass:stream"]).status.code(), Some(0)); assert_eq!(streams(&t.at("d.glass")), 1); // never into a stream of another file
}
/// 6. cmd.exe and PowerShell leave `*` to the program.
#[test] fn n6_stars() {
    let t = Dir::new("stars"); for f in ["a.log", "b.log", "c.txt", "logs/d.log"] { t.put(f, format!("{f}\n")) } let o = t.shell("glass pack *.log -o l.glass"); let e = text(&o.stderr);
    if o.status.success() { assert_eq!(t.ok(&["ls", "l.glass"]), "a.log\nb.log\n") } else { assert!(o.status.code() == Some(2) && e.contains('*') && e.contains("fix: "), "{e}"); assert!(!t.at("l.glass").exists()) } let o = t.shell("glass pack *.nope -o n.glass"); assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr)); assert!(text(&o.stderr).contains("*.nope") && !t.at("n.glass").exists());
    t.ok(&["pack", "a.log", "b.log", "c.txt", "-o", "x.glass"]); assert_eq!(text(&t.shell("glass ls x.glass *.log").stdout), "a.log\nb.log\n"); // a pattern for names in an archive is none for the disk
}

// ---- Files

/// 7. Held open by a program that shares nothing: named, and the rest is packed.
#[test] fn n7_a_file_that_is_held() {
    let t = Dir::new("held"); for f in ["a", "held", "z"] { t.put(&format!("d/{f}"), format!("{f}\n")) } let hold = |p: &str, share: u32| File::options().read(true).write(true).share_mode(share).open(t.at(p)).unwrap(); let f = hold("d/held", 0);
    let e = t.says(&["pack", "d"], 1); assert!(e.contains("skipped held: "), "{e}"); assert_eq!(t.ok(&["ls", "d.glass"]), "a\nz\n"); let o = t.run(&["pack", "d", "-o", "e.glass", "--delete-originals"]); assert_eq!(o.status.code(), Some(1)); assert_eq!(t.names("d"), ["a", "held", "z"]); drop(f);
    // open for reading and writing by somebody who lets others do the same, such as a program that writes a log
    let f = hold("d/held", 3); assert_eq!(t.says(&["pack", "d", "--force"], 0), ""); drop(f); let f = hold("d/held", 3); let o = t.run(&["pack", "d", "-o", "f.glass", "--delete-originals"]); let e = text(&o.stderr); assert!(o.status.code() == Some(1) && e.contains("kept d and all that is in it: another program has something there open"), "{e}"); drop(f); assert_eq!(t.get("d/held"), "held\n"); t.ok(&["verify", "f.glass"]);
}
/// 7. An archive that is being read: replaced, or `busy` or an error, and the reader gets one of the two whole.
#[test] fn n7_an_archive_that_is_read() {
    let t = Dir::new("reader"); t.put("d/a.log", noise(1, 9 << 20)); t.put("e/a.log", noise(2, 1000)); t.ok(&["pack", "d", "-o", "x.glass"]); let old = fs::read(t.at("x.glass")).unwrap(); let want = fs::read(t.at("d/a.log")).unwrap();
    let mut c = t.cmd(&["cat", "x.glass", "a.log"]).stdout(Stdio::piped()).spawn().unwrap(); let mut first = [0; 100]; c.stdout.as_mut().unwrap().read_exact(&mut first).unwrap(); let o = t.run(&["pack", "e", "-o", "x.glass", "--force"]); let mut rest = first.to_vec(); c.stdout.take().unwrap().read_to_end(&mut rest).unwrap(); assert!(c.wait().unwrap().success() && rest == want, "the reader was disturbed");
    if o.status.success() { assert!(t.ok(&["cat", "x.glass", "a.log"]).len() < 1100) } else { let e = text(&o.stderr); assert!(o.status.code() == Some(2) && (e.contains("error[busy]") || e.contains("error[io]")), "{e}"); assert!(fs::read(t.at("x.glass")).unwrap() == old) }
    // another program that lets nobody delete it
    fs::write(t.at("x.glass"), &old).unwrap(); let names = t.names(""); let f = File::options().read(true).share_mode(1).open(t.at("x.glass")).unwrap(); for a in [&["pack", "e", "-o", "x.glass", "--force"][..], &["compact", "x.glass"], &["rm", "x.glass", "a.log"], &["add", "x.glass", "e/a.log", "--at", "n"]] { let o = t.run(a); let e = text(&o.stderr); if o.status.success() { continue } assert!(o.status.code() == Some(2) && e.contains("error["), "{a:?} {e}"); assert!(fs::read(t.at("x.glass")).unwrap() == old && t.names("") == names, "{a:?} {:?}", t.names("")) } assert_eq!(t.ok(&["cat", "x.glass", "a.log"]).len(), want.len()); drop(f);
}
/// 8. Everybody can read all of an archive that is locked.
#[test] fn n8_the_lock_stops_no_reader() {
    let t = Dir::new("lock"); t.put("d/a.log", noise(1, 1 << 20)); t.put("b", "b\n"); t.ok(&["pack", "d"]); let b = fs::read(t.at("d.glass")).unwrap(); let f = File::options().read(true).write(true).open(t.at("d.glass")).unwrap(); sys::lock(&f);
    assert!(t.says(&["add", "d.glass", "b"], 2).contains("error[busy]")); assert_eq!(t.ok(&["ls", "d.glass"]), "a.log\n"); assert_eq!(t.ok(&["cat", "d.glass"]).len(), noise(1, 1 << 20).len()); t.ok(&["verify", "d.glass"]); assert!(fs::read(t.at("d.glass")).unwrap() == b); assert!(t.shell("copy /b d.glass copy.glass").status.success()); assert!(fs::read(t.at("copy.glass")).unwrap() == b); drop(f); t.ok(&["add", "d.glass", "b"]);
}
/// 9. Signs on files. What an archive cannot bring back keeps the original, and that is said.
#[test] fn n9_read_only_hidden_system() {
    let t = Dir::new("signs"); for f in ["plain", "ro", "hidden", "system", "in/ro"] { t.put(&format!("d/{f}"), format!("{f}\n")) } let sign = |s: &str, f: &str| assert!(t.shell(&format!("attrib {s} \"{}\"", f.replace('/', "\\"))).status.success()); sign("+r", "d/ro"); sign("+r", "d/in/ro"); sign("+h", "d/hidden"); sign("+s +h", "d/system");
    assert_eq!(t.says(&["pack", "d"], 0), ""); assert_eq!(t.ok(&["ls", "d.glass"]), "hidden\nin/ro\nplain\nro\nsystem\n"); t.ok(&["unpack", "d.glass", "-o", "o"]); let ro = |p: &str| fs::metadata(t.at(p)).unwrap().permissions().readonly(); assert!(ro("o/ro") && ro("o/in/ro") && !ro("o/plain")); for f in ["ro", "hidden", "system", "in/ro"] { assert_eq!(t.get(&format!("o/{f}")), format!("{f}\n")) } t.ok(&["verify", "d.glass", "d"]);
    let o = t.run(&["pack", "d", "-o", "e.glass", "--delete-originals"]); let e = text(&o.stderr); assert!(!t.at("d/plain").exists(), "{e}\n{}", text(&t.shell("icacls d\\plain & icacls . & icacls \\ & whoami /user").stdout)); for f in ["ro", "hidden", "system", "in/ro"] { assert!(!t.at(&format!("d/{f}")).exists() || o.status.code() == Some(1) && e.contains(&format!("kept {f}")), "{f}: {e}") } assert!(!t.at("d.glass-deleting").exists()); t.ok(&["verify", "e.glass"]);
    // another stream is lost in an archive
    t.put("s/plain", "x\n"); t.put("s/more", "x\n"); fs::write(t.at("s/more:note"), "mine").unwrap(); let e = t.says(&["pack", "s", "--delete-originals"], 1); assert!(e.contains("kept more: it has "), "{e}"); assert_eq!((t.get("s/more"), t.get("s/more:note")), ("x\n".into(), "mine".into())); assert!(!t.at("s/plain").exists());
    // `compact` leaves an archive as hidden, or as private, as it was
    t.put("c/a", "a\n"); t.put("c/b", "b\n"); t.ok(&["pack", "c"]); t.ok(&["rm", "c.glass", "a"]); sign("+h", "c.glass"); assert!(t.shell("icacls c.glass /inheritance:r /grant:r *S-1-5-32-544:F %USERNAME%:F").status.success()); let list = || text(&t.shell("icacls c.glass").stdout); let before = list(); t.ok(&["compact", "c.glass"]); assert_eq!(list(), before); assert!(fs::metadata(t.at("c.glass")).unwrap().file_attributes() & 2 != 0); assert_eq!(t.ok(&["cat", "c.glass", "b"]), "b\n");
    // nothing of the work stays beside its content. One that is read-only is not changed, but replaced if asked for, as on the other systems
    assert_eq!(streams(&t.at("c.glass")), 1);
    t.put("w/a", "a\n"); t.put("w/b", "b\n"); t.ok(&["pack", "w"]); t.ok(&["rm", "w.glass", "a"]); sign("+r", "w.glass"); let was = fs::read(t.at("w.glass")).unwrap(); for a in [&["compact", "w.glass"][..], &["rm", "w.glass", "b"], &["add", "w.glass", "s/more"]] { t.says(a, 2); assert!(fs::read(t.at("w.glass")).unwrap() == was && ro("w.glass")) } t.ok(&["pack", "w", "--force"]); assert_eq!(t.ok(&["ls", "w.glass"]), "a\nb\n");
}
/// `--delete-originals` and access lists: one that the folder gives is no reason to keep a file, also in a folder of Python's `tempfile`, whose list names "the owner"; one that allows less than that is, also when nothing in it says that it is its own.
#[test] fn n10_access_lists_of_folders() {
    let t = Dir::new("lists"); let ps = |line: &str| { let o = Command::new("powershell").args(["-NoProfile", "-Command", line]).current_dir(&t.0).output().unwrap(); assert!(o.status.success() && o.stderr.is_empty(), "{line}: {}{}", text(&o.stdout), text(&o.stderr)) };
    fs::create_dir(t.at("own")).unwrap(); ps("$a = Get-Acl own; $a.SetSecurityDescriptorSddlForm('D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)', 'Access'); Set-Acl own $a");
    for f in ["own/d/a", "own/d/in/b", "own/one", "own/less/a", "own/less/b", "less/a", "less/b"] { t.put(f, "x\n") }
    for a in ["own/d", "own/one", "own/less/b"] { let o = t.run(&["pack", a, "-o", &format!("{}.glass", a.replace('/', "-")), "--delete-originals"]); assert_eq!((o.status.code(), t.at(a).exists()), (Some(0), false), "{a}: {}", text(&o.stderr)) }
    for d in ["own/less", "less"] {
        ps(&format!("$c = Add-Type -PassThru -Name W{} -MemberDefinition '[DllImport(\"advapi32\", CharSet = CharSet.Unicode)] public static extern bool SetFileSecurityW(string f, uint what, byte[] d);'; $s = New-Object Security.AccessControl.RawSecurityDescriptor 'D:(A;;FA;;;BA)(A;;FR;;;OW)'; $b = New-Object byte[] $s.BinaryLength; $s.GetBinaryForm($b, 0); if (-not $c::SetFileSecurityW((Resolve-Path '{d}/a').Path, 4, $b)) {{ throw 'not set' }}", d.len()));
        let o = t.run(&["pack", d, "-o", &format!("less-{}.glass", d.len()), "--delete-originals"]); let e = text(&o.stderr); assert_eq!((o.status.code(), t.at(&format!("{d}/a")).exists(), t.at(&format!("{d}/b")).exists()), (Some(1), true, false), "{d}: {e}"); assert!(e.contains("an access list of its own"), "{e}");
    }
}
/// Of two names that are one elsewhere both stay with `--delete-originals`, and why is said; the others go.
#[test] fn n3_originals_that_are_one_elsewhere() {
    let t = Dir::new("twins"); fs::create_dir(t.at("d")).unwrap(); if !t.shell(&format!("fsutil file setCaseSensitiveInfo \"{}\" enable", t.at("d").display())).status.success() { println!("no folders here that tell case apart: not tested"); return }
    for (f, x) in [("File", "1\n"), ("file", "2\n"), ("\u{c4}", "3\n"), ("\u{e4}", "4\n"), ("other", "5\n"), ("in/File", "6\n")] { t.put(&format!("d/{f}"), x) } assert_eq!(t.names("d").len(), 6);
    let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(1), "{e}"); assert_eq!(t.names("d").len(), 4 + t.at("d/in").exists() as usize, "{e}"); assert_eq!((t.get("d/File"), t.get("d/file"), t.get("d/\u{c4}"), t.get("d/\u{e4}")), ("1\n".into(), "2\n".into(), "3\n".into(), "4\n".into()));
    assert!(!t.at("d/other").exists() && !t.at("d/in/File").exists(), "{e}"); for f in ["File", "file", "\u{c4}", "\u{e4}"] { assert!(e.contains(&format!("kept {f}: ")), "{f}: {e}") }
}
/// 10. What other systems hear of permissions, and what is made of theirs.
#[test] fn n10_permissions() {
    let t = Dir::new("modes"); t.put("d/a", "a\n"); t.put("d/in/b", "b\n"); t.put("d/z", "z\n"); fs::create_dir(t.at("d/none")).unwrap(); sys::chmod(t.at("d/z"), 0o444).unwrap(); t.ok(&["pack", "d"]); let p = forge::Parts::of(&fs::read(t.at("d.glass")).unwrap()); for (n, m) in p.names().iter().zip(p.modes()) { let want = match &n[..] { b"a" | b"in/b" => 0o644, b"z" => 0o444, _ => 0o755 }; assert_eq!(m & 0o7777, want, "{}", text(n)) }
    let modes = [0o644, 0o600, 0o755, 0o4755, 0o2755, 0o1777, 0o444, 0o000, 0o111, 0o666]; let names: Vec<String> = (0..modes.len()).map(|i| format!("d{i}/f")).collect(); let folders: Vec<String> = (0..modes.len()).map(|i| format!("d{i}")).collect(); let mut list = vec![]; for (i, m) in modes.iter().enumerate() { list.push((folders[i].as_bytes(), *m, T, Folder)); list.push((names[i].as_bytes(), *m, T, File_(b"x\n"))) }
    t.put("x.glass", made(&list)); assert_eq!(t.says(&["unpack", "x.glass", "-o", "o"], 0), ""); for (i, m) in modes.iter().enumerate() { let f = fs::metadata(t.at(&format!("o/{}", names[i]))).unwrap(); assert_eq!(f.permissions().readonly(), m & 0o200 == 0, "{m:o}"); assert_eq!(f.mtime(), T.0) } t.ok(&["verify", "x.glass", "o"]); let e = t.says(&["add", "x.glass", "o/."], 0); assert_eq!(e, "", "what was unpacked counts as changed");
}
/// 10. Of the permissions in an archive from elsewhere only what was changed here changes: whether the file may be written to.
#[test] fn n10_permissions_from_elsewhere() {
    let t = Dir::new("again"); let modes = || { let p = forge::Parts::of(&fs::read(t.at("x.glass")).unwrap()); p.names().into_iter().map(|n| text(&n)).zip(p.modes().into_iter().map(|m| m & 0o7777)).collect::<std::collections::BTreeMap<_, _>>() };
    t.put("x.glass", made(&[(b"shut", 0o750, T, File_(b"1\n")), (b"open", 0o440, T, File_(b"2\n")), (b"none", 0o000, T, File_(b"3\n"))])); t.ok(&["unpack", "x.glass", "-o", "o"]); sys::chmod(t.at("o/shut"), 0o444).unwrap(); for n in ["open", "none"] { sys::chmod(t.at("o").join(n), 0o644).unwrap() } t.put("o/new", "new\n"); t.ok(&["add", "x.glass", "o/.", "--force"]);
    assert_eq!(modes(), [("new", 0o644), ("none", 0o200), ("open", 0o640), ("shut", 0o550)].map(|(n, m)| (n.to_string(), m)).into()); sys::chmod(t.at("o/shut"), 0o644).unwrap(); t.ok(&["add", "x.glass", "o/.", "--force"]); assert_eq!(modes()["shut"], 0o750); t.ok(&["verify", "x.glass", "o"]);
}
/// 11. Steps of 100 ns, and times that this disk cannot hold: the nearest one, never an error.
#[test] fn n11_times() {
    let t = Dir::new("times"); let times = [(0, 0), (0, 100), (0, 99), (-1, 999_999_999), (-2_000_000_000, 123_456_789), (1_700_000_000, 123_456_789), (-11_644_473_600, 0), (-11_644_473_601, 0), (-30_000_000_000, 5), (1 << 33, 0), (900_000_000_000, 0), (i64::MAX / 2, 0)]; let names: Vec<String> = (0..times.len()).map(|i| format!("f{i:02}")).collect(); let list: Vec<_> = names.iter().zip(times).map(|(n, x)| (n.as_bytes(), 0o644, x, File_(b"x\n"))).collect(); t.put("x.glass", made(&list)); t.ok(&["unpack", "x.glass", "-o", "o"]);
    for (n, (s, ns)) in names.iter().zip(times) { let m = fs::metadata(t.at(&format!("o/{n}"))).unwrap(); assert_eq!(m.len(), 2); if s > -11_644_473_600 && s < 900_000_000_000 { assert_eq!((m.mtime(), m.mtime_nsec()), (s, ns as i64 / 100 * 100), "{s}.{ns}") } } t.ok(&["ls", "-l", "x.glass"]); assert!(t.run(&["verify", "x.glass", "o"]).status.success());
    // from the disk and back; and nothing seems changed
    for (i, (s, ns)) in [(-5, 100), (-11_000_000_000, 700), (1_700_000_000, 123_456_700)].into_iter().enumerate() { t.put(&format!("d/{i}"), "x\n"); sys::time(t.at(&format!("d/{i}")), s, ns) } t.ok(&["pack", "d"]); t.ok(&["unpack", "d.glass", "-o", "p"]); sys::same(&t.at("d"), &t.at("p")); assert!(t.ok(&["add", "d.glass", "p/."]).contains("added 0 files"));
}
/// 12. Links and junctions when packing: neither is followed.
#[test] fn n12_links_are_not_followed() {
    let t = Dir::new("links"); t.put("out/secret", "s\n"); t.put("d/f", "f\n"); t.put("d/in/g", "g\n"); symlink("in/g", t.at("d/file")).unwrap(); symlink("in", t.at("d/folder")).unwrap(); symlink("../out", t.at("d/away")).unwrap(); symlink("nothing", t.at("d/nothing")).unwrap(); t.junction("d/junction", "out");
    let o = t.run(&["pack", "d"]); assert!(matches!(o.status.code(), Some(0 | 1)), "{}", text(&o.stderr)); let ls = t.ok(&["ls", "-l", "d.glass"]); assert!(!ls.contains("secret") && ls.contains("file -> in/g\n") && ls.contains("folder -> in\n") && ls.contains("away -> ../out\n"), "{ls}"); assert!(ls.contains("junction") || text(&o.stderr).contains("junction"), "nothing was said of the junction");
    t.ok(&["unpack", "d.glass", "file", "folder", "in", "nothing", "-o", "o"]); assert_eq!((t.get("o/file"), t.get("o/folder/g")), ("g\n".into(), "g\n".into())); assert_eq!(fs::read_link(t.at("o/file")).unwrap(), Path::new("in\\g")); t.ok(&["verify", "d.glass", "d"]);
    let o = t.run(&["pack", "d", "-o", "e.glass", "--delete-originals"]); assert!(matches!(o.status.code(), Some(0 | 1)), "{}", text(&o.stderr)); assert_eq!(t.get("out/secret"), "s\n"); assert!(!t.at("d/f").exists());
}
/// 12. A target that would lead the login of the user to another computer, or that nobody can write down here: named, not made.
#[test] fn n12_targets_that_lead_far() {
    let t = Dir::new("targets"); for to in [&br"\\server\share\x"[..], b"//server/share/x", br"\\?\C:\x", b"a:b", b"nul\x01", b"caf\xe9"] { t.put("x.glass", made(&[(b"a", 0o644, T, File_(b"a\n")), (b"l", 0o777, T, Link(to)), (b"z", 0o644, T, File_(b"z\n"))])); let e = t.says(&["unpack", "x.glass", "-o", "o"], 1); let s = skipped(&e); assert!(s.len() == 1 && s[0].starts_with("l: "), "{e}"); assert_eq!(t.names("o"), ["a", "z"], "{}", text(to)); clean(&t.at("o")) }
}
/// 12. Without the right to make links: each is named, exit code 1, and the rest is there. This test runs itself once more and gives the right away for good.
#[test] fn n12_without_the_right() {
    use windows_sys::Win32::{Foundation::{CloseHandle, GetLastError, LUID}, Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY}, System::Threading::{GetCurrentProcess, OpenProcessToken}};
    let t = Dir::new(if std::env::var_os("GLASS_NO_LINKS").is_some() { "right-inner" } else { "right" });
    if std::env::var_os("GLASS_NO_LINKS").is_none() { let o = Command::new(std::env::current_exe().unwrap()).args(["--exact", "n12_without_the_right", "--nocapture"]).env("GLASS_NO_LINKS", "1").output().unwrap(); assert!(o.status.success(), "{}{}", text(&o.stdout), text(&o.stderr)); return eprintln!("{}", text(&o.stderr)) }
    unsafe {
        let mut token = std::mem::zeroed(); assert!(OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) != 0); let mut id: LUID = std::mem::zeroed(); let name: Vec<u16> = OsStr::new("SeCreateSymbolicLinkPrivilege").encode_wide().chain([0]).collect(); assert!(LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut id) != 0);
        let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_REMOVED }] }; AdjustTokenPrivileges(token, 0, &p, 0, std::ptr::null_mut(), std::ptr::null_mut()); eprintln!("taken away: {}", GetLastError()); CloseHandle(token);
    }
    t.put("x.glass", made(&[(b"a", 0o644, T, File_(b"a\n")), (b"l1", 0o777, T, Link(b"a")), (b"in/l2", 0o777, T, Link(b"../a")), (b"z", 0o644, T, File_(b"z\n"))])); let free = std::os::windows::fs::symlink_file("a", t.at("try")).is_ok(); // the developer mode lets everybody make them
    for o in ["new", "there"] { t.put("there/mine", "m\n"); let r = t.run(&["unpack", "x.glass", "-o", o]); let e = text(&r.stderr); assert_eq!((t.get(&format!("{o}/a")), t.get(&format!("{o}/z"))), ("a\n".into(), "z\n".into())); if free { eprintln!("this computer lets everybody make links: only half tested"); assert!(r.status.success(), "{e}"); assert_eq!(t.get(&format!("{o}/l1")), "a\n") } else { assert_eq!((r.status.code(), skipped(&e).len()), (Some(1), 2), "{e}"); assert!(fs::symlink_metadata(t.at(&format!("{o}/l1"))).is_err()) } }
}

// ---- Terminal and pipes

/// 13. Bytes stay bytes, whatever is on the other side.
#[test] fn n13_bytes_through_a_pipe() {
    let t = Dir::new("pipe"); let all: Vec<u8> = (0..=255u8).cycle().take(200_000).collect(); let lines = "one\ntwo \u{e9}\u{4f60}\r\nthree\n\x1a\nfour"; t.put("d/all.bin", &all); t.put("d/lines.txt", lines); t.ok(&["pack", "d"]); assert!(t.run(&["cat", "d.glass", "all.bin"]).stdout == all); assert_eq!(t.run(&["cat", "d.glass", "lines.txt"]).stdout, lines.as_bytes()); assert_eq!(t.run(&["ls", "d.glass"]).stdout, b"all.bin\nlines.txt\n");
    let sh = |l: &str| { let o = t.shell(l); assert!(o.status.success(), "{l}: {} {}", text(&o.stdout), text(&o.stderr)); o.stdout }; sh("glass cat d.glass all.bin > out.bin"); assert!(fs::read(t.at("out.bin")).unwrap() == all); assert!(text(&sh("glass cat d.glass lines.txt | findstr two")).contains("two \u{e9}\u{4f60}")); sh("glass cat d.glass all.bin | glass pack - --name all.bin -o p.glass"); assert!(t.run(&["cat", "p.glass"]).stdout == all); sh("glass pack - --name all.bin -o q.glass < out.bin"); assert!(t.run(&["cat", "q.glass"]).stdout == all);
    // PowerShell 5 makes text of what goes through its pipes: lines, at least, stay lines. 7.4 and later leave it alone between two programs.
    for ps in ["powershell", "pwsh"] { let run = |c: &str| { let o = Command::new(ps).args(["-NoProfile", "-NonInteractive", "-Command", c]).current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")).env("PATH", path()).stdin(Stdio::null()).output(); match o { Ok(o) => Some((o.status.code(), text(&o.stdout), text(&o.stderr))), Err(e) => { assert!(ps == "pwsh", "{e}"); None } } };
        let Some((_, o, e)) = run("(glass cat d.glass lines.txt | Select-String -SimpleMatch 'three').Count; (glass ls d.glass)[1]; glass cat d.glass nope; $LASTEXITCODE; glass grep nothing-like-this d.glass; $LASTEXITCODE") else { eprintln!("no {ps} here: not tested"); continue }; assert_eq!(o.lines().collect::<Vec<_>>(), ["1", "lines.txt", "2", "1"], "{ps} {e}"); assert!(e.contains("no-file"), "{e}");
        let (_, o, e) = run("$PSVersionTable.PSVersion -ge [version]'7.4'; glass cat d.glass all.bin | glass pack - --name all.bin -o ps.glass --force").unwrap(); if o.starts_with("True") { assert!(t.run(&["cat", "ps.glass"]).stdout == all, "{ps} {e}") } }
}
/// Runs the program on a console of its own, `cols` wide; what a terminal is sent.
fn console(t: &Dir, cols: i16, a: &[&str], env: &[(&str, &str)]) -> String {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}; use windows_sys::Win32::{Foundation::{CloseHandle, HANDLE}, System::{Console::{ClosePseudoConsole, CreatePseudoConsole, COORD, HPCON}, Threading::{CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW}}};
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>(); let (in_read, in_write) = std::io::pipe().unwrap(); let (mut out_read, out_write) = std::io::pipe().unwrap();
    unsafe {
        let mut con: HPCON = std::mem::zeroed(); assert_eq!(CreatePseudoConsole(COORD { X: cols, Y: 200 }, in_read.as_raw_handle() as HANDLE, out_write.as_raw_handle() as HANDLE, 0, &mut con), 0); drop((in_read, out_write));
        let mut size = 0; InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size); let mut list = vec![0u8; size]; let list_p = list.as_mut_ptr().cast(); assert!(InitializeProcThreadAttributeList(list_p, 1, 0, &mut size) != 0); assert!(UpdateProcThreadAttribute(list_p, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, con as *const _, std::mem::size_of::<HPCON>(), std::ptr::null_mut(), std::ptr::null()) != 0);
        let mut s: STARTUPINFOEXW = std::mem::zeroed(); s.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32; s.StartupInfo.dwFlags = STARTF_USESTDHANDLES; s.lpAttributeList = list_p; let mut p: PROCESS_INFORMATION = std::mem::zeroed(); // without handles of its own it takes those of the console, and not ours
        let mut line = wide(OsStr::new(&format!("\"{}\" {}", program().to_str().unwrap(), a.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(" ")))); let mut block: Vec<u16> = vec![]; for (k, v) in std::env::vars_os().filter(|(k, _)| k != "NO_COLOR" && k != "TERM" && k != "XDG_CONFIG_HOME").chain(env.iter().map(|(k, v)| (k.into(), v.into()))).chain([("XDG_CONFIG_HOME".into(), t.at("home").into())]) { block.extend(k.encode_wide()); block.push(b'=' as u16); block.extend(wide(&v)) } block.push(0);
        assert!(CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT, block.as_ptr().cast(), wide(t.0.as_os_str()).as_ptr(), &s.StartupInfo, &mut p) != 0, "{}", std::io::Error::last_os_error());
        let reader = std::thread::spawn(move || { let mut v = vec![]; let _ = out_read.read_to_end(&mut v); v }); assert_eq!(WaitForSingleObject(p.hProcess, 60_000), 0, "it hangs on a console"); std::thread::sleep(Duration::from_millis(200)); ClosePseudoConsole(con); let v = reader.join().unwrap(); DeleteProcThreadAttributeList(list_p); CloseHandle(p.hThread); drop(OwnedHandle::from_raw_handle(p.hProcess as _)); drop(in_write); text(&v)
    }
}
/// What stands there for a person: without the signs for places and colours.
fn seen(s: &str) -> String { regex::Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[()][A-Z0-9]|\r").unwrap().replace_all(s, "").into_owned() }
/// 14. Names in every script on a console, whatever its code page was; colours, and none if they are not wanted; and nothing that a name holds steers it.
#[test] fn n14_a_console() {
    let t = Dir::new("console"); let name = "\u{fc}\u{df}-\u{4f60}\u{597d}-\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}.log"; t.put(&format!("d/{name}"), "hit \u{e9}\u{4f60}\n"); t.put("d/t.csv", format!("host,note\nom1,{}\n", "word ".repeat(40))); t.ok(&["pack", "d"]);
    let s = seen(&console(&t, 100, &["ls", "d.glass"], &[])); assert!(s.contains(name), "{s:?}"); let s = seen(&console(&t, 100, &["cat", "d.glass", name], &[])); assert!(s.contains("hit \u{e9}\u{4f60}"), "{s:?}"); let s = seen(&console(&t, 100, &["cat", "d.glass", "\u{fc}nope"], &[])); assert!(s.contains("error[no-file]") && s.contains("\u{fc}nope"), "{s:?}");
    // the table of `query` stays inside the window
    let s = seen(&console(&t, 60, &["query", "d.glass", "t.csv"], &[])); assert!(s.contains("om1") && s.lines().all(|l| l.trim_end().chars().count() <= 60), "{s:?}");
    let colour = |s: &str| regex::Regex::new(r"\x1b\[(1|[0-9;]*3[1-7]|[0-9;]*9[0-7])m").unwrap().is_match(s); let (with, without) = (console(&t, 100, &["cat", "d.glass", "t.csw"], &[]), console(&t, 100, &["cat", "d.glass", "t.csw"], &[("NO_COLOR", "1")])); assert!(!colour(&without), "{without:?}"); assert!(colour(&with), "{with:?}"); assert!(seen(&with).contains("error[no-file]")); assert!(seen(&without).contains("error[no-file]"));
    t.put("x.glass", made(&[("a\u{1b}]0;TITLE\u{7}b\u{9b}31m\u{202e}c".as_bytes(), 0o644, T, File_(b"hit\n"))])); for a in [&["ls", "x.glass"][..], &["ls", "-l", "x.glass"], &["grep", "hit", "x.glass"], &["unpack", "x.glass", "-o", "o"]] { let s = console(&t, 100, a, &[]); assert!(!s.contains("\x1b]0;TITLE") && !s.contains('\u{202e}') && !s.contains('\u{9b}'), "{a:?} {s:?}") }
}
/// 15. The reader goes away.
#[test] fn n15_the_reader_goes_away() {
    let t = Dir::new("reader-gone"); t.put("big", noise(1, 9 << 20)); t.ok(&["pack", "big"]);
    for a in [&["cat", "big.glass"][..], &["grep", "", "big.glass"], &["head", "big.glass", "-n", "500000"], &["query", "big.glass", "--parse", "{x}"], &["query", "big.glass", "--parse", "{x}", "--json"]] { let mut c = t.cmd(a).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); let mut b = [0; 100]; c.stdout.as_mut().unwrap().read_exact(&mut b).unwrap(); drop(c.stdout.take()); let o = c.wait_with_output().unwrap(); assert!(o.stderr.is_empty(), "{a:?} {}", text(&o.stderr)); assert_ne!(o.status.code(), Some(101), "a panic") } assert_eq!(text(&t.shell("glass cat big.glass | findstr /n . | findstr /b 1:").stdout).lines().count(), 1);
    // an output that is only open for reading is an error like a full disk
    for a in [&["cat", "big.glass"][..], &["ls", "big.glass"], &["help"], &["verify", "big.glass"]] { let o = t.cmd(a).stdout(File::open(t.at("big")).unwrap()).output().unwrap(); assert_eq!(o.status.code(), Some(2), "{a:?} {}", text(&o.stderr)); assert!(text(&o.stderr).contains("error[io]"), "{}", text(&o.stderr)) }
    for i in [File::options().append(true).open(t.at("big")).unwrap()] { let o = t.cmd(&["pack", "-", "-o", "q.glass"]).stdin(i).output().unwrap(); assert!(o.status.code() == Some(2) && text(&o.stderr).contains("standard input"), "{}", text(&o.stderr)); assert!(!t.at("q.glass").exists()) } // and an input that cannot be read
}
/// 15. Ctrl-C (here Ctrl-Break, which can be sent to one program alone), and the hard way: what is half done has no name, and at most one file is left that is no archive.
#[test] fn n15_ended_in_the_middle() {
    use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT}; let t = Dir::new("break"); let how = t.slowly(); t.put("f", "f\n"); let names = t.names("");
    for kill in [false, true] {
        let start = std::time::Instant::now(); let mut c = t.cmd(&[&["pack", "d"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x200).spawn().unwrap(); std::thread::sleep(Duration::from_secs(2)); assert!(c.try_wait().unwrap().is_none() && !t.at("d.glass").exists());
        // Windows Server 2022 loses up to 3 of 100 breaks when programs of the same group start or end in that moment, as they do here; so it is sent until the program ends (70)
        let mut sent = 0; if kill { c.kill().unwrap() } else { while sent < 10 && c.try_wait().unwrap().is_none() {
            assert!(unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, c.id()) } != 0, "{}", std::io::Error::last_os_error()); sent += 1; for _ in 0..75 { if c.try_wait().unwrap().is_some() { break } std::thread::sleep(Duration::from_millis(20)) }
        } }
        let s = c.wait().unwrap(); assert!(!s.success(), "kill: {kill}, {sent} breaks sent, ended {:?} after its start, {s}, archive there: {}", start.elapsed(), t.at("d.glass").exists()); std::thread::sleep(Duration::from_millis(300));
        let left: Vec<String> = t.names("").into_iter().filter(|n| !names.contains(n)).collect(); assert!(left.len() <= kill as usize && left.iter().all(|n| n.starts_with("d.glass.partial-")), "{left:?}"); for n in &left { assert_eq!(t.run(&["ls", n]).status.code(), Some(2)) } t.ok(&["pack", "f", "-o", "d.glass"]); assert_eq!(t.ok(&["ls", "d.glass"]), "f\n"); fs::remove_file(t.at("d.glass")).unwrap(); for n in &left { fs::remove_file(t.at(n)).unwrap() }
    }
}
/// 16. What goes deep on Linux, where the stack is 8 MB, goes as deep here, or ends with an error; never with a crash.
#[test] fn n16_deep() {
    let t = Dir::new("deep"); let deep = |n: usize| format!("{{\"a\":{}1{}}}\n", "[".repeat(n), "]".repeat(n)); for n in [100, 5000, 200_000] { t.put(&format!("d/{n}.jsonl"), deep(n).repeat(3)); t.put(&format!("d/{n}.json"), deep(n)) } t.ok(&["pack", "d"]); let fine = |a: &[&str]| { let o = t.run(a); assert!(matches!(o.status.code(), Some(0..=2)), "{:.80?} {:?} {:.300}", a, o.status, text(&o.stderr)) };
    for f in ["100.jsonl", "5000.jsonl", "200000.jsonl", "100.json", "5000.json", "200000.json"] { fine(&["query", "d.glass", f, "--select", "a"]); fine(&["query", "d.glass", f, "--json"]); fine(&["query", "d.glass", f, "--where", "a.b.c = 1"]); fine(&["schema", "d.glass", f]) }
    for n in [100, 1000, 7000] { fine(&["query", "d.glass", "100.jsonl", "--where", &format!("{}a = 1{}", "(".repeat(n), ")".repeat(n))]); fine(&["query", "d.glass", "100.jsonl", "--where", &format!("{}a = 1", "not ".repeat(n))]); fine(&["grep", &format!("{}a{}", "(".repeat(n), ")".repeat(n)), "d.glass"]) }
    let folders = vec!["f"; 300].join("/"); t.put(&format!("deep/{folders}/x"), "x\n"); t.ok(&["pack", "deep"]); t.ok(&["unpack", "deep.glass", "-o", "o"]); assert_eq!(t.get(&format!("o/{folders}/x")), "x\n"); assert_eq!(t.run(&["pack", "deep", "-o", "e.glass", "--delete-originals"]).status.code(), Some(0));
}
/// Not in the list of cases: here every reading or writing at a place also moves the place where a file stands for `Read` and `Write`. `add` reads the end of the archive between two writings: were they not at places too, blocks would stand where nobody looks for them.
/// Disks that are no NTFS: sticks and cards (FAT32, exFAT) have no permissions, links or streams and coarse times; ReFS has other numbers for files. `GLASS_DISKS` names folders on such disks, separated by `;`: the CI makes them.
#[test] fn n19_other_disks() {
    let all = std::env::var("GLASS_DISKS").unwrap_or_default(); if all.is_empty() { println!("no other disks here"); return }
    for top in all.split(';') {
        let d = PathBuf::from(top).join("glass-test"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); let t = Dir(d); let odd = "\u{e9}/\u{65e5}\u{672c}.csv"; let big = noise(1, 300_000);
        let fill = || { t.put("d/a.log", &big); t.put("d/sub/b.csv", "id,ms\n1,2\n"); t.put(&format!("d/{odd}"), "x\n"); t.put("d/empty", ""); fs::create_dir_all(t.at("d/none")).unwrap(); }; let same = |to: &str| { assert_eq!(sys::files(&t.at(to)), ["a.log", "empty", "sub/b.csv", odd], "{top}"); assert_eq!(t.get(&format!("{to}/a.log")), big, "{top}"); assert!(t.at(to).join("none").is_dir(), "{top}"); };
        fill(); t.ok(&["pack", "d"]); t.ok(&["verify", "d.glass", "d"]); t.ok(&["unpack", "d.glass", "-o", "new"]); same("new"); t.ok(&["verify", "d.glass", "new"]);
        fs::create_dir(t.at("there")).unwrap(); t.ok(&["unpack", "d.glass", "-o", "there"]); same("there"); let e = t.says(&["unpack", "d.glass", "-o", "there"], 2); assert!(e.contains("exists"), "{top}: {e}"); assert_eq!(t.names("."), ["d", "d.glass", "new", "there"], "{top}");
        // nothing changed, one file changed, some removed, made small again, replaced, put together
        assert!(t.ok(&["add", "d.glass", "d/."]).contains("added 0 files"), "{top}"); t.put("d/sub/b.csv", "id,ms\n1,3\n4,5\n"); assert!(t.ok(&["add", "d.glass", "d/.", "--force"]).contains("added 1 file"), "{top}"); t.ok(&["rm", "d.glass", "empty"]); t.ok(&["compact", "d.glass"]); assert_eq!(t.ok(&["cat", "d.glass", "sub/b.csv"]), "id,ms\n1,3\n4,5\n");
        t.ok(&["pack", "d", "--force"]); t.ok(&["pack", "new", "-o", "n.glass"]); t.ok(&["merge", "d.glass", "n.glass", "-o", "m.glass", "--on-conflict", "keep-first"]); t.ok(&["verify", "m.glass"]); t.ok(&["unpack", "d.glass", "a.log", "-o", "one"]); assert_eq!(t.get("one/a.log"), big);
        // a file of its own, and the standard input, which waits on the disk
        t.put("s.log", "one\n"); t.ok(&["pack", "s.log"]); fs::remove_file(t.at("s.log")).unwrap(); t.ok(&["unpack", "s.log.glass"]); assert_eq!(t.get("s.log"), "one\n"); let mut c = t.cmd(&["pack", "-", "--name", "in", "-o", "i.glass"]).stdin(File::open(t.at("d/a.log")).unwrap()).output().unwrap(); assert_eq!(c.status.code(), Some(0), "{top}: {}", text(&std::mem::take(&mut c.stderr))); assert_eq!(t.ok(&["cat", "i.glass", "in"]), big);
        // the originals go, and come back
        let o = t.run(&["pack", "d", "-o", "del.glass", "--delete-originals"]); assert_eq!(o.status.code(), Some(0), "{top}: {}", text(&o.stderr)); assert!(!t.at("d").exists(), "{top}"); t.ok(&["unpack", "del.glass", "-o", "d"]); assert_eq!(sys::files(&t.at("d")), ["a.log", "empty", "sub/b.csv", odd], "{top}");
        assert!(!t.names(".").iter().any(|n| n.contains("partial") || n.starts_with(".glass")), "{top}: {:?}", t.names("."));
        // while somebody reads the archive: replaced, or left alone with a message, but never half
        let mut f = File::open(t.at("d.glass")).unwrap(); let was = fs::read(t.at("d.glass")).unwrap(); let o = t.run(&["pack", "new", "-o", "d.glass", "--force"]); let mut b = vec![]; f.read_to_end(&mut b).unwrap(); assert!(b == was || o.status.code() != Some(0), "{top}"); drop(f); t.ok(&["verify", "d.glass"]); println!("{top}: {:?} {}", o.status.code(), text(&o.stderr));
    }
}
/// A full disk: an error, and everything is as it was. `GLASS_FULL` names disks that no other test uses, for these would find them full.
#[test] fn n19_full_disks() {
    let all = std::env::var("GLASS_FULL").unwrap_or_default(); if all.is_empty() { println!("no disks here that may be filled"); return }
    for top in all.split(';') {
        let d = PathBuf::from(top).join("glass-full"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); let t = Dir(d); t.put("d/a.log", noise(1, 300_000)); t.ok(&["pack", "d"]);
        t.put("more.log", noise(2, 12_000_000)); t.ok(&["pack", "more.log"]); let f = File::create(t.at("filler")).unwrap(); let (mut n, mut step) = (0u64, 1u64 << 32); while step > 200_000 { if f.set_len(n + step).is_ok() { n += step } else { step /= 2 } } let (was, there) = (fs::read(t.at("d.glass")).unwrap(), t.names("."));
        for a in [&["pack", "more.log", "-o", "x.glass"][..], &["add", "d.glass", "more.log"], &["pack", "more.log", "-o", "d.glass", "--force"], &["unpack", "more.log.glass", "-o", "x"]] { let e = t.says(a, 2); assert!(e.contains("not enough space"), "{top} {a:?}: {e}"); assert_eq!(t.names("."), there, "{top} {a:?}"); assert!(fs::read(t.at("d.glass")).unwrap() == was, "{top} {a:?}"); }
        drop(f); fs::remove_file(t.at("filler")).unwrap(); t.ok(&["add", "d.glass", "more.log"]); t.ok(&["verify", "d.glass"]);
    }
}

/// Links to folders by way of another link, or with a complete path into the folder itself, come back as links to folders whatever is made first; with `--delete-originals` too, when the folder has another name for a while.
#[test] fn n12_links_by_way_of_others() {
    use std::os::windows::fs::{symlink_dir, symlink_file, FileTypeExt}; let t = Dir::new("ways"); t.put("d/real/sub/x", "x\n"); t.put("d/f", "f\n"); let d = |p: &str| t.at(p); let full = d("d\\real"); let kinds = |o: &str| ["a", "b", "c", "e", "z"].map(|l| fs::symlink_metadata(d(&format!("{o}/{l}"))).unwrap().file_type().is_symlink_dir());
    symlink_dir("m\\sub", d("d/a")).unwrap(); symlink_dir(&full, d("d/b")).unwrap(); symlink_dir("M", d("d/c")).unwrap(); symlink_file("gone", d("d/e")).unwrap(); symlink_dir("real", d("d/m")).unwrap(); symlink_dir("..\\d\\a", d("d/z")).unwrap(); let want = [true, true, true, false, true]; assert_eq!(kinds("d"), want);
    t.ok(&["pack", "d"]); t.ok(&["unpack", "d.glass", "-o", "o"]); assert_eq!(kinds("o"), want); assert_eq!((t.get("o/a/x"), t.get("o/c/sub/x")), ("x\n".into(), "x\n".into())); t.ok(&["verify", "d.glass", "o"]); t.put("there/mine", "m\n"); t.ok(&["unpack", "d.glass", "-o", "there"]); assert_eq!(kinds("there"), want);
    let o = t.run(&["pack", "d", "-o", "e.glass", "--delete-originals"]); assert_eq!((o.status.code(), t.at("d").exists()), (Some(0), false), "{}", text(&o.stderr)); t.ok(&["unpack", "e.glass", "-o", "d"]); assert_eq!(kinds("d"), want); assert_eq!((t.get("d/a/x"), t.get("d/z/x"), t.get("d/b/sub/x")), ("x\n".into(), "x\n".into(), "x\n".into())); assert_eq!(fs::read_link(d("d/b")).unwrap(), full);
}
/// Names that are one only for the disk, in folders too, also in ones that are there: every file is there with its own content, or named; the disk is asked in a folder of which nothing stays.
#[test] fn n19_the_disk_decides_which_names_are_one() {
    let mut tops = vec![Dir::new("decides")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-decides"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); tops.push(Dir(d)) }
    for t in &tops {
        let names = ["\u{c0}/x", "\u{c1}/x", "\u{c1}/y", "\u{e0}/z", "a.txt", "\u{e1}.txt", "\u{c1}.TXT", "\u{3c3}\u{3c2}", "\u{3a3}\u{3a3}", "\u{65e5}.txt", "\u{672c}.txt", "long name one.txt", "long name two.txt", "LONGNA~1.TXT", "LONGNA~2.TXT", "LONGNA~3.TXT", "LONGNA~x.TXT", "~", "a~1"]; let list: Vec<_> = names.iter().map(|n| (n.as_bytes(), 0o644, T, File_(n.as_bytes()))).collect(); t.put("x.glass", made(&list));
        for to in ["new", "there", "met"] { if to == "there" { t.put("there/mine", "m\n") } if to == "met" { t.put("met/\u{c2}/mine", "m\n"); t.put("met/another long name/mine", "m\n") } let before = if to == "new" { vec![] } else { sys::files(&t.at(to)) };
            let o = t.run(&["unpack", "x.glass", "-o", to]); let e = text(&o.stderr); let there: Vec<String> = sys::files(&t.at(to)).into_iter().filter(|f| !before.contains(f)).collect(); let no = skipped(&e); assert_eq!(o.status.code(), Some(!no.is_empty() as i32), "{} {to}: {e}", t.0.display()); assert_eq!(there.len() + no.len(), names.len(), "{} {to}: {there:?} {e}", t.0.display());
            for n in names { let named = no.iter().any(|l| l.starts_with(&format!("{n}: "))); assert!(named || t.get(&format!("{to}/{n}")) == n, "{} {to}: {n}: {e}", t.0.display()) } println!("{} {to}: {no:#?}", t.0.display()); }
        assert_eq!(t.names("."), ["met", "new", "there", "x.glass"]); assert!(!["met", "new", "there"].iter().any(|d| t.names(d).iter().any(|n| n.starts_with(".glass"))));
    }
}
#[test] fn n18_reading_moves_the_place() {
    let t = Dir::new("place"); t.put("d/0.log", noise(100, 6 << 20)); t.ok(&["pack", "d"]);
    for i in 1..5 { t.put(&format!("d/{i}.log"), noise(i, 6 << 20)); t.ok(&["add", "d.glass", "d/.", "--force", "-j", ["1", "4"][i as usize % 2]]); t.ok(&["verify", "d.glass", "d"]); }
    t.ok(&["unpack", "d.glass", "-o", "o"]); sys::same(&t.at("d"), &t.at("o")); t.ok(&["compact", "d.glass", "-o", "c.glass"]); t.ok(&["verify", "c.glass", "d"]);
}
/// What a message tells to type works as it stands in cmd and in PowerShell, with `/` and a space in the path.
#[test] fn n18_advice_in_both_shells() {
    let t = Dir::new("typed"); let shells: [&dyn Fn(&str) -> Output; 2] = [&|l| t.shell(l), &|l| Command::new("powershell").args(["-NoProfile", "-Command", l]).current_dir(&t.0).env("PATH", path()).env("XDG_CONFIG_HOME", t.at("home")).stdin(Stdio::null()).output().unwrap()];
    for (i, sh) in shells.iter().enumerate() {
        let run = |l: &str| { let o = sh(l); assert!(o.status.success(), "{i} {l}: {} {}", text(&o.stdout), text(&o.stderr)) }; let k = format!("s{i}"); t.put(&format!("{k}/my d/a b.log"), "one\n"); let (d, a) = (format!("{k}/my d"), format!("{k}/my d.glass"));
        // a folder that is not there
        t.ok(&["pack", &d]); let e = t.says(&["unpack", &a, "--partial", "-o", &format!("{k}/new one/x")], 2); let l = e.split("make it first: ").nth(1).unwrap_or_else(|| panic!("{e}")).lines().next().unwrap().to_string(); run(&l); assert!(t.at(&format!("{k}/new one")).is_dir(), "{l}");
        // the same size and time, other content
        let m = fs::metadata(t.at(&format!("{d}/a b.log"))).unwrap(); t.put(&format!("{d}/a b.log"), "two\n"); sys::time(t.at(&format!("{d}/a b.log")), m.mtime(), m.mtime_nsec());
        let e = t.says(&["add", &a, &format!("{d}/."), "--delete-originals"], 2); let l = e.split("new version: ").nth(1).unwrap_or_else(|| panic!("{e}")).split(" and run").next().unwrap().to_string(); run(&l); assert!(fs::metadata(t.at(&format!("{d}/a b.log"))).unwrap().modified().unwrap() > m.modified().unwrap(), "{l}");
        // what an interrupted run left; both commands
        fs::rename(t.at(&d), t.at(&format!("{d}.glass-deleting"))).unwrap(); let e = t.says(&["pack", &d], 2); let l = e.split("compared first: ").nth(1).unwrap_or_else(|| panic!("{e}")).lines().next().unwrap().to_string(); let (one, two) = l.split_once("   and then: ").unwrap(); run(one); assert!(t.at(&format!("{d}/a b.log")).exists(), "{one}"); run(&format!("{two} --force"));
        assert!(!t.at(&format!("{d}/a b.log")).exists()); assert_eq!(t.ok(&["cat", &a]), "two\n");
    }
}

// ---- From the hostile review of the port

/// A name for the standard input that no file can have here: an answer, not a panic.
#[test] fn review_names_for_the_standard_input() {
    let t = Dir::new("r-stdin"); t.put("in", "a\n"); t.put("d/x", "x\n"); t.ok(&["pack", "d"]); for n in ["con.txt", "a:b", "x.", "sub/aux.log", "q?"] { for a in [&["pack", "-", "--name", n, "-o", "s.glass", "--force"][..], &["add", "d.glass", "-", "--name", n, "--force"]] {
        let o = t.cmd(a).stdin(File::open(t.at("in")).unwrap()).output().unwrap(); let e = text(&o.stderr); assert!(!e.contains("panicked") && !e.contains("bug") && matches!(o.status.code(), Some(0 | 2)), "{a:?} {:?} {e}", o.status);
        if o.status.success() { assert_eq!(t.ok(&["cat", a[if a[0] == "pack" { 5 } else { 1 }], n]), "a\n") } } }
}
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
    let t = Dir::new("r-two"); t.put("a/x.log", "one\n"); t.put("b/X.LOG", "two\n"); let o = t.run(&["pack", "a/x.log", "b/X.LOG", "-o", "x.glass", "--delete-originals"]); let there = |p: &str| t.at(p).exists();
    if !there("a/x.log") && !there("b/X.LOG") { let e = t.run(&["unpack", "x.glass", "-o", "o"]); assert_eq!(e.status.code(), Some(0), "both originals were deleted (={:?}), and unpack: {}", o.status.code(), text(&e.stderr)); assert_eq!(sys::files(&t.at("o")).len(), 2) }
}
/// Links that `unpack` never makes are not deleted either.
#[test] fn review_links_that_do_not_come_back() {
    let t = Dir::new("r-links"); let there = |p: &str| fs::symlink_metadata(t.at(p)).is_ok(); let mut bad = vec![]; let mut n = 0;
    for (i, to) in [r"\\server\share\x", r"C:\a\con", r"sub\name."].iter().enumerate() { let l = format!("d{i}/l"); t.put(&format!("d{i}/f"), "f\n"); if let Err(e) = std::os::windows::fs::symlink_file(to, t.at(&l)) { println!("no link to {to} here: {e}"); continue } n += 1; let e = text(&t.run(&["pack", &format!("d{i}"), "--delete-originals"]).stderr); if there(&l) { continue } let o = t.run(&["unpack", &format!("d{i}.glass"), "-o", &format!("o{i}")]); if !there(&format!("o{i}/l")) { bad.push(format!("{to}: deleted ({e}), and unpack: {}", text(&o.stderr))) } }
    assert!(bad.is_empty() && n > 0, "{n} {bad:#?}");
}
/// A link to a folder is a thing of its own here: `cd` and Explorer open no other. It comes back as one, also if the folder is not there now, as on a disk that is taken out; or it is not deleted.
#[test] fn review_links_to_folders_stay_that() {
    use std::os::windows::fs::{symlink_dir, FileTypeExt}; let t = Dir::new("r-kind"); let of_folder = |p: &str| fs::symlink_metadata(t.at(p)).unwrap().file_type().is_symlink_dir(); let mut bad = vec![];
    t.put("d/real/x", "x\n"); symlink_dir("real", t.at("d/m")).unwrap(); symlink_dir("m", t.at("d/a")).unwrap(); symlink_dir("m", t.at("d/z")).unwrap(); symlink_dir("away", t.at("d/none")).unwrap(); assert!(["a", "m", "z", "none"].iter().all(|l| of_folder(&format!("d/{l}"))));
    t.ok(&["pack", "d"]); for o in ["new", "there"] { if o == "there" { t.put("there/mine", "m") } t.ok(&["unpack", "d.glass", "-o", o]); for l in ["a", "m", "z", "none"] { if !of_folder(&format!("{o}/{l}")) { bad.push(format!("{o}/{l}")) } } }
    if !bad.is_empty() { t.run(&["pack", "d", "-o", "e.glass", "--delete-originals"]); let gone = !t.at("d").exists(); panic!("links to files now: {bad:?}; cd: {}; originals deleted: {gone}", text(&t.shell("cd new\\a").stderr)) }
}
/// A name that is the short name (8.3) of another one: it is left out and named, or gets a file of its own; the rest is there, and nothing goes into a folder of another name.
#[test] fn review_short_names() {
    let t = Dir::new("r-short"); t.shell(&format!("fsutil 8dot3name set {} 0", &t.0.display().to_string()[..2])); t.put("probe/a long file name.txt", ""); if !t.at("probe/ALONGF~1.TXT").exists() { println!("no short names here: not tested"); return } let mut bad = vec![];
    let f = |n: &'static [u8], c: &'static [u8]| (n, 0o644, T, File_(c)); for (i, list) in [[f(b"a long file name.txt", b"1\n"), f(b"ALONGF~1.TXT", b"2\n"), f(b"z", b"z\n")], [f(b"ALONGF~1.TXT", b"2\n"), f(b"a long file name.txt", b"1\n"), f(b"z", b"z\n")], [f(b"a long folder/x", b"1\n"), f(b"ALONGF~1/x", b"2\n"), f(b"z", b"z\n")], [f(b"a long folder/x", b"1\n"), f(b"ALONGF~1/y", b"2\n"), f(b"z", b"z\n")]].iter().enumerate() {
        t.put("x.glass", made(list)); let o = t.run(&["unpack", "x.glass", "-o", "o", "-j", "1"]); let e = text(&o.stderr); if !t.at("o/z").exists() { bad.push(format!("{i}: ={:?}, nothing was unpacked: {e}", o.status.code())); continue } let real = sys::files(&t.at("o")); for (n, ..) in list { let n = std::str::from_utf8(n).unwrap(); if !real.iter().any(|r| r == n) && !skipped(&e).iter().any(|s| s.starts_with(n)) { bad.push(format!("{i}: {n} is neither there nor named: {real:?} {e}")) } } clean(&t.at("o"));
    }
    // a folder of the user that only the disk calls so
    t.put("there/a long folder/mine", "mine\n"); t.put("x.glass", made(&[f(b"ALONGF~1/y", b"2\n")])); let o = t.run(&["unpack", "x.glass", "-o", "there"]); if t.at("there/a long folder/y").exists() { bad.push(format!("={:?}: ALONGF~1/y went into `a long folder` of the user: {}", o.status.code(), text(&o.stderr))) } assert!(bad.is_empty(), "{bad:#?}");
}
/// What short name a disk makes of letters that are not ASCII nobody knows, so `\u{6771}\u{4eac}.log` could get that of the file beside it, and in another place one of the two would be lost: both stay with `--delete-originals`, and why is said.
/// Seen on a real Windows 11 and accepted: it errs on the side of keeping. The rest goes. It is a matter of the names alone, whatever this disk does.
#[test] fn n19_what_could_get_a_short_name_stays() {
    let t = Dir::new("tokyo"); let city = "\u{6771}\u{4eac}.log"; for n in ["ALONGF~1.TXT", city, "z.log", "in/\u{4eac}.log"] { t.put(&format!("d/{n}"), n) } let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); assert_eq!((o.status.code(), t.names("d")), (Some(1), vec!["ALONGF~1.TXT".into(), city.into()]), "{e}");
    for (a, b) in [("ALONGF~1.TXT", city), (city, "ALONGF~1.TXT")] { assert!(e.contains(&format!("kept {a}: unpack would make only one of it and {b} in another place")), "{e}") } assert_eq!(t.ok(&["ls", "d.glass"]).lines().count(), 4);
}
/// Our mark on a file that is not complete holds the time of that file: writing it, also over an older one, must not change the time.
#[test] fn the_mark_leaves_the_time() {
    let t = Dir::new("mark"); let when = std::time::UNIX_EPOCH + Duration::from_nanos(1_000_000_000_123_456_700); for i in 0..50 { let p = t.at(&format!("f{i}")); fs::write(&p, "x").unwrap(); let f = fs::File::options().read(true).write(true).open(&p).unwrap(); f.set_modified(when).unwrap();
        for k in 0..3 { glasspack::os::mark(&f, format!("mark {k}").as_bytes()); if glasspack::os::marked(&f).is_none() { return println!("no streams here: not tested") } assert_eq!(f.metadata().unwrap().modified().unwrap(), when, "{i} {k}"); } drop(f); assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), when, "{i}, closed") }
}
/// A new folder in one that tells upper and lower case apart: both files come back.
#[test] fn review_a_new_folder_where_case_counts() {
    let t = Dir::new("r-apart"); fs::create_dir(t.at("apart")).unwrap(); if !t.shell(&format!("fsutil file setCaseSensitiveInfo \"{}\" enable", t.at("apart").display())).status.success() { println!("no folders here that tell case apart: not tested"); return } fs::create_dir(t.at("apart/sub")).unwrap(); fs::write(t.at("apart/sub/a"), "").unwrap(); if t.at("apart/sub/A").exists() { println!("a new folder does not take that over: not tested"); return }
    t.put("x.glass", made(&[(b"File", 0o644, T, File_(b"1\n")), (b"file", 0o644, T, File_(b"2\n"))])); let o = t.run(&["unpack", "x.glass", "-o", "apart/new"]); assert_eq!((o.status.code(), t.names("apart/new")), (Some(0), vec!["File".into(), "file".into()]), "{}", text(&o.stderr));
    // and from there: what this disk could not have elsewhere is not deleted without a word
    t.ok(&["pack", "apart/new", "-o", "y.glass"]); assert_eq!(t.ok(&["ls", "y.glass"]).lines().count(), 2);
}
/// A disk in the network: everything that changes an archive, and every way to unpack, works there as on a disk of this computer.
#[test] fn review_on_a_share() {
    let t = Dir::new("r-share"); let full = t.0.display().to_string().replace('/', "\\"); let s = format!("\\\\localhost\\{}$\\{}", &full[..1], &full[3..]); if fs::metadata(&s).is_err() { println!("no share here: not tested"); return } let at = |p: &str| format!("{s}\\{p}"); let mut bad = vec![];
    t.put("d/a.log", noise(1, 200_000)); t.put("d/in/b.log", "b\n"); t.put("more/c.log", "c\n"); t.ok(&["pack", "d", "-o", "local.glass"]); t.put("there/mine", "m\n");
    let mut run = |a: &[&str]| { let o = t.run(a); if o.status.code() != Some(0) { bad.push(format!("{a:?} ={:?} {}", o.status.code(), text(&o.stderr))) } };
    run(&["pack", "d", "-o", &at("new.glass")]); run(&["pack", &at("d"), "-o", &at("x.glass")]); fs::copy(t.at("local.glass"), t.at("x.glass")).unwrap(); run(&["add", &at("x.glass"), "more/c.log"]); run(&["rm", &at("x.glass"), "a.log"]); run(&["compact", &at("x.glass")]); run(&["verify", &at("x.glass")]); run(&["pack", "d", "-o", &at("x.glass"), "--force"]);
    run(&["unpack", "local.glass", "-o", &at("o")]); run(&["unpack", "local.glass", "-o", &at("there")]); run(&["verify", "local.glass", &at("o")]); run(&["merge", "local.glass", "-o", &at("m.glass")]); t.put("one.log", "1\n"); run(&["pack", "one.log"]); run(&["pack", &at("o"), "-o", &at("gone.glass"), "--delete-originals"]); let gone = !t.at("o").exists();
    assert!(bad.is_empty() && gone, "gone: {gone} {bad:#?}"); assert!(!t.names(".").iter().any(|n| n.contains("partial")), "{:?}", t.names("."));
}
/// The archive stands in the folder that goes: as on the other systems the originals are deleted, and the archive stays.
#[test] fn review_the_archive_in_the_folder_that_goes() {
    let t = Dir::new("r-inside"); t.put("d/a.log", "a\n"); t.put("d/in/b.log", "b\n"); let o = t.run(&["pack", "d", "-o", "d/x.glass", "--delete-originals"]); let e = text(&o.stderr); assert!(!e.contains("another program"), "it is glass itself: {e}"); assert_eq!((o.status.code(), t.names("d")), (Some(0), vec!["x.glass".into()]), "{e}"); t.ok(&["verify", "d/x.glass"]);
}
/// Names that only `\\?\` can make: the file that Windows opens for them is another one, and is not taken for them.
#[test] fn review_names_made_past_windows() {
    let t = Dir::new("r-past"); let odd = |p: &str| PathBuf::from(format!("\\\\?\\{}\\{p}", t.0.display().to_string().replace('/', "\\"))); t.put("d/foo", "right\n"); t.put("d/bar/x", "right\n"); fs::write(odd("d\\foo."), "other\n").unwrap(); fs::write(odd("d\\aux.txt"), "aux\n").unwrap(); fs::create_dir(odd("d\\bar.")).unwrap(); fs::write(odd("d\\bar.\\x"), "other\n").unwrap();
    let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); let left: Vec<bool> = ["d\\foo.", "d\\aux.txt", "d\\bar.\\x"].iter().map(|p| fs::metadata(odd(p)).is_ok()).collect(); let listed = t.ok(&["ls", "d.glass"]); fs::remove_dir_all(odd("d")).unwrap(); assert_eq!((o.status.code(), &left[..], &listed[..]), (Some(1), &[true; 3][..], "bar/x\nfoo\n"), "{e}"); assert_eq!(t.ok(&["cat", "d.glass", "foo"]), "right\n"); for n in ["foo.", "aux.txt", "bar."] { assert!(e.contains(&format!("skipped {n}: ")), "{n}: {e}") }
}
/// Several programs change one archive at once, and one makes it small again and again: what was said to be done is there. Also on disks where the lock has to be given up before the replacing.
#[test] fn review_many_at_once() {
    let mut tops = vec![Dir::new("r-many")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-many"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); tops.push(Dir(d)) }
    for t in &tops {
        t.put("d/first", noise(9, 100_000)); t.ok(&["pack", "d"]); let stop = std::sync::atomic::AtomicBool::new(false); let done = std::sync::Mutex::new(vec![]); use std::sync::atomic::Ordering::Relaxed;
        std::thread::scope(|s| { for _ in 0..2 { s.spawn(|| while !stop.load(Relaxed) { let o = t.run(&["compact", "d.glass"]); assert!(matches!(o.status.code(), Some(0 | 2)), "{}", text(&o.stderr)) }); }
            let v: Vec<_> = (0..3).map(|w| { let done = &done; s.spawn(move || for i in 0..12 { let n = format!("{w}-{i}"); t.put(&n, noise(100 * w + i, 20_000)); for _ in 0..40 { if t.run(&["add", "d.glass", &n]).status.success() { done.lock().unwrap().push(n); break } } }) }).collect(); let r: Vec<_> = v.into_iter().map(|v| v.join()).collect(); stop.store(true, Relaxed); for r in r { r.unwrap() } });
        let done = done.into_inner().unwrap(); println!("{}: {} added", t.0.display(), done.len()); t.ok(&["verify", "d.glass"]); let ls = t.ok(&["ls", "d.glass"]); for n in &done { assert!(ls.lines().any(|l| l == n), "{}: add said that {n} is in the archive, and it is not", t.0.display()) } assert!(done.len() > 10, "{}: {}", t.0.display(), done.len());
    }
}
/// Killed at any moment while it makes an archive small, on every kind of disk: the archive is whole, with all that was in it, and the next run is not disturbed.
#[test] fn review_killed_on_other_disks() {
    let mut tops = vec![Dir::new("r-killed")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-killed"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); tops.push(Dir(d)) }
    for t in &tops { for i in 0..4 { t.put(&format!("d/{i}"), noise(i, 200_000)) } t.ok(&["pack", "d"]); let whole = fs::read(t.at("d.glass")).unwrap(); let (mut killed, mut ended, mut took, mut i) = ([0; 2], [0; 2], [Duration::from_millis(60); 2], 0);
        // as in `rounds`: on until each command was killed five times and came to its end once, so that the moments lie on both sides of it
        while i < 40 || i < 160 && (killed.iter().any(|&n| n < 5) || ended.contains(&0)) { let k = i as usize % 2; let wait = if i < 40 { Duration::from_micros(i * 1500) } else { took[k].mul_f64(i as f64 * 0.618034 % 1.0 * 1.2) }; fs::write(t.at("d.glass"), &whole).unwrap(); t.ok(&["rm", "d.glass", "3"]); let a: &[&str] = if i % 2 == 0 { &["compact", "d.glass"] } else { &["pack", "d", "--force"] }; let mut c = t.cmd(a).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(wait); let _ = c.kill(); if c.wait().unwrap().success() { ended[k] += 1 } else { killed[k] += 1; if ended[k] == 0 && i >= 40 { took[k] = took[k].mul_f64(1.1) } } t.ok(&["verify", "d.glass"]); let ls = t.ok(&["ls", "d.glass"]); assert!(ls.starts_with("0\n1\n2\n"), "{i} {ls}"); i += 1 }
        println!("{}: of {i} runs of compact and pack {killed:?} killed, {ended:?} at their end before; left: {:?}", t.0.display(), t.names(".")); assert!(!killed.contains(&0) && !ended.contains(&0), "{}: never at the right moment: {killed:?} killed, {ended:?} at their end before", t.0.display()); t.ok(&["compact", "d.glass"]); t.ok(&["verify", "d.glass"]); }
}
/// Extended attributes of NTFS, where the Linux inside Windows keeps permissions: the archive has them not, so such a file is kept, as on the other systems.
#[test] fn review_extended_attributes() {
    #[link(name = "ntdll")] extern "system" { fn NtSetEaFile(h: *mut std::ffi::c_void, io: *mut [usize; 2], b: *const u8, n: u32) -> i32; }
    let t = Dir::new("r-ea"); t.put("d/plain", "1\n"); t.put("d/marked", "2\n"); let mut b = vec![0u8; 5]; b.extend([6u8, 3, 0]); b.extend(b"MYNOTE\0abc"); b.resize(b.len().next_multiple_of(4), 0); let f = File::options().read(true).write(true).access_mode(0x10 | 0x8 | 0x10_0000).open(t.at("d/marked")).unwrap(); let r = unsafe { NtSetEaFile(std::os::windows::io::AsRawHandle::as_raw_handle(&f), &mut [0; 2], b.as_ptr(), b.len() as u32) }; assert_eq!(r, 0, "0x{r:x}"); drop(f);
    let o = t.run(&["pack", "d", "--delete-originals"]); assert!(t.at("d/marked").exists() && text(&o.stderr).contains("kept marked"), "={:?} {}", o.status.code(), text(&o.stderr));
}
/// Which letters are one is known by a table of the system. The disk has a table of its own: both have to say the same, or `unpack` stops at a name that it took for free, or leaves one out that is.
#[test] fn review_the_letters_of_each_disk() {
    let mut tops = vec![Dir::new("r-letters")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-letters"); clean(&d); fs::create_dir_all(&d).unwrap(); tops.push(Dir(d)) } let mut bad = vec![];
    let names: Vec<String> = (0x80..0x1_0000u32).filter_map(char::from_u32).filter(|c| c.to_uppercase().ne([*c]) || c.to_lowercase().ne([*c])).chain(['\u{1e9e}', '\u{df}', 'k', 's', 'i', '\u{10400}', '\u{10428}']).map(|c| c.to_string()).collect();
    for t in &tops { let d = t.at("all"); fs::create_dir_all(&d).unwrap(); let no: std::collections::HashSet<usize> = glasspack::os::refused(&d, &mut names.iter().enumerate().map(|(i, n)| (i, n.as_bytes(), false))).into_iter().map(|x| x.0).collect(); let (mut free, mut taken) = (vec![], vec![]);
        for (i, n) in names.iter().enumerate() { match File::create_new(d.join(n)) { Ok(_) => if no.contains(&i) { free.push(format!("{:x}", n.chars().next().unwrap() as u32)) }, Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => if !no.contains(&i) { taken.push(format!("{:x}", n.chars().next().unwrap() as u32)) }, Err(e) => panic!("{n:?} {e}") } }
        println!("{}: {} names, {} left out; free but left out: {} {:?}; taken but not seen: {} {:?}", t.0.display(), names.len(), no.len(), free.len(), &free[..free.len().min(20)], taken.len(), &taken[..taken.len().min(20)]); if free.len() + taken.len() > 0 { bad.push(t.0.display().to_string()) } } assert!(bad.is_empty(), "{bad:?}");
}
/// An archive by way of a link to it: the archive is changed and made small, and the link stays one.
#[test] fn review_an_archive_behind_a_link() {
    let t = Dir::new("r-behind"); t.put("d/a", "a\n"); t.put("e", "e\n"); t.put("deep/in/x", ""); t.ok(&["pack", "d", "-o", "deep/in/d.glass"]); symlink("deep/in/d.glass", t.at("l.glass")).unwrap(); t.ok(&["add", "l.glass", "e"]); t.ok(&["rm", "l.glass", "a"]); t.ok(&["compact", "l.glass"]); assert!(fs::symlink_metadata(t.at("l.glass")).unwrap().is_symlink()); assert_eq!(t.ok(&["ls", "deep/in/d.glass"]), "e\n"); assert_eq!(t.names("deep/in"), ["d.glass", "x"]);
}
/// Usual names with accents on a stick (FAT32): it takes some of them for the same as the one without. Both are there, or one is left out and named; the rest is unpacked.
#[test] fn review_accents_on_other_disks() {
    let mut bad = vec![]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-accents"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); let t = Dir(d);
        for (a, b) in [("a.txt", "\u{e1}.txt"), ("\u{c0}.txt", "\u{c1}.txt"), ("Abaco.txt", "\u{c1}baco.txt"), ("ano.csv", "a\u{f1}o.csv"), ("cote.log", "c\u{f4}t\u{e9}.log"), ("\u{c0}bc.txt", "\u{c1}bc.txt"), ("a longer name.txt", "\u{e1} longer name.txt")] { let f = |n: &'static str, c: &'static [u8]| (n.as_bytes(), 0o644, T, File_(c)); t.put("x.glass", made(&[f(a, b"1\n"), f(b, b"2\n"), f("z", b"3\n")]));
            let o = t.run(&["unpack", "x.glass", "-o", "o"]); let e = text(&o.stderr); let n = if t.at("o").exists() { t.names("o").len() } else { 0 }; if !(o.status.code() == Some(0) && n == 3 || o.status.code() == Some(1) && n == 2 && skipped(&e).len() == 1) { bad.push(format!("{top} {a} {b}: ={:?}, {n} files, {e}", o.status.code())) } clean(&t.at("o")) } } assert!(bad.is_empty(), "{bad:#?}");
}
/// A folder that tells `File` from `file` does not come back as one: its files are not deleted if `unpack` cannot bring back both.
#[test] fn review_originals_where_case_counts() {
    let t = Dir::new("r-both"); fs::create_dir(t.at("d")).unwrap(); if !t.shell(&format!("fsutil file setCaseSensitiveInfo \"{}\" enable", t.at("d").display())).status.success() { println!("no folders here that tell case apart: not tested"); return } t.put("d/File", "1\n"); t.put("d/file", "2\n"); assert_eq!(t.names("d").len(), 2);
    let o = t.run(&["pack", "d", "--delete-originals"]); if t.at("d/File").exists() && t.at("d/file").exists() { return } let u = t.run(&["unpack", "d.glass"]); assert_eq!((u.status.code(), t.names("d").len()), (Some(0), 2), "pack ={:?} {}, unpack: {}", o.status.code(), text(&o.stderr), text(&u.stderr));
}
/// `unpack` would make a link of a junction: with `--delete-originals` it stays, and why is said. No test noticed when that was not looked at.
#[test] fn review_a_junction_stays() {
    let t = Dir::new("r-jct"); t.put("out/x", "x\n"); t.put("d/f", "f\n"); t.junction("d/jump", "out"); let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); println!("{e}");
    assert!(fs::symlink_metadata(t.at("d/jump")).is_ok(), "it was deleted: ={:?} {e}", o.status.code()); assert!(e.contains("jump") && e.contains("a junction"), "{e}"); assert_eq!(t.get("out/x"), "x\n"); assert!(!t.at("d/f").exists());
}
/// A virus scanner or the search of Windows has the archive open for a moment, so that it cannot be replaced: that is waited for. No test noticed when it was not.
#[test] fn review_an_archive_that_is_held_for_a_moment() {
    let t = Dir::new("r-moment"); t.put("d/a", "a\n"); t.put("d/b", "b\n");
    for a in [&["compact", "d.glass"][..], &["pack", "d", "--force"]] { t.ok(&["pack", "d", "--force"]); t.ok(&["rm", "d.glass", "b"]); let f = File::options().read(true).share_mode(3).open(t.at("d.glass")).unwrap(); let wait = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(500)); drop(f) }); let o = t.run(a); wait.join().unwrap(); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); t.ok(&["verify", "d.glass"]); }
}
/// The last file cannot be put in its place: all is taken back, and files in two folders that this disk calls the same are not taken for those of somebody else. No test noticed when they were.
#[test] fn review_all_is_taken_back() {
    let t = Dir::new("r-undo"); t.put("x.glass", made(&[(b"LOGS/x", 0o644, T, File_(b"1\n")), (b"logs/y", 0o644, T, File_(b"2\n")), (b"z/f", 0o644, T, File_(b"3\n"))])); fs::create_dir_all(t.at("there/z")).unwrap(); let z = File::options().read(true).share_mode(1).custom_flags(0x0200_0000).open(t.at("there/z")).unwrap(); // as a program that looks at the folder: nothing can be put into it
    let o = t.run(&["unpack", "x.glass", "-o", "there"]); let e = text(&o.stderr); drop(z); let left: Vec<_> = fs::read_dir(t.at("there")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); assert!(o.status.code() == Some(2) && !e.contains("meanwhile") && left == ["z"], "={:?} {left:?} {e}", o.status.code());
}
/// The system deletes what is not complete however the program ends: on NTFS nothing is left, also when it is killed. No test noticed when it was.
#[test] fn review_nothing_is_left_on_ntfs() {
    let t = Dir::new("r-ntfs"); let top: Vec<u16> = t.0.display().to_string()[..2].encode_utf16().chain([92, 0]).collect(); let mut kind = [0u16; 32]; assert!(unsafe { windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW(top.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), kind.as_mut_ptr(), 32) } != 0); let kind = String::from_utf16_lossy(&kind); let kind = kind.trim_end_matches('\0'); if kind != "NTFS" { println!("{kind}, no NTFS: not tested"); return } let how = t.slowly(); let names = t.names("");
    let mut c = t.cmd(&[&["pack", "d"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_secs(2)); assert!(c.try_wait().unwrap().is_none(), "too quick for this test"); assert!(t.names("").iter().any(|n| n.starts_with("d.glass.partial-"))); c.kill().unwrap(); c.wait().unwrap(); std::thread::sleep(Duration::from_millis(500)); assert_eq!(t.names(""), names);
}
/// What reads a file must not go through a link that was put in its place a moment ago.
#[test] fn review_the_file_itself_is_opened() {
    let t = Dir::new("r-opened"); t.put("out/x", "x\n"); symlink("out/x", t.at("file")).unwrap(); symlink("out", t.at("folder")).unwrap(); t.junction("jump", "out"); assert!(glasspack::os::open_itself(&t.at("out/x")).is_ok()); for n in ["file", "folder", "jump"] { assert!(glasspack::os::open_itself(&t.at(n)).is_err(), "{n}") }
}
/// What Windows says when a disk cannot read a sector. No test noticed when it was not known.
#[test] fn review_errors_of_a_bad_disk() { for (n, bad) in [(23, true), (27, true), (1117, true), (2, false), (5, false), (32, false), (38, false)] { assert_eq!(glasspack::os::bad_spot(&std::io::Error::from_raw_os_error(n)), bad, "{n}") } }
/// A name for a new archive that Windows would change or take for something else: refused, and nothing is written. No test noticed when it was not.
#[test] fn review_names_for_a_new_archive() {
    let t = Dir::new("r-new"); t.put("d/a", "a\n"); let names = t.names(""); let mut bad = vec![];
    for n in ["x.glass.", "x.glass ", "x.glass:s", "con.glass", "nul", "aux.glass"] { for a in [&["pack", "d", "-o", n][..], &["pack", "d", "-o", n, "--force"]] { let o = t.run(a); let now = t.names(""); if o.status.code() != Some(2) || !text(&o.stderr).contains("error[name]") || now != names { bad.push(format!("{a:?} ={:?} {now:?} {}", o.status.code(), text(&o.stderr))) } } } assert!(bad.is_empty(), "{bad:#?}");
}
/// `<`, `>` and `"` are signs for patterns too when Windows looks for a file, though no name can have them: they lead to no file, and none is packed or deleted, and no archive changed, that was not named.
#[test] fn review_signs_that_name_nothing() {
    let t = Dir::new("r-signs"); t.put("new", "new\n"); let mut bad = vec![]; for typed in ["d/a<", "d/<", "d/ab>.txt", "d/ab\"txt", "d/>>>>>>>"] { t.put("d/abc.txt", "abc\n"); for more in [&[][..], &["--delete-originals"]] { let o = t.run(&[&["pack", typed, "-o", "x.glass"], more].concat()); if o.status.code() != Some(2) || !t.at("d/abc.txt").exists() || t.at("x.glass").exists() { bad.push(format!("{typed} {more:?}: ={:?}, the file is {}there; {}", o.status.code(), if t.at("d/abc.txt").exists() { "" } else { "not " }, text(&o.stderr))) } let _ = fs::remove_file(t.at("x.glass")); t.put("d/abc.txt", "abc\n"); } }
    t.ok(&["pack", "d", "-o", "one.glass"]); for a in ["<.glass", "on>.glass", "*.glass", "on?.glass"] { let o = t.run(&["add", a, "new"]); if t.ok(&["ls", "one.glass"]).contains("new") { bad.push(format!("add {a}: ={:?} changed one.glass", o.status.code())); t.ok(&["rm", "one.glass", "new"]); } } assert!(bad.is_empty(), "{bad:#?}");
}
/// Two folders `Sub` and `sub` in one that tells upper and lower case apart, each with a file `x`: in another place `unpack` makes only one of the files, so both stay, as `File` and `file` do.
#[test] fn review_folders_where_case_counts() {
    let mut bad = vec![]; for a in [&["d/Sub", "d/sub"][..], &["d/."], &["d"], &["d/.", "e"]] { let t = Dir::new("r-subs"); t.put("e", "e\n"); fs::create_dir(t.at("d")).unwrap(); if !t.shell(&format!("fsutil file setCaseSensitiveInfo \"{}\" enable", t.at("d").display())).status.success() { println!("no folders here that tell case apart: not tested"); return } t.put("d/Sub/x", "1\n"); t.put("d/sub/x", "2\n"); assert_eq!(t.names("d"), ["Sub", "sub"]);
        let o = t.run(&[&["pack"], a, &["-o", "x.glass", "--delete-originals"]].concat()); let mut have: Vec<String> = ["d/Sub/x", "d/sub/x"].iter().filter_map(|p| fs::read_to_string(t.at(p)).ok()).collect(); let kept = have.len(); let u = t.run(&["unpack", "x.glass"]); for p in ["x/Sub/x", "x/sub/x", "x/d/Sub/x", "x/d/sub/x"] { have.extend(fs::read_to_string(t.at(p))) } for s in ["1\n", "2\n"] { if !have.iter().any(|h| h == s) { bad.push(format!("{a:?}: pack ={:?}, {kept} kept, {s:?} is lost to unpack ={:?}: {} {}", o.status.code(), u.status.code(), text(&o.stderr), text(&u.stderr))) } } }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// Two files from two folders whose names are one on a disk that is no NTFS: what is left out by `unpack` is what is kept, also when the folder of the first input holds the other one of the two.
#[test] fn review_two_inputs_on_other_disks() {
    let mut bad = vec![]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-two"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); let t = Dir(d);
        let letters = ["\u{131}", "\u{130}", "i", "\u{df}", "\u{1e9e}", "\u{c1}", "\u{c0}", "a", "\u{e1}", "\u{3c3}", "\u{3c2}"]; let all = letters.iter().flat_map(|a| letters.iter().map(move |b| (a, b))).filter(|x| x.0 != x.1).flat_map(|(a, b)| ["", ".txt"].map(|e| (format!("{a}{e}"), format!("{b}{e}")))).collect::<Vec<_>>();
        for (a, b) in &all { t.put(&format!("one/{a}"), "1\n"); t.put(&format!("two/{b}"), "2\n"); let (p, q) = (format!("one/{a}"), format!("two/{b}")); t.put("one/0", "0\n"); /* the first in the archive: its folder is the one that is asked */ for f in [&p, &q, "one/0"] { sys::long_ago(t.at(f)) } let o = t.run(&["pack", "one/0", &p, &q, "-o", "x.glass", "--delete-originals"]); let mut have: Vec<String> = [&p, &q].iter().filter_map(|p| fs::read_to_string(t.at(p)).ok()).collect(); let u = t.run(&["unpack", "x.glass", "-o", "o"]); if t.at("o").exists() { for n in t.names("o") { have.push(t.get(&format!("o/{n}"))) } }
            for s in ["1\n", "2\n"] { if !have.iter().any(|h| h == s) { bad.push(format!("{p} {q}: pack ={:?}, {s:?} was deleted and does not come back ={:?}: {} {}", o.status.code(), u.status.code(), text(&o.stderr), text(&u.stderr))) } } for k in ["one", "two", "o"] { clean(&t.at(k)) } let _ = fs::remove_file(t.at("x.glass")); } }
    assert!(bad.is_empty(), "{} of them: {:#?}", bad.len(), &bad[..bad.len().min(8)]);
}
/// With several archives in the folder a pattern in place of the archive changes none of them, and deletes nothing.
#[test] fn review_a_pattern_is_no_archive() {
    let t = Dir::new("r-which"); t.put("new", "new\n"); t.put("d/a", "a\n"); for n in ["one", "two"] { t.ok(&["pack", "d", "-o", &format!("{n}.glass")]); } let mut bad = vec![];
    for cmd in ["add", "rm", "compact"] { for p in ["*.glass", "<.glass", "???.glass"] { t.put("new", "new\n"); let before = [fs::read(t.at("one.glass")).unwrap(), fs::read(t.at("two.glass")).unwrap()]; let o = t.run(&match cmd { "add" => vec!["add", p, "new", "--delete-originals"], "rm" => vec!["rm", p, "a"], _ => vec!["compact", p] }); let now = [fs::read(t.at("one.glass")).unwrap(), fs::read(t.at("two.glass")).unwrap()]; if o.status.success() || now != before || !t.at("new").exists() { bad.push(format!("{cmd} {p}: ={:?}, changed: {:?}, new is {}there {}", o.status.code(), [now[0] != before[0], now[1] != before[1]], if t.at("new").exists() { "" } else { "not " }, text(&o.stderr))) } } } assert!(bad.is_empty(), "{bad:#?}");
}
/// An archive from Linux that is changed here: Windows knows only whether a file may be written, and says of `0600` and of `0644` that they are the same. So what the archive knows of a file and a folder stays: a key stays its owner's,
/// a script can still be run, and a folder that only got one more file is not opened to everybody.
#[test] fn review_permissions_from_elsewhere_stay() {
    let t = Dir::new("r-modes"); let modes = |t: &Dir| { let p = forge::Parts::of(&fs::read(t.at("x.glass")).unwrap()); let mut v: Vec<(String, u64)> = p.names().into_iter().map(|n| String::from_utf8(n).unwrap()).zip(p.modes()).filter(|x| x.0 != "d/new").collect(); v.sort(); v };
    t.put("x.glass", made(&[(b"d", 0o700, T, Folder), (b"d/key", 0o600, T, File_(b"key\n")), (b"d/run.sh", 0o755, T, File_(b"run\n")), (b"d/same", 0o640, T, File_(b"same\n"))])); let first = modes(&t); t.ok(&["unpack", "x.glass", "-o", "o"]);
    t.put("o/d/new", "new\n"); t.ok(&["add", "x.glass", "o/."]); let after_new = modes(&t); for f in ["key", "run.sh"] { t.put(&format!("o/d/{f}"), "changed\n") } t.ok(&["add", "x.glass", "o/.", "--force"]); let after_changes = modes(&t);
    let show = |v: &[(String, u64)]| v.iter().map(|(n, m)| format!("{n} {m:o}")).collect::<Vec<_>>().join(", "); assert!(first == after_new && first == after_changes, "at first: {}\none file more: {}\ntwo files changed: {}", show(&first), show(&after_new), show(&after_changes));
}

/// The counter of the system for all its disks, in bytes read; and the same once nobody else reads: without that a plain `pack` once had 109 MB. If it does not get quiet in half a minute, `loud` says so.
fn from_disks() -> u64 { let o = Command::new("powershell").args(["-NoProfile", "-Command", "(Get-CimInstance Win32_PerfRawData_PerfDisk_PhysicalDisk -Filter \"Name='_Total'\").DiskReadBytesPersec"]).output().unwrap(); text(&o.stdout).trim().parse().unwrap_or_else(|_| panic!("{}{}", text(&o.stdout), text(&o.stderr))) }
fn once_quiet(loud: &Cell<bool>) -> u64 { let mut n = from_disks(); for _ in 0..30 { std::thread::sleep(Duration::from_secs(1)); let m = from_disks(); if m - n < 1 << 20 { return from_disks() } n = m } loud.set(true); n }
/// MB read from the disk by a plain `pack`, one with `--verify` and one with `--delete-originals`, for a file that holds `noise` twice. The archive has it once: so reading the archive costs `size`, the size of `noise` in MB, and reading the source instead would cost twice that.
/// The source is read just before each, so that it comes from the memory. It is no measurement if the plain one read much all the same, or somebody else did, or one of the others read clearly more than the archive: then all again, and after five times it is red. One that read less than the archive is not measured again: that is the fault.
fn read_back(t: &Dir, noise: &[u8], size: u64) -> (u64, u64, u64, String) {
    use std::io::Write; let mut all = vec![];
    for _ in 0..5 {
        let loud = Cell::new(false); fs::create_dir_all(t.at("d")).unwrap(); { let mut f = File::create(t.at("d/a.bin")).unwrap(); for _ in 0..2 { f.write_all(noise).unwrap() } }
        let run = |a: &[&str], made: &str| { let _ = fs::remove_file(t.at("p.glass")); { let mut f = File::open(t.at("d/a.bin")).unwrap(); let mut b = vec![0; 1 << 20]; while f.read(&mut b).unwrap() > 0 {} } let n = once_quiet(&loud); t.ok(a); let n = (from_disks() - n) >> 20; let len = fs::metadata(t.at(made)).unwrap().len() >> 20; assert!((size..size * 5 / 4).contains(&len), "the archive has {len} MB"); n };
        let _ = (fs::remove_file(t.at("v.glass")), fs::remove_file(t.at("d.glass"))); let (plain, verified, deleted) = (run(&["pack", "d", "-o", "p.glass"], "p.glass"), run(&["pack", "d", "-o", "v.glass", "--verify"], "v.glass"), run(&["pack", "d", "--delete-originals"], "d.glass"));
        all.push(format!("MB read from the disk: pack {plain}, with --verify {verified}, with --delete-originals {deleted}{}", if loud.get() { ", while others read too" } else { "" })); println!("{}", all.last().unwrap()); assert!(!t.at("d").exists());
        if !loud.get() && plain < size / 5 && verified.max(deleted) < plain + size * 3 / 2 { return (plain, verified, deleted, all.join("\n")) }
    }
    panic!("no measurement in five: the source, or something else, was read from the disk too:\n{}", all.join("\n"))
}
/// `pack --verify` and `--delete-originals` promise to read the new archive back from the disk. The counter of the system says how much was read from the disks: what comes from the memory of the system does not count.
/// It only forgets a file when nobody has it open in the usual way, and the program itself still has: so it is read past that memory. Before, 0 to 33 MB of 256 came from the disk.
#[test] fn the_new_archive_is_read_from_the_disk() {
    const MB: u64 = 1 << 20; alone(); let t = Dir::new("from-disk"); let mut x = 9u64; let noise: Vec<u8> = (0..256 * MB / 8).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect(); let (plain, verified, deleted, said) = read_back(&t, &noise, 256);
    // that the counter sees such reading at all: the archive once more, past the memory of the system
    let n = once_quiet(&Cell::new(false)); { let mut f = fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(t.at("v.glass")).unwrap(); let mut b = vec![0u8; 2 << 20]; let k = b.as_ptr().align_offset(4096); while f.read(&mut b[k..k + (1 << 20)]).unwrap() == 1 << 20 {} } let past = (from_disks() - n) / MB;
    let said = format!("{said}; the archive past the memory {past}"); println!("{said}"); assert!(past > 200, "the counter is of no use here: {said}"); assert!(verified > plain + 200 && deleted > plain + 200, "{said}");
}
/// 69. The same in a folder that Windows compresses (`compact /c`, or "Compress contents" in its properties): the new archive is made compressed there, and Windows reads such a file through its memory whatever the handle asks for: 0 to 1 MB of 128 came from the disk, so a disk that wrote something else is not noticed, and the originals are deleted after that.
#[test] fn the_new_archive_is_read_from_the_disk_in_a_compressed_folder() {
    const MB: u64 = 1 << 20; alone(); let t = Dir::new("from-disk-compressed"); let mut x = 11u64; let noise: Vec<u8> = (0..128 * MB / 8).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect(); let o = Command::new("compact").arg("/c").arg(&t.0).output().unwrap(); assert!(o.status.success(), "{}", text(&o.stdout));
    // Windows itself reads and writes such files again for a while: each measurement waits until the disk is quiet. First what both options read the archive with, and then the program
    let f = File::options().read(true).write(true).create_new(true).open(t.at("f")).unwrap(); { use std::io::Write; (&f).write_all(&noise).unwrap() } glasspack::os::sync(&f).unwrap(); let n = once_quiet(&Cell::new(false)); let g = glasspack::os::from_disk(&f).unwrap(); let mut b = vec![0; 1 << 20]; for k in 0..128 { glasspack::os::At::read_exact_at(&g, &mut b, k * MB).unwrap(); assert!(b == noise[(k * MB) as usize..][..1 << 20]) } let read = (from_disks() - n) / MB; drop((f, g)); fs::remove_file(t.at("f")).unwrap();
    let (_, verified, deleted, said) = read_back(&t, &noise, 128); let said = format!("in a compressed folder {read} of 128 MB of a new file came from the disk; {said}"); println!("{said}"); assert!(read > 100 && verified > 100 && deleted > 100, "{said}");
}
/// 69. A new archive is not compressed in such a folder, whoever makes it; what is unpacked there is, as the user set it. An archive that is compressed already stays so when something is added to it: then the check goes on, and says that it could not look at the disk.
#[test] fn a_compressed_folder_and_a_compressed_archive() {
    let t = Dir::new("compressed"); let compact = |p: &Path| { let o = Command::new("compact").arg("/c").arg(p).output().unwrap(); assert!(o.status.success(), "{}", text(&o.stdout)) }; let packed = |p: &str| fs::metadata(t.at(p)).unwrap().file_attributes() & 0x800 != 0; let note = "could not be read from the disk itself";
    compact(&t.0); t.put("d/a.log", "a line\n".repeat(9000)); assert!(packed("d/a.log"), "the folder does not compress"); let says = |a: &[&str]| { let o = t.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stderr).to_string() };
    assert!(!says(&["pack", "d", "--verify"]).contains(note)); t.ok(&["pack", "d", "-o", "e.glass"]); t.ok(&["merge", "d.glass", "e.glass", "-o", "m.glass"]); t.ok(&["compact", "d.glass", "-o", "c.glass"]); for a in ["d.glass", "e.glass", "m.glass", "c.glass"] { assert!(!packed(a), "{a}") } t.ok(&["unpack", "d.glass", "-o", "u"]); assert!(packed("u/a.log"));
    t.put("n/new.log", "new\n"); assert!(!says(&["add", "d.glass", "n/new.log", "--delete-originals"]).contains(note) && !t.at("n/new.log").exists()); compact(&t.at("d.glass")); assert!(packed("d.glass")); t.put("n/more.log", "more\n"); let e = says(&["add", "d.glass", "n/more.log", "--delete-originals"]); assert!(e.matches(note).count() == 1 && !t.at("n/more.log").exists() && packed("d.glass"), "{e}");
}
/// The repair for it could be taken out, and no test failed. A pattern is given to the program as it was typed: with an archive and a folder before it, it is a wrong command, whether it fits something or not.
#[test] fn verify_with_a_pattern() {
    let t = Dir::new("verify-pattern"); t.put("d/x", "x\n"); t.ok(&["pack", "d"]); t.ok(&["pack", "d", "-o", "a.glass"]); t.put("one.log", "1\n");
    for a in [["verify", "a.glass", "d", "*.log"], ["verify", "a.glass", "d", "*.none"]] { assert!(t.says(&a, 2).contains("error[usage]"), "{a:?}") } let e = t.says(&["verify", "a.glass", "d*"], 2); assert!(e.contains("error[usage]"), "{e}"); assert!(t.ok(&["verify", "*.glass"]).contains("all 2 archives are ok"));
}

// ---- The fifth hostile review: found in the repairs of 61 to 70

/// 75. On FAT32 and exFAT, and on the ReFS of Server 2022 (not on that of 2025), the time of a file moves only when the program that writes to it closes it. A program that keeps its file open and writes over a part of it leaves size and times as they were, and the stamp of `held` is the same:
/// `--delete-originals` deletes the file with "compared with the archive", exit code 0, though the archive has it as it was before; `pack --verify` calls it the same as the original. On NTFS the time moves with each write.
/// The program here lets others delete its file, as those in Rust and Java do; the file of one that does not cannot be deleted, but it is called the same.
#[test] fn review_a_program_that_keeps_its_file_open() {
    let mut tops = vec![Dir::new("r-open")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-open"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); tops.push(Dir(d)) } let mut bad = vec![];
    let big: Vec<String> = (0..4).map(|i| noise(i, 12 << 20)).collect(); const NAMES: [&str; 5] = ["a.txt", "z0.txt", "z1.txt", "z2.txt", "z3.txt"]; use std::os::windows::fs::FileExt;
    for t in &tops { for verify in [false, true] {
        let mut took = Duration::from_millis(if verify { 1500 } else { 300 });
        rounds(&format!("{} verify {verify}", t.0.display()), (15, 5, 60), &mut bad, |r, told| { let k = r as usize % 5; // one file in each round: one that is written to before it is compared stops everything
            clean(&t.at("d")); t.put("d/a.txt", "old content\n"); t.put("d/b.txt", "b\n"); for (i, b) in big.iter().enumerate() { t.put(&format!("d/z{i}.txt"), b) } let _ = fs::remove_file(t.at("x.glass")); if !verify { t.ok(&["pack", "d", "-o", "x.glass"]); }
            let open: Vec<File> = NAMES.iter().map(|n| File::options().read(true).write(true).open(t.at("d").join(n)).unwrap()).collect(); let (dup, paths, b): (Vec<File>, Vec<PathBuf>, PathBuf) = (open.iter().map(|f| f.try_clone().unwrap()).collect(), NAMES.iter().map(|n| t.at("d").join(n)).collect(), t.at("d/b.txt"));
            let wait = told.unwrap_or(took.mul_f64(if verify { 0.55 } else { 0.2 } + if verify { 0.027 } else { 0.047 } * r as f64));
            // the program writes; a moment later the file can still be opened, so that was before it was deleted; then another file gets a line, and if `--verify` tells that, its last look came after all this
            let w = std::thread::spawn(move || { std::thread::sleep(wait); dup[k].seek_write(b"NEW", 0).unwrap(); std::thread::sleep(Duration::from_millis(3)); let there: Vec<bool> = paths.iter().map(|p| File::open(p).is_ok()).collect(); if verify { let _ = File::options().append(true).open(&b).and_then(|mut f| std::io::Write::write_all(&mut f, b"more\n")); } there });
            let start = std::time::Instant::now(); let o = t.run(if verify { &["pack", "d", "-o", "x.glass", "--verify", "-j", "1"] } else { &["add", "x.glass", "d/.", "--delete-originals", "-j", "1"] }); took = start.elapsed(); let there = w.join().unwrap(); let e = text(&o.stderr) + &text(&o.stdout); if verify && !e.contains("b.txt is longer") { return (wait, if o.status.code() == Some(2) { Early("while it was packed") } else { Late("too late") }) }
            let (n, there) = (NAMES[k], there[k]); if !there { return (wait, Late("already deleted")) } let mut now = [0; 3]; open[k].seek_read(&mut now, 0).unwrap(); drop(open); // a deleted file that somebody has open still stands in the folder on these disks
            if &now != b"NEW" { return (wait, Late("not written")) } if t.run(&["cat", "x.glass", n]).stdout.starts_with(b"NEW") { return (wait, Early("before it was packed")) }
            (wait, if if verify { !e.contains(n) } else { !t.at("d").join(n).exists() } { Lost(format!("{n} {}: {:?} {e}", if verify { "called the same" } else { "deleted, and not in the archive" }, o.status.code())) } else { Noticed })
        });
    } }
    for t in &tops[1..] { clean(&t.0) } assert!(bad.is_empty(), "written to while it was compared, and not noticed:\n{}", bad.join("\n"));
}
/// 75. A file that another program has open to write is not deleted and does not count as "the same", though nothing was written: nobody knows what is in it next. The others are deleted, and compared, as always. Who only reads is no reason.
#[test] fn a_file_that_another_program_has_open_to_write() {
    let t = Dir::new("in-use"); for n in ["a.log", "b.log", "c.log"] { t.put(&format!("d/{n}"), format!("{n}\n")) } t.ok(&["pack", "d", "-o", "x.glass"]); let f = File::options().append(true).open(t.at("d/a.log")).unwrap(); let _reads = File::open(t.at("d/b.log")).unwrap();
    let o = t.run(&["pack", "d", "--verify"]); let (o, e, c) = (text(&o.stdout), text(&o.stderr), o.status.code()); assert!(c == Some(0) && o.contains("2 files are the same as the originals; 1 more, but another program has it open to write") && e.contains("a.log was the same, but another program has it open to write") && !e.contains("b.log"), "{c:?} {o}{e}");
    let o = t.run(&["pack", "d", "-o", "j.glass", "--verify", "--json"]); assert!(text(&o.stdout).contains("\"verified\":2,\"in_use\":1"), "{}", text(&o.stdout));
    let o = t.run(&["add", "x.glass", "d/.", "--delete-originals"]); let e = text(&o.stderr); assert!(o.status.code() == Some(1) && e.contains("kept a.log: another program has it open to write"), "{:?} {e}", o.status); assert_eq!(t.get("d/a.log"), "a.log\n"); assert!(!t.at("d/c.log").exists(), "{e}");
    drop(f); t.ok(&["add", "x.glass", "d/.", "--delete-originals"]); assert!(!t.at("d/a.log").exists());
}
/// 82. After the comparison a program opens a file for itself alone (share mode 0), and in every other round writes over it at the same length. Nobody can open the file then, so the last look comes from outside, and on FAT32 and exFAT the time moves only when that program closes it: the file was "the same" without a word. `a.txt` gets a line after that, and is looked at first: if that is noticed, the other one was open by the last look. `GLASS_DISKS` as in `n19_other_disks`.
#[test] fn a_file_that_another_program_opens_for_itself_alone() {
    let mut tops = vec![Dir::new("alone")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-alone"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); tops.push(Dir(d)) } let mut bad = vec![];
    for t in &tops { for i in 0..4 { t.put(&format!("d/z{i}.txt"), noise(i, 12 << 20)) } for a in [&["pack", "d", "-o", "x.glass", "--verify", "--force", "-j", "1"][..], &["verify", "x.glass", "d", "-j", "1"]] {
        let fresh = || { t.put("d/a.txt", "a\n"); t.put("d/b.txt", "old\n"); for n in ["a", "b"] { sys::long_ago(t.at(&format!("d/{n}.txt"))) } }; fresh(); t.ok(&["pack", "d", "-o", "x.glass", "--force"]); let start = std::time::Instant::now(); t.ok(a); let mut took = start.elapsed();
        rounds(&format!("{} {}", t.0.display(), a[0]), (10, 10, 64), &mut bad, |r, told| {
            fresh(); if a[0] == "verify" { t.ok(&["pack", "d", "-o", "x.glass", "--force"]); } let (pa, pb, wait) = (t.at("d/a.txt"), t.at("d/b.txt"), told.unwrap_or(took.mul_f64(if a[0] == "pack" { 0.6 } else { 0.2 } + 0.04 * r as f64))); let (end, ended) = std::sync::mpsc::channel::<()>();
            let w = std::thread::spawn(move || { std::thread::sleep(wait); let Ok(mut f) = File::options().read(true).write(true).share_mode(0).open(&pb) else { return }; if r % 2 == 1 { std::io::Write::write_all(&mut f, b"NEW\n").unwrap() } let _ = File::options().append(true).open(&pa).and_then(|mut f| std::io::Write::write_all(&mut f, b"more\n")); let _ = ended.recv(); });
            let start = std::time::Instant::now(); let o = t.run(a); took = start.elapsed(); drop(end); w.join().unwrap(); let e = text(&o.stderr) + &text(&o.stdout);
            (wait, if e.contains("b.txt could not be read") || o.status.code() == Some(2) { Early("before it was compared") } else if !e.contains("a.txt") { Late("too late") } else if !e.contains("b.txt") || o.status.code() != Some(1) { Lost(format!("{:?} {e}", o.status.code())) } else { Noticed })
        });
    } }
    for t in &tops[1..] { clean(&t.0) } assert!(bad.is_empty(), "open for another program alone by the last look, and called the same:\n{}", bad.join("\n"));
}
/// 74, on real disks: FAT32 and exFAT count times in steps of 2 s. A program opens a file, writes over it at the same length and closes it, after it was compared, and in the same step in which it had been written before: that has to be named. `GLASS_DISKS` as in `n19_other_disks`.
#[test] fn written_to_twice_in_one_step() {
    let mut bad = vec![]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) {
        let d = PathBuf::from(top).join("glass-step"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); let t = Dir(d); for i in 0..4 { t.put(&format!("d/z{i}.txt"), noise(i, 12 << 20)) } t.put("d/a.txt", "old\n"); t.put("d/b.txt", "b\n"); std::thread::sleep(Duration::from_millis(4100));
        let pack = || t.run(&["pack", "d", "-o", "x.glass", "--verify", "--force", "-j", "1"]); let start = std::time::Instant::now(); assert_eq!(pack().status.code(), Some(0)); let mut quick = start.elapsed();
        rounds(top, (24, 5, 70), &mut bad, |r, told| {
            let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 2000; while now() > 60 { std::thread::sleep(Duration::from_millis(5)) } t.put("d/a.txt", "old\n"); t.put("d/b.txt", "b\n"); let (a, b) = (t.at("d/a.txt"), t.at("d/b.txt"));
            // the first ten come in the step, and before the comparison if `glass` waits for its end; the others right after it, while it compares; `b.txt` as in the test above: only if its line was seen the last look came after all this
            let wait = told.unwrap_or(if r < 10 { quick.mul_f64(0.5 + 0.045 * r as f64) } else { Duration::from_millis(2010 + 25 * (r as u64 - 10)) }); let w = std::thread::spawn(move || { std::thread::sleep(wait); let _ = File::options().write(true).open(&a).and_then(|mut f| std::io::Write::write_all(&mut f, b"NEW\n")); let _ = File::options().append(true).open(&b).and_then(|mut f| std::io::Write::write_all(&mut f, b"more\n")); });
            let start = std::time::Instant::now(); let o = pack(); let ran = start.elapsed(); w.join().unwrap(); let e = text(&o.stderr) + &text(&o.stdout); if o.status.code() == Some(2) { return (wait, Early("before it was compared")) } if ran.as_millis() < 2000 { quick = ran } // one that waited for the end of the step takes longer
            if !e.contains("b.txt is longer") { return (wait, Late("too late")) } if t.run(&["cat", "x.glass", "a.txt"]).stdout.starts_with(b"NEW") { return (wait, Early("before it was packed")) } (wait, if !e.contains("a.txt") { Lost(format!("{:?} {e}", o.status.code())) } else { Noticed })
        });
        clean(&t.0);
    }
    assert!(bad.is_empty(), "written to after it was compared, and called the same:\n{}", bad.join("\n"));
}
/// 77 on Windows: a program has a file open and mapped, and wrote to it; it writes through the map once more after the comparison, and lets go of both before the last look. `GLASS_DISKS` as in `n19_other_disks`.
#[test] fn review_a_map_that_is_gone_at_the_last_look() {
    use std::os::windows::io::AsRawHandle; use windows_sys::Win32::{Foundation::CloseHandle, System::Memory::*};
    let mut tops = vec![Dir::new("r-map")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-map"); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); tops.push(Dir(d)) } let mut bad = vec![];
    for t in &tops {
        for i in 0..4 { t.put(&format!("d/z{i}.txt"), noise(i, 12 << 20)) } let mut took = Duration::from_millis(1500);
        rounds(&t.0.display().to_string(), (20, 5, 70), &mut bad, |r, told| {
            t.put("d/a.txt", "old content\n"); t.put("d/b.txt", "b\n"); let _ = fs::remove_file(t.at("x.glass")); let f = File::options().read(true).write(true).open(t.at("d/a.txt")).unwrap();
            let at = unsafe { let m = CreateFileMappingW(f.as_raw_handle() as _, std::ptr::null(), PAGE_READWRITE, 0, 0, std::ptr::null()); assert!(!m.is_null(), "{}", std::io::Error::last_os_error()); let v = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, 0); CloseHandle(m); assert!(!v.Value.is_null()); v.Value as usize };
            let write = |at: usize, s: &[u8; 3]| unsafe { for (k, c) in s.iter().enumerate() { ((at + k) as *mut u8).write_volatile(*c) } }; write(at, b"old"); let b = t.at("d/b.txt"); let wait = told.unwrap_or(took.mul_f64(0.5 + 0.025 * r as f64));
            let w = std::thread::spawn(move || { std::thread::sleep(wait); write(at, b"NEW"); unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: at as _ }); } drop(f); let _ = File::options().append(true).open(&b).and_then(|mut f| std::io::Write::write_all(&mut f, b"more\n")); });
            let start = std::time::Instant::now(); let o = t.run(&["pack", "d", "-o", "x.glass", "--verify", "-j", "1"]); took = start.elapsed(); w.join().unwrap(); let e = text(&o.stderr) + &text(&o.stdout); if o.status.code() == Some(2) { return (wait, Early("before it was compared")) }
            if !e.contains("b.txt is longer") { return (wait, Late("too late")) } if t.run(&["cat", "x.glass", "a.txt"]).stdout.starts_with(b"NEW") { return (wait, Early("before it was packed")) } (wait, if !e.contains("a.txt") { Lost(format!("{:?} {e}", o.status.code())) } else { Noticed })
        });
    }
    for t in &tops[1..] { clean(&t.0) } assert!(bad.is_empty(), "written to through a map after it was compared, and called the same:\n{}", bad.join("\n"));
}
/// The rule of `held::before`: once the time of a file is 30 ms old, another write moves it, whatever the disk counts in and however slowly the clock ticks (15.6 ms on many machines). On FAT32 and exFAT the time is that at which the step of 2 s ends. `GLASS_DISKS` as in `n19_other_disks`.
#[test] fn review_a_write_30_ms_later_moves_the_time() {
    use std::time::{SystemTime, UNIX_EPOCH}; let mut tops = vec![Dir::new("r-tick")]; for top in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = PathBuf::from(top).join("glass-tick"); clean(&d); fs::create_dir_all(&d).unwrap(); tops.push(Dir(d)) } let mut bad = vec![];
    let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64; let time = |p: &Path| { let (s, n) = glasspack::os::mtime(&fs::metadata(p).unwrap()); s * 1_000_000_000 + n as i64 };
    for t in &tops {
        let p = t.at("a.txt"); let (mut same, mut n, mut near, mut soon, mut ahead) = (0, 0, 0, 0, i64::MIN); let start = std::time::Instant::now();
        while n < 200 && start.elapsed().as_secs() < if near < 5 { 60 } else { 25 } { // near: that write was over before the time was 100 ms old; one that comes much later moves it anyway, and tells nothing
            std::thread::sleep(Duration::from_micros(n * 7919 % 20_000)); let before = now(); fs::write(&p, "old").unwrap(); let a = time(&p); ahead = ahead.max(a - before); fs::write(&p, "mid").unwrap(); soon += (time(&p) == a) as u32; let a = time(&p);
            while now() - a < 30_000_000 { std::thread::sleep(Duration::from_millis(1)) } fs::write(&p, "new").unwrap(); near += (now() - a < 100_000_000) as u32; same += (time(&p) == a) as u32; n += 1;
        }
        println!("{}: {same} of {n} writes after 30 ms left the time as it was, {near} of them came before 100 ms; {soon} of {n} right after the first; the time is up to {:.1} ms ahead", t.0.display(), ahead as f64 / 1e6); if same > 0 { bad.push(format!("{}: {same} of {n} left the time as it was", t.0.display())) } if near == 0 { bad.push(format!("{}: never at the right moment, in {n} rounds", t.0.display())) }
    }
    for t in &tops[1..] { clean(&t.0) } assert!(bad.is_empty(), "{bad:?}");
}
