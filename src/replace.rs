//! `--delete-originals`: deletes the originals once the archive holds them. Every file is compared byte for byte with the archive as read back from the disk,
//! and all of them must be equal before the first one is deleted. A file that changes after that is kept.
use crate::{format::*, names::Leave, plan::Limits, progress, read::Archive, scan::{Item, Root, Scan}, util::*};
use std::{collections::{HashMap, HashSet}, ffi::OsStr, fs::{self, File, OpenOptions}, os::{fd::AsRawFd, unix::{ffi::OsStrExt, fs::{FileExt, MetadataExt, OpenOptionsExt}}}, path::{Path, PathBuf}, sync::OnceLock};

/// `kept`: what was not deleted, and why. `links`: how many of the deleted files had another name (hard links). `owned`: how many were kept for their owner or group.
#[derive(Default)]
pub struct Removed { pub files: usize, pub bytes: u64, pub links: usize, pub kept: Vec<String>, pub owned: usize }

/// What a file looked like before it was compared. Deleting one name of a file changes the ctime for its other names (hard links): see `since`.
#[derive(PartialEq, Clone, Copy)]
struct Stamp { id: (u64, u64), size: u64, mtime: (i64, i64), ctime: (i64, i64), links: u64 }
impl Stamp {
    fn of(m: &fs::Metadata) -> Stamp { Stamp { id: (m.dev(), m.ino()), size: m.len(), mtime: (m.mtime(), m.mtime_nsec()), ctime: (m.ctime(), m.ctime_nsec()), links: m.nlink() } }
    /// `since`: the ctime of files of which we have deleted a name, right after that.
    fn still(&self, m: &fs::Metadata, since: &HashMap<(u64, u64), (i64, i64)>) -> bool { let n = Stamp::of(m); (n.id, n.size, n.mtime) == (self.id, self.size, self.mtime) && n.ctime == *since.get(&self.id).unwrap_or(&self.ctime) }
}

