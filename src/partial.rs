//! The folder in which `unpack` works until everything is there: `DIR/.glass-partial`, or `NAME.glass-partial` beside a new folder NAME.
//! Its name proves nothing, for it may be the user's. What proves that a folder is ours is a small file in it, written by us, that names the folder's own inode.
//! Only that file and `files/` beside it are ever deleted. The folder is made under another name, locked and marked, and then renamed: so one of ours
//! under its final name is always marked, and locked for as long as its run lives.
use crate::{read::{place, usual_mode}, util::*};
use std::{ffi::OsStr, fs::{self, File, OpenOptions}, io::{ErrorKind, Read, Write}, os::{fd::AsRawFd, unix::{ffi::OsStrExt, fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt}}}, path::{Path, PathBuf}};

/// How the name of a working folder ends. If something else has it, `-2` and so on follow.
pub const PARTIAL: &str = ".glass-partial";
const MARK: &str = "glass-unpack.txt";
/// What is being unpacked, so that no name of the archive can meet the mark.
const FILES: &str = "files";
fn first_line(m: &fs::Metadata) -> String { format!("working folder of glass unpack, inode {}\n", m.ino()) }
const REST: &str = "If no glasspack is running, it was left by one that was interrupted. The next unpack to the same place deletes it, and so may you: keep nothing in here.\n";

/// Did an `unpack` of ours make this folder? `m`: its metadata. A copy of such a folder is not one.
fn marked(p: &Path, m: &fs::Metadata) -> bool {
    let Ok(f) = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p.join(MARK)) else { return false };
    let line = first_line(m); let mut b = vec![]; f.metadata().is_ok_and(|x| x.is_file() && x.uid() == m.uid()) && f.take(line.len() as u64).read_to_end(&mut b).is_ok() && b == line.as_bytes()
}
/// For a folder that is to be packed. Some(true): `unpack` works in it, or was interrupted. Some(false): only its name is like that.
pub fn left(p: &Path, m: &fs::Metadata) -> Option<bool> {
    let n = p.file_name()?.as_bytes(); if memchr::memmem::find(n, PARTIAL.as_bytes()).is_none() { return None }
    if marked(p, m) { Some(true) } else { n.ends_with(PARTIAL.as_bytes()).then_some(false) }
}

/// What has the name that we want. `Dead`: a left-over of ours, with its lock. `Other`: not ours, or nobody can tell; is it a folder?
enum Found { Nothing, Dead(Partial), Busy, Other(bool) }
fn look(p: &Path) -> Result<Found> {
    loop {
        let m = match fs::symlink_metadata(p) { Ok(m) => m, Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Found::Nothing), Err(e) => return Err(io_at(p)(e)) };
        if !m.is_dir() || !marked(p, &m) || m.uid() != unsafe { libc::geteuid() } { return Ok(Found::Other(m.is_dir())) }
        let Ok(f) = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY).open(p) else { return Ok(Found::Other(true)) };
        // without locks, as on some network disks, nobody can tell whether its run still lives
        if let Err(e) = lock(&f) { return Ok(if e.kind() == ErrorKind::WouldBlock { Found::Busy } else { Found::Other(true) }) }
        let same = |a: &fs::Metadata, b: &fs::Metadata| (a.dev(), a.ino()) == (b.dev(), b.ino()); // its run may have ended just now
        if f.metadata().is_ok_and(|x| same(&x, &m)) && fs::symlink_metadata(p).is_ok_and(|x| same(&x, &m)) && marked(p, &m) { return Ok(Found::Dead(Partial { dir: p.into(), _lock: f, keep: false })) }
    }
}
fn lock(f: &File) -> std::io::Result<()> { if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) } }

