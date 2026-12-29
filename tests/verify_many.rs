//! `verify` of several archives, and `pack --verify`: both asked for by the first user who moved 37,766 archives (2026-12-28).
use std::{fs::{self, File}, path::PathBuf, process::{Output, Stdio}};
mod sys;
use sys::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("verify-{name}-{}", std::process::id())); sys::clean(&d); fs::create_dir_all(&d).unwrap(); Dir(d) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    /// Exit code, what it prints and what it says; `/` between names on every system.
    fn run(&self, a: &[&str]) -> (i32, String, String) { said(self.cmd(a).output().unwrap()) }
    fn ok(&self, a: &[&str]) -> String { let r = self.run(a); assert_eq!(r.0, 0, "{a:?} {r:?}"); r.1 }
    /// Four good archives in `b` and below it, each with one file.
    fn four(name: &str) -> Dir { let t = Dir::new(name); for (n, to) in ["b/a.glass", "b/in/b.glass", "b/in/deep/c.csv.glass", "b/z.glass"].iter().enumerate() { t.put(&format!("{n}.log"), format!("{}\n", "a line of text\n".repeat(n * 700 + 5))); fs::create_dir_all(t.at(to).parent().unwrap()).unwrap(); t.ok(&["pack", &format!("{n}.log"), "-o", to]); } t.put("b/other.txt", "no archive\n"); t }
    /// Damages the content of an archive, not its list.
    fn hurt(&self, p: &str) { let mut b = fs::read(self.at(p)).unwrap(); b[12] ^= 0x40; fs::write(self.at(p), b).unwrap() }
}
impl Drop for Dir { fn drop(&mut self) { sys::clean(&self.0) } }
fn said(o: Output) -> (i32, String, String) { let t = |b: &[u8]| { let s = String::from_utf8_lossy(b).into_owned(); if cfg!(windows) { s.replace("\\\\", "/").replace('\\', "/") } else { s } }; (o.status.code().unwrap(), t(&o.stdout), t(&o.stderr)) }
/// The archives that are named at the beginning of a line, with `ok` or `not ok` after it.
fn list(s: &str) -> Vec<(String, bool)> { s.lines().filter_map(|l| l.split_once(": not ok, ").map(|x| (x.0.into(), false)).or(l.split_once(": ok, ").map(|x| (x.0.into(), true)))).collect() }

#[test] fn several_archives() {
    let t = Dir::four("several"); let (c, o, e) = t.run(&["verify", "b/z.glass", "b/a.glass", "b/in/b.glass"]);
    assert_eq!((c, &e[..], list(&o)), (0, "", ["b/z.glass", "b/a.glass", "b/in/b.glass"].map(|n| (n.into(), true)).to_vec())); assert!(o.lines().last().unwrap().starts_with("all 3 archives are ok: 3 files, "), "{o}");
    // two are not an archive and its folder, and one alone says what it always said
    let (c, o, _) = t.run(&["verify", "b/z.glass", "b/a.glass"]); assert_eq!((c, list(&o).len()), (0, 2)); let o = t.ok(&["verify", "b/z.glass"]); assert!(o.lines().count() == 1 && o.starts_with("b/z.glass: ok, 1 file, "), "{o}");
}
#[test] fn all_in_a_folder() {
    let t = Dir::four("folder"); let all = ["b/a.glass", "b/in/b.glass", "b/in/deep/c.csv.glass", "b/z.glass"].map(|n| (n.to_string(), true)).to_vec();
    for a in [&["verify", "b"][..], &["verify", "b/"], &["verify", "b", "-j", "1"]] { let (c, o, e) = t.run(a); assert_eq!((c, &e[..], list(&o)), (0, "", all.clone()), "{a:?}"); assert!(o.contains("all 4 archives are ok: 4 files, "), "{o}") }
    // several folders; a folder may be called as an archive is
    fs::create_dir_all(t.at("c/old.glass")).unwrap(); fs::copy(t.at("b/a.glass"), t.at("c/old.glass/x.GLASS")).unwrap(); let (c, o, _) = t.run(&["verify", "c", "b/in"]); assert_eq!((c, list(&o)), (0, ["c/old.glass/x.GLASS", "b/in/b.glass", "b/in/deep/c.csv.glass"].map(|n| (n.into(), true)).to_vec()));
}
/// One that is not good must not hide, and must not hide what comes after it.
#[test] fn the_bad_ones_are_named() {
    let t = Dir::four("bad"); t.hurt("b/a.glass"); t.put("b/in/no.glass", "this is not an archive at all, though it is called one\n"); let b = fs::read(t.at("b/z.glass")).unwrap(); t.put("b/zz.glass", &b[..b.len() / 2]); t.put("b/zzz.glass", "");
    let (c, o, e) = t.run(&["verify", "b"]); let want = [("b/a.glass", false), ("b/in/b.glass", true), ("b/in/deep/c.csv.glass", true), ("b/in/no.glass", false), ("b/z.glass", true), ("b/zz.glass", false), ("b/zzz.glass", false)].map(|(n, k)| (n.to_string(), k)).to_vec();
    assert_eq!((c, list(&o)), (2, want.clone()), "{e}"); assert!(e.contains("error[damaged]: 4 of 7 archives are not ok: b/a.glass, b/in/no.glass, b/zz.glass, ...") && e.replace('"', "").contains("glass verify b/a.glass") && !o.contains("archives are ok"), "{e}");
    let (c, o, e) = t.run(&["verify", "b", "--json"]); assert_eq!(c, 2); assert_eq!(o.lines().map(|l| (l.split('"').nth(3).unwrap().to_string(), l.contains("\"ok\":true"))).collect::<Vec<_>>(), want, "{o}"); assert!(o.lines().next().unwrap().contains("\"error\":\"damaged\",\"message\":") && e.lines().count() == 1 && e.contains("{\"error\":\"damaged\""), "{o}{e}");
    let (c, o, e) = t.run(&["verify", "b/z.glass", "gone.glass", "b/in/b.glass"]); assert_eq!((c, list(&o)), (2, vec![("b/z.glass".into(), true), ("gone.glass".into(), false), ("b/in/b.glass".into(), true)])); assert!(e.contains("error[io]: 1 of 3 archives is not ok: gone.glass"), "{e}");
}
/// What was typed is never taken for something else without a word.
#[test] fn an_archive_and_its_folder() {
    let t = Dir::four("pair"); t.put("d/x", "x\n"); t.ok(&["pack", "d"]); t.put("e/y", "y\n"); assert!(t.ok(&["verify", "d.glass", "d"]).contains("holds the same 1 file")); let (c, o, _) = t.run(&["verify", "d.glass", "e"]); assert!(c == 1 && o.contains("differs"), "{o}");
    let (c, _, e) = t.run(&["verify", "d.glass", "b"]); assert_eq!(c, 1, "a folder after one archive is compared, though it has archives in it: {e}");
    for a in [&["verify", "d.glass", "b/a.glass", "d"][..], &["verify", "d", "d.glass", "b/a.glass"]] { let (c, o, e) = t.run(a); assert!(c == 2 && o.is_empty() && e.contains("error[usage]") && e.contains("glass verify ARCHIVE FOLDER"), "{a:?} {o}{e}") }
    let (c, _, e) = t.run(&["verify", "d", "d.glass"]); assert!(c == 2 && e.contains("the archive comes first"), "{e}");
    // a folder without archives: not "all are ok"
    let (c, o, e) = t.run(&["verify", "d"]); assert!(c == 2 && o.is_empty() && e.contains("error[not-glass]"), "{o}{e}"); let (c, o, e) = t.run(&["verify", "b", "d"]); assert!(c == 2 && list(&o).last() == Some(&("d".into(), false)) && e.contains("1 of 5 archives is not ok: d"), "{o}{e}");
}
/// Windows: needs the right to make links.
#[test] fn links() {
    let t = Dir::four("links"); if sys::symlink("..", t.at("b/in/round")).is_err() { return eprintln!("no links here") } sys::symlink("deep/c.csv.glass", t.at("b/in/way.glass")).unwrap();
    let (c, o, e) = t.run(&["verify", "b"]); assert_eq!((c, list(&o).len()), (0, 5), "{o}{e}"); assert!(o.contains("b/in/way.glass: ok") && e.contains("1 link to a folder was not followed"), "{o}{e}");
}
#[cfg(unix)] #[test] fn a_folder_that_cannot_be_read() {
    if !sys::rights() { return } let t = Dir::four("closed"); sys::chmod(t.at("b/in"), 0).unwrap(); let (c, o, e) = t.run(&["verify", "b"]); sys::chmod(t.at("b/in"), 0o755).unwrap(); assert_eq!((c, list(&o)), (2, vec![("b/a.glass".into(), true), ("b/in".into(), false), ("b/z.glass".into(), true)]), "{e}"); assert!(e.contains("b/in"), "{e}");
}

// ---- pack --verify

#[test] fn pack_compares() {
    let t = Dir::new("pack"); for n in 0..40 { t.put(&format!("d/{}/{n}.log", n % 3), format!("{n} a line\n").repeat(n * 300)) } t.put("d/empty", ""); t.put("d/0/twin", "1 a line\n".repeat(300)); fs::create_dir_all(t.at("d/none")).unwrap(); let _ = sys::symlink("empty", t.at("d/link")); t.put("one.csv", "a,b\n1,2\n");
    let o = t.ok(&["pack", "d", "--verify"]); assert!(o.contains("read back from the disk: 42 files are the same as the originals"), "{o}"); assert!(t.ok(&["verify", "d.glass", "d"]).contains("holds the same"));
    let o = t.ok(&["pack", "one.csv", "--verify"]); assert!(o.contains("1 file is the same as the original\n"), "{o}"); let o = t.ok(&["pack", "d", "one.csv", "-o", "both.glass", "--verify", "--json", "--exclude", "0"]); assert!(o.contains("\"verified\":28"), "{o}");
    assert!(!t.ok(&["pack", "d", "-o", "e.glass", "--json"]).contains("verified")); assert!(!t.ok(&["pack", "d", "-o", "f.glass"]).contains("read back"));
    for a in [&["--small"][..], &["--fast"], &["-j", "1"], &["--backend", "xz:1"]] { t.ok(&[&["pack", "d", "-o", "g.glass", "--force", "--verify"], a].concat()); }
    // the standard input, from a file and from a pipe
    let o = said(t.cmd(&["pack", "-", "one.csv", "--name", "in.log", "-o", "s.glass", "--verify"]).stdin(File::open(t.at("d/1/37.log")).unwrap()).output().unwrap()); assert!(o.0 == 0 && o.1.contains("2 files are the same"), "{o:?}");
    let mut c = t.cmd(&["pack", "-", "--name", "p.log", "-o", "p.glass", "--verify"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); std::io::Write::write_all(&mut c.stdin.take().unwrap(), &b"piped\n".repeat(90_000)).unwrap(); let o = said(c.wait_with_output().unwrap()); assert!(o.0 == 0 && o.1.contains("1 file is the same"), "{o:?}");
    // with --delete-originals, which compares by itself
    let o = t.ok(&["pack", "one.csv", "-o", "del.glass", "--verify", "--delete-originals"]); assert!(o.contains("compared with the archive, then deleted 1 file") && !t.at("one.csv").exists(), "{o}");
}
/// The least memory with which something can be packed is enough to look at it as well: an error after hours of packing would help nobody.
#[test] fn pack_with_little_memory() {
    let t = Dir::new("memory"); for n in 0..300 { t.put(&format!("d/{n}.log"), format!("{n} a line of some length\n").repeat(400)) }
    let (mut few, mut many) = (1, 400); while many - few > 1 { let m = (few + many) / 2; if t.run(&["pack", "d", "--force", "--memory", &format!("{m}M")]).0 == 0 { many = m } else { few = m } }
    let r = t.run(&["pack", "d", "-o", "v.glass", "--memory", &format!("{many}M"), "--verify"]); assert_eq!(r.0, 0, "{many}M: {r:?}");
}
/// The disk writes something else than it was given: played by a program that changes a byte in the moment before the archive is read back. Then there is no archive, and one that was there stays.
#[cfg(target_os = "linux")] #[test] fn a_disk_that_lies() {
    let t = Dir::new("lies"); let noise: Vec<u8> = { let mut x = 7u64; (0..60_000).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect() }; t.put("d/a.bin", &noise); t.put("d/b.log", "old\n"); t.ok(&["pack", "d"]); t.put("d/b.log", "new\n"); let old = fs::read(t.at("d.glass")).unwrap();
    t.put("shim.c", r#"
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdlib.h>
#include <unistd.h>
#include <sys/stat.h>
int posix_fadvise(int fd, off_t a, off_t n, int how) {
    char c, *p = getenv("ORIGINAL"), *grow = getenv("GROW"); if (how != POSIX_FADV_DONTNEED) return 0; struct stat s;
    if (grow) { fd = open(p, O_WRONLY | O_APPEND); write(fd, "more\n", 5); close(fd); return 0; }
    if (p) { fd = open(p, O_RDWR); fstat(fd, &s); } int at = getenv("AT") ? atoi(getenv("AT")) : 200000; pread(fd, &c, 1, at); c ^= 1; pwrite(fd, &c, 1, at);
    if (p) { if (!getenv("TOUCH")) { struct timespec x[2] = { s.st_atim, s.st_mtim }; futimens(fd, x); } close(fd); }
    return 0;
}
int posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }
"#); assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "shim.so", "shim.c"]).current_dir(&t.0).status().unwrap().success());
    let with = |env: &[(&str, &str)], a: &[&str]| said(t.cmd(a).env("LD_PRELOAD", t.at("shim.so")).envs(env.iter().copied()).output().unwrap()); let names = || { let mut v: Vec<_> = fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name()).collect(); v.sort(); v }; let before = names();
    // without --verify nobody looks: this is what the option is for
    let r = with(&[], &["pack", "d", "-o", "n.glass"]); assert_eq!(r.0, 0, "{r:?}"); fs::remove_file(t.at("n.glass")).unwrap();
    for a in [&["pack", "d", "-o", "n.glass", "--verify"][..], &["pack", "d", "--force", "--verify"]] { let r = with(&[], a); assert!(r.0 == 2 && r.1.is_empty() && r.2.contains("error[damaged]: read back from the disk, the new archive is not good, and was not kept"), "{a:?} {r:?}"); assert_eq!(names(), before); assert!(fs::read(t.at("d.glass")).unwrap() == old) }
    // the archive is good by its checksums, but the original reads differently though nobody changed it
    let r = with(&[("ORIGINAL", "d/a.bin")], &["pack", "d", "--force", "--verify"]); assert!(r.0 == 2 && r.2.contains("error[damaged]: a.bin is not in the new archive as it is on the disk"), "{r:?}"); assert!(fs::read(t.at("d.glass")).unwrap() == old);
    // somebody changed it: not an error, but it is said, and the exit code is 1 as for all that changes while it is packed
    let r = with(&[("ORIGINAL", "d/a.bin"), ("TOUCH", "1")], &["pack", "d", "-o", "m.glass", "--verify"]); assert!(r.0 == 1 && r.2.contains("a.bin has changed since it was packed, so the archive may not have it as it is now") && r.1.contains("1 file is the same"), "{r:?}"); t.ok(&["verify", "m.glass"]);
    // a log that only grew does not count as the same, but is no error
    let r = with(&[("ORIGINAL", "d/b.log"), ("GROW", "1")], &["pack", "d", "-o", "g.glass", "--verify"]); assert!(r.0 == 0 && r.1.contains("1 file is the same as the original; 1 is longer now than when it was packed"), "{r:?}"); assert_eq!(t.ok(&["cat", "g.glass", "b.log"]), "new\n");
}

