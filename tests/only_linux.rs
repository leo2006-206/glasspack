//! What only Linux has, as it is today (0.1.0): whoever changes the program for another system must not change this. The numbers are those of the list of special cases; what other tests cover already stands here by name.
//!  1. Names that are no text: `archive::awkward_folder_comes_back_exactly`, `commands::odd_names`, `review2::names_that_are_not_utf8`.
//!  2. Names that other systems do not allow: `names_of_every_kind` here, `review::names_with_a_backslash`, `archive::awkward_folder_comes_back_exactly`.
//!  3. No name before it is complete: `a_killed_pack_leaves_nothing`, `a_killed_pack_without_nameless_files` here, `change::killed`, `review::odd_disks_for_the_archive`.
//!  4. What the archive cannot bring back is kept: `an_access_list_keeps_a_file` here, `audit::m4_replace_keeps_what_the_archive_cannot`, `review::replace_tells_that_the_group_is_lost`, `review::replace_keeps_the_file_of_another_owner`.
//!  5. `compact` keeps what the file is: `change::compact_keeps_what_the_file_is`, `repair::respects`; its access list: here.
//!  6. Links: `links_of_every_kind` here.
//!  7. Things that are no files: `what_is_no_file_is_named`, `the_standard_input_as_a_path` here, `archive::small_cases`, `must_haves::progress_as_a_bar`.
//!  8. `| head` and Ctrl-C: `ends_as_a_shell_expects` here, `commands::an_input_or_a_disk_that_fails`; closed input: `review2::a_closed_input`; closed output: `a_closed_output_is_no_error` here (`review::closed_output` holds what would be better).
//!  9. Times: `times_to_the_nanosecond` here, `archive::awkward_folder_comes_back_exactly`.
//! 10. Little memory: `with_little_memory` here, `audit::h5_names_count_as_memory`.
//! `GLASS_BIN=/path/to/other/glass` runs the tests on another build.
#![cfg(target_os = "linux")]
use std::{fs, os::unix::{fs::{FileTypeExt, MetadataExt}, process::ExitStatusExt}, path::{Path, PathBuf}, process::{Output, Stdio}, time::Duration};
mod forge;
mod sys;
use sys::Command;
use sys::{clean, same, symlink};
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("linux-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn here(&self, c: &mut Command) -> Output { c.current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).env("G", program()).output().unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(program()); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    fn names(&self) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != "home").collect(); v.sort(); v }
    /// A backend that takes its time, so that a run can be caught at work.
    fn slowly(&self) -> [&'static str; 4] { self.put("slow.sh", "sleep 0.2; exec gzip -1"); self.put("home/glasspack/config.toml", "[commands]\n\"sh slow.sh\" = \"gzip -d\"\n"); for i in 0..70 { self.put(&format!("d/{i}.txt"), noise(i, 300_000)) } ["--backend", "cmd:sh slow.sh", "-j", "1"] }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
fn program() -> std::ffi::OsString { std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into()) }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn noise(seed: u64, n: usize) -> String { let mut x = seed + 88172645463325252; (0..n / 17).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; format!("{x:016x}\n") }).collect() }

