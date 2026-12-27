//! Packing. One pool of threads takes whatever task is ready:
//!   read a segment and cut it into chunks (parallel) -> remove repeats and fill blocks (in order, one at a time)
//!   -> transform and compress a block (parallel) -> write (in order, one at a time).
//! A thread that finds no task helps with a block that another one is packing (`crew`).
//! Order of assembly and writing is fixed, so the archive is the same for any number of threads.
use crate::{backend::Backend, block::Worker, chunk::{self, Chunk}, crew::Crew, format::*, input, names::{self, Leave}, plan::{self, Limits, Plan}, progress, scan::{Item, Own, Root, Scan}, table::{Place, Table},
    transform::{split, Class, Input, CLASSES}, util::*};
use std::{collections::{HashMap, HashSet, VecDeque}, fs::{self, File, OpenOptions}, io::Write, ops::Range,
    os::{unix::{ffi::OsStrExt, fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt}}}, path::{Path, PathBuf}, sync::{Condvar, Mutex}};
use xxhash_rust::xxh3::xxh3_64;

/// A repeat is replaced by a reference only if it is at least this long; shorter ones cost more in the index and in broken
/// context than they save. Repeats within the block being filled are cheap for the backend, so they must be longer.
#[derive(Clone, Copy)]
pub struct Gate { pub far: u32, pub near: u32 }
impl Default for Gate { fn default() -> Self { Gate { far: 256, near: 4096 } } }

/// `deletes`: the originals are deleted afterwards, which does not go together with `force`; advice depends on it, and `exclude`, what is left out: a pattern that fits nothing is an error then.
pub struct Options { pub backend: Backend, pub limits: Limits, pub force: bool, pub gate: Gate, pub deletes: bool, pub exclude: Vec<std::ffi::OsString> }
/// `files`, `bytes`: what is in the archive; `lost`: files that are not, for they could not be read.
pub struct Report { pub files: usize, pub lost: usize, pub bytes: u64, pub packed: u64, pub index: u64, pub repeated: u64, pub shaped: u64, pub warnings: Vec<String>, pub notes: Vec<String> }

/// The archive while it is being written. It has no name until it is complete, so an interrupted run leaves nothing behind.
/// `force`: it may replace an archive. `swap`: it takes the place of this one, which is locked.
pub(crate) struct Out { pub f: File, dest: PathBuf, tmp: Option<PathBuf>, force: bool, swap: Option<File> }
impl Out {
    /// `from`: the folder to pack, or the files and folders. `metas`: their metadata. The archive gives nobody more than each of them does.
    /// `else_`: what to do if the archive is there already.
    pub fn create(dest: &Path, from: &[PathBuf], metas: &[fs::Metadata], force: bool, else_: &str) -> Result<Out> {
        if fs::metadata(dest).is_ok_and(|m| m.is_dir()) { return Err(Error::new("is-a-folder", format!("{} is a folder", dest.display())).fix("give the name of the archive file with -o, e.g. -o FOLDER/NAME.glass")) }
        if fs::symlink_metadata(dest).is_ok() && from.iter().any(|r| inside(dest, r)) && !is_archive(dest) { // the archive would take its place, and could not hold it
            return Err(Error::new("exists", format!("{} is one of the files to be packed", dest.display())).fix("choose another name with -o"))
        }
        if force { may_replace(dest)? } else if fs::symlink_metadata(dest).is_ok() {
            if !is_archive(dest) { return Err(Error::new("exists", format!("{} already exists, and is not a glasspack archive", dest.display())).fix("choose another name with -o")) }
            return Err(Error::new("exists", format!("{} already exists", dest.display())).fix(format!("{else_}{}choose another name with -o", if else_.is_empty() { "" } else { "or " })));
        }
        let limit = |f: &File| if let Ok(m) = f.metadata() {
            let one = |x: &fs::Metadata| { let (may, others) = (x.mode() & 0o066, x.mode() & 0o006); if m.gid() != x.gid() { may & (others << 3 | others) } else { may } }; // another group than the folder's
            let may = metas.iter().fold(0o066, |a, x| a & one(x));
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600 | crate::read::usual_mode() & may)); // some file systems have no permissions
        };
        let o = Self::nameless(dest, force)?; limit(&o.f); Ok(o)
    }
    /// A new file on the disk of `dest`, for its owner only.
    fn nameless(dest: &Path, force: bool) -> Result<Out> {
        let dir = match dest.parent() { Some(p) if !p.as_os_str().is_empty() => p, _ => Path::new(".") }; let out = |f, tmp| Ok(Out { f, dest: dest.into(), tmp, force, swap: None });
        // a nameless file gets its name through /proc, which may be missing
        if let (true, Ok(f)) = (Path::new("/proc/self/fd").exists(), OpenOptions::new().write(true).read(true).mode(0o600).custom_flags(libc::O_TMPFILE).open(dir)) { return out(f, None) }
        // file system without nameless files
        let (tmp, f) = Self::beside(dest, |t| OpenOptions::new().write(true).read(true).create_new(true).mode(0o600).open(t)).map_err(|e| { let x = io_at(dest)(e); if dir.is_dir() { x } else { x.fix(format!("there is no folder {}", dir.display())) } })?; out(f, Some(tmp))
    }
    /// For a file that takes the place of the archive `dest`, which is `old` and locked: with its owner, permissions, access list and attributes. Also says what could not be kept.
    pub fn instead(dest: &Path, old: File) -> Result<(Out, Vec<String>)> {
        let mut o = Self::nameless(dest, true)?; let m = old.metadata()?; let mut said = vec![];
        if (m.uid(), m.gid()) != o.f.metadata().map(|n| (n.uid(), n.gid()))? { let (u, g) = (Some(m.uid()), Some(m.gid())); let fd = |u, g| std::os::unix::fs::fchown(&o.f, u, g); if fd(u, g).is_err() { let _ = fd(None, g); } }
        let n = o.f.metadata()?; let mut mode = m.mode() & 0o7777;
        if n.uid() != m.uid() { said.push("the archive belongs to you now: only root can keep another owner".into()) }
        if n.gid() != m.gid() { mode &= !0o070 | (mode & 0o007) << 3; said.push("the archive has another group now, since you are not in the one it had; that group may do no more than everybody".into()) }
        if n.gid() == m.gid() && !copy_attributes(&old, &o.f) { said.push("the archive had attributes or an access list that could not be kept".into()) }
        if m.nlink() > 1 { said.push("the archive has other names (hard links); under those it stays as it was".into()) }
        o.f.set_permissions(fs::Permissions::from_mode(mode)).map_err(io_at(dest))?; if let Some(t) = &o.tmp { mark(&o.f, t, false) } o.swap = Some(old); Ok((o, said))
    }
    /// Makes something with a name of its own beside the archive. What a killed run left may have the first ones.
    fn beside<T>(dest: &Path, make: impl Fn(&Path) -> std::io::Result<T>) -> std::io::Result<(PathBuf, T)> {
        let name = dest.file_name().unwrap_or_default().as_bytes(); let name = &name[..name.len().min(200)]; // a longer one leaves no room for the end
        let mut n = 0; loop {
            let mut s = std::ffi::OsStr::from_bytes(name).to_owned(); s.push(format!(".partial-{}{}", std::process::id(), if n > 0 { format!("-{n}") } else { String::new() })); let t = dest.with_file_name(s);
            match make(&t) { Ok(x) => return Ok((t, x)), Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1, Err(e) => return Err(e) }
        }
    }
    pub fn finish(mut self) -> Result<()> {
        self.f.sync_all()?;
        let link = |to: &Path| crate::read::give_name(&self.f, to);
        let taken = |e: std::io::Error| if e.kind() == std::io::ErrorKind::AlreadyExists {
            Error::new("exists", format!("{} appeared while packing", self.dest.display())).fix("choose another name with -o; if it is an archive, --force replaces it") } else { io_at(&self.dest)(e) };
        let rename = |t: &Path| fs::rename(t, &self.dest).map_err(|e| { let _ = fs::remove_file(t); io_at(&self.dest)(e) });
        // it may have changed since; and nobody may be adding to what is replaced, for they would be told that all went well
        let _held = match &self.swap {
            Some(old) => { if !crate::read::still(old, &self.dest) { return Err(Error::new("busy", format!("{} was replaced or removed meanwhile, and was left alone", self.dest.display())).fix("try again")) } None }
            None if self.force => { may_replace(&self.dest)?; let h = if fs::symlink_metadata(&self.dest).is_ok() { Some(crate::read::hold(&self.dest, false, libc::LOCK_EX)?) } else { None }; may_replace(&self.dest)?; h }
            None => None,
        };
        match (self.tmp.take(), self.force) {
            (t, _) if self.swap.is_some() => {
                let r = match &t { Some(t) => { mark(&self.f, t, true); take_place(&self.f, t, &self.dest, true) } None => Self::beside(&self.dest, |t| { mark(&self.f, t, true); take_place(&self.f, t, &self.dest, false) }).map(|_| ()) };
                r.map_err(|e| { if let Some(t) = &t { let _ = fs::remove_file(t); } io_at(&self.dest)(e) })?
            }
            (None, false) => link(&self.dest).map_err(taken)?,
            (None, true) => { let (t, ()) = Self::beside(&self.dest, link).map_err(io_at(&self.dest))?; rename(&t)? }
            (Some(t), true) => rename(&t)?,
            (Some(t), false) => { use crate::read::{place, place_by_hand}; // not every file system has hard links
                let r = place(&t, &self.dest).or_else(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { Err(e) } else { place_by_hand(&t, &self.dest) }).map_err(taken); if r.is_err() { let _ = fs::remove_file(&t); } r? }
        }
        if let Some(d) = self.dest.parent() { if let Ok(d) = File::open(if d.as_os_str().is_empty() { Path::new(".") } else { d }) { let _ = d.sync_all(); } }
        Ok(())
    }
}
impl Drop for Out { fn drop(&mut self) { if let Some(t) = &self.tmp { let _ = fs::remove_file(t); } } }

