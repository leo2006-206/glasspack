//! What later versions of glasspack may write, and what earlier ones wrote: archives with parts that this one does not know, and saved ones that every version must open.
mod forge;
mod sys;
use sys::Command;
use forge::{forge, Parts};
use std::{fs, path::{Path, PathBuf}, process::Stdio};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("future-{name}")); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn get(&self, p: &str) -> Vec<u8> { fs::read(self.at(p)).unwrap() }
    fn run(&self, a: &[&str]) -> (i32, String, String) {
        let o = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())).args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()).output().unwrap(); (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    }
    fn ok(&self, a: &[&str]) -> (String, String) { let (c, o, e) = self.run(a); assert_eq!(c, 0, "{a:?} {o} {e}"); (o, e) }
    /// The command fails with this error, and says to update if the code is newer.
    fn err(&self, a: &[&str], code: &str) -> String { let (c, o, e) = self.run(a); assert!(c == 2 && e.contains(&format!("error[{code}]")), "{a:?} ={c} {o} {e}"); assert!((code == "newer") == e.contains("update glasspack"), "{a:?} {e}"); e }
}
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
/// `d.glass` with three files, one of them added later.
fn project(name: &str) -> Dir { let t = Dir::new(name); t.put("d/a.txt", "a text\n".repeat(50)); t.put("d/b.csv", (0..3000).map(|i| format!("{i},{}\n", i * i)).collect::<String>()); t.put("c.log", (0..3000).map(|i| format!("line {i} ok\n")).collect::<String>()); t.put("new.txt", "new\n"); t.ok(&["pack", "d"]); t.ok(&["add", "d.glass", "c.log"]); t }
fn extras(b: &[u8]) -> Vec<u8> { Parts::of(b).streams[forge::EXTRAS].clone() }