// ---- From the third hostile review, faults 46 to 60: beside each test stands what was wrong

/// Ends it after 20 seconds: some of these faults are hangs.
#[cfg(unix)] fn within(mut c: Command) -> (i32, String, String) {
    let mut c = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); let start = std::time::Instant::now();
    while c.try_wait().unwrap().is_none() { if start.elapsed().as_secs() > 20 { c.kill().unwrap(); let o = c.wait_with_output().unwrap(); panic!("it hangs, after {:?}", String::from_utf8_lossy(&o.stdout)) } std::thread::sleep(std::time::Duration::from_millis(20)) } said(c.wait_with_output().unwrap())
}
/// 46. The system says that a file of the processes is empty, and it is not: the archive has nothing of it, and `pack` says so. Then it cannot count as "the same as the original".
#[cfg(target_os = "linux")] #[test] fn a_file_cut_short_is_not_the_same() {
    let t = Dir::new("short"); t.put("one.log", "one\n"); let (c, o, e) = t.run(&["pack", "/proc/version", "one.log", "-o", "a.glass", "--verify", "--json"]); assert!(c == 1 && e.contains("version has something in it"), "{c} {e}"); assert_eq!(t.ok(&["cat", "a.glass", "version"]), "");
    assert!(o.contains("\"verified\":1"), "only one.log is the same as its original: {o}");
}
/// 47. `--verify` is dropped without a word when `--delete-originals` stands beside it, and that one compares nothing as soon as something could not be packed: so nobody has read the archive.
#[cfg(unix)] #[test] fn both_options_compare() {
    let t = Dir::new("both"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); sys::fifo(t.at("d/pipe"));
    let (c, o, e) = t.run(&["pack", "d", "--verify", "--delete-originals"]); assert!(c == 1 && e.contains("skipped pipe") && e.contains("no original was deleted") && t.at("d/a.log").exists(), "{c} {e}");
    assert!(o.contains("2 files are the same") || o.contains("compared with the archive"), "nothing says that the archive was compared, for it was not: {o}{e}");
}
/// A library that runs the line in $DO, once, in the moment before the archive is read back.
#[cfg(target_os = "linux")] fn meanwhile(t: &Dir, a: &[&str], line: &str) -> (i32, String, String) {
    t.put("do.c", "#include <fcntl.h>\n#include <stdlib.h>\n#include <stdio.h>\nint posix_fadvise(int fd, off_t a, off_t n, int how) { char *p = getenv(\"DO\"), b[20]; if (how == POSIX_FADV_DONTNEED && p) { unsetenv(\"LD_PRELOAD\"); sprintf(b, \"%d\", fd); setenv(\"FD\", b, 1); system(p); unsetenv(\"DO\"); } return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "do.so", "do.c"]).current_dir(&t.0).status().unwrap().success()); within({ let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("do.so")).env("DO", line); c })
}
/// 48. The help of `--verify`: "only then it gets its name". With `--delete-originals` beside it the archive gets the name first, and keeps it when it turns out to be damaged. The disk changes a byte here, as in `a_disk_that_lies`.
#[cfg(target_os = "linux")] #[test] fn a_bad_archive_gets_no_name_with_both_options() {
    let t = Dir::new("name"); let mut x = 5u64; let noise: Vec<u8> = (0..60_000).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect(); t.put("d/a.bin", &noise); let lie = "printf '\\0\\0\\0\\0' | dd of=/proc/$PPID/fd/$FD bs=1 seek=200000 conv=notrunc 2>/dev/null";
    let (c, _, e) = meanwhile(&t, &["pack", "d", "--verify"], lie); assert!(c == 2 && e.contains("was not kept") && !t.at("d.glass").exists(), "{c} {e}");
    let (c, _, e) = meanwhile(&t, &["pack", "d", "--verify", "--delete-originals"], lie); assert!(c == 2 && e.contains("error[damaged]") && t.at("d/a.bin").exists(), "{c} {e}"); assert!(!t.at("d.glass").exists(), "a damaged archive has the name d.glass");
}
/// 49. One pipe whose name ends in .glass stops `verify` of a folder for good, and nothing says where it waits.
#[cfg(unix)] #[test] fn a_pipe_among_the_archives() {
    let t = Dir::four("pipe"); sys::fifo(t.at("b/b.glass")); let (c, o, e) = within(t.cmd(&["verify", "b"])); let l = list(&o); assert!(c == 2 && l.len() == 5 && l[1] == ("b/b.glass".into(), false), "{c} {o}{e}");
}
/// 50. What grew is "the same as the original", though it is not: who deletes the originals after that loses what came last. It may stay "the same as far as it was packed", but then somebody has to say it.
#[cfg(target_os = "linux")] #[test] fn what_grew_is_said() {
    let t = Dir::new("grew"); t.put("d/a.log", "one\n"); t.put("d/later.log", ""); let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "echo important >> d/later.log"); assert!(matches!(c, 0 | 1), "{c} {e}"); assert_eq!(t.ok(&["cat", "d.glass", "later.log"]), "");
    assert_eq!(t.run(&["verify", "d.glass", "d"]).0, 1); assert!(e.contains("later.log") || o.contains("later.log"), "exit code {c}, and all that is said: {o}{e}");
}
/// 51. A file that changed after packing is not named if another message begins with its name and a space, here "skipped pipe: ...".
#[cfg(target_os = "linux")] #[test] fn every_changed_file_is_named() {
    let t = Dir::new("named"); t.put("d/a.log", "one\n"); t.put("d/skipped", "two\n"); sys::fifo(t.at("d/pipe")); let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "echo other > d/skipped");
    assert!(c == 1 && o.contains("1 file is the same") && e.contains("skipped pipe: "), "{c} {o}{e}"); assert!(e.contains("skipped has changed since it was packed"), "2 files were packed, 1 is the same, and nobody says which one is not: {e}");
}
/// 52. An original that cannot be opened any more (other rights; on Windows another program that has it for itself) says nothing about the archive. It is called damaged and thrown away, and the user is sent to test the memory of the computer.
#[cfg(target_os = "linux")] #[test] fn an_original_that_cannot_be_read_is_no_damage() {
    if !sys::rights() { return } let t = Dir::new("unread"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let (c, _, e) = meanwhile(&t, &["pack", "d", "--verify"], "chmod 0 d/a.log"); assert!(e.contains("a.log"), "{e}"); assert!(c != 0 && !e.contains("error[damaged]") && !e.contains("may be faulty"), "{c} {e}");
}
/// 53. "1 link to a folder was not followed" is said only if the folder can be looked at. If not, the archives behind it are left out without a word, and all is "ok".
#[cfg(unix)] #[test] fn a_link_that_leads_behind_a_closed_door() {
    if !sys::rights() { return } let t = Dir::four("door"); fs::create_dir_all(t.at("shut/more")).unwrap(); fs::copy(t.at("b/a.glass"), t.at("shut/more/x.glass")).unwrap(); sys::symlink("../shut/more", t.at("b/way")).unwrap();
    let (c, _, e) = t.run(&["verify", "b"]); assert!(c == 0 && e.contains("1 link to a folder was not followed"), "{e}"); sys::chmod(t.at("shut"), 0).unwrap(); let (c, o, e) = t.run(&["verify", "b"]); sys::chmod(t.at("shut"), 0o755).unwrap(); assert!(c != 0 || e.contains("link"), "{c} {o}{e}");
}

