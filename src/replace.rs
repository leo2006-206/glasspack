//! `--delete-originals`: deletes the originals once the archive holds them. Every file is compared byte for byte with the archive as read back from the disk,
//! and all of them must be equal before the first one is deleted. A file that changes after that is kept.
use crate::{format::*, names::Leave, os::{self, At, Owner, Stamp}, partial::roomy, plan::Limits, progress, read::Archive, scan::{Item, Root, Scan}, util::*};
use std::{collections::{HashMap, HashSet}, fs::{self, File}, path::{Path, PathBuf}, sync::OnceLock};

/// `kept`: what was not deleted, and why. `links`: how many of the deleted files had another name (hard links). `owned`: how many were kept for their owner or group.
#[derive(Default)]
pub struct Removed { pub files: usize, pub bytes: u64, pub links: usize, pub kept: Vec<String>, pub owned: usize }

/// Is a file as it was when it was compared? Deleting one name of a file changes the ctime for its other names (hard links): `since` is that of files of which we have deleted a name, right after that.
fn still(was: &Stamp, n: Stamp, since: &HashMap<os::Id, (i64, i64)>) -> bool { (n.id, n.size, n.mtime) == (was.id, was.size, was.mtime) && n.ctime == *since.get(&was.id).unwrap_or(&was.ctime) }

