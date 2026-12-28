//! `verify ARCHIVE FOLDER`: does the folder still hold what the archive holds? Every file of the archive is read and checked as `verify` does, and
//! at the same time compared byte for byte with the one in the folder. And `pack --verify`: does the new archive hold what was packed?
use crate::{format::*, os::{self, At}, pack::Doubt, plan::Limits, read::Archive, scan::{Item, Own, Root, Scan}, util::*};
use std::{collections::{HashMap, HashSet}, fs::{self, File}, io::ErrorKind, path::{Path, PathBuf}, sync::{Mutex, atomic::{AtomicU8, Ordering::Relaxed}}};

/// `New`: only in the folder. `Missing`: only in the archive. `Unread`: cannot be read in the folder, so nobody knows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum State { Changed, New, Missing, Unread }
/// `list`: what differs, by state and then by name. `same`: files that are equal; `touched`: those of them with another time or other permissions.
/// `files`: how many files the folder has. `common`: how many names are on both sides. `skipped`: what is neither file, folder nor link, or cannot be read.
pub struct Compared { pub list: Vec<(State, Vec<u8>)>, pub same: usize, pub touched: usize, pub files: usize, pub common: usize, pub notes: Vec<String>, pub skipped: Vec<String> }
impl Compared { pub fn count(&self, s: State) -> usize { self.list.iter().filter(|x| x.0 == s).count() } }

const UNREAD: u8 = 1;
const CHANGED: u8 = 2;