/// The working folder of this run. It goes when the run ends, however it ends; a killed one leaves it, and the next run removes it.
pub struct Partial { dir: PathBuf, _lock: File, keep: bool }
impl Partial {
    /// Inside a folder that is there. `taken`: names that the archive will put there. Also returns what to say.
    pub fn inside(dir: &Path, taken: &dyn Fn(&[u8]) -> bool) -> Result<(Partial, Vec<String>)> { Self::at(dir, b"", dir, taken) }
    /// Beside a folder that is to be made.
    pub fn beside(dest: &Path) -> Result<(Partial, Vec<String>)> {
        let mut b = dest.as_os_str().as_bytes(); while b.len() > 1 && b.ends_with(b"/") { b = &b[..b.len() - 1] } let (up, name) = b.split_at(memchr::memrchr(b'/', b).map_or(0, |k| k + 1));
        let up = if up.is_empty() { Path::new("") } else { Path::new(OsStr::from_bytes(up)) };
        if !up.as_os_str().is_empty() && !up.exists() { return Err(Error::new("io", format!("there is no folder {}", up.display())).fix(format!("make it first: mkdir -p {}", shell(up)))) }
        Self::at(up, &name[..name.len().min(200)], dest, &|_| false) // a longer one leaves no room for the end
    }
    fn at(up: &Path, name: &[u8], dest: &Path, taken: &dyn Fn(&[u8]) -> bool) -> Result<(Partial, Vec<String>)> {
        let busy = || Error::new("busy", format!("another glasspack is unpacking into {}", dest.display())).fix("wait until it is done"); let mut notes = vec![];
        let called = |n: usize| { let mut s = OsStr::from_bytes(name).to_owned(); s.push(PARTIAL); if n > 1 { s.push(format!("-{n}")) } s };
        let (mut new, mut n): (Option<Partial>, _) = (None, 1);
        let mine = loop {
            if n > 1000 { return Err(Error::new("exists", format!("{} and all names like it are taken; glasspack needs one while it unpacks", up.join(called(1)).display())).fix("move them away, or unpack into another folder with -o")) }
            let (s, p) = (called(n), up.join(called(n))); let taken = taken(s.as_bytes());
            match look(&p)? {
                Found::Busy => return Err(busy()),
                Found::Other(folder) => { if folder && !taken { notes.push(format!("{} stays as it is: nothing shows that an interrupted unpack of this glasspack left it; if one of an older glasspack did, delete it", p.display())) } n += 1 }
                Found::Dead(d) => if taken { drop(d); n += 1 } else if d.empty().is_ok() { break d } else { let mut d = d; d.keep = true; notes.push(format!("{} was left by an interrupted unpack, and cannot be deleted", p.display())); n += 1 },
                Found::Nothing if taken => n += 1,
                Found::Nothing => {
                    if new.is_none() { new = Some(Self::new(up).map_err(io_at(&p))?) } let mut d = new.take().unwrap();
                    match place(&d.dir, &p) { Ok(()) => { d.dir = p; break d } Err(e) if e.kind() == ErrorKind::AlreadyExists => new = Some(d), Err(e) => return Err(io_at(&p)(e)) }
                }
            }
        };
        // Another run may have passed over our name: because its archive holds that name, or something else had it then. Whoever sees the other one stops.
        for k in 1.. { if k == n { continue } match look(&up.join(called(k)))? { Found::Busy => return Err(busy()), Found::Nothing if k > n => break, _ => {} } }
        Ok((mine, notes))
    }
    /// Under a name that nobody looks for. Until it is marked it is empty.
    fn new(up: &Path) -> std::io::Result<Partial> {
        let mut n = 0; let dir = loop { let d = up.join(format!("{PARTIAL}-new-{}-{n}", std::process::id())); match fs::DirBuilder::new().mode(0o700).create(&d) { Ok(()) => break d, Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1, Err(e) => return Err(e) } };
        let f = match File::open(&dir) { Ok(f) => f, Err(e) => { let _ = fs::remove_dir(&dir); return Err(e) } };
        let _ = lock(&f); let p = Partial { dir, _lock: f, keep: false };
        let mut m = OpenOptions::new().write(true).create_new(true).mode(0o600).open(p.dir.join(MARK))?; m.write_all((first_line(&p._lock.metadata()?) + REST).as_bytes())?; p.empty()?; Ok(p)
    }
    /// Makes `files/` new.
    fn empty(&self) -> std::io::Result<()> { let d = self.files(); remove(&d)?; fs::DirBuilder::new().mode(0o700).create(d) }
    /// Where to put the files.
    pub fn files(&self) -> PathBuf { self.dir.join(FILES) }
    /// Everything is there: `files/` becomes the folder `dest`, unless something has that name by now. `root`: permissions of the folder that was packed.
    pub fn finish(self, dest: &Path, root: Option<u32>) -> Result<()> {
        let (d, mode) = (self.files(), fs::Permissions::from_mode(root.map_or_else(usual_mode, |m| m & 0o777))); let f = File::open(&d).map_err(io_at(&d))?;
        let early = mode.mode() & 0o200 != 0; if early { f.set_permissions(mode.clone())? } // a folder that its owner cannot write to cannot be moved into another one
        place(&d, dest).map_err(|e| if e.kind() == ErrorKind::AlreadyExists { Error::new("exists", format!("{} was made just now by something else, so nothing was unpacked", dest.display())).fix("name a new folder with -o") } else { io_at(dest)(e) })?;
        if !early { f.set_permissions(mode)? } Ok(())
    }
    /// After an error, when what had been moved to its place is back in `files/`: something that we did not make may have come along, put into one of our new folders meanwhile. Then all of it stays.
    pub fn back(mut self, e: Error, ours: &dyn Fn(&[u8]) -> bool) -> Error {
        let top = self.files(); let mut todo = vec![PathBuf::new()];
        while let Some(d) = todo.pop() { for x in fs::read_dir(top.join(&d)).into_iter().flatten().flatten() {
            let p = d.join(x.file_name()); if x.file_type().is_ok_and(|t| t.is_dir()) { todo.push(p.clone()) }
            if !ours(p.as_os_str().as_bytes()) { self.keep = true; let _ = fs::remove_file(self.dir.join(MARK)); return Error { msg: format!("{}; {} was put there meanwhile, and is now in {}", e.msg, p.display(), top.display()), ..e } }
        } } e
    }
}
/// The mark goes after the files, so that what a kill leaves can still be told; and the folder only if nothing else is in it.
impl Drop for Partial { fn drop(&mut self) { if !self.keep && remove(&self.files()).is_ok() { let _ = fs::remove_file(self.dir.join(MARK)); let _ = fs::remove_dir(&self.dir); } } }
/// Like `remove_dir_all`, also when folders inside were already made read-only, and when there is nothing.
fn remove(d: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(d) { Ok(()) => return Ok(()), Err(e) if e.kind() == ErrorKind::NotFound && fs::symlink_metadata(d).is_err() => return Ok(()), Err(_) => {} }
    let mut todo = vec![d.to_path_buf()];
    while let Some(d) = todo.pop() { if !fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) { continue } let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700)); for e in fs::read_dir(&d).into_iter().flatten().flatten() { if e.file_type().is_ok_and(|t| t.is_dir()) { todo.push(e.path()) } } }
    fs::remove_dir_all(d)
}
/// The names at the top of an archive that a working folder may have.
pub fn like_ours<'a>(paths: impl Iterator<Item = &'a [u8]>) -> std::collections::HashSet<&'a [u8]> { paths.map(|p| &p[..memchr::memchr(b'/', p).unwrap_or(p.len())]).filter(|p| p.starts_with(PARTIAL.as_bytes())).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    /// Something of somebody else's among the files that go back after an error is not deleted with them.
    #[test] fn what_came_along_stays() {
        let d = std::env::temp_dir().join(format!("glass-along-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir(&d).unwrap(); let ours = |p: &[u8]| [&b"logs"[..], b"logs/a"].contains(&p);
        for along in [false, true] {
            let (p, notes) = Partial::inside(&d, &|_| false).unwrap(); assert!(notes.is_empty()); let f = p.files(); fs::create_dir(f.join("logs")).unwrap(); fs::write(f.join("logs/a"), "a").unwrap(); if along { fs::write(f.join("logs/theirs"), "t").unwrap() }
            let e = p.back(Error::new("io", "no"), &ours); assert_eq!(e.msg.contains("logs/theirs was put there meanwhile"), along, "{}", e.msg); assert_eq!(f.join("logs/theirs").exists(), along); assert_eq!(d.join(PARTIAL).exists(), along);
        }
        let (p, notes) = Partial::inside(&d, &|_| false).unwrap(); assert_eq!(notes.len(), 1); drop(p); assert_eq!(fs::read(d.join(".glass-partial/files/logs/theirs")).unwrap(), b"t"); fs::remove_dir_all(&d).unwrap(); // and never after
    }
}
