//! Linux only. What each function promises stands in `mod.rs`.
pub use super::unix::*;
use std::{ffi::{c_void, CStr, CString, OsStr}, fs::{self, File, Metadata, OpenOptions}, io, os::{fd::AsRawFd, unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}}}, path::{Path, PathBuf}, sync::{Once, atomic::{AtomicI32, Ordering::Relaxed}}, time::Duration};

/// A program that starts another one leaves it a copy of all its open files until that one begins, some moments later. So who seems to write is asked for again, up to 63 ms, and about a second in all.
pub fn written_to(p: &Path) -> Option<bool> { written_by(&open_itself(p).ok()?) }
pub fn written_by(f: &File) -> Option<bool> {
    static PATIENCE: AtomicI32 = AtomicI32::new(16); let mut r = written(f); if r != Some(true) || PATIENCE.load(Relaxed) <= 0 { return r }
    for k in 0..6 { std::thread::sleep(Duration::from_millis(1 << k)); r = written(f); if r != Some(true) { return r } } PATIENCE.fetch_sub(1, Relaxed); r
}
/// The system gives a lease for reading only if nobody has the file open to write, or mapped to write, which counts as long as the map is there. It gives one only to the owner of the file and to root, and not on every disk.
/// Who opens the file to write while we have it waits until we give it back, which is at once; the system tells us of him with a signal, SIGIO, which would end us: so it is ignored from the first question on, unless somebody has a use for it. (Another signal could be chosen for each file, which costs one more call for each.)
fn written(f: &File) -> Option<bool> {
    static ONCE: Once = Once::new(); ONCE.call_once(|| unsafe { let mut now: libc::sigaction = std::mem::zeroed(); if libc::sigaction(libc::SIGIO, std::ptr::null(), &mut now) == 0 && now.sa_sigaction == libc::SIG_DFL { libc::signal(libc::SIGIO, libc::SIG_IGN); } });
    let fd = f.as_raw_fd(); unsafe {
        if libc::fcntl(fd, libc::F_SETLEASE, libc::F_RDLCK) == 0 { libc::fcntl(fd, libc::F_SETLEASE, libc::F_UNLCK); return Some(false) }
    }
    (io::Error::last_os_error().raw_os_error() == Some(libc::EAGAIN)).then_some(true)
}
/// Only what is too long.
pub fn refused<'a>(dest: &Path, names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> { let near = near(dest); names.filter_map(|(i, n, _)| Some((i, too_long(dest, near, n)?))).collect() }