pub fn compare(a: &Archive, archive: &Path, folder: &Path, l: &Limits) -> Result<Compared> {
    let ix = &a.index; let reading = a.reading(ix.pieces.iter().map(|p| p.block))?; let me = os::id(a.file())?;
    if !fs::metadata(folder).map_err(io_at(folder))?.is_dir() { return Err(Error::new("folder", format!("{} is not a folder", folder.display())).fix(format!("give the folder that was packed; one file: glass cat {} FILE | cmp - {}", shell(archive), shell(folder)))) }
    let mut scan = Scan::new(vec![Root::contents(folder)], &[Own::new(me, archive, true)], None, (l.memory / 2).max(32 << 20), l.threads.min(8), &|n, list, said| crate::plan::least_to_read(&reading, ix.memory() + list * 2 + said * 2 + n * 200))?; scan.as_in(ix);
    let there: HashMap<&[u8], usize> = scan.items.iter().enumerate().map(|(i, x)| (scan.path(x), i)).collect();
    let mut inner: HashSet<&[u8]> = HashSet::new(); // folders that have something in them, on one side or the other
    for p in ix.entries.iter().map(|e| ix.path(e)).chain(scan.items.iter().map(|i| scan.path(i))) { let mut p = p; while let Some(k) = memchr::memrchr(b'/', p) { p = &p[..k]; if !inner.insert(p) { break } } }
    let unread: HashSet<&[u8]> = scan.unread.iter().map(|p| &p[..]).collect();
    let hidden = |p: &[u8]| { let mut p = p; loop { if unread.contains(p) { return true } match memchr::memrchr(b'/', p) { Some(k) => p = &p[..k], None => return false } } };

    let (mut list, mut common) = (vec![], 0); let mut seen = vec![false; scan.items.len()];
    let state: Vec<AtomicU8> = ix.entries.iter().map(|_| AtomicU8::new(0)).collect(); let mut real: HashMap<usize, PathBuf> = HashMap::new(); // files to compare
    for (n, e) in ix.entries.iter().enumerate() {
        let p = ix.path(e);
        let Some(&i) = there.get(p) else { if hidden(p) { list.push((State::Unread, p.to_vec())) } else if e.kind != Kind::Dir || !inner.contains(p) && !(os::FOLDERS_MEET && os::path_of(p).is_ok_and(|p| os::there(&folder.join(p)).is_ok_and(|m| m.is_dir()))) { list.push((State::Missing, p.to_vec())) } continue };
        let x = &scan.items[i]; seen[i] = true; common += 1;
        match (e.kind, x.kind) {
            (Kind::Dir, Kind::Dir) => {}
            (Kind::Link, Kind::Link) => if !os::leads_to(&scan.real(x), ix.target(e)) { list.push((State::Changed, p.to_vec())) },
            (Kind::File(_), Kind::File(_)) if e.size == x.size => { real.insert(n, scan.real(x)); }
            _ => list.push((State::Changed, p.to_vec())),
        }
    }
    for (x, _) in scan.items.iter().zip(&seen).filter(|(_, s)| !**s) { let p = scan.path(x); if x.kind != Kind::Dir || !inner.contains(p) { list.push((State::New, p.to_vec())) } }
    // what the scan could not read and the archive does not have either
    if !unread.is_empty() { let known: HashSet<&[u8]> = ix.entries.iter().map(|e| ix.path(e)).collect(); list.extend(unread.iter().filter(|p| !known.contains(*p) && !there.contains_key(*p)).map(|p| (State::Unread, p.to_vec()))) }

    // a folder that both have, and of which nothing above says that it could not be read
    for p in unread.iter().filter(|p| there.contains_key(*p)) { let below = |s: &State, q: &[u8]| *s == State::Unread && q.starts_with(p) && q.get(p.len()) == Some(&b'/'); if seen[there[p]] && !list.iter().any(|(s, q)| below(s, q)) { list.push((State::Unread, p.to_vec())) } }

    let held = scan.memory() + (there.capacity() + inner.capacity()) * 32 + ix.entries.len() + real.len() * 64 + real.values().map(|p| p.capacity()).sum::<usize>();
    let less = l.without(crate::plan::Held::Bytes(held));
    let (real, st) = (&real, &state);
    let open = move |n: usize| -> Option<File> {
        let p = real.get(&n)?; let set = |s| { st[n].store(s, Relaxed); None };
        match os::open_itself(p) {
            Ok(f) => if f.metadata().is_ok_and(|m| m.is_file() && m.len() == ix.entries[n].size) { Some(f) } else { set(CHANGED) },
            Err(e) => set(if e.kind() == ErrorKind::PermissionDenied { UNREAD } else { CHANGED }),
        }
    };
    let mut notes = a.verify(&less, &|| {
        let (mut held, mut buf): (Option<(usize, Option<File>)>, Vec<u8>) = (None, vec![]);
        Box::new(move |n, at, d| {
            if held.as_ref().map_or(true, |h| h.0 != n) { held = None; held = Some((n, if st[n].load(Relaxed) == 0 { open(n) } else { None })) }
            if let Some(f) = &held.as_ref().unwrap().1 {
                buf.resize(d.len(), 0);
                match f.read_exact_at(&mut buf, at) { Ok(()) if buf == d => {} Err(e) if e.kind() != ErrorKind::UnexpectedEof => st[n].store(UNREAD, Relaxed), _ => st[n].store(CHANGED, Relaxed) }
            }
            Ok(())
        })
    })?;
    let (mut same, mut touched) = (0, 0);
    for &n in real.keys() {
        let e = &ix.entries[n]; let p = ix.path(e);
        match state[n].load(Relaxed) { UNREAD => list.push((State::Unread, p.to_vec())), CHANGED => list.push((State::Changed, p.to_vec())),
            _ => { let m = &scan.items[there[p]].meta; same += 1; touched += !(os::same_time((e.meta.mtime, e.meta.nanos), (m.mtime, m.nanos)) && os::same_mode(e.meta.mode, m.mode, e.kind == Kind::Dir)) as usize } }
    }
    list.sort_unstable(); notes.extend(scan.notes); Ok(Compared { list, same, touched, files: scan.files, common, notes, skipped: scan.skipped })
}