/// What the archive cannot bring back of a file or folder; None: nothing.
fn special(p: &Path, m: &fs::Metadata) -> Option<String> {
    if m.mode() & 0o7000 != 0 { return Some("it has special permission bits (setuid, setgid or sticky), which unpack does not set".into()) }
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?; let mut b = vec![0u8; 64 << 10]; // the most the system allows
    let n = unsafe { libc::llistxattr(c.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
    if n < 0 { let e = std::io::Error::last_os_error(); return if e.raw_os_error() == Some(libc::ENOTSUP) { None } else { Some(format!("its extended attributes cannot be read: {e}")) } }
    // these the system itself puts on every file
    let own = |x: &&[u8]| !x.is_empty() && *x != b"security.selinux" && !x.starts_with(b"system.nfs4");
    let names: Vec<&[u8]> = b[..n as usize].split(|&c| c == 0).filter(own).collect(); if names.is_empty() { return None }
    Some(if names.iter().all(|x| x.starts_with(b"system.posix_acl")) { "it has an access list (ACL), which the archive cannot keep".into() } else { "it has extended attributes, which the archive cannot keep".into() })
}

/// Owner and group. The archive holds neither: what `unpack` makes belongs to whoever runs it, and in some folders to the group of the folder.
type Ids = (u32, u32);
/// What a new file in this folder gets. Tried, not computed: setgid folders, mount options and network disks each have their own rule.
fn born(d: &Path) -> Option<Ids> {
    let of = |f: File| f.metadata().ok().map(|m| (m.uid(), m.gid())); let open = |o: &mut OpenOptions, p: &Path| o.write(true).mode(0o600).open(p).ok();
    if let Some(f) = open(OpenOptions::new().custom_flags(libc::O_TMPFILE), d) { return of(f) }
    let t = d.join(format!(".glass-owner-{}", std::process::id())); if let Some(f) = open(OpenOptions::new().create_new(true), &t) { let r = of(f); let _ = fs::remove_file(&t); return r }
    let m = fs::metadata(d).ok()?; Some(unsafe { (libc::geteuid(), if m.mode() & 0o2000 != 0 { m.gid() } else { libc::getegid() }) })
}
/// Why it is kept if it would come back with another owner or group than it has. `names`: those looked up so far.
fn owned(m: &fs::Metadata, back: Option<Ids>, names: &mut HashMap<(bool, u32), String>) -> Option<String> {
    let back = back?; if (m.uid(), m.gid()) == back { return None }
    let mut name = |group: bool, id: u32| names.entry((group, id)).or_insert_with(|| unsafe {
        let p = if group { let g = libc::getgrgid(id); if g.is_null() { std::ptr::null() } else { (*g).gr_name } } else { let u = libc::getpwuid(id); if u.is_null() { std::ptr::null() } else { (*u).pw_name } };
        if p.is_null() { id.to_string() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
    }).clone();
    let mut v = vec![]; for (group, what, is, new) in [(false, "owner", m.uid(), back.0), (true, "group", m.gid(), back.1)] { if is != new { v.push(format!("its {what} is {}, and unpack would make that {}", name(group, is), name(group, new))) } } Some(v.join("; "))
}

/// `folder`: the scan is all of this folder, which is to go as a whole; if `--exclude` left something out it stays, and is not renamed, so that what was left out is always where it was.
pub fn originals(archive: &Path, scan: &Scan, folder: Option<&Path>, l: &Limits) -> Result<Removed> {
    let folder = folder.filter(|_| !scan.left.any()); let twin = twins(scan);
    let items: Vec<&Item> = scan.items.iter().chain(&scan.same).collect();
    // what was written is on the disk by now; let the system forget its copy, so that the disk itself is read
    if let Ok(f) = File::open(archive) { unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED); } }
    let a = Archive::open(archive, l.memory)?; let ix = &a.index;
    if a.torn > 0 || ix.harm.is_some() { return Err(Error::new("unfinished", "the archive changed; no original was deleted")) }
    let names: HashMap<&[u8], usize> = ix.entries.iter().enumerate().map(|(i, e)| (ix.path(e), i)).collect();
    let differ = |p: &Path| Error::new("changed", format!("{} is not the same as in the archive; no original was deleted", p.display())).fix("the archive is complete as it was packed; add the new version with: glass add --force");
    let unseen = |p: &Path| Error::new("changed", format!("{} has the size and time of the version in the archive, but other content; no original was deleted", p.display())).fix(format!("to add it as a new version: touch {} and run glass add --force", shell(p)));
    let mut of: HashMap<usize, (PathBuf, OnceLock<Stamp>, bool)> = HashMap::new(); // the last: `add` took it for unchanged
    for (k, i) in items.iter().enumerate() {
        let real = scan.real(i); let n = *names.get(scan.path(i)).ok_or_else(|| differ(&real))?; let e = &ix.entries[n];
        match (i.kind, e.kind) {
            (Kind::File(_), Kind::File(_)) => { of.insert(n, (real, OnceLock::new(), k >= scan.items.len())); }
            (Kind::Link, Kind::Link) => if !same_link(&real, ix.target(e)) { return Err(differ(&real)) },
            (Kind::Dir, Kind::Dir) => {}
            _ => return Err(differ(&real)),
        }
    }
    let open = |n: usize| -> Result<File> {
        let (p, stamp, _) = &of[&n]; let f = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p).map_err(io_at(p))?;
        let now = Stamp::of(&f.metadata()?); if *stamp.get_or_init(|| now) != now || now.size != ix.entries[n].size { return Err(differ(p)) } Ok(f)
    };
    let wanted: HashSet<(usize, u32)> = of.keys().map(|&n| ix.entries[n].path).collect(); let (of, open, unseen, differ) = (&of, &open, &unseen, &differ);
    progress::begin("compared", of.keys().map(|&n| ix.entries[n].size).sum()); a.each(l, &|e| wanted.contains(&e.path), &|| {
        let (mut held, mut buf): (Option<(usize, File)>, Vec<u8>) = (None, vec![]);
        Box::new(move |n, at, d| {
            if held.as_ref().map_or(true, |h| h.0 != n) { held = None; held = Some((n, open(n)?)) }
            buf.resize(d.len(), 0); let f = &held.as_ref().unwrap().1;
            if f.read_exact_at(&mut buf, at).is_err() || buf != d { let x = &of[&n]; return Err(if x.2 { unseen(&x.0) } else { differ(&x.0) }) } Ok(())
        })
    }, &|_| Ok(()))?;

    let name = match (archive.parent().map(|p| if p.as_os_str().is_empty() { Path::new(".") } else { p }.canonicalize()), archive.file_name()) { (Some(Ok(p)), Some(n)) => p.join(n), _ => archive.to_path_buf() };
    // Whom everything would belong to if it were unpacked where it was: beside a folder that goes, and inside one that stays.
    let up = |p: &Path| p.canonicalize().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())); let mut names_of = HashMap::new();
    let beside = folder.and_then(up).and_then(|p| born(&p)); let mut back: HashMap<usize, Option<Ids>> = HashMap::new();
    for i in &items { let (n, r) = scan.root(i); back.entry(n).or_insert_with(|| {
        let (top, beside) = match folder { Some(p) => (p.to_path_buf(), beside), None if r.start.as_os_str().is_empty() => return born(&r.base), None => (r.base.join(&r.start), born(&r.base)) };
        let stays = fs::symlink_metadata(&top).is_ok_and(|m| m.is_dir() && (special(&top, &m).is_some() || owned(&m, beside, &mut names_of).is_some())); if stays { born(&top) } else { beside }
    }); }
    // a folder gets another name first: an interrupted run then cannot be taken for a folder with few files in it
    let moved = folder.map(|p| -> Result<(PathBuf, PathBuf)> { let real = p.canonicalize().map_err(io_at(p))?; let to = leaving(&real);
        if fs::symlink_metadata(&to).is_ok() { return Err(Error::new("exists", format!("{} is in the way; no original was deleted", to.display())).fix("if an interrupted --delete-originals left it, it may hold files that are nowhere else: look at it, then move it away")) }
        fs::rename(&real, &to).map_err(|e| Error::new("io", format!("{}: {e}; no original was deleted", real.display())))?; Ok((real, to)) }).transpose()?;
    let place = |i: &Item| match &moved { Some((_, m)) => m.join(OsStr::from_bytes(scan.path(i))), None => scan.real(i) };
    let mut r = Removed::default(); let mut since = HashMap::new();
    let mut dirs = vec![];
    // Is it still our archive that has its name? Another may have been put there, by a `pack --force` say. The folder may have been moved with the archive in it.
    let me = a.file().metadata()?; let name = match &moved { Some((real, m)) => name.strip_prefix(real).map_or(name.clone(), |rest| m.join(rest)), None => name };
    let ours = || fs::metadata(&name).is_ok_and(|m| (m.dev(), m.ino()) == (me.dev(), me.ino()));
    for i in &items {
        let p = place(i); let n = names[scan.path(i)]; let back = back[&scan.root(i).0]; let mut foreign = false;
        let mut special = |p: &Path, m: &fs::Metadata| special(p, m).or_else(|| { let e = owned(m, back, &mut names_of); foreign = e.is_some(); e });
        if i.kind != Kind::Dir && !ours() { r.kept.push(format!("kept {} and what comes after it: {} is no longer the archive that was compared", String::from_utf8_lossy(scan.path(i)), archive.display())); break }
        let gone = if let Some(e) = twin(i) { Err(e) } else { match i.kind {
            Kind::Dir => { match fs::symlink_metadata(&p).ok().and_then(|m| special(&p, &m)) { Some(e) => Err(e), None => { dirs.push((p, scan.path(i))); continue } } }
            Kind::Link => if !same_link(&p, ix.target(&ix.entries[n])) { Err("it changed".into()) } else { match fs::symlink_metadata(&p).ok().and_then(|m| owned(&m, back, &mut names_of)) { Some(e) => { foreign = true; Err(e) } None => fs::remove_file(&p).map_err(|e| e.to_string()) } },
            Kind::File(_) => match fs::symlink_metadata(&p) {
                Ok(m) if of[&n].1.get().is_some_and(|s| s.still(&m, &since)) && m.mode() & 0o7777 == ix.entries[n].meta.mode => match special(&p, &m) {
                    Some(e) => Err(e),
                    None => { let linked = of[&n].1.get().is_some_and(|s| s.links > 1); let other = if linked { File::open(&p).ok() } else { None };
                        fs::remove_file(&p).map(|_| { r.files += 1; r.bytes += m.len(); r.links += linked as usize; if let Some(m) = other.and_then(|f| f.metadata().ok()) { let s = Stamp::of(&m); if of[&n].1.get().is_some_and(|x| (x.size, x.mtime) == (s.size, s.mtime)) { since.insert(s.id, s.ctime); } } }).map_err(|e| e.to_string()) }
                },
                Ok(_) => Err("it changed".into()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()) /* gone already, perhaps under another path that leads to it */, Err(e) => Err(e.to_string()),
            },
        } };
        r.owned += foreign as usize; if let Err(e) = gone { r.kept.push(format!("kept {}: {e}", String::from_utf8_lossy(scan.path(i)))) }
    }
    // folders that are empty now, the deepest first; one that is not empty holds something kept or new
    dirs.sort_unstable_by(|a, b| b.cmp(a));
    for (d, name) in dirs { if fs::remove_dir(&d).is_err() && fs::symlink_metadata(&d).is_ok() {
        if folder.is_none() && r.kept.is_empty() && !only(&d, (me.dev(), me.ino()), scan.leave.as_ref().map(|l| (l, name))) { r.kept.push(format!("kept {}: something new is in it, or it cannot be deleted", d.display())) }
    } }
    if let Some((real, m)) = moved {
        let own = fs::symlink_metadata(&m).ok().and_then(|x| special(&m, &x).or_else(|| { let e = owned(&x, beside, &mut names_of); r.owned += e.is_some() as usize; e })); if let Some(e) = &own { r.kept.push(format!("kept {}: {e}", real.display())) }
        if own.is_some() || fs::remove_dir(&m).is_err() {
            if let Err(e) = fs::rename(&m, &real) { r.kept.push(format!("what was kept is now in {}, for {} is there again and could not be replaced: {e}", m.display(), real.display())); return Ok(r) }
            if r.kept.is_empty() && !only(&real, (me.dev(), me.ino()), None) { r.kept.push(format!("kept {}: something new is in it, or it cannot be deleted", real.display())) }
        }
    }
    Ok(r)
}
/// Is nothing left in this folder but the archive, and what `--exclude` left out? `leave`: that, and the folder's name in the archive.
fn only(d: &Path, me: (u64, u64), leave: Option<(&Leave, &[u8])>) -> bool {
    fs::read_dir(d).is_ok_and(|mut l| l.all(|e| e.is_ok_and(|e| e.metadata().is_ok_and(|m| {
        let name = leave.map(|(l, n)| (l, [n, b"/", e.file_name().as_bytes()].concat())); if name.as_ref().is_some_and(|(l, n)| l.out(n, m.is_dir())) { return true }
        if m.is_dir() { only(&e.path(), me, name.as_ref().map(|(l, n)| (*l, &n[..]))) } else { (m.dev(), m.ino()) == me }
    }))))
}
/// The same file can be found under two of the inputs, and `--exclude` leave it out under one of its names only: then it stays, and this says why.
fn twins(scan: &Scan) -> impl Fn(&Item) -> Option<String> + '_ {
    let roots = scan.all_roots(); let real = |p: &Path| p.canonicalize().ok(); let seen = std::cell::RefCell::new(HashMap::<PathBuf, Option<PathBuf>>::new());
    let bases: Vec<(PathBuf, &Root)> = if scan.left.any() && roots.len() > 1 { roots.iter().filter(|r| r.given.is_none()).filter_map(|r| Some((real(if r.base.as_os_str().is_empty() { Path::new(".") } else { &r.base })?, r))).collect() } else { vec![] };
    move |i| {
        let l = scan.leave.as_ref().filter(|_| !bases.is_empty())?; let p = scan.real(i); let up = p.parent().map_or(Path::new("."), |p| if p.as_os_str().is_empty() { Path::new(".") } else { p });
        let up = seen.borrow_mut().entry(up.to_path_buf()).or_insert_with(|| real(up)).clone()?; let p = up.join(p.file_name()?);
        bases.iter().find_map(|(b, r)| {
            let rest = p.strip_prefix(b).ok()?; if !rest.starts_with(&r.start) { return None } let n = [&r.prefix, rest.as_os_str().as_bytes()].concat();
            l.out(&n, i.kind == Kind::Dir).then(|| format!("--exclude leaves it out as {}", String::from_utf8_lossy(&n)))
        })
    }
}
const LEAVING: &str = ".glass-deleting";
/// The name a folder has while it is being deleted.
pub fn leaving(p: &Path) -> PathBuf { let mut s = p.as_os_str().to_owned(); s.push(LEAVING); s.into() }
fn same_link(p: &Path, target: &[u8]) -> bool { fs::read_link(p).is_ok_and(|t| t.as_os_str().as_bytes() == target) }
