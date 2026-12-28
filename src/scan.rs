//! Lists folders and files to pack. Symbolic links are kept as links and never followed.
use crate::{format::{Kind, Meta}, names::{Leave, Left}, os, plan, transform::Class, util::*};
use std::{ffi::OsString, fs, path::{Path, PathBuf}, sync::{Arc, Condvar, Mutex}};

/// `root`: number of the `Root` it was found under.
pub struct Item { at: usize, len: u32, root: u32, pub kind: Kind, pub meta: Meta, pub size: u64 }
/// Where to look, and the names in the archive: the file `base/x` is called `prefix` + `x`. `start`: the folder or file below `base` to take,
/// itself included; empty: what is in `base`. `given`: not a file with a name, but this one, which goes in as `prefix` + `start`.
#[derive(Clone, Debug)]
pub struct Root { pub base: PathBuf, pub prefix: Vec<u8>, pub start: PathBuf, pub given: Option<Arc<Given>> }
/// An open file (see `input`), and what the archive says about it.
#[derive(Debug)]
pub struct Given { pub f: fs::File, pub meta: Meta, pub size: u64 }
impl Root { pub fn contents(base: &Path) -> Root { Root { base: base.into(), prefix: vec![], start: PathBuf::new(), given: None } }
    /// Where on the disk what has this name in the archive would come from; None: not from here.
    pub fn real(&self, p: &[u8]) -> Option<PathBuf> {
        let r = p.strip_prefix(&self.prefix[..])?; let s = &*os::name_of(&self.start); if self.given.is_some() || r.is_empty() || !s.is_empty() && !r.strip_prefix(s).is_some_and(|x| x.is_empty() || x[0] == b'/') { return None }
        Some(self.base.join(os::path_of(r).ok()?))
    }
    /// The same name as the disk has it, where that takes several for one; None: nothing is there.
    pub fn spelled(&self, p: &[u8]) -> Option<Vec<u8>> {
        if self.given.is_some() { return None } let rest = p.strip_prefix(&self.prefix[..])?; let mut at = self.base.clone(); let mut n = self.prefix.clone();
        for (i, part) in rest.split(|&c| c == b'/').enumerate() { let q = os::as_called(&at.join(os::path_of(part).ok()?)).into_owned(); if i > 0 { n.push(b'/') } n.extend_from_slice(&os::name_of(Path::new(q.file_name()?))); at = q }
        fs::symlink_metadata(self.real(&n)?).is_ok().then_some(n)
    }
}
/// The archive itself, which may lie in the folder. `name`: what its file is called; None: whatever that is. By another name (a hard link) it is one of the files,
/// but one that changes while we add to it: with `other` it is left out as well, and that is said.
pub struct Own { pub id: os::Id, pub name: Option<OsString>, pub other: bool }
impl Own { pub fn new(id: os::Id, p: &Path, other: bool) -> Own { Own { id, name: os::as_called(p).file_name().map(|n| n.to_owned()), other } } }
/// `targets`: bytes of the links' targets. `said`: of `skipped`, `notes` and `unread`.
/// `notes`: what went in, but is perhaps not meant to. `skipped`: what was left out, with the reason; `unread`: names of those that could not be read.
/// `leave`, `left`: what `--exclude` leaves out, and how much that was; it is in none of the lists.
/// `files`: how many of the items are files; they come first. `same`: items that need not be packed again (see `add`).
#[derive(Default)]
pub struct Scan { pub items: Vec<Item>, pub same: Vec<Item>, names: Vec<u8>, roots: Vec<Root>, pub bytes: u64, pub files: usize, pub skipped: Vec<String>, pub notes: Vec<String>, pub unread: Vec<Vec<u8>>, pub targets: usize, pub said: usize, pub leave: Option<Leave>, pub left: Left }