/// What `written` found. `same`: how many files are; `grown`: those of them that have more by now. What could not be compared: `changed`, for the original has, and `unread`, for it cannot be read any more, with the reason.
pub struct Written { pub same: usize, pub grown: Vec<Vec<u8>>, pub changed: Vec<Vec<u8>>, pub unread: Vec<(Vec<u8>, String)> }
/// `pack --verify`: reads the archive `f`, which has no name yet, back from the disk, checks it as `verify` does, and compares every file with its original. `doubts`: files of which `pack` has said already that the archive may not have them as they are; they never count as the same.
/// The memory of the list `scan` is not reckoned here: `pack` needed several times as much as this does.
/// An error if the archive is damaged, or a file differs whose original has the size and the time that it had.
pub fn written(f: &File, scan: &Scan, doubts: &[Doubt], l: &Limits) -> Result<Written> {
    os::sync(f)?; let again = "the disk or the memory of this computer may be faulty: try again, and test them if it comes back";
    let not = |e: Error| if matches!(e.code, "damaged" | "not-glass" | "format") { Error::new("damaged", format!("read back from the disk, the new archive is not good, and was not kept: {}", e.msg)).fix(again) } else { e };
    let a = Archive::of(os::from_disk(f)?, f.metadata()?.len(), l.memory).map_err(not)?; let ix = &a.index;
    let of: Vec<&Item> = { let names: HashMap<&[u8], &Item> = scan.items.iter().map(|i| (scan.path(i), i)).collect(); ix.entries.iter().map(|e| names[ix.path(e)]).collect() };
    let state: Vec<AtomicU8> = ix.entries.iter().map(|_| AtomicU8::new(0)).collect(); let why = Mutex::new(HashMap::new());
    let (of, st, why) = (&of, &state, &why); let unread = move |n: usize, e: std::io::Error| { st[n].fetch_max(UNREAD, Relaxed); why.lock().unwrap().entry(n).or_insert(e.to_string()); };
    let open = move |n: usize| -> Option<File> { let i = of[n]; match scan.given(i) { Some(g) => g.try_clone(), None => os::open_itself(&scan.real(i)) }.map_err(|e| unread(n, e)).ok() };
    for (n, e) in ix.entries.iter().enumerate().filter(|(_, e)| e.kind == Kind::Link) { let p = scan.real(of[n]); if !os::leads_to(&p, ix.target(e)) { match os::read_link(&p) { Ok(_) => st[n].store(CHANGED, Relaxed), Err(e) => unread(n, e) } } }
    crate::progress::begin("compared", ix.entries.iter().map(|e| e.size).sum());
    a.verify(l, &|| {
        let (mut held, mut buf): (Option<(usize, Option<File>)>, Vec<u8>) = (None, vec![]);
        Box::new(move |n, at, d| {
            if held.as_ref().map_or(true, |h| h.0 != n) { held = None; held = Some((n, open(n))) } let Some(f) = &held.as_ref().unwrap().1 else { return Ok(()) };
            buf.resize(d.len(), 0); match f.read_exact_at(&mut buf, at) { Ok(()) if buf == d => {} Err(e) if e.kind() != ErrorKind::UnexpectedEof => unread(n, e), _ => st[n].store(CHANGED, Relaxed) } Ok(())
        })
    }).map_err(not)?;
    let mut r = Written { same: 0, grown: vec![], changed: vec![], unread: vec![] }; let doubts: HashSet<&[u8]> = doubts.iter().map(|d| &d.name[..]).collect(); let mut why = std::mem::take(&mut *why.lock().unwrap());
    for (n, e) in ix.entries.iter().enumerate().filter(|(_, e)| e.kind != Kind::Dir && !doubts.contains(ix.path(e))) {
        let p = ix.path(e).to_vec(); let i = of[n]; let (file, st) = (e.kind != Kind::Link, st[n].load(Relaxed)); if st == 0 { r.same += file as usize }
        // the original as it is now, by its size and time
        let m = if scan.given(i).is_some() { None } else { match fs::symlink_metadata(scan.real(i)) { Ok(m) => Some(m), Err(_) if st == 0 => None, Err(e) if e.kind() == ErrorKind::NotFound => { r.changed.push(p); continue } Err(e) => { r.unread.push((p, e.to_string())); continue } } };
        if st == 0 { if file && m.is_some_and(|m| m.is_file() && m.len() > e.size) { r.grown.push(p) } continue }
        if m.is_some_and(|m| os::mtime(&m) != (i.meta.mtime, i.meta.nanos) || file && m.len() != i.size) { r.changed.push(p) } else if st == UNREAD { r.unread.push((p, why.remove(&n).unwrap_or_default())) }
        else { return Err(Error::new("damaged", format!("{} is not in the new archive as it is on the disk, though its size and time are as before; the archive was not kept", String::from_utf8_lossy(&p))).fix(again)) }
    }
    Ok(r)
}
