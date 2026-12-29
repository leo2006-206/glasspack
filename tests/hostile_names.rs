//! Archives that somebody made by hand to write outside the folder: on every system, by every way to unpack, nothing gets out, and nothing is written at all. Names that are only strange on one system: `only_windows.rs`, `only_macos.rs`.
//! `GLASS_BIN=/path/to/other/glass` runs the tests on another build.
mod forge;
use forge::{made, renamed, What::*};
use std::{fs, path::{Path, PathBuf}, process::Stdio};
mod sys;
use sys::Command;
use sys::{clean, symlink};
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("hostile-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn run(&self, a: &[&str]) -> (i32, String, String) {
        let o = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())).args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()).output().unwrap(); (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
/// `x.glass` in a folder `in`, with `good` and a file whose name is to be changed.
fn project(name: &str) -> (Dir, Vec<u8>) { let t = Dir::new(name); t.put("d/good", "good\n"); t.put("d/bad", "bad\n"); fs::create_dir(t.at("d/way")).unwrap(); assert_eq!(t.run(&["pack", "d"]).0, 0); let b = fs::read(t.at("d.glass")).unwrap(); clean(&t.at("d")); fs::remove_file(t.at("d.glass")).unwrap(); t.put("in/there/mine", "mine\n"); t.put("out/mine", "mine\n"); (t, b) }

/// Parts such as `..`, empty ones, NUL, and a name twice: the whole archive is refused.
#[test] fn out_of_the_folder() {
    let (t, b) = project("out"); let abs = format!("{}/out/x", t.0.display());
    for n in [&b"../x"[..], b"../../x", b"..", b".", b"way/../../x", b"way/../x", b"way/..", b"./x", b"/x", b"//x", b"/", b"way//x", b"way/", b"x/", b"", b"nul\0x", b"good", abs.replace('\\', "/").as_bytes()].into_iter().filter(|n| !cfg!(windows) || !n.contains(&b':')) {
        t.put("in/x.glass", renamed(&b, &[("bad", n)])); let before = sys::listing(&t.0); let what = String::from_utf8_lossy(n);
        for a in [&["unpack", "in/x.glass"][..], &["unpack", "in/x.glass", "-o", "in/new"], &["unpack", "in/x.glass", "-o", "in/there"], &["unpack", "in/x.glass", "good", "-o", "in/new"], &["unpack", "in/x.glass", "**", "-o", "in/new"], &["unpack", "in/x.glass", "--partial", "-o", "in/new"], &["unpack", "in/x.glass", "--partial", "-o", "in/there"]] {
            let (c, _, e) = t.run(a); assert!(c == 2 && e.contains("error[unsafe-path]"), "{what:?} {a:?} ={c} {e}"); assert!(sys::listing(&t.0) == before, "{what:?} {a:?}: something was written");
        }
    }
}
/// A link out of the folder, and a file that would be written through it.
#[test] fn through_a_link() {
    let t = Dir::new("link"); t.put("d/good", "good\n"); t.put("d/bad", "bad\n"); fs::create_dir(t.at("out")).unwrap(); for (to, at) in [("../out", "way"), ("../../out", "deep")] { symlink(to, t.at("d").join(at)).unwrap() } assert_eq!(t.run(&["pack", "d"]).0, 0); let b = fs::read(t.at("d.glass")).unwrap(); clean(&t.at("d")); fs::remove_file(t.at("d.glass")).unwrap();
    for n in ["way/bad", "way/more/bad", "deep/bad"] { t.put("x.glass", renamed(&b, &[("bad", n.as_bytes())])); for a in [&["unpack", "x.glass", "-o", "new"][..], &["unpack", "x.glass", "-o", "there"], &["unpack", "x.glass", n, "-o", "there"], &["unpack", "x.glass", "--partial", "-o", "new"]] {
        t.put("there/mine", "mine\n"); let (c, o, e) = t.run(a); assert_eq!(fs::read_dir(t.at("out")).unwrap().count(), 0, "{n} {a:?}: written through the link"); assert_eq!(fs::read(t.at("there/mine")).unwrap(), b"mine\n"); assert!(!e.contains("panicked"), "{e}");
// asked for alone it is a file in a folder like any other; else one of the two cannot be
        if a.contains(&n) { assert_eq!(c, 0, "{e}"); assert_eq!(fs::read(t.at("there").join(n)).unwrap(), b"bad\n") } else if cfg!(target_os = "linux") { assert!(c == 2 && e.contains("error[same-name]"), "{e}") } else {
            // the file stands before the links in this archive, so it is written, into a folder of its own, and the link that would have its place is left out and named
            let link = n.split('/').next().unwrap(); assert!(c == 1 && e.contains(&format!("not unpacked: {link}: ")) && e.matches("not unpacked: ").count() == 1, "{o} {e}"); assert_eq!(fs::read(t.at(a[a.len() - 1]).join(n)).unwrap(), b"bad\n"); assert!(fs::symlink_metadata(t.at(a[a.len() - 1]).join(link)).unwrap().is_dir())
        }
        for d in ["new", "there"] { clean(&t.at(d)) }
    } }
}
/// The helper that makes such archives makes good ones too: every kind of entry, with its permissions and time.
#[test] fn made_archives_are_right() {
    let t = Dir::new("made"); t.put("x.glass", made(&[(b"a", 0o644, (1_700_000_000, 100), File(b"one\ntwo")), (b"d", 0o755, (1_600_000_000, 0), Folder), (b"d/empty", 0o600, (-5, 700), File(b"")), (b"d/l", 0o777, (1, 0), Link(b"../a")), (b"z.csv", 0o444, (1, 0), File(b"k,v\n1,2\n"))]));
    let ok = |a: &[&str]| { let (c, o, e) = t.run(a); assert_eq!(c, 0, "{a:?} {o} {e}"); o }; ok(&["verify", "x.glass"]); assert_eq!(ok(&["ls", "x.glass"]), "a\nd/empty\nd/l\nz.csv\n"); assert_eq!(ok(&["query", "x.glass", "--where", "v = 2"]), "k,v\n1,2\n"); ok(&["unpack", "x.glass", "-o", "o"]); ok(&["verify", "x.glass", "o"]);
    assert_eq!(fs::read(t.at("o/d/l")).unwrap(), b"one\ntwo"); let m = |p: &str| { use sys::Meta; let m = fs::symlink_metadata(t.at(p)).unwrap(); (m.mode() & 0o777, m.mtime(), m.mtime_nsec()) }; assert_eq!((m("o/a"), m("o/d"), m("o/d/empty")), ((0o644, 1_700_000_000, 100), (0o755, 1_600_000_000, 0), (sys::kept(0o600), -5, 700)));
}
/// One archive with every name that Windows or macOS takes for something else, saved for the tests in Python, which cannot make one. GLASS_WRITE=1 writes it.
#[test] fn the_saved_archive() {
    let bad = [r"..\..\glass-hostile", r"a\..\..\glass-hostile", r"C:\glass-hostile", "C:glass-hostile", "C:/glass-hostile", r"\\localhost\C$\glass-hostile", r"\\?\C:\glass-hostile", r"\glass-hostile", r"z/..\..\glass-hostile", "a.txt:b", "CON", "con.txt", "NUL", "COM1", "COM\u{b9}", "name.", "name ", "folder./x", "a<b", "a\"b", "a|b", "a?b", "a*b", "line\nbreak"];
    let mut list = vec![(&b"a.txt"[..], 0o644, (1_700_000_000, 0), File(&b"one\n"[..]))]; for n in bad { list.push((n.as_bytes(), 0o644, (1_700_000_000, 0), File(b"BAD\n"))) } list.push((b"z/z.txt", 0o644, (1_700_000_000, 0), File(b"last\n")));
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/names.glass"); if std::env::var_os("GLASS_WRITE").is_some() { fs::write(&p, made(&list)).unwrap() } let p = forge::Parts::of(&fs::read(p).unwrap()); assert_eq!(p.names(), list.iter().map(|x| x.0.to_vec()).collect::<Vec<_>>());
}
/// The folder in which `unpack` works, `.glass-partial`, under a name of the archive that this disk takes for the same: nothing goes into it and is deleted with it. Every file is there afterwards, or named.
#[test] fn the_working_folder_in_other_letters() {
    let t = Dir::new("working"); for n in [".GLASS-PARTIAL", ".Glass-Partial", ".glass-partial", ".GLASS-PARTIAL-2"] { for rest in ["files/x", "x", "glass-unpack.txt", "files/files/x"] {
        let name = format!("{n}/{rest}"); t.put("x.glass", made(&[(name.as_bytes(), 0o644, (1_700_000_000, 0), File(b"theirs\n")), (b"good", 0o644, (1_700_000_000, 0), File(b"good\n"))])); t.put("there/mine", "mine\n");
        let (c, o, e) = t.run(&["unpack", "x.glass", "-o", "there"]); assert!(!e.contains("panicked"), "{e}"); let is = fs::read(t.at("there").join(&name)).ok(); assert!(is.as_deref() == Some(b"theirs\n") || c != 0 && e.contains(n), "{name}: ={c}, but the file is gone: {o} {e}");
        if c == 0 { assert_eq!(sys::files(&t.at("there")).len(), 3, "{name}") } assert_eq!(fs::read(t.at("there/mine")).unwrap(), b"mine\n"); clean(&t.at("there"));
    } }
}
/// The good parts of a damaged file, `a.log.partial`, beside a link that this disk calls the same: the parts get another name, and everything else is there.
#[test] fn parts_and_a_link_in_other_letters() {
    let t = Dir::new("parts"); let mut x = 1u64; let long: String = (0..700_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{x:016x}\n") }).collect(); t.put("d/a.log", &long); t.put("d/keep", "keep\n"); symlink("keep", t.at("d/way")).unwrap(); let o = t.run(&["pack", "d"]); assert_eq!(o.0, 0, "{}", o.2);
    for n in ["a.log.partial", "A.LOG.PARTIAL"] { let mut b = renamed(&fs::read(t.at("d.glass")).unwrap(), &[("way", n.as_bytes())]); let v = forge::Parts::of(&b).blocks(); assert!(v.len() > 1); let keep = |k: usize| { let mut c = b.clone(); c[v[k].off + v[k].len / 2] ^= 1; t.put("y.glass", c); t.run(&["cat", "y.glass", "keep"]).1 == "keep\n" }; let k = &v[(0..v.len()).find(|&k| keep(k)).unwrap()]; b[k.off + k.len / 2] ^= 1; t.put("x.glass", b); for o in ["new", "there"] { t.put("there/mine", "m"); let (c, out, e) = t.run(&["unpack", "x.glass", "--partial", "-o", o]);
        assert!(c == 1 && e.contains("a.log"), "{n} {o}: ={c} {out} {e}"); assert_eq!(fs::read(t.at(o).join("keep")).unwrap(), b"keep\n"); assert!(fs::symlink_metadata(t.at(o).join(n)).unwrap().is_symlink()); let parts = ["a.log.partial-2", "a.log.partial"].iter().filter(|p| fs::metadata(t.at(o).join(p)).is_ok_and(|m| m.len() > 1000)).count(); assert_eq!(parts, 1, "{e}"); clean(&t.at(o)); } }
}
/// Letters, ranges, `[!..]` and bytes that are not UTF-8; never a slash. A pattern means the same in every command.
#[test] fn letters_in_patterns() {
    let t = Dir::new("letters"); let names: Vec<&[u8]> = vec![b"a\xff.log", b"a\xe2\x82.log", "aé.log".as_bytes(), "aéé.log".as_bytes(), "a日.log".as_bytes(), "a😀.log".as_bytes(), b"ab.log", "aé/b.log".as_bytes(), "é/x.csv".as_bytes(), r"a\é.log".as_bytes(), "a&é-.log".as_bytes()];
    let files: Vec<_> = names.iter().map(|n| (*n, 0o644, (1_700_000_000, 0), File(if n.ends_with(b"csv") { b"id,ms\n1,2\n" } else { b"hit\n" }))).collect(); t.put("x.glass", made(&files)); let a = glasspack::read::Archive::open(&t.at("x.glass"), 1 << 28).unwrap();
    for (glob, want) in [("a?.log", vec![0, 2, 4, 5, 6]), ("a??.log", vec![1, 3, 9]), ("a???.log", vec![10]), ("a[é].log", vec![2]), ("a[à-ï].log", vec![2]), ("a[!é].log", vec![0, 4, 5, 6]), ("a[^a-z].log", vec![0, 2, 4, 5]), ("a[b日😀].log", vec![4, 5, 6]), ("a[a-\u{ffff}].log", vec![2, 4, 6]), ("a{é,[日]}.log", vec![2, 4]),
        ("a?b.log", vec![]), ("a[!x]b.log", vec![]), ("a?/b.log", vec![7]), ("a[é]", vec![2, 7]), ("?/*.csv", vec![8]), ("?/x.*", vec![8]), ("[é]", vec![8]), ("a*?.log", vec![0, 1, 2, 3, 4, 5, 6, 9, 10]), ("**/a[é]/**", vec![7]), (r"a\\?.log", vec![9]), ("a[&]é[-].log", vec![10]), ("a[é", vec![])] {
        if cfg!(windows) && glob.contains('\\') { continue } let Ok(p) = glasspack::names::patterns([glob].into_iter()) else { assert_eq!(glob, "a[é"); continue };
        let want: Vec<usize> = want.into_iter().filter(|&i| glob != "a[é]" || i == 7).collect(); // the folder with that name, and not a[é].log
        let got: Vec<usize> = a.index.entries.iter().filter(|e| p.fits(a.index.path(e))).map(|e| names.iter().position(|n| *n == a.index.path(e)).unwrap()).collect::<std::collections::BTreeSet<_>>().into_iter().collect(); assert_eq!(got, want, "{glob}");
    }
    for (c, glob, more) in [("cat", "a[é日].log", ""), ("wc", "a[é日].log", ""), ("grep", "a[é日].log", "hit"), ("query", "?/?.csv", ""), ("schema", "?/?.csv", ""), ("ls", "a[é日].log", "")] {
        let v: Vec<&str> = match more { "" => vec![c, "x.glass", glob], m => vec![c, m, "x.glass", glob] }; let (k, o, e) = t.run(&v); assert_eq!(k, 0, "{v:?} {e}"); assert!(match c { "cat" => o == "hit\nhit\n", "query" | "schema" => o.contains("ms"), _ => o.contains("aé.log") && o.contains("a日.log") && !o.contains("ab.log") && !o.contains("éé") }, "{v:?} {o}");
    }
    let (k, _, e) = t.run(&["unpack", "x.glass", "a[日é].log", "-o", "o"]); assert_eq!(k, 0, "{e}"); assert_eq!(sys::files(&t.at("o")).len(), 2); let (k, _, e) = t.run(&["rm", "x.glass", "a[日é].log"]); assert_eq!(k, 0, "{e}"); let (_, o, _) = t.run(&["ls", "x.glass"]); assert!(!o.contains("日") && o.contains("aéé.log") && o.contains("ab.log"), "{o}");
    t.put("d/é/x", "1\n"); t.put("d/éé/x", "1\n"); t.put("d/日.tmp", "1\n"); t.put("d/日.log", "1\n"); let (k, _, e) = t.run(&["pack", "d", "--exclude", "?.tmp", "--exclude", "[é]/"]); assert_eq!(k, 0, "{e}"); let o = t.run(&["ls", "d.glass"]).1; assert_eq!(o.lines().count(), 2, "{o}"); assert!(o.contains("日.log") && o.contains("/x"), "{o}");
}
/// 100 letters of three bytes each: Windows and macOS take that, for they count letters; Linux counts 255 bytes. Where the disk refuses it, it is left out and named, and the rest is there.
#[test] fn a_name_too_long_for_this_disk() {
    let t = Dir::new("long"); let n = format!("{}.txt", "\u{65e5}".repeat(100)); t.put("x.glass", made(&[(b"a", 0o644, (1_700_000_000, 0), File(b"one\n")), (n.as_bytes(), 0o644, (1_700_000_000, 0), File(b"long\n")), (b"z", 0o644, (1_700_000_000, 0), File(b"last\n"))])); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]);
    let there = fs::read(t.at("o").join(&n)).is_ok(); assert!(there && c == 0 || c == 1 && e.contains("not unpacked: "), "={c} {e}"); assert_eq!((fs::read(t.at("o/a")).unwrap(), fs::read(t.at("o/z")).unwrap()), (b"one\n".to_vec(), b"last\n".to_vec()));
}
/// A path that just fits is unpacked, one byte more is left out and named, and the rest is there: for a new folder, for one that is there, when the working folder needs a longer name because something has the usual one, and by way of a link.
#[cfg(unix)] #[test] fn paths_that_just_fit() {
    let t = Dir::new("room"); let most = libc::PATH_MAX as usize - 1; let mut bad = vec![]; let when = (1_700_000_000, 0); fs::create_dir_all(t.at("real/way/to/a/folder")).unwrap(); symlink("real/way/to/a/folder", t.at("link")).unwrap(); fs::create_dir(t.at("in")).unwrap(); let whole = fs::canonicalize(t.at("in")).unwrap().display().to_string();
    for (dest, taken, work) in [("o", "", "o.glass-partial/files/"), ("in", "", "in/.glass-partial/files/"), ("in/", "", "in/.glass-partial/files/"), ("o", "o.glass-partial/mine", "o.glass-partial-2/files/"), ("in", "in/.glass-partial/mine", "in/.glass-partial-2/files/"), ("link/o", "", "link/o.glass-partial/files/")] {
        // a folder that is there is taken by its complete path
        let room = most - work.len() - if work.starts_with("in/") { whole.len() - 2 } else { 0 }; let link = dest.starts_with("link"); let mut last = true;
        for n in (room - 24..room + 8).filter(|n| link || (room - 6..=room + 6).contains(n)) {
            let mut name = String::new(); while n - name.len() > 251 { name += &"p".repeat(200); name.push('/') } name += &"f".repeat(n - name.len()); if dest == "in/" { t.put("in/mine", "mine\n") } if !taken.is_empty() { t.put(taken, "mine\n") }
            t.put("x.glass", made(&[(name.as_bytes(), 0o644, when, File(b"deep\n")), (b"z", 0o644, when, File(b"z\n"))])); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", dest]); let there = !e.contains("not unpacked: ");
            // how much a link takes away differs between systems; but what fits is unpacked, and nothing longer after it
            let right = if link { last || !there } else { there == (n <= room) }; if !right || c != !there as i32 || fs::read(t.at(dest).join("z")).ok().as_deref() != Some(b"z\n") || cfg!(target_os = "linux") && there != (n <= room) { bad.push(format!("{dest} {taken}: {n} bytes, room for {room}: ={c} {}", e.chars().rev().take(150).collect::<Vec<_>>().into_iter().rev().collect::<String>())) } last = there;
            for d in ["o", "in", "o.glass-partial", "link/o"] { clean(&t.at(d)) } fs::create_dir(t.at("in")).unwrap()
        }
    } assert!(bad.is_empty(), "{bad:#?}");
}
/// In a pattern `?` is one letter and `[..]` one of several, also when a letter is more than one byte.
#[test] fn a_question_mark_is_one_letter() {
    let t = Dir::new("letter"); t.put("d/cafe.txt", "1\n"); t.put("d/caf\u{e9}.txt", "2\n"); t.put("d/\u{65e5}.txt", "3\n"); assert_eq!(t.run(&["pack", "d"]).0, 0);
    for (glob, want) in [("caf?.txt", "cafe.txt\ncaf\u{e9}.txt\n"), ("?.txt", "\u{65e5}.txt\n"), ("caf[\u{e8}\u{e9}].txt", "caf\u{e9}.txt\n")] { let (c, o, e) = t.run(&["ls", "d.glass", glob]); assert_eq!((c, o.as_str()), (0, want), "{glob} {e}"); }
}

