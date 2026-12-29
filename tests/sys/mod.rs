//! What tests need of the system, so that each test stands here once for all systems. On Linux every helper does what the tests did by themselves before; the other systems do the nearest that they have.
//! A test that cannot run on a system has a `cfg` with the reason beside it. Where only a part of a test needs something, that part stands behind `cfg!(unix)` or `rights()`.
//! Nothing here may use the program or its library for what a test checks; only on Windows a few (`ino`, `lock`) ask `glasspack::os`, for only the program knows where its lock is and which number it writes down.
#![allow(dead_code, unused_imports, unused_variables)]
use std::{ffi::OsStr, fs::{self, File, Metadata}, io, path::{Path, PathBuf}, process::{Child, Output, Stdio}, time::{Duration, SystemTime, UNIX_EPOCH}};
mod command;
pub use command::Command;
#[cfg(unix)] use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
#[cfg(unix)] pub use std::os::unix::fs::MetadataExt as Meta;
#[cfg(unix)] fn c(p: &Path) -> std::ffi::CString { std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap() }

/// What a message says of a file that is not there.
pub const NO_FILE: &str = if cfg!(windows) { "cannot find the file" } else { "No such file" };

// ---- Links

#[cfg(unix)] pub fn symlink(to: impl AsRef<Path>, at: impl AsRef<Path>) -> io::Result<()> { std::os::unix::fs::symlink(to, at) }
/// A link to a folder is another thing here than one to a file: what is there decides. Needs the developer mode or an administrator, as the machines of GitHub have.
#[cfg(windows)] pub fn symlink(to: impl AsRef<Path>, at: impl AsRef<Path>) -> io::Result<()> {
    let to = PathBuf::from(to.as_ref().to_str().unwrap().replace('/', "\\")); let at = at.as_ref(); if at.parent().unwrap().join(&to).is_dir() { std::os::windows::fs::symlink_dir(to, at) } else { std::os::windows::fs::symlink_file(to, at) }
}

// ---- Permissions

/// Do they stop us? Not root, and not on Windows, which has none of this kind: `only_windows.rs` has files that cannot be read for other reasons.
#[cfg(unix)] pub fn rights() -> bool { unsafe { libc::geteuid() != 0 } }
#[cfg(windows)] pub fn rights() -> bool { false }
#[cfg(unix)] pub fn chmod(p: impl AsRef<Path>, mode: u32) -> io::Result<()> { fs::set_permissions(p, fs::Permissions::from_mode(mode)) }
/// Windows: read-only if the owner may not write, for files alone.
#[cfg(windows)] pub fn chmod(p: impl AsRef<Path>, mode: u32) -> io::Result<()> { let p = p.as_ref(); let m = fs::metadata(p)?; if m.is_dir() { return Ok(()) } let mut r = m.permissions(); r.set_readonly(mode & 0o200 == 0); fs::set_permissions(p, r) }
/// The part of the std trait of this name that Windows can answer.
#[cfg(windows)] pub trait Meta { fn mode(&self) -> u32; fn mtime(&self) -> i64; fn mtime_nsec(&self) -> i64; }
#[cfg(windows)] impl Meta for Metadata {
    fn mode(&self) -> u32 { if self.is_dir() { 0o755 } else if self.permissions().readonly() { 0o444 } else { 0o644 } }
    fn mtime(&self) -> i64 { (std::os::windows::fs::MetadataExt::last_write_time(self) as i64 - 116_444_736_000_000_000).div_euclid(10_000_000) }
    fn mtime_nsec(&self) -> i64 { (std::os::windows::fs::MetadataExt::last_write_time(self) as i64 - 116_444_736_000_000_000).rem_euclid(10_000_000) * 100 }
}
/// The file was written long ago. For tests that delete hundreds of files right after they made them and are not about time: `glass` waits for those on FAT32 and exFAT (74).
#[allow(dead_code)] pub fn long_ago(p: impl AsRef<std::path::Path>) { std::fs::File::options().write(true).open(p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)).unwrap() }
/// What of these permissions is left when they have been in an archive that came from, or goes to, a disk of this system.
pub fn kept(mode: u32) -> u32 { if cfg!(windows) { if mode & 0o200 == 0 { 0o444 } else { 0o644 } } else { mode } }
/// Deletes a folder of a test, whatever permissions are in it.
#[cfg(unix)] pub fn clean(p: &Path) { let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(p).output(); let _ = fs::remove_dir_all(p); }
/// Windows: read-only files cannot be deleted, and a scanner may have one open for a moment.
#[cfg(windows)] pub fn clean(p: &Path) {
    fn open(p: &Path) { if let Ok(d) = fs::read_dir(p) { for e in d.flatten() { let m = e.metadata().unwrap(); if m.is_dir() { open(&e.path()) } else if m.permissions().readonly() { let mut r = m.permissions(); r.set_readonly(false); let _ = fs::set_permissions(e.path(), r); } } } }
    for _ in 0..40 { if fs::symlink_metadata(p).is_err() { return } open(p); if fs::remove_dir_all(p).is_ok() { return } std::thread::sleep(Duration::from_millis(50)) }
}

