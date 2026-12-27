//! What the bug review of 2026-12-24 found. `GLASS_BIN=/path/to/other/glass` runs them on another build: on the one before, each fails.
#![cfg_attr(not(target_os = "linux"), allow(unused))] // what only tests for other systems need
use std::{fs, path::{Path, PathBuf}, process::{Command, Output, Stdio}};
mod speed;
mod sys;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("review-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// A query that finds no rows ends with 1, as grep does.
    fn none(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(1), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// Fails with exit code 2 and this code; returns what it says.
    fn err(&self, a: &[&str], code: &str) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {} {e}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
use sys::clean;
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

/// With `--force` the archive took the place of a file that it was meant to hold.
#[test] fn force_spares_the_files_to_be_packed() {
    let t = Dir::new("force"); t.put("d/1.txt", "one\n"); t.put("d/in/2.txt", "precious\n"); sys::symlink("nowhere", t.at("d/lnk")).unwrap();
    for o in ["d/in/2.txt", "d/lnk"] { for f in [&[][..], &["--force"]] { let e = t.err(&[&["pack", "d", "-o", o], f].concat(), "exists"); assert!(!e.contains("--force"), "{e}") } } assert_eq!(fs::read(t.at("d/in/2.txt")).unwrap(), b"precious\n");
    fs::remove_file(t.at("d/lnk")).unwrap(); for f in [&[][..], &["--force"]] { t.ok(&[&["pack", "d", "-o", "d/x.glass"], f].concat()); assert_eq!(t.ok(&["ls", "d/x.glass"]), "1.txt\nin/2.txt\n") }
    fs::copy(t.at("d/x.glass"), t.at("d/old.glass")).unwrap(); fs::hard_link(t.at("d/old.glass"), t.at("same")).unwrap(); t.ok(&["pack", "d", "-o", "same", "--force"]); assert!(t.ok(&["ls", "same"]).contains("old.glass"));
}
/// Only Unix: on Windows no name can hold one, and such an archive is a case of `only_windows.rs`
#[cfg(unix)] #[test] fn names_with_a_backslash() {
    let t = Dir::new("backslash"); t.put("d/b\\c.txt", "A\n"); t.put("d/bc.txt", "B\n"); t.put("d/end\\", "C\n"); t.put("d/x[1]\\*", "D\n"); t.ok(&["pack", "d"]);
    for n in ["b\\c.txt", "end\\", "x[1]\\*", "/b\\c.txt"] { assert_eq!(t.ok(&["ls", "d.glass", n]), format!("{}\n", n.trim_start_matches('/'))) }
    t.ok(&["unpack", "d.glass", "b\\c.txt", "-o", "o"]); assert_eq!(fs::read(t.at("o/b\\c.txt")).unwrap(), b"A\n"); assert!(!t.at("o/bc.txt").exists());
    t.put("e/h\\/f", "1\n"); t.ok(&["pack", "e"]); for p in ["h\\", "h\\/", "/h\\/f"] { assert_eq!(t.ok(&["cat", "e.glass", p]), "1\n") }
}
/// Names of columns with a line end in them (a quoted cell of the first row, as Excel writes them): the rest of the name became a row, and every other column lost its name.
#[test] fn a_header_over_two_lines() {
    let t = Dir::new("header2"); let rows = |n: usize| (0..n).map(|i| format!("{i},v{i}\n")).collect::<String>(); let name = "id\nno";
    t.put("d/a.csv", format!("\"id\nno\",b\n{}", rows(3))); t.put("d/big.csv", format!("\"id\nno\",b\n{}", rows(300_000))); t.put("d/bom.csv", format!("\u{feff}\"id\nno\";b\r\n{}", rows(3).replace(',', ";").replace('\n', "\r\n"))); t.put("d/last.csv", format!("id,\"b\nb\"\n{}", rows(2)));
    t.put("d/none.csv", "\"id\nno\",b"); t.put("d/inch.csv", "5\" pipe,b\n1,2\n"); t.put("d/open.csv", "\"id,b\n1,2\n"); t.ok(&["pack", "d"]);
    for (x, n) in [("a.csv", 3), ("big.csv", 300_000), ("bom.csv", 3)] { for j in ["1", "8"] {
        assert_eq!(t.ok(&["query", "d.glass", x, "--count", "-j", j]), format!("{n}\n")); let all = t.ok(&["query", "d.glass", x, "--json", "--all", "-j", j]); assert_eq!(all.lines().count(), n, "{x}"); assert!(all.starts_with("{\"id\\nno\":0,\"b\":\"v0\"}\n{\"id\\nno\":1,"), "{x}: {all:.90}");
        assert_eq!(t.ok(&["query", "d.glass", x, "--where", "b = v2", "--json", "-j", j]), "{\"id\\nno\":2,\"b\":\"v2\"}\n"); assert_eq!(t.ok(&["query", "d.glass", x, "--sort", &format!("{name} desc"), "-m", "1", "--select", "b", "-j", j]), format!("b\nv{}\n", n - 1)); // the name itself can be used
    } }
    assert_eq!(t.ok(&["query", "d.glass", "a.csv"]), format!("\"id\nno\",b\n{}", rows(3))); assert_eq!(t.ok(&["query", "d.glass", "last.csv", "--json"]), "{\"id\":0,\"b\\nb\":\"v0\"}\n{\"id\":1,\"b\\nb\":\"v1\"}\n");
    assert_eq!(t.run(&["query", "d.glass", "none.csv", "--count"]).stdout, b"0\n"); assert_eq!(t.ok(&["query", "d.glass", "inch.csv", "--json"]), "{\"5\\\" pipe\":1,\"b\":2}\n"); assert_eq!(t.ok(&["query", "d.glass", "open.csv", "--count"]), "1\n");
    for x in ["a.csv", "big.csv", "bom.csv"] { let s = t.ok(&["schema", "d.glass", x]); assert!(s.contains("\n  id no ") && s.lines().count() == 4, "{s}"); assert!(t.ok(&["schema", "d.glass", x, "--json"]).contains(r#""column":"id\nno","types":["integer"]"#)) }
}
/// A CSV that packing took for text has the same columns as the others: their names come once.
#[test] fn one_header() {
    let t = Dir::new("header"); t.put("d/a.csv", format!("id,k\n{}", (1..60).map(|i| format!("{i},x{i}\n")).collect::<String>())); t.put("d/b.csv", "id,k\n1,\"a\nb\"\n"); t.ok(&["pack", "d"]);
    let o = t.ok(&["query", "d.glass", "--all"]); assert_eq!(o.matches("id,k").count(), 1, "{o}"); assert_eq!(o.lines().count(), 1 + 59 + 2);
}
#[test] fn json_that_everybody_can_read() {
    let t = Dir::new("json"); let mut b = vec![]; for i in 0..400 { b.extend_from_slice(format!("{{\"i\":{i},\"n\":\"").as_bytes()); b.extend_from_slice([&b"caf\xe9"[..], b"a\tb", b"\\x", b"\\u12", b"fine \\\" \\u00e9"][i % 5]); b.extend_from_slice(b"\",\"l\":[\"\xff\"]}\n") }
    t.put("d/a.jsonl", &b); t.put("d/few.jsonl", &b[..b.iter().position(|&c| c == b'4').unwrap() - 6]); t.ok(&["pack", "d"]);
    for f in ["a.jsonl", "few.jsonl"] { for sel in [&[][..], &["--select", "n,l"]] {
        let o = t.run(&[&["query", "d.glass", f, "--json", "--all"], sel].concat()); assert!(o.status.success()); let s = String::from_utf8(o.stdout).expect("UTF-8");
        assert!(!s.bytes().any(|c| c < 32 && c != b'\n')); assert!(s.lines().count() >= 4);
        for l in s.lines() { assert!(l.contains("\"n\":\"caf\u{fffd}\"") || l.contains("\"n\":\"a\\tb\"") || l.contains("\"n\":\"x\"") || l.contains("\"n\":\"\\\\u12\"") || l.contains("\"n\":\"fine \\\" \\u00e9\"") || l.contains("fine \\\" \u{e9}"), "{l}"); assert!(l.contains("[\"\u{fffd}\"]"), "{l}") }
    } }
}
/// NaN is not JSON, but many programs write it. Whether such a row counts must not depend on how the file was packed.
#[test] fn words_that_json_does_not_know() {
    let t = Dir::new("words"); let line = |i: usize| format!("{{\"i\":{i},\"a\":{}}}\n", ["1", "NaN", "-Infinity", "null"][i % 4]);
    t.put("d/many.jsonl", (0..4000).map(line).collect::<String>()); t.put("d/few.jsonl", (0..8).map(line).collect::<String>()); t.put("d/bad.jsonl", "{\"i\":1}\nStarting\n{\"i\":2}\n"); t.ok(&["pack", "d"]);
    for (f, n) in [("many.jsonl", 4000), ("few.jsonl", 8)] { for plain in [&[][..], &["--plain"]] {
        let q = |a: &[&str]| t.ok(&[&["query", "d.glass", f, "--all"], a, plain].concat()); let c = |w: &str| q(&["--where", w]).lines().count();
        assert_eq!((c("i >= 0"), c("a = 1"), c("a is null"), c("a = 'NaN'")), (n, n / 4, n / 4, n / 4), "{f}");
        assert_eq!(q(&["--json"]).lines().nth(1).unwrap(), "{\"i\":1,\"a\":\"NaN\"}"); assert_eq!(q(&["--json", "--select", "a"]).lines().nth(2).unwrap(), "{\"a\":\"-Infinity\"}");
    } }
    assert_eq!(t.ok(&["query", "d.glass", "bad.jsonl", "--count"]), "2\n");
}
/// A full disk behind stdout is an error like any other, and messages that cannot be written change nothing.
/// Only Linux: /dev/full; Windows has a test of its own with an output that is only open for reading
#[cfg(target_os = "linux")] #[test] fn output_that_cannot_be_written() {
    let t = Dir::new("full"); t.put("d/a.csv", "a,b\n1,2\n"); t.ok(&["pack", "d"]); let full = || fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    for a in [&["pack", "d", "-o", "2.glass"][..], &["add", "d.glass", "d/."], &["unpack", "d.glass", "-o", "o"], &["verify", "d.glass"], &["verify", "d.glass", "d"], &["ls", "d.glass"], &["cat", "d.glass", "a.csv"], &["grep", "1", "d.glass"], &["query", "d.glass"], &["info", "d.glass"], &["help"], &["help", "--all"], &["schema", "d.glass"]] {
        let o = t.cmd(a).stdout(full()).output().unwrap(); assert_eq!(o.status.code(), Some(2), "{a:?} {}", text(&o.stderr)); assert!(text(&o.stderr).starts_with("error[io]"));
        let o = t.cmd(&[a, &["--nonsense"]].concat()).stderr(full()).output().unwrap(); assert_eq!(o.status.code(), Some(2), "{a:?}");
    }
    assert_eq!(t.cmd(&["grep", "nope", "d.glass"]).stderr(full()).status().unwrap().code(), Some(1));
}
#[test] fn lines_from_both_ends() {
    let t = Dir::new("lines"); t.put("d/long", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"); t.put("d/short", "1\n2\n"); t.ok(&["pack", "d"]); let c = |f: &str, l: &str| { let a = ["cat", "d.glass", f, "--lines", l]; let o = t.run(&a); if o.stdout.is_empty() && l != "-0" && !l.starts_with(':') { t.none(&a) } else { t.ok(&a) }.replace('\n', "") };
    for (l, long, short) in [("5:-3", "567", ""), (":-5", "12345", ""), ("-5:-3", "567", ""), ("-3:-1", "789", "12"), ("-3:4", "", "12"), ("-2", "89", "12"), ("-0", "", ""), ("2:3", "23", "2"), ("7", "7", "")] { assert_eq!((&c("long", l)[..], &c("short", l)[..]), (long, short), "{l}") }
    assert_eq!(t.ok(&["cat", "d.glass", "long", "short", "--lines", "5:-3"]), "5\n6\n7\n"); for l in ["5:3", "-3:-5", ":0", "x", "1:2:3"] { t.err(&["cat", "d.glass", "long", "--lines", l], "lines"); }
}
/// What a message tells to type must work when pasted.
#[test] fn advice() {
    let t = Dir::new("advice"); t.put("my logs/f", "1\n"); sys::symlink("f", t.at("my logs/lnk")).unwrap(); t.put("v/a.log", "1\n"); t.put("v/sub/a.log", "2\n"); t.ok(&["pack", "my logs"]); t.ok(&["pack", "v"]); fs::create_dir(t.at("x.glass")).unwrap();
    assert!(t.err(&["add", "my logs.glass", "my logs"], "which").contains(&sys::typed("glass add 'my logs.glass' 'my logs/.' ")));
    assert!(!t.err(&["cat", "my logs.glass", "lnk"], "no-file").contains("did you mean lnk")); assert!(!t.err(&["ls", "x.glass"], "not-glass").contains("did you mean")); assert!(!t.err(&["ls", "v.glass", "date=1/*.csv"], "no-match").contains("--where"));
    fs::remove_file(t.at("v/a.log")).unwrap(); let h = t.ok(&["help", "verify"]); assert!(h.contains("ARCHIVE /NAME")); t.ok(&["unpack", "v.glass", "/a.log", "-o", "v"]); assert_eq!(fs::read(t.at("v/a.log")).unwrap(), b"1\n");
    fs::rename(t.at("v"), t.at("v.glass-deleting")).unwrap(); for a in ["v", "v/"] { assert!(t.err(&["pack", a], "io").contains(&sys::typed("mv v.glass-deleting v && glass add v.glass v/. --delete-originals"))) }
}
/// The system may allow fewer threads than asked for.
/// Only Linux: no other system has such a limit for one program
#[cfg(target_os = "linux")] #[test] fn few_threads() {
    if !sys::rights() { return } // no limit holds for root
    use std::os::unix::process::CommandExt; let t = Dir::new("threads"); t.put("d/a.csv", (0..300_000).map(|i| format!("{},{i}\n", i as u64 * 7919 % 1003)).collect::<String>()); t.put("e/b.txt", "new\n");
    for a in [&["pack", "d"][..], &["add", "d.glass", "e/."], &["verify", "d.glass"], &["unpack", "d.glass", "-o", "o"], &["cat", "d.glass", "a.csv"], &["grep", "9", "d.glass", "-c"]] {
        // this user has more than one already, so not one can be started
        let mut c = t.cmd(&[a, &["-j", "64", "--memory", "60G"]].concat()); unsafe { c.pre_exec(move || { let l = libc::rlimit { rlim_cur: 1, rlim_max: 1 }; libc::setrlimit(libc::RLIMIT_NPROC, &l); Ok(()) }) };
        let o = c.output().unwrap(); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr));
    }
    assert_eq!(fs::read(t.at("o/a.csv")).unwrap(), fs::read(t.at("d/a.csv")).unwrap()); assert_eq!(fs::read(t.at("o/b.txt")).unwrap(), b"new\n");
}

