//! One test for each finding of the first review. Every run of the program has a time limit, so that a hang fails instead of waiting for ever.
//! `GLASS_BIN=/path/to/other/glass` runs them on another build: on the one from before the fixes each of them fails.
#![cfg_attr(not(target_os = "linux"), allow(unused))] // what only tests for other systems need
use std::{ffi::{OsStr, OsString}, fs, io::{Read, Write}, path::{Path, PathBuf}, process::{Output, Stdio}, time::{Duration, Instant}};
mod speed;
mod sys;
use sys::Command;
use sys::{symlink, Meta};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("audit-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn cmd(&self, args: &[&OsStr]) -> Command {
        let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(args).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")); c
    }
    fn run(&self, args: &[&OsStr]) -> Output { within(20, self.cmd(args)) }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
use sys::clean;
/// Runs a command; kills it and fails after `secs` seconds.
fn within(secs: u64, mut c: Command) -> Output {
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); let secs = secs * speed::slack() as u64; let end = Instant::now() + Duration::from_secs(secs);
    fn all(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> { std::thread::spawn(move || { let mut v = vec![]; let _ = r.read_to_end(&mut v); v }) }
    let (o, e) = (all(p.stdout.take().unwrap()), all(p.stderr.take().unwrap()));
    let status = loop { if let Some(s) = p.try_wait().unwrap() { break s } if Instant::now() > end { let _ = p.kill(); let _ = p.wait(); panic!("still running after {secs} s: {c:?}") } std::thread::sleep(Duration::from_millis(2)) };
    Output { status, stdout: o.join().unwrap(), stderr: e.join().unwrap() }
}
macro_rules! glass { ($d:expr, $($a:expr),*) => { $d.run(&[$(AsRef::<OsStr>::as_ref(&$a)),*]) } }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn ok(o: Output) -> String { assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr)); text(&o.stdout) }
fn err(o: Output, code: &str) -> String { let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{:?} {} {e}", o.status, text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
fn put(p: &Path, b: impl AsRef<[u8]>) { fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
fn append(p: &Path, b: &[u8]) { fs::OpenOptions::new().append(true).open(p).unwrap().write_all(b).unwrap() }
fn noise(n: usize) -> Vec<u8> { let mut x = 88172645463325252u64; (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 24) as u8 }).collect() }
fn log(n: u64) -> String { (0..n).map(|i| format!("2026-12-22T10:{:02}:{:02} request {i} took {} ms\n", i / 60 % 60, i % 60, i * 7919 % 977)).collect() }

/// Makes reading go wrong for files of `GLASS_SIZE` bytes: `GLASS_EIO=FROM` fails from that position on; `GLASS_REWRITE=1` reads the first stretch late,
/// after the others, and fills the file with "new " just before.
const SHIM: &str = r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <fcntl.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>
ssize_t pread64(int f, void *b, size_t n, off64_t o) {
    static ssize_t (*r)(int, void *, size_t, off64_t); if (!r) r = dlsym(RTLD_NEXT, "pread64");
    struct stat s; const char *size = getenv("GLASS_SIZE"), *eio = getenv("GLASS_EIO");
    if (size && !fstat(f, &s) && s.st_size == atoll(size)) {
        if (eio && o + (off64_t)n > atoll(eio)) { if (o >= atoll(eio)) { errno = EIO; return -1; } n = atoll(eio) - o; }
        if (o == 0 && getenv("GLASS_REWRITE")) {
            char p[64]; usleep(400000); snprintf(p, sizeof p, "/proc/self/fd/%d", f); int w = open(p, O_WRONLY);
            for (off64_t i = 0; i < s.st_size; i += 4) if (pwrite(w, "new\n", 4, i) != 4) abort();
            close(w);
        }
    }
    return r(f, b, n, o);
}"#;
fn shim(t: &Dir) -> PathBuf { let (c, so) = (t.at("shim.c"), t.at("shim.so")); fs::write(&c, SHIM).unwrap(); assert!(Command::new("cc").args(["-shared", "-fPIC", "-O1", "-o"]).arg(&so).arg(&c).arg("-ldl").status().unwrap().success()); so }

/// The end of an archive is not complete, and its newest list cannot be read for another reason: `add` must not take an older list and cut the rest off.
#[test] fn c1_add_keeps_what_it_cannot_read() {
    let t = Dir::new("c1"); put(&t.at("first/one.txt"), "first\n"); ok(glass!(t, "pack", "first", "-o", "x.glass")); let x = t.at("x.glass");
    let (n, len) = if cfg!(target_os = "linux") { (9000, 4000) } else { (36_000, 1000) }; let mut r = noise(n * len).into_iter().map(|b| b'a' + b % 26); fs::create_dir(t.at("big")).unwrap(); // a list of 36 MB; links on other systems cannot be as long
    for i in 0..n { symlink(OsString::from(String::from_utf8(r.by_ref().take(len).collect()).unwrap()), t.at(&format!("big/{i}"))).unwrap() }
    put(&t.at("big/only.txt"), "the only copy\n"); put(&t.at("new.txt"), "new\n"); ok(glass!(t, "add", "x.glass", "big/."));
    let good = fs::read(&x).unwrap(); let kept = |what: &str| { let now = fs::read(&x).unwrap(); assert!(now.starts_with(&good), "{what}: {} -> {} bytes", good.len(), now.len()) };
    append(&x, &noise(5000)); err(glass!(t, "add", "x.glass", "new.txt", "--drop-unfinished", "--memory", "230M"), "memory"); kept("small limit");
    err(glass!(t, "add", "x.glass", "new.txt"), "unfinished"); kept("not asked for"); let o = glass!(t, "add", "x.glass", "new.txt", "--drop-unfinished"); assert!(text(&o.stderr).contains("not complete"), "nothing said that an unfinished end was cut off"); ok(o); kept("usual limit"); assert_eq!(ok(glass!(t, "cat", "x.glass", "only.txt", "new.txt")), "the only copy\nnew\n");
}
/// Where the index of an archive begins, and the middle of the blocks that stand between it and its copy.
fn at_index(b: &[u8]) -> usize { u64::from_le_bytes(b[b.len() - 56..b.len() - 48].try_into().unwrap()) as usize }
#[allow(dead_code)] fn in_block(b: &[u8]) -> usize { (u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize + at_index(b)) / 2 }
#[test] fn c1_add_keeps_what_is_damaged() {
    let t = Dir::new("c1-damaged"); put(&t.at("src/one.txt"), "first\n"); ok(glass!(t, "pack", "src")); let x = t.at("src.glass"); put(&t.at("src/only.txt"), "the only copy\n"); ok(glass!(t, "add", "src.glass", "src/.")); put(&t.at("new.txt"), "new\n");
    let good = fs::read(&x).unwrap(); let n = good.len(); let at = at_index(&good);
    let try_with = |bad: Vec<u8>, what: String| { fs::write(&x, &bad).unwrap(); let e = glass!(t, "add", "src.glass", "new.txt"); assert_eq!(e.status.code(), Some(2)); assert!(["error[damaged]", "error[unfinished]"].iter().any(|w| text(&e.stderr).contains(w)), "{what} {}", text(&e.stderr)); assert!(fs::read(&x).unwrap() == bad, "{what}: the archive was changed"); let o = glass!(t, "ls", "src.glass"); if o.stdout == b"one.txt\n" { assert!(text(&o.stderr).contains("not complete"), "{what}: an old list was shown as if it were the present one") } };
    for i in [at, (at + n - 56) / 2, n - 57, n - 40, n - 16] { let mut b = good.clone(); b[i] ^= 4; b.extend(noise(100)); try_with(b, format!("byte {i} of {n}, then 100 more bytes")) }
    for i in 0..64 { let mut b = good.clone(); b[n - 8 + i / 8] ^= 1 << (i % 8); try_with(b, format!("bit {i} of the end mark")) }
}