// ---- names that some disk takes for one, on this disk and on those in GLASS_DISKS (`R:\;S:\`), by chance but always the same

const ODD: [&str; 26] = ["a", "A", "\u{e9}", "\u{c9}", "e\u{301}", "E\u{301}", "\u{e1}", "\u{df}", "SS", "ss", "\u{1e9e}", "i", "I", "\u{130}", "\u{131}", "k", "\u{212a}", "\u{3c3}", "\u{3c2}", "\u{3a3}", "a long file name.txt", "ALONGF~1.TXT", "ALONGF~1", "a long folder", "\u{fb01}", "fi"];
/// `clean`, also where macOS does not delete each name that it gives itself (ExFAT).
fn wipe(p: &Path) {
    fn all(d: &Path, v: &mut Vec<String>) { for e in fs::read_dir(d).into_iter().flatten().flatten() { let p = e.path(); v.push(format!("{p:?} there: {:?}, deleted: {:?}", fs::symlink_metadata(&p).map(|m| m.is_dir()), glasspack::os::remove_file(&p))); all(&p, v) } }
    let r = glasspack::os::remove_dir_all(p); if fs::symlink_metadata(p).is_ok() { let mut v = vec![]; all(p, &mut v); panic!("{} is still there: {r:?} {v:#?}", p.display()) }
}
fn dice(x: &mut u64, n: usize) -> usize { *x ^= *x << 13; *x ^= *x >> 7; *x ^= *x << 17; (*x >> 20) as usize % n }
fn tops(name: &str) -> Vec<Dir> { let mut v = vec![Dir::new(name)]; for d in std::env::var("GLASS_DISKS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) { let d = Path::new(d).join(format!("glass-{name}")); clean(&d); fs::create_dir_all(d.join("home/glasspack")).unwrap(); v.push(Dir(d)) } v }
/// ODD, but on ExFAT under macOS without the last form of sigma: there a folder with it is one with the other sigmas on the disk, and another one in the memory of the system. A file made by way of the one is listed by the other and "not found", with any program, until
/// the disk is put in again (measured in the CI, run 52246159060). What glasspack does then: `only_macos`, `n8_a_file_that_macos_hides`.
fn names(t: &Dir) -> [&'static str; 26] {
    #[cfg(target_os = "macos")] { use std::os::unix::ffi::OsStrExt; let p = std::ffi::CString::new(t.0.as_os_str().as_bytes()).unwrap(); let kind = unsafe { let mut s: libc::statfs = std::mem::zeroed(); assert_eq!(libc::statfs(p.as_ptr(), &mut s), 0); std::ffi::CStr::from_ptr(s.f_fstypename.as_ptr()).to_bytes().to_vec() }; if kind == b"exfat" { return ODD.map(|n| if n == "\u{3c2}" { "\u{3c3}" } else { n }) } }
    let _ = t; ODD
}
/// All files below, by what they hold.
fn held(d: &Path) -> std::collections::BTreeSet<String> { let mut v = std::collections::BTreeSet::new(); for e in fs::read_dir(d).into_iter().flatten().flatten() { let p = e.path(); if fs::symlink_metadata(&p).unwrap().is_dir() { v.append(&mut held(&p)) } else if let Ok(s) = fs::read_to_string(&p) { v.insert(s); } } v }

/// What `--delete-originals` deletes `unpack` brings back in the same place: one folder, several inputs, and on Windows a folder that tells upper and lower case apart. What is kept is named.
#[test] fn what_is_deleted_comes_back() {
    let mut bad = vec![]; let (mut gone, mut kept) = (0, 0);
    for t in tops("back") { let odd = names(&t); for seed in 1..=60u64 { let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15); let way = seed % 3; fs::create_dir(t.at("d")).unwrap(); if cfg!(windows) && way != 1 && seed % 2 == 0 { let _ = Command::new("fsutil").args(["file", "setCaseSensitiveInfo"]).arg(t.at("d")).arg("enable").output(); }
        let mut n = 0; for _ in 0..10 { let mut p = t.at("d"); for _ in 0..dice(&mut x, 3) { p.push(odd[dice(&mut x, 26)]) } if fs::create_dir_all(&p).is_err() { continue } p.push(odd[dice(&mut x, 26)]); if fs::File::create_new(&p).is_ok() { n += 1; fs::write(&p, format!("{seed} {n}\n")).unwrap(); sys::long_ago(&p) } }
        let all = held(&t.at("d")); assert_eq!(all.len(), n); let mut a: Vec<String> = vec!["pack".into()]; if way == 1 { a.push("d".into()) } else { let mut v: Vec<String> = vec![]; for e in fs::read_dir(t.at("d")).unwrap() { v.push(format!("d/{}", e.unwrap().file_name().into_string().unwrap())) } if way == 2 { a.push(v.remove(0)); a.extend(v) } else { // from two folders, so that names meet that no folder can hold together
            for (k, p) in v.iter().enumerate() { let to = format!("two{}", k % 2); fs::create_dir_all(t.at(&to)).unwrap(); let q = format!("{to}/{}", odd[dice(&mut x, 26)]); if fs::symlink_metadata(t.at(&q)).is_err() && fs::rename(t.at(p), t.at(&q)).is_ok() { a.push(q) } else { a.push(p.clone()) } } } }
        if a.len() == 1 { wipe(&t.at("d")); continue } a.extend(["-o", "x.glass", "--delete-originals"].map(String::from)); let a: Vec<&str> = a.iter().map(|s| &s[..]).collect(); let (c, _, e) = t.run(&a); let mut here = held(&t.at("d")); for k in ["two0", "two1"] { here.append(&mut held(&t.at(k))) } gone += all.len() - here.len(); kept += here.len();
        if c == 2 && here == all { } else { let (u, _, ue) = t.run(&["unpack", "x.glass", "-o", "o"]); let back = held(&t.at("o")); let lost: Vec<_> = all.iter().filter(|s| !here.contains(*s) && !back.contains(*s)).collect(); if !lost.is_empty() || !here.is_empty() && !e.contains("kept") { bad.push(format!("{} seed {seed} {a:?} ={c}: deleted and not back: {lost:?}, kept {}; pack: {e} unpack ={u}: {ue}", t.0.display(), here.len())) } }
        for k in ["d", "o", "two0", "two1"] { wipe(&t.at(k)) } let _ = fs::remove_file(t.at("x.glass")); } println!("{}: deleted {gone}, kept {kept}", t.0.display()); }
    assert!(bad.is_empty(), "{} of them:\n{}", bad.len(), bad[..bad.len().min(6)].join("\n"));
}
/// Each file of an archive is there under its name with its content, or it is named as left out; what was in the folder is as it was.
#[test] fn each_name_is_there_or_named() {
    let mut bad = vec![]; for t in tops("each") { let odd = names(&t); let mut n = [0; 3]; for seed in 1..=150u64 { let mut x = seed.wrapping_mul(0x2545_f491_4f6c_dd1d); let mut v: Vec<(String, String)> = vec![];
        for k in 0..2 + dice(&mut x, 8) { let mut p: Vec<&str> = vec![]; for _ in 0..1 + dice(&mut x, 3) { p.push(odd[dice(&mut x, 26)]) } let p = p.join("/"); if !v.iter().any(|(q, _)| *q == p || q.starts_with(&format!("{p}/")) || p.starts_with(&format!("{q}/"))) { v.push((p, format!("{seed} {k}\n"))) } }
        t.put("x.glass", made(&v.iter().map(|(p, c)| (p.as_bytes(), 0o644, (1_700_000_000, 0), File(c.as_bytes()))).collect::<Vec<_>>())); let there = seed % 2 == 0; if there { for k in 0..3 { let p = t.at("o").join(odd[dice(&mut x, 26)]).join("mine"); if fs::create_dir_all(p.parent().unwrap()).is_ok() { let _ = fs::write(&p, format!("mine {k}\n")); } } } let mine = held(&t.at("o"));
        let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); let now = held(&t.at("o")); if c == 2 { n[2] += 1; if !(there && e.contains("error[exists]") && now == mine) { bad.push(format!("{} seed {seed} {v:?} ={c} {e}", t.0.display())) } } else {
            let missing: Vec<_> = v.iter().filter(|(p, s)| if e.contains(&format!("not unpacked: {p}:")) { n[1] += 1; now.contains(s) } else { n[0] += 1; fs::read_to_string(t.at("o").join(p)).ok().as_ref() != Some(s) }).collect(); if !missing.is_empty() || !mine.is_subset(&now) || (c == 1) != e.contains("not unpacked: ") { bad.push(format!("{} seed {seed} {v:?} ={c}, wrong: {missing:?} {e}", t.0.display())) } }
        wipe(&t.at("o")) } println!("{}: {} there, {} named, {} archives refused", t.0.display(), n[0], n[1], n[2]); }
    assert!(bad.is_empty(), "{} of them:\n{}", bad.len(), bad[..bad.len().min(6)].join("\n"));
}
/// A path that is just short enough to be packed, and perhaps too long to be unpacked in the same place: `--delete-originals` keeps it, or `unpack` brings it back. One folder, and two inputs.
#[cfg(unix)] #[test] fn originals_with_long_paths() {
    let t = Dir::new("long-back"); let most = libc::PATH_MAX as usize - 1; let d = "d".repeat(200); let mut bad = vec![]; t.put("z", "z\n");
    for two in [false, true] { for n in [201, 206, 212, 220, 226, 240].map(|k| most - k) { let mut parts = vec![]; let mut left = n; while left > 251 { parts.push("p".repeat(200)); left -= 201 } let at = [&[d.clone()], &parts[..]].concat().join("/"); let file = "f".repeat(left);
        assert!(Command::new("python3").args(["-c", "import os,sys\nfor p in sys.argv[1].split('/'): os.makedirs(p,exist_ok=True); os.chdir(p)\nopen(sys.argv[2],'w').write('deep\\n')", &at, &file]).current_dir(&t.0).status().unwrap().success());
        let deep = |top: &str| Command::new("find").args([top, "-type", "f", "-name", "fff*"]).current_dir(&t.0).output().is_ok_and(|o| !o.stdout.is_empty()); // it goes down step by step, so no path is too long for it
        let (c, _, e) = t.run(&if two { vec!["pack", &d, "z", "-o", "x.glass", "--delete-originals"] } else { vec!["pack", &d, "-o", "x.glass", "--delete-originals"] }); assert!(t.at("x.glass").exists(), "{e}"); let end = |s: &str| s.chars().rev().take(110).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        if !deep(&d) { let (u, _, ue) = t.run(&["unpack", "x.glass", "-o", if two { "o" } else { &d }]); if !deep(if two { "o" } else { &d }) { bad.push(format!("two inputs: {two}, {} bytes: pack ={c} {} deleted it, unpack ={u} ...{}", d.len() + 1 + n, end(&e), end(&ue))) } }
        let _ = Command::new("rm").args(["-rf", &d, "o", "x.glass"]).current_dir(&t.0).status(); t.put("z", "z\n"); } } assert!(bad.is_empty(), "{bad:#?}");
}
/// Letters beyond ASCII in patterns, in place of others in the same order, change nothing: for `ls`, `--exclude` and `rm`.
#[test] fn patterns_mean_the_same_for_every_letter() {
    let to = |s: &str| s.replace('x', "\u{e9}").replace('y', "\u{65e5}").replace('z', "\u{1f600}"); let names = ["a", "x", "y", "ax", "xa", "xy", "xyz", "b/x", "x/b", "y/z/a", "a.x", "z.a", "a/x/y", "x-y"]; let (t, u) = (Dir::new("other-ascii"), Dir::new("other-letters")); for n in names.iter().filter(|n| !names.iter().any(|m| m.starts_with(&format!("{n}/")))) { t.put(&format!("d/{n}"), n); u.put(&format!("d/{}", to(n)), n) } for t in [&t, &u] { assert_eq!(t.run(&["pack", "d"]).0, 0) }
    for g in ["?", "??", "?.?", "[x]", "[!x]", "[^x]", "[a-y]", "[x-z]?", "[!a-x]", "{x,y}", "{x,?y}", "\\x", "\\x?", "*?x", "?*", "x/?", "?/?", "**/?", "[!a]/?", "/?", "./[x-y]", "?/", "x-?", "[a-]?y"] {
        let list = |t: &Dir, a: &str| -> Vec<String> { let mut v: Vec<String> = t.run(&["ls", a]).1.lines().map(String::from).collect(); v.sort(); v }; let mut all = vec![];
        for (t, g, a) in [(&t, g.to_string(), true), (&u, to(g), false)] { let f = |v: Vec<String>| { let mut v: Vec<String> = if a { v.iter().map(|s| to(s)).collect() } else { v }; v.sort(); v }; let (c, o, _) = t.run(&["ls", "d.glass", "--", &g]); let ls = f(o.lines().map(String::from).collect()); let e = t.run(&["pack", "d", "-o", "e.glass", "--force", &format!("--exclude={g}")]).0; let left = f(list(t, "e.glass")); fs::copy(t.at("d.glass"), t.at("r.glass")).unwrap(); let r = t.run(&["rm", "r.glass", "--", &g]).0; all.push((c, ls, e, left, r, f(list(t, "r.glass")))) } assert_eq!(all[0], all[1], "{g}");
    }
}
/// Linux allows links that lead to 4095 bytes, macOS to 1023: such a link of an archive from elsewhere is there or named, and never costs the files beside it.
#[test] fn a_link_that_leads_too_far_for_this_system() {
    let mut bad = vec![]; let t = Dir::new("far-link"); for n in [259, 260, 1023, 1024, 2000, 4095] { let mut to = "abcdefg/".repeat(n / 8 + 1); to.truncate(n - 1); to.push('x');
        t.put("x.glass", made(&[(b"good", 0o644, (1_700_000_000, 0), File(b"good\n")), (b"l", 0o777, (1_700_000_000, 0), Link(to.as_bytes()))])); for o in ["new", "there"] { if o == "there" { t.put("there/mine", "mine\n") } let (c, _, e) = t.run(&["unpack", "x.glass", "-o", o]);
            let there = fs::read_link(t.at(o).join("l")).ok().map(|p| p.to_str().unwrap().replace('\\', "/")); let good = fs::read(t.at(o).join("good")).is_ok_and(|b| b == b"good\n"); if !(good && (c == 0 && there.as_deref() == Some(&to[..]) || c == 1 && there.is_none() && e.contains("not unpacked: l: "))) { bad.push(format!("{n} bytes, {o}: ={c}, good is there: {good}, the link: {} {e}", there.is_some())) } clean(&t.at(o)) } }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// `Folder/one.txt` and `folder/two.txt` go into one folder where a disk takes the two for one, and unpack is content with that (exit code 0); and some disks give `é` back in another form than they got it. So nothing differs for `verify ARCHIVE FOLDER` right after it, and `add` puts no name into the archive that is there already in another form.