/// 46, the other ways: a file that changes, or becomes shorter, while it is read. The archive has a part of it, or something between two versions; that is said once, and it does not count as compared.
#[cfg(target_os = "linux")] #[test] fn what_changed_while_it_was_read_does_not_count() {
    let t = Dir::new("while"); t.put("r.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); char p[40], l[4096], *d = getenv(\"DO\"); sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (d && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { char *c = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); if (getenv(\"FIRST\")) { system(c); return real(fd, b, n, at); } ssize_t r = real(fd, b, n, at); system(c); return r; } return real(fd, b, n, at); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "r.so", "r.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    for (line, first, why) in [("echo longer >> d/a.log", false, "changed while it was being read"), ("echo other > d/a.log", false, "changed while it was being read"), ("printf o > d/a.log", true, "became shorter while it was being read")] {
        t.put("d/a.log", "one two three\n"); t.put("d/b.log", "two\n"); let _ = fs::remove_file(t.at("d.glass")); let mut c = t.cmd(&["pack", "d", "--verify"]); c.env("LD_PRELOAD", t.at("r.so")).env("DO", line); if first { c.env("FIRST", "1"); }
        let (c, o, e) = within(c); assert!(c == 1 && o.contains("back from the disk: 1 file is the same as the original\n") && e.contains(why) && e.matches("a.log").count() == 1, "{line}: {c} {o}{e}");
    }
}
/// 50. Only so much is claimed: how many are longer now stands in the line of the result, beside those that are the same (63), and of many the first five are named.
#[cfg(target_os = "linux")] #[test] fn many_that_grew() {
    let t = Dir::new("grown"); for n in 0..8 { t.put(&format!("d/{n}.log"), "one\n") } t.put("d/x", "x\n"); let grow = "for i in 0 1 2 3 4 5 6 7; do echo more >> d/$i.log; done";
    let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], grow); assert!(c == 0 && o.contains("1 file is the same as the original; 8 are longer now than when they were packed\n"), "{c} {o}{e}"); assert!(e.contains("4.log is longer now than when it was packed, so the archive does not have all of it") && !e.contains("5.log") && e.contains("and 3 more that are longer now"), "{e}");
    let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify", "--force", "--json"], grow); assert!(c == 0 && o.contains("\"verified\":1,\"grown\":8") && e.contains("{\"note\":\"0.log is longer now"), "{o}{e}");
    let (c, o, e) = meanwhile(&t, &["pack", "d/x", "--verify"], "echo more >> d/x"); assert!(c == 0 && o.contains("0 files are the same as the originals; 1 is longer now than when it was packed\n") && e.contains("x is longer now"), "{o}{e}");
    // with --delete-originals nothing goes: that compares the whole files
    let (c, _, e) = meanwhile(&t, &["pack", "d", "-o", "e.glass", "--verify", "--delete-originals"], "echo more >> d/3.log"); assert!(c == 2 && e.contains("3.log is not the same as in the archive; no original was deleted") && t.at("d/0.log").exists(), "{c} {e}");
}
/// 52. The archive is whole and is kept; why the file could not be read is said, and the others count.
#[cfg(target_os = "linux")] #[test] fn an_original_that_cannot_be_read_again() {
    if !sys::rights() { return } let t = Dir::new("again"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); t.put("d/in/c.log", "three\n"); let said = "could not be read again, so it was not compared: Permission denied";
    let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "chmod 0 d/a.log"); assert!(c == 1 && e.contains(&format!("a.log {said}")) && o.contains("2 files are the same"), "{c} {o}{e}"); t.ok(&["verify", "d.glass"]); sys::chmod(t.at("d/a.log"), 0o644).unwrap();
    let (c, o, e) = meanwhile(&t, &["pack", "d", "-o", "e.glass", "--verify", "--delete-originals"], "chmod 0 d/in"); sys::chmod(t.at("d/in"), 0o755).unwrap(); assert!(c == 1 && e.contains(&format!("in/c.log {said}")) && o.contains("2 files are the same") && e.contains("no original was deleted, because not everything could be packed and compared") && t.at("d/a.log").exists() && t.at("e.glass").exists(), "{c} {o}{e}");
    // a file that is gone has changed
    let (c, _, e) = meanwhile(&t, &["pack", "d", "-o", "f.glass", "--verify"], "rm d/a.log"); assert!(c == 1 && e.contains("a.log has changed since it was packed"), "{c} {e}");
}
/// 52, a bad spot under the original, that shows only when it is read again: nothing is wrong with the archive.
#[cfg(target_os = "linux")] #[test] fn an_original_on_a_bad_spot() {
    let t = Dir::new("spot"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); t.put("e.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <errno.h>\n#include <fcntl.h>\n#include <stdio.h>\n#include <string.h>\n#include <unistd.h>\nstatic int packed;\nint posix_fadvise(int fd, off_t a, off_t n, int how) { packed = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { packed = 1; return 0; }\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); char p[40], l[4096]; sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (packed && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { errno = EIO; return -1; } return real(fd, b, n, at); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "e.so", "e.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let (c, o, e) = said(t.cmd(&["pack", "d", "--verify"]).env("LD_PRELOAD", t.at("e.so")).output().unwrap()); assert!(c == 1 && o.contains("1 file is the same") && e.contains("a.log could not be read again, so it was not compared: Input/output error") && t.at("d.glass").exists(), "{c} {o}{e}");
}
/// Another length is a change too, though somebody gave the file its old time again: not a fault of the disk.
#[cfg(target_os = "linux")] #[test] fn another_length_with_the_old_time() {
    let t = Dir::new("length"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "touch -r d/a.log t; echo something else > d/a.log; touch -r t d/a.log"); assert!(c == 1 && o.contains("1 file is the same") && e.contains("a.log has changed since it was packed"), "{c} {o}{e}");
}

/// 59, on Linux: `--delete-originals` alone reads the archive from the disk too, and a disk that wrote something else costs no original.
#[cfg(target_os = "linux")] #[test] fn delete_originals_looks_at_the_disk() {
    let t = Dir::new("alone"); let mut x = 5u64; let noise: Vec<u8> = (0..60_000).flat_map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x.to_le_bytes() }).collect(); t.put("d/a.bin", &noise); t.put("d/b.log", "b\n");
    let (c, _, e) = meanwhile(&t, &["pack", "d", "--delete-originals"], "printf '\\0\\0\\0\\0' | dd of=d.glass bs=1 seek=200000 conv=notrunc 2>/dev/null"); assert!(c == 2 && e.contains("error[damaged]") && t.at("d/a.bin").exists() && t.at("d/b.log").exists(), "{c} {e}");
}
/// 49. A pipe is said to be one wherever it stands: typed, alone or not, behind a link; and if somebody puts it there in the moment after the program has looked.
#[cfg(unix)] #[test] fn pipes_are_never_waited_for() {
    let t = Dir::four("pipes"); sys::fifo(t.at("b/b.glass")); sys::symlink("b.glass", t.at("b/way.glass")).unwrap(); let socket = cfg!(target_os = "linux") && unsafe { libc::mknod(std::ffi::CString::new(t.at("b/in/s.glass").to_str().unwrap()).unwrap().as_ptr(), libc::S_IFSOCK | 0o600, 0) } == 0; let it = "not ok, it is a pipe, not a file\n";
    let (c, o, e) = within(t.cmd(&["verify", "b"])); assert!(c == 2 && list(&o).iter().filter(|x| x.1).count() == 4 && o.contains(&format!("b/b.glass: {it}")) && o.contains(&format!("b/way.glass: {it}")), "{c} {o}{e}"); assert!(socket || cfg!(not(target_os = "linux"))); if socket { assert!(o.contains("b/in/s.glass: not ok, it is a socket, not a file\n"), "{o}") }
    for a in [&["verify", "b/b.glass"][..], &["verify", "b/way.glass"], &["ls", "b/b.glass"], &["verify", "b/b.glass", "b/in"]] { let (c, o, e) = within(t.cmd(a)); assert!(c == 2 && o.is_empty() && e.contains("error[not-glass]: b/") && e.contains(".glass: it is a pipe, not a file"), "{a:?} {o}{e}") }
    let (c, o, e) = within(t.cmd(&["verify", "b/z.glass", "b/b.glass", "b/a.glass"])); assert!(c == 2 && list(&o).iter().map(|x| x.1).eq([true, false, true]), "{o}{e}"); let (_, _, e) = t.run(&["verify", "/dev/null"]); assert!(e.contains("/dev/null: it is a device, not a file"), "{e}");
}
#[cfg(target_os = "linux")] #[test] fn a_pipe_that_comes_at_the_last_moment() {
    let t = Dir::four("moment"); t.put("w.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <string.h>\n#include <sys/stat.h>\n#include <unistd.h>\nint open64(const char *p, int how, int mode) { static int (*real)(const char *, int, int); if (!real) real = dlsym(RTLD_NEXT, \"open64\"); size_t n = strlen(p); if (n >= 7 && !strcmp(p + n - 7, \"z.glass\")) { unlink(p); mkfifo(p, 0600); } return real(p, how, mode); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "w.so", "w.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let mut c = t.cmd(&["verify", "b"]); c.env("LD_PRELOAD", t.at("w.so")); let (c, o, e) = within(c); assert!(c == 2 && list(&o).len() == 4 && o.contains("b/z.glass: not ok, it is a pipe, not a file"), "{c} {o}{e}");
}
/// Another program may hold a file so that it is asked before anybody opens it (a lease, as Samba takes): then the archive is read a moment later, and not called unreadable.
#[cfg(target_os = "linux")] #[test] fn a_file_that_is_lent() {
    use std::os::fd::AsRawFd; let t = Dir::four("lease"); unsafe { libc::signal(libc::SIGIO, libc::SIG_IGN); } let f = File::options().read(true).write(true).open(t.at("b/z.glass")).unwrap(); if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETLEASE, libc::F_WRLCK) } != 0 { return eprintln!("no leases here") }
    let h = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(700)); unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETLEASE, libc::F_UNLCK) }; }); let (c, o, e) = within(t.cmd(&["verify", "b"])); h.join().unwrap(); assert!(c == 0 && list(&o).len() == 4, "{c} {o}{e}");
}
/// 53. Links are named, and of many the first five; and one behind which nobody can look is told apart. One that leads to nothing hides nothing.
#[cfg(unix)] #[test] fn links_are_named() {
    let t = Dir::four("named-links"); sys::symlink("nowhere", t.at("b/nothing")).unwrap(); let (c, _, e) = t.run(&["verify", "b"]); assert_eq!((c, &e[..]), (0, "")); for n in 0..7 { sys::symlink("in", t.at(&format!("b/w{n}"))).unwrap() }
    let (c, _, e) = t.run(&["verify", "b"]); assert!(c == 0 && e.contains("7 links to folders were not followed: b/w") && e.contains(", and 2 more") && e.matches("b/w").count() == 5, "{e}"); if !sys::rights() { return }
    fs::create_dir_all(t.at("shut/more")).unwrap(); sys::symlink("../../shut/more", t.at("b/in/way")).unwrap(); sys::chmod(t.at("shut"), 0).unwrap(); let (c, _, e) = t.run(&["verify", "b/in"]); sys::chmod(t.at("shut"), 0o755).unwrap(); assert!(c == 0 && e.contains("1 link leads to where nobody could look, so archives may be missing here: b/in/way (Permission denied"), "{e}");
    let (_, _, e) = t.run(&["verify", "b/in"]); assert!(e.contains("1 link to a folder was not followed: b/in/way\n"), "{e}");
}
/// 60. What nobody could look at is no bad archive: each has its way out beside it, and the last line tells the two apart.
#[test] fn not_looked_at_is_not_damaged() {
    let t = Dir::four("blind"); let (c, o, e) = t.run(&["verify", "b", "--memory", "10M"]); assert!(c == 2 && o.lines().count() == 4 && o.lines().all(|l| l.contains(": not ok, the memory limit is too small") && l.contains("; use --memory ")), "{o}"); assert!(e.contains("... and 1 more; they could not be looked at, so nobody knows whether they are good") && e.contains("fix: use --memory"), "{e}");
    let (_, o, _) = t.run(&["verify", "b", "--memory", "10M", "--json"]); assert!(o.lines().count() == 4 && o.lines().all(|l| l.contains("\"error\":\"memory\"") && l.contains("\"fix\":\"use --memory ")), "{o}");
    // a bad one beside one that is not there: the way out is that of the bad one
    t.hurt("b/a.glass"); let (_, o, e) = t.run(&["verify", "gone.glass", "b/a.glass", "b/z.glass"]); assert!(e.contains("error[damaged]: 2 of 3 archives are not ok: gone.glass, b/a.glass; 1 of them could not be looked at") && e.replace('"', "").contains("fix: what is wrong, and what can be saved: glass verify b/a.glass"), "{o}{e}");
    let (_, _, e) = t.run(&["verify", "b"]); assert!(e.contains("1 of 4 archives is not ok: b/a.glass\n"), "{e}");
}
/// The help says what the last line holds, and it does.
#[test] fn the_first_three_and_how_many_more() {
    let t = Dir::four("words"); let h = t.ok(&["verify", "--help"]).split_whitespace().collect::<Vec<_>>().join(" "); assert!(h.contains("the last line names the first three, and says how many more there are") && h.contains("links to folders are not followed, but named"), "{h}"); for n in 0..5 { t.put(&format!("c/{n}.glass"), "no archive") }
    let (_, _, e) = t.run(&["verify", "c", "b"]); assert!(e.contains("5 of 9 archives are not ok: c/0.glass, c/1.glass, c/2.glass, ... and 2 more\n"), "{e}"); fs::remove_file(t.at("c/3.glass")).unwrap(); fs::remove_file(t.at("c/4.glass")).unwrap(); let (_, _, e) = t.run(&["verify", "c", "b"]); assert!(e.contains("3 of 7 archives are not ok: c/0.glass, c/1.glass, c/2.glass\n"), "{e}");
}
/// 60, with a program as compressor that this user has not allowed.
#[cfg(unix)] #[test] fn a_command_that_is_not_allowed_here() {
    let t = Dir::four("command"); t.put("home/glasspack/config.toml", "[commands]\n\"gzip -1\" = \"gzip -d\"\n"); t.ok(&["pack", "3.log", "-o", "b/own.glass", "--backend", "cmd:gzip -1"]); t.ok(&["verify", "b"]); fs::remove_file(t.at("home/glasspack/config.toml")).unwrap();
    let (_, _, one) = t.run(&["verify", "b/own.glass"]); let fix = one.split("fix: ").nth(1).unwrap().split_whitespace().take(4).collect::<Vec<_>>().join(" "); let (c, o, e) = t.run(&["verify", "b"]); assert!(c == 2 && o.contains(&fix) && e.contains(&fix) && e.contains("1 of 5 archives is not ok: b/own.glass; it could not be looked at"), "{fix}\n{o}{e}");
}