/// The number of a root, a folder below its base, and whether that is left out and only counted.
type Dir = (usize, PathBuf, bool);
/// Lists that grow have room for up to twice what they hold, and are joined at the end: this many times the memory. Callers give half of theirs.
const JOINED: usize = 3;
/// A path in a folder that is packed, for a message: written as in the archive.
fn said(p: &Path) -> String { String::from_utf8_lossy(&os::name_of(p)).into_owned() }
impl Scan {
    pub fn path(&self, i: &Item) -> &[u8] { &self.names[i.at..i.at + i.len as usize] }
    /// Where the item is on disk. The standard input is nowhere, and may have a name that no file here can have: then its folder.
    pub fn real(&self, i: &Item) -> PathBuf { let r = &self.roots[i.root as usize]; match os::path_of(&self.path(i)[r.prefix.len()..]) { Err(_) if r.given.is_some() => r.base.clone(), p => r.base.join(p.expect("seen by `one`")) } }
    /// Is what would have this name in the archive there?
    pub fn on_disk(&self, p: &[u8]) -> bool { self.roots.iter().filter_map(|r| r.real(p)).any(|p| fs::symlink_metadata(p).is_ok()) }
    /// The open file it is, if it has no name on the disk.
    pub fn given(&self, i: &Item) -> Option<&fs::File> { self.roots[i.root as usize].given.as_ref().map(|g| &g.f) }
    pub fn root(&self, i: &Item) -> (usize, &Root) { (i.root as usize, &self.roots[i.root as usize]) }
    pub fn all_roots(&self) -> &[Root] { &self.roots }
    pub fn roots(&mut self) -> &mut Vec<Root> { &mut self.roots }
    /// Moves out of `items` what `keep` refuses, into `same`.
    pub fn set_aside(&mut self, mut keep: impl FnMut(&Scan, &Item) -> bool) {
        let v = std::mem::take(&mut self.items); let k: Vec<bool> = v.iter().map(|i| keep(self, i)).collect();
        for (i, k) in v.into_iter().zip(k) {
            let file = matches!(i.kind, Kind::File(_));
            if k { self.items.push(i) } else { self.files -= file as usize; self.bytes -= i.size; self.same.push(i) }
        }
    }
    /// Bytes held.
    pub fn memory(&self) -> usize { self.names.capacity() + (self.items.capacity() + self.same.capacity()) * std::mem::size_of::<Item>() }
    fn skip(&mut self, s: String) { self.said += s.len() + 48; self.skipped.push(s) }
    fn miss(&mut self, n: Vec<u8>) { self.said += n.len() + 48; self.unread.push(n) }
    /// What the lists need, however they came about.
    fn need(&self) -> usize { self.names.len() + self.items.len() * std::mem::size_of::<Item>() + self.said }

    /// Adds one thing found on disk. Returns whether it is a folder.
    fn one(&mut self, n: usize, root: &Root, rel: &Path, m: &fs::Metadata, ignore: &[Own]) -> bool {
        if let Some(o) = ignore.iter().find(|o| os::is(m, || root.base.join(rel), o.id)) {
            if o.name.is_none() || rel.file_name() == o.name.as_deref() { return false }
            if o.other { self.skip(format!("{}: the archive itself, by another name (a hard link)", said(&rel))); return false }
        }
        let t = m.file_type();
        let kind = if t.is_dir() { Kind::Dir } else if t.is_symlink() { Kind::Link } else if t.is_file() { Kind::File(Class::Text) }
            else { self.skip(format!("{}: not a regular file, folder or link", said(&rel))); return false };
        let size = if t.is_file() { m.len() } else { 0 }; if t.is_symlink() { self.targets += m.len() as usize }
        let name = os::name_of(rel); if let Err(why) = os::path_of(&name) { self.skip(format!("{}: {why}", said(&rel))); self.miss([&root.prefix[..], &name].concat()); return false }
        let at = self.names.len(); self.names.extend_from_slice(&root.prefix); self.names.extend_from_slice(&name); let (mtime, nanos) = os::mtime(m);
        self.items.push(Item { at, len: (self.names.len() - at) as u32, root: n as u32, kind, meta: Meta { mode: os::mode(m) & 0o7777, mtime, nanos }, size });
        self.bytes += size; self.files += t.is_file() as usize; t.is_dir()
    }
    /// Reads one folder; returns the folders in it. When the list needs more than `room`, it is thrown away and only `counted`: bytes, files, and bytes of messages.
    fn folder(&mut self, n: usize, root: &Root, dir: &Path, ignore: &[Own], leave: Option<&Leave>, room: usize, counted: &mut (usize, usize, usize)) -> Result<Vec<Dir>> {
        let mut inner = vec![]; let name = |p: &Path| [&root.prefix[..], &os::name_of(p)].concat();
        let list = match fs::read_dir(root.base.join(dir)) {
            Ok(l) => l,
            Err(e) if dir == root.start => return Err(io_at(&root.base.join(dir))(e)),
            Err(e) => { self.skip(format!("{}: {e}", said(dir))); self.miss(name(dir)); return Ok(inner) }
        };
        for e in list {
            let e = e.map_err(io_at(dir))?; let rel = dir.join(e.file_name());
            if let Some(l) = leave { let d = e.file_type().is_ok_and(|t| t.is_dir()); let p = name(&rel); if l.out(&p, d) { if self.leave_out(&e, d, ignore) { inner.push((n, rel, true)) } continue } l.stays(&p, d) }
            let m = match os::metadata(&e) { Ok(m) => m, Err(x) => { self.skip(format!("{}: {x}", said(&rel))); if x.kind() != std::io::ErrorKind::NotFound { self.miss(name(&rel)) } continue } };
            if m.is_dir() { match crate::partial::left(&root.base.join(&rel), &m) {
                Some(true) => { self.skip(format!("{}: left by a glass unpack that was interrupted, or in use by one now; if none is running, delete it", said(&rel))); continue }
                Some(false) => { let s = format!("{}: taken for a folder of yours, though its name is like that of what an interrupted unpack of an older glasspack leaves; if it is that, delete it", said(&rel)); self.said += s.len() + 48; self.notes.push(s) }
                None => {}
            } }
            if self.one(n, root, &rel, &m, ignore) { inner.push((n, rel, false)) }
            if self.need() > room { counted.0 += self.need(); counted.1 += self.files; counted.2 += self.said; *self = Scan::default() }
        }
        Ok(inner)
    }