/// Gives the finished file `f` the name `t` (`named`: it has it already) and then that of the archive `dest`, which it replaces: Linux cannot do that in one step. A `glass` killed between
/// the two would leave `t` behind. So a child process does both, in a group of its own: who kills this one does not reach it, and it is done after some microseconds. It inherits the lock.
fn take_place(f: &File, t: &Path, dest: &Path, named: bool) -> std::io::Result<()> {
    use std::{ffi::CString, os::fd::AsRawFd}; let errno = || std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO); let id = |m: fs::Metadata| (m.dev(), m.ino());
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
    if e == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(e)) }
}
/// The mark of a file that is to replace an archive, for the time before it does. The name `A.glass.partial-123` proves nothing, for it may be the user's.
const MARK: &std::ffi::CStr = c"user.glass.compact";
/// `whole`: the file is complete, so a change of its size or time was somebody else's.
fn mark_of(m: &fs::Metadata, name: &Path, whole: bool) -> Vec<u8> {
    let mut v = format!("inode {}", m.ino()); if whole { v += &format!(", {} bytes, time {}.{:09}", m.len(), m.mtime(), m.mtime_nsec()) } v += ", named "; let mut v = v.into_bytes(); v.extend_from_slice(name.file_name().unwrap_or_default().as_bytes()); v
}
/// Some file systems keep no attributes: then nothing proves that it is ours, and it is never deleted.
fn mark(f: &File, name: &Path, whole: bool) { use std::os::fd::AsRawFd; if let Ok(m) = f.metadata() { let v = mark_of(&m, name, whole); unsafe { libc::fsetxattr(f.as_raw_fd(), MARK.as_ptr(), v.as_ptr().cast(), v.len(), 0) }; } }
fn marked(p: &Path) -> bool {
    use std::os::fd::AsRawFd; let Ok(f) = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p) else { return false }; let Ok(m) = f.metadata() else { return false };
    let mut b = vec![0u8; 1024]; let n = unsafe { libc::fgetxattr(f.as_raw_fd(), MARK.as_ptr(), b.as_mut_ptr().cast(), b.len()) }; if n <= 0 || !m.is_file() || m.uid() != unsafe { libc::geteuid() } { return false } b.truncate(n as usize);
    [true, false].iter().any(|&w| b == mark_of(&m, p, w)) && fs::symlink_metadata(p).is_ok_and(|x| (x.dev(), x.ino()) == (m.dev(), m.ino()))
}
/// Files beside the locked archive `dest` that a killed `compact` may have left. `delete`: those that are ours for certain. Returns what to say.
pub(crate) fn left_beside(dest: &Path, delete: bool) -> Vec<String> {
    let name = dest.file_name().unwrap_or_default().as_bytes(); let mut start = name[..name.len().min(200)].to_vec(); start.extend_from_slice(b".partial-"); let mut said = vec![];
    let dir = match dest.parent() { Some(p) if !p.as_os_str().is_empty() => p, _ => Path::new(".") };
    let mut v: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().as_bytes().strip_prefix(&start[..]).is_some_and(|r| r.first().is_some_and(|c| c.is_ascii_digit()) && r.iter().all(|c| c.is_ascii_digit() || *c == b'-')) && e.file_type().is_ok_and(|t| t.is_file())).map(|e| dest.with_file_name(e.file_name())).collect(); v.sort();
    for p in v {
        let ours = marked(&p); if ours && delete && fs::remove_file(&p).is_ok() { said.push(format!("{} was left by an interrupted compact, and was deleted", p.display())); continue }
        said.push(if ours { format!("{} was left by an interrupted compact; one without -o deletes it", p.display()) } else { format!("{} is there, and stays: a glasspack that was killed may have left it, but nothing proves that; if no glasspack is running and you do not need it, delete it", p.display()) });
    }
    if said.len() > 10 { let n = said.len() - 9; said.truncate(9); said.push(format!("and {n} more files with such names")) } said
}