// ---- Which file it is, and its time

/// The number of a file, or of a link itself: another file has another one.
#[cfg(unix)] pub fn ino(p: impl AsRef<Path>) -> u64 { fs::symlink_metadata(p).unwrap().ino() }
#[cfg(windows)] pub fn ino(p: impl AsRef<Path>) -> u64 { let p = p.as_ref(); glasspack::os::id_of(&fs::symlink_metadata(p).unwrap(), || p.into()).unwrap().1 }
#[cfg(unix)] pub fn ino_of(f: &File) -> u64 { f.metadata().unwrap().ino() }
#[cfg(windows)] pub fn ino_of(f: &File) -> u64 { glasspack::os::id(f).unwrap().1 }
/// Sets the time of a file, a folder, or a link itself.
#[cfg(unix)] pub fn time(p: impl AsRef<Path>, secs: i64, nanos: i64) {
    let t = libc::timespec { tv_sec: secs, tv_nsec: nanos }; assert_eq!(unsafe { libc::utimensat(libc::AT_FDCWD, c(p.as_ref()).as_ptr(), [t, t].as_ptr(), libc::AT_SYMLINK_NOFOLLOW) }, 0, "{}", io::Error::last_os_error())
}
#[cfg(windows)] pub fn time(p: impl AsRef<Path>, secs: i64, nanos: i64) {
    use std::os::windows::fs::OpenOptionsExt; // to write its attributes; a folder too; a link itself
    let f = File::options().access_mode(0x100).custom_flags(0x0220_0000).open(p).unwrap(); let d = Duration::from_secs(secs.unsigned_abs()); f.set_modified(if secs < 0 { UNIX_EPOCH - d } else { UNIX_EPOCH + d } + Duration::from_nanos(nanos as u64)).unwrap()
}
/// The time of another file.
pub fn time_of(from: impl AsRef<Path>, p: impl AsRef<Path>) { let m = fs::metadata(from).unwrap(); time(p, m.mtime(), m.mtime_nsec()) }
/// The present time.
pub fn time_now(p: impl AsRef<Path>) { File::options().append(true).open(p).unwrap().set_modified(SystemTime::now()).unwrap() }

// ---- Folders compared