/// A new version that cannot be read whole must not push out the good one.
/// Only Linux: LD_PRELOAD makes reading go wrong
#[cfg(target_os = "linux")] #[test] fn c2_add_force_keeps_the_old_version() {
    let t = Dir::new("c2"); let so = shim(&t); let old = log(90_000); put(&t.at("src/a.log"), &old); ok(glass!(t, "pack", "src")); let all = fs::read(t.at("src.glass")).unwrap();
    let new = old.clone() + "one more\n"; put(&t.at("src/a.log"), &new); let add = |env: &[(&str, &str)]| { let mut c = t.cmd(&["add", "src.glass", "src/.", "--force", "-j", "16"].map(OsStr::new)); c.env("LD_PRELOAD", &so).env("GLASS_SIZE", new.len().to_string()).envs(env.iter().copied()); within(20, c) };
    for from in ["0", "5000", "1048576", "3000000"] { let e = err(add(&[("GLASS_EIO", from)]), "unreadable"); assert!(e.contains("a.log"), "{e}"); assert!(fs::read(t.at("src.glass")).unwrap() == all, "reading fails from {from}: the archive was changed") }
    err(add(&[("GLASS_REWRITE", "1")]), "changed"); assert!(fs::read(t.at("src.glass")).unwrap() == all, "a mix of two versions took the place of the good one");
    // without an older version what could be read is kept, and the reason is named
    let mut c = t.cmd(&["pack", "src", "-o", "2.glass"].map(OsStr::new)); put(&t.at("src/a.log"), &new); c.env("LD_PRELOAD", &so).env("GLASS_SIZE", new.len().to_string()).env("GLASS_EIO", "2000000"); let o = within(20, c);
    assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stderr).contains("error 5"), "{}", text(&o.stderr)); assert_eq!(ok(glass!(t, "cat", "2.glass", "a.log")), new[..2_000_000]);
}
/// A log that only grows while it is read is no reason to refuse.
/// Only Linux: LD_PRELOAD makes reading go wrong
#[cfg(target_os = "linux")] #[test] fn c2_a_growing_log_is_taken() {
    let t = Dir::new("c2-grows"); put(&t.at("src/a.log"), log(1000)); ok(glass!(t, "pack", "src")); put(&t.at("src/a.log"), log(200_000));
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| { let mut f = fs::OpenOptions::new().append(true).open(t.at("src/a.log")).unwrap(); while !stop.load(std::sync::atomic::Ordering::Relaxed) { f.write_all(b"more\n").unwrap(); } });
        let size = || fs::metadata(t.at("src/a.log")).unwrap().len(); let was = size(); let o = glass!(t, "add", "src.glass", "src/.", "--force"); let grew = size() > was; stop.store(true, std::sync::atomic::Ordering::Relaxed); assert!(grew, "nothing was written meanwhile"); assert!(o.status.code().unwrap() < 2, "{}", text(&o.stderr));
    });
    let got = ok(glass!(t, "cat", "src.glass", "a.log")); assert!(got.len() >= log(200_000).len() && fs::read_to_string(t.at("src/a.log")).unwrap().starts_with(&got));
}

/// What an interrupted `--delete-originals` leaves may hold the archive, or newer files: the advice must be safe to follow.
#[test] fn c3_advice_after_an_interrupted_replace() {
    let t = Dir::new("c3"); for i in 0..50 { put(&t.at(&format!("d/{i}.log")), log(i)) }
    ok(glass!(t, "pack", "d", "-o", "d/d.glass")); for i in 0..20 { fs::remove_file(t.at(&format!("d/{i}.log"))).unwrap() } put(&t.at("d/newer.log"), "newer\n"); fs::rename(t.at("d"), t.at("d.glass-deleting")).unwrap();
    let e = err(glass!(t, "pack", "d", "-o", "d/d.glass"), "io"); assert!(!e.contains("can be deleted"), "{e}");
    let fix = e.split("fix: ").nth(1).unwrap(); let line = fix.lines().next().unwrap().split_once("compared first: ").unwrap_or_else(|| panic!("{e}")).1;
    let mut c = sys::told(line, t.cmd(&[]).get_program()); c.current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")); ok(within(20, c));
    assert_eq!(fs::read_dir(t.at("d")).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>(), ["d.glass"]);
    assert_eq!(ok(glass!(t, "ls", "d/d.glass")).lines().count(), 51); for i in 0..50 { assert_eq!(ok(glass!(t, "cat", "d/d.glass", format!("{i}.log"))), log(i)) } assert_eq!(ok(glass!(t, "cat", "d/d.glass", "newer.log")), "newer\n");
}