/// Extended attributes, an access list among them. False: not all of them.
fn copy_attributes(from: &File, to: &File) -> bool {
    use std::os::fd::AsRawFd; let (a, b) = (from.as_raw_fd(), to.as_raw_fd()); let mut names = vec![0u8; 64 << 10]; let mut value = names.clone(); // the most the system allows
    let n = unsafe { libc::flistxattr(a, names.as_mut_ptr().cast(), names.len()) }; if n < 0 { return std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOTSUP) }
    names[..n as usize].split_inclusive(|&c| c == 0).filter(|x| x.starts_with(b"user.") && *x != MARK.to_bytes_with_nul() || x.starts_with(b"system.posix_acl")).fold(true, |ok, x| unsafe {
        let v = libc::fgetxattr(a, x.as_ptr().cast(), value.as_mut_ptr().cast(), value.len()); ok & (v >= 0 && libc::fsetxattr(b, x.as_ptr().cast(), value.as_ptr().cast(), v as usize, 0) == 0)
    })
}
/// Does it lie somewhere in the folder `root`?
fn inside(dest: &Path, root: &Path) -> bool {
    let up = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")); matches!((up.canonicalize(), root.canonicalize()), (Ok(d), Ok(r)) if d.starts_with(&r))
}
/// Does it begin like an archive, whole or not?
fn is_archive(p: &Path) -> bool { fs::metadata(p).is_ok_and(|m| m.is_file()) && File::open(p).is_ok_and(|f| like_archive(&f).unwrap_or(false)) }
/// May `--force` put the archive in the place of what has its name? Of an archive, or of an empty file: nothing else is made again by packing.
fn may_replace(p: &Path) -> Result<()> {
    let m = match fs::symlink_metadata(p) { Ok(m) => m, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()), Err(e) => return Err(io_at(p)(e)) };
    let no = |why: String| Error::new("exists", format!("{} {why}; --force replaces only archives, and nothing was changed", p.display())).fix("choose another name with -o, or move it away first");
    if m.is_symlink() { let e = no("is a link".into()); return Err(match fs::canonicalize(p) { Ok(t) if is_archive(&t) => e.fix(format!("to replace the archive it leads to: -o {}   or choose another name", shell(&t))), _ => e }) }
    if !m.is_file() { return Err(no("is a device, a pipe or a socket".into())) } if m.len() == 0 { return Ok(()) }
    match File::open(p).and_then(|f| like_archive(&f)) { Ok(true) => Ok(()), Ok(false) => Err(no("is not a glasspack archive".into())), Err(e) => Err(no(format!("cannot be read, so it may be something else than an archive ({e})"))) }
}

/// Input work unit: either several small files or a stretch of a large one, up to `SEGMENT` bytes.
pub const SEGMENT: usize = 1 << 20;
struct Segment { files: Range<usize>, off: u64, len: usize }
fn segments(files: &[Item]) -> Vec<Segment> {
    let mut v: Vec<Segment> = vec![];
    for (i, f) in files.iter().enumerate() {
        if f.size > SEGMENT as u64 {
            let mut off = 0; while off < f.size { let len = (f.size - off).min(SEGMENT as u64) as usize; v.push(Segment { files: i..i + 1, off, len }); off += len as u64 }
        } else {
            match v.last_mut() {
                Some(s) if s.off == 0 && s.len + f.size as usize <= SEGMENT && s.files.len() < 4096 && files[s.files.start].size <= SEGMENT as u64 => { s.files.end = i + 1; s.len += f.size as usize }
                _ => v.push(Segment { files: i..i + 1, off: 0, len: f.size as usize }),
            }
        }
    }
    v
}

/// One file's share of a segment.
struct Part { file: usize, class: Class, data: Range<usize>, chunks: Range<usize>, crc: u32, first: bool, last: bool, problem: Option<Problem> }
/// `Changed`: all bytes were read, but the file is not as it was when it was listed. `Broken`: reading stopped, and why.
enum Problem { Unreadable(String), Broken(String), Changed }
fn unread(e: &std::io::Error, all: bool) -> Problem { if all { Problem::Unreadable(e.to_string()) } else { Problem::Broken(format!("could not be read to its end: {e}")) } }
#[derive(Default)]
struct Read { data: Vec<u8>, chunks: Vec<Chunk>, parts: Vec<Part> }

fn read_segment(s: &Scan, g: &Segment, mut r: Read) -> Read {
    r.data.clear(); r.chunks.clear(); r.parts.clear();
    r.data.reserve_exact(SEGMENT);
    for i in g.files.clone() {
        let f = &s.items[i]; let at = r.data.len();
        let want = if g.files.len() == 1 { g.len } else { f.size as usize };
        let (first, last) = (g.off == 0, g.off + want as u64 >= f.size);
        let mut problem = None;
        let p = s.real(f);
        let opened; let file = match s.given(f) { Some(g) => Ok(g), None => { opened = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&p); opened.as_ref() } };
        match file {
            Err(e) => problem = Some(unread(e, first)),
            Ok(h) => {
                r.data.resize(at + want, 0); let mut n = 0;
                while n < want {
                    match h.read_at(&mut r.data[at + n..], g.off + n as u64) {
                        Ok(0) => break, Ok(k) => n += k,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) => { problem = Some(unread(&e, first && n == 0)); break }
                    }
                }
                r.data.truncate(at + n);
                // looked at after every stretch, for the stretches of a file are not read in order
                let same = || h.metadata().is_ok_and(|m| m.len() == f.size && (m.mtime(), m.mtime_nsec() as u32) == (f.meta.mtime, f.meta.nanos));
                if problem.is_none() { problem = if n < want { Some(Problem::Broken("became shorter while it was being read".into())) } else if !same() { Some(Problem::Changed) } else { None } }
                // some systems (/proc, mounted clouds) give 0 for files whose size they do not know
                if f.size == 0 && problem.is_none() { match h.read_at(&mut [0], 0) { Ok(0) => {} Ok(_) => problem = Some(Problem::Broken("has something in it, though the system says that it is empty".into())), Err(e) => problem = Some(unread(&e, true)) } }
            }
        }
        let d = &r.data[at..]; let c = r.chunks.len(); chunk::split(d, &mut r.chunks);
        r.parts.push(Part { file: i, class: if first { split::classify(d) } else { Class::Text }, data: at..at + d.len(), chunks: c..r.chunks.len(), crc: crc32fast::hash(d), first, last, problem });
    }
    r
}

