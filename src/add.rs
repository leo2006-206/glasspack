//! Adding to an archive. New blocks, a new index and a new footer go after the end; nothing that is there is changed. Until the new footer is
//! complete the old one counts, so an interrupted add loses nothing: `Index::read` finds it. The next add refuses, and with --drop-unfinished cuts off the rest.
use crate::{backend::Backend, block::Worker, chunk::{self, Chunk}, format::*, input::{self, Taken}, names::Leave, os::{self, At, Lock}, pack::{fill, Gate, Report, Start}, plan::{self, Limits}, read::{hold, still, Archive}, scan::{Own, Root, Scan}, table::{Place, Table}, util::*};
use std::{collections::{HashMap, HashSet}, ffi::{OsStr, OsString}, fs::{self, File}, io::Read, path::{Path, PathBuf}};

/// `at`: folder of the archive that the paths go into; empty: the top. `force`: replace files that changed. `stdin`: the name of what the path `-` stands for.
/// `backend`: None: that of most of the archive. `exclude`: what is left out; `deletes`: the originals go afterwards; `drop`: as in `begin`.
pub struct Options { pub limits: Limits, pub backend: Option<Backend>, pub at: Vec<u8>, pub force: bool, pub gate: Gate, pub stdin: Option<Vec<u8>>, pub exclude: Vec<OsString>, pub deletes: bool, pub drop: bool }
/// `same`: files that were already there, unchanged. `replaced`: entries whose place a new file took.
pub struct Added { pub report: Report, pub scan: Scan, pub same: usize, pub replaced: usize }

/// The new data is compared with this much of the archive, the newest first; or with four times its own size, if that is more. Reading takes about as
/// long as unpacking, and a small add to a large archive should not have to read all of it.
const LOOK_BACK: u64 = 1 << 30;

/// Name inside the archive for `--at`, or another `option`.
pub fn folder_name(option: &str, s: &OsStr) -> Result<Vec<u8>> {
    let b = os::name_of(Path::new(s)); let parts: Vec<&[u8]> = b.split(|&c| c == b'/').filter(|p| !p.is_empty() && *p != b".").collect();
    if b.first() == Some(&b'/') || parts.contains(&&b".."[..]) { return Err(Error::new("name", format!("{option} must be a folder inside the archive")).fix(format!("e.g. {option} logs/2026"))) }
    Ok(parts.join(&b'/'))
}
/// A path goes in under its last name; `folder/.` stands for what is in the folder. `archive`: that it is added to, if there is one already.
pub fn root(p: &Path, at: &[u8], archive: Option<&Path>) -> Result<Root> {
    let b = p.as_os_str().as_encoded_bytes(); let end = b.iter().rposition(|&c| !os::between(c)).map_or(0, |i| i + 1); let last = b[..end].rsplit(|&c| os::between(c)).next().unwrap_or(b"");
    let mut prefix = at.to_vec(); if !at.is_empty() { prefix.push(b'/') }
    if matches!(last, b"" | b"." | b"..") || p.parent().is_none() { return if b.is_empty() { Err(Error::new("name", "an empty path")) } else { Ok(Root { prefix, ..Root::contents(p) }) } }
    if let Some(archive) = archive.filter(|a| at.is_empty() && a.file_stem() == Some(os::word(last)) && fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())) {
        let (a, n) = (shell(archive), os::word(&b[..end])); let mut inside = n.to_os_string(); inside.push("/."); let inside = shell(Path::new(&inside)); let n = n.to_string_lossy();
        return Err(Error::new("which", format!("{n} has the name of the archive: is it the folder the archive was made from?")).fix(format!("to add what is new in it: glass add {a} {inside}   to put it inside as a folder: glass add {a} --at {} {inside}", shell(Path::new(os::word(last))))));
    }
    let b = Path::new(os::word(&b[..end]));
    Ok(Root { base: b.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).into(), prefix, start: PathBuf::from(os::word(last)), given: None })
}
/// Reads the standard input, if it is one of the paths: before the archive is locked, since it may take long. What would be refused anyway is refused before.
fn taken(archive: &Path, o: &Options) -> Result<Option<Taken>> {
    let Some(name) = &o.stdin else { return Ok(None) }; let a = Archive::open(archive, o.limits.memory)?; if !a.busy { may_change(&a, archive, o.drop, o.limits.memory)? } if o.backend.is_none() { a.backend(a.index.main())?; } let full = if o.at.is_empty() { name.clone() } else { [&o.at[..], b"/", name].concat() };
    if !o.force && a.find(&full).is_some() && os::stdin_file().is_none() { return Err(Error::new("exists", format!("the archive has {} already", String::from_utf8_lossy(&full))).fix("nothing was read or added; add --force to replace it, or give another name with --name")) }
    drop(a); input::take(&os::real(archive).map_err(io_at(archive))?).map(Some)
}