// ---- files lost or changed at a bad moment, or on an odd disk ----------------------------------------------------------
/// Loaded into glasspack, it plays an odd disk, or does something at one exact moment. `T_LOW`: names below this folder are the same in upper and lower case.
/// `T_NOTMP`, `T_NOLINK`: no nameless files, no hard links. `T_MOVED`: a command run just before a folder gets its name for deleting; `T_GONE`: before the first
/// file is deleted; `T_LOCK`: before a lock is taken.
const SHIM: &str = r#"
#define _GNU_SOURCE
#include <ctype.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#define REAL(name) static __typeof__(&name) real; if (!real) real = (__typeof__(&name))dlsym(RTLD_NEXT, #name)
static const char *low(const char *p, char *b) { const char *d = getenv("T_LOW"), *k = d && strlen(p) < 4000 ? strstr(p, d) : 0; if (!k) return p; strcpy(b, p); for (char *c = b + (k - p) + strlen(d); *c; c++) *c = tolower(*c); return b; }
static void run(const char *v) { char *c = getenv(v), b[4000]; if (!c) return; snprintf(b, sizeof b, "unset LD_PRELOAD; %s", c); unsetenv(v); if (system(b)) {} }
int open64(const char *p, int f, ...) { REAL(open64); char b[4096]; va_list a; va_start(a, f); int m = va_arg(a, int); va_end(a); if ((f & O_TMPFILE) == O_TMPFILE && getenv("T_NOTMP")) { errno = EOPNOTSUPP; return -1; } return real(low(p, b), f, m); }
int mkdir(const char *p, mode_t m) { REAL(mkdir); char b[4096]; return real(low(p, b), m); }
int symlink(const char *t, const char *p) { REAL(symlink); char b[4096]; return real(t, low(p, b)); }
int linkat(int d, const char *a, int e, const char *b, int g) { REAL(linkat); if (getenv("T_NOLINK")) { errno = EPERM; return -1; } return real(d, a, e, b, g); }
int link(const char *a, const char *b) { REAL(link); if (getenv("T_NOLINK")) { errno = EPERM; return -1; } return real(a, b); }
int rename(const char *a, const char *b) { REAL(rename); if (strstr(b, ".glass-deleting")) run("T_MOVED"); return real(a, b); }
int unlink(const char *a) { REAL(unlink); run("T_GONE"); return real(a); }
int fsync(int f) { REAL(fsync); run("T_SYNC"); return real(f); }
int statx(int d, const char *p, int f, unsigned m, struct statx *s) { static int (*real)(int, const char *, int, unsigned, struct statx *); if (!real) real = dlsym(RTLD_NEXT, "statx"); int r = real(d, p, f, m, s); char *o = getenv("T_OWNER"); size_t n = o && p ? strlen(o) : 0; if (n && !r && strlen(p) >= n && !strcmp(p + strlen(p) - n, o)) s->stx_uid = 5; return r; }
int flock(int f, int how) { static int (*real)(int, int); if (!real) real = (int (*)(int, int))dlsym(RTLD_NEXT, "flock"); run("T_LOCK"); return real(f, how); }
"#;
impl Dir {
    fn shim(&self) { self.put("shim.c", SHIM); assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-O1", "-o", "shim.so", "shim.c", "-ldl"]).current_dir(&self.0).status().unwrap().success()) }
    fn with(&self, env: &[(&str, &str)], a: &[&str]) -> Output { self.cmd(a).env("LD_PRELOAD", self.at("shim.so")).envs(env.iter().copied()).output().unwrap() }
}

/// On a disk where README and readme are the same name, unpack wrote one over the other and said that all was well.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn names_that_are_one_on_this_disk() {
    let t = Dir::new("case"); t.shim(); t.put("a/README", "upper, and long\n"); t.put("a/readme", "low\n"); t.put("b/Sub/x", "1\n"); t.put("b/sub/y", "2\n"); t.put("c/f", "3\n"); sys::symlink("f", t.at("c/F")).unwrap(); t.put("ok/A/x", "4\n"); t.put("ok/B", "5\n");
    for (d, n) in [("a", 1), ("b", 1), ("c", 1), ("ok", 0)] {
        t.ok(&["pack", d]); let a = format!("{d}.glass"); t.put(&format!("there-{d}/keep"), "k\n");
        for j in ["1", "8"] { for o in [format!("new-{d}"), format!("there-{d}")] { // a new folder, and one that has files
            let r = t.with(&[("T_LOW", &o)], &["unpack", &a, "-o", &o, "-j", j]); let e = text(&r.stderr);
            if n == 0 && o.starts_with("there") { continue } // moving the files into their place is not played by the shim
            if n == 0 { assert_eq!(r.status.code(), Some(0), "{e}"); clean(&t.at(&o)); continue }
            assert_eq!(r.status.code(), Some(2), "{d} {o}"); assert!(e.contains("same on this disk"), "{e}"); assert!(!t.at(&format!("new-{d}")).exists()); assert_eq!(fs::read_dir(t.at(&format!("there-{d}"))).unwrap().count(), 1);
        } }
    }
}
/// `--delete-originals` deleted the originals although another archive had been put in the place of the one it had compared.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn replace_looks_again_at_the_archive() {
    let t = Dir::new("swapped"); t.shim(); t.put("o/z", "other\n"); t.ok(&["pack", "o", "-o", "other.glass"]);
    for (env, a) in [("T_MOVED", &["pack", "d", "--delete-originals"][..]), ("T_MOVED", &["pack", "d", "-o", "d/in.glass", "--delete-originals"]), ("T_GONE", &["add", "d.glass", "d/.", "--delete-originals"])] {
        clean(&t.at("d")); t.put("d/a", "precious\n"); t.put("d/b", "too\n"); let _ = fs::remove_file(t.at("d.glass")); if a[0] == "add" { t.ok(&["pack", "o", "-o", "d.glass"]); }
        let to = if a.contains(&"d/in.glass") { "d/in.glass" } else { "d.glass" }; let r = t.with(&[(env, &format!("cp other.glass n; mv n {to}"))], a);
        assert_eq!(r.status.code(), Some(1), "{a:?} {}", text(&r.stderr)); assert!(text(&r.stderr).contains("no longer the archive"), "{}", text(&r.stderr)); assert_eq!(fs::read(t.at("d/b")).unwrap(), b"too\n"); // of `add` the first file was at that moment being deleted
    }
    // the archive in the folder, and nothing wrong: all goes but the archive, which was called a failure
    clean(&t.at("d")); t.put("d/a", "1\n"); t.ok(&["pack", "d", "-o", "d/in.glass", "--delete-originals"]); assert!(!t.at("d/a").exists()); assert_eq!(t.ok(&["cat", "d/in.glass", "a"]), "1\n");
}
/// A file with two names, changed after the comparison but with its old time, was deleted with the change.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn replace_sees_a_change_of_a_hard_link() {
    let t = Dir::new("hard"); t.shim(); let make = || { clean(&t.at("d")); let _ = fs::remove_file(t.at("d.glass")); t.put("d/a", "a\n"); fs::hard_link(t.at("d/a"), t.at("d/b")).unwrap(); fs::hard_link(t.at("d/a"), t.at("d/c")).unwrap(); };
    make(); let r = t.with(&[("T_MOVED", "cp -p d/a m; echo X > d/a; touch -r m d/a")], &["pack", "d", "--delete-originals"]); assert_eq!(r.status.code(), Some(1)); for f in ["a", "b", "c"] { assert_eq!(fs::read(t.at("d").join(f)).unwrap(), b"X\n") }
    make(); t.ok(&["pack", "d", "--delete-originals"]); assert!(!t.at("d").exists()); // without a change all three names go
}
/// `pack link/ --delete-originals` deleted the folder behind the link; without the slash it was refused.
#[test] fn replace_does_not_follow_a_link() {
    let t = Dir::new("link"); t.put("real/f", "1\n"); sys::symlink("real", t.at("ln")).unwrap(); for l in ["ln", "ln/", "ln//", "ln/.", "ln/./"] { t.err(&["pack", l, "-o", "x.glass", "--delete-originals"], "link"); } assert!(t.at("real/f").exists()); t.ok(&["pack", "ln/", "-o", "x.glass"]);
}
/// Folders that `add --delete-originals` could not delete stayed without a word, exit code 0; and when the packed folder was made again meanwhile, nothing said which files had been kept, or where.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn replace_says_what_stays() {
    let t = Dir::new("stays"); t.shim(); t.put("o/z", "1\n"); t.ok(&["pack", "o"]); t.put("d/in/a", "1\n"); let r = t.with(&[("T_GONE", "echo new > d/in/new")], &["add", "o.glass", "d", "--delete-originals"]);
    let e = text(&r.stderr); assert_eq!(r.status.code(), Some(1), "{e}"); assert!(e.contains("d/in: something new"), "{e}"); assert_eq!(e.matches("kept").count(), 1, "{e}"); assert!(t.at("d/in/new").exists() && !t.at("d/in/a").exists());
    t.put("p/a", "1\n"); t.put("p/b", "2\n"); let r = t.with(&[("T_GONE", "mkdir p; echo again > p/new; echo changed > p.glass-deleting/b")], &["pack", "p", "--delete-originals"]);
    let e = text(&r.stderr); assert_eq!(r.status.code(), Some(1), "{e}"); assert!(e.contains("kept b: it changed") && e.contains("is now in") && e.contains("p.glass-deleting"), "{e}"); assert_eq!(fs::read(t.at("p.glass-deleting/b")).unwrap(), b"changed\n");
}
/// An archive to which an `add` was just being finished was called unfinished, exit code 2.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn an_add_that_ends_while_we_look() {
    let t = Dir::new("ends"); t.shim(); t.put("d/a", "1\n"); t.put("e/b", "2\n"); t.ok(&["pack", "d", "-o", "x"]); t.ok(&["add", "x", "e/."]); let all = fs::read(t.at("x")).unwrap(); t.put("rest", &all[all.len() - 56..]);
    for a in [&["verify", "x"][..], &["ls", "x"], &["cat", "x", "b"], &["grep", "2", "x"]] {
        t.put("x", &all[..all.len() - 56]); let r = t.with(&[("T_LOCK", "cat rest >> x")], a); assert_eq!((r.status.code(), text(&r.stderr)), (Some(0), String::new()), "{a:?}"); assert!(a[0] != "ls" || r.stdout == b"a\nb\n");
    }
    t.put("x", &all[..all.len() - 56]); t.err(&["verify", "x"], "unfinished"); // and one that really was cut off still is
}
/// A file whose size the system gives as 0 (in /proc, or in a cloud folder) was stored empty without a word.
/// Only Linux: /proc
#[cfg(target_os = "linux")] #[test] fn files_that_hide_their_size() {
    let t = Dir::new("sizeless"); let r = t.run(&["pack", "/proc/self/fdinfo", "-o", "x.glass"]); let e = text(&r.stderr); assert_eq!(r.status.code(), Some(1), "{e}"); assert!(e.contains("0 has something in it"), "{e}");
    t.put("d/empty", ""); t.put("d/full", "1\n"); t.ok(&["pack", "d"]); // a file that is really empty is nothing special
}
/// The archive could not get its name on disks without hard links (FAT, cloud folders); what a killed run left blocked the next; a long name failed with --force.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn odd_disks_for_the_archive() {
    let t = Dir::new("odd-disk"); t.shim(); t.put("d/a", "1\n"); let long = format!("{}.glass", "n".repeat(246)); let none = ("T_NOTMP", "1");
    for (i, env) in [&[none, ("T_NOLINK", "1")][..], &[none], &[]].into_iter().enumerate() { for name in [format!("x{i}.glass"), long.clone()] {
        let _ = fs::remove_file(t.at(&name)); for f in [&[][..], &["--force"], &["--force"]] { let r = t.with(env, &[&["pack", "d", "-o", &name], f].concat()); assert_eq!(r.status.code(), Some(0), "{env:?} {f:?} {}", text(&r.stderr)); assert_eq!(t.ok(&["cat", &name, "a"]), "1\n") }
        let r = t.with(env, &["pack", "d", "-o", &name]); assert!(r.status.code() == Some(2) && text(&r.stderr).contains("already exists"));
        assert!(fs::read_dir(&t.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".partial-")), "something was left behind");
    } }
    // left-overs of a run with the same process number
    let mut c = Command::new("sh"); c.args(["-c", "echo left > y.glass.partial-$$; exec \"$0\" pack d -o y.glass"]).arg(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())).current_dir(&t.0).env("LD_PRELOAD", t.at("shim.so")).env("T_NOTMP", "1");
    let r = c.output().unwrap(); assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr)); assert_eq!(t.ok(&["cat", "y.glass", "a"]), "1\n");
}
/// The archive by a second name (hard link) in the folder was left out, and nothing said so.
#[test] fn the_archive_by_another_name() {
    let t = Dir::new("other-name"); t.put("h/a", "1\n"); t.ok(&["pack", "h"]); let old = fs::read(t.at("h.glass")).unwrap(); fs::hard_link(t.at("h.glass"), t.at("h/backup")).unwrap();
    let r = t.run(&["add", "h.glass", "h/."]); assert_eq!(r.status.code(), Some(1)); assert!(text(&r.stderr).contains("backup: the archive itself")); // it changes while we add
    fs::write(t.at("h.glass"), &old).unwrap(); let r = t.run(&["verify", "h.glass", "h"]); assert_eq!(r.status.code(), Some(1), "{}", text(&r.stdout));
    t.ok(&["pack", "h", "--force"]); assert_eq!(t.ok(&["ls", "h.glass"]), "a\nbackup\n"); assert_eq!(t.run(&["cat", "h.glass", "backup"]).stdout, old); // the old one is a file like any other
}
/// A file of the user's with the name of glasspack's working folder lost its permissions.
#[test] fn a_file_in_place_of_the_working_folder() {
    let t = Dir::new("in-the-way"); t.put("d/a", "1\n"); t.ok(&["pack", "d"]); t.put("o/.glass-partial", "mine\n"); let before = fs::metadata(t.at("o/.glass-partial")).unwrap().permissions(); t.ok(&["unpack", "d.glass", "-o", "o"]); assert_eq!(fs::read(t.at("o/a")).unwrap(), b"1\n");
    assert_eq!(fs::metadata(t.at("o/.glass-partial")).unwrap().permissions(), before); assert_eq!(fs::read(t.at("o/.glass-partial")).unwrap(), b"mine\n");
}