#[inline] pub fn nameless(dir: &Path) -> io::Result<File> { OpenOptions::new().read(true).write(true).mode(0o600).custom_flags(libc::O_TMPFILE).open(dir) }
/// It gets it through /proc, which may be missing.
#[inline] pub fn can_give_name() -> bool { Path::new("/proc/self/fd").exists() }
pub fn give_name(f: &File, to: &Path) -> io::Result<()> {
    let from = CString::new(format!("/proc/self/fd/{}", f.as_raw_fd())).unwrap(); let to = c(to)?;
    done(unsafe { libc::linkat(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::AT_SYMLINK_FOLLOW) })
}
/// Not every file system has nameless files.
pub fn scratch(dir: &Path) -> io::Result<File> { nameless(dir).or_else(|_| unnamed(dir)) }
pub fn place(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (c(from).unwrap(), c(to).unwrap());
    if unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), 1 /* RENAME_NOREPLACE */) } == 0 { return Ok(()) }
    let e = io::Error::last_os_error(); if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) { return Err(e) }
    super::place_by_hand(from, to) // a file system that does not know that flag
}
pub fn move_away(from: &Path, to: &Path) -> io::Result<Option<String>> { fs::rename(from, to).map(|_| None) }
/// Linux cannot give a nameless file the name of another in one step. A `glass` killed between the two would leave `t` behind. So a child process does both, in a group of its own: who kills this one does not
/// reach it, and it is done after some microseconds. It inherits the lock.
pub fn take_place(f: &File, t: &Path, dest: &Path, named: bool) -> io::Result<()> {
    let errno = || io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO); let id = |m: Metadata| (m.dev(), m.ino());
    let (own, at, to) = (CString::new(format!("/proc/self/fd/{}", f.as_raw_fd()))?, CString::new(t.as_os_str().as_bytes())?, CString::new(dest.as_os_str().as_bytes())?); let (fd, me) = (f.as_raw_fd(), id(f.metadata()?));
    // nothing but system calls: a child of a program with threads may do no more
    let steps = |named: bool| unsafe {
        if !named && libc::linkat(libc::AT_FDCWD, own.as_ptr(), libc::AT_FDCWD, at.as_ptr(), libc::AT_SYMLINK_FOLLOW) != 0 { return errno() }
        if libc::rename(at.as_ptr(), to.as_ptr()) != 0 { let e = errno(); if !named { libc::unlink(at.as_ptr()); } return e } libc::fremovexattr(fd, MARK.as_ptr()); 0
    };
    let e = match unsafe { libc::fork() } {
        0 => unsafe { libc::setpgid(0, 0); libc::_exit(steps(named)) }
        -1 => steps(named), // no more processes allowed
        pid => { let mut s = 0; let r = loop { let r = unsafe { libc::waitpid(pid, &mut s, 0) }; if r >= 0 || errno() != libc::EINTR { break r } };
            if r == pid && libc::WIFEXITED(s) { libc::WEXITSTATUS(s) } else if fs::metadata(dest).is_ok_and(|m| id(m) == me) { 0 } else { steps(named || fs::symlink_metadata(t).is_ok_and(|m| id(m) == me)) } } // it was killed, or nobody can tell how it ended
    };
    if e == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(e)) }
}
#[inline] pub fn unfinished(_: Option<&Path>) {}

/// The system drops its copy, however many have the file open.
pub fn from_disk(f: &File) -> io::Result<Option<File>> { if unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) } == 0 { f.try_clone().map(Some) } else { Ok(None) } }

fn times((s, nanos): (i64, u32)) -> [libc::timespec; 2] { let t = libc::timespec { tv_sec: s, tv_nsec: nanos.min(999_999_999) as _ }; [t, t] }
#[inline] pub fn set_time(f: &File, t: (i64, u32)) -> io::Result<()> { done(unsafe { libc::futimens(f.as_raw_fd(), times(t).as_ptr()) }) }
pub fn make_link(target: &[u8], at: &Path, _: &Path, time: (i64, u32)) -> io::Result<Option<String>> {
    std::os::unix::fs::symlink(OsStr::from_bytes(target), at)?; let (p, t) = (c(at)?, times(time)); unsafe { libc::utimensat(libc::AT_FDCWD, p.as_ptr(), t.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) }; Ok(None)
}