// Each of these holds a line that could be taken out of the program, and no test failed.

/// What is not on the disk yet cannot be forgotten, and would come from the memory: the writing to the disk has to end before that.
#[cfg(target_os = "linux")] #[test] fn first_to_the_disk_then_back() {
    let t = Dir::new("order"); t.put("d/a.log", "one\n"); t.put("o.c", "#include <fcntl.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <unistd.h>\n#include <sys/syscall.h>\nstatic int done[4096];\nint fsync(int fd) { if (fd >= 0 && fd < 4096) done[fd] = 1; return syscall(SYS_fsync, fd); }\nint posix_fadvise(int fd, off_t a, off_t n, int how) { if (how == POSIX_FADV_DONTNEED) { FILE *f = fopen(\"order\", \"a\"); fputs(done[fd] ? \"good\\n\" : \"too early\\n\", f); fclose(f); } return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "o.so", "o.c"]).current_dir(&t.0).status().unwrap().success()); let r = said(t.cmd(&["pack", "d", "--verify"]).env("LD_PRELOAD", t.at("o.so")).output().unwrap()); assert_eq!(r.0, 0, "{r:?}"); assert_eq!(fs::read_to_string(t.at("order")).unwrap(), "good\n");
}
#[cfg(target_os = "linux")] #[test] fn a_link_that_changed() {
    let t = Dir::new("link"); t.put("d/a.log", "one\n"); sys::symlink("a.log", t.at("d/way")).unwrap(); let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "ln -sfn elsewhere d/way"); assert!(c == 1 && o.contains("1 file is the same") && e.contains("way has changed since it was packed"), "{c} {o}{e}");
}
#[test] fn what_else_is_said_of_many() {
    let t = Dir::four("else"); t.put("d/x", "x\n");
    // the second of two is known by its content too, not only by its name; and one that is damaged gives the error its name, whatever came before it
    fs::copy(t.at("b/a.glass"), t.at("old.bak")).unwrap(); let (c, o, e) = t.run(&["verify", "b/z.glass", "old.bak"]); assert_eq!((c, list(&o).len()), (0, 2), "{o}{e}"); t.hurt("b/a.glass"); let (c, _, e) = t.run(&["verify", "gone.glass", "b/z.glass", "b/a.glass"]); assert!(c == 2 && e.contains("error[damaged]: 2 of 3") && e.replace('"', "").contains("glass verify b/a.glass"), "{e}");
    // another glasspack is adding to it
    let mut b = fs::read(t.at("b/z.glass")).unwrap(); b.extend([7; 100]); t.put("b/z.glass", b); let (c, o, _) = t.run(&["verify", "b/z.glass", "b/in/b.glass"]); assert!(c == 2 && list(&o)[0] == ("b/z.glass".into(), false), "{o}");
    let f = File::options().read(true).write(true).open(t.at("b/z.glass")).unwrap(); sys::lock(&f); let (c, o, e) = t.run(&["verify", "b/z.glass", "b/in/b.glass"]); assert!(c == 0 && list(&o).iter().all(|x| x.1) && e.contains("b/z.glass: another glasspack is changing this archive"), "{c} {o}{e}");
}

/// 60. One archive alone gets a way out, `use --memory 40M or more`; of several, only that they are "not ok", as if the archives were bad.
#[test] fn a_way_out_for_many() {
    let t = Dir::four("way-out"); let (_, _, e) = t.run(&["verify", "b/a.glass", "--memory", "10M"]); assert!(e.contains("fix: use --memory"), "{e}"); let (c, o, e) = t.run(&["verify", "b", "--memory", "10M"]); assert_eq!(c, 2); assert!(o.contains("use --memory") || e.contains("use --memory"), "{o}{e}");
}

// ---- From the fourth hostile review, from 61 on

/// 61. An empty file has no bytes to compare, so nobody looks at what stands in its place now: a folder with files in it counts as "the same as the original", exit code 0, and nothing is said. Who then deletes `d` by hand loses what is in it.
#[cfg(target_os = "linux")] #[test] fn an_empty_file_that_became_a_folder() {
    for (n, line) in ["rm d/empty; mkdir d/empty; echo important > d/empty/x", "rm d/empty; mkfifo d/empty"].iter().enumerate() {
        let t = Dir::new(&format!("no-file-{n}")); t.put("d/a.log", "one\n"); t.put("d/empty", ""); let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], line); assert_eq!(t.run(&["verify", "d.glass", "d"]).0, 1);
        assert!(c == 1 && o.contains("1 file is the same") && e.contains("empty has changed since it was packed"), "{line}: exit code {c}, and all that is said: {o}{e}");
    }
}
/// 62. The same with `--delete-originals`, here without `--verify`: a pipe that took the place of an empty file is taken for that file and deleted, and counted as one of the files. The archive has no pipe. In 0.1.0 too.
#[cfg(target_os = "linux")] #[test] fn a_pipe_in_the_place_of_an_empty_file_stays() {
    let t = Dir::new("pipe-stays"); t.put("d/a.log", "one\n"); t.put("d/empty", ""); let (c, o, e) = meanwhile(&t, &["pack", "d", "--delete-originals"], "rm d/empty; mkfifo d/empty");
    assert!(fs::symlink_metadata(t.at("d/empty")).is_ok(), "exit code {c}, the pipe is gone: {o}{e}"); assert_ne!(c, 0, "{o}{e}");
}
/// A library that runs the line in $DO, once, in the moment after `a.log` was compared; and one in $BEFORE, if there is any, before the archive is read back.
#[cfg(target_os = "linux")] fn afterwards(t: &Dir, a: &[&str], line: &str) -> (i32, String, String) {
    t.put("r.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\nstatic int back;\nint posix_fadvise(int fd, off_t a, off_t n, int how) { char *b = getenv(\"BEFORE\"); if (b && !back) { char *l = getenv(\"LD_PRELOAD\"); l = strdup(l); unsetenv(\"LD_PRELOAD\"); system(b); setenv(\"LD_PRELOAD\", l, 1); } back = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096], *d = getenv(\"DO\"); sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (back && d && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { char *c = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); system(c); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "r.so", "r.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("r.so")).env("DO", line); if let Some((before, after)) = line.split_once(" THEN ") { c.env("BEFORE", before).env("DO", after); } within(c)
}
/// 63. A file that changes in the time between its comparison and the end of the run. The program looks at size and time once more by then, for what has grown; what it sees there, another time with the same length or fewer bytes, it does not say:
/// "the same as the original", exit code 0. And what was written anew and is longer is called "grown, the archive has it as it was", which is true only of what was compared.
#[cfg(target_os = "linux")] #[test] fn what_changed_after_its_comparison_is_said() {
    let t = Dir::new("after"); let mut bad = vec![];
    for line in ["echo two > d/a.log", ": > d/a.log"] {
        t.put("d/a.log", "one\n"); t.put("d/b.log", "b\n"); let _ = fs::remove_file(t.at("d.glass")); let (c, o, e) = afterwards(&t, &["pack", "d", "--verify"], line);
        assert_ne!(fs::read(t.at("d/a.log")).unwrap(), b"one\n", "the test did nothing"); if c != 1 || !e.contains("a.log") { bad.push(format!("{line}: exit code {c}, and all that is said: {o}{e}")) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// 64. CHANGELOG: "A pipe in the place of an archive is an error at once. Before, every command waited for it for good." `merge`, and `compact` with -o, still do: they open the archive in another way, to hold it.
#[cfg(unix)] #[test] fn no_command_waits_for_a_pipe() {
    let t = Dir::four("holds"); sys::fifo(t.at("p.glass")); let mut bad = vec![];
    for a in [&["merge", "p.glass", "b/z.glass", "-o", "m.glass"][..], &["merge", "b/z.glass", "p.glass", "-o", "m.glass"], &["compact", "p.glass", "-o", "n.glass"], &["compact", "p.glass"], &["rm", "p.glass", "x"], &["add", "p.glass", "3.log"], &["ls", "p.glass"]] {
        let mut c = t.cmd(a).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap(); let start = std::time::Instant::now(); while c.try_wait().unwrap().is_none() && start.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(20)) }
        if c.try_wait().unwrap().is_none() { c.kill().unwrap(); c.wait().unwrap(); bad.push(format!("{a:?} waits for good")); continue } let o = c.wait_with_output().unwrap(); let e = String::from_utf8_lossy(&o.stderr).into_owned(); if o.status.code() != Some(2) || !e.contains("it is a pipe, not a file") { bad.push(format!("{a:?}: {e}")) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// 67. The sister of 61: an empty folder that is a file with something in it by the time of the comparison. `written` looks at files and links, never at folders; `glass verify d.glass d` says "changed: none", `pack --verify` nothing, with exit code 0.
#[cfg(target_os = "linux")] #[test] fn an_empty_folder_that_became_a_file() {
    let t = Dir::new("no-folder"); t.put("d/a.log", "one\n"); fs::create_dir(t.at("d/none")).unwrap(); let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "rmdir d/none; echo important > d/none"); assert!(t.run(&["verify", "d.glass", "d"]).1.contains("changed: none"));
    assert!(c == 1 && o.contains("1 file is the same") && e.contains("none has changed since it was packed"), "exit code {c}, and all that is said: {o}{e}");
}
/// 68. `pack --verify` goes through what the archive has, and nobody asks whether it has everything that was packed. A disk that gives back another whole archive plays the fault here, as in `a_disk_that_lies`: with a file less, "1 file is the same", exit code 0, and the archive gets its name without `b.log`;
/// with a name that was not packed the program ends with a panic. `--delete-originals` looks for every file, and says so.
#[cfg(target_os = "linux")] #[test] fn a_file_that_is_missing_in_the_new_archive() {
    for (n, more) in [None, Some("c.log")].iter().enumerate() {
        let t = Dir::new(&format!("missing-{n}")); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); t.put("s/a.log", "one\n"); if let Some(m) = more { t.put(&format!("s/{m}"), "two\n") } t.ok(&["pack", "s"]);
        t.put("o.c", "#include <fcntl.h>\n#include <stdlib.h>\n#include <unistd.h>\nint posix_fadvise(int fd, off_t a, off_t n, int how) { if (how == POSIX_FADV_DONTNEED) { static char b[65536]; int o = open(\"s.glass\", O_RDONLY); ssize_t k = read(o, b, sizeof b); ftruncate(fd, 0); pwrite(fd, b, k, 0); close(o); } return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }\n");
        assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "o.so", "o.c"]).current_dir(&t.0).status().unwrap().success()); let (c, o, e) = said(t.cmd(&["pack", "d", "--verify"]).env("LD_PRELOAD", t.at("o.so")).output().unwrap());
        assert!(c == 2 && e.contains("error[damaged]") && !t.at("d.glass").exists(), "{more:?}: exit code {c}, archive there: {}; {o}{e}", t.at("d.glass").exists());
    }
}
/// 61, 62, 67 for both options: something of another kind has the place, or a link that leads to the same. `--delete-originals` deletes nothing then.
#[cfg(target_os = "linux")] #[test] fn what_stands_there_now_is_of_the_same_kind() {
    for (n, (name, line)) in [("empty", "rm d/empty; ln -s ../other/empty d/empty"), ("none", "rmdir d/none; ln -s ../other/none d/none"), ("none", "rmdir d/none; mkfifo d/none"), ("in", "mv d/in other/in; ln -s ../other/in d/in"), ("way", "rm d/way; echo a.log > d/way"), ("none", "rmdir d/none"), ("empty", "rm d/empty")].iter().enumerate() {
        for option in ["--verify", "--delete-originals"] {
            let t = Dir::new(&format!("kind-{n}{option}")); t.put("d/a.log", "one\n"); t.put("d/empty", ""); t.put("d/in/b.log", "two\n"); t.put("other/empty", ""); for f in ["d/none", "other/none"] { fs::create_dir_all(t.at(f)).unwrap() } sys::symlink("a.log", t.at("d/way")).unwrap(); let (c, o, e) = meanwhile(&t, &["pack", "d", option], line);
            if option == "--verify" { assert!(c == 1 && o.contains(" the same as the original") && e.contains(&format!("{name} has changed since it was packed")), "{line}: {c} {o}{e}") } else { assert!(c == 2 && e.contains(&format!("{name} is not the same as in the archive; no original was deleted")) && t.at("d/a.log").exists(), "{line}: {c} {o}{e}") }
        }
    }
}
/// 63. A file that is longer by the end may have been written anew, so it does not count as the same, and what is said of it is true however it came about. And one that nobody can look at again at the end was not compared.
#[cfg(target_os = "linux")] #[test] fn longer_or_out_of_sight_after_its_comparison() {
    let t = Dir::new("after-longer"); for line in ["echo something else, and more of it > d/a.log", "echo more >> d/a.log"] {
        t.put("d/a.log", "one\n"); t.put("d/b.log", "b\n"); let (c, o, e) = afterwards(&t, &["pack", "d", "--verify", "--force"], line); assert!(c == 0 && o.contains("1 file is the same as the original; 1 is longer now than when it was packed\n") && e.contains("a.log is longer now than when it was packed, so the archive does not have all of it"), "{line}: {c} {o}{e}");
    }
    if !sys::rights() { return } t.put("d/a.log", "one\n"); let (c, o, e) = afterwards(&t, &["pack", "d", "--verify", "--force"], "chmod 0 d"); sys::chmod(t.at("d"), 0o755).unwrap(); assert!(c == 1 && o.contains("0 files are the same") && e.contains("a.log was the same, but could not be looked at again after that: Permission denied"), "{c} {o}{e}");
}
/// 68, for `--delete-originals`: another whole archive has the name, with a file less, one more, or one of another length. Nothing is deleted, and the message names the file.
#[cfg(target_os = "linux")] #[test] fn another_archive_in_its_place() {
    for (n, (other, why)) in [("rm s/b.log", "b.log was packed, and is not in the archive"), ("echo x > s/c.log", "c.log is in the archive, and was not packed"), ("echo longer > s/b.log", "b.log is not in the archive as it was packed"), ("rm s/b.log; mkdir s/b.log", "b.log is not in the archive as it was packed")].iter().enumerate() {
        let t = Dir::new(&format!("other-{n}")); for d in ["d", "s"] { t.put(&format!("{d}/a.log"), "one\n"); t.put(&format!("{d}/b.log"), "two\n") } assert!(sys::sh(other).current_dir(&t.0).status().unwrap().success()); t.ok(&["pack", "s"]);
        let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "cat s.glass > /proc/$PPID/fd/$FD"); assert!(c == 2 && e.contains(&format!("the new archive is not good, and was not kept: {why}")) && !t.at("d.glass").exists(), "{other}: {c} {o}{e}");
        let (c, o, e) = meanwhile(&t, &["pack", "d", "--delete-originals"], "cat s.glass > d.glass"); assert!(c == 2 && e.contains("error[damaged]: ") && e.contains(&format!("{why}; no original was deleted")) && t.at("d/a.log").exists() && t.at("d/b.log").exists(), "{other}: {c} {o}{e}");
    }
}
/// 69. Where the archive cannot be read from the disk itself the check goes on, and says so: once, also with both options, and it is no error. Here the system refuses to forget it.
#[cfg(target_os = "linux")] #[test] fn what_comes_from_the_memory_is_said() {
    let t = Dir::new("from-memory"); t.put("n.c", "#include <errno.h>\n#include <fcntl.h>\nint posix_fadvise(int fd, off_t a, off_t n, int how) { return EINVAL; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return EINVAL; }\n"); assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "n.so", "n.c"]).current_dir(&t.0).status().unwrap().success());
    let put = || { t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n") }; let run = |a: &[&str]| within({ let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("n.so")); c }); let note = "could not be read from the disk itself: what was compared came from the memory of the system";
    put(); for a in [&["pack", "d", "--verify"][..], &["add", "d.glass", "d/.", "--force", "--delete-originals"], &["pack", "d", "-o", "e.glass", "--delete-originals"], &["pack", "d", "-o", "f.glass", "--verify", "--delete-originals"]] {
        put(); let (c, o, e) = run(a); assert!(e.matches(note).count() == 1 && !o.contains("from the disk") && c == 0, "{a:?}: {c} {o}{e}"); assert_eq!(t.at("d/a.log").exists(), a.len() == 3); assert_eq!(o.contains("read back: 2 files are the same as the originals"), a.contains(&"--verify"), "{o}");
    }
    put(); for a in [&["pack", "d", "-o", "g.glass", "--verify"][..], &["pack", "d", "-o", "h.glass", "--delete-originals"]] { let (c, _, e) = t.run(a); assert_eq!((c, &e[..]), (0, "")) } put(); assert_eq!(run(&["pack", "d", "-o", "i.glass"]).2, "");
}
/// Many are looked at again by several threads at the end: each keeps its own name.
#[cfg(target_os = "linux")] #[test] fn the_right_ones_of_many_are_named() {
    let t = Dir::new("right-ones"); for n in 0..2500 { t.put(&format!("d/{n}.log"), format!("{n}\n")) } let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "for n in 7 1234 2400; do echo x > d/$n.log; done; rm d/2222.log; echo more >> d/1111.log");
    let mut v: Vec<&str> = e.lines().filter_map(|l| l.split_once(".log has changed since it was packed").map(|x| x.0)).collect(); v.sort_unstable(); assert!(c == 1 && v == ["1234", "2222", "2400", "7"] && o.contains("2495 files are the same as the originals; 1 is longer now") && e.contains("1111.log is longer now"), "{c} {o}{e}");
}
/// 63, what else can come between: something else in the place of a file that was compared; one that differs, though it had the old time, and that somebody is still at work on; and one that has changed and cannot be read. None of them is the same, and none a fault of the disk.
#[cfg(target_os = "linux")] #[test] fn what_else_can_come_between() {
    let t = Dir::new("between"); let put = || { let _ = fs::remove_dir_all(t.at("d")); t.put("d/a.log", "one\n"); t.put("d/b.log", "b\n") }; let fine = |line: &str, (c, o, e): (i32, String, String)| assert!(c == 1 && o.contains("1 file is the same as the original\n") && e.contains("a.log has changed since it was packed"), "{line}: {c} {o}{e}");
    for line in ["rm d/a.log; mkdir d/a.log", "rm d/a.log; mkfifo d/a.log", "touch -r d/a.log t; echo two > d/a.log; touch -r t d/a.log THEN chmod 600 d/a.log"] { put(); fine(line, afterwards(&t, &["pack", "d", "--verify", "--force"], line)) }
    if sys::rights() { put(); let line = "echo two > d/a.log; chmod 0 d/a.log"; fine(line, meanwhile(&t, &["pack", "d", "--verify", "--force"], line)) }
}

