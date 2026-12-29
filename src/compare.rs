//! `verify ARCHIVE FOLDER`: does the folder still hold what the archive holds? Every file of the archive is read and checked as `verify` does, and
//! at the same time compared byte for byte with the one in the folder; once that is done each is looked at again, as `held` does. And `pack --verify`: does the new archive hold what was packed?
use crate::{format::*, held::{self, held, Now}, os::{self, At, Stamp}, pack::Doubt, plan::Limits, read::Archive, scan::{Item, Own, Root, Scan}, util::*};
use std::{collections::{HashMap, HashSet}, fs::{self, File}, io::ErrorKind, path::Path, sync::{Mutex, OnceLock, atomic::{AtomicU8, Ordering::Relaxed}}};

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
    let state: Vec<AtomicU8> = ix.entries.iter().map(|_| AtomicU8::new(0)).collect(); const NONE: u32 = u32::MAX; let mut with = vec![NONE; ix.entries.len()]; // the item that an entry is, or may be, the same as
    for (n, e) in ix.entries.iter().enumerate() {
        let p = ix.path(e);
        let Some(&i) = there.get(p) else { if hidden(p) { list.push((State::Unread, p.to_vec())) } else if e.kind != Kind::Dir || !inner.contains(p) && !(os::FOLDERS_MEET && os::path_of(p).is_ok_and(|p| os::there(&folder.join(p)).is_ok_and(|m| m.is_dir()))) { list.push((State::Missing, p.to_vec())) } continue };
        let x = &scan.items[i]; seen[i] = true; common += 1;
        match (e.kind, x.kind) {
            (Kind::Dir, Kind::Dir) => with[n] = i as u32,
            (Kind::Link, Kind::Link) => if !os::leads_to(&scan.real(x), ix.target(e)) { list.push((State::Changed, p.to_vec())) } else { with[n] = i as u32 },
            (Kind::File(_), Kind::File(_)) if e.size == x.size => with[n] = i as u32,
            _ => list.push((State::Changed, p.to_vec())),
        }
    }
    for (x, _) in scan.items.iter().zip(&seen).filter(|(_, s)| !**s) { let p = scan.path(x); if x.kind != Kind::Dir || !inner.contains(p) { list.push((State::New, p.to_vec())) } }
    // what the scan could not read and the archive does not have either
    if !unread.is_empty() { let known: HashSet<&[u8]> = ix.entries.iter().map(|e| ix.path(e)).collect(); list.extend(unread.iter().filter(|p| !known.contains(*p) && !there.contains_key(*p)).map(|p| (State::Unread, p.to_vec()))) }

    // a folder that both have, and of which nothing above says that it could not be read
    for p in unread.iter().filter(|p| there.contains_key(*p)) { let below = |s: &State, q: &[u8]| *s == State::Unread && q.starts_with(p) && q.get(p.len()) == Some(&b'/'); if seen[there[p]] && !list.iter().any(|(s, q)| below(s, q)) { list.push((State::Unread, p.to_vec())) } }

    let held = scan.memory() + (there.capacity() + inner.capacity()) * 32 + ix.entries.len() * (5 + size_of::<OnceLock<Stamp>>());
    let less = l.without(crate::plan::Held::Bytes(held));
    let stamp: Vec<OnceLock<Stamp>> = ix.entries.iter().map(|_| OnceLock::new()).collect(); let (with, st, stamp, scanned) = (&with, &state, &stamp, &scan);
    let early = Mutex::new(HashSet::new()); let had = &early; let waits = &held::Waits::default(); // as in `held`
    let open = move |n: usize| -> Option<File> {
        let set = |s| { st[n].store(s, Relaxed); None }; if with[n] == NONE { return None }
        match os::open_itself(&scanned.real(&scanned.items[with[n] as usize])).and_then(|f| Ok((held::before(&f, ix.entries[n].size, waits)?, f))) {
            Ok((Some(s), f)) if s.size == ix.entries[n].size && *stamp[n].get_or_init(|| s) == s => { if os::written_by(&f) == Some(true) { had.lock().unwrap().insert(n); } Some(f) } Ok(_) => set(CHANGED),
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
    // `None`: still the same; `true`: and another program has it open to write
    let one = |n: usize| -> (Option<State>, bool) { if with[n] == NONE { return (None, false) } let e = &ix.entries[n];
        match (held::after(&scan.real(&scan.items[with[n] as usize]), None, e.kind, ix.target(e), true), state[n].load(Relaxed)) {
            (Err(x), _) if x.kind() == ErrorKind::NotFound => (if e.kind != Kind::Dir || !inner.contains(ix.path(e)) { Some(State::Missing) } else { None }, false), (Err(_), _) | (_, UNREAD) => (Some(State::Unread), false),
            (Ok(Some((None, _))), _) => (None, false), (Ok(Some((Some(s), used))), 0) if stamp[n].get() == Some(&s) => (None, used), _ => (Some(State::Changed), false),
        }
    };
    let (mut same, mut touched, mut used) = (0, 0, vec![]);
    let mut now = held::each(ix.entries.len(), l, one)?; let early = early.into_inner().unwrap(); let again = now.iter().enumerate().filter(|(n, x)| x.1 || x.0.is_none() && early.contains(n)).map(|(n, _)| n).collect();
    for n in held::once_more(a, again, &|n| os::open_itself(&scan.real(&scan.items[with[n] as usize])).ok(), &less)? { now[n] = (Some(State::Changed), false) }
    for (n, (now, open)) in now.into_iter().enumerate() {
        let e = &ix.entries[n]; let p = ix.path(e); if with[n] == NONE { continue } if open { used.push(String::from_utf8_lossy(p).into_owned()) }
        match now { Some(s) => list.push((s, p.to_vec())), None => if matches!(e.kind, Kind::File(_)) { let m = &scan.items[with[n] as usize].meta; same += 1; touched += !(os::same_time((e.meta.mtime, e.meta.nanos), (m.mtime, m.nanos)) && os::same_mode(e.meta.mode, m.mode, false)) as usize } }
    }
    notes.extend(used.iter().take(5).map(|p| format!("{p} is the same, but another program has it open to write, so that may not be so for long"))); if used.len() > 5 { notes.push(format!("and {} more that another program has open to write", used.len() - 5)) }
    list.sort_unstable(); notes.extend(scan.notes); Ok(Compared { list, same, touched, files: scan.files, common, notes, skipped: scan.skipped })
}

/// What `written` found: how many files are the `same`, those that are longer now (`grown`), those that were the same and that another program has open to write (`used`), those that have `changed`, and those that could not be read again (`unread`), with what to say of that.
pub struct Written { pub same: usize, pub grown: Vec<Vec<u8>>, pub used: Vec<Vec<u8>>, pub changed: Vec<Vec<u8>>, pub unread: Vec<(Vec<u8>, String)> }
/// `pack --verify`: reads the archive `f`, which has no name yet, back from the disk, checks it as `verify` does, and compares every file with its original. `doubts`: files of which `pack` has said already that the archive may not have them as they are; they never count as the same.
/// The memory of the list `scan` is not reckoned here: `pack` needed several times as much as this does.
/// An error if the archive is damaged or has not all that was packed, or a file differs whose original has the size and the time that it had.
pub fn written(f: &File, scan: &Scan, doubts: &[Doubt], l: &Limits) -> Result<Written> {
    os::sync(f)?; let again = "the disk or the memory of this computer may be faulty: try again, and test them if it comes back";
    let not = |e: Error| if matches!(e.code, "damaged" | "not-glass" | "format") { Error::new("damaged", format!("read back from the disk, the new archive is not good, and was not kept: {}", e.msg)).fix(again) } else { e };
    let a = Archive::of(os::from_disk(f)?, f.metadata()?.len(), l.memory).map_err(not)?; let items: Vec<&Item> = scan.items.iter().collect();
    let mut r = Written { same: 0, grown: vec![], used: vec![], changed: vec![], unread: vec![] };
    for (i, now) in items.iter().zip(held(&a, scan, &items, true, doubts, None, l).map_err(not)?.now) { let p = || scan.path(i).to_vec(); match now {
        Now::Same => r.same += matches!(i.kind, Kind::File(_)) as usize, Now::Longer => r.grown.push(p()), Now::Used => r.used.push(p()), Now::Changed => r.changed.push(p()), Now::Unread(e, compared) => r.unread.push((p(), if compared { format!("was the same, but could not be looked at again after that: {e}") } else { format!("could not be read again, so it was not compared: {e}") })), Now::Doubt => {}
        Now::Other => return Err(Error::new("damaged", format!("{} is not in the new archive as it is on the disk, though its size and time are as before; the archive was not kept", String::from_utf8_lossy(&p()))).fix("a program may have written to it through a memory map, as some databases do: end it and try again. If there is none, the disk or the memory of this computer may be faulty: test them if it comes back")),
    } }
    Ok(r)
}