pub fn born(dir: &Path) -> Option<Owner> { born_by(dir, nameless) }
pub fn special(p: &Path, m: &Metadata) -> Option<String> {
    if m.mode() & 0o7000 != 0 { return Some("it has special permission bits (setuid, setgid or sticky), which unpack does not set".into()) }
    let c = c(p).ok()?; let mut b = vec![0u8; 64 << 10]; // the most the system allows
    let n = unsafe { libc::llistxattr(c.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
    if n < 0 { let e = io::Error::last_os_error(); return if e.raw_os_error() == Some(libc::ENOTSUP) { None } else { Some(format!("its extended attributes cannot be read: {e}")) } }
    // these the system itself puts on every file
    let own = |x: &&[u8]| !x.is_empty() && *x != b"security.selinux" && !x.starts_with(b"system.nfs4");
    let names: Vec<&[u8]> = b[..n as usize].split(|&c| c == 0).filter(own).collect(); if names.is_empty() { return None }
    Some(if names.iter().all(|x| x.starts_with(b"system.posix_acl")) { "it has an access list (ACL), which the archive cannot keep".into() } else { "it has extended attributes, which the archive cannot keep".into() })
}
pub fn like(f: &File, old: &File) -> io::Result<Vec<String>> { like_by(f, old, copy_attributes) }
/// Extended attributes, an access list among them. False: not all of them.
fn copy_attributes(from: &File, to: &File) -> bool {
    let (a, b) = (from.as_raw_fd(), to.as_raw_fd()); let mut names = vec![0u8; 64 << 10]; let mut value = names.clone(); // the most the system allows
    let n = unsafe { libc::flistxattr(a, names.as_mut_ptr().cast(), names.len()) }; if n < 0 { return io::Error::last_os_error().raw_os_error() == Some(libc::ENOTSUP) }
    names[..n as usize].split_inclusive(|&c| c == 0).filter(|x| x.starts_with(b"user.") && *x != MARK.to_bytes_with_nul() || x.starts_with(b"system.posix_acl")).fold(true, |ok, x| unsafe {
        let v = libc::fgetxattr(a, x.as_ptr().cast(), value.as_mut_ptr().cast(), value.len()); ok & (v >= 0 && libc::fsetxattr(b, x.as_ptr().cast(), value.as_ptr().cast(), v as usize, 0) == 0)
    })
}
const MARK: &CStr = c"user.glass.compact";
pub fn mark(f: &File, v: &[u8]) { unsafe { libc::fsetxattr(f.as_raw_fd(), MARK.as_ptr(), v.as_ptr().cast(), v.len(), 0) }; }
pub fn marked(f: &File) -> Option<Vec<u8>> { let mut b = vec![0u8; 1024]; let n = unsafe { libc::fgetxattr(f.as_raw_fd(), MARK.as_ptr(), b.as_mut_ptr().cast(), b.len()) }; if n <= 0 { return None } b.truncate(n as usize); Some(b) }

/// Before Rust begins, which opens /dev/null in the place of a standard input that is closed: then nothing shows that it was. Only a program can do that, not a library: `main.rs` has it.
#[macro_export] macro_rules! at_start { () => { #[used] #[unsafe(link_section = ".init_array")] static EARLY: extern "C" fn() = $crate::os::look; } }
pub fn stdin_file() -> Option<Metadata> { fs::metadata("/dev/stdin").ok().filter(|m| m.is_file()) }
pub fn stdout_file() -> Option<PathBuf> { use std::os::fd::AsFd; io::stdout().as_fd().try_clone_to_owned().ok().and_then(|f| File::from(f).metadata().ok()).filter(|m| m.is_file()).and_then(|_| fs::read_link("/proc/self/fd/1").ok()) }
pub fn pipe_errors_here() { unsafe { let mut set: libc::sigset_t = std::mem::zeroed(); libc::sigemptyset(&mut set); libc::sigaddset(&mut set, libc::SIGPIPE); libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()); } }

pub fn begin() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL); // `glass cat ... | head` ends quietly
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 << 10); // big buffers go back to the system when freed, so --memory holds
        libc::mallopt(libc::M_ARENA_MAX, 4);
    }
}
pub fn give_back_from(bytes: usize) { unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, bytes as _) }; }
pub fn memory() -> Option<usize> { fs::read_to_string("/proc/meminfo").ok().and_then(|s| s.lines().find(|l| l.starts_with("MemTotal"))?.split_whitespace().nth(1)?.parse::<usize>().ok()).map(|kb| kb * 1024) }
pub fn peak() -> String { fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with("VmHWM")).map(|l| l[6..].trim().to_string())).unwrap_or_default() }

#[inline] pub unsafe fn large_pages(p: *mut u8, n: usize) { libc::madvise(p as *mut c_void, n, libc::MADV_HUGEPAGE); }
#[inline] pub unsafe fn small_pages(p: *mut u8, n: usize) { libc::madvise(p as *mut c_void, n, libc::MADV_NOHUGEPAGE); }
