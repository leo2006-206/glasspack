//! Archives that somebody made by hand to write outside the folder: on every system, by every way to unpack, nothing gets out, and nothing is written at all. Names that are only strange on one system: `only_windows.rs`, `only_macos.rs`.
//! `GLASS_BIN=/path/to/other/glass` runs the tests on another build.
mod forge;
use forge::{made, renamed, What::*};
use std::{fs, path::{Path, PathBuf}, process::{Command, Stdio}};
mod sys;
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
/// In a pattern `?` is one letter and `[..]` one of several, also when a letter is more than one byte.
#[test] fn a_question_mark_is_one_letter() {
    let t = Dir::new("letter"); t.put("d/cafe.txt", "1\n"); t.put("d/caf\u{e9}.txt", "2\n"); t.put("d/\u{65e5}.txt", "3\n"); assert_eq!(t.run(&["pack", "d"]).0, 0);
    for (glob, want) in [("caf?.txt", "cafe.txt\ncaf\u{e9}.txt\n"), ("?.txt", "\u{65e5}.txt\n"), ("caf[\u{e8}\u{e9}].txt", "caf\u{e9}.txt\n")] { let (c, o, e) = t.run(&["ls", "d.glass", glob]); assert_eq!((c, o.as_str()), (0, want), "{glob} {e}"); }
}
