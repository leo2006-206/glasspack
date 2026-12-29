//! macOS only. What each function promises stands in `mod.rs`. A function of a name that `unix.rs` has too goes before that one.
pub use super::unix::*;
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, ffi::{c_char, c_int, c_void, CStr, OsStr, OsString}, fs::{self, File, Metadata}, io::{self, ErrorKind, Read, Write}, mem::ManuallyDrop, path::{Path, PathBuf}, ptr, sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::{AcqRel, Relaxed}},
    os::{fd::{AsRawFd, FromRawFd}, macos::fs::MetadataExt as Flags, unix::{ffi::OsStrExt, fs::{DirEntryExt, MetadataExt}}}};
use xxhash_rust::xxh3::xxh3_64;

// names

/// A folder in which the disk is asked what it takes for one name. It goes at the end.
struct Trial { dir: PathBuf, last: Cell<u64>, far: bool, made: RefCell<Vec<PathBuf>> }
/// Each file goes by the name that it was made with: by the name that the folder gives, one with an accent has to take the long way of `gone` on ExFAT. To delete any file takes macOS about 40 ms there and on FAT.
impl Drop for Trial { fn drop(&mut self) { for p in self.made.get_mut() { let _ = fs::remove_file(p); } let _ = remove_dir_all(&self.dir); } }
impl Trial {
    /// On the disk of `near`; with the temporary files of the system, if they are on the same one, for these are cleared up after a kill too, or if nothing can be written to `near`: then `far` says so.
    fn new(near: &Path) -> io::Result<Trial> {
        static N: AtomicU32 = AtomicU32::new(0); let disk = |p: &Path| fs::metadata(p).map(|m| m.dev()).ok(); let t = std::env::temp_dir(); let same = disk(&t).is_some() && disk(&t) == disk(near); let mut last = ErrorKind::NotFound.into();
        for d in if same { [&*t, near] } else { [near, &*t] } { for _ in 0..1000 {
            let dir = d.join(format!(".glass-names-{}-{}", std::process::id(), N.fetch_add(1, Relaxed))); match new_dir(&dir) { Ok(()) => return Ok(Trial { dir, last: Cell::new(0), far: !same && d == t, made: RefCell::default() }), Err(e) => { let taken = e.kind() == ErrorKind::AlreadyExists; last = e; if !taken { break } } }
        } } Err(last)
    }
    /// A number that nothing has yet.
    fn number(&self) -> u64 { self.last.set(self.last.get() + 1); self.last.get() }
    /// The number of the file that has this name, or a name that is the same here. `make`: if there is none, it is made. The number is what the file holds, not its inode: FAT makes one up for an empty file.
    fn ask(&self, name: &[u8], make: bool) -> io::Result<Option<u64>> {
        let p = self.dir.join(OsStr::from_bytes(name)); if make { match new_file(&p) { Ok(mut f) => { let n = self.number(); self.made.borrow_mut().push(p); f.write_all(&n.to_le_bytes())?; return Ok(Some(n)) } Err(e) if e.kind() == ErrorKind::AlreadyExists => {} Err(e) => return Err(e) } }
        match File::open(&p) { Ok(mut f) => { let mut b = [0; 8]; f.read_exact(&mut b)?; Ok(Some(u64::from_le_bytes(b))) } Err(e) if e.kind() == ErrorKind::NotFound => Ok(None), Err(e) => Err(e) }
    }
}
#[inline] pub fn written_to(_: &Path) -> Option<bool> { None }
#[inline] pub fn written_by(_: &File) -> Option<bool> { None }
/// `..namedfork` leads to the parts of a file, and no file can have that name.
pub fn path_of(name: &[u8]) -> Result<std::borrow::Cow<'_, Path>, String> {
    if memchr::memmem::find(name, FORK).is_some() && name.split(|&c| c == b'/').any(|p| p == FORK) { return Err("on macOS ..namedfork leads to the parts of a file".into()) } super::unix::path_of(name)
}
const FORK: &[u8] = b"..namedfork";
/// The name that the folder has for what this path leads to. On APFS and HFS+ the system tells it at once; other disks give back what was typed, so there, and if it is not what was typed, the folder is read.
pub fn called(p: &Path) -> Option<OsString> {
    let typed = p.file_name()?; let m = fs::symlink_metadata(p).ok()?; if told_name(p).is_some_and(|n| n == typed) { return Some(typed.into()) }
    let low = |n: &OsStr| n.to_string_lossy().to_lowercase(); let want = low(typed); let odd = !typed.as_bytes().is_ascii(); /* the numbers in a folder of ExFAT are others than those of the files */ let up = p.parent().map(|d| if d.as_os_str().is_empty() { Path::new(".") } else { d })?; let mut found: Vec<OsString> = vec![];
    for e in fs::read_dir(up).ok()?.flatten() { let n = e.file_name(); if n == typed { return Some(n) } if (e.ino() == m.ino() || low(&n) == want || odd && !n.as_bytes().is_ascii()) && fs::symlink_metadata(e.path()).is_ok_and(|x| (x.dev(), x.ino()) == (m.dev(), m.ino())) { found.push(n) } }
    let k = if found.len() == 1 { 0 } else { found.iter().position(|n| low(n) == want)? }; Some(found.swap_remove(k)) // a file can have several names in one folder
}
/// `apfs`, `hfs`, `exfat`, `msdos`: of the folder that this is in.
fn disk_kind(p: &Path) -> Option<Vec<u8>> {
    let up = c(p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))).ok()?; unsafe { let mut s: libc::statfs = std::mem::zeroed(); (libc::statfs(up.as_ptr(), &mut s) == 0).then(|| CStr::from_ptr(s.f_fstypename.as_ptr()).to_bytes().to_vec()) }
}
fn told_name(p: &Path) -> Option<OsString> {
    let c = c(p).ok()?; unsafe {
        if !matches!(disk_kind(p)?.as_slice(), b"apfs" | b"hfs") { return None }
        let mut want: libc::attrlist = std::mem::zeroed(); want.bitmapcount = libc::ATTR_BIT_MAP_COUNT; want.commonattr = libc::ATTR_CMN_NAME; let mut b = [0u32; 512]; // the length of all, then where the name begins, seen from there, and its length with the 0
        if libc::getattrlist(c.as_ptr(), (&raw mut want).cast(), b.as_mut_ptr().cast(), std::mem::size_of_val(&b), libc::FSOPT_NOFOLLOW) != 0 { return None }
        let raw = std::slice::from_raw_parts(b.as_ptr().cast::<u8>(), std::mem::size_of_val(&b)); let from = 4 + b[1] as usize; Some(OsStr::from_bytes(raw.get(from..from + (b[2] as usize).checked_sub(1)?)?).into())
    }
}
/// Can only this very name be the same, but for upper and lower case of A to Z and for names that are not plain? CJK ideographs have neither case nor parts. What FAT has no place for is not plain either.
fn plain(name: &[u8]) -> bool {
    if name.len() > 255 { return false } if name.is_ascii() { return !name.iter().any(|c| *c < 32 || *c == 127 || b"\"*:<>?\\|".contains(c)) && !matches!(name.last(), Some(b'.' | b' ')) }
    std::str::from_utf8(name).is_ok_and(|s| s.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c) || c.is_ascii() && plain(&[c as u8, b'x'])))
}
/// Is there anything to ask the disk? Not for plain names of which no two, and no two folders on the way to them, are equal in small letters, and none is a folder and something else at once.
fn doubtful(names: &[(usize, &[u8], bool)]) -> bool {
    let (mut seen, mut low, mut last): (Vec<(u64, u64, bool)>, Vec<u8>, &[u8]) = (vec![], vec![], b"");
    for (_, n, dir) in names {
        low.clear(); low.extend(n.iter().map(u8::to_ascii_lowercase)); let same = n.iter().zip(last).take_while(|(a, b)| a == b).count(); // folders that the last name was in too were looked at with it
        for end in memchr::memchr_iter(b'/', n).chain([n.len()]).filter(|&e| e >= same) { let from = memchr::memrchr(b'/', &n[..end]).map_or(0, |k| k + 1); if !plain(&n[from..end]) { return true } seen.push((xxh3_64(&low[..end]), xxh3_64(&n[..end]), end < n.len() || *dir)) } last = n;
    }
    seen.sort_unstable(); seen.windows(2).any(|w| w[0].0 == w[1].0 && w[0] != w[1])
}
/// The rules for letters differ between disks (APFS and HFS+ take é for e with an accent, each by its own edition of Unicode; both can be made to tell upper and lower case apart; FAT has rules of its own): so the disk
/// is asked, not a table. Every part of a path gets a number, the same for names that are one on the disk; with these the folders and files are laid out in memory, in the order of the archive.
pub fn refused<'a>(dest: &Path, names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> {
    let (near, mut out) = (near(dest), vec![]); let mut names: Vec<(usize, &[u8], bool)> = names.collect(); names.retain(|&(i, n, _)| match path_of(n).err().or_else(|| too_long(dest, near, n)) { Some(why) => { out.push((i, why)); false } None => true });
    if !doubtful(&names) { return out } let Ok(trial) = Trial::new(near) else { return out }; // nothing can be written anywhere: unpack will say so
    let show = |n: &[u8]| String::from_utf8_lossy(n).into_owned();
    // first those that are not plain, so that the plain ones need only be looked for among them
    let parts: HashSet<&[u8]> = names.iter().flat_map(|n| n.1.split(|&c| c == b'/')).collect(); let (odd, usual): (Vec<&[u8]>, Vec<&[u8]>) = parts.into_iter().partition(|p| !plain(p));
    let mut number: HashMap<&[u8], Result<u64, String>> = HashMap::new();
    for p in &odd { number.insert(p, match trial.ask(p, true) { Ok(n) => Ok(n.unwrap_or_else(|| trial.number())), Err(e) if e.raw_os_error() == Some(libc::EILSEQ) => Err(if std::str::from_utf8(p).is_ok() { "this disk does not know one of its letters" } else { "this disk takes only names in UTF-8" }.into()), Err(e) if e.raw_os_error() == Some(libc::ENAMETOOLONG) => Err(TOO_LONG.into()), Err(e) => Err(format!("this disk cannot have such a name: {e}")) }); }
    // a name of our own that is not among them tells whether upper and lower case are one here
    let own = (0..).map(|i| format!("glass-case-{i}")).find(|n| matches!(trial.ask(n.as_bytes(), false), Ok(None))).unwrap(); let one_case = trial.far || trial.ask(own.as_bytes(), true).is_ok_and(|a| a.is_some()) && trial.ask(own.to_ascii_uppercase().as_bytes(), false).is_ok_and(|b| b.is_some());
    let mut low: HashMap<Vec<u8>, u64> = HashMap::new();
    for p in &usual { let n = match if odd.is_empty() { Ok(None) } else { trial.ask(p, false) } { Ok(Some(n)) => Ok(n), Ok(None) => Ok(*low.entry(if one_case { p.to_ascii_lowercase() } else { p.to_vec() }).or_insert_with(|| trial.number())), Err(e) => Err(format!("this disk cannot have such a name: {e}")) }; number.insert(p, n); }
    drop(trial);
    // folder and name: its own number if it is a folder, and the path that came first
    let mut there: HashMap<(u32, u64), (Option<u32>, &[u8])> = HashMap::new(); let mut folders = 0u32;
    'names: for &(i, n, dir) in &names {
        for p in n.split(|&c| c == b'/') { if let Err(why) = &number[p] { out.push((i, why.clone())); continue 'names } }
        let mut at = 0; let mut from = 0;
        for end in memchr::memchr_iter(b'/', n).chain([n.len()]) {
            let key = (at, *number[&n[from..end]].as_ref().unwrap()); let folder = end < n.len() || dir; from = end + 1;
            match there.get(&key) {
                Some((Some(f), _)) if folder => at = *f,
                Some((_, first)) => { out.push((i, if *first == &n[..end] { format!("the archive has {} twice, as a folder and as a file or link", show(first)) } else { format!("on this disk {} is the same name as {}, which comes first in the archive", show(&n[..end]), show(first)) })); continue 'names }
                None => { let f = folder.then(|| { folders += 1; folders }); there.insert(key, (f, &n[..end])); at = f.unwrap_or(0) }
            }
        }
    }
    out.sort_unstable_by_key(|x| x.0); out
}

// new files

/// There are none: the callers then use a file with a name.
#[inline] pub fn nameless(_: &Path) -> io::Result<File> { Err(ErrorKind::Unsupported.into()) }
#[inline] pub fn can_give_name() -> bool { false }
pub fn give_name(_: &File, _: &Path) -> io::Result<()> { Err(ErrorKind::Unsupported.into()) }
pub fn scratch(dir: &Path) -> io::Result<File> { unnamed(dir) }
/// Renamed on FAT, a file gets the time of that, sometimes only when the disk is mounted again: so it always gets its own once more.
pub fn place(from: &Path, to: &Path) -> io::Result<()> {
    let was = fs::symlink_metadata(from)?; once(from, to)?; if was.is_dir() || matches!(disk_kind(to).as_deref(), Some(b"apfs" | b"hfs")) { return Ok(()) }
    let (p, t) = (c(to)?, times((was.mtime(), was.mtime_nsec() as u32))); unsafe { libc::utimensat(libc::AT_FDCWD, p.as_ptr(), t.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) }; Ok(())
}
fn once(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (c(from)?, c(to)?); if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } == 0 { return Ok(()) }
    let e = io::Error::last_os_error(); if !matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EOPNOTSUPP | libc::EINVAL | libc::ENOSYS)) { return Err(e) }
    super::place_by_hand(from, to) // disks that cannot do it in one step, as in the network
}
/// ExFAT here: `é` stored as one letter, as Windows does, is listed as `e` with an accent after it. That name opens the file and renames it, but to delete it by that name fails with "no such file". So it first gets a name without such letters.
fn gone(p: &Path, delete: fn(&Path) -> io::Result<()>) -> io::Result<()> {
    static N: AtomicU32 = AtomicU32::new(0); let e = match delete(p) { Err(e) if e.kind() == ErrorKind::NotFound && fs::symlink_metadata(p).is_ok() => e, r => return r };
    let t = p.with_file_name(format!(".glass-deleting-{}-{}", std::process::id(), N.fetch_add(1, Relaxed))); if place(p, &t).is_err() { return Err(e) } delete(&t).inspect_err(|_| { let _ = place(&t, p); })
}
pub fn remove_file(p: &Path) -> io::Result<()> { gone(p, |p| fs::remove_file(p)) }
pub fn remove_dir(p: &Path) -> io::Result<()> { gone(p, |p| fs::remove_dir(p)) }
pub fn remove_dir_all(p: &Path) -> io::Result<()> {
    fn by_hand(d: &Path) -> io::Result<()> {
        for e in fs::read_dir(d)?.collect::<Vec<_>>() { let e = e?; match if e.file_type()?.is_dir() { by_hand(&e.path()) } else { remove_file(&e.path()) } { Err(e) if e.kind() != ErrorKind::NotFound => return Err(e), _ => {} } } remove_dir(d)
    }
    match fs::remove_dir_all(p) { Err(e) if matches!(e.kind(), ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound) && fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) => by_hand(p), r => r }
}
/// A folder that may not be written to cannot be renamed here, not even beside itself: `..` in it would change, says the system.
pub fn move_away(from: &Path, to: &Path) -> io::Result<Option<String>> {
    match fs::rename(from, to) { Ok(()) => Ok(None), Err(e) if e.kind() == ErrorKind::PermissionDenied && c(from).is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } != 0) => Ok(Some("nobody may change this folder, by its permissions".into())), Err(e) => Err(e) }
}
/// The file has its name `t` already, and gets the other one in one step.
pub fn take_place(f: &File, t: &Path, dest: &Path, _: bool) -> io::Result<()> { fs::rename(t, dest)?; unsafe { libc::fremovexattr(f.as_raw_fd(), MARK.as_ptr(), 0) }; Ok(()) }
/// The path for `end`, or null. One that was in it is never given back to the allocator, for `end` may be reading it.
static UNFINISHED: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());
static WATCHED: AtomicBool = AtomicBool::new(false);
pub fn unfinished(p: Option<&Path>) { if WATCHED.load(Relaxed) { UNFINISHED.store(p.and_then(|p| c(p).ok()).map_or(ptr::null_mut(), |p| p.into_raw()), std::sync::atomic::Ordering::Release) } }
/// Ctrl-C and the like. Only what a signal handler may call.
extern "C" fn end(signal: c_int) { let p = UNFINISHED.swap(ptr::null_mut(), AcqRel); unsafe { if !p.is_null() { libc::unlink(p); } libc::signal(signal, libc::SIG_DFL); libc::raise(signal); } } // it comes when this returns
/// To the disk itself, past its own memory. Not every disk knows that; then as far as it goes.
pub fn sync(f: &File) -> io::Result<()> {
    if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_FULLFSYNC) } != -1 { return Ok(()) }
    loop { if unsafe { libc::fsync(f.as_raw_fd()) } == 0 { return Ok(()) } let e = io::Error::last_os_error(); if e.kind() != ErrorKind::Interrupted { return Err(e) } }
}