/// A few NUL bytes do not make a log unreadable for `grep`; and what is not searched is always named.
#[test] fn h1_nul_bytes_in_a_log() {
    let t = Dir::new("h1"); let l = log(20_000); put(&t.at("s/one.log"), format!("\0{l}")); put(&t.at("s/crash.log"), format!("{}{}\n{l}", log(30), "\0".repeat(9000))); // what a power cut leaves
    put(&t.at("s/plain.log"), &l); ok(glass!(t, "pack", "s")); assert_eq!(ok(glass!(t, "grep", "request 19999 ", "s.glass", "-c")), "crash.log:1\none.log:1\nplain.log:1\n");
    // still not text: UTF-16, pictures, a tar file
    let wide: Vec<u8> = b"\xff\xfe".iter().copied().chain(l.encode_utf16().flat_map(|c| c.to_le_bytes())).collect(); put(&t.at("w/wide.log"), wide); put(&t.at("w/x.dat"), noise(5000)); put(&t.at("w/a.txt"), "words\n");
    let mut tar = vec![0u8; 512]; tar[..5].copy_from_slice(b"a.txt"); tar[257..262].copy_from_slice(b"ustar"); tar.extend(l.bytes()); put(&t.at("w/x.old"), tar); ok(glass!(t, "pack", "w"));
    let o = glass!(t, "grep", "request", "w.glass"); assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stderr).contains("3 files are not text"), "{}", text(&o.stderr));
    let o = glass!(t, "query", "w.glass", "--parse", "request {n}"); assert!(text(&o.stderr).contains("3 files are not text"), "{}", text(&o.stderr)); let o = glass!(t, "schema", "w.glass"); assert!(text(&o.stderr).contains("3 files are not text"), "{}", text(&o.stderr));
}

/// A repeat that runs over the border between two files, the first without a line end.
#[test] fn h2_repeat_over_the_border_of_two_files() {
    let t = Dir::new("h2"); let line = format!("2026-12-22 10:00:01 request 77 {}\n", noise(4000).iter().map(|&b| if b < 40 { ' ' } else { (b'a' + b % 26) as char }).collect::<String>());
    let all = line.clone() + &log(40_000); let cut = glasspack::chunk::cut(all.as_bytes()); assert!(cut < 3000 && all.as_bytes()[cut - 1] != b'\n');
    put(&t.at("s/a.log"), &all[..cut]); put(&t.at("s/b.log"), &all[cut..]); put(&t.at("t/c.log"), &all); ok(glass!(t, "pack", "s")); ok(glass!(t, "add", "s.glass", "t/c.log")); ok(glass!(t, "verify", "s.glass")); assert_eq!(ok(glass!(t, "cat", "s.glass", "c.log")), all);
    for (p, no) in [(&line[cut - 8..cut + 8], 1), (&line[cut + 2..cut + 20], 1), (&line[..30], 1), ("request 100 ", 102), ("request 39999 ", 40_001)] {
        let o = ok(glass!(t, "grep", "-F", p, "s.glass", "c.log", "--width", "40")); assert!(o.starts_with(&format!("c.log:{no}:")) && o.lines().count() == 1, "{p}: {o}");
    }
    assert_eq!(ok(glass!(t, "query", "s.glass", "c.log", "--parse", "request {n} took", "--where", "n = 39999", "--select", "_line,n")), "_line,n\n40001,39999\n");
    assert_eq!(ok(glass!(t, "query", "s.glass", "c.log", "--parse", "request {n} ", "--count")).trim(), "40001");
}

/// CSV with every field in quotes and another separator than a comma.
#[test] fn h3_quoted_csv() {
    let t = Dir::new("h3"); let seps = [(',', "comma"), (';', "semi"), ('\t', "tab"), ('|', "bar")];
    for (d, n) in seps { // the price has a comma in it, as in much of Europe
        let s: String = (0..300).map(|i| if i == 0 { format!("\"id\"{d}\"name\"{d}\"price\"\n") } else { format!("\"{i}\"{d}\"n {i}\"{d}\"{i},50\"\n") }).collect();
        put(&t.at(&format!("s/{n}.csv")), &s); put(&t.at(&format!("s/{n}")), &s); put(&t.at(&format!("s/short-{n}.csv")), s.lines().take(2).map(|l| format!("{l}\n")).collect::<String>());
    }
    put(&t.at("s/real.json"), "{\n  \"a\": [\n    \"x\",\n    \"y\"\n  ],\n  \"b\": 1\n}\n"); ok(glass!(t, "pack", "s"));
    for (_, n) in seps { for (f, rows) in [(format!("{n}.csv"), "299"), (n.to_string(), "299"), (format!("short-{n}.csv"), "1")] {
        assert_eq!(ok(glass!(t, "query", "s.glass", f, "--where", "id = 1", "--json")), "{\"id\":1,\"name\":\"n 1\",\"price\":\"1,50\"}\n", "{f}"); assert_eq!(ok(glass!(t, "query", "s.glass", f, "--count")).trim(), rows, "{f}");
        let s = ok(glass!(t, "schema", "s.glass", f)); assert!(s.contains("price") && s.contains("name"), "{f}: {s}");
    } }
    assert_eq!(ok(glass!(t, "query", "s.glass", "real.json", "--select", "a[1],b")), "a[1],b\ny,1\n");
}

#[test] fn h4_huge_limits() {
    let t = Dir::new("h4"); let csv = |n: u64| (0..n).map(|i| if i == 0 { "id,x\n".into() } else { format!("{i},{}\n", i * 7 % 13) }).collect::<String>(); for i in 0..3 { put(&t.at(&format!("s/{i}.csv")), csv(1701)) } put(&t.at("s/q.jsonl"), "{\"id\": 1}\n".repeat(100)); ok(glass!(t, "pack", "s"));
    for m in ["18446744073709551615", "18446744073709551614", "9223372036854775807"] {
        for extra in ["--where=id > 0", "--plain", "--parse={id}"] { let all = ok(glass!(t, "query", "s.glass", "--limit", m, extra)); assert_eq!(all.lines().filter(|l| !l.trim_start_matches('"').starts_with("id")).count(), 5200, "{m} {extra}"); assert_eq!(ok(glass!(t, "query", "s.glass", "--limit", m, "--skip", "5", extra)).lines().count(), all.lines().count() - 5, "{m} {extra}") }
        ok(glass!(t, "query", "s.glass", "--skip", m)); assert_eq!(ok(glass!(t, "query", "s.glass", "--skip", "5195", "--limit", m)).lines().count(), 5);
        assert_eq!(ok(glass!(t, "grep", ".", "s.glass", "--limit", m)).lines().count(), 5203); assert_eq!(ok(glass!(t, "grep", ".", "s.glass", "--limit", m, "--skip", "3")).lines().count(), 5200); glass!(t, "grep", ".", "s.glass", "--skip", m, "--limit", "1");
    }
}