// ---- memory --------------------------------------------------------------------------------------------------------------
/// For tests that change the current folder of this process, which paths above 4096 bytes need.
static HERE: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// The highest memory a run took, in MB, and its result.
fn peak(t: &Dir, a: &[&str]) -> (f64, Output) {
    let o = t.cmd(a).env("GLASS_STATS", "1").output().unwrap(); let e = text(&o.stderr); let kb = e.lines().rev().find_map(|l| l.strip_prefix("peak ")).and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.); (kb / 1024., o)
}
/// Long targets of links, and messages about things left out, were in no plan: with a limit of 250M it took 467M.
#[test] fn memory_of_links_and_messages() {
    let t = Dir::new("mem-odd"); fs::create_dir_all(t.at("links")).unwrap(); let deep = format!("pipes/{}", vec!["d".repeat(200); 4].join("/")); fs::create_dir_all(t.at(&deep)).unwrap(); let long = "x/".repeat(if cfg!(target_os = "linux") { 1900 } else { 450 }); // no longer ones elsewhere
    for i in 0..60_000 { sys::symlink(format!("{i}/{long}"), t.at("links").join(i.to_string())).unwrap() }
    #[cfg(unix)] { let _here = HERE.lock(); std::env::set_current_dir(t.at(&deep)).unwrap(); for i in 0..90_000 { assert!(sys::fifo(i.to_string())) } std::env::set_current_dir("/").unwrap(); }
    for d in ["links", "pipes"] { let (mb, o) = peak(&t, &["pack", d, "--memory", "210M", "-j", "4"]); let e = text(&o.stderr); assert!(mb > 1. && mb < 210., "{d}: {mb} MB under a limit of 210M"); if o.status.code() == Some(2) { assert!(e.contains("error[memory]"), "{:.300}", e) } let (mb, o) = peak(&t, &["pack", d, "--memory", "1500M", "-o", "big.glass", "--force"]); assert!(mb < 1500. && o.status.code() < Some(2)) }
}
/// The error named a limit that did not work either: a dozen tries for a folder with many files.
#[test] fn the_limit_that_is_named_works() {
    let t = Dir::new("mem-names"); let name = "n".repeat(180); fs::create_dir_all(t.at("d")).unwrap(); for i in 0..100_000 { fs::File::create(t.at("d").join(format!("{name}{i}"))).unwrap(); } t.put("o/a.csv", format!("id,ms\n{}", (0..200_000).map(|i| format!("{i},{}\n", i * 7919 % 99_991)).collect::<String>())); t.ok(&["pack", "o", "--memory", "1G"]);
    for a in [&["pack", "d", "-o", "x.glass", "--force"][..], &["add", "o.glass", "d/."], &["query", "o.glass", "--sort", "ms", "-m", "1", "a.csv"], &["query", "o.glass", "--count-by", "ms", "-m", "1", "a.csv"], &["query", "o.glass", "a.csv", "--json"], &["verify", "o.glass", "o"], &["schema", "o.glass"], &["grep", "777", "o.glass", "-c"], &["cat", "o.glass", "a.csv"], &["verify", "o.glass"]] { for first in ["1M", "60M", "90M"] {
        let mut m = first.to_string(); let mut tries = 0;
        loop { let o = t.run(&[a, &["--memory", &m]].concat()); if o.status.code() < Some(2) { break } let e = text(&o.stderr); tries += 1; assert!(tries < 2 || first == "1M" && tries < 3, "{a:?}: {m} does not work either\n{e}"); m = e.split("--memory ").nth(1).unwrap_or_else(|| panic!("{a:?} {m}: {e}")).split_whitespace().next().unwrap().to_string() }
    } }
}