/// With `--force`, for a stick (FAT32, exFAT) keeps no permissions and coarse times: that alone may make a new version.
#[test] fn folders_that_became_one_are_still_the_same() {
    let mut bad = vec![]; for t in tops("met") { for (one, two) in [("Folder/one.txt", "folder/two.txt"), ("caf\u{e9}.txt", "plain.txt"), ("cafe\u{301}.txt", "\u{fc}ber/two.txt"), ("a/Sub/deep/one.txt", "a/sub/deep/two.txt"), ("caf\u{e9}/one.txt", "cafe\u{301}/two.txt")] {
        t.put("x.glass", made(&[(one.as_bytes(), 0o644, (1_700_000_000, 0), File(b"one\n")), (two.as_bytes(), 0o644, (1_700_000_000, 0), File(b"two\n"))])); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); assert!(c == 0 && fs::read(t.at("o").join(one)).unwrap() == b"one\n" && fs::read(t.at("o").join(two)).unwrap() == b"two\n", "{e}");
        let (c, o, _) = t.run(&["verify", "x.glass", "o"]); if c != 0 { bad.push(format!("{}: {one}, {two}: verify ={c} {o}", t.0.display())) } let names = |s: &str| { let mut v: Vec<String> = s.lines().map(String::from).collect(); v.sort(); v }; let before = names(&t.run(&["ls", "x.glass"]).1);
        let (c, _, e) = t.run(&["add", "x.glass", "o/.", "--force"]); let now = names(&t.run(&["ls", "x.glass"]).1); if c != 0 || now != before { bad.push(format!("{}: {one}, {two}: add ={c} {e} and now the archive has {now:?}", t.0.display())) } wipe(&t.at("o")) } }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// The same in harder cases: what is new in such a folder goes into the one of the archive; empty files, which all have one number on FAT; a file with two names, of which only one is meant; what a link leads to; an archive with both names; and originals.