/// An archive of `n` folders; the name of each begins with the same `shared` bytes. Its list is small, the names in full are not.
fn long_names(n: usize, shared: usize) -> Vec<u8> {
    let vint = |o: &mut Vec<u8>, mut x: u64| { while x >= 128 { o.push(x as u8 | 128); x >>= 7 } o.push(x as u8) };
    let mut s: Vec<Vec<u8>> = vec![vec![]; 16]; for x in [n as u64, 0] { vint(&mut s[0], x) }
    for i in 0..n { let tail = format!("{i:07}"); vint(&mut s[1], if i == 0 { 0 } else { shared as u64 }); if i == 0 { vint(&mut s[2], shared as u64 + 7); s[3].extend(vec![b'n'; shared]) } else { vint(&mut s[2], 7) } s[3].extend(tail.bytes()); s[4].push(16); vint(&mut s[5], 0o755); s[7].push(0); s[8].extend([0; 4]) }
    s[15].extend(b"\x04\x06zstd:9"); let mut b = b"\x89tfs\r\n\x03\n".to_vec(); let mut total = 0;
    for x in &s { for p in x.chunks(4 << 20) { vint(&mut b, p.len() as u64); vint(&mut b, p.len() as u64); b.extend(p); total += p.len() as u64 } b.push(0) }
    let len = b.len() as u64 - 8; for x in [8, len, total] { b.extend(x.to_le_bytes()) }
    let h = xxhash_rust::xxh3::xxh3_64(&b[8..]); b.extend(h.to_le_bytes()); b.extend(b"tfs-end\n"); b
}
#[test] fn h5_names_count_as_memory() {
    let t = Dir::new("h5"); put(&t.at("ok.glass"), long_names(500, 300)); ok(glass!(t, "verify", "ok.glass"));
    // 15 GB of names in 1.3 MB; and 192 MB, as 60,000 files deep down give. The system's own limit is there to protect the machine
    for (f, n, shared) in [("huge.glass", 15_000, 1_000_000), ("deep.glass", 60_000, 3190)] {
        put(&t.at(f), long_names(n, shared));
        for cmd in ["verify", "grep", "unpack", "cat"] {
            let exe = t.cmd(&[]).get_program().to_owned(); let mut c = if cfg!(target_os = "linux") { let mut c = Command::new("sh"); c.args(["-c", "ulimit -v 1500000; exec \"$@\"", "sh"]).arg(exe); c } else { Command::new(exe) }; c.arg(cmd); if cmd == "grep" { c.arg("x"); } c.args([f, "--memory", "60M", "-j", "1"]); if cmd == "cat" { c.arg("x"); }
            let e = err(within(20, { c.current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")).env("GLASS_STATS", "1"); c }), "memory"); let peak: u64 = e.split("peak ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap(); assert!(peak < 60 << 10, "{cmd} {f}: {peak} kB");
        }
    }
    // what the error says is enough
    let e = err(glass!(t, "verify", "deep.glass", "--memory", "60M"), "memory"); let m = e.split("about ").nth(1).unwrap().split(' ').next().unwrap().trim_end_matches('M').parse::<f64>().unwrap(); assert!((190. ..400.).contains(&m), "{e}"); ok(glass!(t, "verify", "deep.glass", "--memory", "500M")); err(glass!(t, "ls", "deep.glass", "--memory", "60M"), "memory"); ok(glass!(t, "info", "deep.glass", "--memory", "500M"));
}

/// Files made to keep the search for the last good end busy.
#[test] fn h6_many_end_marks() {
    let t = Dir::new("h6"); let mut b = b"\x89tfs\r\n\x03\n".to_vec();
    while b.len() < 8 << 20 { let len = b.len() as u64 - 8; for x in [8, len, 1, 7] { b.extend(u64::to_le_bytes(x)) } b.extend(b"tfs-end\n") } b.push(b'x'); put(&t.at("fit.glass"), &b);
    put(&t.at("not.glass"), [&b[..8], &b"tfs-end\n".repeat(4 << 20)[..], b"x"].concat());
    for f in ["fit.glass", "not.glass"] { let at = Instant::now(); let o = within(8, t.cmd(&["ls", f].map(OsStr::new))); assert_eq!(o.status.code(), Some(2)); assert!(at.elapsed().as_secs_f64() < 5. * speed::slack() as f64, "{f}: {:?}", at.elapsed()) }
}

/// A file rewritten while it is packed: the start is read late, after the rest.
/// Only Linux: LD_PRELOAD makes reading go wrong
#[cfg(target_os = "linux")] #[test] fn h7_rewritten_while_packing() {
    let t = Dir::new("h7"); let so = shim(&t); put(&t.at("s/a.log"), log(90_000)); let size = fs::metadata(t.at("s/a.log")).unwrap().len();
    let mut c = t.cmd(&["pack", "s", "-j", "16"].map(OsStr::new)); c.env("LD_PRELOAD", so).env("GLASS_SIZE", size.to_string()).env("GLASS_REWRITE", "1"); let o = within(20, c);
    let got = ok(glass!(t, "cat", "s.glass", "a.log")); assert!(got.starts_with("new\n") && got.ends_with(" ms\n"), "the test did not make a mix"); assert_eq!(o.status.code(), Some(1), "a mix of old and new was stored without a word"); assert!(text(&o.stderr).contains("a.log changed while"), "{}", text(&o.stderr));
}