// ---- query and schema: wrong or missing answers -----------------------------------------------------------------------
/// Decimal commas, or commas in a text, were taken for the separator of the file: `foo;1,50;3` became the cells `foo;1` and `50;3`.
#[test] fn the_right_separator() {
    let t = Dir::new("separator"); let many = |row: &dyn Fn(usize) -> String| (0..3000).map(row).collect::<String>();
    let files: [(&str, String, String, &str); 9] = [ // file, header, rows, the second value of the first row
        ("eu.csv", "name;price;qty\n".into(), many(&|i| format!("n{i};{i},5{};{}\n", i % 10, i % 7)), "0,50"), ("eu.txt", "name;price;qty\n".into(), many(&|i| format!("n{i};{i},5{};{}\n", i % 10, i % 7)), "0,50"),
        ("name.tsv", "person\tcity\n".into(), many(&|i| format!("Smith, J{i}\tBern{i}\n")), "Bern0"), ("pipe.csv", "a|b|c\n".into(), many(&|i| format!("x,{i}|y,{i}|z\n")), "y,0"),
        ("plain.csv", "a,b;c\n".into(), many(&|i| format!("x{i},y;{i}\n")), "y;0"), ("tags.csv", "id,a;b;c\n".into(), many(&|i| format!("{i},{}\n", "t;".repeat(i % 4 + 1))), "t;"),
        ("quoted.csv", "a,\"b;c;d;e\"\n".into(), many(&|i| format!("{i},\"{i};1;2;3\"\n")), "0;1;2;3"), ("comma.tsv", "a,b\n".into(), many(&|i| format!("{i},x{i}\n")), "x0"), ("semi.csv", "a;b\n".into(), many(&|i| format!("{i};x{i}\n")), "x0")];
    for (f, h, r, _) in &files { t.put(&format!("d/{f}"), format!("{h}{r}")); t.put(&format!("s/{f}"), format!("{h}{}", r.lines().take(5).map(|l| format!("{l}\n")).collect::<String>())); } t.ok(&["pack", "d"]); t.ok(&["pack", "s"]);
    for a in ["d.glass", "s.glass"] { for (f, h, _, second) in &files { if *f == "eu.txt" && a == "s.glass" { continue } // too short to be seen as a table without the name
        let n = if h.contains('|') { 3 } else if f.starts_with("eu") { 3 } else { 2 };
        for p in [&[][..], &["--plain"]] { let o = t.ok(&[&["query", a, f, "--json", "-m", "1"], p].concat()); assert_eq!(o.matches("\":").count(), n, "{a} {f}: {o}"); assert!(o.contains(&format!("\":\"{second}\"")), "{a} {f}: {o}") }
        let s = t.ok(&["schema", a, f, "--json"]); assert_eq!(s.lines().count(), n, "{s}");
    } }
}
/// A byte order mark hid the first row, or the whole file, from query and schema.
#[test] fn a_byte_order_mark() {
    let t = Dir::new("bom"); let b = "\u{feff}"; let more = |f: &dyn Fn(usize) -> String| (2..3000).map(f).collect::<String>();
    t.put("d/a.json", format!("{b}{{\n \"a\": 1,\n \"b\": 2\n}}\n")); t.put("d/list.json", format!("{b}[\n {{\"a\": 1}},\n {{\"a\": 2}}\n]\n")); t.put("d/s.jsonl", format!("{b}{{\"a\":1}}\n{{\"a\":2}}\n")); t.put("d/l.jsonl", format!("{b}{{\"a\":1}}\n{}", more(&|i| format!("{{\"a\":{i}}}\n"))));
    t.put("d/s.csv", format!("{b}1,2\n3,4\n")); t.put("d/l.csv", format!("{b}1,x\n{}", more(&|i| format!("{i},y\n")))); t.put("d/h.csv", format!("{b}a,b\n1,2\n")); t.put("d/q.csv", format!("{b}\"a\",b\n1,2\n")); t.put("d/w.csv", format!("{b}\"1\n2\",5\n3,4\n")); t.ok(&["pack", "d"]);
    for p in [&[][..], &["--plain"], &["-j", "1"]] {
        for (f, c) in [("a.json", "a"), ("list.json", "a"), ("s.jsonl", "a"), ("l.jsonl", "a"), ("s.csv", "c1"), ("l.csv", "c1"), ("h.csv", "a"), ("q.csv", "a")] {
            let r = t.run(&[&["query", "d.glass", f, "--where", &format!("{c} = 1"), "--select", c], p].concat()); assert_eq!((text(&r.stdout), text(&r.stderr)), (format!("{c}\n1\n"), String::new()), "{f} {p:?}");
            assert_eq!(t.ok(&[&["query", "d.glass", f, "--sort", c, "--json", "-m", "1", "--select", c], p].concat()), format!("{{\"{c}\":1}}\n"), "{f}"); let s = t.ok(&["schema", "d.glass", f, "--json"]); assert!(s.contains(&format!("\"column\":\"{c}\",\"types\":[\"integer\"]")), "{s}");
        }
        assert_eq!(t.ok(&[&["query", "d.glass", "w.csv", "--json"], p].concat()), "{\"c1\":\"1\\n2\",\"c2\":5}\n{\"c1\":3,\"c2\":4}\n");
    }
}
/// `grep '^name'` did not find the first line of a file that begins with a byte order mark; ripgrep does.
#[test] fn grep_after_a_byte_order_mark() {
    let t = Dir::new("bom-grep"); let b = "\u{feff}"; let more = (0..3000).map(|i| format!("x{i},{i}\n")).collect::<String>(); t.put("d/a.txt", format!("{b}ab one\nab two\n{b}ab\n")); t.put("d/b.csv", format!("{b}ab,1\n{more}ab,9\n")); t.put("d/c.txt", format!("{b}ab")); t.put("d/e.csv", format!("{b}ab,1\n{more}ab,9\n{b}ab,1\n{more}ab,9\n")); t.ok(&["pack", "d"]);
    for (f, n) in [("a.txt", 3), ("b.csv", 3002), ("c.txt", 1), ("e.csv", 6004)] { for p in [&[][..], &["--plain"], &["-i"], &["-j", "1"]] {
        let (first, mark) = match f { "a.txt" => (2, 1), "b.csv" => (2, 0), "c.txt" => (1, 0), _ => (3, 1) }; let count = |a: &[&str]| { let o = t.run(&[&["grep"], a, &["d.glass", f, "-c"], p].concat()); text(&o.stdout).trim().rsplit(':').next().unwrap().parse::<usize>().unwrap_or(0) };
        assert_eq!((count(&["^ab"]), count(&["-v", "^ab"]), count(&["^\\x{FEFF}"])), (first, n - first, mark), "{f} {p:?}");
    } }
    assert!(t.ok(&["grep", "^ab one$", "d.glass"]).ends_with(":ab one\n")); assert_eq!(t.ok(&["grep", "two", "d.glass", "a.txt", "-C", "1"]).matches(b).count(), 1); // of the context only the mark in the middle of the file
}
/// The note about lines left out counted some of them not at all, at most 1000 of a file, and named the last as the first.
#[test] fn what_was_left_out() {
    let t = Dir::new("left-out"); let json = |n: usize, bad: &[usize]| { let mut s = String::new(); for i in 1..=n { s += &if bad.contains(&i) { format!("broken {i}\n") } else { format!("{{\"id\":{i},\"v\":{}}}\n", i * 7919 % 1000) } } s };
    t.put("d/a.jsonl", json(200_000, &[51])); t.put("d/b.jsonl", json(20, &[10])); t.put("d/c.jsonl", json(200_000, &(101..5101).collect::<Vec<_>>())); t.put("d/l.json", "[{\"a\":1},[{\"a\":2}]]\n");
    t.put("d/q.csv", (1..=300_000).map(|i| match i { 1 => "id,h\n".into(), 1001 | 250_001 => format!("{i},\"open,3\n"), _ => format!("{i},h{}\n", i % 9) }).collect::<String>()); t.ok(&["pack", "d"]);
    for (f, rows, note) in [(&["a.jsonl", "b.jsonl"][..], 200_018, "2 lines or records could not be read as JSON and were left out, the first at a.jsonl:51"), (&["c.jsonl"], 195_000, "5000 lines or records could not be read as JSON and were left out, the first at c.jsonl:101"),
        (&["b.jsonl"], 19, "1 lines or records could not be read as JSON and were left out, the first at b.jsonl:10"), (&["l.json"], 1, "1 lines or records could not be read as JSON and were left out, the first at l.json:1"), (&["q.csv"], 299_997, "2 lines or records could not be read as CSV and were left out, the first at q.csv:1001")] {
        for p in [&["-j", "1"][..], &["-j", "8"], &["--plain"]] { let r = t.run(&[&["query", "d.glass", "--count"], f, p].concat()); assert_eq!(text(&r.stdout), format!("{rows}\n"), "{f:?} {p:?}"); assert!(text(&r.stderr).contains(note), "{f:?} {p:?}: {}", text(&r.stderr)); }
    }
}
/// With --json an object laid out over several lines was printed so, though every record is one line.
#[test] fn one_line_for_each_record() {
    let t = Dir::new("one-line"); t.put("d/a.json", "{\n \"a\": 3,\n \"b\": {\n  \"c\": [1,\n 2]\n }\n}\n"); t.ok(&["pack", "d"]); let same = |s: String| s.replace(' ', "");
    for (a, w) in [(&["--select", "a,b"][..], "{\"a\":3,\"b\":{\"c\":[1,2]}}\n"), (&[], "{\"a\":3,\"b\":{\"c\":[1,2]}}\n"), (&["--count-by", "b"], "{\"b\":{\"c\":[1,2]},\"count\":1}\n"), (&["--select", "b", "--sort", "a"], "{\"b\":{\"c\":[1,2]}}\n")] { assert_eq!(same(t.ok(&[&["query", "d.glass", "--json"], a].concat())), w, "{a:?}") }
}
/// `like` did not find a text with a byte that is not UTF-8, as in files from old Windows programs.
#[test] fn like_and_other_bytes() {
    let t = Dir::new("like"); let mut b = b"id,name\n1,M\xfcller\n2,Meier\n".to_vec(); b.extend_from_slice("3,Möller\n4,M\n".as_bytes()); t.put("d/a.csv", &b); for i in 5..2000 { b.extend_from_slice(format!("{i},x{i}\n").as_bytes()) } t.put("d/b.csv", &b); t.ok(&["pack", "d"]);
    for f in ["a.csv", "b.csv"] { for p in [&[][..], &["--plain"]] { for (w, n) in [("name like 'M%r'", "3"), ("name like 'M_ller'", "2"), ("name like 'M__ller'", "0"), ("name like 'M%'", "4"), ("name not like '%' ", "0"), ("name like 'Möller'", "1"), ("name like 'M'", "1")] { let a = [&["query", "d.glass", f, "--where", w, "--count"], p].concat(); assert_eq!(if n == "0" { t.none(&a) } else { t.ok(&a) }, format!("{n}\n"), "{f} {w}") } } }
}
/// Numbers of more than 30 digits, or with an exponent, were compared as if rounded to 16 digits.
#[test] fn long_numbers_are_exact() {
    let t = Dir::new("long-numbers"); t.put("d/n.csv", "id,v\n11111111111111111111111111111116,1\n11111111111111111111111111111119,2\n0.00000000000000000000000000000000000001,3\n-1e40,4\n"); t.put("d/s.csv", "id,v\n1,1e23\n2,99999999999999999999999\n3,7e-2\n4,0.07\n5,-1e500\n6,1e500\n7,2e500\n8,0\n"); t.ok(&["pack", "d"]);
    for (w, v) in [("id = 11111111111111111111111111111116", "1\n"), ("id > 11111111111111111111111111111116", "2\n"), ("id > 0 and id < 1e-37", "3\n"), ("id < -9.99e39", "4\n"), ("id = -10000000000000000000000000000000000000000", "4\n")] { assert_eq!(t.ok(&["query", "d.glass", "n.csv", "--where", w, "--select", "v"]), format!("v\n{v}"), "{w}") }
    assert_eq!(t.ok(&["query", "d.glass", "s.csv", "--sort", "v desc", "--select", "id"]), "id\n7\n6\n1\n2\n3\n4\n8\n5\n"); assert_eq!(t.ok(&["query", "d.glass", "s.csv", "--where", "v = 0.07", "--count"]), "2\n"); assert_eq!(t.ok(&["query", "d.glass", "s.csv", "--where", "v = 1e23", "--select", "id"]), "id\n1\n");
}
/// `schema` read a JSON document of more than 256 KB from its inner lines, or said that it has no rows.
#[test] fn schema_of_a_large_document() {
    let t = Dir::new("large-json"); let items = |n: usize, sep: &str| (0..n).map(|i| format!("{{\"id\":{i},\"name\":\"n{i}\"}}")).collect::<Vec<_>>().join(sep);
    t.put("d/laid.json", format!("{{\n\"n\": 3,\n\"items\": [\n{}\n]\n}}\n", items(20_000, ",\n"))); t.put("d/one.json", format!("{{\"n\":3,\"items\":[{}]}}", items(20_000, ","))); t.put("d/docs.json", format!("{{\n\"n\": 3,\n\"items\": [\n{}\n]\n}}\n", items(2_000, ",\n")).repeat(9)); t.put("huge/h.json", format!("{{\"n\":3,\"items\":[{}]}}", items(800_000, ",")));
    t.ok(&["pack", "d"]); t.ok(&["pack", "huge"]);
    for f in ["laid.json", "one.json", "docs.json"] { let s = t.ok(&["schema", "d.glass", f]); for c in ["n ", "items ", "items[0] ", "items[0].id ", "items[0].name "] { assert!(s.contains(&format!("\n  {c}")), "{f}: {s}") } assert_eq!(s.lines().count(), 7, "{f}: {s}") }
    let r = t.run(&["schema", "huge.glass"]); assert_eq!(r.status.code(), Some(0)); assert!(text(&r.stderr).contains("too long to look at"), "{}", text(&r.stderr)); // it says that it does not know
}
/// `schema` looked only at the first stored piece of a file, so its answer hung on repeats and on the size of the blocks; of more than 20 files with a short one it said that they are too long.
#[test] fn schema_of_files_in_pieces() {
    let t = Dir::new("pieces"); let mut k = 7u64; let mut word = || { k ^= k << 13; k ^= k >> 7; k ^= k << 17; format!("{k:016x}") }; let shared: String = (0..2500).map(|_| word()).collect();
    for i in 0..60 { // what all share lies in the middle of a JSON value, of a text and of a table
        let own: String = (0..200).map(|_| word()).collect(); t.put(&format!("d/{i}.json"), format!("{{\"own\":\"{own}\",\"shared\":\"{shared}\",\"n\":{i}}}"));
        t.put(&format!("d/{i}.txt"), format!("begin {i}\n{shared}\n{}", format!("step {i} of 60 took {i} ms\n").repeat(20))); t.put(&format!("d/{i}.csv"), format!("id,text\n{i},{own}\n7,{shared}\n{i}.5,x\n"));
    }
    let docs = (0..40_000).map(|i| format!("{{\"id\":{i}}}")).collect::<Vec<_>>().join(","); for i in 0..25 { t.put(&format!("d/long{i}.json"), format!("{{\"no\":{i},\"items\":[{docs}],\"end\":{i}}}")) }
    let mut all = vec![]; for b in ["zstd:9", "zstd:3", "small", "xz:6", "zstd:17"] { t.ok(&["pack", "d", "-f", "--backend", b]); let o = t.run(&["schema", "d.glass", "--all"]); assert!(!text(&o.stderr).contains("too long"), "{b}: {}", text(&o.stderr)); all.push(text(&o.stdout)) }
    for s in &all { assert!(*s == all[0], "{s}\n{}", all[0]) } let s = &all[0]; assert!(!s.contains("(0 rows read)"), "{s}");
    for x in ["json: 60 files", "json: 25 files", "csv: 60 files", "(180 rows read)", "text: 60 files", "     1200  step {v1} of {v2} took {v3} ms\n", "\n  end "] { assert!(s.contains(x), "{x}: {s}") }
    t.ok(&["pack", "d", "-f"]); let o = t.run(&["schema", "d.glass", "--all", "--memory", "100M"]); assert_eq!(text(&o.stdout), *s, "{}", text(&o.stderr));
}
/// A part of a template never held a space, so nobody could take a line of a web server log apart, and the note did not say why.
#[test] fn templates_between_quotes_and_brackets() {
    let t = Dir::new("template"); let q = |f: &str, p: &str| { let o = t.run(&["query", "d.glass", f, "--json", "--parse", p]); assert_eq!(o.status.code(), Some(o.stdout.is_empty() as i32), "{p}: {}", text(&o.stderr)); (text(&o.stdout), text(&o.stderr)) };
    t.put("d/web.log", "h1 - - [01/Aug/1995:00:00:01 -0400] \"GET / HTTP/1.0\" 200 18\nh2 - - [02/Aug/1995:00:00:01 -0400] \"\" 400 -\n");
    t.put("d/x.log", "a \"say \\\"hi\\\" you\" 5\nb \"C:\\dir\\\" 6\nc (one two) [] <x@y.z> 'it is' {k v}\nd user=\"ann lee\" zip=\"1 2\" ip=3\n"); t.put("d/latin.log", b"e \"caf\xe9 noir\" 7\n"); t.ok(&["pack", "d"]);
    assert_eq!(q("web.log", "{host} - - [{t}] \"{req}\" {status} {bytes}").0, "{\"host\":\"h1\",\"t\":\"01/Aug/1995:00:00:01 -0400\",\"req\":\"GET / HTTP/1.0\",\"status\":200,\"bytes\":18}\n{\"host\":\"h2\",\"t\":\"02/Aug/1995:00:00:01 -0400\",\"req\":null,\"status\":400,\"bytes\":\"-\"}\n");
    assert_eq!(q("x.log", "{n} \"{s}\" {k}").0, "{\"n\":\"a\",\"s\":\"say \\\\\\\"hi\\\\\\\" you\",\"k\":5}\n{\"n\":\"b\",\"s\":\"C:\\\\dir\\\\\",\"k\":6}\n");
    assert_eq!(q("x.log", "({a}) [{b}] <{c}> '{d}' {{e}}").0, "{\"a\":\"one two\",\"b\":null,\"c\":\"x@y.z\",\"d\":\"it is\",\"e\":\"k v\"}\n"); assert_eq!(q("x.log", "c ({}) [{_}] <{c}").0, "{\"c\":\"x@y.z>\"}\n");
    let (o, e) = q("x.log", "user=\"{u}\" ip={ip}"); assert_eq!(o, ""); assert!(e.contains("one word, or all between"), "{e}"); // never past the closing sign
    assert_eq!(q("x.log", "user={u} zip").0, ""); assert_eq!(q("x.log", "({a} {b})").0, "{\"a\":\"one\",\"b\":\"two\"}\n"); assert_eq!(t.ok(&["query", "d.glass", "latin.log", "--parse", "\"{x}\" {n}", "--select", "n"]), "n\n7\n");
}
/// Of a table with a name twice, `schema` put the values of both in one column; and nothing said how to use a header that does not look like one.
#[test] fn names_that_are_no_help() {
    let t = Dir::new("names"); t.put("d/two.csv", "a,b,a\n1,2,x\n"); t.put("d/pandas.csv", ",a,b\n0,1,x\n1,2,y\n"); t.ok(&["pack", "d"]);
    let s = t.ok(&["schema", "d.glass", "two.csv", "--header", "yes", "--json"]); assert!(s.lines().nth(0).unwrap().contains("\"integer\"") && s.lines().nth(2).unwrap().contains("\"text\"") && !s.contains("empty"), "{s}");
    assert!(text(&t.run(&["query", "d.glass", "pandas.csv", "--where", "a = 1"]).stderr).contains("--header yes")); assert_eq!(t.ok(&["query", "d.glass", "pandas.csv", "--where", "a = 1", "--select", "b", "--header", "yes"]), "b\nx\n");
}
/// Columns behind the first MiB of a header "did not exist"; and the names of all files were in no memory limit.
#[test] fn very_long_headers() {
    let t = Dir::new("long-header"); let n = 40_000; let x = "x".repeat(30); t.put("d/w.csv", format!("{}\n{}\n", (0..n).map(|i| format!("c{i}_{x}")).collect::<Vec<_>>().join(","), (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(","))); t.ok(&["pack", "d"]);
    assert_eq!(t.ok(&["query", "d.glass", "--where", &format!("c39999_{x} = 39999"), "--count"]), "1\n");
    for f in 0..12 { t.put(&format!("m/{f}.csv"), format!("{}\n1\n", (0..200_000).map(|i| format!("{f}{i}x")).collect::<Vec<_>>().join(",")).replacen(&format!("{f}0x"), "c1", 1)); } t.ok(&["pack", "m"]);
    let (mb, o) = peak(&t, &["query", "m.glass", "--where", "c1 >= 0", "--select", "c1", "-j", "1", "--memory", "110M"]); assert!(mb > 1. && mb < 110., "{mb} MB under a limit of 110M"); let e = text(&o.stderr); assert!(e.contains("error[memory]"), "{e:.300}");
    let m = e.split("--memory ").nth(1).unwrap().split_whitespace().next().unwrap().to_string(); assert_eq!(t.ok(&["query", "m.glass", "--where", "c1 >= 0", "--count", "--memory", &m]), "12\n");
}
/// A text in quotes could not end in a backslash; and the advice for `1.2.3` was to write 1.2.3.
#[test] fn conditions_that_could_not_be_written() {
    let t = Dir::new("where"); t.put("d/a.csv", "id,p,v\n1,C:\\dir\\,1.2.3\n2,C:\\dir,1.2.4\n3,it's,1\n"); t.ok(&["pack", "d"]);
    for (w, id) in [("p = 'C:\\dir\\'", "1"), ("p = \"C:\\dir\\\"", "1"), ("p = 'it\\'s'", "3"), ("p = 'it''s'", "3"), ("v = 1.2.3", "1"), ("v > '1.2.3'", "2")] { assert_eq!(t.ok(&["query", "d.glass", "--where", w, "--select", "id"]), format!("id\n{id}\n"), "{w}") }
    assert!(text(&t.run(&["query", "d.glass", "--where", "v < 1.2.3"]).stderr).contains("write '1.2.3' in quotes"));
}

