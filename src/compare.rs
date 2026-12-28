//! `verify ARCHIVE FOLDER`: does the folder still hold what the archive holds? Every file of the archive is read and checked as `verify` does, and
//! at the same time compared byte for byte with the one in the folder.
use crate::{format::*, os::{self, At}, plan::Limits, read::Archive, scan::{Own, Root, Scan}, util::*};
use std::{collections::{HashMap, HashSet}, fs::{self, File}, path::{Path, PathBuf}, sync::atomic::{AtomicU8, Ordering::Relaxed}};

/// `New`: only in the folder. `Missing`: only in the archive. `Unread`: cannot be read in the folder, so nobody knows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum State { Changed, New, Missing, Unread }
/// `list`: what differs, by state and then by name. `same`: files that are equal; `touched`: those of them with another time or other permissions.
/// `files`: how many files the folder has. `common`: how many names are on both sides. `skipped`: what is neither file, folder nor link, or cannot be read.
pub struct Compared { pub list: Vec<(State, Vec<u8>)>, pub same: usize, pub touched: usize, pub files: usize, pub common: usize, pub notes: Vec<String>, pub skipped: Vec<String> }
impl Compared { pub fn count(&self, s: State) -> usize { self.list.iter().filter(|x| x.0 == s).count() } }

const CHANGED: u8 = 1;
const UNREAD: u8 = 2;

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
            Err(e) => set(if e.kind() == std::io::ErrorKind::PermissionDenied { UNREAD } else { CHANGED }),
        }
    };
    let mut notes = a.verify(&less, &|| {
        let (mut held, mut buf): (Option<(usize, Option<File>)>, Vec<u8>) = (None, vec![]);
        Box::new(move |n, at, d| {
            if held.as_ref().map_or(true, |h| h.0 != n) { held = None; held = Some((n, if st[n].load(Relaxed) == 0 { open(n) } else { None })) }
            if let Some(f) = &held.as_ref().unwrap().1 {
                buf.resize(d.len(), 0);
                match f.read_exact_at(&mut buf, at) { Ok(()) if buf == d => {} Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => st[n].store(UNREAD, Relaxed), _ => st[n].store(CHANGED, Relaxed) }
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
