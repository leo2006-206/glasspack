//! What Linux and macOS share. What each function promises stands in `mod.rs`.
use super::{Id, Lock, Stamp}; use crate::partial;
use std::{borrow::Cow, collections::HashMap, ffi::{c_void, CString, OsStr, OsString}, fs::{self, DirBuilder, DirEntry, File, Metadata, OpenOptions, Permissions}, io::{self, ErrorKind}, mem::ManuallyDrop, path::{Path, PathBuf}, process::ExitCode, ptr,
    os::{fd::{AsRawFd, FromRawFd}, unix::{ffi::{OsStrExt, OsStringExt}, fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt}}}};
pub use std::os::unix::fs::FileExt as At;

pub(super) fn done(r: libc::c_int) -> io::Result<()> { if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) } }
pub(super) fn c(p: &Path) -> io::Result<CString> { Ok(CString::new(p.as_os_str().as_bytes())?) }

// names
#[inline] pub fn name_of(p: &Path) -> Cow<'_, [u8]> { Cow::Borrowed(p.as_os_str().as_bytes()) }
#[inline] pub fn path_of(name: &[u8]) -> Result<Cow<'_, Path>, String> { Ok(Cow::Borrowed(Path::new(OsStr::from_bytes(name)))) }
#[inline] pub fn word(b: &[u8]) -> &OsStr { OsStr::from_bytes(b) }
#[inline] pub fn short(name: &OsStr) -> &OsStr { OsStr::from_bytes(&name.as_bytes()[..name.len().min(200)]) }
pub fn quote(s: &str) -> String { if s.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-+,:@%=".contains(&c)) && !s.is_empty() && !s.starts_with('-') { s.into() } else { format!("'{}'", s.replace('\'', "'\\''")) } }
#[inline] pub fn between(c: u8) -> bool { c == b'/' }
pub fn stands_for(p: &Path) -> Option<Vec<PathBuf>> { Some(vec![p.into()]) }
pub fn typed_here(help: &str) -> Cow<'_, str> { help.into() }
pub fn in_order() -> bool { false }
#[inline] pub fn arguments() -> Vec<OsString> { std::env::args_os().collect() }
#[inline] pub fn there(p: &Path) -> io::Result<Metadata> { fs::symlink_metadata(p) }
#[inline] pub fn real(p: &Path) -> io::Result<PathBuf> { p.canonicalize() }
#[inline] pub fn with_slashes(_: &OsStr) -> Option<OsString> { None }
pub fn all_in(p: &str) -> String { format!("{p}/.") }
pub fn to_make_dir(p: &str) -> String { format!("mkdir -p {p}") }
pub fn to_touch(p: &str) -> String { format!("touch {p}") }
pub fn to_rename(from: &str, to: &str, then: &str) -> String { format!("mv {from} {to} && {then}") }

#[inline] pub fn rules(dir: &Path) -> io::Result<(u64, bool)> { Ok((fs::metadata(dir)?.dev(), false)) }
/// The folder that is there on the way to `dest`, or `dest` itself.
pub(super) fn near(dest: &Path) -> &Path { dest.ancestors().map(|p| if p.as_os_str().is_empty() { Path::new(".") } else { p }).find(|p| p.is_dir()).unwrap_or(Path::new(".")) }
/// Is this path longer than the system takes? It says so before it looks whether anything is there. macOS counts what a link on the way leads to as well (`/tmp` is `/private/tmp`), so it is asked, not reckoned.
fn far(p: &Path) -> bool { p.as_os_str().len() > MOST / 2 && fs::symlink_metadata(p).is_err_and(|e| e.raw_os_error() == Some(libc::ENAMETOOLONG)) }
const MOST: usize = libc::PATH_MAX as usize - 1;
/// Why a name of an archive is too long to be unpacked into `dest`, by way of the working folder that `unpack` takes first; if it has to take another, it looks again. How long a part of it may be differs between disks (255 bytes, 255 letters, 143 bytes if names are encrypted), so the disk is asked: it says so also when there is no such file.
pub(super) fn too_long(dest: &Path, near: &Path, name: &[u8]) -> Option<String> {
    if name.len() > 143 && name.split(|&c| c == b'/').any(|p| p.len() > 143 && fs::symlink_metadata(near.join(word(p))).is_err_and(|e| e.raw_os_error() == Some(libc::ENAMETOOLONG))) { return Some(TOO_LONG.into()) }
    if dest.as_os_str().len() + name.len() < MOST / 2 { return None } far(&partial::first(dest, dest.is_dir()).join(word(name))).then(no_room_for)
}
pub fn no_room(p: &Path) -> Option<String> { far(p).then(no_room_for) }
fn no_room_for() -> String { format!("with the folder that it goes into it is longer than the {MOST} bytes that a path can have here") }
pub(super) const TOO_LONG: &str = "a name in it is longer than this disk allows";

// new files
fn new() -> OpenOptions { let mut o = OpenOptions::new(); o.read(true).write(true).mode(0o600); o }
#[inline] pub fn new_file(p: &Path) -> io::Result<File> { new().create_new(true).open(p) }
#[inline] pub fn new_dir(p: &Path) -> io::Result<()> { DirBuilder::new().mode(0o700).create(p) }
/// A file that loses its name at once.
pub(super) fn unnamed(dir: &Path) -> io::Result<File> {
    let mut n = 0; loop { let t = dir.join(format!(".glass-stdin-{}-{n}", std::process::id())); match new_file(&t) { Ok(f) => { fs::remove_file(&t)?; return Ok(f) } Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1, Err(e) => return Err(e) } }
}
pub fn replace(from: &Path, to: &Path) -> io::Result<()> { fs::rename(from, to) }
pub fn let_go(_: &mut Option<File>, _: &Path) -> io::Result<()> { Ok(()) }
pub fn sync_dir(dir: &Path) { if let Ok(d) = File::open(dir) { let _ = d.sync_all(); } }

// files that are there
#[inline] pub fn open_itself(p: &Path) -> io::Result<File> { OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p) }
/// Another program that has a lease on the file (Samba) is asked for it, and then it takes a moment.
#[inline] pub fn open_at_once(p: &Path) -> io::Result<File> { match OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(p) { Err(e) if e.kind() == ErrorKind::WouldBlock => File::open(p), r => r } }
pub fn what(m: &Metadata) -> &'static str { let t = m.file_type(); if t.is_fifo() { "a pipe" } else if t.is_socket() { "a socket" } else { "a device" } }
#[inline] pub fn open_to_write(p: &Path) -> io::Result<File> { OpenOptions::new().write(true).custom_flags(libc::O_NOFOLLOW).open(p) }
#[inline] pub fn open_dir(p: &Path) -> io::Result<File> { File::open(p) }
pub fn bad_spot(e: &io::Error) -> bool { e.raw_os_error() == Some(libc::EIO) }
#[inline] fn of(m: &Metadata) -> Id { (m.dev(), m.ino()) }
#[inline] pub fn id(f: &File) -> io::Result<Id> { Ok(of(&f.metadata()?)) }
#[inline] pub fn id_at(p: &Path) -> io::Result<Id> { Ok(of(&fs::metadata(p)?)) }
#[inline] pub fn one_name(m: &Metadata) -> bool { m.is_dir() || m.len() > 0 && m.nlink() == 1 }
#[inline] pub fn id_of(m: &Metadata, _: impl FnOnce() -> PathBuf) -> io::Result<Id> { Ok(of(m)) }
#[inline] pub fn is(m: &Metadata, _: impl FnOnce() -> PathBuf, id: Id) -> bool { of(m) == id }
#[inline] pub fn disk_of(m: &Metadata, _: &Path) -> io::Result<u64> { Ok(m.dev()) }
#[inline] pub fn stamp(_: &File, m: &Metadata) -> io::Result<Stamp> { Ok(Stamp { id: of(m), size: m.len(), mtime: (m.mtime(), m.mtime_nsec()), ctime: (m.ctime(), m.ctime_nsec()), links: m.nlink() }) }
pub fn remove_link(p: &Path) -> io::Result<()> { super::remove_file(p) }
pub fn delete_name(p: &Path) -> io::Result<Option<Stamp>> { let f = open_itself(p).ok(); super::remove_file(p)?; Ok(f.and_then(|f| stamp(&f, &f.metadata().ok()?).ok())) }
#[inline] pub fn stamp_at(_: &Path, m: &Metadata) -> io::Result<Stamp> { Ok(Stamp { id: of(m), size: m.len(), mtime: (m.mtime(), m.mtime_nsec()), ctime: (m.ctime(), m.ctime_nsec()), links: m.nlink() }) }
#[inline] pub fn metadata(e: &DirEntry) -> io::Result<Metadata> { e.metadata() }
#[inline] pub fn regular(f: &File) -> io::Result<Option<Metadata>> { let m = f.metadata()?; Ok(m.is_file().then_some(m)) }
#[inline] pub fn same_time(a: (i64, u32), b: (i64, u32)) -> bool { a == b }
#[inline] pub fn same_mode(a: u32, b: u32, _: bool) -> bool { a == b }
#[inline] pub fn mtime(m: &Metadata) -> (i64, u32) { (m.mtime(), m.mtime_nsec() as u32) }
#[inline] pub fn mode(m: &Metadata) -> u32 { m.mode() }
#[inline] pub fn set_mode(f: &File, mode: u32) -> io::Result<()> { f.set_permissions(Permissions::from_mode(mode)) }
#[inline] pub fn set_mode_at(p: &Path, mode: u32) -> io::Result<()> { fs::set_permissions(p, Permissions::from_mode(mode)) }
pub fn usual_mode() -> u32 { 0o777 & !unsafe { let u = libc::umask(0o22); libc::umask(u); u as u32 } }
#[inline] pub fn read_link(p: &Path) -> io::Result<Vec<u8>> { Ok(fs::read_link(p)?.into_os_string().into_vec()) }
#[inline] pub fn leads_to(p: &Path, target: &[u8]) -> bool { read_link(p).is_ok_and(|t| t == target) }

/// Owner and group. The archive holds neither: what `unpack` makes belongs to whoever runs it, and in some folders to the group of the folder.
pub type Owner = (u32, u32);
/// `true`: of a group.
pub type OwnerNames = HashMap<(bool, u32), String>;
#[inline] pub fn mine(m: &Metadata) -> bool { m.uid() == unsafe { libc::geteuid() } }
#[inline] pub fn same_owner(a: &Metadata, b: &Metadata) -> bool { a.uid() == b.uid() }
/// Tried, not computed: setgid folders, mount options and network disks each have their own rule. `nameless`: what there is of it.
pub(super) fn born_by(d: &Path, nameless: impl Fn(&Path) -> io::Result<File>) -> Option<Owner> {
    let of = |f: File| f.metadata().ok().map(|m| (m.uid(), m.gid()));
    if let Ok(f) = nameless(d) { return of(f) }
    let t = d.join(format!(".glass-owner-{}", std::process::id())); if let Ok(f) = new_file(&t) { let r = of(f); let _ = fs::remove_file(&t); return r }
    let m = fs::metadata(d).ok()?; Some(unsafe { (libc::geteuid(), if m.mode() & 0o2000 != 0 { m.gid() } else { libc::getegid() }) })
}
pub fn foreign(m: &Metadata, back: Option<Owner>, names: &mut OwnerNames) -> Option<String> {
    let back = back?; if (m.uid(), m.gid()) == back { return None }
    let mut name = |group: bool, id: u32| names.entry((group, id)).or_insert_with(|| unsafe {
        let p = if group { let g = libc::getgrgid(id); if g.is_null() { ptr::null() } else { (*g).gr_name } } else { let u = libc::getpwuid(id); if u.is_null() { ptr::null() } else { (*u).pw_name } };
        if p.is_null() { id.to_string() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
    }).clone();
    let mut v = vec![]; for (group, what, is, new) in [(false, "owner", m.uid(), back.0), (true, "group", m.gid(), back.1)] { if is != new { v.push(format!("its {what} is {}, and unpack would make that {}", name(group, is), name(group, new))) } } Some(v.join("; "))
}
pub fn special_link(_: &Path) -> Option<String> { None }
pub fn limit(f: &File, from: &[Metadata]) {
    if let Ok(m) = f.metadata() {
        let one = |x: &Metadata| { let (may, others) = (x.mode() & 0o066, x.mode() & 0o006); if m.gid() != x.gid() { may & (others << 3 | others) } else { may } }; // another group than the folder's
        let may = from.iter().fold(0o066, |a, x| a & one(x));
        let _ = set_mode(f, 0o600 | usual_mode() & may); // some file systems have no permissions
    }
}
/// `copy`: copies the attributes, an access list among them; false: not all of them.
pub(super) fn like_by(f: &File, old: &File, copy: impl Fn(&File, &File) -> bool) -> io::Result<Vec<String>> {
    let m = old.metadata()?; let mut said = vec![];
    if (m.uid(), m.gid()) != f.metadata().map(|n| (n.uid(), n.gid()))? { let (u, g) = (Some(m.uid()), Some(m.gid())); let fd = |u, g| std::os::unix::fs::fchown(f, u, g); if fd(u, g).is_err() { let _ = fd(None, g); } }
    let n = f.metadata()?; let mut mode = m.mode() & 0o7777;
    if n.uid() != m.uid() { said.push("the archive belongs to you now: only root can keep another owner".into()) }
    if n.gid() != m.gid() { mode &= !0o070 | (mode & 0o007) << 3; said.push("the archive has another group now, since you are not in the one it had; that group may do no more than everybody".into()) }
    if n.gid() == m.gid() && !copy(old, f) { said.push("the archive had attributes or an access list that could not be kept".into()) }
    if m.nlink() > 1 { said.push("the archive has other names (hard links); under those it stays as it was".into()) }
    set_mode(f, mode)?; Ok(said)
}

// locks
#[inline] pub fn lock(f: &File, how: Lock) -> io::Result<()> { done(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_NB | match how { Lock::Shared => libc::LOCK_SH, Lock::Alone => libc::LOCK_EX }) }) }
#[inline] pub fn unlock(f: &File) { unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_UN) }; }
pub fn hold_dir(p: &Path) -> io::Result<File> { let f = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY).open(p)?; lock(&f, Lock::Alone)?; Ok(f) }
pub fn hold_new_dir(p: &Path) -> io::Result<File> { let f = File::open(p)?; let _ = lock(&f, Lock::Alone); Ok(f) }

// standard input and output
static CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// See `at_start!`.
pub extern "C" fn look() { if unsafe { libc::fcntl(0, libc::F_GETFD) } == -1 { CLOSED.store(true, std::sync::atomic::Ordering::Relaxed) } }
pub fn stdin_closed() -> Option<io::Error> { CLOSED.load(std::sync::atomic::Ordering::Relaxed).then(|| io::Error::from_raw_os_error(libc::EBADF)) }
pub fn stdin() -> ManuallyDrop<File> { ManuallyDrop::new(unsafe { File::from_raw_fd(0) }) }
pub fn stdout_is_pipe() -> bool { let mut s: libc::stat = unsafe { std::mem::zeroed() }; unsafe { libc::fstat(1, &mut s) == 0 && matches!(s.st_mode & libc::S_IFMT, libc::S_IFIFO | libc::S_IFSOCK) } }
pub fn columns(fd: i32) -> Option<usize> { let mut w: libc::winsize = unsafe { std::mem::zeroed() }; (unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut w) } == 0 && w.ws_col > 0).then_some(w.ws_col as usize) }
pub fn colours() -> bool { std::env::var_os("TERM").is_some_and(|t| t != "dumb") }
pub fn nobody_reads() {}
#[inline] pub fn for_terminal(b: &[u8]) -> Cow<'_, [u8]> { b.into() }

// the program
#[inline] pub fn run(f: fn() -> ExitCode) -> ExitCode { f() }
pub fn config_dir() -> Option<PathBuf> { std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"))) }

// memory
#[inline] pub unsafe fn map(n: usize, align: usize) -> *mut u8 {
    // map a little more to find an aligned stretch, and give the ends back
    let Some(more) = n.checked_add(align) else { return ptr::null_mut() };
    let p = libc::mmap(ptr::null_mut(), more, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0);
    if p == libc::MAP_FAILED { return ptr::null_mut() }
    let start = (p as usize).div_ceil(align) * align; let head = start - p as usize;
    if head > 0 { libc::munmap(p, head); }
    if align - head > 0 { libc::munmap((start + n) as *mut c_void, align - head); }
    start as *mut u8
}
#[inline] pub unsafe fn unmap(p: *mut u8, n: usize) { libc::munmap(p as *mut c_void, n); }