// ---- time, and archives that somebody made by hand ----------------------------------------------------------------------
/// `unpack -o` took an empty folder away and put a new one in its place: owner, permissions and access list were lost, and it failed where the folder around it may not be written to.
#[test] fn an_empty_folder_stays() {
    use sys::{ino, Meta}; let t = Dir::new("empty-folder"); t.put("d/a", "1\n"); t.put("d/in/b", "2\n"); t.ok(&["pack", "d"]); fs::create_dir_all(t.at("top/mine")).unwrap();
    let mode = |p: &str, m| sys::chmod(t.at(p), m).unwrap(); mode("top/mine", 0o3775); let before = (ino(t.at("top/mine")), fs::metadata(t.at("top/mine")).unwrap().mode()); mode("top", 0o555);
    t.ok(&["unpack", "d.glass", "-o", "top/mine"]); let now = (ino(t.at("top/mine")), fs::metadata(t.at("top/mine")).unwrap().mode()); mode("top", 0o755); assert_eq!(now, before); assert_eq!(fs::read(t.at("top/mine/in/b")).unwrap(), b"2\n"); assert_eq!(fs::read_dir(t.at("top/mine")).unwrap().count(), 2);
    fs::rename(t.at("d"), t.at("old")).unwrap(); fs::create_dir(t.at("d")).unwrap(); let before = ino(t.at("d")); t.ok(&["unpack", "d.glass"]); assert_eq!(ino(t.at("d")), before); // also without -o
}
/// `schema` kept the columns of all groups of files in no memory limit.
#[test] fn memory_of_many_groups() {
    let t = Dir::new("mem-groups"); for f in 0..3000 { t.put(&format!("d/{f}.csv"), format!("{}\n{}\n", (0..300).map(|c| format!("name{f}x{c}")).collect::<Vec<_>>().join(","), vec!["1"; 300].join(","))) } t.ok(&["pack", "d"]);
    let (mb, o) = peak(&t, &["schema", "d.glass", "--all", "--memory", "100M"]); assert!(mb > 1. && mb < 100., "{mb} MB under a limit of 100M"); assert!(text(&o.stderr).contains("for want of memory"), "{}", text(&o.stderr)); let r = t.run(&["schema", "d.glass", "--all", "--memory", "2G"]); assert_eq!(text(&r.stdout).matches("csv: 1 file").count(), 1500); // as many files as are looked at
}
/// With --json, values in columns for which the header has no name were left out without a word.
#[test] fn values_beyond_the_header() {
    let t = Dir::new("beyond"); t.put("d/s.csv", "a,b\n1,2,3\n4,5\n6,7,\n"); t.put("d/l.csv", format!("a,b\n{}", (0..3000).map(|i| if i % 3 == 0 { format!("{i},2,3\n") } else { format!("{i},2\n") }).collect::<String>())); t.put("d/q.csv", "a,b\n1,\"x\ny\",3\n4,5\n"); t.ok(&["pack", "d"]);
    for (f, n) in [("s.csv", 1), ("l.csv", 1000), ("q.csv", 1)] { for p in [&[][..], &["--plain"], &["-j", "1"]] {
        assert!(text(&t.run(&[&["query", "d.glass", f, "--json", "--all"], p].concat()).stderr).contains(&format!("{n} rows have more values")), "{f} {p:?}"); for a in [&["--all"][..], &["--json", "--select", "a,_text", "--all"], &["--count"], &["--where", "_line > 0"]] { assert_eq!(text(&t.run(&[&["query", "d.glass", f], a, p].concat()).stderr), "", "{f} {a:?}") }
        // whoever names a column does not see what is behind the last
        let said = if n == 1 { "1 row has more values".into() } else { format!("{n} rows have more values") }; for a in [&["--select", "a", "--all"][..], &["--where", "a > 0"], &["--where", "a = 'none'"], &["--count-by", "a"], &["--avg", "b"], &["--count", "--where", "b = 2"], &["--sort", "a"]] { let e = text(&t.run(&[&["query", "d.glass", f], a, p].concat()).stderr); assert!(e.contains(&said) && e.contains("only in _text"), "{f} {a:?} {p:?}: {e}") }
    } }
}
/// `--sort name` read a column of texts again from its start for every row: 40,000 rows took 3 s, a whole block practically did not end.
#[test] fn a_column_used_twice() {
    let t = Dir::new("twice"); let word = |i: usize| format!("{:x}", (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (i % 20)); let n = 120_000;
    t.put("d/a.csv", format!("id,name,ms\n{}", (0..n).map(|i| format!("{i},{},{}\n", word(i), i % 100)).collect::<String>())); t.put("d/a.jsonl", (0..n).map(|i| format!("{{\"id\":{i},\"name\":\"{}\",\"ms\":{}}}\n", word(i), i % 100)).collect::<String>()); t.ok(&["pack", "d"]);
    for f in ["a.csv", "a.jsonl"] { for a in [&["--sort", "name", "-m", "5"][..], &["--select", "name,name"], &["--select", "id,name", "--sort", "name desc", "-m", "3"], &["--count-by", "name", "-m", "2"]] {
        let run = |p: &[&str]| { let mut c = t.cmd(&[&["query", "d.glass", f, "-j", "1"], a, p].concat()).stdout(fs::File::create(t.at("out")).unwrap()).stderr(std::process::Stdio::null()).spawn().unwrap(); let s = std::time::Instant::now();
            while c.try_wait().unwrap().is_none() { if s.elapsed().as_secs() >= 12 * speed::slack() as u64 { c.kill().unwrap(); c.wait().unwrap(); panic!("{f} {a:?} {p:?}: still running after {:?}", s.elapsed()) } std::thread::sleep(std::time::Duration::from_millis(5)) } fs::read(t.at("out")).unwrap() };
        assert!(run(&[]) == run(&["--plain"]), "{f} {a:?}");
    } }
}
/// Reading a table with very many columns and few lines of each kind took more memory than --memory; so did an archive of 2 KB made for it.
#[test] fn memory_of_many_columns() {
    let t = Dir::new("mem-columns"); let mut s = String::new(); let mut x = 7u32; let mut any = |n: u32| { x = x.wrapping_mul(1_103_515_245).wrapping_add(12345); (x >> 16) % n };
    for w in 0..1100 { let base: Vec<u32> = (0..6000 - w).map(|_| any(12)).collect(); for _ in 0..6 { for (c, b) in base.iter().enumerate() { if c > 0 { s.push(',') } s.push_str(&(b + any(2)).to_string()) } s.push('\n') } } // every six lines have another number of columns
    t.put("d/w.txt", &s); t.ok(&["pack", "d"]);
    t.put("many.glass", include_bytes!("many-columns.glass"));
    for a in [&["verify", "d.glass"][..], &["cat", "d.glass", "w.txt"], &["grep", "-c", "7,7,7,7", "d.glass"], &["unpack", "d.glass", "-o", "back"]] { for m in ["170M", "200M", "400M"] {
        let _ = fs::remove_dir_all(t.at("back")); let (mb, o) = peak(&t, &[a, &["--memory", m]].concat()); assert_eq!(o.status.code(), Some(0), "{a:?}"); assert!(mb > 1. && mb < m.trim_end_matches('M').parse().unwrap(), "{a:?}: {mb} MB under a limit of {m}");
        if a[0] == "cat" { assert!(o.stdout == s.as_bytes()) } if a[0] == "grep" { assert_eq!(text(&o.stdout).trim().trim_start_matches("w.txt:"), s.lines().filter(|l| l.contains("7,7,7,7")).count().to_string()) }
    } }
    assert!(fs::read(t.at("back/w.txt")).unwrap() == s.as_bytes()); for a in ["verify", "ls"] { let (mb, o) = peak(&t, &[a, "many.glass", "--memory", "200M"][..if a == "ls" { 2 } else { 4 }]); assert!(mb > 1. && mb < 200., "{a}: {mb} MB"); assert!(o.status.code().is_some_and(|c| c < 3)) }
}
/// A folder with very long paths took any amount of memory before the limit was looked at.
#[test] fn memory_of_long_paths() {
    let t = Dir::new("mem-paths"); let deep = vec!["d".repeat(250); 14].join("/"); fs::create_dir_all(t.at("p")).unwrap(); let _here = HERE.lock();
    if cfg!(windows) { let d = t.at("p").join(&deep); fs::create_dir_all(&d).unwrap(); for i in 0..60_000 { fs::File::create(d.join(i.to_string())).unwrap(); } } else {
    std::env::set_current_dir(t.at("p")).unwrap(); // a path is no longer than 4096 bytes on Linux, and the current folder no longer than 260 on Windows
    for d in deep.split('/') { fs::create_dir(d).unwrap(); std::env::set_current_dir(d).unwrap() } for i in 0..60_000 { fs::File::create(i.to_string()).unwrap(); } std::env::set_current_dir("/").unwrap(); }
    let (mb, o) = peak(&t, &["pack", "p", "--memory", "150M"]); assert!(mb > 1. && mb < 150., "{mb} MB under a limit of 150M"); assert!(text(&o.stderr).contains("error[memory]"));
}
/// A made-up archive in which a file's first piece is empty: query ended in a panic.
#[test] fn a_first_piece_that_is_empty() {
    let t = Dir::new("empty-piece"); t.put("x.glass", include_bytes!("empty-piece.glass")); for a in [&["query", "x.glass", "--where", "a=1", "--count"][..], &["query", "x.glass"], &["query", "x.glass", "--json", "--sort", "a"], &["schema", "x.glass"], &["grep", "1", "x.glass"], &["verify", "x.glass"]] { let r = t.run(a); assert!(r.status.code().is_some_and(|c| c < 3) && !text(&r.stderr).contains("panicked"), "{a:?}: {}", text(&r.stderr)) }
}
/// `ls -l` sent the target of a link to the terminal as it is: an archive could change the terminal's colours or title.
/// Only Unix: on Windows no file can have such a name
#[cfg(unix)] #[test] fn no_control_characters_on_a_terminal() {
    let t = Dir::new("terminal"); fs::create_dir(t.at("d")).unwrap(); sys::symlink("\x1b[31mred", t.at("d/l")).unwrap(); t.put("d/n\x1b[31m", ""); t.ok(&["pack", "d"]);
    for a in [&["ls", "-l", "d.glass"][..], &["ls", "d.glass"]] {
        let (s, mut m) = sys::terminal(0);
        assert!(t.cmd(a).stdout(s).status().unwrap().success()); let mut b = [0; 4000]; let n = std::io::Read::read(&mut m, &mut b).unwrap(); let o = text(&b[..n]); assert!(o.contains("n?[31m") && !o.contains('\x1b') && (a.len() < 3 || o.contains("-> ?[31mred")), "{o:?}");
    }
}
/// A table whose lines are so long that few fit in 64 KB is not seen as a table when the file is not called .csv.
#[test] #[ignore = "open: the fix changes the bytes of archives, not decided"] fn a_wide_table_in_a_txt_file() {
    let t = Dir::new("wide-txt"); let n = 9000; let row = |i: usize| (0..n).map(|c| (c * i % 97).to_string()).collect::<Vec<_>>().join(","); t.put("d/a.txt", format!("{}\n{}", (0..n).map(|i| format!("c{i}")).collect::<Vec<_>>().join(","), (0..40).map(|i| row(i) + "\n").collect::<String>())); t.ok(&["pack", "d"]); assert_eq!(t.ok(&["query", "d.glass", "--count"]), "40\n");
}