/// 4. Two inputs, one with a path that is nearly too long: `--delete-originals` keeps it, or it comes back both ways, in a new folder with the name of the archive and in the same place (`-o .`, which is a much longer path). One that is far from that goes, as always.
#[test] fn long_paths_come_back_or_stay() {
    let t = Dir::new("far"); let mut bad = vec![]; let (mut kept, mut gone) = (0, 0); let deep = |top: &str| Command::new("find").args([top, "-type", "f", "-name", "fff*"]).current_dir(&t.0).output().is_ok_and(|o| !o.stdout.is_empty()); let whole = fs::canonicalize(&t.0).unwrap().as_os_str().len();
    let most = libc::PATH_MAX as usize - 1; for name in ["x", "an-archive-with-a-longer-name"] { let glass = format!("{name}.glass"); for n in [3000, most - whole - 70, most - whole - 30, most - whole - 22, most - whole - 10, most - 60, most - 40, most - 23, most - 15, most - 3] { // longer ones `pack` cannot read
        for (way, top) in [(&[][..], &format!("{name}/d")[..]), (&["-o", "."], "d")] {
        let mut parts = vec!["d".to_string()]; let mut left = n - 2; while left > 251 { parts.push("p".repeat(200)); left -= 201 } t.put("z", "z\n");
        assert!(Command::new("python3").args(["-c", "import os,sys\nfor p in sys.argv[1].split('/'): os.makedirs(p,exist_ok=True); os.chdir(p)\nopen(sys.argv[2],'w').write('deep\\n')", &parts.join("/"), &"f".repeat(left)]).current_dir(&t.0).status().unwrap().success());
        let o = t.run(&["pack", "d", "z", "-o", &glass, "--delete-originals"]); let e = text(&o.stderr); let end = |e: &str| e.chars().rev().take(120).collect::<Vec<_>>().into_iter().rev().collect::<String>(); assert!(!t.at("z").exists(), "{}", end(&e));
        if deep("d") { kept += 1; if n == 3000 || o.status.code() != Some(1) || !e.contains("kept d/") { bad.push(format!("{n} {way:?}: kept, ={:?} {}", o.status.code(), end(&e))) } } else { gone += 1; let u = t.run(&[&["unpack", &glass], way].concat()); if u.status.code() != Some(0) || !deep(top) { bad.push(format!("{n} {way:?}: deleted, and not back ={:?} {}", u.status.code(), end(&text(&u.stderr)))) } }
        assert!(Command::new("rm").args(["-rf", "d", "z", name, &glass]).current_dir(&t.0).status().unwrap().success())
    } } } assert!(bad.is_empty() && kept > 0 && gone > 0, "kept {kept}, gone {gone}: {bad:#?}");
}
/// 4. Something else has the name of the working folder, and `unpack` takes one with a longer name: `--delete-originals` keeps what has no room in that one, or `unpack` brings it back in the same place. With 8 bytes of room it goes.
#[test] fn a_longer_working_folder_costs_no_original() {
    let t = Dir::new("taken"); let mut bad = vec![]; let whole = fs::canonicalize(&t.0).unwrap().as_os_str().len(); let deep = || Command::new("find").args(["d", "-type", "f", "-name", "fff*"]).current_dir(&t.0).output().is_ok_and(|o| !o.stdout.is_empty());
    for taken in [1, 999] { for room in 0..=8 {
        for k in 1..=taken { t.put(&if k == 1 { ".glass-partial/mine".into() } else { format!(".glass-partial-{k}/mine") }, "mine\n") } t.put("z", "z\n");
        let n = libc::PATH_MAX as usize - 1 - whole - "/.glass-partial/files/".len() - room; let mut parts = vec!["d".to_string()]; let mut left = n - 2; while left > 251 { parts.push("p".repeat(200)); left -= 201 }
        assert!(Command::new("python3").args(["-c", "import os,sys\nfor p in sys.argv[1].split('/'): os.makedirs(p,exist_ok=True); os.chdir(p)\nopen(sys.argv[2],'w').write('deep\\n')", &parts.join("/"), &"f".repeat(left)]).current_dir(&t.0).status().unwrap().success());
        let o = t.run(&["pack", "d", "z", "-o", "x.glass", "--delete-originals"]); let e = text(&o.stderr); assert!(!t.at("z").exists());
        if deep() { if room == 8 || o.status.code() != Some(1) || !e.contains("kept d/") { bad.push(format!("{taken} taken, room {room}: kept, ={:?}", o.status.code())) } } else { let u = t.run(&["unpack", "x.glass", "-o", "."]); if u.status.code() != Some(0) || !deep() { bad.push(format!("{taken} taken, room {room}: deleted, and not back ={:?}", u.status.code())) } }
        assert_eq!(fs::read(t.at(".glass-partial/mine")).unwrap(), b"mine\n"); assert!(Command::new("rm").args(["-rf", "--"]).args(t.names()).current_dir(&t.0).status().unwrap().success()) // step by step, for paths that are too long for one
    } } assert!(bad.is_empty(), "{bad:#?}");
}
/// 2. Whatever other systems think of a name, here all come back: into a new folder, into one that is there, and one by one.
#[test] fn names_of_every_kind() {
    let t = Dir::new("names"); let names = ["a\\b", "C:x", "a:b", "*", "?", "<>|\"", "line\nbreak", "\r", "\x01\x1b[31m\x7f", "dot.", "dots..", "space ", " space", "CON", "con.txt", "NUL", "COM1", "COM\u{b9}", "..x", "...", "File", "file", "FILE", "e\u{301}", "\u{e9}", "-x", "--", "~", "$HOME", "'", "\u{feff}", "\u{202e}x", "\u{fffd}"];
    for (i, n) in names.iter().enumerate() { t.put(&format!("d/{n}"), format!("{i}\n")); t.put(&format!("d/in {n}/{n}"), format!("in {i}\n")) } t.put(&format!("d/{}", "n".repeat(255)), "long\n"); t.put(&format!("d/{}", "\u{e9}".repeat(127)), "long\n");
    t.ok(&["pack", "d"]); t.ok(&["verify", "d.glass", "d"]); t.ok(&["unpack", "d.glass", "-o", "new"]); same(&t.at("d"), &t.at("new")); t.put("there/mine", "mine\n"); t.ok(&["unpack", "d.glass", "-o", "there"]); fs::remove_file(t.at("there/mine")).unwrap(); same(&t.at("d"), &t.at("there"));
    for (i, n) in names.iter().enumerate() { let n = format!("in {n}/{n}"); assert_eq!(t.ok(&["cat", "d.glass", &format!("/{n}")]), format!("in {i}\n"), "{n:?}"); let _ = fs::remove_dir_all(t.at("one")); t.ok(&["unpack", "d.glass", &format!("/{n}"), "-o", "one"]); assert_eq!(fs::read_to_string(t.at("one").join(&n)).unwrap(), format!("in {i}\n")); assert_eq!(sys::files(&t.at("one")), [n]) }
}
/// 3. However it is ended, while it works nothing has a name, and nothing is left.
#[test] fn a_killed_pack_leaves_nothing() {
    let t = Dir::new("killed"); let how = t.slowly(); t.put("f", "f\n"); let names = t.names(); if !names_none_while(&t, &how, libc::SIGKILL) { return eprintln!("no nameless files here: not tested") } assert_eq!(t.names(), names); assert!(names_none_while(&t, &how, libc::SIGINT)); assert_eq!(t.names(), names); t.ok(&["pack", "f", "-o", "d.glass"]);
}
/// False: this disk has no nameless files.
fn names_none_while(t: &Dir, how: &[&str], signal: i32) -> bool {
    let mut c = t.cmd(&[&["pack", "d"], how].concat()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(1500)); let there = t.names().iter().any(|n| n.starts_with("d.glass")); assert!(c.try_wait().unwrap().is_none(), "too quick for this test");
    unsafe { libc::kill(c.id() as i32, signal) }; let s = c.wait().unwrap(); assert_eq!(s.signal(), Some(signal)); !there
}
/// 3. Where the disk has no nameless files, a file with `.partial-` in its name holds what is done. Killed, it stays: it is no archive, and it is in nobody's way. A run that ends by itself, also with an error, leaves none.
#[test] fn a_killed_pack_without_nameless_files() {
    let t = Dir::new("named"); let how = t.slowly(); t.put("f", "f\n"); t.put("shim.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <errno.h>\n#include <fcntl.h>\n#include <stdarg.h>\n#include <sys/types.h>\nint open64(const char *p, int f, ...) { static int (*real)(const char *, int, ...); if (!real) real = dlsym(RTLD_NEXT, \"open64\"); va_list a; va_start(a, f); int m = va_arg(a, int); va_end(a); if ((f & O_TMPFILE) == O_TMPFILE) { errno = EOPNOTSUPP; return -1; } return real(p, f, m); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "shim.so", "shim.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let names = t.names(); let cmd = |a: &[&str]| { let mut c = t.cmd(a); c.env("LD_PRELOAD", t.at("shim.so")); c };
    for signal in [libc::SIGKILL, libc::SIGINT] {
        let mut c = cmd(&[&["pack", "d"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(1500)); unsafe { libc::kill(c.id() as i32, signal) }; assert_eq!(c.wait().unwrap().signal(), Some(signal));
        let left: Vec<String> = t.names().into_iter().filter(|n| !names.contains(n)).collect(); assert!(left.len() == 1 && left[0].starts_with("d.glass.partial-"), "{left:?}"); assert_eq!(t.run(&["ls", &left[0]]).status.code(), Some(2)); assert_eq!(t.run(&["unpack", &left[0], "-o", "o"]).status.code(), Some(2)); assert!(!t.at("o").exists());
        let o = cmd(&["pack", "f", "-o", "d.glass"]).output().unwrap(); assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr)); assert_eq!(t.ok(&["ls", "d.glass"]), "f\n"); assert_eq!(t.names().iter().filter(|n| n.contains(".partial-")).count(), 1); for n in [&left[0], "d.glass"] { fs::remove_file(t.at(n)).unwrap() }
    }
    assert_eq!(cmd(&["pack", "nope", "-o", "d.glass"]).output().unwrap().status.code(), Some(2)); assert_eq!(cmd(&["pack", "d", "-o", "d.glass", "--memory", "20M"]).output().unwrap().status.code(), Some(2)); assert_eq!(t.names(), names);
}
/// `user::rw-,user:0:r--,group::r--,mask::r--,other::r--`, as the system keeps it.
fn set_list(p: &Path) -> bool {
    let mut v = 2u32.to_le_bytes().to_vec(); for (tag, perm, id) in [(1u16, 6u16, u32::MAX), (2, 4, 0), (4, 4, u32::MAX), (16, 4, u32::MAX), (32, 4, u32::MAX)] { v.extend(tag.to_le_bytes()); v.extend(perm.to_le_bytes()); v.extend(id.to_le_bytes()) }
    let c = std::ffi::CString::new(p.to_str().unwrap()).unwrap(); unsafe { libc::setxattr(c.as_ptr(), c"system.posix_acl_access".as_ptr(), v.as_ptr().cast(), v.len(), 0) == 0 }
}
fn has_list(p: &Path) -> bool { let c = std::ffi::CString::new(p.to_str().unwrap()).unwrap(); unsafe { libc::getxattr(c.as_ptr(), c"system.posix_acl_access".as_ptr(), std::ptr::null_mut(), 0) > 0 } }
/// 4. and 5. An access list is in no archive: the file stays. That of an archive goes along with `compact`.
#[test] fn an_access_list_keeps_a_file() {
    let t = Dir::new("acl"); t.put("d/listed", "1\n"); t.put("d/plain", "2\n"); if !set_list(&t.at("d/listed")) { return eprintln!("no access lists here: not tested") }
    let o = t.run(&["pack", "d", "--delete-originals"]); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(1)); assert!(e.contains("kept listed: it has") && !e.contains("kept plain"), "{e}"); assert!(has_list(&t.at("d/listed")) && !t.at("d/plain").exists()); t.ok(&["verify", "d.glass"]);
    assert!(set_list(&t.at("d.glass"))); let before = fs::metadata(t.at("d.glass")).unwrap(); t.ok(&["rm", "d.glass", "plain"]); t.ok(&["compact", "d.glass"]); let now = fs::metadata(t.at("d.glass")).unwrap(); assert!(has_list(&t.at("d.glass")) && now.mode() == before.mode() && now.ino() != before.ino()); assert_eq!(t.ok(&["ls", "d.glass"]), "listed\n");
}
/// 6. A link goes in as a link, wherever it leads, and nothing is followed; the names of one file are files.
#[test] fn links_of_every_kind() {
    let t = Dir::new("links"); t.put("d/k/x", "x\n"); t.put("out/secret", "s\n"); for (to, at) in [("k/x", "file"), ("k", "folder"), ("nothing", "nothing-there"), ("b", "a"), ("a", "b"), ("self", "self"), (".", "here"), ("..", "k/up"), ("../out", "away"), ("/", "root"), ("k//x", "twice"), ("k/", "slash")] { symlink(to, t.at("d").join(at)).unwrap() } fs::hard_link(t.at("d/k/x"), t.at("d/hard")).unwrap();
    assert!(t.ok(&["pack", "d"]).starts_with("d.glass: 2 files, 4B")); t.ok(&["unpack", "d.glass", "-o", "o"]); same(&t.at("d"), &t.at("o")); t.ok(&["verify", "d.glass", "d"]); assert_ne!(sys::ino(t.at("o/hard")), sys::ino(t.at("o/k/x")));
    assert_eq!(t.ok(&["grep", "-l", "x", "d.glass"]).lines().count(), 2); let l = t.ok(&["ls", "-l", "d.glass"]); assert!(l.contains(" twice -> k//x\n") && l.contains(" slash -> k/\n") && l.contains(" root -> /\n"), "{l}");
}
/// 7. Left out with a note, exit code 1; the rest is packed, and none of them is waited for.
#[test] fn what_is_no_file_is_named() {
    let t = Dir::new("things"); t.put("d/f", "f\n"); sys::fifo(t.at("d/pipe")); let _s = std::os::unix::net::UnixListener::bind(t.at("d/socket")).unwrap(); assert!(fs::symlink_metadata(t.at("d/socket")).unwrap().file_type().is_socket());
    let o = t.run(&["pack", "d"]); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(1)); assert!(e.contains("skipped pipe: ") && e.contains("skipped socket: "), "{e}"); assert_eq!(t.ok(&["ls", "d.glass"]), "f\n"); let o = t.run(&["pack", "/dev/null", "-o", "n.glass"]); assert!(o.status.code() == Some(2) && text(&o.stderr).contains("error[not-a-file]")); assert!(!t.at("n.glass").exists());
}
/// 7. As a file it is a link, which is told together with where it leads; as a pipe it is no file. An archive can be read through it.
#[test] fn the_standard_input_as_a_path() {
    let t = Dir::new("stdin"); t.put("f", "f\n"); t.ok(&["pack", "f", "-o", "a.glass"]); let sh = |line: &str| { let o = t.here(&mut sys::sh(line)); (o.status.code(), text(&o.stdout), text(&o.stderr)) };
    let (c, _, e) = sh("\"$G\" pack /dev/stdin -o x.glass < f"); assert!(c == Some(2) && e.contains("error[link]") && e.contains(&format!("glass pack {}", t.at("f").display())), "{e}"); let (c, _, e) = sh("cat f | \"$G\" pack /dev/stdin -o x.glass"); assert!(c == Some(2) && e.contains("error[not-a-file]") && e.contains("glass pack - --name"), "{e}"); assert!(!t.at("x.glass").exists());
    assert_eq!(sh("\"$G\" ls /dev/stdin < a.glass"), (Some(0), "f\n".into(), String::new())); let (c, _, e) = sh("cat a.glass | \"$G\" ls /dev/stdin"); assert!(c == Some(2) && e.contains("error[not-glass]"), "{e}");
}
/// 8. The codes that a shell sees.
#[test] fn ends_as_a_shell_expects() {
    let t = Dir::new("ends"); t.put("big", noise(1, 9 << 20)); t.ok(&["pack", "big"]); let first = &noise(1, 100)[..17];
    for a in ["cat big.glass", "grep '' big.glass", "head big.glass -n 500000", "query big.glass --parse '{x}'"] { let o = t.here(&mut sys::bash(&format!("\"$G\" {a} | head -1; echo ${{PIPESTATUS[0]}}"))); assert!(text(&o.stdout).ends_with("\n141\n") && o.stderr.is_empty(), "{a} {} {}", text(&o.stdout), text(&o.stderr)) } assert_eq!(t.here(&mut sys::bash("\"$G\" cat big.glass | head -1")).stdout, first.as_bytes());
    let how = t.slowly(); let names = t.names(); // ended by the signal itself: 130 in every shell
    let mut c = t.cmd(&[&["pack", "d"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(1500)); sys::interrupt(&c); assert_eq!(c.wait().unwrap().signal(), Some(libc::SIGINT)); assert_eq!(t.names(), names);
}
/// 8. With a closed output the work is done, and the code is 0.
#[test] fn a_closed_output_is_no_error() {
    let t = Dir::new("closed"); t.put("f", "f\n"); let code = |line: &str| t.here(&mut sys::sh(line)).status.code(); assert_eq!(code("\"$G\" pack f -o f.glass >&-"), Some(0)); assert_eq!(t.ok(&["cat", "f.glass"]), "f\n"); assert_eq!(code("\"$G\" cat f.glass >&-"), Some(0)); assert_eq!(code("\"$G\" pack nope 2>&-"), Some(2));
}
/// 9. Files, folders and links, from long before 1970 to long after; also a file that a disk of today cannot date is not lost.
#[test] fn times_to_the_nanosecond() {
    let t = Dir::new("times"); for (i, (s, n)) in [(0, 0), (0, 1), (-1, 999_999_999), (-1, 1), (-2_000_000_000, 123_456_789), (1 << 31, 7), (1 << 33, 999_999_999), (1_700_000_000, 100)].into_iter().enumerate() {
        t.put(&format!("d/{i}/f"), "f"); symlink("f", t.at(&format!("d/{i}/l"))).unwrap(); for p in ["f", "l", ""] { sys::time(t.at(&format!("d/{i}")).join(p), s, n) }
    }
    t.ok(&["pack", "d"]); t.ok(&["unpack", "d.glass", "-o", "o"]); same(&t.at("d"), &t.at("o")); let o = t.run(&["verify", "d.glass", "d"]); assert!(o.status.success() && o.stderr.is_empty(), "{}", text(&o.stderr));
}
/// 10. A process that may not have more than 1.5 GB of addresses.
#[test] fn with_little_memory() {
    let t = Dir::new("memory"); t.put("d/a.log", noise(1, 20 << 20)); t.put("d/b.log", noise(2, 5 << 20)); t.put("d/c.log", noise(1, 20 << 20)); let sh = |a: &str| { let o = t.here(&mut sys::sh(&format!("ulimit -v 1500000; exec \"$G\" {a}"))); assert!(o.status.success(), "{a}: {}", text(&o.stderr)); o.stdout };
    for m in ["", "--memory 300M", "--memory 1G -j 64"] { sh(&format!("pack d -o x.glass --force {m}")); sh(&format!("verify x.glass {m}")); let _ = fs::remove_dir_all(t.at("o")); sh(&format!("unpack x.glass -o o {m}")); same(&t.at("d"), &t.at("o")); assert!(sh(&format!("cat x.glass a.log {m}")) == fs::read(t.at("d/a.log")).unwrap()) }
}