/// Each mark with each command: what is read, what is refused, what is copied and what is left out.
#[test] fn marks() {
    let t = project("marks"); let old = t.get("d.glass"); let list = t.ok(&["ls", "d.glass"]).0; t.ok(&["pack", "new.txt", "-o", "o.glass"]);
    for mark in [0, 1, 2, 3, 4, 200] {
        let x = forge(&old, &[&format!("extra:7:{mark}:20")]); let read: &[&[&str]] = &[&["ls", "x.glass"], &["cat", "x.glass", "a.txt"], &["grep", "ok", "x.glass"], &["unpack", "x.glass", "-o", "out"], &["verify", "x.glass"], &["info", "x.glass"], &["query", "x.glass", "*.csv"]];
        for a in read { t.put("x.glass", &x); let _ = fs::remove_dir_all(t.at("out")); if mark > 2 { let e = t.err(a, "newer"); assert!(e.contains("number 7"), "{e}"); assert!(!t.at("out").exists()) } else { let (o, e) = t.ok(a); assert_eq!(e.contains("1 part that this glasspack does not know (number 7)"), matches!(a[0], "verify" | "info"), "{mark} {a:?} {e}"); if a[0] == "ls" { assert_eq!(o, list) } } }
        for a in [&["add", "x.glass", "new.txt"][..], &["rm", "x.glass", "a.txt"], &["compact", "x.glass"], &["compact", "x.glass", "-o", "y.glass"], &["merge", "x.glass", "o.glass", "-o", "y.glass"]] {
            t.put("x.glass", &x); let _ = fs::remove_file(t.at("y.glass")); if mark > 1 { t.err(a, "newer"); assert!(t.get("x.glass") == x && !t.at("y.glass").exists(), "{a:?}"); continue }
            t.ok(a); let to = if t.at("y.glass").exists() { "y.glass" } else { "x.glass" }; let got = extras(&t.get(to)); assert_eq!(got, if mark == 1 { extras(&x) } else { vec![] }, "{mark} {a:?}"); assert!(t.ok(&["verify", to]).1.contains("does not know") == (mark == 1));
            // the second copy has them too
            let mut b = t.get(to); let n = b.len(); b[n - 60] ^= 1; t.put("x.glass", b); assert!(t.ok(&["info", "x.glass"]).1.contains("does not know") == (mark == 1), "{mark} {a:?}");
        }
        // what replaces the archive as a whole asks nobody, but says what cannot be known
        t.put("x.glass", &x); let e = t.ok(&["pack", "new.txt", "-o", "x.glass", "--force"]).1; assert!(e.contains(if mark > 2 { "is not known" } else { "only in the archive that was replaced" }), "{mark} {e}"); assert!(extras(&t.get("x.glass")).is_empty());
    }
}
/// Among several archives the note stands with the name of the one that has it.
#[test] fn one_of_many() {
    let t = project("many"); t.put("x.glass", forge(&t.get("d.glass"), &["extra:7:1:20"])); let (o, e) = t.ok(&["verify", "d.glass", "x.glass"]); assert!(o.contains("all 2 archives are ok") && e.contains("x.glass: it holds 1 part that this glasspack does not know (number 7)") && e.lines().count() == 1, "{o}{e}");
}
/// `merge` keeps a part if all that have it have the same.
#[test] fn merged() {
    let t = project("merged"); t.ok(&["pack", "new.txt", "-o", "o.glass"]); let (a, b) = (t.get("d.glass"), t.get("o.glass"));
    for (x, y, left, note) in [(&["extra:7:1:20"][..], &["extra:7:1:20"][..], 1, false), (&["extra:7:1:20"], &["extra:7:1:21"], 0, true), (&["extra:7:1:20", "extra:9:1:3"], &["extra:7:1:21"], 1, true), (&["extra:3:1:4"], &["extra:9:1:3"], 2, false), (&["extra:3:0:4"], &["extra:3:1:4"], 1, false)] {
        t.put("a.glass", forge(&a, x)); t.put("b.glass", forge(&b, y)); let e = t.ok(&["merge", "a.glass", "b.glass", "-o", "m.glass", "--force"]).1; assert_eq!(e.contains("part 7 of the archives"), note, "{e}"); let e = t.ok(&["verify", "m.glass"]).1; assert_eq!(e.contains("does not know"), left > 0); if left > 0 { assert!(e.contains(&format!("holds {left} part")), "{e}") }
    }
}
/// Up to 1 MiB together, numbers that rise, and nothing beyond the end; everything else is damage.
#[test] fn limits_of_extras() {
    let t = project("limits"); let old = t.get("d.glass"); let most = (1 << 20) - 5; // number, mark and three bytes of length
    for (ops, good) in [(vec![format!("extra:7:1:{most}")], true), (vec![format!("extra:7:1:{}", most + 1)], false), (vec!["extra:7:0:0".into()], true), (vec!["extra:7:0:3".into(), "extra:8:1:3".into(), "extra:300:2:3".into()], true), (vec!["extra:7:0:3".into(), "extra:7:0:3".into()], false),
        (vec!["extra:7:0:3".into(), "extra:6:0:3".into()], false), (vec!["extra:0:0:3".into()], false), (vec!["raw:16:070005aabb".into()], false), (vec!["raw:16:07".into()], false), (vec!["raw:16:0700ffffffffffffffffff01".into()], false), (vec!["stream".into()], false), (vec!["raw:0:01020304".into()], false), (vec!["raw:9:00".into()], false), (vec!["raw:13:0161".into()], false)] {
        let x = forge(&old, &ops.iter().map(|s| &s[..]).collect::<Vec<_>>()); t.put("x.glass", &x); if good { t.ok(&["verify", "x.glass"]); t.ok(&["ls", "x.glass"]); if !ops.iter().any(|o| o.contains(":2:")) { t.ok(&["add", "x.glass", "new.txt"]); t.ok(&["verify", "x.glass"]); } } else { for a in [&["ls", "x.glass"][..], &["verify", "x.glass"], &["add", "x.glass", "new.txt"]] { t.err(a, "damaged"); } assert!(t.get("x.glass") == x) }
    }
}
/// An archive with such parts whose end is missing: the state before still has them.
#[test] fn cut_with_extras() {
    let t = project("cut"); t.put("x.glass", forge(&t.get("d.glass"), &["extra:7:1:20", "extra:9:0:20"])); let before = extras(&t.get("x.glass")); t.ok(&["add", "x.glass", "new.txt"]); let b = t.get("x.glass"); let kept = extras(&b); assert!(!kept.is_empty() && kept.len() < before.len());
    for cut in [1, 30, 57, 200] { t.put("x.glass", &b[..b.len() - cut]); t.err(&["add", "x.glass", "c.log"], "unfinished"); assert!(t.ok(&["ls", "x.glass"]).0.lines().count() == 3); t.ok(&["rm", "x.glass", "a.txt", "--drop-unfinished"]); assert_eq!(extras(&t.get("x.glass")), kept); t.ok(&["verify", "x.glass"]); }
}
/// All that a later version may do is called newer, never damaged; and what this one can read it gives back.
#[test] fn newer_not_damaged() {
    let t = project("newer"); let old = t.get("d.glass");
    for op in ["version:5", "version:9", "kind:18", "kind:7", "kind:15", "kind:255", "bigblock:32", "bigblock:17"] { let x = forge(&old, &[op]); t.put("x.glass", &x); for a in [&["ls", "x.glass"][..], &["cat", "x.glass", "a.txt"], &["verify", "x.glass"], &["unpack", "x.glass", "-o", "out"], &["add", "x.glass", "new.txt"], &["rm", "x.glass", "a.txt"], &["compact", "x.glass"], &["merge", "x.glass", "-o", "y.glass"], &["info", "x.glass"]] { t.err(a, "newer"); } assert!(t.get("x.glass") == x && !t.at("out").exists() && !t.at("y.glass").exists()) }
    // also if one bit of it is wrong, wherever the number stands twice
    let x = forge(&old, &["version:5"]); for i in [0, 3, 6, x.len() - 1] { let mut y = x.clone(); y[i] ^= 1; t.put("x.glass", y); let e = t.err(&["ls", "x.glass"], "newer"); assert!(!e.contains("damaged:"), "{e}") }
    // a block that only a later version can unpack costs its files, no others
    for k in 0..Parts::of(&old).blocks().len() { t.put("x.glass", forge(&old, &[&format!("step:{k}")])); let (c, o, e) = t.run(&["verify", "x.glass"]); assert!(c == 2 && e.contains("error[newer]") && o.contains("needs a newer glasspack: ") && !e.contains("damaged"), "{o} {e}");
        let lost: Vec<&str> = ["a.txt", "b.csv", "c.log"].into_iter().filter(|n| o.contains(n)).collect(); assert!(lost.len() == 1, "{o}"); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", &format!("u{k}")]); assert!(c == 1 && e.contains("update glasspack") && !e.contains("damaged") && !e.contains("copy the archive"), "{e}"); assert_eq!(fs::read_dir(t.at(&format!("u{k}"))).unwrap().count(), 2); let e = t.err(&["cat", "x.glass", lost[0]], "newer"); assert!(!e.contains("damaged")); }
    t.put("x.glass", forge(&old, &["backend:brotli9"])); assert_eq!(t.ok(&["ls", "x.glass"]).0.lines().count(), 3); for a in [&["cat", "x.glass", "a.txt"][..], &["verify", "x.glass"], &["grep", "ok", "x.glass"], &["unpack", "x.glass", "-o", "out"]] { t.err(a, "newer"); }
    t.put("x.glass", forge(&old, &["version:2"])); let e = t.err(&["ls", "x.glass"], "format"); assert!(e.contains("format 2") && e.contains("the version of glasspack that wrote it"), "{e}");
}