    /// Counts something that is left out. Returns whether it is a folder.
    fn leave_out(&mut self, e: &fs::DirEntry, dir: bool, ignore: &[Own]) -> bool {
        // the archive itself is none of the files
        let n = e.file_name(); if !dir && ignore.iter().any(|o| match &o.name { Some(x) => *x == n, None => memchr::memmem::find(n.as_encoded_bytes(), b".partial-").is_some() } && e.metadata().is_ok_and(|m| os::is(&m, || e.path(), o.id))) { return false }
        if dir { self.left.folders += 1 } else { self.left.files += 1 } dir
    }
    /// Counts what is in a folder that is left out. Nothing in it is opened, and nothing about it is a warning.
    fn inside(&mut self, n: usize, root: &Root, dir: PathBuf, ignore: &[Own], leave: &Leave) -> Vec<Dir> {
        let Ok(list) = fs::read_dir(root.base.join(&dir)) else { self.left.blind += 1; return vec![] }; let mut inner = vec![];
        for e in list.flatten() {
            let d = e.file_type().is_ok_and(|t| t.is_dir()); if self.leave_out(&e, d, ignore) { inner.push((n, dir.join(e.file_name()), true)) }
            if !leave.all_seen() { leave.out(&[&root.prefix[..], &os::name_of(&dir.join(e.file_name()))].concat(), d); } // another pattern may fit only here
        }
        inner
    }