/// `folder`: the scan is all of this folder, which is to go as a whole; if `--exclude` left something out it stays, and is not renamed, so that what was left out is always where it was.
pub fn originals(archive: &Path, scan: &Scan, folder: Option<&Path>, l: &Limits) -> Result<Removed> {
    let folder = folder.filter(|_| !scan.left.any()); let twin = twins(scan);
    let items: Vec<&Item> = scan.items.iter().chain(&scan.same).collect();
    // what was written is on the disk by now; let the system forget its copy, so that the disk itself is read
    if let Ok(f) = File::open(archive) { os::forget_cached(&f) }
    let a = Archive::open(archive, l.memory)?; let ix = &a.index;
    if a.torn > 0 || ix.harm.is_some() { return Err(Error::new("unfinished", "the archive changed; no original was deleted")) }
    let names: HashMap<&[u8], usize> = ix.entries.iter().enumerate().map(|(i, e)| (ix.path(e), i)).collect();
    let differ = |p: &Path| Error::new("changed", format!("{} is not the same as in the archive; no original was deleted", p.display())).fix("the archive is complete as it was packed; add the new version with: glass add --force");
    let unseen = |p: &Path| Error::new("changed", format!("{} has the size and time of the version in the archive, but other content; no original was deleted", p.display())).fix(format!("to add it as a new version: {} and run glass add --force", os::to_touch(&shell(p))));
    let mut of: HashMap<usize, (PathBuf, OnceLock<Stamp>, bool)> = HashMap::new(); // the last: `add` took it for unchanged
    let mut found = Vec::with_capacity(items.len()); // the entry of each item
    for (k, i) in items.iter().enumerate() {
        let real = scan.real(i); let n = *names.get(scan.path(i)).ok_or_else(|| differ(&real))?; let e = &ix.entries[n]; found.push(n);
        match (i.kind, e.kind) {
            (Kind::File(_), Kind::File(_)) => { of.insert(n, (real, OnceLock::new(), k >= scan.items.len())); }
            (Kind::Link, Kind::Link) => if !os::leads_to(&real, ix.target(e)) { return Err(differ(&real)) },
            (Kind::Dir, Kind::Dir) => {}
            _ => return Err(differ(&real)),
        }
    }
    let open = |n: usize| -> Result<File> {
        let (p, stamp, _) = &of[&n]; let f = os::open_itself(p).map_err(io_at(p))?;
        let now = os::stamp(&f, &f.metadata()?)?; if *stamp.get_or_init(|| now) != now || now.size != ix.entries[n].size { return Err(differ(p)) } Ok(f)
    };
    let wanted: HashSet<(usize, u32)> = of.keys().map(|&n| ix.entries[n].path).collect(); let (of, open, unseen, differ) = (&of, &open, &unseen, &differ);
    progress::begin("compared", of.keys().map(|&n| ix.entries[n].size).sum()); a.each(l, &|e| wanted.contains(&e.path), &|| {
        let (mut held, mut buf): (Option<(usize, File)>, Vec<u8>) = (None, vec![]);
        Box::new(move |n, at, d| {
            if held.as_ref().map_or(true, |h| h.0 != n) { held = None; held = Some((n, open(n)?)) }
            buf.resize(d.len(), 0); let f = &held.as_ref().unwrap().1;
            if f.read_exact_at(&mut buf, at).is_err() || buf != d { let x = &of[&n]; return Err(if x.2 { unseen(&x.0) } else { differ(&x.0) }) } Ok(())
        })
    }, &|_| Ok(()))?; drop(names);

    let (ix, file) = a.parts(); let me = os::id(&file)?; let was = os::stamp(&file, &file.metadata()?)?; let mut file = Some(file); // it stays open, so that no other file gets its number
    let name = match (archive.parent().map(|p| os::real(if p.as_os_str().is_empty() { Path::new(".") } else { p })), archive.file_name()) { (Some(Ok(p)), Some(n)) => p.join(n), _ => archive.to_path_buf() };
    // Whom everything would belong to if it were unpacked where it was: beside a folder that goes, and inside one that stays.
    let up = |p: &Path| os::real(p).ok().and_then(|p| p.parent().map(|p| p.to_path_buf())); let mut names_of = os::OwnerNames::default();
    let beside = folder.and_then(up).and_then(|p| os::born(&p)); let mut back: HashMap<usize, Option<Owner>> = HashMap::new();
    for i in &items { let (n, r) = scan.root(i); back.entry(n).or_insert_with(|| {
        let (top, beside) = match folder { Some(p) => (p.to_path_buf(), beside), None if r.start.as_os_str().is_empty() => return os::born(&r.base), None => (r.base.join(&r.start), os::born(&r.base)) };
        let stays = fs::symlink_metadata(&top).is_ok_and(|m| m.is_dir() && (os::special(&top, &m).is_some() || os::foreign(&m, beside, &mut names_of).is_some())); if stays { os::born(&top) } else { beside }
    }); }
    // What `unpack` would leave out is kept. `rule`: how the disk of each input takes names, `lost`: for each of these what has the name of another one there, in a new folder.
    let all = || ix.entries.iter().enumerate().map(|(i, e)| (i, ix.path(e), e.kind == Kind::Dir));
    let mut lost: HashMap<(u64, bool), HashMap<usize, String>> = HashMap::new(); let mut rule: HashMap<usize, (u64, bool)> = HashMap::new(); let here = |p: &Path| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() };
    if os::FOLDERS_MEET { for (n, r) in items.iter().map(|i| scan.root(i)) { if rule.contains_key(&n) { continue }
        let near = folder.and_then(up).unwrap_or_else(|| here(&r.base)); let k = os::rules(&near).map_err(io_at(&near))?; rule.insert(n, k);
        lost.entry(k).or_insert_with(|| os::refused(&near.join(format!(".glass-new-{}", std::process::id())), &mut all()).into_iter().collect());
    } }
    let elsewhere: HashMap<usize, String> = os::one_elsewhere(&mut all()).into_iter().collect();
    // Too long with the folders in which `unpack` works: in the same place, by its whole path as `unpack` takes a folder that is there, or in one with the name of the archive beside it;
    // and with room for the longest name of a working folder, for something else may have the usual one by then.
    let mut far: HashMap<usize, String> = HashMap::new(); if os::PATHS_END {
        let mut at: HashMap<(&Path, bool), Vec<usize>> = HashMap::new(); for (i, &n) in items.iter().zip(&found) { let r = scan.root(i).1; at.entry((&r.base, r.start.as_os_str().is_empty())).or_default().push(n) }
        for ((base, whole), v) in at { let base = here(base); let base = os::real(&base).unwrap_or(base); let beside = roomy(&if whole { base.parent().map_or(PathBuf::from("."), here) } else { base.clone() }).join(archive.file_stem().unwrap_or_default());
            for to in [roomy(&base), beside] { far.extend(os::refused(&to, &mut v.iter().map(|&n| (n, ix.path(&ix.entries[n]), ix.entries[n].kind == Kind::Dir)).filter(|x| to.as_os_str().len() + x.1.len() > 143 /* less is enough on every disk */))) } }
    }
    let lost = |i: &Item, n: usize| rule.get(&scan.root(i).0).and_then(|k| lost[k].get(&n)).or_else(|| far.get(&n)).map(|why| format!("here unpack would leave it out: {why}")).or_else(|| elsewhere.get(&n).map(|other| format!("unpack would make only one of it and {other} in another place")));
    // a folder gets another name first: an interrupted run then cannot be taken for a folder with few files in it
    let moved = folder.map(|p| -> Result<(PathBuf, PathBuf)> { let real = os::real(p).map_err(io_at(p))?; let to = leaving(&real);
        if fs::symlink_metadata(&to).is_ok() { return Err(Error::new("exists", format!("{} is in the way; no original was deleted", to.display())).fix("if an interrupted --delete-originals left it, it may hold files that are nowhere else: look at it, then move it away")) }
        if os::FOLDERS_WAIT && name.starts_with(&real) { file = None }
        if let Some(why) = os::move_away(&real, &to).map_err(|e| Error::new("io", format!("{}: {e}; no original was deleted", real.display())))? { return Err(Error::new("kept", why)) } Ok((real, to)) }).transpose();
    let moved = match moved { Err(e) if e.code == "kept" => return Ok(Removed { kept: vec![format!("kept {} and all that is in it: {}", folder.unwrap_or(Path::new("")).display(), e.msg)], ..Default::default() }), m => m? };
    let place = |i: &Item| match &moved { Some((_, m)) => m.join(os::path_of(scan.path(i)).expect("found by the scan")), None => scan.real(i) };
    let mut r = Removed::default(); let mut since = HashMap::new();
    let mut dirs = vec![];
    // Is it still our archive that has its name? Another may have been put there, by a `pack --force` say. The folder may have been moved with the archive in it.
    let name = match &moved { Some((real, m)) => name.strip_prefix(real).map_or(name.clone(), |rest| m.join(rest)), None => name };
    if file.is_none() { file = File::open(&name).ok().filter(|f| f.metadata().is_ok_and(|m| os::stamp(f, &m).is_ok_and(|s| s == was))) } let same = file.is_some();
    let ours = || same && os::id_at(&name).is_ok_and(|x| x == me);
    for (i, &n) in items.iter().zip(&found) {
        let p = place(i); let back = back[&scan.root(i).0]; let mut foreign = false;
        let mut special = |p: &Path, m: &fs::Metadata| os::special(p, m).or_else(|| { let e = os::foreign(m, back, &mut names_of); foreign = e.is_some(); e });
        if i.kind != Kind::Dir && !ours() { r.kept.push(format!("kept {} and what comes after it: {} is no longer the archive that was compared", String::from_utf8_lossy(scan.path(i)), archive.display())); break }
        let gone = if let Some(e) = twin(i).or_else(|| lost(i, n)) { Err(e) } else { match i.kind {
            Kind::Dir => { match fs::symlink_metadata(&p).ok().and_then(|m| special(&p, &m)) { Some(e) => Err(e), None => { dirs.push((p, scan.path(i))); continue } } }
            Kind::Link => if !os::leads_to(&p, ix.target(&ix.entries[n])) { Err("it changed".into()) } else { match fs::symlink_metadata(&p).ok().and_then(|m| os::foreign(&m, back, &mut names_of)) { Some(e) => { foreign = true; Err(e) } None => if let Some(e) = os::special_link(&p) { Err(e) } else { os::remove_link(&p).map_err(|e| e.to_string()) } } },
            Kind::File(_) => match fs::symlink_metadata(&p) {
                Ok(m) if of[&n].1.get().is_some_and(|s| os::stamp_at(&p, &m).is_ok_and(|n| still(s, n, &since))) && os::same_mode(os::mode(&m) & 0o7777, ix.entries[n].meta.mode, false) => match special(&p, &m) {
                    Some(e) => Err(e),
                    None => { let linked = of[&n].1.get().is_some_and(|s| s.links > 1);
                        (if linked { os::delete_name(&p) } else { os::remove_file(&p).map(|_| None) }).map(|s| { r.files += 1; r.bytes += m.len(); r.links += linked as usize; if let Some(s) = s { if of[&n].1.get().is_some_and(|x| (x.size, x.mtime) == (s.size, s.mtime)) { since.insert(s.id, s.ctime); } } }).map_err(|e| e.to_string()) }
                },
                Ok(_) => Err("it changed".into()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()) /* gone already, perhaps under another path that leads to it */, Err(e) => Err(e.to_string()),
            },
        } };
        r.owned += foreign as usize; if let Err(e) = gone { r.kept.push(format!("kept {}: {e}", String::from_utf8_lossy(scan.path(i)))) }
    }
    // folders that are empty now, the deepest first; one that is not empty holds something kept or new
    dirs.sort_unstable_by(|a, b| b.cmp(a));
    for (d, name) in dirs { if os::remove_dir(&d).is_err() && fs::symlink_metadata(&d).is_ok() {
        if folder.is_none() && r.kept.is_empty() && !only(&d, me, scan.leave.as_ref().map(|l| (l, name))) { r.kept.push(format!("kept {}: something new is in it, or it cannot be deleted", d.display())) }
    } }
    if let Some((real, m)) = moved {
        if os::FOLDERS_WAIT { drop(file.take()) }
        let own = fs::symlink_metadata(&m).ok().and_then(|x| os::special(&m, &x).or_else(|| { let e = os::foreign(&x, beside, &mut names_of); r.owned += e.is_some() as usize; e })); if let Some(e) = &own { r.kept.push(format!("kept {}: {e}", real.display())) }
        if own.is_some() || os::remove_dir(&m).is_err() {
            if let Err(e) = fs::rename(&m, &real) { r.kept.push(format!("what was kept is now in {}, for {} is there again and could not be replaced: {e}", m.display(), real.display())); return Ok(r) }
            if r.kept.is_empty() && !only(&real, me, None) { r.kept.push(format!("kept {}: something new is in it, or it cannot be deleted", real.display())) }
        }
    }
    Ok(r)
}
/// Is nothing left in this folder but the archive, and what `--exclude` left out? `leave`: that, and the folder's name in the archive.
fn only(d: &Path, me: os::Id, leave: Option<(&Leave, &[u8])>) -> bool {
    fs::read_dir(d).is_ok_and(|mut l| l.all(|e| e.is_ok_and(|e| e.metadata().is_ok_and(|m| {
        let name = leave.map(|(l, n)| (l, [n, b"/", &os::name_of(Path::new(&e.file_name()))].concat())); if name.as_ref().is_some_and(|(l, n)| l.out(n, m.is_dir())) { return true }
        if m.is_dir() { only(&e.path(), me, name.as_ref().map(|(l, n)| (*l, &n[..]))) } else { os::is(&m, || e.path(), me) }
    }))))
}
/// The same file can be found under two of the inputs, and `--exclude` leave it out under one of its names only: then it stays, and this says why.
fn twins(scan: &Scan) -> impl Fn(&Item) -> Option<String> + '_ {
    let roots = scan.all_roots(); let real = |p: &Path| os::real(p).ok(); let seen = std::cell::RefCell::new(HashMap::<PathBuf, Option<PathBuf>>::new());
    let bases: Vec<(PathBuf, &Root)> = if scan.left.any() && roots.len() > 1 { roots.iter().filter(|r| r.given.is_none()).filter_map(|r| Some((real(if r.base.as_os_str().is_empty() { Path::new(".") } else { &r.base })?, r))).collect() } else { vec![] };
    move |i| {
        let l = scan.leave.as_ref().filter(|_| !bases.is_empty())?; let p = scan.real(i); let up = p.parent().map_or(Path::new("."), |p| if p.as_os_str().is_empty() { Path::new(".") } else { p });
        let up = seen.borrow_mut().entry(up.to_path_buf()).or_insert_with(|| real(up)).clone()?; let p = up.join(p.file_name()?);
        bases.iter().find_map(|(b, r)| {
            let rest = p.strip_prefix(b).ok()?; if !rest.starts_with(&r.start) { return None } let n = [&r.prefix[..], &os::name_of(rest)].concat();
            l.out(&n, i.kind == Kind::Dir).then(|| format!("--exclude leaves it out as {}", String::from_utf8_lossy(&n)))
        })
    }
}
const LEAVING: &str = ".glass-deleting";
/// The name a folder has while it is being deleted.
pub fn leaving(p: &Path) -> PathBuf { let mut s = p.as_os_str().to_owned(); s.push(LEAVING); s.into() }