/// A stray quote costs its own line, not all that follow; line ends inside real quotes still work.
#[test] fn m1_stray_quote() {
    let t = Dir::new("m1"); let rows = |bad: &str, n: u64| -> String { (0..n).map(|i| match i { 0 => "id,name,x\n".into(), 100 => format!("{bad}\n"), _ => format!("{i},n{i},{}\n", i % 7) }).collect() };
    put(&t.at("s/late.csv"), rows("100,\"oops,1", 200_000)); put(&t.at("s/small.csv"), rows("100,\"oops,1", 300)); put(&t.at("s/two.csv"), rows("\"oops,n,1", 300) + "300,\"again,1\n301,n301,0\n"); put(&t.at("s/good.csv"), rows("100,\"two\nlines, \"\"quoted\"\"\",1", 300)); ok(glass!(t, "pack", "s"));
    for plain in [&["--plain"][..], &[]] { for (f, n, note) in [("late.csv", 199_998, "1 line or record"), ("small.csv", 298, "1 line or record"), ("two.csv", 299, "2 lines or records"), ("good.csv", 299, "")] {
        let mut c = t.cmd(&["query", "s.glass", f, "--count"].map(OsStr::new)); c.args(plain); let o = within(20, c); let e = text(&o.stderr); assert!(e.contains(note) && e.is_empty() == note.is_empty(), "{f}: {e}"); assert_eq!(ok(o).trim(), n.to_string(), "{f} {plain:?}");
        if f == "late.csv" { let mut c = t.cmd(&["query", "s.glass", f, "--where", "id in (99, 101, 199999)", "--select", "_line,id"].map(OsStr::new)); c.args(plain); assert_eq!(ok(within(20, c)), "_line,id\n100,99\n102,101\n200000,199999\n") }
    } }
    assert_eq!(ok(glass!(t, "query", "s.glass", "good.csv", "--where", "id = 100 or id = 101", "--select", "_line,name")), "_line,name\n101,\"two\nlines, \"\"quoted\"\"\"\n103,n101\n");
}

#[test] fn m2_deep_conditions() {
    let t = Dir::new("m2"); put(&t.at("s/a.csv"), "a,b\n1,2\n3,4\n"); ok(glass!(t, "pack", "s")); let deep = |n: usize| format!("{}a = 1{}", "(".repeat(n), ")".repeat(n));
    let few = if cfg!(windows) { 4 } else { 1 }; // there all the words together are no longer than 32767 letters
    for w in [deep(60_000 / few), "not ".repeat(30_000 / few) + "a = 1", "!".repeat(100_000 / few) + "(a = 1)", "(".repeat(50_000 / few)] { err(glass!(t, "query", "s.glass", "--where", w), "where"); }
    assert_eq!(ok(glass!(t, "query", "s.glass", "--where", deep(100))), "a,b\n1,2\n"); assert_eq!(ok(glass!(t, "query", "s.glass", "--where", "not ".repeat(100) + "a = 1")), "a,b\n1,2\n");
}

/// Only the permissions changed.
/// Only Unix: Windows has no such permissions
#[cfg(unix)] #[test] fn m3_chmod_is_a_change() {
    let t = Dir::new("m3"); let f = t.at("s/a.sh"); let mode = |m| sys::chmod(&f, m).unwrap(); put(&f, log(50)); mode(0o644); ok(glass!(t, "pack", "s")); mode(0o750);
    err(glass!(t, "add", "s.glass", "s/.", "--delete-originals"), "exists"); assert!(f.exists()); let size = fs::metadata(t.at("s.glass")).unwrap().len();
    ok(glass!(t, "add", "s.glass", "s/.", "--force", "--delete-originals")); assert!(!f.exists()); assert!(fs::metadata(t.at("s.glass")).unwrap().len() < size + 400);
    ok(glass!(t, "unpack", "s.glass", "-o", "o")); assert_eq!(fs::metadata(t.at("o/a.sh")).unwrap().mode() & 0o777, 0o750); assert_eq!(fs::read_to_string(t.at("o/a.sh")).unwrap(), log(50));
}

#[test] fn m6_folders_on_the_way() {
    let t = Dir::new("m6"); put(&t.at("s/a/b/x.log"), "x\n"); put(&t.at("s/a/b/y.txt"), "y\n"); put(&t.at("s/c/z.txt"), "z\n"); let set = |p: &str, m| sys::chmod(t.at(p), m).unwrap(); set("s/a/b", 0o555); set("s/a", 0o751);
    for p in ["s/a/b", "s/a"] { sys::time(t.at(p), 1_580_608_922, 0) } ok(glass!(t, "pack", "s")); ok(glass!(t, "unpack", "s.glass", "*.log", "-o", "o"));
    let m = |p: &str| { let m = fs::metadata(t.at(p)).unwrap(); (m.mode() & 0o777, m.modified().unwrap()) }; for p in ["a/b", "a"] { assert_eq!(m(&format!("o/{p}")), m(&format!("s/{p}")), "{p}") } assert!(!t.at("o/c").exists());
    // a folder the archive has no entry for: as mkdir would make it
    ok(glass!(t, "add", "s.glass", "s/c/z.txt", "--at", "p/q")); ok(glass!(t, "unpack", "s.glass", "z.txt", "-o", "o2")); assert_eq!(m("o2/p").0 & 0o700, 0o700); assert_ne!(m("o2/p").0, 0o700);
}

/// Same size and time as in the archive, other content: the advice has to work.
#[test] fn m7_advice_for_unseen_changes() {
    let t = Dir::new("m7"); put(&t.at("s/a.log"), log(99)); ok(glass!(t, "pack", "s")); ok(glass!(t, "unpack", "s.glass", "-o", "o")); let new = log(99).replace("took", "TOOK"); put(&t.at("s/a.log"), &new); sys::time_of(t.at("o/a.log"), t.at("s/a.log"));
    let e = err(glass!(t, "add", "s.glass", "s/.", "--delete-originals"), "changed"); assert!(t.at("s/a.log").exists()); assert!(e.contains(&sys::typed("touch s/./a.log")) || e.contains(&sys::typed("touch s/a.log")), "{e}");
    sys::time_now(t.at("s/a.log")); ok(glass!(t, "add", "s.glass", "s/.", "--force", "--delete-originals")); assert!(!t.at("s/a.log").exists()); assert_eq!(ok(glass!(t, "cat", "s.glass", "a.log")), new);
}