    /// `ignore`: the archive being written, in case it is inside the folder. `least`: the smallest memory limit that works for so many files, lists of so many bytes, and messages about what is left out.
    pub fn new(roots: Vec<Root>, ignore: &[Own], leave: Option<Leave>, limit: usize, threads: usize, least: &(dyn Fn(usize, usize, usize) -> usize + Sync)) -> Result<Scan> {
        struct Todo { dirs: Vec<Dir>, busy: usize, held: usize, said: usize, files: usize, error: Option<Error> }
        let (mut top, mut dirs) = (Scan::default(), vec![]);
        for (n, r) in roots.iter().enumerate() {
            if let Some(g) = &r.given {
                let at = top.names.len(); top.names.extend_from_slice(&r.prefix); top.names.extend_from_slice(&os::name_of(&r.start));
                top.items.push(Item { at, len: (top.names.len() - at) as u32, root: n as u32, kind: Kind::File(Class::Text), meta: g.meta, size: g.size }); top.bytes += g.size; top.files += 1; continue;
            }
            let p = r.base.join(&r.start);
            if r.start.as_os_str().is_empty() { dirs.push((n, r.start.clone(), false)); continue }
            let m = fs::symlink_metadata(&p).map_err(io_at(&p))?;
            if let Some(l) = &leave { let q = [&r.prefix[..], &os::name_of(&r.start)].concat(); if l.out(&q, m.is_dir()) { if m.is_dir() { top.left.folders += 1; dirs.push((n, r.start.clone(), true)) } else { top.left.files += 1 } continue } l.stays(&q, m.is_dir()) }
            if top.one(n, r, &r.start, &m, ignore) { dirs.push((n, r.start.clone(), false)) }
        }
        let todo = Mutex::new(Todo { dirs, busy: 0, held: 0, said: 0, files: 0, error: None }); let cv = Condvar::new();
        let work = || {
            let mut s = Scan::default(); let mut t = todo.lock().unwrap();
            loop {
                if t.error.is_some() || (t.dirs.is_empty() && t.busy == 0) { return s }
                let Some((n, dir, out)) = t.dirs.pop() else { t = cv.wait(t).unwrap(); continue };
                t.busy += 1; drop(t);
                let before = (s.need(), s.files, s.said); let mut counted = (0, 0, 0); let r = match &leave { Some(l) if out => Ok(s.inside(n, &roots[n], dir, ignore, l)), l => s.folder(n, &roots[n], &dir, ignore, l.as_ref(), limit / JOINED, &mut counted) }; let grown = ((s.need() + counted.0).saturating_sub(before.0), s.files + counted.1 - before.1, s.said + counted.2 - before.2);
                t = todo.lock().unwrap(); t.busy -= 1; t.held += grown.0; t.files += grown.1; t.said += grown.2;
                match r { Ok(d) => t.dirs.extend(d), Err(e) => { t.error.get_or_insert(e); } }
                if t.held > limit / JOINED { s = Scan::default() } // too much: from here on only counted, to name a limit that works
                cv.notify_all();
            }
        };
        let mut s = {
            let mut v = vec![top]; v.extend(team(threads, work).into_iter().map(|x| x.expect("scan thread")));
            let mut all = Scan { items: Vec::with_capacity(v.iter().map(|s| s.items.len()).sum()), names: Vec::with_capacity(v.iter().map(|s| s.names.len()).sum()), ..Default::default() };
            for x in v {
                let at = all.names.len(); all.names.extend_from_slice(&x.names); all.items.extend(x.items.into_iter().map(|i| Item { at: i.at + at, ..i }));
                all.bytes += x.bytes; all.files += x.files; all.skipped.extend(x.skipped); all.notes.extend(x.notes); all.unread.extend(x.unread); all.targets += x.targets; all.said += x.said; all.left.add(x.left);
            }
            all
        };
        let t = todo.into_inner().unwrap(); if let Some(e) = t.error { return Err(e) }
        if t.held > limit / JOINED { return Err(plan::too_small((t.held * JOINED * 2).max(least(t.files, t.held - t.said, t.said)) as u64, "only to list the files")) }
        s.roots = roots; s.leave = leave;
        s.skipped.sort_unstable(); s.notes.sort_unstable();
        // files first, those of one kind together and siblings side by side; then folders and links
        let names = &s.names; let path = |i: &Item| &names[i.at..i.at + i.len as usize];
        s.items.sort_unstable_by(|a, b| {
            let (fa, fb) = (matches!(a.kind, Kind::File(_)), matches!(b.kind, Kind::File(_)));
            fb.cmp(&fa).then_with(|| if fa && fb { extension(path(a)).cmp(extension(path(b))) } else { std::cmp::Ordering::Equal }).then_with(|| path(a).cmp(path(b)))
        });
        Ok(s)
    }
}
/// `app.log` and `app.log.3` are both `log`.
fn extension(p: &[u8]) -> &[u8] {
    let mut name = &p[memchr::memrchr(b'/', p).map_or(0, |i| i + 1)..];
    loop {
        match memchr::memrchr(b'.', name) {
            Some(i) if i > 0 => { let e = &name[i + 1..]; if e.iter().all(|c| c.is_ascii_digit()) { name = &name[..i] } else { return e } }
            _ => return b"",
        }
    }
}