/// Everything in a folder, a line ending with NUL for each: name, kind, permissions, size, time, where a link leads.
#[cfg(target_os = "linux")] pub fn listing(p: &Path) -> Vec<u8> {
    let o = Command::new("bash").args(["-c", "find . -mindepth 1 \\( -type d -printf '%P d %m %T@\\0' -o -printf '%P %y %m %s %T@ %l\\0' \\) | sort -z"]).current_dir(p).output().unwrap(); o.stdout
}
#[cfg(not(target_os = "linux"))] pub fn listing(p: &Path) -> Vec<u8> {
    fn go(d: &Path, at: &str, v: &mut Vec<Vec<u8>>) { for e in fs::read_dir(d).unwrap() {
        let e = e.unwrap(); let n = format!("{at}{}", e.file_name().to_string_lossy()); let m = fs::symlink_metadata(e.path()).unwrap(); let t = format!("{:o} {}.{:09}", m.mode() & 0o7777, m.mtime(), m.mtime_nsec());
        if m.is_dir() { go(&e.path(), &format!("{n}/"), v) } v.push(if m.is_dir() { format!("{n} d {t}") } else if m.is_symlink() { format!("{n} l {t} {}", fs::read_link(e.path()).unwrap().display()) } else { format!("{n} f {t} {}", m.len()) }.into_bytes())
    } }
    let mut v = vec![]; go(p, "", &mut v); v.sort(); v.iter_mut().for_each(|x| x.push(0)); v.concat()
}
/// Both folders hold the same, to the last byte.
pub fn same(a: &Path, b: &Path) { assert_eq!(String::from_utf8_lossy(&listing(a)), String::from_utf8_lossy(&listing(b))); contents(a, b) }
#[cfg(unix)] fn contents(a: &Path, b: &Path) { let o = Command::new("diff").arg("-r").args(cfg!(target_os = "linux").then_some("--no-dereference")).arg(a).arg(b).output().unwrap(); assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
/// Their lists are the same already.
#[cfg(windows)] fn contents(a: &Path, b: &Path) { for e in fs::read_dir(a).unwrap() { let e = e.unwrap(); let (p, q) = (e.path(), b.join(e.file_name())); let m = fs::symlink_metadata(&p).unwrap(); if m.is_dir() { contents(&p, &q) } else if m.is_file() { assert!(fs::read(&p).unwrap() == fs::read(&q).unwrap(), "{}", p.display()) } } }
/// The names of all files in a folder, with `/`, sorted; links and folders are none.
pub fn files(p: &Path) -> Vec<String> {
    let mut v = vec![]; let mut todo = vec![(p.to_path_buf(), String::new())];
    while let Some((d, at)) = todo.pop() { for e in fs::read_dir(d).unwrap() { let e = e.unwrap(); let n = format!("{at}{}", e.file_name().to_str().unwrap()); let k = e.file_type().unwrap(); if k.is_dir() { todo.push((e.path(), n + "/")) } else if k.is_file() { v.push(n) } } } v.sort(); v
}
/// Copies a folder with all that is in it, as `cp -a`.
#[cfg(unix)] pub fn copy_all(from: &Path, to: &Path) { assert!(Command::new("cp").arg("-a").arg(from).arg(to).status().unwrap().success()) }
#[cfg(windows)] pub fn copy_all(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap(); for e in fs::read_dir(from).unwrap() { let e = e.unwrap(); let q = to.join(e.file_name()); if e.file_type().unwrap().is_dir() { copy_all(&e.path(), &q) } else { fs::copy(e.path(), &q).unwrap(); } } time_of(from, to)
}
/// `NAME:NUMBER:LINE` for each line of the files below `d` that fits, but for files called like one of `not`. Linux asks GNU grep.
#[cfg(target_os = "linux")] pub fn grep(p: &str, d: &Path, not: &[&str]) -> Vec<String> {
    let o = Command::new("grep").arg("-rnE").args(not.iter().map(|n| format!("--exclude={n}"))).args([p, "."]).current_dir(d).output().unwrap(); String::from_utf8_lossy(&o.stdout).lines().map(|l| l[2..].to_string()).collect()
}
#[cfg(not(target_os = "linux"))] pub fn grep(p: &str, d: &Path, not: &[&str]) -> Vec<String> {
    let re = regex::Regex::new(p).unwrap(); let mut v = vec![];
    for f in files(d) { if not.contains(&f.rsplit('/').next().unwrap()) { continue } let b = fs::read(d.join(&f)).unwrap(); let t = String::from_utf8_lossy(&b).into_owned(); for (i, l) in t.strip_suffix('\n').unwrap_or(&t).split('\n').enumerate() { if !b.is_empty() && re.is_match(l) { v.push(format!("{f}:{}:{l}", i + 1)) } } } v
}

// ---- Locks, as another glasspack would hold them

#[cfg(unix)] fn flock(f: &File, how: i32) { assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(f), how) }, 0) }
/// Alone, until the file is closed; waits for others.
#[cfg(unix)] pub fn lock(f: &File) { flock(f, libc::LOCK_EX) }
#[cfg(unix)] pub fn lock_shared(f: &File) { flock(f, libc::LOCK_SH) }
#[cfg(unix)] pub fn unlock(f: &File) { flock(f, libc::LOCK_UN) }
#[cfg(windows)] pub fn lock(f: &File) { while let Err(e) = glasspack::os::lock(f, glasspack::os::Lock::Alone) { assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}"); std::thread::sleep(Duration::from_millis(1)) } }
/// Windows does not turn one lock into another.
#[cfg(windows)] pub fn lock_shared(f: &File) { glasspack::os::unlock(f); glasspack::os::lock(f, glasspack::os::Lock::Shared).unwrap() }
#[cfg(windows)] pub fn unlock(f: &File) { glasspack::os::unlock(f) }

// ---- Things that are no files