/// Archives that were made once and are kept. Every later version reads them, and can go on with them. `tests/saved/README.md` says how each was made.
#[test] fn saved_archives() {
    let t = Dir::new("saved"); let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved"); let mut n = 0; t.put("new.txt", "new\n");
    for f in fs::read_dir(&from).unwrap() { let f = f.unwrap().path(); if f.extension().is_none_or(|x| x != "glass") { continue } n += 1; let name = f.file_stem().unwrap().to_str().unwrap().to_string(); let b = fs::read(&f).unwrap(); let format = if name.starts_with("3-") { 3 } else { 4 }; assert_eq!(b[6], format);
        let want = fs::read_to_string(f.with_extension("txt")).unwrap(); let sums = |t: &Dir, a: &str| -> String { let _ = fs::remove_dir_all(t.at("out")); t.ok(&["unpack", a, "-o", "out"]); let mut v = vec![]; let mut todo = vec![t.at("out")];
            while let Some(d) = todo.pop() { for e in fs::read_dir(d).unwrap() { let p = e.unwrap().path(); let n = sys::name(p.strip_prefix(t.at("out")).unwrap()); if p.is_symlink() { v.push(format!("{n} -> {}\n", sys::name(&fs::read_link(&p).unwrap()))) } else if p.is_dir() { v.push(format!("{n}/\n")); todo.push(p) } else { let b = fs::read(&p).unwrap(); v.push(format!("{n} {} {:08x}\n", b.len(), crc32fast::hash(&b))) } } } v.sort(); v.concat() };
        t.put("x.glass", &b); if name.contains("damaged") { let (c, o, e) = t.run(&["verify", "x.glass"]); assert!(c == 2 && e.contains("second copy was used"), "{o} {e}"); assert_eq!(sums(&t, "x.glass"), want); continue }
        t.ok(&["verify", "x.glass"]); assert_eq!(sums(&t, "x.glass"), want, "{name}"); if want.contains(".csv") { t.ok(&["query", "x.glass", "*.csv", "--count"]); t.ok(&["schema", "x.glass"]); }
        // it stays in its format until it is written anew
        t.ok(&["add", "x.glass", "new.txt"]); assert_eq!(t.get("x.glass")[6], format); assert!(t.get("x.glass").starts_with(&b[..8])); t.ok(&["verify", "x.glass"]); t.ok(&["rm", "x.glass", "new.txt"]); assert_eq!(sums(&t, "x.glass"), want); t.ok(&["compact", "x.glass"]); assert_eq!(t.get("x.glass")[6], 4); t.ok(&["verify", "x.glass"]); assert_eq!(sums(&t, "x.glass"), want, "{name}");
    }
    assert!(n >= 8, "{n} archives");
}