/// An archive that is locked to be changed, and its index.
/// `drop`: what stands unfinished behind its last good state may be cut off; `clean` does it, once nothing else can go wrong.
pub fn begin(archive: &Path, drop: bool, l: &Limits) -> Result<(File, Archive)> {
    let f = hold(archive, true, Lock::Alone)?; let size = f.metadata()?.len(); let a = Archive::open(archive, (l.memory / 2).max(l.memory.saturating_sub(BESIDE)))?;
    if !still(a.file(), archive) || !still(&f, archive) || size != a.size + a.torn { return Err(Error::new("busy", "the archive was replaced just now").fix("try again")) } may_change(&a, archive, drop, l.memory)?; Ok((f, a))
}
/// What the index after a change is made of. `at`: where it goes; `by`: how it is packed.
pub struct Next { pub index: IndexWriter, pub blocks: Vec<Block>, pub backends: Vec<Named>, pub by: Backend, pub at: u64 }
/// Writes after the end of an archive that is locked. `fill` writes blocks, if there are any, and says what the new index is. Until its footer is complete the old one counts;
/// after an error the archive is as it was. Returns the bytes of the new index, with its copy.
pub fn append(f: &File, archive: &Path, a: &Archive, fill: impl FnOnce(&File) -> Result<Next>) -> Result<u64> {
    let end = a.index.end;
    let done = (|| -> Result<u64> {
        let n = fill(f)?; let (at, footer) = n.index.close(f, Close { format: a.index.format(), blocks: &n.blocks, backends: &n.backends, by: &n.by, at: n.at, old: Some(&a.index) })?;
        f.sync_data()?; // everything a footer speaks of is on the disk before the footer is
        if !still(f, archive) { return Err(Error::new("busy", "the archive was replaced or removed while it was being changed").fix("try again")) }
        f.write_all_at(&footer, at)?; os::sync(&f)?; Ok(at + footer.len() as u64 - n.at)
    })();
    if done.is_err() { let _ = f.set_len(end); let _ = os::sync(&f); } done
}
/// Names of files that the missing or damaged end held, and that go with it: new ones, and new versions. `None`: that cannot be known.
fn dropped(a: &Archive, memory: usize) -> Option<Vec<String>> {
    let new = a.index.lost_end(a.file(), memory)?; let ix = &a.index; let old: HashMap<&[u8], &Entry> = ix.entries.iter().map(|e| (ix.path(e), e)).collect();
    let mut v: Vec<String> = new.entries.iter().filter(|e| matches!(e.kind, Kind::File(_)) && old.get(new.path(e)).is_none_or(|o| (o.size, o.crc) != (e.size, e.crc))).map(|e| String::from_utf8_lossy(new.path(e)).into_owned()).collect(); v.sort_unstable(); Some(v)
}
fn told(v: Option<Vec<String>>) -> String { match v { None => "what that part held cannot be known".into(), Some(v) if v.is_empty() => "that part held no other files".into(), Some(v) => format!("that part held {}: {}{}", count(v.len() as u64, "file"), v[..v.len().min(3)].join(", "), if v.len() > 3 { ", ..." } else { "" }) } }
/// What was in the end that is not complete.
pub fn end_of(a: &Archive, memory: usize) -> String { told(dropped(a, memory)) }
/// An archive that is damaged or unfinished, or holds what a later glasspack would find wrong afterwards, is not changed: a program cannot know whether its end was never written, or is missing from a copy.
pub fn may_change(a: &Archive, archive: &Path, drop: bool, memory: usize) -> Result<()> {
    a.index.changeable()?;
    if let Some(h) = a.index.harm { return Err(Error::new("damaged", format!("{h}; nothing was changed")).fix(format!("copy the archive again if there is another copy; or repair it: glass compact {}", shell(archive)))) }
    if a.torn > 0 && !drop { let e = a.no_end(archive, memory, "nothing was changed"); return Err(if a.index.older { e } else { e.fix("if this is a copy, copy it again; if an add or rm was interrupted, the same command with --drop-unfinished gives up only that part") }) } Ok(())
}
pub fn given_up(a: &Archive, how: &str, held: &str) -> String { format!("the last {} of the archive were {}not complete and were {how}; {held}", plan::show(a.torn), if a.index.older { "damaged or " } else { "" }) }
/// Takes away what an interrupted add left after the end.
pub fn clean(f: &File, a: &Archive, memory: usize) -> Result<Option<String>> {
    if a.torn == 0 { return Ok(None) } let held = told(dropped(a, memory)); f.set_len(a.index.end)?; os::sync(&f)?;
    Ok(Some(given_up(a, "removed", &held)))
}