/// A pipe with a name. False: this system has none in a folder.
#[cfg(unix)] pub fn fifo(p: impl AsRef<Path>) -> bool { assert_eq!(unsafe { libc::mkfifo(c(p.as_ref()).as_ptr(), 0o644) }, 0, "{}", io::Error::last_os_error()); true }
#[cfg(windows)] pub fn fifo(p: impl AsRef<Path>) -> bool { false }
/// Something beside the content of a file that no archive holds.
#[cfg(target_os = "linux")] pub fn note(p: &Path) { assert_eq!(unsafe { libc::setxattr(c(p).as_ptr(), c"user.note".as_ptr(), b"Anna".as_ptr().cast(), 4, 0) }, 0, "{}", io::Error::last_os_error()) }
#[cfg(target_os = "macos")] pub fn note(p: &Path) { assert_eq!(unsafe { libc::setxattr(c(p).as_ptr(), c"user.note".as_ptr(), b"Anna".as_ptr().cast(), 4, 0, 0) }, 0, "{}", io::Error::last_os_error()) }

/// The mark that `compact` puts on a file that is not in its place yet. False: it cannot be put here.
#[cfg(target_os = "linux")] pub fn mark(f: &File, v: &[u8]) -> bool { unsafe { libc::fsetxattr(std::os::fd::AsRawFd::as_raw_fd(f), c"user.glass.compact".as_ptr(), v.as_ptr().cast(), v.len(), 0) == 0 } }
#[cfg(target_os = "linux")] pub fn marked(f: &File) -> bool { unsafe { libc::fgetxattr(std::os::fd::AsRawFd::as_raw_fd(f), c"user.glass.compact".as_ptr(), std::ptr::null_mut(), 0) >= 0 } }
#[cfg(not(target_os = "linux"))] pub fn mark(f: &File, v: &[u8]) -> bool { glasspack::os::mark(f, v); marked(f) }
#[cfg(not(target_os = "linux"))] pub fn marked(f: &File) -> bool { glasspack::os::marked(f).is_some() }

// ---- Programs

#[cfg(unix)] pub fn sh(line: &str) -> Command { let mut c = Command::new("sh"); c.args(["-c", line]); c }
#[cfg(windows)] pub fn sh(line: &str) -> Command { bash(line) }
/// A shell that takes what the messages and pages of glasspack tell to type. Windows: the one that comes with Git, for the `bash` of the system starts another system.
pub fn bash(line: &str) -> Command { let mut c = Command::new(if cfg!(windows) { r"C:\Program Files\Git\bin\bash.exe" } else { "bash" }); c.args(["-c", line]); c }
/// Runs a line of the shell on a terminal; what is seen goes to the standard output.
#[cfg(target_os = "linux")] pub fn script(line: &str) -> Command { let mut c = Command::new("script"); c.args(["-qec", line, "/dev/null"]); c }
#[cfg(target_os = "macos")] pub fn script(line: &str) -> Command { let mut c = Command::new("script"); c.args(["-q", "/dev/null", "sh", "-c", line]); c }
/// Both ends of a new terminal: what the program gets, and what a person sees. No program that is started meanwhile keeps one open.
#[cfg(unix)] pub fn terminal(columns: u16) -> (File, File) {
    use std::os::fd::{AsRawFd, FromRawFd}; let (mut m, mut s) = (0, 0); let mut size = libc::winsize { ws_row: 24, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 }; assert_eq!(unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) }, 0);
    let r = unsafe { (File::from_raw_fd(s), File::from_raw_fd(m)) }; for f in [&r.0, &r.1] { unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) }; } r
}
/// What a person sees on such a terminal until the program ends. `s`: the end that the program has too.
#[cfg(all(unix, not(target_os = "macos")))] pub fn shown(m: &mut File, s: File, _: &mut Child) -> Vec<u8> { drop(s); let mut t = vec![]; let _ = io::Read::read_to_end(m, &mut t); t }
/// macOS throws away what nobody has read when the last one closes the other end: so that is held open here until all is read. And if its buffer is full in the middle of a line end, it sends the CR twice.
#[cfg(target_os = "macos")] pub fn shown(m: &mut File, s: File, p: &mut Child) -> Vec<u8> {
    use std::os::fd::AsRawFd; let mut t = vec![]; let mut b = [0; 65536];
    loop {
        let ended = p.try_wait().unwrap().is_some(); let ready = unsafe { let mut r: libc::fd_set = std::mem::zeroed(); libc::FD_SET(m.as_raw_fd(), &mut r); let mut wait = libc::timeval { tv_sec: 0, tv_usec: 50_000 }; libc::select(m.as_raw_fd() + 1, &mut r, std::ptr::null_mut(), std::ptr::null_mut(), &mut wait) } > 0;
        if ready { let n = io::Read::read(m, &mut b).unwrap(); t.extend_from_slice(&b[..n]) } else if ended { break }
    }
    drop(s); let mut o: Vec<u8> = vec![]; for (i, c) in t.iter().enumerate() { if !t[i..].starts_with(b"\r\r\n") { o.push(*c) } } o
}
/// The program cannot write a file longer than this: the nearest to a full disk that needs no disk.
#[cfg(unix)] pub fn no_longer_than(c: &mut Command, n: u64) {
    unsafe { c.pre_exec(move || { libc::signal(libc::SIGXFSZ, libc::SIG_IGN); let l = libc::rlimit { rlim_cur: n, rlim_max: n }; libc::setrlimit(libc::RLIMIT_FSIZE, &l); Ok(()) }) };
}
/// Ctrl-C.
#[cfg(unix)] pub fn interrupt(c: &Child) { unsafe { libc::kill(c.id() as i32, libc::SIGINT); } }
/// Stops a program where it is, and lets it go on.
#[cfg(unix)] pub fn pause(c: &Child) { unsafe { libc::kill(c.id() as i32, libc::SIGSTOP); } }
#[cfg(unix)] pub fn go_on(c: &Child) { unsafe { libc::kill(c.id() as i32, libc::SIGCONT); } }
#[cfg(windows)] #[link(name = "ntdll")] extern "system" { fn NtSuspendProcess(h: *mut std::ffi::c_void) -> i32; fn NtResumeProcess(h: *mut std::ffi::c_void) -> i32; }
#[cfg(windows)] pub fn pause(c: &Child) { assert!(unsafe { NtSuspendProcess(std::os::windows::io::AsRawHandle::as_raw_handle(c)) } >= 0) }
#[cfg(windows)] pub fn go_on(c: &Child) { assert!(unsafe { NtResumeProcess(std::os::windows::io::AsRawHandle::as_raw_handle(c)) } >= 0) }