/// `pack --force` must not replace an archive that has a file by one that lacks it.
#[test] fn m8_pack_force_keeps_the_better_archive() {
    let t = Dir::new("m8"); put(&t.at("s/a.log"), log(9)); put(&t.at("s/d/b.log"), log(8)); put(&t.at("s/c.log"), log(7)); ok(glass!(t, "pack", "s")); let all = fs::read(t.at("s.glass")).unwrap(); let set = |p: &str, m| sys::chmod(t.at(p), m).unwrap();
    let e = err(glass!(t, "pack", "s"), "exists"); assert!(e.contains("glass add s.glass s/."), "{e}");
    if !sys::rights() { return }
    for p in ["s/a.log", "s/d"] { set(p, 0); let e = err(glass!(t, "pack", "s", "--force"), "unreadable"); assert!(e.contains(&p[2..]), "{e}"); assert!(fs::read(t.at("s.glass")).unwrap() == all, "{p}: the archive was replaced"); set(p, 0o755) }
    #[cfg(target_os = "linux")] { let so = shim(&t); let mut c = t.cmd(&["pack", "s", "--force"].map(OsStr::new)); c.env("LD_PRELOAD", so).env("GLASS_SIZE", log(9).len().to_string()).env("GLASS_EIO", "100"); err(within(20, c), "unreadable"); assert!(fs::read(t.at("s.glass")).unwrap() == all) }
    // a file that the old archive does not have either, and an empty file: nothing is lost by going on; what is no archive stays
    put(&t.at("s/new.log"), "n\n"); set("s/new.log", 0); let o = glass!(t, "pack", "s", "--force"); assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr)); assert_eq!(ok(glass!(t, "ls", "s.glass")), "a.log\nc.log\nd/b.log\n");
    set("s/a.log", 0); put(&t.at("s.glass"), "no archive"); err(glass!(t, "pack", "s", "--force"), "exists"); assert_eq!(fs::read(t.at("s.glass")).unwrap(), b"no archive"); put(&t.at("s.glass"), ""); assert_eq!(glass!(t, "pack", "s", "--force").status.code(), Some(1)); assert_eq!(ok(glass!(t, "ls", "s.glass")), "c.log\nd/b.log\n");
}

/// Logs whose lines begin with `[time]` are text, not JSON.
#[test] fn m9_logs_in_brackets() {
    let t = Dir::new("m9"); put(&t.at("s/app.log"), (0..500).map(|i| format!("[2026-12-22 10:{:02}:{:02}] INFO request {i} took {} ms\n", i / 60, i % 60, i % 91)).collect::<String>()); put(&t.at("s/list.log"), "[1, 2]\n[3, 4]\n"); ok(glass!(t, "pack", "s"));
    assert!(ok(glass!(t, "schema", "s.glass", "app.log")).contains("INFO request {v")); assert_eq!(glass!(t, "query", "s.glass", "app.log", "--count").status.code(), Some(2)); assert_eq!(ok(glass!(t, "query", "s.glass", "app.log", "--parse", "took {ms} ms", "--where", "ms = 90", "--count")).trim(), "5"); assert!(ok(glass!(t, "ls", "s.glass", "list.log", "--json")).contains("\"kind\":\"json\""));
}

#[test] fn m10_huge_context() {
    let t = Dir::new("m10"); put(&t.at("s/a.log"), log(5000)); ok(glass!(t, "pack", "s")); let want = ok(glass!(t, "grep", "request 2500 ", "s.glass", "-C", "5000")); assert_eq!(want.lines().count(), 5000);
    for c in ["18446744073709551615", "9223372036854775807", "1000000000000"] { assert!(ok(glass!(t, "grep", "request 2500 ", "s.glass", "-C", c)) == want, "-C {c}") }
    // much context is printed bit by bit, within the limit
    put(&t.at("b/big.log"), log(3_000_000)); put(&t.at("b/big.log"), fs::read_to_string(t.at("b/big.log")).unwrap() + "the end\n"); ok(glass!(t, "pack", "b")); let mut c = t.cmd(&["grep", "the end", "b.glass", "-C", "3000000", "--memory", "100M"].map(OsStr::new)); c.env("GLASS_STATS", "1"); let o = within(20, c);
    let e = text(&o.stderr); let peak: u64 = e.split("peak ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap(); assert_eq!(ok(o).lines().count(), 3_000_001); assert!(peak < 100 << 10, "{peak} kB");
}

#[test] fn m11_column_names_with_commas() {
    let t = Dir::new("m11"); put(&t.at("s/a.csv"), "id,\"size, MB\",\"the \"\"q\"\"\",z\n1,2,3,4\n5,6,7,8\n"); ok(glass!(t, "pack", "s"));
    assert_eq!(ok(glass!(t, "query", "s.glass", "--select", "id, \"size, MB\"")), "id,\"size, MB\"\n1,2\n5,6\n"); assert_eq!(ok(glass!(t, "query", "s.glass", "--select", "`size, MB`,\"the \"\"q\"\"\" ,z", "--where", "`size, MB` = 6")), "\"size, MB\",\"the \"\"q\"\"\",z\n6,7,8\n");
    err(glass!(t, "query", "s.glass", "--select", "\"id"), "column"); err(glass!(t, "query", "s.glass", "--select", "\"id\"x,z"), "column"); err(glass!(t, "query", "s.glass", "--select", "id,,z"), "column");
}

fn listing_of(p: &Path) -> Vec<String> { fs::read_dir(p).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect() }
/// What cannot work is refused before the work, and nothing is left behind.
#[test] fn m12_impossible_targets() {
    let t = Dir::new("m12"); put(&t.at("s/a.log"), log(9)); fs::create_dir(t.at("dir")).unwrap(); let names = || { let mut v: Vec<String> = fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); v.sort(); v }; let before = names();
    for f in [&["--force"][..], &[]] { let mut c = t.cmd(&["pack", "s", "-o", "dir"].map(OsStr::new)); c.args(f); let e = err(within(20, c), "is-a-folder"); assert!(e.contains("dir"), "{e}"); assert_eq!(names(), before) }
    ok(glass!(t, "pack", "s")); fs::create_dir(t.at("empty")).unwrap(); symlink("empty", t.at("to-empty")).unwrap(); symlink("nowhere", t.at("dangling")).unwrap(); let before = names();
    let mut c = t.cmd(&["unpack", "../s.glass", "-o", "."].map(OsStr::new)); c.current_dir(t.at("empty")); ok(within(20, c)); assert_eq!(listing_of(&t.at("empty")), ["a.log"]); fs::remove_file(t.at("empty/a.log")).unwrap(); err(glass!(t, "unpack", "s.glass", "-o", "dangling"), "exists"); assert_eq!(names(), before);
    ok(glass!(t, "unpack", "s.glass", "-o", "to-empty")); assert_eq!(names(), before); assert_eq!(fs::read_to_string(t.at("empty/a.log")).unwrap(), log(9)); assert!(fs::symlink_metadata(t.at("to-empty")).unwrap().is_symlink()); ok(glass!(t, "unpack", "s.glass", "-o", "new/"));
}