/// `rows`: lines that have ended. `starts`: where files begin.
struct Open { id: u32, data: Vec<u8>, breaks: Vec<u32>, starts: Vec<u32>, rows: u32 }
impl Open { fn at_line_start(&self) -> bool { matches!(self.data.last(), None | Some(b'\n')) || self.breaks.last() == Some(&(self.data.len() as u32)) } }
/// Buffers to use again: mapping memory is slow when many threads do it. There are never more than were in use at once.
#[derive(Default)]
struct Spare { reads: Vec<Read>, blocks: Vec<Vec<u8>> }
struct Raw { id: u32, class: Class, data: Vec<u8>, breaks: Vec<u32>, starts: Vec<u32> }
struct Packed { id: u32, class: Class, raw: u32, bytes: Vec<u8>, hash: u64 }

/// A stretch of input that already exists in the archive.
#[derive(Clone, Copy)]
struct Run { at: usize, len: u32, lines: u32, from: Place, chunks: (usize, usize) }

/// Removes repeats and fills blocks. Runs on one thread at a time, in input order.
struct Assembler { gate: Gate, block: usize, table: Table, budget: usize, lanes: [Option<Open>; CLASSES], next_id: u32, index: IndexWriter, class: Class, size: u64, crc: crc32fast::Hasher, cut_short: bool, changed: bool, begins: bool, repeated: u64, warnings: Vec<String>, doubts: Vec<Doubt>, /** Files that could not be read, and their bytes. */ lost: (usize, u64), spare: Vec<Vec<u8>> }

impl Assembler {
    fn close(&mut self, out: &mut Vec<Raw>) {
        if let Some(o) = self.lanes[self.class.id() as usize].take() { out.push(Raw { id: o.id, class: self.class, data: o.data, breaks: o.breaks, starts: o.starts }) }
    }
    /// Marks the end of the last new piece if it stops in the middle of a line.
    fn end_piece(&mut self) {
        if let (Some(p), Some(o)) = (self.index.held(), &mut self.lanes[self.class.id() as usize]) {
            if !p.repeat && p.block == o.id && self.class != Class::Binary && !o.at_line_start() { o.breaks.push(o.data.len() as u32); o.rows += 1 }
        }
    }
    /// Stores new bytes. `d` is one chunk.
    fn literal(&mut self, mut d: &[u8], c: &Chunk, out: &mut Vec<Raw>) {
        let lane = self.class.id() as usize; let mut whole = true; let most = self.class.block(self.block);
        while !d.is_empty() {
            if self.lanes[lane].as_ref().is_some_and(|o| {
                let room = most - o.data.len(); // full, or the chunk would be cut although it can start on a fresh line
                room == 0 || o.breaks.len() >= self.block / 16 || (d.len() > room && self.class != Class::Binary && o.at_line_start())
            }) { self.close(out) }
            let id = self.next_id;
            let o = self.lanes[lane].get_or_insert_with(|| { self.next_id += 1; Open { id, data: self.spare.pop().unwrap_or_else(|| Vec::with_capacity(self.block)), breaks: vec![], starts: vec![], rows: 0 } });
            let room = most - o.data.len();
            let n = if d.len() <= room { d.len() } else if self.class == Class::Binary { room } else { memchr::memrchr(b'\n', &d[..room]).map_or(room, |k| k + 1) };
            whole &= n == d.len();
            let from = Place { block: o.id, off: o.data.len() as u32, row: o.rows, mid: !o.at_line_start() };
            if std::mem::take(&mut self.begins) && matches!(self.class, Class::Delimited(_)) { o.starts.push(from.off) }
            o.data.extend_from_slice(&d[..n]);
            let lines = if whole { c.lines } else { memchr::memchr_iter(b'\n', &d[..n]).count() as u32 };
            o.rows += lines;
            self.index.piece(self.class, Piece { block: from.block, off: from.off, len: n as u32, lines, row: from.row, mid: from.mid, open: d[n - 1] != b'\n', repeat: false });
            if whole { self.table.put(c.hash, from) } else if n < d.len() { self.close(out) }
            d = &d[n..];
        }
    }
    fn end_run(&mut self, r: &mut Option<Run>, x: &Read, out: &mut Vec<Raw>) {
        let Some(r) = r.take() else { return };
        let near = self.lanes[self.class.id() as usize].as_ref().is_some_and(|o| o.id == r.from.block);
        let mut min = if near { self.gate.near } else { self.gate.far };
        if self.index.memory() > self.budget { min = min.max(64 << 10) } // the index has used its share of memory: only worthwhile repeats
        let joins = matches!(self.index.held(), Some(p) if p.repeat && p.block == r.from.block && p.off + p.len == r.from.off && p.open == r.from.mid);
        if r.len >= min || joins {
            self.end_piece(); self.begins = false;
            let open = x.data[r.at + r.len as usize - 1] != b'\n';
            self.index.piece(self.class, Piece { block: r.from.block, off: r.from.off, len: r.len, lines: r.lines, row: r.from.row, mid: r.from.mid, open, repeat: true }); self.repeated += r.len as u64;
        } else {
            let mut at = r.at;
            for c in &x.chunks[r.chunks.0..r.chunks.1] { self.literal(&x.data[at..at + c.len as usize], c, out); at += c.len as usize }
        }
    }
    fn assemble(&mut self, s: &Scan, x: &Read, out: &mut Vec<Raw>) {
        for p in &x.parts {
            let f = &s.items[p.file]; let name = || String::from_utf8_lossy(s.path(f)).into_owned();
            if p.first { self.class = p.class; self.size = 0; self.crc = crc32fast::Hasher::new(); self.cut_short = false; self.changed = false; self.begins = true }
            let gap = self.cut_short; // after a gap in a file nothing more of it can be used
            match &p.problem {
                Some(Problem::Unreadable(e)) => { self.warnings.push(format!("skipped {}: {e}", name())); self.doubts.push(Doubt { name: s.path(f).to_vec(), read: None }); self.cut_short = true; self.size = u64::MAX; self.lost.0 += 1; self.lost.1 += f.size }
                Some(Problem::Broken(e)) if !self.cut_short => { self.warnings.push(format!("{} {e}; the archive has the part before that", name())); self.doubts.push(Doubt { name: s.path(f).to_vec(), read: None }); self.cut_short = true }
                Some(Problem::Changed) if !self.cut_short && !self.changed => { self.warnings.push(format!("{} changed while it was being read; the archive has what was read", name())); self.changed = true }
                _ => {}
            }
            if self.size == u64::MAX { continue }
            if !gap {
                self.size += p.data.len() as u64;
                self.crc.combine(&crc32fast::Hasher::new_with_initial_len(p.crc, p.data.len() as u64));
                // do not spread a small file over two blocks when the first is nearly full
                if p.first && p.last && p.data.len() <= self.block / 16 && self.lanes[self.class.id() as usize].as_ref().is_some_and(|o| self.class.block(self.block) - o.data.len() < p.data.len()) { self.close(out) }
                let (mut at, mut run) = (p.data.start, None::<Run>);
                for i in p.chunks.clone() {
                    let c = &x.chunks[i];
                    match self.table.get(c.hash) {
                        Some(from) => match &mut run {
                            // where a file ended without a line end, the block has a line end that is not in the data: no piece may run over it
                            Some(r) if r.from.block == from.block && r.from.off + r.len == from.off && from.mid == (x.data[at - 1] != b'\n') => { r.len += c.len; r.lines += c.lines; r.chunks.1 = i + 1 }
                            _ => { self.end_run(&mut run, x, out); run = Some(Run { at, len: c.len, lines: c.lines, from, chunks: (i, i + 1) }) }
                        },
                        None => { self.end_run(&mut run, x, out); self.literal(&x.data[at..at + c.len as usize], c, out) }
                    }
                    at += c.len as usize;
                }
                self.end_run(&mut run, x, out);
            }
            if p.last && self.changed && !self.cut_short { self.doubts.push(Doubt { name: s.path(f).to_vec(), read: Some((self.size, self.crc.clone().finalize())) }) }
            if p.last { self.end_piece(); self.index.file(s.path(f), self.class, f.meta, self.size, self.crc.clone().finalize()) }
        }
    }
}