/// The present list is good and its copy is not: `verify` says so, everything else works, and `compact` writes both anew though there is nothing to gain.
#[test] fn a_damaged_copy() {
    let t = project("copy"); t.ok(&["compact", "d.glass"]); let b = t.get("d.glass"); let list = t.ok(&["ls", "d.glass"]).0; let end = u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize;
    for at in [end - 1, end - 30, end - 100] { let mut x = b.clone(); x[at] ^= 1; t.put("x.glass", &x); let e = t.err(&["verify", "x.glass"], "damaged"); assert!(e.contains("every file are good") && e.contains("glass compact x.glass writes"), "{e}"); let (o, e) = t.ok(&["ls", "x.glass"]); assert!(o == list && e.is_empty()); t.ok(&["compact", "x.glass"]); t.ok(&["verify", "x.glass"]); assert_eq!(t.ok(&["ls", "x.glass"]).0, list); assert!(t.get("x.glass") == b); }
    t.ok(&["compact", "d.glass"]); assert!(t.get("d.glass") == b);
}

/// Each byte of the footer and of the end of the copy counts: `verify` finds a change in any of them, and the files are read all the same.
#[test] fn every_byte_of_the_footer() {
    let t = project("footer"); t.ok(&["compact", "d.glass"]); let b = t.get("d.glass"); let list = t.ok(&["ls", "d.glass"]).0; let end = u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize;
    for at in (end - 56..end).chain(b.len() - 56..b.len()) { let mut x = b.clone(); x[at] ^= 1; t.put("x.glass", &x); t.err(&["verify", "x.glass"], "damaged"); assert_eq!(t.ok(&["ls", "x.glass"]).0, list, "{at}") }
}