// files that are there

/// What this system holds of a file in memory goes to the disk, if it is not there yet, and is then forgotten, however many have it open. Measured on macOS 15: all of it then comes from the disk; F_NOCACHE alone still gives what is in memory.
pub fn from_disk(f: &File) -> io::Result<Option<File>> {
    let n = f.metadata()?.len() as usize; if n == 0 { return f.try_clone().map(Some) }
    let gone = unsafe { let p = libc::mmap(ptr::null_mut(), n, libc::PROT_READ, libc::MAP_SHARED, f.as_raw_fd(), 0); p != libc::MAP_FAILED && { let r = libc::msync(p, n, libc::MS_SYNC | libc::MS_INVALIDATE); libc::munmap(p, n); r == 0 } };
    if gone { f.try_clone().map(Some) } else { Ok(None) }
}
/// APFS counts nanoseconds in 64 bits: from 1677 to 2262. HFS+ has whole seconds, from 1904 to 2040.
fn times((s, nanos): (i64, u32)) -> [libc::timespec; 2] {
    let (s, nanos) = if s < -9_223_372_036 { (-9_223_372_036, 0) } else if s > 9_223_372_035 { (9_223_372_035, 999_999_999) } else { (s, nanos.min(999_999_999)) }; let t = libc::timespec { tv_sec: s, tv_nsec: nanos as _ }; [t, t]
}
const HFS: (i64, i64) = (-2_082_844_800, 2_212_122_495);
/// `set` gives a file its time, and `get` tells it. If the disk cannot hold it, the nearest it can; that is no error.
fn time_as_near(t: (i64, u32), set: impl Fn(&[libc::timespec; 2]) -> io::Result<()>, get: impl Fn() -> Option<i64>) -> io::Result<()> {
    let x = times(t); let r = set(&x); if (HFS.0..=HFS.1).contains(&t.0) { return r }
    if r.is_ok() && get().is_none_or(|s| s.abs_diff(x[0].tv_sec) < 3) { return Ok(()) } let _ = set(&times((t.0.clamp(HFS.0, HFS.1), 0))); Ok(())
}
pub fn set_time(f: &File, t: (i64, u32)) -> io::Result<()> { time_as_near(t, |t| done(unsafe { libc::futimens(f.as_raw_fd(), t.as_ptr()) }), || f.metadata().ok().map(|m| m.mtime())) }
pub fn make_link(target: &[u8], at: &Path, _: &Path, time: (i64, u32)) -> io::Result<Option<String>> {
    match std::os::unix::fs::symlink(OsStr::from_bytes(target), at) { Ok(()) => {} Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EPERM)) => return Ok(Some("this disk has no links".into())), Err(e) if e.raw_os_error() == Some(libc::EILSEQ) => return Ok(Some("it is a link to a name that is not UTF-8, and this disk takes no such link".into())), Err(e) if e.raw_os_error() == Some(libc::ENAMETOOLONG) => return Ok(Some(format!("it is a link to a path of {} bytes, and that is longer than macOS allows", target.len()))), Err(e) => return Err(e) }
    let p = c(at)?; let _ = time_as_near(time, |t| done(unsafe { libc::utimensat(libc::AT_FDCWD, p.as_ptr(), t.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) }), || fs::symlink_metadata(at).ok().map(|m| m.mtime())); Ok(None)
}