// ---- The fifth hostile review: found in the repairs of 61 to 70

/// An archive that is not complete, or damaged at its head or end, by the time it is read back is no reason to delete anything, though every file in it is good: who has only this one left would have to repair it first.
#[cfg(target_os = "linux")] #[test] fn a_torn_or_half_damaged_archive_deletes_nothing() {
    let t = Dir::new("torn"); for line in ["printf 'more' >> d.glass", "printf X | dd of=d.glass conv=notrunc 2>/dev/null", "printf X | dd of=d.glass conv=notrunc bs=1 seek=$(($(stat -c %s d.glass) - 1)) 2>/dev/null"] { for a in [&["pack", "d", "--delete-originals"][..], &["add", "d.glass", "d/.", "--delete-originals"]] {
        let _ = fs::remove_file(t.at("d.glass")); t.put("d/a.log", "one\n"); t.put("d/b.log", "b\n"); if a[0] == "add" { t.ok(&["pack", "d"]); }
        let (c, o, e) = meanwhile(&t, a, line); assert!(c == 2 && e.contains("no original was deleted") && t.at("d/a.log").exists() && t.at("d/b.log").exists(), "{a:?} {line}: {c} {o}{e}"); assert_eq!(t.run(&["cat", "d.glass", "a.log"]).1, "one\n", "every file is good"); } }
}
/// 71. A log that only grows while it is compared is "longer now", exit code 0. If it is so large that several threads compare it, the second one finds another size than the first: then it "has changed", exit code 1, though nothing else happened to it.
#[cfg(target_os = "linux")] #[test] fn review_a_large_log_that_grows_while_it_is_compared() {
    let t = Dir::new("largelog"); let mut x = 5u64; let mut log = String::new(); while log.len() < 40_000_000 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; log += &format!("{x:016x} {:016x}\n", x.rotate_left(20)) } t.put("d/a.log", &log); t.put("d/b.log", "two\n");
    // from the second time on that the log is opened after the archive was written, it gets a line before
    t.put("g.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <fcntl.h>\n#include <stdarg.h>\n#include <string.h>\n#include <unistd.h>\nstatic int packed, times;\nint posix_fadvise(int fd, off_t a, off_t n, int how) { packed = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }\nint open64(const char *p, int how, ...) { static int (*real)(const char *, int, ...); if (!real) real = dlsym(RTLD_NEXT, \"open64\"); va_list v; va_start(v, how); int mode = va_arg(v, int); va_end(v); size_t n = strlen(p);\n if (packed && n > 6 && !strcmp(p + n - 6, \"/a.log\") && __sync_add_and_fetch(&times, 1) > 1) { int f = real(p, O_WRONLY | O_APPEND); write(f, \"a new line\\n\", 11); close(f); } return real(p, how, mode); }\nint open(const char *p, int how, ...) { va_list v; va_start(v, how); int mode = va_arg(v, int); va_end(v); return open64(p, how, mode); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "g.so", "g.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    for j in ["1", "4"] { t.put("d/a.log", &log); let mut c = t.cmd(&["pack", "d", "--verify", "--force", "-j", j]); c.env("LD_PRELOAD", t.at("g.so")); let (c, o, e) = said(c.output().unwrap()); let grew = fs::metadata(t.at("d/a.log")).unwrap().len() > log.len() as u64; assert!(j == "1" || grew, "only one thread opened it");
        assert!(c == 0 && o.contains(if grew { "1 is longer now" } else { "2 files are the same" }), "-j {j}: the log only grew, and that is code {c}: {o}{e}") }
}
/// 71, the other side: what is written over while several threads compare it is not "longer", and not the same.
#[cfg(target_os = "linux")] #[test] fn a_large_file_that_is_written_over_while_it_is_compared() {
    let t = Dir::new("largeover"); let mut x = 5u64; let mut log = String::new(); while log.len() < 40_000_000 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; log += &format!("{x:016x} {:016x}\n", x.rotate_left(20)) } t.put("d/b.log", "two\n");
    t.put("w.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <fcntl.h>\n#include <stdarg.h>\n#include <stdlib.h>\n#include <string.h>\nstatic int packed, times;\nint posix_fadvise(int fd, off_t a, off_t n, int how) { packed = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { return posix_fadvise(fd, a, n, how); }\nint open64(const char *p, int how, ...) { static int (*real)(const char *, int, ...); if (!real) real = dlsym(RTLD_NEXT, \"open64\"); va_list v; va_start(v, how); int mode = va_arg(v, int); va_end(v); size_t n = strlen(p);\n if (packed && n > 6 && !strcmp(p + n - 6, \"/a.log\") && __sync_add_and_fetch(&times, 1) == 2) { unsetenv(\"LD_PRELOAD\"); system(getenv(\"DO\")); } return real(p, how, mode); }\nint open(const char *p, int how, ...) { va_list v; va_start(v, how); int mode = va_arg(v, int); va_end(v); return open64(p, how, mode); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "w.so", "w.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    for line in ["printf X | dd of=d/a.log conv=notrunc 2>/dev/null; touch done", ": > d/a.log; touch done"] { t.put("d/a.log", &log); let _ = fs::remove_file(t.at("done")); let mut c = t.cmd(&["pack", "d", "--verify", "--force", "-j", "4"]); c.env("LD_PRELOAD", t.at("w.so")).env("DO", line); let (c, o, e) = said(c.output().unwrap()); assert!(t.at("done").exists(), "only one thread opened it");
        assert!(c == 1 && o.contains("1 file is the same as the original\n") && e.contains("a.log has changed"), "{line}: {c} {o}{e}") }
}
/// 72. What a program writes through a map of the file (`mmap`: databases, the journal of systemd) moves no time and no size, once the page was written to before. The rule for "the same" is "nobody wrote to the file until all were compared", and `held` takes the stamp for that:
/// what was written after the comparison is "the same", and with `--delete-originals` the file is deleted, though the archive does not have it. What was written before it is called a fault of the disk or the memory, and the good archive is thrown away.
#[cfg(target_os = "linux")] #[test] fn review_what_is_written_through_a_map() {
    let t = Dir::new("map"); let run = |a: &[&str], late: bool| {
        let _ = (fs::remove_dir_all(t.at("d")), fs::remove_file(t.at("go")), fs::remove_file(t.at("done")), fs::remove_file(t.at("d.glass"))); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let f = File::options().read(true).write(true).open(t.at("d/a.log")).unwrap();
        let m = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, std::os::fd::AsRawFd::as_raw_fd(&f), 0) }; assert!(m != libc::MAP_FAILED); let put = |s: &[u8; 4], m: usize| unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), m as *mut u8, 4) }; put(b"one\n", m as usize);
        let (at, go, done) = (m as usize, t.at("go"), t.at("done")); let w = std::thread::spawn(move || { let s = std::time::Instant::now(); while !go.exists() { if s.elapsed().as_secs() > 20 { return } std::thread::sleep(std::time::Duration::from_millis(2)) } unsafe { std::ptr::copy_nonoverlapping(b"NEW\n".as_ptr(), at as *mut u8, 4) } fs::write(done, "").unwrap() });
        let line = "touch go; while [ ! -e done ]; do sleep 0.01; done"; let r = if late { afterwards(&t, a, line) } else { meanwhile(&t, a, line) }; w.join().unwrap(); unsafe { libc::munmap(m, 4) }; (r, t.at("d.glass").exists().then(|| t.ok(&["cat", "d.glass", "a.log"])), t.at("d/a.log").exists())
    };
    let ((c, o, e), has, there) = run(&["pack", "d", "--delete-originals"], true); assert!(there || has.as_deref() == Some("NEW\n"), "deleted, and the archive has only {has:?}: {c} {o}{e}");
    let ((c, o, e), has, _) = run(&["pack", "d", "--verify"], true); assert!(c == 1 && e.contains("a.log"), "called the same, and the archive has {has:?}: {c} {o}{e}");
    let ((c, o, e), has, _) = run(&["pack", "d", "--verify"], false); assert!(c == 1 && has.is_some() && !e.contains("disk"), "a good archive is thrown away: {c} {o}{e}");
}
/// 74. FAT32, as on most USB sticks, writes times down in steps of 2 s, and Linux has no other time of change there. Who writes to a file twice within 2 s, once before the comparison and once after it, leaves size and time as they were:
/// "the same as the original", and `--delete-originals` deletes what the archive does not have. A time that is not older than such a step tells nothing. A library plays the disk here.
#[cfg(target_os = "linux")] #[test] fn review_a_disk_with_coarse_times() {
    let t = Dir::new("coarse"); t.put("f.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <fcntl.h>\n#include <stdio.h>\n#include <string.h>\n#include <sys/stat.h>\n#include <unistd.h>\nstatic int back, done;\nint posix_fadvise(int fd, off_t a, off_t n, int how) { back = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { back = 1; return 0; }\nint statx(int d, const char *p, int f, unsigned m, struct statx *s) { static int (*real)(int, const char *, int, unsigned, struct statx *); if (!real) real = dlsym(RTLD_NEXT, \"statx\"); int r = real(d, p, f, m, s); if (!r) { s->stx_mtime.tv_sec &= ~1LL; s->stx_mtime.tv_nsec = 0; s->stx_ctime = s->stx_mtime; } return r; }\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096]; sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (back && !done && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { done = 1; l[k] = 0; int w = open(l, O_WRONLY); pwrite(w, \"NEW\\n\", 4, 0); close(w); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "f.so", "f.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    for a in [&["pack", "d", "--delete-originals"][..], &["pack", "d", "--verify"]] {
        let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 2000; while now() > 200 { std::thread::sleep(std::time::Duration::from_millis(20)) } // all of it in one step
        let _ = (fs::remove_dir_all(t.at("d")), fs::remove_file(t.at("d.glass"))); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let (c, o, e) = within({ let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("f.so")); c }); let has = if t.at("d.glass").exists() { t.ok(&["cat", "d.glass", "a.log"]) } else { String::new() };
        assert!(has == "NEW\n" || c != 0 && t.at("d/a.log").exists(), "{a:?} says that all is well, and the archive has {has:?} for \"NEW\\n\": {c} {o}{e}");
    }
}
/// 74 in small: exFAT under Linux counts time in steps of 10 ms, and the clock of files ticks every 4 to 16 ms on older systems. Seen on a stick: written, compared, and written over at the same length within one step was "the same". A library plays the disk: when `glass` opens the file to compare it the file is written, 4 ms after a step began, for the time that it gets is that of the last tick.
#[cfg(target_os = "linux")] #[test] fn a_disk_with_steps_of_10_ms() {
    let t = Dir::new("steps-10"); t.put("s.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <fcntl.h>\n#include <stdarg.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <sys/stat.h>\n#include <time.h>\n#include <unistd.h>\nstatic int back, done;\nstatic void put(const char *p, const char *s) { int f = open(p, O_WRONLY); pwrite(f, s, 4, 0); close(f); }\nint posix_fadvise(int fd, off_t a, off_t n, int how) { back = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { back = 1; return 0; }\nint open64(const char *p, int how, ...) { static int (*real)(const char *, int, ...); static int once; if (!real) real = dlsym(RTLD_NEXT, \"open64\"); va_list v; va_start(v, how); int mode = va_arg(v, int); va_end(v); size_t k = strlen(p);\n if (back && !once && how != O_WRONLY && k > 5 && !strcmp(p + k - 5, \"a.log\")) { once = 1; struct timespec t; do clock_gettime(CLOCK_REALTIME, &t); while (t.tv_nsec % 10000000 < 4100000 || t.tv_nsec % 10000000 > 4500000); put(p, \"one\\n\"); } return real(p, how, mode); }\nint open(const char *p, int how, ...) { va_list v; va_start(v, how); int mode = va_arg(v, int); va_end(v); return open64(p, how, mode); }\nint statx(int d, const char *p, int f, unsigned m, struct statx *s) { static int (*real)(int, const char *, int, unsigned, struct statx *); if (!real) real = dlsym(RTLD_NEXT, \"statx\"); int r = real(d, p, f, m, s); if (!r) { s->stx_mtime.tv_nsec -= s->stx_mtime.tv_nsec % 10000000; s->stx_ctime = s->stx_mtime; } return r; }\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096]; sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (back && !done && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { done = 1; put(getenv(\"A\"), \"NEW\\n\"); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "s.so", "s.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let mut bad = vec![];
    for a in [&["pack", "d", "--verify"][..], &["pack", "d", "--delete-originals"]] { for _ in 0..5 {
        let _ = (fs::remove_dir_all(t.at("d")), fs::remove_file(t.at("d.glass"))); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n");
        let (c, o, e) = within({ let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("s.so")).env("A", t.at("d/a.log")); c }); let there = fs::read(t.at("d/a.log")).unwrap_or_default(); assert!(there != b"one\n", "the library did nothing: {c} {o}{e}"); if c == 0 || !e.contains("a.log") { bad.push(format!("{a:?}: {c} {o}{e}")) } } }
    assert!(bad.is_empty(), "{} of 10 times called the same, or deleted: {}", bad.len(), bad[0]);
}
/// 74, what it costs: who has a time that could be one of a coarse disk, and of a moment ago, is waited for; all of them together, not one after the other. A time that is long over costs nothing, nor does one between two seconds. An odd second is one of a disk with steps of 1 s (79); Windows gives a coarse disk the time at which the step ends, so there it is over.
#[test] fn coarse_times_are_waited_for_once() {
    let t = Dir::new("coarse-cost"); for i in 0..200 { t.put(&format!("d/{i}.log"), format!("{i}\n")) } use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    let took = |at: Duration| { for i in 0..200 { File::options().write(true).open(t.at(&format!("d/{i}.log"))).unwrap().set_modified(UNIX_EPOCH + at).unwrap() } let s = Instant::now(); let o = t.ok(&["pack", "d", "--verify", "--force"]); assert!(o.contains("200 files are the same"), "{o}"); s.elapsed() };
    let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap(); let old = took(Duration::from_secs(1_000_000_000)); while now().as_millis() % 2000 > 100 { std::thread::sleep(Duration::from_millis(10)) } let even = Duration::from_secs(now().as_secs() / 2 * 2 + if cfg!(windows) { 2 } else { 0 }); let fresh = took(even); let fine = took(now() - Duration::from_nanos(1_000_100)); while now().as_millis() % 2000 < 1000 { std::thread::sleep(Duration::from_millis(10)) } let odd = took(Duration::from_secs(now().as_secs()));
    assert!(fresh >= Duration::from_millis(1200) && fresh < Duration::from_secs(8) && old < fresh / 2 && fine < fresh / 2 && (if cfg!(windows) { odd < fresh / 2 } else { odd >= Duration::from_millis(900) && odd < Duration::from_secs(8) }), "old {old:?}, a moment ago {fresh:?}, fine {fine:?}, odd {odd:?}");
}
/// 76. The third command that says "the same", `verify ARCHIVE FOLDER`, does not have the common rule: a file that changes after it was compared, while others still are, is "the same", exit code 0. With the same size or more bytes, or gone. That was 63 for `pack --verify`.
#[cfg(target_os = "linux")] #[test] fn review_verify_a_folder_that_changes_meanwhile() {
    let t = Dir::new("folder-while"); t.put("v.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096], *d = getenv(\"DO\"); sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (d && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { char *c = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); system(c); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "v.so", "v.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); t.put("d/a.log", "one\n"); t.put("d/b.log", "b\n"); t.ok(&["pack", "d"]); let mut bad = vec![];
    for line in ["echo NEW > d/a.log", "echo more >> d/a.log", ": > d/a.log", "rm d/a.log"] { t.put("d/a.log", "one\n"); let (c, o, e) = within({ let mut c = t.cmd(&["verify", "d.glass", "d"]); c.env("LD_PRELOAD", t.at("v.so")).env("DO", line); c }); assert!(fs::read(t.at("d/a.log")).unwrap_or_default() != b"one\n", "the library did nothing"); if c == 0 || !(o + &e).contains("a.log") { bad.push(line) } }
    assert!(bad.is_empty(), "\"d holds the same 2 files\", exit code 0, after: {bad:?}");
}
/// 76, for what is no file, with the words that `verify` has for each: a folder that became a file, one that is gone, a link that leads elsewhere, a file that is a link now. What stayed as it was is not named.
#[cfg(target_os = "linux")] #[test] fn verify_looks_at_folders_and_links_again() {
    let t = Dir::new("again-all"); t.put("v.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096], *d = getenv(\"DO\"); sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (d && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { char *c = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); system(c); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "v.so", "v.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    for (line, want) in [("true", ""), ("rmdir d/none; echo x > d/none", "changed: none\n"), ("rmdir d/none", "not in the folder: none\n"), ("ln -sfn b.log d/way", "changed: way\n"), ("rm d/way", "not in the folder: way\n"), ("ln -sf b.log d/a.log", "changed: a.log\n"), ("rm -r d/in", "not in the folder: in/c.log\n"), ("touch d/a.log", "changed: a.log\n")] {
        let _ = (fs::remove_dir_all(t.at("d")), fs::remove_file(t.at("d.glass"))); t.put("d/a.log", "one\n"); t.put("d/b.log", "b\n"); t.put("d/in/c.log", "c\n"); fs::create_dir(t.at("d/none")).unwrap(); sys::symlink("a.log", t.at("d/way")).unwrap(); t.ok(&["pack", "d"]);
        let (c, o, e) = within({ let mut c = t.cmd(&["verify", "d.glass", "d"]); c.env("LD_PRELOAD", t.at("v.so")).env("DO", line); c }); assert!(c == !want.is_empty() as i32 && o.starts_with(want) && o.lines().count() == 1 + !want.is_empty() as usize, "{line}: {c} {o}{e}");
    }
}