/// Experiment: when each task ran. Printed with GLASS_TRACE=1.
#[cfg(feature = "experimental")]
mod trace {
    use std::{sync::{Mutex, OnceLock}, time::Instant};
    static T0: OnceLock<Instant> = OnceLock::new();
    static LOG: Mutex<Vec<(&'static str, f64, f64)>> = Mutex::new(vec![]);
    pub fn now() -> f64 { T0.get_or_init(Instant::now).elapsed().as_secs_f64() * 1e3 }
    pub fn add(k: &'static str, began: f64) { let n = now(); LOG.lock().unwrap().push((k, began, n)) }
    pub fn print() {
        if std::env::var_os("GLASS_TRACE").is_none() { return }
        for k in ["scan", "setup", "read", "assemble", "pack", "write", "index", "sync"] {
            let v: Vec<_> = LOG.lock().unwrap().iter().filter(|x| x.0 == k).copied().collect(); if v.is_empty() { continue }
            eprintln!("{k:9} n {:5}  sum {:7.1} ms  longest {:6.1}  from {:6.1} to {:6.1}", v.len(), v.iter().map(|x| x.2 - x.1).sum::<f64>(), v.iter().map(|x| x.2 - x.1).fold(0., f64::max), v.iter().map(|x| x.1).fold(1e9, f64::min), v.iter().map(|x| x.2).fold(0., f64::max));
        }
    }
}

/// `old`: it writes after the end of an archive.
struct Writer { f: File, at: u64, blocks: Vec<Option<Block>>, backend: u8, old: bool }
#[derive(Default)]
struct State {
    next_read: usize, live_segments: usize, read: HashMap<usize, Read>,
    next_assemble: usize, assembler: Option<Assembler>,
    queue: VecDeque<(usize, Raw)>, queued: usize, live_blocks: usize, all_queued: bool,
    done: HashMap<usize, Packed>, next_write: usize, writer: Option<Writer>, shaped: u64, error: Option<Error>, spare: Spare, calls: Vec<Call>, last_call: u64, used_idle: usize,
}
/// A thread asks for help with its block. `open`: how many may still come. `busy`: how many are at it.
struct Call { id: u64, help: *const (dyn Fn(&mut Worker) + Sync), open: usize, busy: usize, failed: bool }
// SAFETY: `help` may be called from any thread (`Sync`), and `share` keeps it alive while anybody is busy with it.
unsafe impl Send for Call {}

/// The threads that pack, and what they share.
struct Pool { m: Mutex<State>, cv: Condvar, threads: usize }
impl Pool {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> { self.m.lock().unwrap_or_else(|p| p.into_inner()) }
    /// Nobody else may come; waits for those who are at it. True: one of them failed.
    fn close(&self, id: u64) -> bool {
        let mut st = self.lock();
        loop {
            let i = st.calls.iter().position(|c| c.id == id).expect("only this ends a call"); st.calls[i].open = 0;
            if st.calls[i].busy == 0 { return st.calls.swap_remove(i).failed } st = self.cv.wait(st).unwrap_or_else(|p| p.into_inner());
        }
    }
}
impl Crew for Pool {
    fn many(&self) -> bool { self.threads > 1 }
    fn share(&self, most: usize, help: &(dyn Fn(&mut Worker) + Sync), own: &mut dyn FnMut()) -> Result<()> {
        // SAFETY: only the lifetime changes. Whatever happens in `own`, `close` comes before the end of this function, and after it nobody uses `help`.
        let help: *const (dyn Fn(&mut Worker) + Sync) = unsafe { std::mem::transmute(help as *const (dyn Fn(&mut Worker) + Sync + '_)) };
        let id = { let mut st = self.lock(); st.last_call += 1; let id = st.last_call; st.calls.push(Call { id, help, open: most.min(self.threads - 1), busy: 0, failed: false }); id }; self.cv.notify_all();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(own)); let failed = self.close(id);
        if let Err(p) = r { std::panic::resume_unwind(p) } if failed { return Err(Error::new("bug", "a packing thread failed; no archive was written")) } Ok(())
    }
}
enum Task { Write(Writer, Packed), Assemble(Assembler, Read), Pack(usize, Raw), Read(usize, Read) }

fn work(scan: &Scan, segs: &[Segment], plan: &Plan, backend: &Backend, pool: &Pool) -> Result<()> {
    let (m, cv) = (&pool.m, &pool.cv); let mut w = Worker::new(backend)?;
    let mut st = m.lock().unwrap();
    loop {
        let task = loop {
            if st.error.is_some() || (st.all_queued && st.next_write == st.queued) { st.shaped += w.shaped; return Ok(()) }
            let n = st.next_write;
            if st.writer.is_some() && st.done.contains_key(&n) { let p = st.done.remove(&n).unwrap(); break Task::Write(st.writer.take().unwrap(), p) }
            let n = st.next_assemble;
            if st.live_blocks <= plan.flight && st.assembler.is_some() && st.read.contains_key(&n) { let r = st.read.remove(&n).unwrap(); let mut a = st.assembler.take().unwrap(); a.spare.append(&mut st.spare.blocks); break Task::Assemble(a, r) }
            // with more in flight than threads, reading comes first while few blocks wait: the one thread that assembles must not run dry
            if plan.flight > plan.threads && st.queue.len() < 4 && st.next_read < segs.len() && st.live_segments <= plan.flight { st.next_read += 1; st.live_segments += 1; let r = st.spare.reads.pop().unwrap_or_default(); break Task::Read(st.next_read - 1, r) }
            if let Some((n, b)) = st.queue.pop_front() { break Task::Pack(n, b) }
            if st.next_read < segs.len() && st.live_segments <= plan.flight { st.next_read += 1; st.live_segments += 1; let r = st.spare.reads.pop().unwrap_or_default(); break Task::Read(st.next_read - 1, r) }
            // those who have packed come first: they have their tools already, the others get some just for this
            let used = w.used(); let others = st.used_idle > 0 && !used;
            if let Some(c) = st.calls.iter_mut().find(|c| c.open > 0 && !others) {
                c.open -= 1; c.busy += 1; let (id, help, more) = (c.id, c.help, c.open > 0); if more && st.used_idle == 0 { cv.notify_all() } drop(st);
                // SAFETY: this call is counted as busy, so `share` is still waiting
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { (*help)(&mut w) }));
                st = pool.lock(); let c = st.calls.iter_mut().find(|c| c.id == id).expect("a call stays while somebody is busy with it"); c.busy -= 1; c.failed |= r.is_err();
                cv.notify_all(); if let Err(p) = r { drop(st); std::panic::resume_unwind(p) }
                if !used { drop(st); w = Worker::new(backend)?; st = pool.lock() } continue
            }
            st.used_idle += used as usize; st = cv.wait(st).unwrap(); st.used_idle -= used as usize;
        };
        drop(st);
        #[cfg(feature = "experimental")] let (kind, began) = (match &task { Task::Write(..) => "write", Task::Assemble(..) => "assemble", Task::Pack(..) => "pack", Task::Read(..) => "read" }, trace::now());
        match task {
            Task::Read(n, r) => { let r = read_segment(scan, &segs[n], r); st = m.lock().unwrap(); st.read.insert(n, r); }
            Task::Assemble(mut a, r) => {
                let mut out = vec![]; let before = a.repeated; a.assemble(scan, &r, &mut out); progress::add(a.repeated - before);
                st = m.lock().unwrap(); st.spare.reads.push(r); st.next_assemble += 1; st.live_segments -= 1;
                let end = st.next_assemble == segs.len();
                if end { for l in 0..CLASSES as u8 { a.class = Class::from_id(l)?; a.close(&mut out) } }
                for b in out { let n = st.queued; st.queued += 1; st.live_blocks += 1; st.queue.push_back((n, b)) }
                st.assembler = Some(a); st.all_queued = end;
            }
            Task::Pack(n, b) => {
                let mut bytes = vec![];
                w.pack_with(Input { data: &b.data, breaks: &b.breaks, starts: &b.starts, class: b.class, sample: false }, &mut bytes, pool)?;
                bytes.shrink_to_fit();
                let p = Packed { id: b.id, class: b.class, raw: b.data.len() as u32, hash: xxh3_64(&bytes), bytes };
                let mut data = b.data; data.clear();
                st = m.lock().unwrap(); st.done.insert(n, p); st.spare.blocks.push(data);
            }
            Task::Write(mut o, p) => {
                if o.old { let n = crate::format::apart(&crate::format::tail(&o.f, o.at)?, o.at, &p.bytes); o.f.write_all(&vec![0; n as usize])?; o.at += n }
                o.f.write_all(&p.bytes)?;
                if o.blocks.len() <= p.id as usize { o.blocks.resize(p.id as usize + 1, None) }
                o.blocks[p.id as usize] = Some(Block { off: o.at, len: p.bytes.len() as u32, raw: p.raw, class: p.class, backend: o.backend, hash: p.hash }); o.at += p.bytes.len() as u64; progress::add(p.raw as u64);
                drop(p);
                st = m.lock().unwrap(); st.writer = Some(o); st.next_write += 1; st.live_blocks -= 1;
            }
        }
        #[cfg(feature = "experimental")] trace::add(kind, began);
        cv.notify_all();
    }
}

/// Where packing starts: an empty file, or the end of an archive (see `add`). `backend`: its number in the archive.
pub struct Start { pub f: File, pub backend: u8, pub at: u64, pub blocks: Vec<Block>, pub index: IndexWriter, pub table: Table }
/// A file that may not be in the archive as it is on the disk. `read`: how much was read and its checksum; None: not all could be read.
pub struct Doubt { pub name: Vec<u8>, pub read: Option<(u64, u32)> }
/// All blocks are written; the index is not.
pub struct Filled { pub f: File, pub at: u64, pub blocks: Vec<Block>, pub index: IndexWriter, pub repeated: u64, pub shaped: u64, pub warnings: Vec<String>, pub doubts: Vec<Doubt>, pub lost: (usize, u64) }

/// Packs everything in `scan` into blocks written from `start` on.
pub fn fill(scan: &Scan, plan: &Plan, backend: &Backend, gate: Gate, start: Start) -> Result<Filled> {
    let segs = segments(&scan.items[..scan.files]); progress::begin("packed", scan.bytes);
    let assembler = Assembler { gate, block: backend.block, table: start.table, budget: plan.pieces + start.index.memory(), lanes: Default::default(), next_id: start.blocks.len() as u32, index: start.index, class: Class::Text, size: 0,
        crc: crc32fast::Hasher::new(), cut_short: false, changed: false, begins: false, repeated: 0, warnings: scan.skipped.iter().map(|s| format!("skipped {s}")).collect(), doubts: vec![], lost: (0, 0), spare: vec![] };
    let pool = Pool { threads: plan.threads, cv: Condvar::new(), m: Mutex::new(State { assembler: Some(assembler), writer: Some(Writer { f: start.f, at: start.at, blocks: start.blocks.into_iter().map(Some).collect(), backend: start.backend, old: start.at > HEADER.len() as u64 }), all_queued: segs.is_empty(), ..Default::default() }) };
    team(plan.threads, || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(scan, &segs, plan, backend, &pool)));
        let e = match r { Ok(Ok(())) => return pool.cv.notify_all(), Ok(Err(e)) => e, Err(_) => Error::new("bug", "a packing thread failed; no archive was written") };
        pool.lock().error.get_or_insert(e); pool.cv.notify_all();
    });
    let st = pool.m.into_inner().unwrap_or_else(|p| p.into_inner());
    if let Some(e) = st.error { return Err(e) }
    let (Some(mut a), Some(w)) = (st.assembler, st.writer) else { return Err(Error::new("bug", "packing did not finish")) };
    drop(a.table);
    for i in &scan.items[scan.files..] {
        let p = scan.path(i);
        match i.kind {
            Kind::Link => match fs::read_link(scan.real(i)) { Ok(t) => a.index.link(p, i.meta, t.as_os_str().as_bytes()), Err(e) => { a.warnings.push(format!("skipped {}: {e}", String::from_utf8_lossy(p))); a.doubts.push(Doubt { name: p.to_vec(), read: None }) } },
            _ => a.index.dir(p, i.meta),
        }
    }
    let blocks = w.blocks.into_iter().map(|b| b.ok_or_else(|| Error::new("bug", "a block was not written"))).collect::<Result<_>>()?;
    Ok(Filled { f: w.f, at: w.at, blocks, index: a.index, repeated: a.repeated, shaped: st.shaped, warnings: a.warnings, doubts: a.doubts, lost: a.lost })
}