#[test] fn one_name_for_verify_and_add() {
    if !glasspack::os::FOLDERS_MEET { return } let mut bad = vec![]; let when = (1_700_000_000, 0); let file = |n: &'static str, c: &'static str| (n.as_bytes(), 0o644, when, File(c.as_bytes()));
    for t in tops("one-name") { let names = |a: &str| { let mut v: Vec<String> = t.run(&["ls", a]).1.lines().map(String::from).collect(); v.sort(); v }; let mut is = |what: &str, a: &dyn std::fmt::Debug, b: &dyn std::fmt::Debug| if format!("{a:?}") != format!("{b:?}") { bad.push(format!("{}: {what}: {a:?}, not {b:?}", t.0.display())) };
        t.put("probe/e\u{301}", ""); let forms = t.at("probe/\u{e9}").exists(); wipe(&t.at("probe")); // is a letter with an accent one name here in both forms?
        // empty files, and one that is not in the archive
        let list: Vec<_> = ["\u{e9}1", "\u{e9}2", "\u{e9}12", "b\u{e9}/\u{fc}", "b\u{e9}/u", "b\u{e9}/x\u{fc}"].map(|n| file(n, "")).into(); t.put("x.glass", made(&list)); let before = names("x.glass"); let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); is(&format!("unpack {e}"), &c, &0); let (c, o, _) = t.run(&["verify", "x.glass", "o"]); is(&format!("empty files: verify {o}"), &c, &0);
        let (c, _, e) = t.run(&["add", "x.glass", "o/.", "--force"]); is(&format!("empty files: add {e}"), &(c, names("x.glass")), &(0, before.clone())); t.put("o/\u{ef}3", ""); let (c, _, e) = t.run(&["add", "x.glass", "o/.", "--force"]); is(&format!("one more: add {e}"), &(c, names("x.glass").len()), &(0, before.len() + 1)); wipe(&t.at("o"));
        // new files in a folder that has another form in the archive; the folder by its name, and what is in it
        t.put("d/Folder/one.txt", "one\n"); t.put("d/Folder/Sub/new.txt", "new\n"); for a in ["d/.", "d/Folder", "d/fOLDER"] { t.put("x.glass", made(&[file("folder/one.txt", "one\n"), file("z", "z\n")])); let (c, _, e) = t.run(&["add", "x.glass", a, "--force"]); is(&format!("new in a folder, {a} {e}"), &(c, names("x.glass")), &(0, ["folder/Sub/new.txt", "folder/one.txt", "z"])); } wipe(&t.at("d"));
        // both names in the archive: the first one is meant, the other is not there; a folder without files is
        t.put("x.glass", made(&[file("FILE", "one\n"), file("file", "two\n"), (b"folder", 0o755, when, Folder), file("Folder/a", "a\n")])); t.put("d/File", "one\n"); t.put("d/Folder/a", "a\n"); let (c, o, _) = t.run(&["verify", "x.glass", "d"]); is(&format!("both names: verify {o}"), &(c, o.lines().filter(|l| l.contains("not in the ")).take(1).collect::<Vec<_>>(), o.contains("not in the archive:")), &(1, ["not in the folder: file"], false)); wipe(&t.at("d"));
        // a file with two names
        t.put("d/File", "one\n"); if fs::hard_link(t.at("d/File"), t.at("d/other")).is_ok() { t.put("x.glass", made(&[file("file", "one\n")])); let (c, _, e) = t.run(&["add", "x.glass", "d/.", "--force"]); is(&format!("two names {e}"), &(c, names("x.glass")), &(0, ["file", "other"])) } wipe(&t.at("d"));
        if forms { for listed in ["e\u{301}", "\u{e9}"] { t.put(&format!("d/{listed}"), "one\n"); if fs::hard_link(t.at("d").join(listed), t.at("d/e")).is_ok() { t.put("x.glass", made(&[file("\u{e9}", "one\n")])); let (c, _, e) = t.run(&["add", "x.glass", "d/.", "--force"]); is(&format!("two names, {listed:?} {e}"), &(c, names("x.glass")), &(0, ["e", "\u{e9}"])); t.put("x.glass", made(&[file("\u{e9}", "one\n"), file("e\u{301}", "one\n")])); let (_, o, _) = t.run(&["verify", "x.glass", "d"]); is(&format!("two names and both forms {o}"), &o.contains("not in the archive: e\n"), &true) } wipe(&t.at("d")) } }
        // `dd` is a link to `d`: what it leads to is in `d`
        t.put("d/d/x", "x\n"); if symlink("d", t.at("d/dd")).is_ok() { t.put("x.glass", made(&[file("dd/X", "x\n")])); let (c, o, _) = t.run(&["verify", "x.glass", "d"]); is(&format!("by way of a link: verify {o}"), &(c, o.contains("not in the archive: d/x"), o.contains("not in the folder: dd/X")), &(1, true, true)) } wipe(&t.at("d"));
        // what is deleted comes back
        t.put("x.glass", made(&[file("folder/one.txt", "old\n"), file("caf\u{e9}", "old\n")])); t.put("d/Folder/one.txt", "one\n"); t.put("d/Folder/two.txt", "two\n"); t.put("d/cafe\u{301}", "three\n"); let all = ["one\n", "two\n", "three\n"]; let (c, _, e) = t.run(&["add", "x.glass", "d/.", "--force", "--delete-originals"]); let (u, _, ue) = t.run(&["unpack", "x.glass", "-o", "o"]);
        let has = |d: &str, s: &str| t.run(&["pack", d, "-o", "look.glass", "--force"]).0 == 0 && t.run(&["cat", "look.glass", "**"]).1.lines().any(|l| l == s.trim()); let lost: Vec<_> = all.iter().filter(|s| !(t.at("d").exists() && has("d", s)) && !has("o", s)).collect(); is(&format!("originals: add ={c} {e} unpack ={u} {ue}"), &lost.len(), &0); is("originals: nothing left out", &u, &0); for d in ["d", "o"] { wipe(&t.at(d)) } }
    assert!(bad.is_empty(), "{} of them:\n{}", bad.len(), bad.join("\n"));
}
/// The disk is asked folder by folder which short name (`ALONGF~1.TXT`) it gives to a longer one, and Windows remembers for some seconds what a deleted name had (tunneling): what it said of one folder must not be the answer for the next.
/// Seen on FAT32. Every file is there or named, and what `--delete-originals` deletes comes back.
#[test] fn short_names_in_two_folders() {
    let mut bad = vec![]; let long = "a long file name.txt"; for t in tops("short-two") { for k in 0..4 {
        let list = [("ALONGF~1.TXT/x".to_string(), "1\n"), (format!("{long}/ALONGF~1.TXT"), "2\n"), (format!("{long}/{long}/y"), "3\n")]; t.put("x.glass", made(&list.iter().map(|(n, c)| (n.as_bytes(), 0o644, (1_700_000_000, 0), File(c.as_bytes()))).collect::<Vec<_>>()));
        let (c, _, e) = t.run(&["unpack", "x.glass", "-o", "o"]); let now = held(&t.at("o")); let missing: Vec<_> = list.iter().filter(|(n, s)| !now.contains(*s) && !e.contains(&format!("not unpacked: {n}: "))).collect(); if c == 2 || !missing.is_empty() { bad.push(format!("{} {k}: ={c}, neither there nor named: {missing:?} {e}", t.0.display())) } wipe(&t.at("o"));
        // the same from the disk: the short name first, so that both have room
        t.put("d/ALONGF~1.TXT", "new 1\n"); t.put(&format!("d/{long}/y"), "new 2\n"); let all = held(&t.at("d")); t.put("x.glass", made(&[(b"ALONGF~1.TXT/x", 0o644, (1_700_000_000, 0), File(b"1\n"))])); let (c, _, e) = t.run(&["add", "x.glass", "d/.", "--at", long, "--delete-originals"]); let here = held(&t.at("d")); let (u, _, ue) = t.run(&["unpack", "x.glass", "-o", "o"]); let back = held(&t.at("o"));
        let lost: Vec<_> = all.iter().filter(|s| !here.contains(*s) && !back.contains(*s)).collect(); if !lost.is_empty() { bad.push(format!("{} {k}: add ={c} {e} deleted and not back: {lost:?}; unpack ={u} {ue}", t.0.display())) } for d in ["d", "o"] { wipe(&t.at(d)) } } }
    assert!(bad.is_empty(), "{} of them:\n{}", bad.len(), bad.join("\n"));
}
/// A file has its own time after `unpack`, on every disk, as near as that can hold it (FAT32: two seconds); not that of the moment in which it was unpacked. Into a new folder, into one that is there, and one file alone.
#[test] fn times_on_every_disk() {
    use sys::Meta; let mut bad = vec![]; for t in tops("times") { let text = "a line of a log\n".repeat(200_000); let list = [("small", 1_700_000_000, "x\n"), ("empty", 1_600_000_000, ""), ("large", 1_500_000_000, &text[..]), ("d/in", 1_400_000_000, "y\n")];
        let mut v: Vec<(&[u8], u32, (i64, u32), forge::What)> = list.iter().map(|(n, s, c)| (n.as_bytes(), 0o644, (*s, 0), File(c.as_bytes()))).collect(); v.push((b"d", 0o755, (1_300_000_000, 0), Folder)); t.put("x.glass", made(&v)); t.put("small.glass", made(&v[..1])); t.put("there/mine", "mine\n");
        for (a, o) in [(&["unpack", "x.glass", "-o", "new"][..], "new"), (&["unpack", "x.glass", "-o", "there"], "there"), (&["unpack", "small.glass"], "")] { let (c, _, e) = t.run(a); assert_eq!(c, 0, "{e}");
            for (n, s) in list.iter().map(|x| (x.0, x.1)).chain([("d", 1_300_000_000)]) { if o.is_empty() && n != "small" { continue } let is = fs::metadata(t.at(o).join(n)).unwrap().mtime(); if (is - s).abs() > 2 { bad.push(format!("{} {a:?}: {n} is {} s later than it was", t.0.display(), is - s)) } } } wipe(&t.at("new")); wipe(&t.at("there")) }
    assert!(bad.is_empty(), "{} of them:\n{}", bad.len(), bad.join("\n"));
}
/// `unpack NAME.glass` makes a folder of the name of the archive, and works in one whose name is longer still: with a long name it leaves out paths that are far from the limit where they are. `--delete-originals` keeps these.
#[cfg(unix)] #[test] fn originals_and_an_archive_with_a_long_name() {
    let t = Dir::new("long-name"); let most = libc::PATH_MAX as usize - 1; let name = "n".repeat(150); let archive = format!("{name}.glass"); let mut bad = vec![]; let mut kept = 0;
    for n in [most - 400, most - 200, most - 172, most - 168, most - 150, most - 120] { t.put("z", "z\n"); let mut parts = vec!["d".to_string()]; let mut left = n - 2; while left > 251 { parts.push("p".repeat(200)); left -= 201 } let file = "f".repeat(left);
        let made = Command::new("python3").args(["-c", "import os,sys\nfor p in sys.argv[1].split('/'): os.makedirs(p,exist_ok=True); os.chdir(p)\nopen(sys.argv[2],'w').write('deep\\n')", &parts.join("/"), &file]).current_dir(&t.0).status().unwrap(); assert!(made.success());
        let deep = |top: &str| Command::new("find").args([top, "-type", "f", "-name", "fff*"]).current_dir(&t.0).output().is_ok_and(|o| !o.stdout.is_empty()); let (c, _, e) = t.run(&["pack", "d", "z", "-o", &archive, "--delete-originals"]);
        if deep("d") { kept += 1; if !e.contains("kept ") { bad.push(format!("{n} bytes: kept, and not named ={c}")) } } else { let (u, _, _) = t.run(&["unpack", &archive]); if !deep(&name) { bad.push(format!("{n} bytes: deleted ={c}, and unpack ={u} leaves it out")) } }
        let _ = Command::new("rm").args(["-rf", "d", "z", &name, &archive]).current_dir(&t.0).status(); } assert!(bad.is_empty() && kept > 0 && kept < 6, "{kept} kept; {bad:#?}");
}