// what else files have

pub fn born(dir: &Path) -> Option<Owner> { born_by(dir, nameless) }
/// The system puts these on files by itself: they say which program made a file, and which may open it. No program can read or set the second one.
fn of_the_system(name: &[u8]) -> bool { matches!(name, b"com.apple.provenance" | b"com.apple.macl") }
const ACL: c_int = 0x100; // ACL_TYPE_EXTENDED, the only kind here
extern "C" { fn acl_get_link_np(path: *const c_char, kind: c_int) -> *mut c_void; fn acl_free(p: *mut c_void) -> c_int; }
pub fn special(p: &Path, m: &Metadata) -> Option<String> {
    if m.mode() & 0o7000 != 0 { return Some("it has special permission bits (setuid, setgid or sticky), which unpack does not set".into()) }
    // not what the system itself does with a file: packed by the disk, watched, only in the cloud
    const LOCKED: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND | libc::SF_IMMUTABLE | libc::SF_APPEND | 0x18_0000 /* SF_RESTRICTED, SF_NOUNLINK */;
    let flags = m.st_flags(); if flags & LOCKED != 0 { return Some("it is locked (chflags: uchg or the like)".into()) }
    if flags & (libc::UF_HIDDEN | libc::UF_NODUMP | libc::UF_OPAQUE) != 0 { return Some("it has file flags (such as hidden), which the archive cannot keep".into()) }
    let p = c(p).ok()?; let mut b = vec![0u8; 64 << 10];
    let n = unsafe { libc::listxattr(p.as_ptr(), b.as_mut_ptr().cast(), b.len(), libc::XATTR_NOFOLLOW) };
    if n < 0 { let e = io::Error::last_os_error(); if e.raw_os_error() != Some(libc::ENOTSUP) { return Some(format!("its extended attributes cannot be read: {e}")) } }
    if b[..n.max(0) as usize].split(|&c| c == 0).any(|x| !x.is_empty() && !of_the_system(x)) { return Some("it has extended attributes, which the archive cannot keep".into()) }
    let list = unsafe { acl_get_link_np(p.as_ptr(), ACL) }; if list.is_null() { return None } unsafe { acl_free(list) }; Some("it has an access list (ACL), which the archive cannot keep".into())
}
pub fn like(f: &File, old: &File) -> io::Result<Vec<String>> { like_by(f, old, copy_attributes) }
/// Extended attributes, an access list, and whether it is hidden. False: not all of them.
fn copy_attributes(from: &File, to: &File) -> bool {
    let (a, b) = (from.as_raw_fd(), to.as_raw_fd()); let mut names = vec![0u8; 64 << 10];
    let n = unsafe { libc::flistxattr(a, names.as_mut_ptr().cast(), names.len(), 0) }; let mut ok = n >= 0 || io::Error::last_os_error().raw_os_error() == Some(libc::ENOTSUP);
    for x in names[..n.max(0) as usize].split_inclusive(|&c| c == 0).filter(|x| *x != MARK.to_bytes_with_nul() && !of_the_system(&x[..x.len() - 1])) { unsafe {
        let name = x.as_ptr().cast(); let n = libc::fgetxattr(a, name, ptr::null_mut(), 0, 0, 0); let mut v = vec![0u8; n.max(0) as usize]; let n = if n > 0 { libc::fgetxattr(a, name, v.as_mut_ptr().cast(), v.len(), 0, 0) } else { n };
        ok &= n == v.len() as isize && libc::fsetxattr(b, name, v.as_ptr().cast(), v.len(), 0, 0) == 0
    } }
    let flags = old_flags(from) & (libc::UF_HIDDEN | libc::UF_NODUMP); if flags != 0 { ok &= unsafe { libc::fchflags(b, flags) } == 0 }
    ok & (unsafe { libc::fcopyfile(a, b, ptr::null_mut(), libc::COPYFILE_ACL) } == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::ENOTSUP))
}
fn old_flags(f: &File) -> u32 { f.metadata().map_or(0, |m| m.st_flags()) }
const MARK: &CStr = c"user.glass.compact";
pub fn mark(f: &File, v: &[u8]) { unsafe { libc::fsetxattr(f.as_raw_fd(), MARK.as_ptr(), v.as_ptr().cast(), v.len(), 0, 0) }; }
pub fn marked(f: &File) -> Option<Vec<u8>> { let mut b = vec![0u8; 1024]; let n = unsafe { libc::fgetxattr(f.as_raw_fd(), MARK.as_ptr(), b.as_mut_ptr().cast(), b.len(), 0, 0) }; if n <= 0 { return None } b.truncate(n as usize); Some(b) }

