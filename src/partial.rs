//! The folder in which `unpack` works until everything is there: `DIR/.glass-partial`, or `NAME.glass-partial` beside a new folder NAME.
//! Its name proves nothing, for it may be the user's. What proves that a folder is ours is a small file in it, written by us, that names the folder's own inode.
//! Only that file and `files/` beside it are ever deleted. The folder is made under another name, locked and marked, and then renamed: so one of ours
//! under its final name is always marked, and locked for as long as its run lives.
use crate::{os, util::*};
use std::{collections::HashSet, ffi::{OsStr, OsString}, fs::{self, File}, io::{ErrorKind, Read, Write}, path::{Path, PathBuf}};

/// How the name of a working folder ends. If something else has it, `-2` and so on follow.
pub const PARTIAL: &str = ".glass-partial";
/// The last one that is tried, and the longest.
const LAST: usize = 1000;
const MARK: &str = "glass-unpack.txt";
/// What is being unpacked, so that no name of the archive can meet the mark.
const FILES: &str = "files";
fn first_line(id: os::Id) -> String { format!("working folder of glass unpack, inode {}\n", id.1) }
const REST: &str = "If no glasspack is running, it was left by one that was interrupted. The next unpack to the same place deletes it, and so may you: keep nothing in here.\n";

/// The folder in which `dest` is made, as it was typed, and how the name of the working folder in it begins: a longer one leaves no room for the end.
fn split(dest: &Path) -> (&Path, &OsStr) {
    let mut b = dest.as_os_str().as_encoded_bytes(); while b.len() > 1 && os::between(b[b.len() - 1]) { b = &b[..b.len() - 1] } let (up, name) = b.split_at(b.iter().rposition(|&c| os::between(c)).map_or(0, |k| k + 1));
    (if up.is_empty() { Path::new("") } else { Path::new(os::word(up)) }, os::short(os::word(name)))
}
fn called(name: &OsStr, n: usize) -> OsString { let mut s = name.to_owned(); s.push(PARTIAL); if n > 1 { s.push(format!("-{n}")) } s }
/// Where `unpack` puts the files first, if nothing else has the name of its working folder. `inside`: `dest` is there.
pub fn first(dest: &Path, inside: bool) -> PathBuf { let (up, name) = if inside { (dest, OsStr::new("")) } else { split(dest) }; up.join(called(name, 1)).join(FILES) }

/// The same folder by a path that is longer by as much as the longest name of a working folder in it is longer than the first one: more slashes change nothing.
pub fn roomy(dir: &Path) -> PathBuf { let more = called(OsStr::new(""), LAST).len() - PARTIAL.len(); let mut s = dir.as_os_str().to_owned(); s.push("/".repeat(1 + more)); s.into() }

/// Did an `unpack` of ours make this folder? `m`: its metadata. A copy of such a folder is not one.
fn marked(p: &Path, m: &fs::Metadata) -> bool {
    let (Ok(f), Ok(id)) = (os::open_itself(&p.join(MARK)), os::id_of(m, || p.into())) else { return false };
    let line = first_line(id); let mut b = vec![]; f.metadata().is_ok_and(|x| x.is_file() && os::same_owner(&x, m)) && f.take(line.len() as u64).read_to_end(&mut b).is_ok() && b == line.as_bytes()
}
/// For a folder that is to be packed. Some(true): `unpack` works in it, or was interrupted. Some(false): only its name is like that.
pub fn left(p: &Path, m: &fs::Metadata) -> Option<bool> {
    let n = p.file_name()?.as_encoded_bytes(); if memchr::memmem::find(n, PARTIAL.as_bytes()).is_none() { return None }
    if marked(p, m) { Some(true) } else { n.ends_with(PARTIAL.as_bytes()).then_some(false) }
}

/// What has the name that we want. `Dead`: a left-over of ours, with its lock. `Other`: not ours, or nobody can tell; is it a folder?
enum Found { Nothing, Dead(Partial), Busy, Other(bool) }
fn look(p: &Path) -> Result<Found> {
    loop {
        let m = match os::there(p) { Ok(m) => m, Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Found::Nothing), Err(e) => return Err(io_at(p)(e)) };
        if !m.is_dir() || !marked(p, &m) || !os::mine(&m) { return Ok(Found::Other(m.is_dir())) }
        // without locks, as on some network disks, nobody can tell whether its run still lives
        let f = match os::hold_dir(p) { Ok(f) => f, Err(e) => return Ok(if e.kind() == ErrorKind::WouldBlock { Found::Busy } else { Found::Other(true) }) };
        let same = |x: &fs::Metadata| os::id(&f).is_ok_and(|id| os::is(x, || p.into(), id)); // its run may have ended just now
        if same(&m) && fs::symlink_metadata(p).is_ok_and(|x| same(&x)) && marked(p, &m) { return Ok(Found::Dead(Partial { dir: p.into(), _lock: f, keep: false })) }
    }
}