pub fn add(archive: &Path, paths: &[PathBuf], o: &Options) -> Result<Added> {
    let (archive, paths) = (&*os::as_called(archive), &input::as_called(paths)[..]);
    crate::read::open(archive, true)?;
    let leave = if o.exclude.is_empty() { None } else {
        let stdin = o.stdin.as_ref().map(|n| if o.at.is_empty() { n.clone() } else { [&o.at[..], b"/", n].concat() });
        Leave::new(&o.exclude, &paths.iter().filter(|p| !input::is_stdin(p)).map(|p| root(p, &o.at, Some(archive))).collect::<Result<Vec<_>>>()?, stdin.as_deref())?
    };
    let taken = taken(archive, o)?;
    let (f, a) = begin(archive, o.drop, &o.limits)?; let (ix, me) = (&a.index, os::id(&f)?);
    let backend = match &o.backend { Some(b) => b, None => a.backend(ix.main())? }; let reading = a.readable(); let held = ix.memory() + plan::recall(&reading, backend) / 2;
    let roots = paths.iter().map(|p| match (&taken, &o.stdin) { (Some(t), Some(n)) if input::is_stdin(p) => Ok(input::root(t, &o.at, n)), _ => root(p, &o.at, Some(archive)) }).collect::<Result<Vec<_>>>()?;
    let mut scan = Scan::new(roots, &[Own::new(me, archive, true)], leave, (o.limits.memory / 2).max(32 << 20), o.limits.threads.min(8), &|n, list, said| plan::least(backend, n, list, said * 3, held))?;
    scan.as_in(ix); let left = scan.leave.as_ref().map(|l| l.check(o.deletes)).transpose()?.unwrap_or_default();
    let other = read_already(&a, &scan, &o.limits)?; let (dropped, same) = compare(ix, &mut scan, o.force, &other)?;
    let files = |n: &HashSet<u32>| n.iter().filter(|&&i| matches!(ix.entries[i as usize].kind, Kind::File(_))).count(); let replaced = files(&dropped);

    // which blocks to look for repeats in: those of files that are being replaced, then the newest
    let budget = LOOK_BACK.max(scan.bytes.saturating_mul(4)); let mut known = 0; let mut chosen = vec![false; ix.blocks.len()];
    if scan.bytes > 0 {
        let first = dropped.iter().flat_map(|&i| ix.pieces(&ix.entries[i as usize])).map(|p| p.block as usize);
        for b in first.chain((0..ix.blocks.len()).rev()) { if !chosen[b] && a.of_block(b as u32).is_ok() && known + ix.blocks[b].raw as u64 <= budget { chosen[b] = true; known += ix.blocks[b].raw as u64 } }
    }
    let plan = plan::pack(&o.limits, backend, &scan, held + dropped.len() * 16, known)?;
    let mut table = Table::new(plan.table); if scan.bytes > 0 { recall(&a, &chosen, plan::recallers(plan.threads, &reading, backend), &mut table).map_err(|e| if e.code == "damaged" { Error { msg: format!("{}; nothing was changed", e.msg), ..e } } else { e })? }

    let index = IndexWriter::from(ix, &|i| !dropped.contains(&(i as u32)));
    let mut r = Report { files: scan.files, lost: 0, verified: None, bytes: scan.bytes, packed: 0, index: 0, repeated: 0, shaped: 0, warnings: vec![], notes: plan.notes.iter().chain(&scan.notes).cloned().chain(input::links(paths, &o.at, scan.leave.as_ref())).chain(left).collect() };
    r.notes.extend(clean(&f, &a, o.limits.memory)?);
    if scan.items.is_empty() { r.warnings = scan.skipped.iter().map(|s| format!("skipped {s}")).collect() } // nothing to write
    else {
        let mut backends = ix.backends.clone(); let number = number(&mut backends, &Named::of(backend))?; let mut size = 0;
        r.index = append(&f, archive, &a, |f| {
            let mut w = fill(&scan, &plan, backend, o.gate, Start { f: f.try_clone()?, at: ix.end, blocks: ix.blocks.clone(), index, table, backend: number })?;
            // never lose the old version of a file to a new one that cannot be read whole, or that is a mix of two states
            if !w.doubts.is_empty() {
                let old: HashSet<&[u8]> = dropped.iter().map(|&i| ix.path(&ix.entries[i as usize])).collect(); let real: HashMap<&[u8], PathBuf> = scan.items.iter().map(|i| (scan.path(i), scan.real(i))).collect();
                for d in w.doubts.iter().filter(|d| old.contains(&d.name[..])) {
                    let e = |code, why| Err(Error::new(code, format!("{} would replace the version in the archive, but it {why}; the archive is as it was", String::from_utf8_lossy(&d.name))));
                    match d.read {
                        None => return e("unreadable", "cannot be read, or not to its end").map_err(|e| e.fix("make it readable, or add the other files without it")),
                        Some((size, crc)) => if !begins_with(&real[&d.name[..]], size, crc) { return e("changed", "was rewritten while it was being read").map_err(|e| e.fix("try again, or add the other files without it")) }
                    }
                }
            }
            parents(ix, &scan, &o.at, &mut w.index);
            size = w.at - ix.end; r.repeated = w.repeated; r.shaped = w.shaped; r.warnings = w.warnings; r.lost = w.lost.0; r.files -= w.lost.0; r.bytes = r.bytes.saturating_sub(w.lost.1); Ok(Next { index: w.index, blocks: w.blocks, backends, by: backend.clone(), at: w.at })
        })?;
        r.packed = size + r.index;
        let gone = crate::change::spare(ix, &|i| dropped.contains(&(i as u32))).1 + ix.end - ix.at; if gone > 1 << 20 && gone > (a.size + r.packed) / 2 { r.notes.push(format!("about {} of the archive is no longer used; to give it back: glass compact {}", plan::show(gone), on_disk(archive))) }
    }
    Ok(Added { report: r, scan, same, replaced })
}