// ---- From the hostile review of the port to macOS and Windows

/// A sector that the disk cannot read (EIO) in the data costs only the files in it, and one in the list of files costs nothing: `os::bad_spot` tells it from other errors. No test noticed when it did not.
#[test] fn review_a_spot_that_cannot_be_read() {
    let t = Dir::new("spot"); t.put("shim.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <errno.h>\n#include <stdlib.h>\n#include <sys/stat.h>\n#include <unistd.h>\nssize_t pread64(int f, void *b, size_t n, off64_t o) { static ssize_t (*r)(int, void *, size_t, off64_t); if (!r) r = dlsym(RTLD_NEXT, \"pread64\"); struct stat s; long long at = atoll(getenv(\"BAD\")); if (!fstat(f, &s) && s.st_size == atoll(getenv(\"SIZE\")) && o < at + 4096 && at < o + (off64_t)n) { if (o >= at) { errno = EIO; return -1; } n = at - o; } return r(f, b, n, o); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "shim.so", "shim.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); let mut x = 7u64; for (n, len) in [("a.bin", 20 << 20), ("b.bin", 20 << 20)] { let v: Vec<u8> = (0..len).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 24) as u8 }).collect(); t.put(&format!("d/{n}"), v) } t.put("d/c.log", "one\ntwo\n"); t.ok(&["pack", "d"]); let size = fs::metadata(t.at("d.glass")).unwrap().len(); let ls = t.ok(&["ls", "d.glass", "-l"]);
    let with = |bad: u64, a: &[&str]| t.cmd(a).env("LD_PRELOAD", t.at("shim.so")).env("SIZE", size.to_string()).env("BAD", (bad / 4096 * 4096).to_string()).output().unwrap();
    for bad in [size - 1, size - 4097] { let o = with(bad, &["ls", "d.glass", "-l"]); assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), ls.clone()), "{bad}: {}", text(&o.stderr)); }
    let o = with(5 << 20, &["verify", "d.glass"]); let e = text(&o.stderr); assert!(o.status.code() == Some(2) && e.contains("error[damaged]"), "{e}"); let o = with(5 << 20, &["unpack", "d.glass", "-o", "o"]); let e = text(&o.stderr); assert!(o.status.code() == Some(1) && e.contains("error[damaged]"), "{e}"); assert_eq!(sys::files(&t.at("o")).len(), 2);
}
/// Nobody can add to an archive in the moment before another one takes its place: `add` says busy, or what it added is there. The rename is made slow here. No test noticed when the lock was given up before it.
#[test] fn review_nobody_adds_while_an_archive_is_replaced() {
    let t = Dir::new("slow"); t.put("shim.c", "#define _GNU_SOURCE\n#include <dlfcn.h>\n#include <string.h>\n#include <unistd.h>\nint rename(const char *a, const char *b) { static int (*r)(const char *, const char *); if (!r) r = dlsym(RTLD_NEXT, \"rename\"); const char *e = strrchr(b, '.'); if (e && !strcmp(e, \".glass\")) usleep(1500000); return r(a, b); }\n");
    assert!(Command::new("cc").args(["-w", "-shared", "-fPIC", "-o", "shim.so", "shim.c", "-ldl"]).current_dir(&t.0).status().unwrap().success()); for i in 0..3 { t.put(&format!("d/{i}"), noise(i, 50_000)) } t.put("new", "new\n");
    for a in [&["compact", "d.glass"][..], &["pack", "d", "--force"]] { t.ok(&["pack", "d", "--force"]); t.ok(&["rm", "d.glass", "2"]); let mut c = t.cmd(a).env("LD_PRELOAD", t.at("shim.so")).stdout(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(700)); assert!(c.try_wait().unwrap().is_none(), "too quick for this test"); let o = t.run(&["add", "d.glass", "new"]); let e = text(&o.stderr); assert!(c.wait().unwrap().success());
        if o.status.success() { assert!(t.ok(&["ls", "d.glass"]).contains("new\n"), "{a:?}: add said that all went well, and the file is not there") } else { assert!(e.contains("error[busy]"), "{e}") } t.ok(&["verify", "d.glass"]); }
}
/// Paths so long that they have just room in the working folder: 0.1.0 unpacked them, so they are not left out. Those with a byte more are.
#[test] fn review_paths_with_just_enough_room() {
    let t = Dir::new("room"); let mut bad = vec![]; let most = libc::PATH_MAX as usize - 1 - "o.glass-partial/files/".len();
    for n in [most - 6, most - 5, most - 3, most, most + 1] { let mut name = String::new(); while n - name.len() > 251 { name += &"p".repeat(200); name.push('/') } name += &"f".repeat(n - name.len()); t.put("x.glass", forge::made(&[(name.as_bytes(), 0o644, (1_700_000_000, 0), forge::What::File(b"deep\n")), (b"z", 0o644, (1_700_000_000, 0), forge::What::File(b"z\n"))]));
        let o = t.run(&["unpack", "x.glass", "-o", "o"]); let there = !text(&o.stderr).contains("not unpacked"); if there != (n <= most) || o.status.code() != Some(!there as i32) { bad.push(format!("{n} bytes: ={:?}, {}", o.status.code(), if there { "unpacked" } else { "left out" })) } clean(&t.at("o")); } assert!(bad.is_empty(), "{most} have room: {bad:?}");
}