/// The working folder of this run. It goes when the run ends, however it ends; a killed one leaves it, and the next run removes it.
pub struct Partial { dir: PathBuf, _lock: File, keep: bool }
impl Partial {
    /// Inside a folder that is there. `tops`: names that the archive will put there, from `like_ours`. Also returns what to say.
    pub fn inside(dir: &Path, tops: &HashSet<&[u8]>) -> Result<(Partial, Vec<String>)> { Self::at(dir, "".as_ref(), dir, tops) }
    /// Beside a folder that is to be made.
    pub fn beside(dest: &Path) -> Result<(Partial, Vec<String>)> {
        let (up, name) = split(dest); no_file(dest)?;
        if !up.as_os_str().is_empty() && !up.exists() { return Err(Error::new("io", format!("there is no folder {}", up.display())).fix(format!("make it first: {}", os::to_make_dir(&shell(up))))) }
        Self::at(up, name, dest, &HashSet::new())
    }
    fn at(up: &Path, name: &OsStr, dest: &Path, tops: &HashSet<&[u8]>) -> Result<(Partial, Vec<String>)> {
        let busy = || Error::new("busy", format!("another glasspack is unpacking into {}", dest.display())).fix("wait until it is done"); let mut notes = vec![];
        let called = |n: usize| called(name, n);
        // Does a name of the archive lead to what is at `p`, though it has other letters? The disk knows; what went in there would go with our folder.
        let id = |p: &Path| fs::symlink_metadata(p).and_then(|m| os::id_of(&m, || p.into())).ok(); let meets = |p: &Path| !tops.is_empty() && id(p).is_some_and(|i| tops.iter().any(|t| os::path_of(t).is_ok_and(|t| id(&up.join(t)) == Some(i))));
        let (mut new, mut n): (Option<Partial>, _) = (None, 1);
        let mine = loop {
            if n > LAST { return Err(Error::new("exists", format!("{} and all names like it are taken; glasspack needs one while it unpacks", up.join(called(1)).display())).fix("move them away, or unpack into another folder with -o")) }
            let (s, p) = (called(n), up.join(called(n))); let taken = tops.contains(s.as_encoded_bytes()) || meets(&p);
            match look(&p)? {
                Found::Busy => return Err(busy()),
                Found::Other(folder) => { if folder && !taken { notes.push(format!("{} stays as it is: nothing shows that an interrupted unpack of this glasspack left it; if one of an older glasspack did, delete it", p.display())) } n += 1 }
                Found::Dead(d) => if taken { drop(d); n += 1 } else if d.empty().is_ok() { break d } else { let mut d = d; d.keep = true; notes.push(format!("{} was left by an interrupted unpack, and cannot be deleted", p.display())); n += 1 },
                Found::Nothing if taken => n += 1,
                Found::Nothing => {
                    if new.is_none() { new = Some(Self::new(up).map_err(io_at(&p))?) } let mut d = new.take().unwrap();
                    match os::place(&d.dir, &p) { Ok(()) => { d.dir = p; if !meets(&d.dir) { break d } new = Some(d); n += 1 } Err(e) if e.kind() == ErrorKind::AlreadyExists => new = Some(d), Err(e) => return Err(io_at(&p)(e)) }
                }
            }
        };
        // Another run may have passed over our name: because its archive holds that name, or something else had it then. Whoever sees the other one stops.
        for k in 1.. { if k == n { continue } match look(&up.join(called(k)))? { Found::Busy => return Err(busy()), Found::Nothing if k > n => break, _ => {} } }
        Ok((mine, notes))
    }
    /// Under a name that nobody looks for. Until it is marked it is empty.
    fn new(up: &Path) -> std::io::Result<Partial> {
        let mut n = 0; let dir = loop { let d = up.join(format!("{PARTIAL}-new-{}-{n}", std::process::id())); match os::new_dir(&d) { Ok(()) => break d, Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1, Err(e) => return Err(e) } };
        let f = match os::hold_new_dir(&dir) { Ok(f) => f, Err(e) => { let _ = fs::remove_dir(&dir); return Err(e) } };
        let p = Partial { dir, _lock: f, keep: false };
        let mut m = os::new_file(&p.dir.join(MARK))?; m.write_all((first_line(os::id(&p._lock)?) + REST).as_bytes())?; p.empty()?; Ok(p)
    }
    /// Makes `files/` new.
    fn empty(&self) -> std::io::Result<()> { let d = self.files(); remove(&d)?; os::new_dir(&d) }
    /// Where to put the files.
    pub fn files(&self) -> PathBuf { self.dir.join(FILES) }
    /// Everything is there: `files/` becomes the folder `dest`, unless something has that name by now. `root`: permissions of the folder that was packed.
    pub fn finish(self, dest: &Path, root: Option<u32>) -> Result<()> {
        let (d, mode) = (self.files(), root.map_or_else(os::usual_mode, |m| m & 0o777)); let f = os::open_dir(&d).map_err(io_at(&d))?;
        let early = mode & 0o200 != 0; if early { os::set_mode(&f, mode)? } // a folder that its owner cannot write to cannot be moved into another one
        os::place(&d, dest).map_err(|e| if e.kind() == ErrorKind::AlreadyExists { Error::new("exists", format!("{} was made just now by something else, so nothing was unpacked", dest.display())).fix("name a new folder with -o") } else { io_at(dest)(e) })?;
        if !early { os::set_mode(&f, mode)? } Ok(())
    }
    /// After an error, when what had been moved to its place is back in `files/`: something that we did not make may have come along, put into one of our new folders meanwhile. Then all of it stays.
    pub fn back(mut self, e: Error, ours: &dyn Fn(&[u8]) -> bool) -> Error {
        let top = self.files(); let mut todo = vec![PathBuf::new()];
        while let Some(d) = todo.pop() { for x in fs::read_dir(top.join(&d)).into_iter().flatten().flatten() {
            let p = d.join(x.file_name()); if x.file_type().is_ok_and(|t| t.is_dir()) { todo.push(p.clone()) }
            if !ours(&os::name_of(&p)) { self.keep = true; let _ = fs::remove_file(self.dir.join(MARK)); return Error { msg: format!("{}; {} was put there meanwhile, and is now in {}", e.msg, String::from_utf8_lossy(&os::name_of(&p)), top.display()), ..e } }
        } } e
    }
}
/// The mark goes after the files, so that what a kill leaves can still be told; and the folder only if nothing else is in it.
impl Drop for Partial { fn drop(&mut self) { if !self.keep && remove(&self.files()).is_ok() { let _ = fs::remove_file(self.dir.join(MARK)); let _ = fs::remove_dir(&self.dir); } } }
/// Like `remove_dir_all`, also when folders inside were already made read-only, and when there is nothing.
fn remove(d: &Path) -> std::io::Result<()> {
    match os::remove_dir_all(d) { Ok(()) => return Ok(()), Err(e) if e.kind() == ErrorKind::NotFound && fs::symlink_metadata(d).is_err() => return Ok(()), Err(_) => {} }
    let mut todo = vec![d.to_path_buf()];
    while let Some(d) = todo.pop() { if !fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) { continue } let _ = os::set_mode_at(&d, 0o700); for e in fs::read_dir(&d).into_iter().flatten().flatten() { if e.file_type().is_ok_and(|t| t.is_dir()) { todo.push(e.path()) } } }
    os::remove_dir_all(d)
}
/// The names at the top of an archive that a working folder may have, or that a disk may take for that: in other letters, and short ones of Windows (`GLASS-~1`).
pub fn like_ours<'a>(paths: impl Iterator<Item = &'a [u8]>) -> HashSet<&'a [u8]> {
    paths.map(|p| &p[..memchr::memchr(b'/', p).unwrap_or(p.len())]).filter(|p| p.get(..PARTIAL.len()).is_some_and(|x| x.eq_ignore_ascii_case(PARTIAL.as_bytes())) || os::FOLDERS_MEET && (!p.is_ascii() || p.contains(&b'~'))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Something of somebody else's among the files that go back after an error is not deleted with them.
    #[test] fn what_came_along_stays() {
        let d = std::env::temp_dir().join(format!("glass-along-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir(&d).unwrap(); let ours = |p: &[u8]| [&b"logs"[..], b"logs/a"].contains(&p);
        for along in [false, true] {
            let (p, notes) = Partial::inside(&d, &HashSet::new()).unwrap(); assert!(notes.is_empty()); let f = p.files(); fs::create_dir(f.join("logs")).unwrap(); fs::write(f.join("logs/a"), "a").unwrap(); if along { fs::write(f.join("logs/theirs"), "t").unwrap() }
            let e = p.back(Error::new("io", "no"), &ours); assert_eq!(e.msg.contains("logs/theirs was put there meanwhile"), along, "{}", e.msg); assert_eq!(f.join("logs/theirs").exists(), along); assert_eq!(d.join(PARTIAL).exists(), along);
        }
        let (p, notes) = Partial::inside(&d, &HashSet::new()).unwrap(); assert_eq!(notes.len(), 1); drop(p); assert_eq!(fs::read(d.join(".glass-partial/files/logs/theirs")).unwrap(), b"t"); fs::remove_dir_all(&d).unwrap(); // and never after
    }
}