/// With `--force`: an archive that has files which could not be read now is not replaced by one without them. Returns what to say about those that only the old one has.
fn keep_better(dest: &Path, scan: &Scan, doubts: &[Doubt], memory: usize) -> Result<Vec<String>> {
    let lost: HashSet<&[u8]> = doubts.iter().filter(|d| d.read.is_none()).map(|d| &d.name[..]).chain(scan.unread.iter().map(|x| &x[..])).collect();
    let new: HashSet<&[u8]> = scan.items.iter().map(|i| scan.path(i)).collect(); let here = |p: &[u8]| scan.leave.as_ref().is_some_and(|l| l.out(p, false)) && scan.on_disk(p); // left out, but not lost
    replaced(dest, &lost, &|p| new.contains(p) || here(p), if lost.is_empty() { (memory / 2).saturating_sub(scan.memory()) } else { memory }, memory) // for a note only what is left
}
/// What is lost with the archive that `--force` replaces: names for which `has` is false. An error if it has one of `unread`, or if nobody can tell.
pub fn replaced(dest: &Path, unread: &HashSet<&[u8]>, has: &dyn Fn(&[u8]) -> bool, room: usize, memory: usize) -> Result<Vec<String>> {
    if fs::symlink_metadata(dest).is_err() || !is_archive(dest) { return Ok(vec![]) } // nothing to lose
    let stays = |why: String| Error::new("unreadable", format!("{why}; that archive was not replaced")).fix("make it readable, or give the new archive another name with -o");
    let some = || format!("{} could not be read now", if unread.len() == 1 { String::from_utf8_lossy(unread.iter().next().unwrap()).into_owned() } else { format!("{} files", unread.len()) });
    let old = match crate::read::Archive::open(dest, room) { Ok(a) => a, Err(e) if matches!(e.code, "io" | "memory") && !unread.is_empty() => return Err(e),
        Err(e) if !unread.is_empty() => return Err(stays(format!("{}, and whether {} has {} cannot be known ({})", some(), dest.display(), if unread.len() == 1 { "it" } else { "them" }, e.msg))),
        Err(e) => return Ok(vec![format!("what was in the archive that was replaced is not known, for it could not be read: {}", e.msg)]) };
    let ix = &old.index; if !unread.is_empty() { for e in &ix.entries {
        let mut p = ix.path(e);
        loop {
            if unread.contains(p) { return Err(stays(format!("{} is in {}, but cannot be read now", String::from_utf8_lossy(ix.path(e)), dest.display()))) }
            match memchr::memrchr(b'/', p) { Some(k) => p = &p[..k], None => break }
        }
    } }
    let end = (old.torn > 0).then(|| crate::add::end_of(&old, memory)); if let (Some(t), false) = (&end, unread.is_empty()) { return Err(stays(format!("{}, and the end of {} is not complete: {t}", some(), dest.display()))) }
    let gone: Vec<&[u8]> = ix.entries.iter().filter(|e| e.kind != Kind::Dir).map(|e| ix.path(e)).filter(|p| !has(p)).collect();
    let mut notes = vec![]; if let Some(p) = gone.first() { let p = String::from_utf8_lossy(p); notes.push(if gone.len() == 1 { format!("{p} was only in the archive that was replaced, and is not in this one") } else { format!("{} files were only in the archive that was replaced, and are not in this one, {p} among them", gone.len()) }) }
    if let Some(t) = end { notes.push(format!("the end of the archive that was replaced was not complete; {t}")) } Ok(notes)
}