// ---- known before this review, and without a test of their own until now ----------------------------------------------
/// `cat` of many small files unpacked a block again for every file: 100 s for 17,000. Now a few hundredths of a second.
#[test] fn many_small_files_are_quick() {
    let t = Dir::new("quick"); let mut all = String::new();
    for i in 0..6000 { let b = format!("{i}\n{}\n", (0..60).map(|k| format!("{:x} ", (i * 7919 + k * k * 104729) * 2654435761u64)).collect::<String>()); t.put(&format!("d/{:02}/{i:05}.txt", i / 500), &b); all += &b }
    t.ok(&["pack", "d"]); let first: String = all.lines().step_by(2).map(|l| format!("{l}\n")).collect();
    for (a, want) in [(&["cat", "d.glass", "*"][..], &all), (&["cat", "d.glass", "*", "--lines", "1"], &first)] { for j in ["1", "16"] {
        let began = std::time::Instant::now(); assert!(t.ok(&[a, &["-j", j]].concat()) == *want, "{a:?}"); assert!(began.elapsed().as_secs() < 5 * speed::slack() as u64, "{a:?} -j {j}: {:?}", began.elapsed());
    } }
}
/// What is printed of a damaged archive, and which error is told, depended on the number of threads and on luck.
#[test] fn damage_is_told_the_same_way_by_any_number_of_threads() {
    let t = Dir::new("damage"); let mut x = 1u64; for f in 0..12 { let b: String = (0..60_000).map(|i| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); format!("{i},{},{:x},hit\n", x >> 50, x >> 20) }).collect(); t.put(&format!("d/{f:02}.csv"), format!("id,n,h,w\n{b}")); }
    t.ok(&["pack", "d"]); let mut b = fs::read(t.at("d.glass")).unwrap(); let n = b.len(); for k in [4, 5, 7] { b[n * k / 9] ^= 1 } fs::write(t.at("d.glass"), b).unwrap();
    for a in [&["cat", "d.glass", "*"][..], &["cat", "d.glass", "*", "--json"], &["cat", "d.glass", "*", "--lines", "5:"], &["grep", "hit", "d.glass", "--all"], &["grep", "7,", "d.glass", "-c"], &["query", "d.glass", "--where", "n < 9000", "--all"], &["query", "d.glass", "--count"], &["query", "d.glass", "--sort", "n", "-m", "9"], &["verify", "d.glass"]] {
        let one = t.run(&[a, &["-j", "1"]].concat()); assert_eq!(one.status.code(), Some(2), "{a:?}"); assert!(text(&one.stderr).contains("damaged"));
        for j in ["2", "3", "16", "16", "16"] { let o = t.run(&[a, &["-j", j]].concat()); assert!(o.status.code() == Some(2) && o.stdout == one.stdout, "{a:?} -j {j}: other output"); if a[0] != "verify" { assert_eq!(text(&o.stderr), text(&one.stderr), "{a:?} -j {j}") } }
    }
}
/// `verify` and `unpack` named another damaged block from run to run: the one that a thread happened to meet first.
#[test] fn the_first_damaged_block_is_named() {
    let t = Dir::new("damage-first"); let mut x = 1u64; for f in 0..40 { let b: Vec<u8> = (0..1_500_000).map(|_| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); b"abcdefghijklmnop \n"[(x >> 40) as usize % 18] }).collect(); t.put(&format!("d/{f:02}.txt"), b); }
    t.ok(&["pack", "d"]); let mut b = fs::read(t.at("d.glass")).unwrap(); let n = b.len(); for k in 1..12 { b[n * k / 12] ^= 0x55 } fs::write(t.at("d.glass"), b).unwrap();
    for (a, code) in [(&["verify", "d.glass"][..], 2), (&["unpack", "d.glass", "-o", "o"], 1)] { let one = t.run(&[a, &["-j", "1"]].concat()); assert_eq!(one.status.code(), Some(code)); assert!(text(&one.stderr).contains("damaged")); for _ in 0..10 { for j in ["2", "8", "16"] { let _ = fs::remove_dir_all(t.at("o")); assert_eq!(text(&t.run(&[a, &["-j", j]].concat()).stderr), text(&one.stderr), "{a:?} -j {j}") } } }
}