fn mode_of(p: &Path) -> u32 { fs::symlink_metadata(p).unwrap().mode() & 0o7777 }
fn set_mode(p: &Path, m: u32) { sys::chmod(p, m).unwrap() }
#[cfg(unix)] use sys::note as set_note;

/// `--delete-originals` deletes only what the archive can bring back, and says what it kept.
/// Only Unix: setuid and attributes of Unix; Windows has its own list, number 9
#[cfg(unix)] #[test] fn m4_replace_keeps_what_the_archive_cannot() {
    let t = Dir::new("m4"); let s = t.at("s"); let fill = || { for f in ["plain.log", "note.txt", "tool.sh", "one.log", "in/x.log", "shared/y.log"] { put(&s.join(f), format!("{f}\n")) } fs::hard_link(s.join("one.log"), s.join("two.log")).unwrap(); set_note(&s.join("note.txt")); set_mode(&s.join("tool.sh"), 0o4755); set_mode(&s.join("shared"), 0o2755) };
    let check = |o: Output, what: &str| {
        let e = text(&o.stderr); assert_eq!(o.status.code(), Some(1), "{what}: {e}"); for x in ["kept note.txt: it has extended attributes", "kept tool.sh: it has special permission bits", "kept shared: it has special permission bits", "2 of the deleted files were hard links"] { assert!(e.contains(x), "{what}: {e}") }
        let left = |p: &str| s.join(p).exists(); assert!(left("note.txt") && left("tool.sh") && left("shared") && !left("shared/y.log") && !left("plain.log") && !left("one.log") && !left("two.log") && !left("in"), "{what}"); assert_eq!(mode_of(&s.join("tool.sh")), 0o4755); assert!(!t.at("s.glass-deleting").exists());
    };
    fill(); check(glass!(t, "pack", "s", "--delete-originals"), "pack"); ok(glass!(t, "verify", "s.glass")); assert_eq!(ok(glass!(t, "cat", "s.glass", "plain.log", "two.log")), "plain.log\none.log\n");
    fs::remove_dir_all(&s).unwrap(); fill(); ok(glass!(t, "pack", "s", "-o", "2.glass")); check(glass!(t, "add", "2.glass", "s/.", "--delete-originals"), "add");
    // the folder itself; and nothing special: everything goes, without a word
    put(&t.at("g/a.log"), "a\n"); set_mode(&t.at("g"), 0o2755); let o = glass!(t, "pack", "g", "--delete-originals"); assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stderr).contains("it has special permission bits"), "{}", text(&o.stderr)); assert_eq!(fs::read_dir(t.at("g")).unwrap().count(), 0);
    put(&t.at("h/a.log"), "a\n"); let o = glass!(t, "pack", "h", "--delete-originals"); assert!(o.stderr.is_empty(), "{}", text(&o.stderr)); ok(o); assert!(!t.at("h").exists());
}

/// An archive gives nobody more than the folder did, and unpacking gives the folder its own permissions back.
/// Only Unix: Windows has no such permissions
#[cfg(unix)] #[test] fn m5_private_folders_stay_private() {
    let t = Dir::new("m5"); let run = |a: &[&str]| { let mut c = t.cmd(&a.iter().map(OsStr::new).collect::<Vec<_>>()); unsafe { c.pre_exec(|| { libc::umask(0o002); Ok(()) }); } ok(within(20, c)) };
    for (m, archive) in [(0o700, 0o600), (0o750, 0o640), (0o755, 0o644), (0o775, 0o664), (0o711, 0o600), (0o500, 0o600), (0o555, 0o644)] {
        let _ = sys::chmod(t.at("s"), 0o755); put(&t.at("s/a.log"), log(9)); put(&t.at("new.log"), "n\n"); set_mode(&t.at("s"), m);
        run(&["pack", "s", "--force"]); assert_eq!(mode_of(&t.at("s.glass")), archive, "archive of a folder with {m:o}");
        run(&["add", "s.glass", "new.log"]); assert_eq!(mode_of(&t.at("s.glass")), archive);
        for (i, a) in [&["unpack", "s.glass", "-o", "o"][..], &["unpack", "s.glass", "a.log", "-o", "o"]].iter().enumerate() { clean(&t.at("o")); run(a); assert_eq!(mode_of(&t.at("o")), m, "unpacked folder {i}, {m:o}") }
        // a folder that is there already keeps its own
        clean(&t.at("mine")); fs::create_dir(t.at("mine")).unwrap(); set_mode(&t.at("mine"), 0o770); run(&["unpack", "s.glass", "-o", "mine"]); assert_eq!(mode_of(&t.at("mine")), 0o770);
    }
}

// The second review, 2026-12-23 (R1 to R6): on the build of 7265bfc each of them fails.