/// Also returns the list of what was packed.
pub fn pack(root: &Path, dest: &Path, o: &Options) -> Result<(Report, Scan)> {
    let folder = fs::metadata(root).map_err(io_at(root))?;
    if !folder.is_dir() { return Err(Error::new("not-a-folder", format!("{} is not a folder", root.display())).fix("give the folder that holds the file")) }
    let out = Out::create(dest, &[root.into()], &[folder.clone()], o.force, &again(dest, &format!("{}/.{}", shell(root).trim_end_matches('/'), names::typed(&o.exclude)), o.deletes))?;
    let roots = vec![Root::contents(root)]; let leave = Leave::new(&o.exclude, &roots, None)?; write(out, roots, leave, Some(folder.mode()), dest, o, false)
}
/// Packs files and folders, each under its last name, and the standard input for `-` under the name `stdin`.
pub fn pack_all(paths: &[PathBuf], stdin: Option<&[u8]>, dest: &Path, o: &Options) -> Result<(Report, Scan)> {
    let (mut metas, mut roots) = (vec![], vec![]); let to = fs::metadata(dest).ok().map(|m| (m.dev(), m.ino()));
    for p in paths { if input::is_stdin(p) { continue }
        let m = match fs::metadata(p) { Ok(m) => m, Err(e) => fs::symlink_metadata(p).map_err(|_| io_at(p)(e))? }; // a link to nothing goes in as a link
        if !m.is_dir() && !m.is_file() && !m.is_symlink() { return Err(Error::new("not-a-file", format!("{} is a pipe or a device", p.display())).fix("to pack what a program writes: PROGRAM | glass pack - --name NAME -o ARCHIVE")) }
        if m.is_file() && to == Some((m.dev(), m.ino())) { return Err(Error::new("exists", format!("{} is one of the files to be packed", dest.display())).fix("choose another name with -o")) }
        if fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) { File::open(p).map_err(io_at(p))?; } metas.push(m);
    }
    for p in paths { if !input::is_stdin(p) { roots.push(crate::add::root(p, b"", None)?) } }
    let more = if paths.len() > 3 { "PATH... --force".into() } else { paths.iter().map(|p| if input::is_stdin(p) { format!("- --name {}", shell(Path::new(std::ffi::OsStr::from_bytes(stdin.unwrap_or(b"NAME"))))) } else { on_disk(p) }).collect::<Vec<_>>().join(" ") + " --force" } + &names::typed(&o.exclude); let leave = Leave::new(&o.exclude, &roots, stdin)?;
    if let Some(m) = stdin.and_then(|_| fs::metadata("/dev/stdin").ok()).filter(|m| m.is_file()) { metas.push(m) }
    let folders: Vec<PathBuf> = paths.iter().filter(|p| !input::is_stdin(p) && p.is_dir()).cloned().collect(); let out = Out::create(dest, &folders, &metas, o.force, &again(dest, &more, o.deletes))?;
    if let Some(name) = stdin { // a limit that is too small is told before anything is read
        let least = plan::least(&o.backend, 1, name.len() + 200, 0, 0); if least > o.limits.memory { return Err(plan::too_small(least as u64, "one thread does not fit")) }
        roots.push(input::root(&input::take(dest)?, b"", name));
    }
    let (mut r, s) = write(out, roots, leave, None, dest, o, true)?; r.notes.extend(input::links(paths, b"", s.leave.as_ref())); Ok((r, s))
}
/// What to do if the archive is there: `more`: what to type to add what is new.
fn again(dest: &Path, more: &str, deletes: bool) -> String {
    let a = on_disk(dest); if deletes { return format!("to add what is new to it: glass add {a} {more} --delete-originals   ") }
    format!("to add what is new to it: glass add {a} {more}   to pack everything again in its place, without what only the old one holds: --force   ")
}
/// Two of the inputs must not have the same name, nor one the name of a folder of another.
fn apart(s: &Scan, dest: &Path) -> Result<()> {
    let mut seen: HashMap<&[u8], bool> = HashMap::with_capacity(s.items.len()); let show = |p: &[u8]| String::from_utf8_lossy(p).into_owned(); let fix = format!("pack without one of them, and then add it in a folder of its own: glass add {} PATH --at FOLDER", shell(dest));
    for i in &s.items { if seen.insert(s.path(i), i.kind == Kind::Dir).is_some() { return Err(Error::new("repeated", format!("two of the inputs give the same name, {}; nothing was packed", show(s.path(i)))).fix(fix)) } }
    for i in &s.items { let mut p = s.path(i); while let Some(k) = memchr::memrchr(b'/', p) { p = &p[..k]; if seen.get(p) == Some(&false) { return Err(Error::new("conflict", format!("{} is a folder in one input and a file in another; nothing was packed", show(p))).fix(fix)) } } }
    Ok(())
}
/// `root`: permissions of the folder that is packed, if it is one. `several`: more than one root, perhaps with the same names.
fn write(out: Out, roots: Vec<Root>, leave: Option<Leave>, root: Option<u32>, dest: &Path, o: &Options, several: bool) -> Result<(Report, Scan)> {
    let mut ignore = vec![]; if let Ok(m) = out.f.metadata() { ignore.push(Own { id: (m.dev(), m.ino()), name: None, other: false }) } if let Ok(m) = fs::symlink_metadata(dest) { ignore.push(Own::new(&m, dest, false)) }
    #[cfg(feature = "experimental")] let t = trace::now();
    // the list may take 32 MiB even under a tiny limit, so that the error below can name a limit that works
    let scan = Scan::new(roots, &ignore, leave, (o.limits.memory / 2).max(32 << 20), o.limits.threads.min(8), &|n, list, said| plan::least(&o.backend, n, list, said * 3, 0))?;
    #[cfg(feature = "experimental")] trace::add("scan", t);
    let left = scan.leave.as_ref().map(|l| l.check(o.deletes)).transpose()?.unwrap_or_default(); if several { apart(&scan, dest)? }
    let plan = plan::pack(&o.limits, &o.backend, &scan, 0, 0)?;
    let mut f = out.f.try_clone()?; f.write_all(HEADER)?;
    let w = fill(&scan, &plan, &o.backend, o.gate, Start { f, backend: 0, at: HEADER.len() as u64, blocks: vec![], index: IndexWriter::new(root), table: Table::new(plan.table) })?;
    #[cfg(feature = "experimental")] let t = trace::now();
    let (end, footer) = w.index.close(&w.f, Close { format: FORMAT, blocks: &w.blocks, backends: &[Named::of(&o.backend)], by: &o.backend, at: w.at, old: None })?; w.f.write_all_at(&footer, end)?;
    let index = end + footer.len() as u64 - w.at;
    #[cfg(feature = "experimental")] trace::add("index", t);
    #[cfg(feature = "experimental")] let t = trace::now();
    drop(w.f); let gone = if o.force { keep_better(dest, &scan, &w.doubts, o.limits.memory)? } else { vec![] };
    out.finish()?;
    #[cfg(feature = "experimental")] trace::add("sync", t);
    #[cfg(feature = "experimental")] trace::print();
    Ok((Report { files: scan.files - w.lost.0, lost: w.lost.0, bytes: scan.bytes.saturating_sub(w.lost.1), packed: w.at + index, index, repeated: w.repeated, shaped: w.shaped, warnings: w.warnings, notes: plan.notes.into_iter().chain(scan.notes.iter().cloned()).chain(left).chain(gone).collect() }, scan))
}