// ---- 72 and 75 on Linux: another program has the file open to write

/// A log that a running program holds open, and adds to: kept and named, exit code 1, and its later lines are there; the others are deleted. `--verify` names it and does not count it, exit code 0. So with one that has only a map of the file left. Who only reads is no reason to keep anything, nor is one who has closed it.
/// Changed since 0.1.0, which deleted such a log, and what the program wrote after that was gone.
#[cfg(target_os = "linux")] #[test] fn a_file_that_a_running_program_writes_to() {
    use std::{io::Write, os::fd::AsRawFd}; let t = Dir::new("in-use"); let all = || for n in ["a.log", "b.log", "c.log"] { t.put(&format!("d/{n}"), "one\n") };
    for map in [false, true] {
        all(); let mut f = File::options().read(true).append(!map).write(true).open(t.at("d/a.log")).unwrap(); let _reads = File::open(t.at("d/b.log")).unwrap(); let mut m = std::ptr::null_mut(); let mut held = None;
        if map { m = unsafe { libc::mmap(m, 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) }; assert!(m != libc::MAP_FAILED); drop(f) } else { f.write_all(b"two\n").unwrap(); held = Some(f) }
        let (c, o, e) = t.run(&["pack", "d", "--verify", "--force"]); assert!(c == 0 && o.contains("2 files are the same as the originals; 1 more, but another program has it open to write\n") && e.contains("a.log was the same, but another program has it open to write") && !e.contains("b.log"), "{map} {c} {o}{e}");
        let (_, o, _) = t.run(&["pack", "d", "--verify", "--force", "--json"]); assert!(o.contains("\"verified\":2,\"in_use\":1"), "{o}"); let (c, o, e) = t.run(&["verify", "d.glass", "d"]); assert!(c == 0 && o.contains("holds the same 3 files") && e.contains("a.log is the same, but another program has it open"), "{c} {o}{e}");
        for a in [&["pack", "d", "--delete-originals", "-o", "x.glass"][..], &["add", "d.glass", "d/.", "--delete-originals"]] { all(); if let Some(f) = &mut held { f.write_all(b"two\n").unwrap() } let _ = fs::remove_file(t.at("x.glass")); if a[0] == "add" { t.ok(&["pack", "d", "--force"]); }
            let (c, o, e) = t.run(a); assert!(c == 1 && e.contains("kept a.log: another program has it open to write") && e.matches("kept").count() == 1 && o.contains("deleted 2 files"), "{map} {a:?}: {c} {o}{e}"); assert!(t.at("d/a.log").exists() && !t.at("d/b.log").exists() && !t.at("d/c.log").exists()) }
        if let Some(mut f) = held { f.write_all(b"three\n").unwrap(); assert!(fs::read(t.at("d/a.log")).unwrap().ends_with(b"three\n")) } else { unsafe { libc::munmap(m, 4) }; }
        let (c, o, e) = t.run(&["pack", "d", "--delete-originals", "-o", "y.glass", "--json"]); assert!(c == 0 && !t.at("d").exists(), "closed by now: {c} {o}{e}"); fs::remove_file(t.at("y.glass")).unwrap();
    }
}
/// 72 for `verify` with a folder: what was written through a map after the comparison is seen by the second one, which only files get that somebody has open to write, or had when they were compared (77: he has let go of the map by the last look). If it is still equal then, all is well, and there is nothing to say.
#[cfg(target_os = "linux")] #[test] fn verify_compares_what_is_open_to_write_again() {
    use std::os::fd::AsRawFd; for (gone, text) in [(false, b"NEW\n"), (true, b"NEW\n"), (true, b"one\n")] {
    let t = Dir::new("map-folder"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); t.ok(&["pack", "d"]); let f = File::options().read(true).write(true).open(t.at("d/a.log")).unwrap(); let m = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) }; assert!(m != libc::MAP_FAILED); drop(f);
    let put = |s: &[u8; 4], m: usize| unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), m as *mut u8, 4) }; put(b"one\n", m as usize); let (at, go, done) = (m as usize, t.at("go"), t.at("done")); let w = std::thread::spawn(move || { let s = std::time::Instant::now(); while !go.exists() { if s.elapsed().as_secs() > 20 { return } std::thread::sleep(std::time::Duration::from_millis(2)) } unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), at as *mut u8, 4); if gone { libc::munmap(at as *mut libc::c_void, 4); } } fs::write(done, "").unwrap() });
    t.put("v.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096], *d = getenv(\"DO\"); sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (d && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { char *c = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); system(c); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "v.so", "v.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let (c, o, e) = within({ let mut c = t.cmd(&["verify", "d.glass", "d"]); c.env("LD_PRELOAD", t.at("v.so")).env("DO", "touch go; while [ ! -e done ]; do sleep 0.01; done"); c }); assert!(t.at("go").exists(), "nothing was written at that moment"); w.join().unwrap(); if !gone { unsafe { libc::munmap(m, 4) }; }
    if text == b"one\n" { assert!(c == 0 && !(o.clone() + &e).contains("a.log"), "{c} {o}{e}") } else { assert!(c == 1 && o.starts_with("changed: a.log\n"), "gone {gone}: {c} {o}{e}") } }
}
/// 77 and 80: the program writes through its map after the file was packed, and lets go of it after the comparison. The time does not tell, but who had the file open to write is known: so it has changed, and that is no fault of the disk, for which the archive would not be kept.
#[cfg(target_os = "linux")] #[test] fn a_map_that_is_written_to_before_the_comparison_and_gone_after_it() {
    let t = Dir::new("map-both"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let f = File::options().read(true).write(true).open(t.at("d/a.log")).unwrap();
    let at = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, std::os::fd::AsRawFd::as_raw_fd(&f), 0) }; assert!(at != libc::MAP_FAILED); let at = at as usize; let put = |s: &[u8; 4], m: usize| unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), m as *mut u8, 4) }; put(b"one\n", at);
    let top = t.at(""); let w = std::thread::spawn(move || { let s = std::time::Instant::now(); let wait = |n: &str| while !top.join(n).exists() && s.elapsed().as_secs() < 20 { std::thread::sleep(std::time::Duration::from_millis(2)) };
        wait("go"); unsafe { std::ptr::copy_nonoverlapping(b"NEW\n".as_ptr(), at as *mut u8, 4) }; fs::write(top.join("done"), "").unwrap(); wait("go2"); unsafe { libc::munmap(at as *mut libc::c_void, 4) }; drop(f); fs::write(top.join("done2"), "").unwrap() });
    let (c, o, e) = afterwards(&t, &["pack", "d", "--verify"], "touch go; while [ ! -e done ]; do sleep 0.01; done THEN touch go2; while [ ! -e done2 ]; do sleep 0.01; done"); assert!(t.at("go2").exists(), "nothing was written at that moment: {c} {o}{e}"); w.join().unwrap();
    assert!(c == 1 && e.contains("a.log has changed") && t.ok(&["cat", "d.glass", "a.log"]) == "one\n", "{c} {o}{e}");
}
/// A program that starts others gives each a copy of what it has open, until the other program begins. Such a moment is no reason to keep a file, nor does it cost much to ask again for one that is really open.
#[cfg(target_os = "linux")] #[test] fn open_to_write_for_a_moment_only() {
    use std::io::Write; let t = Dir::new("write-moment"); let all = || { let _ = fs::remove_file(t.at("d.glass")); for i in 0..60 { t.put(&format!("d/{i}.log"), format!("{i}\n")) } t.ok(&["pack", "d"]) }; let a = ["add", "d.glass", "d/.", "--delete-originals"];
    for round in 0..5 { all(); let f = File::options().append(true).open(t.at("d/0.log")).unwrap(); let mut c = t.cmd(&a).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); std::thread::sleep(std::time::Duration::from_millis(15)); drop(f); let _ = c.wait(); let (c, o, e) = said(c.wait_with_output().unwrap()); assert!(c == 0 && !t.at("d/0.log").exists(), "{round}: {c} {o}{e}") }
    all(); let mut v: Vec<File> = (0..60).map(|i| File::options().append(true).open(t.at(&format!("d/{i}.log"))).unwrap()).collect(); let start = std::time::Instant::now(); let (c, _, e) = t.run(&a); assert!(c == 1 && e.contains("and 40 more were kept") && start.elapsed().as_millis() < 3000, "{:?} {c} {e}", start.elapsed()); v[7].write_all(b"more\n").unwrap();
}
/// The question must not disturb who opens the file to write in that moment: he waits until it is answered, gets no error, and what he writes is there; and the signal with which the system tells `glass` of him does not end it. A library puts such a program into the moment in which `glass` has the lease.
/// And where the system gives no lease, to a user who is not the owner (EACCES) or on a disk that has none (EINVAL), nothing is known, and all is as without the question.
#[cfg(target_os = "linux")] #[test] fn the_question_who_writes_disturbs_nobody() {
    let t = Dir::new("write-lease"); t.put("l.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <errno.h>\n#include <fcntl.h>\n#include <stdarg.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\nstatic int go(const char *name, int fd, int how, long x) { int (*real)(int, int, ...) = dlsym(RTLD_NEXT, name); char *no = getenv(\"NO\"), *d = getenv(\"DO\"), p[40], l[4096]; if (how != F_SETLEASE || x != F_RDLCK) return real(fd, how, x); if (no) { errno = atoi(no); return -1; }\n int r = real(fd, how, x); sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (!r && d && k > 5 && !memcmp(l + k - 5, \"b.log\", 5)) { char *c = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); system(c); usleep(300000); } return r; }\nint fcntl(int fd, int how, ...) { va_list v; va_start(v, how); long x = va_arg(v, long); va_end(v); return go(\"fcntl\", fd, how, x); }\nint fcntl64(int fd, int how, ...) { va_list v; va_start(v, how); long x = va_arg(v, long); va_end(v); return go(\"fcntl64\", fd, how, x); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "l.so", "l.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    // SIGIO as it is for a program that a user starts: another test ignores it, and who is started takes that over
    let run = |a: &[&str], k: &str, v: &str| within({ let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("l.so")).env(k, v); unsafe { c.pre_exec(|| { libc::signal(libc::SIGIO, libc::SIG_DFL); Ok(()) }); } c }); let all = || { let _ = fs::remove_file(t.at("d.glass")); for n in ["a.log", "b.log"] { t.put(&format!("d/{n}"), "one\n") } };
    // `waited` is made before the writer opens the file, `wrote` when he has it: not before `glass` gave the lease back
    for a in [&["pack", "d", "--verify"][..], &["add", "d.glass", "d/.", "--delete-originals"], &["verify", "d.glass", "d"]] { all(); if a[0] != "pack" { t.ok(&["pack", "d"]); } for n in ["waited", "wrote"] { let _ = fs::remove_file(t.at(n)); }
        let (c, o, e) = run(a, "DO", "(date +%s%N > waited; echo more >> d/b.log && date +%s%N > wrote || echo failed > wrote) >/dev/null 2>&1 &"); assert!(matches!(c, 0..=2), "ended by a signal: {c} {o}{e}"); let start = std::time::Instant::now(); while fs::read(t.at("wrote")).map_or(true, |b| b.is_empty()) && start.elapsed().as_secs() < 10 { std::thread::sleep(std::time::Duration::from_millis(10)) }
        let at = |n: &str| fs::read_to_string(t.at(n)).unwrap_or_else(|x| panic!("{a:?} {n}: {x}: {c} {o}{e}")).trim().parse::<u64>().unwrap_or_else(|_| panic!("{n}: the writer got an error")); assert!(at("wrote") - at("waited") > 100_000_000, "the writer did not come in the moment of the lease"); if t.at("d/b.log").exists() { assert!(fs::read(t.at("d/b.log")).unwrap().ends_with(b"more\n")) } else { assert_eq!(a[0], "add") }
    }
    for no in ["13", "22"] { all(); let f = File::options().append(true).open(t.at("d/a.log")).unwrap(); let (c, o, e) = run(&["pack", "d", "--verify"], "NO", no); assert!(c == 0 && o.contains("2 files are the same as the originals\n") && !e.contains("open to write"), "{no}: {c} {o}{e}"); let (c, o, e) = run(&["add", "d.glass", "d/.", "--delete-originals"], "NO", no); assert!(c == 0 && !t.at("d/a.log").exists(), "{no}: {c} {o}{e}"); drop(f) }
    if fs::metadata("/etc/passwd").is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) != unsafe { libc::geteuid() }) { let (c, o, e) = t.run(&["pack", "/etc/passwd", "-o", "p.glass", "--verify"]); assert!(c == 0 && o.contains("1 file is the same") && !e.contains("open to write"), "{c} {o}{e}") }
}
/// As the test of maps above, but the program lets go of the map and of the file right after its last write: at the last look nobody has the file open, and the page was written to before, so its time does not move.
#[cfg(target_os = "linux")] #[test] fn review_a_map_that_is_gone_at_the_last_look() {
    let t = Dir::new("map-gone"); let run = |a: &[&str]| {
        let _ = (fs::remove_dir_all(t.at("d")), fs::remove_file(t.at("go")), fs::remove_file(t.at("done")), fs::remove_file(t.at("d.glass"))); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let f = File::options().read(true).write(true).open(t.at("d/a.log")).unwrap();
        let m = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, std::os::fd::AsRawFd::as_raw_fd(&f), 0) }; assert!(m != libc::MAP_FAILED); let put = |s: &[u8; 4], m: usize| unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), m as *mut u8, 4) }; put(b"one\n", m as usize);
        let (at, go, done) = (m as usize, t.at("go"), t.at("done")); let w = std::thread::spawn(move || { let s = std::time::Instant::now(); while !go.exists() && s.elapsed().as_secs() < 20 { std::thread::sleep(std::time::Duration::from_millis(2)) } unsafe { std::ptr::copy_nonoverlapping(b"NEW\n".as_ptr(), at as *mut u8, 4); libc::munmap(at as *mut libc::c_void, 4) }; drop(f); fs::write(done, "").unwrap() });
        let r = afterwards(&t, a, "touch go; while [ ! -e done ]; do sleep 0.01; done"); assert!(t.at("go").exists(), "nothing was written at that moment"); w.join().unwrap(); (r, t.at("d.glass").exists().then(|| t.ok(&["cat", "d.glass", "a.log"])), t.at("d/a.log").exists())
    };
    let ((c, o, e), has, there) = run(&["pack", "d", "--delete-originals"]); assert!(there || has.as_deref() == Some("NEW\n"), "deleted, and the archive has only {has:?}: {c} {o}{e}");
    let ((c, o, e), has, _) = run(&["pack", "d", "--verify"]); assert!(c == 1 && e.contains("a.log"), "called the same, and the archive has {has:?}: {c} {o}{e}");
}
/// The disk of a container (overlay): a program has closed the file, but still writes through a map of it. On the disk below that counts as open to write, here not: the lease asks for the file of the overlay, and the map belongs to the one below.
#[cfg(target_os = "linux")] #[test] #[ignore = "known limit, see HELP.md: in a container nothing tells of a memory map whose file is closed"] fn review_a_map_in_a_container() {
    let t = Dir::new("overlay"); t.put("hold.c", "#include <fcntl.h>\n#include <stdlib.h>\n#include <sys/mman.h>\n#include <unistd.h>\nint main(int c, char **v) { int f = open(v[1], O_RDWR); volatile char *m = mmap(0, 4, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0); m[0] = 'o'; close(f); close(open(\"on\", O_CREAT | O_WRONLY, 0644)); for (int i = 0; i < 5000 && access(\"go\", 0); i++) usleep(2000); m[0] = 'N'; m[1] = 'E'; m[2] = 'W'; close(open(\"done\", O_CREAT | O_WRONLY, 0644)); for (int i = 0; i < 5000 && access(\"end\", 0); i++) usleep(2000); }\n");
    assert!(Command::new("cc").args(["-w", "-o", "hold", "hold.c"]).current_dir(&t.0).status().unwrap().success()); let _ = meanwhile(&t, &["--version"], ""); // makes do.so
    t.put("in.sh", "mkdir lo up wk m && mount -t overlay overlay -o lowerdir=lo,upperdir=up,workdir=wk m || { echo no overlay; exit 77; }\ntop=$PWD; cd m; mkdir d; printf 'one\\n' > d/a.log; printf 'two\\n' > d/b.log; $top/hold d/a.log & while [ ! -e on ]; do sleep 0.01; done\n\"$G\" pack d --verify; echo \"verify $?\"\n\"$G\" pack d -o e.glass --delete-originals; echo \"delete $?\"; touch go; while [ ! -e done ]; do sleep 0.01; done; touch end; wait; [ -e d/a.log ] && echo there; exit 0\n");
    let g = std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into()); let mut c = Command::new("unshare"); c.args(["-Urm", "sh", "in.sh"]).current_dir(&t.0).env("G", g).env("XDG_CONFIG_HOME", t.at("home")).stdin(Stdio::null()); let (c, o, e) = within(c); let _ = Command::new("chmod").args(["-R", "u+rwx", "wk"]).current_dir(&t.0).status();
    if c != 0 { println!("no overlay disk here, not tested: {c} {o}{e}"); return } assert!(o.contains("there\n") && e.contains("a.log"), "a program still writes to a.log, and nothing is said of it, or it is deleted: {o}{e}");
}
/// As the test of coarse times above, on a disk that counts whole seconds: HFS+, ext3, ext4 with small inodes, sshfs. Only even seconds are waited for.
#[cfg(target_os = "linux")] #[test] fn review_a_disk_with_times_in_seconds() {
    let t = Dir::new("seconds"); t.put("f.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <fcntl.h>\n#include <stdio.h>\n#include <string.h>\n#include <sys/stat.h>\n#include <unistd.h>\nstatic int back, done;\nint posix_fadvise(int fd, off_t a, off_t n, int how) { back = 1; return 0; }\nint posix_fadvise64(int fd, off_t a, off_t n, int how) { back = 1; return 0; }\nint statx(int d, const char *p, int f, unsigned m, struct statx *s) { static int (*real)(int, const char *, int, unsigned, struct statx *); if (!real) real = dlsym(RTLD_NEXT, \"statx\"); int r = real(d, p, f, m, s); if (!r) { s->stx_mtime.tv_nsec = 0; s->stx_ctime = s->stx_mtime; } return r; }\nssize_t pread64(int fd, void *b, size_t n, off64_t at) { static ssize_t (*real)(int, void *, size_t, off64_t); if (!real) real = dlsym(RTLD_NEXT, \"pread64\"); ssize_t r = real(fd, b, n, at); char p[40], l[4096]; sprintf(p, \"/proc/self/fd/%d\", fd); ssize_t k = readlink(p, l, 4095); if (back && !done && k > 5 && !memcmp(l + k - 5, \"a.log\", 5)) { done = 1; l[k] = 0; int w = open(l, O_WRONLY); pwrite(w, \"NEW\\n\", 4, 0); close(w); } return r; }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "f.so", "f.c", "-ldl"]).current_dir(&t.0).status().unwrap().success());
    for a in [&["pack", "d", "--delete-originals"][..], &["pack", "d", "--verify"]] {
        let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 2000; while !(1000..1200).contains(&now()) { std::thread::sleep(std::time::Duration::from_millis(20)) } // all of it in one second, an odd one
        let _ = (fs::remove_dir_all(t.at("d")), fs::remove_file(t.at("d.glass"))); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let (c, o, e) = within({ let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("f.so")); c }); let has = if t.at("d.glass").exists() { t.ok(&["cat", "d.glass", "a.log"]) } else { String::new() };
        assert!(has == "NEW\n" || c != 0 && t.at("d/a.log").exists(), "{a:?} says that all is well, and the archive has {has:?} for \"NEW\\n\": {c} {o}{e}");
    }
}
/// 77 when files are deleted: when the last comparison ends the program still has file and map; it writes once more and ends just before the file is deleted, at which moment nobody has it open.
#[cfg(target_os = "linux")] #[test] fn review_a_map_that_is_gone_before_it_is_deleted() {
    let t = Dir::new("map-delete"); t.put("u.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <stdlib.h>\n#include <string.h>\nint unlink(const char *p) { static int (*real)(const char *); if (!real) real = dlsym(RTLD_NEXT, \"unlink\"); char *d = getenv(\"DO\"); if (d) { d = strdup(d); unsetenv(\"DO\"); unsetenv(\"LD_PRELOAD\"); system(d); } return real(p); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "u.so", "u.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); t.put("d/a.log", "two\n"); t.put("d/z.log", "one\n"); let f = File::options().read(true).write(true).open(t.at("d/z.log")).unwrap();
    let at = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, std::os::fd::AsRawFd::as_raw_fd(&f), 0) }; assert!(at != libc::MAP_FAILED); let at = at as usize; let put = |s: &[u8; 4], m: usize| unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), m as *mut u8, 4) }; put(b"one\n", at);
    let (go, done) = (t.at("go"), t.at("done")); let w = std::thread::spawn(move || { let s = std::time::Instant::now(); while !go.exists() && s.elapsed().as_secs() < 20 { std::thread::sleep(std::time::Duration::from_millis(2)) } unsafe { std::ptr::copy_nonoverlapping(b"NEW\n".as_ptr(), at as *mut u8, 4); libc::munmap(at as *mut libc::c_void, 4) }; drop(f); fs::write(done, "").unwrap() });
    let (c, o, e) = within({ let mut c = t.cmd(&["pack", "d", "--delete-originals"]); c.env("LD_PRELOAD", t.at("u.so")).env("DO", "touch go; while [ ! -e done ]; do sleep 0.01; done"); c }); assert!(t.at("go").exists(), "nothing was written at that moment"); w.join().unwrap();
    let has = t.ok(&["cat", "d.glass", "z.log"]); assert!(sys::files(&t.0).iter().any(|f| f.ends_with("z.log")) || has == "NEW\n", "deleted, and the archive has only {has:?}: {c} {o}{e}");
}
/// 80: the last write through the map comes after the file was packed and before it is compared, and then the program ends. Nothing tells that from a fault of the disk, so what is said has to name both: today it is only the disk and the memory.
#[cfg(target_os = "linux")] #[test] fn review_a_map_that_is_gone_before_the_comparison() {
    let t = Dir::new("map-early"); t.put("d/a.log", "one\n"); t.put("d/b.log", "two\n"); let f = File::options().read(true).write(true).open(t.at("d/a.log")).unwrap();
    let at = unsafe { libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, std::os::fd::AsRawFd::as_raw_fd(&f), 0) }; assert!(at != libc::MAP_FAILED); let at = at as usize; let put = |s: &[u8; 4], m: usize| unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), m as *mut u8, 4) }; put(b"one\n", at);
    let (go, done) = (t.at("go"), t.at("done")); let w = std::thread::spawn(move || { let s = std::time::Instant::now(); while !go.exists() && s.elapsed().as_secs() < 20 { std::thread::sleep(std::time::Duration::from_millis(2)) } unsafe { std::ptr::copy_nonoverlapping(b"NEW\n".as_ptr(), at as *mut u8, 4); libc::munmap(at as *mut libc::c_void, 4) }; drop(f); fs::write(done, "").unwrap() });
    let (c, o, e) = meanwhile(&t, &["pack", "d", "--verify"], "touch go; while [ ! -e done ]; do sleep 0.01; done"); assert!(t.at("go").exists(), "nothing was written at that moment"); w.join().unwrap(); assert!(c != 0 && e.contains("a.log") && (e.contains("changed") || e.contains("program")), "{c} {o}{e}");
}
/// 81: many files that a program writes over at the same length without a pause. Each is waited for three times before `glass` gives it up, and one after the other, whatever the number of threads: 150 files took 13 s, and 0.1 s without that wait. All of them can be waited for at once, or the wait can end for all when it has lasted too long.
#[test] fn review_many_files_that_are_written_over_all_the_time() {
    let t = Dir::new("busy"); for i in 0..150 { t.put(&format!("d/{i}.log"), format!("{i:05} line\n")) } t.ok(&["pack", "d"]); let mut few = vec![];
    // it is no trial if the writing did not get round once while `glass` ran: on a busy Mac of GitHub it was only 73 files. Then all again, and after ten times it is red. The time counts in each of them
    for _ in 0..10 { let (stop, written) = (std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicU32::new(0)); let started = std::time::Instant::now();
    let (r, took, meanwhile) = std::thread::scope(|s| {
        s.spawn(|| while !stop.load(std::sync::atomic::Ordering::Relaxed) && started.elapsed().as_secs() < 60 { for i in 0..150 { if let Ok(mut f) = File::options().write(true).open(t.at(&format!("d/{i}.log"))) { if std::io::Write::write_all(&mut f, format!("{i:05}").as_bytes()).is_ok() { written.fetch_add(1, std::sync::atomic::Ordering::Relaxed); } } } std::thread::sleep(std::time::Duration::from_millis(1)) });
        std::thread::sleep(std::time::Duration::from_millis(50)); let many = || written.load(std::sync::atomic::Ordering::Relaxed); let was = many(); let s = std::time::Instant::now(); let r = t.run(&["verify", "d.glass", "d"]); let took = s.elapsed(); let n = many() - was; stop.store(true, std::sync::atomic::Ordering::Relaxed); (r, took, n)
    }); assert!(took.as_secs_f64() < 4.0, "{took:?} for 150 small files: {:?} {}", r.0, r.1.lines().last().unwrap_or("")); if meanwhile > 150 { return } few.push(meanwhile) }
    panic!("only so many files were written over while it ran: {few:?}");
}