#[test] fn r1_sorted_rows_stand_under_one_header() {
    // the same columns, but the first line is written in three ways
    let t = Dir::new("r1"); put(&t.at("s/a.csv"), "id,ms\n1,10\n2,30\n"); put(&t.at("s/b.csv"), "id,ms\r\n3,20\r\n4,40\r\n"); put(&t.at("s/c.csv"), "\"id\",\"ms\"\n5,25\n"); ok(glass!(t, "pack", "s"));
    assert_eq!(ok(glass!(t, "query", "s.glass", "--sort", "ms")).replace('\r', ""), "id,ms\n1,10\n3,20\n5,25\n2,30\n4,40\n");
    // rows that are not sorted still stand under the header of their own file
    assert_eq!(ok(glass!(t, "query", "s.glass")).matches("id").count(), 3);
}
/// What a killed `unpack` leaves: a folder with the mark of glasspack in it (tests/partial.rs has real ones).
fn left(p: &Path, name: &str, b: &str) { put(&p.join("files").join(name), b); fs::write(p.join("glass-unpack.txt"), format!("working folder of glass unpack, inode {}\n", sys::ino(p))).unwrap() }
#[test] fn r2_what_a_killed_unpack_left_is_not_data() {
    let t = Dir::new("r2"); put(&t.at("s/logs/a.log"), log(500)); ok(glass!(t, "pack", "s"));
    put(&t.at("o/mine.txt"), "mine"); for p in ["o/.glass-partial", "o/x.glass-partial"] { left(&t.at(p), "logs/a.log", "2026-12-22T10:00") }
    let said = |o: Output, code: i32| { assert_eq!(o.status.code(), Some(code)); let e = text(&o.stderr); assert!(e.contains(".glass-partial: left by") && e.contains("x.glass-partial: left by"), "{e}"); text(&o.stdout) };
    said(glass!(t, "pack", "o"), 1); assert_eq!(ok(glass!(t, "ls", "o.glass")), "mine.txt\n"); said(glass!(t, "add", "s.glass", "o/."), 1); assert_eq!(ok(glass!(t, "ls", "s.glass")), "logs/a.log\nmine.txt\n");
    let o = said(glass!(t, "verify", "o.glass", "o"), 1); assert!(!o.contains("a.log"), "{o}");
    // nothing is deleted while something was left out
    ok(glass!(t, "pack", "s", "-o", "p.glass")); said(glass!(t, "pack", "o", "-o", "q.glass", "--delete-originals"), 1); assert!(t.at("o/mine.txt").exists() && t.at("o/.glass-partial/files/logs/a.log").exists());
    // files with such a name are the user's
    put(&t.at("f/a.glass-partial"), "x"); ok(glass!(t, "pack", "f")); assert_eq!(ok(glass!(t, "ls", "f.glass")), "a.glass-partial\n");
}
/// Only Linux: only there a user can mount something for one program
#[cfg(target_os = "linux")] #[test] fn r3_a_disk_mounted_below_is_seen_before_the_work() {
    let t = Dir::new("r3"); put(&t.at("s/logs/a.log"), log(500)); put(&t.at("s/b.txt"), "b"); ok(glass!(t, "pack", "s")); fs::create_dir_all(t.at("o/logs")).unwrap(); put(&t.at("o/mine"), "x");
    let bin = std::env::var("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into());
    let sh = |c: String| { let mut x = Command::new("unshare"); x.args(["-rm", "sh", "-c", &c]).current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")).env("T", &bin); within(20, x) };
    if !sh("mount -t tmpfs none o/logs".into()).status.success() { eprintln!("no user namespaces here: not tested"); return }
    let e = err(sh("mount -t tmpfs none o/logs && \"$T\" unpack s.glass -o o".into()), "disk"); assert!(e.contains("o/logs") && e.contains("fix: "), "{e}"); assert_eq!(fs::read_dir(t.at("o")).unwrap().count(), 2);
    // the same disk in another place: only moving shows it
    let e = err(sh("mkdir -p m && mount --bind m o/logs && \"$T\" unpack s.glass -o o".into()), "disk"); assert!(e.contains("fix: "), "{e}"); assert_eq!(fs::read_dir(t.at("o")).unwrap().count(), 2);
    // what does not go there can be unpacked, and into that disk itself too
    ok(sh("mount -t tmpfs none o/logs && \"$T\" unpack s.glass b.txt -o o && \"$T\" unpack s.glass logs -o o/logs && test -s o/logs/logs/a.log".into())); assert_eq!(fs::read(t.at("o/b.txt")).unwrap(), b"b");
}
#[test] fn r4_values_that_begin_with_a_dash() {
    let t = Dir::new("r4"); put(&t.at("s/a.log"), "- job 1 done\n- job 2 done\n"); put(&t.at("s/b.csv"), "-x,y\n1,2\n-3,4\n"); ok(glass!(t, "pack", "s"));
    for (a, want) in [(&["query", "s.glass", "a.log", "--parse", "- job {n} done"][..], "--parse='- job {n} done'"), (&["query", "s.glass", "b.csv", "--where", "-x < 0"], "--where='-x < 0'"), (&["query", "s.glass", "b.csv", "-s", "-x"], "--select=-x"), (&["grep", "- job 1", "s.glass"], "glass grep -- '- job 1' s.glass")] {
        let e = err(t.run(&a.iter().map(OsStr::new).collect::<Vec<_>>()), "usage"); assert!(e.contains(&sys::typed(want)), "{a:?} {e}");
    }
    assert_eq!(ok(glass!(t, "query", "s.glass", "a.log", "--parse=- job {n} done", "-c")), "2\n"); assert_eq!(ok(glass!(t, "query", "s.glass", "b.csv", "--where=-x < 0", "--select=-x")), "-x\n-3\n"); assert_eq!(ok(glass!(t, "grep", "--", "- job 1", "s.glass")), "a.log:1:- job 1 done\n");
}
#[test] fn r5_a_folder_that_cannot_be_read_is_counted() {
    if !sys::rights() { return }
    let t = Dir::new("r5"); fs::create_dir_all(t.at("s/empty")).unwrap(); put(&t.at("s/f"), "f"); ok(glass!(t, "pack", "s")); put(&t.at("s/empty/new"), "n");
    sys::chmod(t.at("s/empty"), 0).unwrap(); let (a, b) = (glass!(t, "verify", "s.glass", "s"), glass!(t, "verify", "s.glass", "s", "--json")); sys::chmod(t.at("s/empty"), 0o755).unwrap();
    assert_eq!(a.status.code(), Some(1)); assert!(text(&a.stdout).contains("cannot read: empty\n") && text(&a.stdout).contains("1 cannot be read"), "{}", text(&a.stdout)); assert!(text(&b.stdout).contains("\"unread\":1"), "{}", text(&b.stdout));
}
/// Only Unix: on Windows no file can have such a name
#[cfg(unix)] #[test] fn r6_names_do_not_steer_the_terminal() {
    let t = Dir::new("r6"); put(&t.at("s/a\x1b[31mred"), log(3000)); put(&t.at("s/b"), "b"); ok(glass!(t, "pack", "s")); fs::remove_file(t.at("s/a\x1b[31mred")).unwrap();
    let mut b = fs::read(t.at("s.glass")).unwrap(); let k = b.len() / 2; for x in &mut b[k..k + 8] { *x ^= 0x55 } put(&t.at("bad.glass"), b); let bin = std::env::var("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into());
    for a in ["verify s.glass s", "verify bad.glass"] {
        let mut c = sys::script(&format!("'{bin}' {a}")); c.current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")); let o = text(&within(20, c).stdout); assert!(o.contains("a?[31mred") && !o.contains('\x1b'), "{o:?}");
    }
    assert!(text(&glass!(t, "verify", "s.glass", "s").stdout).contains("a\x1b[31mred")); // a pipe gets the name as it is
}