/// `pack --force` put the archive in the place of any file, though the help spoke of "an existing archive".
#[test] fn force_replaces_only_archives() {
    use sys::symlink; let t = Dir::new("force-any"); t.put("d/a", "1\n"); t.ok(&["pack", "d"]); let whole = fs::read(t.at("d.glass")).unwrap(); let no = |o: &str| { let e = t.err(&["pack", "d", "-o", o, "--force"], "exists"); assert!(e.contains(o) && e.contains("-o"), "{e}"); e };
    for (n, b) in [("notes.txt", &b"mine\n"[..]), ("short", b"\x89tf"), ("x.glass", b"no archive, only called so\n"), ("late", &[b"mine\n", &b"0".repeat(60)[..], b"tfs-end\n"].concat())] { t.put(n, b); no(n); assert_eq!(fs::read(t.at(n)).unwrap(), b, "{n}"); let e = t.err(&["pack", "d", "-o", n], "exists"); assert!(!e.contains("--force"), "{e}") }
    symlink("notes.txt", t.at("l1")).unwrap(); symlink("nowhere", t.at("l2")).unwrap(); symlink("d.glass", t.at("l3")).unwrap(); assert!(!no("l1").contains("leads to")); no("l2"); assert!(no("l3").contains("d.glass")); for l in ["l1", "l2", "l3"] { assert!(fs::symlink_metadata(t.at(l)).unwrap().is_symlink()) } assert_eq!(fs::read(t.at("d.glass")).unwrap(), whole);
    #[cfg(unix)] { use std::os::unix::fs::FileTypeExt; sys::fifo(t.at("pipe")); no("pipe"); assert!(fs::symlink_metadata(t.at("pipe")).unwrap().file_type().is_fifo()); t.err(&["pack", "d", "-o", "/dev/null", "--force"], "exists"); assert!(fs::metadata("/dev/null").unwrap().file_type().is_char_device()) }
    // archives, whole or damaged, and an empty file may go
    let (mut head, mut end) = (whole.clone(), whole.clone()); head[0] = b'x'; let n = end.len(); end[n - 1] = b'x'; for (n, b) in [("ok", &whole[..]), ("head", &head), ("end", &end), ("half", &whole[..whole.len() / 2]), ("empty", b"")] { t.put(n, b); t.ok(&["pack", "d", "-o", n, "--force"]); assert_eq!(fs::read(t.at(n)).unwrap(), whole, "{n}") }
    t.put("dark", "mine\n"); sys::chmod(t.at("dark"), 0).unwrap(); if fs::read(t.at("dark")).is_err() { assert!(no("dark").contains("cannot be read")) }
}
/// Options that count for nothing beside others were taken without a word.
#[test] fn options_are_not_ignored_in_silence() {
    let t = Dir::new("ignored"); t.put("d/a.csv", "x,y\n1,2\n3,4\n5,6\n"); t.ok(&["pack", "d"]); fs::write(t.at("home/glasspack/config.toml"), "threads = 2\nmemory = \"1G\"\n").unwrap(); let g = ["grep", ",", "d.glass"]; let q = ["query", "d.glass"];
    for (a, b, names) in [(&g[..], &["-c", "-m", "1"][..], ["--limit", "--count"]), (&g, &["--limit=200", "--count"], ["--limit", "--count"]), (&g, &["-c", "--skip", "1"], ["--skip", "--count"]), (&g, &["-c", "--width", "50"], ["--width", "--count"]), (&g, &["-l", "--width", "50"], ["--width", "--files"]),
        (&g, &["-C", "1", "-A", "1", "-B", "1"], ["--context", "--before-context"]), (&g, &["-c", "-C", "1"], ["--count", "--context"]), (&g, &["--width", "39"], ["--width", "40"]), (&q, &["--count", "-m", "1"], ["--limit", "--count"]), (&q, &["--count", "--skip", "2"], ["--skip", "--count"]), (&q, &["--count", "--select", "x"], ["--count", "--select"]),
        (&q, &["--parse", "{a}", "--header", "no"], ["--header", "--parse"]), (&["help", "grep"], &["--all"], ["--all", "command"])] { let e = t.err(&[a, b].concat(), "usage"); assert!(names.iter().all(|n| e.contains(n)) && e.contains("fix:"), "{e}"); }
    // refused before any work: the archive is not even looked for
    t.err(&["grep", "x", "nowhere.glass", "-c", "-m", "1"], "usage");
    for a in [&["-c"][..], &["-c", "--all"], &["-c", "-i", "--json"], &["-l", "-m", "1"], &["-l", "--skip", "0", "--all"], &["-m", "1", "--skip", "1"], &["--all", "--skip", "1"], &["-m", "1", "--width", "40"], &["-C", "1", "-A", "0"], &["-C", "1", "-B", "0", "-m", "1"], &["-A", "1", "-B", "1"], &["--json", "-C", "1"], &["-n", "-c"], &["--all", "--width", "50"], &["--all", "-m", "1"]] { t.ok(&[&g, a].concat()); }
    for a in [&["--count"][..], &["--count", "--all"], &["--count", "--header", "no", "--json"], &["--count", "--where", "x > 1"], &["--count-by", "x", "-m", "1", "--sort", "x"], &["--sort", "x", "--skip", "1", "-m", "1"], &["--parse", "{a},{b}", "--count"], &["--parse", "{a},{b}", "--select", "a", "--all"]] { t.ok(&[&q, a].concat()); } t.ok(&["help", "--all"]); t.ok(&["help", "grep"]);
}
/// Owner and group of a file are not in the archive: `--delete-originals` deleted the file, and they were lost without a word.
/// Only Unix: groups
#[cfg(unix)] #[test] fn replace_tells_that_the_group_is_lost() {
    use std::os::unix::fs::{chown, lchown, MetadataExt}; let t = Dir::new("group"); t.put("d/a", "1\n"); let own = fs::metadata(t.at("d/a")).unwrap().gid(); let gid = |p: &str| fs::symlink_metadata(t.at(p)).unwrap().gid();
    t.put("mine/a", "1\n"); t.put("mine/in/b", "2\n"); sys::symlink("a", t.at("mine/l")).unwrap(); t.ok(&["pack", "mine", "--delete-originals"]); assert!(!t.at("mine").exists()); // the user's own: all goes, as before
    let mut g = [0; 64]; let n = unsafe { libc::getgroups(64, g.as_mut_ptr()) }; let Some(&other) = g[..n.max(0) as usize].iter().find(|&&g| g != own && chown(t.at("d/a"), None, Some(g)).is_ok()) else { eprintln!("no second group here: only the first part was tested"); return };
    let mode = |p: &str, m| sys::chmod(t.at(p), m).unwrap(); let give = |p: &str| lchown(t.at(p), None, Some(other)).unwrap(); let kept = |a: &[&str], n: usize| { let r = t.run(a); let e = text(&r.stderr); assert_eq!(r.status.code(), Some(1), "{e}"); assert!(e.contains("its group is") && e.contains(&format!("{n} w")) && e.contains("owner or group"), "{e}"); e };
    for f in ["d/b", "d/c/x", "d/e/y"] { t.put(f, "2\n") } for l in ["l", "m"] { sys::symlink("a", t.at("d").join(l)).unwrap() } for f in ["d/l", "d/c"] { give(f) }
    let e = kept(&["pack", "d", "--delete-originals"], 3); assert!(e.contains("kept a:") && e.contains("kept c:") && e.contains("kept l:"), "{e}"); for (f, there) in [("a", true), ("b", false), ("c", true), ("c/x", false), ("e", false), ("l", true), ("m", false)] { assert_eq!(fs::symlink_metadata(t.at("d").join(f)).is_ok(), there, "{f}") } assert_eq!((gid("d/a"), gid("d/c"), gid("d/l")), (other, other, other));
    t.put("one", "1\n"); t.put("two", "2\n"); give("one"); kept(&["add", "d.glass", "one", "two", "--delete-originals"], 1); assert!(t.at("one").exists() && !t.at("two").exists()); kept(&["add", "d.glass", "one", "--delete-originals"], 1); // also when it is in the archive already
    t.put("f/x", "1\n"); t.put("f/y", "2\n"); give("f/x"); kept(&["add", "d.glass", "f/.", "--delete-originals"], 1); assert!(t.at("f/x").exists() && !t.at("f/y").exists());
    // a group that comes from the folder comes back from it: beside a folder that goes, and inside one that stays
    fs::create_dir(t.at("up")).unwrap(); give("up"); mode("up", 0o2755); t.put("up/s/a", "1\n"); t.put("up/s/in/b", "2\n"); t.put("up/f", "3\n"); mode("up/s", 0o755); mode("up/s/in", 0o755); assert_eq!((gid("up/s"), gid("up/s/in/b")), (other, other));
    t.ok(&["pack", "up/s", "--delete-originals"]); assert!(!t.at("up/s").exists()); t.ok(&["unpack", "up/s.glass", "-o", "up/s"]); assert_eq!((gid("up/s"), gid("up/s/a"), gid("up/s/in/b")), (other, other, other)); t.ok(&["add", "up/s.glass", "up/f", "--delete-originals"]); assert!(!t.at("up/f").exists());
    fs::create_dir(t.at("g")).unwrap(); give("g"); mode("g", 0o2755); t.put("g/a", "1\n"); let r = t.run(&["pack", "g", "--delete-originals"]); assert!(text(&r.stderr).contains("setgid") && !text(&r.stderr).contains("its group"), "{}", text(&r.stderr)); assert!(t.at("g").exists() && !t.at("g/a").exists()); t.ok(&["unpack", "g.glass"]); assert_eq!(gid("g/a"), other);
}