/// A command in a message or on a page: written here for a shell of Unix, read in the words that this system is told. Windows: what works in cmd and in PowerShell alike.
#[cfg(unix)] pub fn typed(line: &str) -> String { line.into() }
#[cfg(windows)] pub fn typed(line: &str) -> String {
    if let Some(p) = line.strip_prefix("touch ") { return format!("powershell \"(Get-Item -Force -LiteralPath '{}').LastWriteTime=Get-Date\"", p.replace('/', "\\")) }
    let l = line.replace('\'', "\""); match l.strip_prefix("mv ") { Some(l) => format!("move {}", l.replace(" && ", "   and then: ")), None => l }
}
/// The name in an archive of a file at this place in a folder.
#[cfg(unix)] pub fn name(p: &Path) -> String { p.to_str().unwrap().into() }
#[cfg(windows)] pub fn name(p: &Path) -> String { p.to_str().unwrap().replace('\\', "/") }

/// A message in which paths of this system are written with `/`.
pub fn slashes(said: String) -> String { if cfg!(windows) { said.replace('\\', "/") } else { said } }
/// Runs what a message tells to type, with this program for `glass`.
#[cfg(unix)] pub fn told(line: &str, glass: &OsStr) -> Command { let mut c = sh(&line.replace("glass add", "\"$T\" add")); c.env("T", glass); c }
/// Windows: by cmd. What comes in two parts there is run one after the other.
#[cfg(windows)] pub fn told(line: &str, glass: &OsStr) -> Command {
    let mut c = Command::new("cmd"); c.raw_arg(format!("/d /s /c \"{}\"", line.replace("   and then: ", " && ").replace("glass add", &format!("\"{}\" add", glass.to_str().unwrap())))); c
}

// ---- Memory of this process

/// The most it has had since `reset_peak`, in bytes. Only Linux can begin anew: elsewhere there is no number, and only what comes out is tested.
#[cfg(target_os = "linux")] pub fn peak() -> Option<usize> { Some(fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() << 10) }
#[cfg(target_os = "linux")] pub fn reset_peak() -> Option<usize> { fs::write("/proc/self/clear_refs", "5").unwrap(); peak() }
#[cfg(not(target_os = "linux"))] pub fn peak() -> Option<usize> { None }
#[cfg(not(target_os = "linux"))] pub fn reset_peak() -> Option<usize> { None }