/// The time of what came from the standard input is that of now, and on a disk with steps of 2 s that of the version before as well. It has been read anyway, so its content is compared. Returns the entries that have the size and the time of it, but another content.
fn read_already(a: &Archive, scan: &Scan, l: &Limits) -> Result<HashSet<usize>> {
    let ix = &a.index; let given: Vec<(&crate::scan::Item, &File)> = scan.items.iter().filter_map(|i| Some((i, scan.given(i)?))).collect(); if given.is_empty() { return Ok(HashSet::new()) }
    let with: HashMap<usize, &File> = ix.entries.iter().enumerate().filter_map(|(n, e)| given.iter().find(|(i, _)| matches!(e.kind, Kind::File(_)) && e.size == i.size && ix.path(e) == scan.path(i) && os::same_time((e.meta.mtime, e.meta.nanos), (i.meta.mtime, i.meta.nanos))).map(|(_, f)| (n, *f))).collect();
    let v = crate::held::once_more(a, with.keys().copied().collect(), &|n| with[&n].try_clone().ok(), &l.without(plan::Held::Bytes(scan.memory()))).map_err(|e| if e.code == "damaged" { Error { msg: format!("{}; nothing was changed", e.msg), ..e } } else { e })?; Ok(v.into_iter().collect())
}
/// Compares the names found with those in the archive. What is already there unchanged is set aside. `other`: entries of which it is known that they are not the same. Returns the entries to drop, and how many files are the same.
fn compare(ix: &Index, scan: &mut Scan, force: bool, other: &HashSet<usize>) -> Result<(HashSet<u32>, usize)> {
    let old: HashMap<&[u8], u32> = ix.entries.iter().enumerate().map(|(i, e)| (ix.path(e), i as u32)).collect();
    // folders that need not have an entry of their own
    let mut inner: HashSet<&[u8]> = HashSet::new();
    for e in &ix.entries { let mut p = ix.path(e); while let Some(k) = memchr::memrchr(b'/', p) { p = &p[..k]; if !inner.insert(p) { break } } }
    let show = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
    let (mut dropped, mut changed, mut clash) = (HashSet::new(), vec![], None);
    let mut seen: HashMap<Vec<u8>, bool> = HashMap::new();
    for i in &scan.items { if seen.insert(scan.path(i).to_vec(), i.kind == Kind::Dir).is_some() { return Err(Error::new("repeated", format!("two of the paths give the same name, {}", show(scan.path(i)))).fix("add them one by one, with --at FOLDER for one of them")) } }
    for i in &scan.items {
        let mut p = scan.path(i);
        while let Some(k) = memchr::memrchr(b'/', p) { p = &p[..k]; if old.get(p).is_some_and(|&n| ix.entries[n as usize].kind != Kind::Dir) || seen.get(p) == Some(&false) { clash = Some(show(p)) } }
    }
    drop(seen);
    scan.set_aside(|s, i| {
        let p = s.path(i); let is_dir = i.kind == Kind::Dir;
        let Some(&n) = old.get(p) else { if !is_dir && inner.contains(p) { clash = Some(show(p)) } return true };
        let e = &ix.entries[n as usize]; let time = os::same_time((e.meta.mtime, e.meta.nanos), (i.meta.mtime, i.meta.nanos)); let mode = os::same_mode(e.meta.mode, i.meta.mode, i.kind == Kind::Dir);
        if is_dir != (e.kind == Kind::Dir) { clash = Some(show(p)); return true }
        let same = match (e.kind, i.kind) {
            (Kind::Dir, _) => time && mode,
            (Kind::Link, Kind::Link) => time && os::leads_to(&s.real(i), ix.target(e)),
            (Kind::File(_), Kind::File(_)) => time && e.size == i.size && mode && !other.contains(&(n as usize)),
            _ => false,
        };
        if !same { dropped.insert(n); if !is_dir { changed.push(show(p)) } } !same
    });
    if !os::MODES_WHOLE { for k in 0..scan.items.len() { let i = &scan.items[k]; if let Some(&n) = old.get(scan.path(i)) { let mode = os::mode_again(ix.entries[n as usize].meta.mode, i.meta.mode, i.kind == Kind::Dir); scan.items[k].meta.mode = mode } } }
    if let Some(p) = clash { return Err(Error::new("conflict", format!("{p} is a folder on one side and a file on the other")).fix("put the new files elsewhere in the archive with --at FOLDER")) }
    if !force && !changed.is_empty() {
        changed.sort_unstable(); let n = changed.len(); changed.truncate(3);
        return Err(Error::new("exists", format!("{n} of the files are in the archive in another version: {}{}", changed.join(", "), if n > 3 { ", ..." } else { "" })).fix("nothing was added; add --force to replace them, or keep both with --at FOLDER"));
    }
    let same = scan.same.iter().filter(|i| matches!(i.kind, Kind::File(_))).count(); Ok((dropped, same))
}