// standard input and output

/// See linux.rs: Rust opens /dev/null for a closed input here too.
#[macro_export] macro_rules! at_start { () => { #[used] #[unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs")] static EARLY: extern "C" fn() = $crate::os::look; } }
fn file_at(fd: c_int) -> Option<Metadata> { ManuallyDrop::new(unsafe { File::from_raw_fd(fd) }).metadata().ok().filter(|m| m.is_file()) }
pub fn stdin_file() -> Option<Metadata> { if unsafe { libc::fcntl(0, libc::F_GETFD) } == -1 { None } else { file_at(0) } }
pub fn stdout_file() -> Option<PathBuf> {
    if unsafe { libc::fcntl(1, libc::F_GETFD) } == -1 { return None } file_at(1)?; let mut b = [0u8; libc::PATH_MAX as usize]; if unsafe { libc::fcntl(1, libc::F_GETPATH, b.as_mut_ptr()) } == -1 { return None }
    Some(PathBuf::from(OsStr::from_bytes(CStr::from_bytes_until_nul(&b).ok()?.to_bytes())))
}
/// SIGPIPE goes to the whole process here, not to the thread that wrote: to block it in one is no help. But a file can be told not to send it.
pub fn feed(to: &mut std::process::ChildStdin, b: &[u8]) -> io::Result<()> { unsafe { libc::fcntl(to.as_raw_fd(), libc::F_SETNOSIGPIPE, 1) }; to.write_all(b) }
/// Others may write to the same pipe, and it is one switch for all: so only for this moment.
pub fn tell(b: &[u8]) -> io::Result<()> { unsafe { let was = libc::fcntl(2, libc::F_GETNOSIGPIPE); libc::fcntl(2, libc::F_SETNOSIGPIPE, 1); let r = io::stderr().write_all(b); if was == 0 { libc::fcntl(2, libc::F_SETNOSIGPIPE, 0); } r } }

// the program

pub fn begin() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL); // `glass cat ... | head` ends quietly
        for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] { let mut now: libc::sigaction = std::mem::zeroed(); if libc::sigaction(s, ptr::null(), &mut now) == 0 && now.sa_sigaction == libc::SIG_DFL { libc::signal(s, end as extern "C" fn(c_int) as libc::sighandler_t); } } // not where `nohup` or a shell in the background said to ignore it
    }
    WATCHED.store(true, Relaxed)
}
/// The C library has no such knob.
pub fn give_back_from(_: usize) {}
pub fn memory() -> Option<usize> { let mut n = 0u64; let mut size = 8; (unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut n).cast(), &mut size, ptr::null_mut(), 0) } == 0 && n > 0).then_some(n as usize) }
/// The system counts it in bytes here.
pub fn peak() -> String { let mut u: libc::rusage = unsafe { std::mem::zeroed() }; if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) } == 0 { format!("{} kB", u.ru_maxrss / 1024) } else { String::new() } }

// Apple silicon has no large pages to ask for; on Intel they cannot be asked for afterwards.
#[inline] pub unsafe fn large_pages(_: *mut u8, _: usize) {}
#[inline] pub unsafe fn small_pages(_: *mut u8, _: usize) {}