/// The same for a file of another owner, played here: being root is not needed to test it.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn replace_keeps_the_file_of_another_owner() {
    let t = Dir::new("owner"); t.shim(); for f in ["his", "mine", "in/mine"] { t.put(&format!("d/{f}"), "1\n") }
    let r = t.with(&[("T_OWNER", "/his")], &["pack", "d", "--delete-originals"]); let e = text(&r.stderr); assert_eq!(r.status.code(), Some(1)); assert!(e.contains("kept his: its owner is") && !e.contains("group is") && e.contains("1 was kept for the owner"), "{e}"); assert!(t.at("d/his").exists() && !t.at("d/mine").exists() && !t.at("d/in").exists());
    t.ok(&["add", "d.glass", "d/.", "--delete-originals"]); assert!(t.at("d").exists() && !t.at("d/his").exists()); // now it is ours
}
/// With `--force`, what got the archive's name while glasspack was packing was replaced too.
/// Only Linux: LD_PRELOAD plays the moment or the disk
#[cfg(target_os = "linux")] #[test] fn force_looks_again_before_it_replaces() {
    let t = Dir::new("force-late"); t.shim(); t.put("d/a", "1\n"); t.ok(&["pack", "d"]);
    for more in [&[][..], &[("T_NOTMP", "1")]] { let r = t.with(&[&[("T_SYNC", "rm -f d.glass; echo mine > d.glass")], more].concat(), &["pack", "d", "--force"]); assert_eq!(r.status.code(), Some(2)); assert!(text(&r.stderr).contains("error[exists]")); assert_eq!(fs::read(t.at("d.glass")).unwrap(), b"mine\n"); assert!(!fs::read_dir(&t.0).unwrap().any(|e| text(e.unwrap().file_name().as_encoded_bytes()).contains("partial"))); fs::remove_file(t.at("d.glass")).unwrap() }
}

// ---- open: each fails today -----------------------------------------------------------------
/// With a closed stdout nothing is printed, and the exit code was 0.
/// Only Unix: Windows has no such state.
#[cfg(unix)] #[test] #[ignore = "accepted: very rare"] fn closed_output() {
    let t = Dir::new("closed"); t.put("d/a", "1\n"); t.ok(&["pack", "d"]);
    let mut c = t.cmd(&["cat", "d.glass", "a"]); unsafe { std::os::unix::process::CommandExt::pre_exec(&mut c, || { libc::close(1); Ok(()) }) }; assert_eq!(c.status().unwrap().code(), Some(2));
}
/// `--replace` deleted the originals, and was read as "replace the version in the archive". A CSV whose first line does not look like names was read without them, and only its rows showed that.
#[test] fn clear_names() {
    let t = Dir::new("clear"); t.put("d/pandas.csv", ",v\n0,1\n1,2\n"); t.put("d/years.csv", "country,2020\nfr,1\n"); t.put("d/twice.csv", "a,a\n1,2\n"); t.put("d/plain.csv", "1,2\n3,4\n"); t.put("d/good.csv", "a,b\n1,2\n");
    for a in [&["pack", "d", "--replace"][..], &["pack", "--replace", "d"]] { let e = t.err(a, "usage"); assert!(e.contains("--delete-originals") && e.contains("--force"), "{e}") }
    t.ok(&["pack", "d"]); for v in ["add", "append"] { let e = t.err(&[v, "d.glass", "d/.", "--replace"], "usage"); assert!(e.contains("--delete-originals") && e.contains("--force"), "{e}") } assert!(t.at("d/good.csv").exists());
    let said = |a: &[&str]| { let o = t.run(a); assert!(matches!(o.status.code(), Some(0 | 1))); text(&o.stderr).matches("read as a row").count() };
    for f in ["pandas.csv", "years.csv", "twice.csv"] {
        for more in [&[][..], &["--count"], &["--json"], &["-m", "1"], &["--select", "_line"], &["--format", "table"]] { assert_eq!(said(&[&["query", "d.glass", f], more].concat()), 1, "{f} {more:?}") }
        for more in [&["--header", "yes"][..], &["--header", "no"], &["--where", "c1 = 1"], &["--count-by", "c2"], &["--parse", "{a},{b}"]] { assert_eq!(said(&[&["query", "d.glass", f], more].concat()), 0, "{f} {more:?}") }
    }
    for f in ["plain.csv", "good.csv"] { assert_eq!(said(&["query", "d.glass", f]), 0, "{f}") }
    assert!(text(&t.run(&["query", "d.glass", "--count"]).stderr).contains("3 CSV files, d/") || text(&t.run(&["query", "d.glass", "--count"]).stderr).contains("3 CSV files, pandas.csv among them,"));
}