/// Does the file still begin with the bytes that were read? A log that has only grown does.
fn begins_with(p: &Path, size: u64, crc: u32) -> bool {
    let Ok(f) = os::open_itself(p) else { return false }; let (mut h, mut n, mut b) = (crc32fast::Hasher::new(), 0, vec![0; 1 << 16]); let mut f = f.take(size);
    loop { match f.read(&mut b) { Ok(0) => return n == size && h.finalize() == crc, Ok(k) => { h.update(&b[..k]); n += k as u64 } Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {} Err(_) => return false } }
}

/// Folders named by `--at` that are new get an entry, so that they are restored with usual permissions.
fn parents(ix: &Index, scan: &Scan, at: &[u8], w: &mut IndexWriter) {
    if at.is_empty() || scan.items.is_empty() { return }
    let newest = scan.items.iter().map(|i| i.meta.mtime).max().unwrap_or(0); // not the time now: the same add gives the same archive
    for k in memchr::memchr_iter(b'/', at).chain([at.len()]) { let p = &at[..k]; if !ix.entries.iter().any(|e| ix.path(e) == p) { w.dir(p, Meta { mode: 0o755, mtime: newest, nanos: 0 }) } }
}

/// Fills the table with what the chosen blocks hold, cut into chunks as it was when they were packed.
fn recall(a: &Archive, chosen: &[bool], threads: usize, table: &mut Table) -> Result<()> {
    let ix = &a.index; let mine = |p: &&Piece| chosen[p.block as usize] && p.len > 0; let mut pieces: Vec<Piece> = ix.pieces.iter().filter(mine).filter(|p| !p.repeat).copied().collect();
    pieces.sort_unstable_by_key(|p| (p.block, p.off));
    // what was first stored with a file that is gone, and is used by others
    let free = |v: &[Piece], p: &Piece| { let i = v.partition_point(|q| (q.block, q.off + q.len) <= (p.block, p.off)); v.get(i).is_none_or(|q| (q.block, q.off) >= (p.block, p.off + p.len)) };
    let mut more: Vec<Piece> = ix.pieces.iter().filter(mine).filter(|p| p.repeat && free(&pieces, p)).copied().collect();
    if !more.is_empty() {
        more.sort_unstable_by_key(|p| (p.block, p.off, std::cmp::Reverse(p.len))); let mut to = (0, 0); more.retain(|p| { let ok = (p.block, p.off) >= to; if ok { to = (p.block, p.off + p.len) } ok });
        pieces.extend(more); pieces.sort_unstable_by_key(|p| (p.block, p.off));
    }
    let jobs: Vec<&[Piece]> = pieces.chunk_by(|x, y| x.block == y.block).collect();
    let one = |w: &mut Worker, buf: &mut (Vec<u8>, Vec<u8>), job: &[Piece]| -> Result<Vec<(u128, Place)>> {
        a.block(job[0].block, w, &mut buf.0, &mut buf.1)?; let (mut out, mut c) = (vec![], Vec::<Chunk>::new());
        for p in job {
            c.clear(); chunk::split(&buf.1[p.off as usize..(p.off + p.len) as usize], &mut c); let mut at = Place { block: p.block, off: p.off, row: p.row, mid: p.mid };
            for c in &c { out.push((c.hash, at)); at.off += c.len; at.row += c.lines; at.mid = buf.1[at.off as usize - 1] != b'\n' }
        }
        Ok(out)
    };
    // in rounds, so that the table is filled in the same order for any number of threads
    let mut kit = (0..threads.min(jobs.len())).map(|_| Ok((a.worker()?, (vec![], vec![])))).collect::<Result<Vec<_>>>()?;
    for round in jobs.chunks(kit.len().max(1)) {
        let mut found = vec![vec![]; round.len()]; let todo = std::sync::Mutex::new(kit.iter_mut().zip(round).zip(&mut found));
        let some = || -> Result<()> { loop { let Some(((k, job), out)) = todo.lock().unwrap().next() else { return Ok(()) }; *out = one(&mut k.0, &mut k.1, job)? } };
        for r in team(round.len(), some) { r.unwrap_or_else(|| Err(Error::new("bug", "a reading thread failed")))? } drop(todo);
        for (h, p) in found.into_iter().flatten() { table.put(h, p) }
    }
    Ok(())
}
