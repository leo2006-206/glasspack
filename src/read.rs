//! Reading archives: list, single files, everything.
use crate::{backend::Backend, block::Worker, format::*, holes::{hurt, Hurt}, os::{self, At, Lock}, partial::{like_ours, Partial}, plan::{self, Limits, Reading}, progress, transform::CLASSES, util::*};
use std::{collections::{HashMap, HashSet}, fs::{self, File, OpenOptions}, io::Write,
    path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::*}, Mutex}};
use xxhash_rust::xxh3::xxh3_64;

/// `backends`: those the index names, or why this one cannot be used here. `size`: bytes that belong to it. `torn`: bytes after that, left by an interrupted `add`; or, if `busy`, being written by one now.
pub struct Archive { f: File, pub size: u64, pub index: Index, pub torn: u64, pub busy: bool, backends: Vec<Result<Backend>> }

pub type Sink<'s> = Box<dyn FnMut(usize, u64, &[u8]) -> Result<()> + 's>;

/// `lost`: files that are damaged, and were not restored, each with the name of the file that has its good parts, if one was made.
/// `refused`: files, folders and links that this system or this disk cannot have, each with the reason.
pub struct Unpacked { pub files: usize, pub bytes: u64, pub notes: Vec<String>, pub refused: Vec<String>, pub lost: Vec<(Hurt, Option<Vec<u8>>)> }
/// `blocks` that cannot be read, true: for want of a newer glasspack; and the `files` they belong to, or whose checksum is wrong: one for each entry.
struct Lost { files: Vec<AtomicBool>, blocks: Mutex<HashMap<u32, bool>> }
/// What to do about damage.
pub const ANOTHER: &str = "copy the archive again if there is another copy";
/// A piece of a file, seen from the block.
struct Use { block: u32, off: u32, len: u32, file: u32, at: u64, lines: u32, open: bool }

/// An archive that cannot be opened; if there is none of this name, with one that may be meant.
pub fn missing(p: &Path) -> impl Fn(std::io::Error) -> Error + '_ { move |e| { let there = e.kind() != std::io::ErrorKind::NotFound; let x = io_at(p)(e); match meant(p) { Some((m, r)) if !there => x.fix(m).run(r), _ => x } } }
/// Which archive the user may have meant: `logs` for `logs.glass`, or a name with a slip in it. If none is like it: those that are there.
fn meant(p: &Path) -> Option<(String, Option<Run>)> {
    let name = p.file_name()?.to_str()?; let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut there: Vec<String> = fs::read_dir(dir).ok()?.take(10_000).flatten().filter(|e| !e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".glass")).collect();
    let stem = |n: &str| n.strip_suffix(".glass").unwrap_or(n).to_string(); let stems: Vec<String> = there.iter().map(|n| stem(n)).collect();
    let typed = match name.rsplit_once('.') { Some((s, e)) if closest(e, ["glass"].into_iter()).is_some() => s.into(), _ => stem(name) };
    let Some(near) = closest(&typed, stems.iter().map(|s| s.as_str())) else {
        if there.is_empty() { return None } there.sort_unstable(); let n = there.len(); there.truncate(5); let there: Vec<String> = there.iter().map(|n| shell(Path::new(n))).collect();
        return Some((format!("the archives {}: {}{}", if dir == Path::new(".") { "here".into() } else { format!("in {}", shell(dir)) }, there.join(", "), if n > 5 { ", ..." } else { "" }), None))
    };
    if format!("{near}.glass") == name { return None } let q = p.with_file_name(format!("{near}.glass")); Some((format!("did you mean {}?", shell(&q)), Some(Run::Swap(p.into(), q.into()))))
}

/// Opens an archive, the only way to do it: what is no file is an error at once. Looked at before, for to open a device can do something, and a pipe would wait; and after, for that is what is read. `write`: to change it too.
pub fn open(p: &Path, write: bool) -> Result<File> {
    let file = |m: &fs::Metadata| if m.is_file() { Ok(()) } else if m.is_dir() { let e = Error::new("not-glass", format!("{} is not a file", p.display())).fix("give the .glass file"); Err(match meant(p) { Some((m, r)) => e.fix(m).run(r), None => e }) }
        else { Err(Error::new("not-glass", format!("{}: it is {}, not a file", p.display(), os::what(m))).fix("give the .glass file")) };
    file(&fs::metadata(p).map_err(missing(p))?)?; let f = if write { OpenOptions::new().read(true).write(true).open(p) } else { os::open_at_once(p) }.map_err(missing(p))?; file(&f.metadata()?)?; Ok(f)
}

impl Archive {
    pub fn open(p: &Path, limit: usize) -> Result<Archive> { Self::open_by(p, limit, Ok) }
    /// The same, but all that is read of it comes from the disk itself.
    pub fn from_disk(p: &Path, limit: usize) -> Result<Archive> { Self::open_by(p, limit, |f| os::from_disk(&f)) }
    fn open_by(p: &Path, limit: usize, by: fn(File) -> std::io::Result<File>) -> Result<Archive> {
        let f = by(open(p, false)?)?; let m = f.metadata()?;
        let which = |e: Error| if matches!(e.code, "not-glass" | "format" | "damaged") { Error { msg: format!("{}: {}", p.display(), e.msg), ..e } } else { e }; // of several archives, or of a name and an archive
        let mut a = Self::of(f, m.len(), limit).map_err(which)?;
        // An add may have ended since we looked at the length: what seemed left over is then part of it. While we hold the lock no other can begin.
        if a.torn > 0 && !a.busy && os::lock(&a.f, Lock::Shared).is_ok() { let now = a.f.metadata()?.len(); if now != m.len() { a = Self::of(a.f.try_clone()?, now, limit).map_err(which)? } os::unlock(&a.f) }
        Ok(a)
    }
    pub fn of(f: File, size: u64, limit: usize) -> Result<Archive> {
        let index = Index::read(&f, size, limit)?; let torn = size - index.end;
        let busy = torn > 0 && os::lock(&f, Lock::Shared).is_err(); if torn > 0 && !busy { os::unlock(&f) }
        let backends = index.backends.iter().map(Backend::of_archive).collect();
        Ok(Archive { f, size: index.end, torn, busy, backends, index })
    }
    /// What to tell the user about an archive that is not as it should be, though it can be read.
    pub fn note(&self) -> Option<String> {
        if self.busy { Some("another glasspack is changing this archive; this is how it was before".into()) } else if self.torn == 0 { self.index.harm.map(|h| format!("{h}; no file is missing from the list, and glass verify checks them all")) }
        else if self.index.older { Some(format!("the last {} of the archive are damaged or not complete, so this is an older state of it: later changes are missing", plan::show(self.torn))) }
        else { Some(format!("the last {} of the archive are not complete (an interrupted add or rm, or a copy cut short) and were left out: this is the archive as it was before", plan::show(self.torn))) }
    }
    /// What to do about an end that is not complete.
    pub fn way_out(&self, archive: &Path) -> String { let c = format!("glass compact {} --drop-unfinished", shell(archive)); if self.index.older { format!("copy the archive again if there is another copy; if not, to go on from this older state: {c}") } else { format!("if this is a copy, copy it again; if an add or rm was interrupted, to give up only that part: {c}") } }
    /// An end that is not complete, and what it held, as an error: for what must not end as if all were well. `rest`: what to say of the files that are there.
    pub fn unfinished(&self, archive: &Path, memory: usize, rest: &str) -> Option<Error> { (self.torn > 0 && !self.busy).then(|| self.no_end(archive, memory, rest)) }
    /// The same if it is known that no other glasspack is at work: `busy` is also set by a lock of our own.
    pub fn no_end(&self, archive: &Path, memory: usize, rest: &str) -> Error {
        Error::new("unfinished", format!("the last {} of the archive are {}; {}; {rest}", plan::show(self.torn), if self.index.older { "damaged or not complete, and later changes are missing" } else { "not complete (an interrupted add or rm, or a copy cut short)" }, crate::add::end_of(self, memory))).fix(self.way_out(archive))
    }
    /// Listing works without it. An error if it is a command that the user does not allow. `i`: its number in the list.
    pub fn backend(&self, i: u8) -> Result<&Backend> { self.backends[i as usize].as_ref().map_err(|e| Error { code: e.code, msg: e.msg.clone(), fix: e.fix.clone(), run: None }) }
    /// The backend of a block.
    pub fn of_block(&self, i: u32) -> Result<&Backend> { self.backend(self.index.blocks[i as usize].backend) }
    /// What it takes to read these blocks; an error if one of them cannot be read here.
    pub fn reading(&self, blocks: impl Iterator<Item = u32>) -> Result<Reading> {
        let mut seen = vec![false; self.backends.len()]; for b in blocks { let k = self.index.blocks[b as usize].backend; if !std::mem::replace(&mut seen[k as usize], true) { self.backend(k)?; } }
        Ok(Reading::of(self.backends.iter().zip(seen).filter(|x| x.1).filter_map(|x| x.0.as_ref().ok())))
    }
    /// The same for every block that can be read here.
    pub fn readable(&self) -> Reading { Reading::of(self.backends.iter().flatten()) }
    /// Tools to read with; each block turns them to its backend.
    pub fn worker(&self) -> Result<Worker> { Worker::new(self.backends.iter().flatten().next().unwrap_or(&Backend { kind: crate::backend::Kind::Store, level: 0, block: self.index.block })) }
    pub fn file(&self) -> &File { &self.f }
    pub fn parts(self) -> (Index, File) { (self.index, self.f) }

    /// Reads the packed bytes of a block and checks them.
    pub fn load(&self, i: u32, packed: &mut Vec<u8>) -> Result<()> {
        let b = &self.index.blocks[i as usize];
        packed.clear(); packed.resize(b.len as usize, 0); self.f.read_exact_at(packed, b.off).map_err(|e| if os::bad_spot(&e) { corrupt(&format!("block {i} cannot be read: {e}")) } else { e.into() })?;
        if xxh3_64(packed) != b.hash { return Err(corrupt(&format!("checksum of block {i}")).fix("glass verify says which files are damaged and which are good; glass unpack restores the good ones, and with --partial also the good parts of the others")) } Ok(())
    }
    pub fn block(&self, i: u32, w: &mut Worker, packed: &mut Vec<u8>, raw: &mut Vec<u8>) -> Result<()> {
        w.turn(self.of_block(i)?)?; self.load(i, packed)?; raw.clear(); w.unpack(packed, self.index.blocks[i as usize].raw as usize, raw)
    }

    pub fn find(&self, path: &[u8]) -> Option<&Entry> {
        let p = path.strip_prefix(b"./").unwrap_or(path); self.index.entries.iter().find(|e| self.index.path(e) == p)
    }

    /// Writes a file, or lines `from..=to` of it (counted from 1), to `out`.
    pub fn cat(&self, e: &Entry, lines: Option<(u64, u64)>, l: &Limits, out: &mut dyn Write) -> Result<()> { self.lines(l)?.cat(e, lines, out) }
    /// For reading several stretches of lines.
    pub fn lines(&self, l: &Limits) -> Result<Lines<'_>> { Ok(Lines { a: self, threads: plan::read(l, &self.readable(), self.index.memory(), 1)?.0, kit: vec![], mark: None }) }

    /// Unpacks every block that `want`ed files need, once, on several threads. Each file's bytes are checked against its checksum.
    /// `sink` makes each thread its own receiver of (entry number, position in the file, bytes); `done` is called when a file is complete.
    pub fn each<'s>(&self, l: &Limits, want: &dyn Fn(&Entry) -> bool, sink: &(dyn Fn() -> Sink<'s> + Sync), done: &(dyn Fn(usize) -> Result<()> + Sync)) -> Result<Vec<String>> { self.all_of(l, want, sink, done, false, None) }
    /// `count`: also compare the lines with what the index says of them. With `lost`, damage is no error: the files that it touches are marked there, are never `done`, and the others go on. The same for what only a later glasspack can read.
    fn all_of<'s>(&self, l: &Limits, want: &dyn Fn(&Entry) -> bool, sink: &(dyn Fn() -> Sink<'s> + Sync), done: &(dyn Fn(usize) -> Result<()> + Sync), count: bool, lost: Option<&Lost>) -> Result<Vec<String>> {
        let ix = &self.index;
        let mut uses = Vec::with_capacity(ix.pieces.len());
        for (i, e) in ix.entries.iter().enumerate() {
            if !matches!(e.kind, Kind::File(_)) || !want(e) { continue }
            let mut at = 0; for p in ix.pieces(e) { uses.push(Use { block: p.block, off: p.off, len: p.len, file: i as u32, at, lines: p.lines, open: p.open }); at += p.len as u64 }
        }
        uses.sort_unstable_by_key(|u| (u.block, u.file, u.at));
        let state: Vec<(AtomicU64, AtomicU32)> = ix.entries.iter().map(|e| (AtomicU64::new(e.size), AtomicU32::new(0))).collect();
        let jobs: Vec<&[Use]> = uses.chunk_by(|a, b| a.block == b.block).collect();
        let used = ix.memory() + uses.capacity() * 32 + state.len() * 16 + jobs.len() * 16;
        let empty: Vec<usize> = ix.entries.iter().enumerate().filter(|(_, e)| matches!(e.kind, Kind::File(_)) && e.size == 0 && want(e)).map(|x| x.0).collect();
        let (threads, notes) = plan::read(l, &self.reading(jobs.iter().map(|j| j[0].block).filter(|&b| lost.is_none() || !matches!(self.of_block(b), Err(e) if e.code == "newer")))?, used, jobs.len() + empty.len())?;
        let finish = |i: usize| { let e = &ix.entries[i]; if state[i].1.load(Acquire) != e.crc { if let Some(l) = lost { l.files[i].store(true, Relaxed); return Ok(()) } return Err(corrupt(&format!("checksum of {}", String::from_utf8_lossy(ix.path(e))))) } done(i) };
        let (next, stop, error) = (AtomicUsize::new(0), AtomicBool::new(false), Mutex::new(None::<(usize, Error)>));
        let work = |now: &AtomicUsize| -> Result<()> {
            let (mut w, mut packed, mut raw, mut sink) = (self.worker()?, vec![], vec![], sink()); let mut doing = 0; // bytes of the block at hand
            while !stop.load(Relaxed) {
                let n = next.fetch_add(1, Relaxed); now.store(n, Relaxed);
                if let Some(&i) = empty.get(n) { sink(i, 0, &[])?; finish(i)?; continue }
                let Some(job) = jobs.get(n - empty.len()) else { break };
                progress::add(std::mem::replace(&mut doing, job.iter().map(|u| u.len as u64).sum()));
                if let Err(e) = self.block(job[0].block, &mut w, &mut packed, &mut raw) { match lost { Some(l) if matches!(e.code, "damaged" | "newer" | "backend") => { l.blocks.lock().unwrap().insert(job[0].block, e.code == "newer"); for u in *job { l.files[u.file as usize].store(true, Relaxed) } continue } _ => return Err(e) } }
                for u in *job {
                    if lost.is_some_and(|l| l.files[u.file as usize].load(Relaxed)) { continue }
                    let d = &raw[u.off as usize..(u.off + u.len) as usize]; let i = u.file as usize; sink(i, u.at, d)?;
                    if count && u.len > 0 && (memchr::memchr_iter(b'\n', d).count() != u.lines as usize || (d.last() != Some(&b'\n')) != u.open) { return Err(corrupt(&format!("number of lines of {}", String::from_utf8_lossy(ix.path(&ix.entries[i]))))) }
                    // CRC-32 is linear: the file's value is the XOR of each piece's value moved to its place
                    let mut c = crc32fast::Hasher::new_with_initial_len(crc32fast::hash(d), u.len as u64);
                    let after = ix.entries[i].size - u.at - u.len as u64; if after > 0 { c.combine(&crc32fast::Hasher::new_with_initial_len(0, after)) }
                    state[i].1.fetch_xor(c.finalize(), AcqRel);
                    if state[i].0.fetch_sub(u.len as u64, AcqRel) == u.len as u64 { finish(i)? }
                }
            }
            progress::add(doing); Ok(())
        };
        if jobs.len() + empty.len() > 0 { team(threads.min(jobs.len() + empty.len()), || {
            let now = AtomicUsize::new(0); let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&now))).unwrap_or_else(|_| Err(Error::new("bug", "a reading thread failed")));
            // the first in the archive is told, not the first that a thread came upon: all jobs before it have been taken, and are finished
            if let Err(e) = r { stop.store(true, Relaxed); let (n, mut x) = (now.into_inner(), error.lock().unwrap()); if x.as_ref().is_none_or(|x| n < x.0) { *x = Some((n, e)) } }
        }); }
        match error.into_inner().unwrap() { Some((_, e)) => Err(e), None => Ok(notes) }
    }

    /// The files that are not whole, and what is lost of each, in archive order.
    fn hurts(&self, lost: Lost) -> Vec<Hurt> { let bad = lost.blocks.into_inner().unwrap(); lost.files.iter().enumerate().filter(|x| x.1.load(Relaxed)).map(|x| hurt(&self.index, x.0, &bad)).collect() }
    fn none_lost(&self) -> Lost { Lost { files: self.index.entries.iter().map(|_| AtomicBool::new(false)).collect(), blocks: Default::default() } }
    /// The same, after reading everything: for an archive of which it is known that something is wrong.
    pub fn survey(&self, l: &Limits, want: &dyn Fn(&Entry) -> bool) -> Result<Vec<Hurt>> { let lost = self.none_lost(); self.all_of(l, want, &|| Box::new(|_, _, _| Ok(())), &|_| Ok(()), false, Some(&lost))?; Ok(self.hurts(lost)) }
    /// Writes the good parts of a file: whole lines of a text; of any other what there is, at its place, and zeros between.
    fn put_part(&self, h: &Hurt, f: &File, l: &Limits) -> Result<()> {
        let e = &self.index.entries[h.entry];
        if h.lines { let mut o = std::io::BufWriter::with_capacity(1 << 16, f); let mut r = self.lines(l)?; for x in h.good() { r.cat(e, Some(x), &mut o)? } o.flush()? } else {
            f.set_len(e.size)?; let (mut w, mut packed, mut raw, mut has, mut at) = (self.worker()?, vec![], vec![], None, 0);
            for p in self.index.pieces(e).iter().filter(|p| p.len > 0) { if !h.lost.iter().any(|x| x.0 <= at && at <= x.1) { if has != Some(p.block) { self.block(p.block, &mut w, &mut packed, &mut raw)?; has = Some(p.block) } f.write_all_at(&raw[p.off as usize..(p.off + p.len) as usize], at)? } at += p.len as u64 }
        }
        os::set_mode(f, e.meta.mode & 0o777)?; set_time(f, &e.meta)
    }
    /// The same as a file beside where the whole one belongs. Its name ends with .partial, and is never one that is there.
    pub fn unpack_part(&self, h: &Hurt, dest: &Path, l: &Limits) -> Result<PathBuf> {
        let mut n = 1;
        loop { let p = PathBuf::from(os::word(&partial_name(dest.as_os_str().as_encoded_bytes(), n))); n += 1; match os::new_file(&p) { Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {} f => { let f = f.map_err(io_at(&p))?; return match self.put_part(h, &f, l) { Ok(()) => Ok(p), Err(e) => { let _ = fs::remove_file(&p); Err(e) } } } } }
    }
    /// Reads everything and checks every checksum; `sink` gets the files as in `each`.
    pub fn verify<'s>(&self, l: &Limits, sink: &(dyn Fn() -> Sink<'s> + Sync)) -> Result<Vec<String>> { self.check_paths()?; let n = self.all_of(l, &|_| true, sink, &|_| Ok(()), true, None)?;
        let files = self.index.entries.iter().filter(|e| matches!(e.kind, Kind::File(_))).count(); if let Some(e) = self.unfinished(Path::new("ARCHIVE"), l.memory, &match files { 0 => "there was no file before".into(), 1 => "the one file from before is good".to_string(), n => format!("all {n} files from before are good") }) { return Err(e) }
        let whole = match self.index.harm { Some(h) => Err(corrupt_list(h)), None => self.index.check_copy(&self.f, l.memory) };
        // `compact` in place refuses if a block that no file uses is damaged too
        whole.map_err(|e| if e.code == "damaged" && self.unused().is_err() { e.fix("copy the archive again if there is another copy; or make a sound one of it: glass compact ARCHIVE -o NEW.glass (a block that no file uses is damaged too, so it cannot be repaired in place)") } else { e })?; Ok(n)
    }
    /// The same before the archive is replaced by a repaired one; also the blocks that no file uses must be good.
    pub fn whole(&self, archive: &Path, l: &Limits) -> Result<()> {
        self.all_of(l, &|_| true, &|| Box::new(|_, _, _| Ok(())), &|_| Ok(()), true, None)?;
        self.unused().map_err(|e| if matches!(e.code, "damaged" | "newer") { Error::new(e.code, format!("{}; no file uses this block, but the archive was left as it is", e.msg)).fix(format!("a sound archive without it, beside this one: glass compact {} -o NEW.glass", shell(archive))) } else { e })
    }
    /// Reads the blocks that no file uses.
    fn unused(&self) -> Result<()> {
        let (mut w, mut packed, mut raw) = (self.worker()?, vec![], vec![]);
        for i in self.idle() { self.block(i, &mut w, &mut packed, &mut raw)? } Ok(())
    }
    /// The same, but only their checksums, which costs next to nothing: before `compact` in place throws them away. A damaged one may hold good lines of a file that was taken off the list.
    pub fn unread(&self, archive: &Path) -> Result<()> {
        let mut b = vec![]; if self.idle().into_iter().all(|i| self.load(i, &mut b).is_ok()) { return Ok(()) } let to = shell(archive);
        Err(Error::new("damaged", "a file that was removed or replaced is damaged, and compact would throw away its good lines too; the files that glass ls shows are not affected").fix(format!("if that file is needed, keep this archive, and look for an older copy, where glass unpack --partial saves the good lines; if not, make a new archive without it: glass compact {to} -o NEW.glass")))
    }
    fn idle(&self) -> Vec<u32> {
        let mut used = vec![false; self.index.blocks.len()]; for e in &self.index.entries { for p in self.index.pieces(e).iter().filter(|p| p.len > 0) { used[p.block as usize] = true } } (0..used.len() as u32).filter(|&i| !used[i as usize]).collect()
    }

    /// Names must stay inside the target folder and must not repeat.
    pub fn check_paths(&self) -> Result<()> {
        let mut seen = HashSet::new();
        for e in &self.index.entries {
            let p = self.index.path(e);
            if p.is_empty() || p.contains(&0) || p.split(|&c| c == b'/').any(|s| s.is_empty() || s == b"." || s == b"..") || !seen.insert(p) {
                return Err(Error::new("unsafe-path", format!("the archive holds an unsafe or repeated name: {:?}", String::from_utf8_lossy(p))));
            }
        }
        Ok(())
    }

    /// Restores the files that match into `dest`. A new folder gets its name only when everything is there. One that is there stays; with `into` it may also hold files:
    /// everything is unpacked and checked in a folder of its own inside it, and then moved to its place; nothing that is there is ever overwritten.
    /// Files that are damaged are left out, and `Unpacked::lost` names them; if there is no good one, that is an error, and nothing is written. With `partial` the good parts of them are written as NAME.partial.
    pub fn unpack(&self, dest: &Path, want: &dyn Fn(&Entry) -> bool, into: bool, partial: bool, l: &Limits) -> Result<Unpacked> {
        self.check_paths()?; let mut inside = false; let named = dest;
        let real; let dest = if fs::symlink_metadata(dest).is_ok() {
            let no = |why: &str| Error::new("exists", format!("{} {why}", dest.display())).fix("name a new folder with -o"); real = os::real(dest).map_err(|_| no("is a link to nothing"))?;
            // an empty folder stays the one it is, with its owner, permissions and access lists, and the folder around it need not be writable
            let dev = |p: &Path| os::id_at(p).map(|i| i.0).ok();
            if fs::read_dir(&real).is_ok_and(|mut d| d.next().is_none()) {
                if !into && (std::env::current_dir().is_ok_and(|c| c == real) || real.parent().map_or(true, |p| dev(p) != dev(&real))) { return Err(no("is the current folder, or where a disk is mounted")) } inside = true
            }
            &real
        } else { dest };
        match fs::read_dir(dest) {
            Ok(mut d) => if d.next().is_some() {
                if !into { return Err(Error::new("exists", format!("{} already exists and is not empty", named.display())).fix(format!("choose another folder with -o; or, to put the files in it without overwriting any: -o {}", shell(named)))) } inside = true
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory && fs::metadata(dest).is_ok() => return Err(Error::new("exists", format!("{} is there already and is not a folder", named.display())).fix("name a new folder with -o")),
            Err(e) => return Err(io_at(dest)(e)),
        }
        // names that this system cannot have, or not beside each other
        let ix = &self.index; let mut refused = vec![]; let mut without: HashSet<&[u8]> = HashSet::new();
        for (i, why) in os::refused(dest, &mut ix.entries.iter().enumerate().filter(|(_, e)| want(e)).map(|(i, e)| (i, ix.path(e), e.kind == Kind::Dir))) { let e = no_name(ix.path(&ix.entries[i]), &why); without.insert(ix.path(&ix.entries[i])); refused.push(e.msg) }
        let some = |e: &Entry| want(e) && !without.contains(ix.path(e)); let want: &dyn Fn(&Entry) -> bool = if refused.is_empty() { want } else { &some }; if !refused.is_empty() && !ix.entries.iter().any(want) { return Ok(Unpacked { files: 0, bytes: 0, notes: vec![], refused, lost: vec![] }) }
        if inside { self.room(dest, named, want)? }
        let (part, mut said) = if inside { let own = like_ours(ix.entries.iter().filter(|e| want(e)).map(|e| ix.path(e))); Partial::inside(dest, &own)? } else { Partial::beside(dest)? }; let root = &part.files(); let real = |e: &Entry| at(root, ix.path(e));
        // now that the working folder has its name, which may be longer than the usual one
        let mut far: HashSet<&[u8]> = HashSet::new(); for e in ix.entries.iter().filter(|e| want(e)) { if let Some(why) = os::no_room(&real(e)?) { far.insert(ix.path(e)); refused.push(no_name(ix.path(e), &why).msg) } }
        let near = |e: &Entry| want(e) && !far.contains(ix.path(e)); let want: &dyn Fn(&Entry) -> bool = if far.is_empty() { want } else { &near }; if !far.is_empty() && !ix.entries.iter().any(want) { return Ok(Unpacked { files: 0, bytes: 0, notes: vec![], refused, lost: vec![] }) }
        progress::begin("unpacked", ix.entries.iter().filter(|e| want(e)).fold(0, |n, e| n.saturating_add(e.size)));
        let mut made: HashSet<&[u8]> = HashSet::new();
        for e in &ix.entries {
            let p = ix.path(e); let d = match e.kind { Kind::Dir if want(e) => p, _ if want(e) => &p[..memchr::memrchr(b'/', p).unwrap_or(0)], _ => continue };
            if !d.is_empty() && made.insert(d) { let mut p = d; while let Some(k) = memchr::memrchr(b'/', p) { p = &p[..k]; if !made.insert(p) { break } } }
        }
        let mut all: Vec<&[u8]> = made.iter().copied().collect(); all.sort_unstable();
        // `one`: folders that are the same on this disk as one made before, and which; the files of both go into that
        let mut one: HashMap<&[u8], &[u8]> = HashMap::new(); let mut ids: HashMap<os::Id, &[u8]> = HashMap::new();
        for (k, &d) in all.iter().enumerate() {
            let q = at(root, d)?; match os::new_dir(&q) {
                Ok(()) => if !ids.is_empty() { ids.insert(os::id_at(&q).map_err(io_at(&q))?, d); },
                Err(e) if os::FOLDERS_MEET && e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if ids.is_empty() { for &d in &all[..k] { let q = at(root, d)?; ids.insert(os::id_at(&q).map_err(io_at(&q))?, d); } }
                    let first = fs::symlink_metadata(&q).ok().filter(|m| m.is_dir()).and_then(|_| os::id_at(&q).ok()).and_then(|i| ids.get(&i)); one.insert(d, *first.ok_or_else(|| same_name(&q)(e))?);
                }
                Err(e) => return Err(same_name(&q)(e)),
            }
        }
        let last = |p: &[u8]| memchr::memrchr(b'/', p).map_or(0, |k| k + 1); let mut met: Vec<_> = one.iter().filter(|(a, b)| a[last(a)..] != b[last(b)..]).collect(); met.sort_unstable(); // not the folders in them, which have the same name
        for (a, b) in met.iter().take(5) { said.push(format!("this disk takes the folders {} and {} for the same: the files of both are in it", String::from_utf8_lossy(b), String::from_utf8_lossy(a))) } if met.len() > 5 { said.push(format!("and {} more folders like that", met.len() - 5)) }
        // The folder was empty, so nothing we make can be there already: unless this disk takes two names of the archive for the same.
        const NEW: u8 = 0; const MAKING: u8 = 1; const MADE: u8 = 2; const FAILED: u8 = 3; let state: Vec<AtomicU8> = ix.entries.iter().map(|_| AtomicU8::new(NEW)).collect();
        let open = |i: usize| -> Result<File> {
            let p = real(&ix.entries[i])?;
            if state[i].compare_exchange(NEW, MAKING, AcqRel, Acquire).is_ok() { let f = os::new_file(&p).inspect(os::keep_time); state[i].store(if f.is_ok() { MADE } else { FAILED }, Release); return f.map_err(same_name(&p)) }
            while state[i].load(Acquire) == MAKING { std::thread::yield_now() } os::open_to_write(&p).inspect(os::keep_time).map_err(io_at(&p))
        };
        // whatever `refused` was told, the disk has the last word: what is another name of something that is there by now is left out
        const MET: &str = "on this disk it is another name of something else in the archive"; let mut met: HashSet<&[u8]> = HashSet::new();
        if os::in_order() { for (i, e) in ix.entries.iter().enumerate().filter(|(_, e)| matches!(e.kind, Kind::File(_)) && want(e)) { if let Err(x) = open(i) { if fs::symlink_metadata(real(e)?).is_err() { return Err(x) } met.insert(ix.path(e)); refused.push(no_name(ix.path(e), MET).msg) } } }
        let apart = |e: &Entry| want(e) && !met.contains(ix.path(e)); let want: &dyn Fn(&Entry) -> bool = if met.is_empty() { want } else { &apart };
        let lost = self.none_lost();
        let notes = self.all_of(l, want, &|| {
            let mut held: Option<(usize, File)> = None; // pieces of one file often follow each other
            Box::new(move |i, at, d| {
                if held.as_ref().map_or(true, |h| h.0 != i) { held = None; held = Some((i, open(i)?)) }
                held.as_ref().unwrap().1.write_all_at(d, at).map_err(|e| match real(&ix.entries[i]) { Ok(p) => io_at(&p)(e), Err(x) => x })
            })
        }, &|i| {
            let e = &ix.entries[i]; let f = open(i)?; os::set_mode(&f, e.meta.mode & 0o777)?;
            set_time(&f, &e.meta)
        }, false, Some(&lost))?;
        // what there is of a damaged file goes before anything gets its place
        let hurts = self.hurts(lost); let bad: Vec<&Entry> = hurts.iter().map(|h| &ix.entries[h.entry]).collect(); let names: HashSet<&[u8]> = bad.iter().map(|e| ix.path(e)).collect(); let want = &|e: &Entry| want(e) && !names.contains(ix.path(e));
        let some = hurts.iter().any(|h| !h.good().is_empty());
        if !bad.is_empty() && !(partial && some) && !ix.entries.iter().any(|e| matches!(e.kind, Kind::File(_)) && want(e)) { return Err(self.none_whole(&hurts, some)) }
        for e in &bad { let p = real(e)?; match fs::remove_file(&p) { Err(x) if x.kind() != std::io::ErrorKind::NotFound => return Err(io_at(&p)(x)), _ => {} } }
        let (mut n, mut bytes) = (0, 0); let mut unlinked: HashSet<&[u8]> = HashSet::new();
        for e in ix.entries.iter().filter(|e| want(e)) { match e.kind {
            Kind::Link => { let p = real(e)?; let made = os::make_link(ix.target(e), &p, &at(dest, ix.path(e))?, (e.meta.mtime, e.meta.nanos)); let taken = made.is_err() && os::in_order() && fs::symlink_metadata(&p).is_ok(); if let Some(why) = if taken { Some(MET.into()) } else { made.map_err(same_name(&p))? } { unlinked.insert(ix.path(e)); refused.push(no_name(ix.path(e), &why).msg) } }
            Kind::File(_) => { n += 1; bytes += e.size }
            Kind::Dir => {}
        } }
        // the good parts, under names that neither the archive nor the folder has; after the links, so that this disk can say which names are taken
        let mut parts: Vec<Option<Vec<u8>>> = vec![]; let mut used: HashSet<Vec<u8>> = HashSet::new(); if partial && some { used.extend(ix.entries.iter().map(|e| ix.path(e).to_vec())) }
        for h in &hurts {
            if !partial || h.good().is_empty() { parts.push(None); continue }
            let name = (1..).map(|k| partial_name(ix.path(&ix.entries[h.entry]), k)).find(|n| !used.contains(n) && !(inside && at(dest, n).is_ok_and(|p| fs::symlink_metadata(p).is_ok())) && !at(root, n).is_ok_and(|p| fs::symlink_metadata(p).is_ok())).unwrap(); used.insert(name.clone());
            let p = at(root, &name)?; let f = os::new_file(&p).map_err(same_name(&p))?; self.put_part(h, &f, l)?; parts.push(Some(name));
        }
        let want = &|e: &Entry| want(e) && !unlinked.contains(ix.path(e));
        // what is moved to its place: whole folders where there is none of that name, and single files and links in those that are there
        let mut moves = Moves { list: vec![], done: false }; let mut new: HashSet<&[u8]> = HashSet::new();
        let end = (|| -> Result<()> { if inside {
            let place = |p: &[u8]| at(dest, p); let up = |p: &[u8]| memchr::memrchr(b'/', p).map_or(0, |k| k);
            let mut v: Vec<&[u8]> = made.iter().copied().collect(); v.sort_unstable();
            for p in v { if let Some(first) = one.get(p) { if new.contains(first) { new.insert(p); } continue } let whole = new.contains(&p[..up(p)]); if whole || fs::symlink_metadata(place(p)?).is_err() { if !whole { moves.go(at(root, p)?, place(p)?)? } new.insert(p); } }
            for e in ix.entries.iter().filter(|e| e.kind != Kind::Dir && want(e)) { let p = ix.path(e); if !new.contains(&p[..up(p)]) { moves.go(real(e)?, place(p)?)? } }
            for p in parts.iter().flatten() { if !new.contains(&p[..up(p)]) { moves.go(at(root, p)?, place(p)?)? } }
            made.retain(|p| new.contains(p)); // folders that were there stay as they are
        }
        let root = if inside { dest } else { root }; let real = |e: &Entry| at(root, ix.path(e));
        // folders last and deepest first: adding files changes their times, and they may be read-only
        let mut dirs: Vec<&Entry> = ix.entries.iter().filter(|e| e.kind == Kind::Dir && made.remove(ix.path(e)) && !one.contains_key(ix.path(e))).collect(); made.retain(|p| !one.contains_key(p)); dirs.sort_unstable_by(|a, b| ix.path(b).cmp(ix.path(a)));
        for p in made { let q = at(root, p)?; os::set_mode_at(&q, os::usual_mode()).map_err(io_at(&q))? } // those the archive has no entry for
        for e in dirs {
            let p = real(e)?; let f = os::open_dir(&p).map_err(io_at(&p))?; os::set_mode(&f, e.meta.mode & 0o777)?; set_time(&f, &e.meta)?;
        }
        Ok(()) })();
        if let Err(e) = end {
            if moves.list.is_empty() { return Err(e) } drop(moves); let mut ours: HashSet<&[u8]> = parts.iter().flatten().map(|p| &p[..]).collect();
            for e in ix.entries.iter().filter(|e| want(e)) { let mut p = ix.path(e); while ours.insert(p) { match memchr::memrchr(b'/', p) { Some(k) => p = &p[..k], None => break } } }
            // the disk may give a name back in another form than it got
            let top = part.files(); let ids = std::cell::OnceCell::new(); let id = |p: &Path| fs::symlink_metadata(p).and_then(|m| os::id_of(&m, || p.into())).ok(); let look = || -> HashSet<os::Id> { ours.iter().filter_map(|p| id(&at(&top, p).ok()?)).collect() };
            return Err(part.back(e, &|p| ours.contains(p) || os::FOLDERS_MEET && at(&top, p).ok().and_then(|q| id(&q)).is_some_and(|i| ids.get_or_init(look).contains(&i))))
        }
        moves.done = true; if !inside { part.finish(dest, ix.root)? } said.extend(notes); Ok(Unpacked { files: n, bytes, notes: said, refused, lost: hurts.into_iter().zip(parts).collect() })
    }

    /// The error if no file is whole: what is lost of the first ones, and how to get the rest. `some`: is there any?
    pub fn none_whole(&self, v: &[Hurt], some: bool) -> Error {
        let newer = v.iter().all(|h| h.newer); let few: Vec<String> = v.iter().take(3).map(|h| format!("{}: {}", String::from_utf8_lossy(self.index.path(&self.index.entries[h.entry])), h.text())).collect();
        let e = Error::new(if newer { "newer" } else { "damaged" }, format!("{}{}{}", if newer { "a newer glasspack is needed for " } else { "no file is whole; " }, few.join("; "), if v.len() > 3 { "; ..." } else { "" }));
        e.fix(format!("{}{}", if newer { "update glasspack" } else { ANOTHER }, if some { "; --partial writes the good parts" } else { "" }))
    }

    /// Restores one file as `dest`. It gets its name when it is complete, and never that of something that is there. Several may be restored in one folder at the same time.
    pub fn unpack_file(&self, e: &Entry, dest: &Path, l: &Limits) -> Result<Vec<String>> {
        self.check_paths()?; let there = || Error::new("exists", format!("{} is there already, and was not touched", dest.display())); if fs::symlink_metadata(dest).is_ok() { return Err(there()) }
        let dir = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        struct Part(Option<PathBuf>); impl Drop for Part { fn drop(&mut self) { if let Some(p) = &self.0 { let _ = fs::remove_file(p); os::unfinished(None) } } }
        let (f, mut part) = match os::nameless(dir) { Ok(f) if os::can_give_name() => (f, Part(None)), _ => {
            let mut n = 0; loop { let p = dir.join(format!(".glass-file-{}-{n}", std::process::id())); match os::new_file(&p) { Ok(f) => { os::unfinished(Some(&p)); break (f, Part(Some(p))) } Err(x) if x.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1, Err(x) => return Err(io_at(dest)(x)) } }
        } };
        progress::begin("unpacked", e.size); let notes = self.each(l, &|x| x.path == e.path, &|| Box::new(|_, at, d| f.write_all_at(d, at).map_err(io_at(dest))), &|_| Ok(()))?;
        os::set_mode(&f, e.meta.mode & 0o777).map_err(io_at(dest))?; set_time(&f, &e.meta)?;
        match &part.0 { None => os::give_name(&f, dest), Some(p) => os::place(p, dest) }.map_err(|x| if x.kind() == std::io::ErrorKind::AlreadyExists { there() } else { io_at(dest)(x) })?; if part.0.take().is_some() { os::unfinished(None) } Ok(notes)
    }

    /// An error if a file or link that is wanted, or a folder it needs, would take the place of something in `dest`, which the user called `named`.
    fn room(&self, dest: &Path, named: &Path, want: &dyn Fn(&Entry) -> bool) -> Result<()> {
        let ix = &self.index; let (mut taken, mut n, mut dirs): (Vec<&[u8]>, _, HashMap<&[u8], Option<u64>>) = (vec![], 0u64, HashMap::new()); // folders that are needed, and on which disk they are, if there
        let kind = |p: &[u8]| { let q = at(dest, p)?; match fs::symlink_metadata(&q) { Ok(m) => Ok(Some((m.is_dir(), os::disk_of(&m, &q).map_err(io_at(&q))?))), Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(None), Err(e) => Err(io_at(&q)(e)) } };
        for e in ix.entries.iter().filter(|e| want(e)) {
            let p = ix.path(e);
            if e.kind != Kind::Dir && kind(p)?.is_some() { n += 1; taken.push(p) }
            // a link in place of a folder is not followed: it may lead out of `dest`
            let mut d = if e.kind == Kind::Dir { p } else { &p[..memchr::memrchr(b'/', p).unwrap_or(0)] };
            while !d.is_empty() && !dirs.contains_key(d) { let k = kind(d)?; dirs.insert(d, k.map(|k| k.1)); if k.is_some_and(|k| !k.0) { n += 1; taken.push(d) } d = &d[..memchr::memrchr(b'/', d).unwrap_or(0)] }
        }
        if n == 0 { // everything new is moved into a folder that is there: from one disk to another that cannot be done
            let own = os::id_at(dest).map_err(io_at(dest))?.0;
            for e in ix.entries.iter().filter(|e| want(e)) { let mut p = ix.path(e); if e.kind == Kind::Dir && dirs[p].is_some() { continue }
                while let Some(k) = memchr::memrchr(b'/', p) { p = &p[..k]; if let Some(d) = dirs[p] { if d != own { return Err(other_disk(&at(named, p)?)) } break } } }
            return Ok(())
        }
        taken.sort_unstable(); let names: Vec<_> = taken.iter().take(3).map(|p| String::from_utf8_lossy(p)).collect();
        Err(Error::new("exists", format!("{} in {} would be overwritten, so nothing was unpacked: {}{}", crate::util::count(n, "file"), named.display(), names.join(", "), if n > 3 { ", ..." } else { "" }))
            .fix(format!("choose another folder with -o, or name only files that are not there; to see which those are: glass verify ARCHIVE {}", shell(named))))
    }
}

fn corrupt_list(h: &str) -> Error { Error::new("damaged", format!("{h}; every file is good")).fix("copy the archive again if there is another copy; or repair it: glass compact ARCHIVE") }
/// `app.log.partial`, or if that is taken `app.log.partial-2` ...
fn partial_name(n: &[u8], k: usize) -> Vec<u8> { let mut n = n.to_vec(); n.extend_from_slice(b".partial"); if k > 1 { n.extend_from_slice(format!("-{k}").as_bytes()) } n }
/// A name that this system cannot have.
fn no_name(n: &[u8], why: &str) -> Error { Error::new("name", format!("{}: {why}", String::from_utf8_lossy(n))) }
/// Where a name of the archive belongs in a folder. An error only for a name that `unpack` should have left out before.
fn at(root: &Path, n: &[u8]) -> Result<PathBuf> { Ok(root.join(os::path_of(n).map_err(|why| no_name(n, &why))?)) }
/// Two names of the archive are one on this disk: going on would mix two files.
fn same_name(p: &Path) -> impl Fn(std::io::Error) -> Error + '_ {
    move |e| if e.kind() != std::io::ErrorKind::AlreadyExists { io_at(p)(e) } else { Error::new("same-name", format!("{}: the archive has another name that is the same on this disk, perhaps but for upper and lower case; nothing was unpacked", p.file_name().unwrap_or_default().display())).fix("unpack onto a disk that tells such names apart, or the files one by one into different folders") }
}
fn other_disk(p: &Path) -> Error { Error::new("disk", format!("{} is on another disk, or mounted by itself, so files cannot be moved there from the folder above it; nothing was unpacked", p.display())).fix("unpack into a new folder with -o and copy the files from there") }

/// Moves to the places in a folder that holds files already. Unless `done`, everything is moved back.
struct Moves { list: Vec<(PathBuf, PathBuf)>, done: bool }
impl Moves { fn go(&mut self, from: PathBuf, to: PathBuf) -> Result<()> { os::place(&from, &to).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { Error::new("exists", format!("{} was made just now by something else, so nothing was unpacked", to.display())) } else if e.kind() == std::io::ErrorKind::CrossesDevices { other_disk(to.parent().unwrap_or(&to)) } else { io_at(&to)(e) })?; self.list.push((from, to)); Ok(()) } }
impl Drop for Moves { fn drop(&mut self) { if !self.done { for (from, to) in self.list.iter().rev() { let _ = os::place(to, from); } } } }

/// Reads lines of files. Keeps the last blocks, for the next stretch is often near: as many as one stretch needed, or one for each kind of file, if there may be that many threads.
/// `mark`: where the last stretch ended, so that the next one of the same file need not count its lines from the start of the block again.
pub struct Lines<'a> { a: &'a Archive, threads: usize, kit: Vec<Kit>, mark: Option<Mark> }
/// `file`: its first piece in the index. `piece`: number of the piece, which begins with line `line`; `lines` of it end before `byte`.
#[derive(Clone, Copy)]
struct Mark { file: usize, piece: usize, line: u64, lines: u64, byte: usize }
type Kit = (Worker, Vec<u8>, Vec<u8>, Option<u32>);
impl Lines<'_> {
    pub fn cat(&mut self, e: &Entry, lines: Option<(u64, u64)>, out: &mut dyn Write) -> Result<()> {
        let (from, to) = lines.unwrap_or((1, u64::MAX));
        // the pieces that hold those lines; `line` = number of the line at the start of a piece
        let mark = self.mark.filter(|m| m.file == e.pieces.0 && from > m.line); let (skip, mut line) = mark.map_or((0, 1), |m| (m.piece, m.line)); let mut todo = vec![];
        for (i, p) in self.a.index.pieces(e).iter().enumerate().skip(skip) { if line > to { break } let next = line + p.lines as u64; if next > from || next == from && p.open { todo.push((*p, line, i)) } line = next }
        let mut parts = todo.as_slice();
        let (threads, kit) = (self.threads, &mut self.kit); let a = self.a;
        while !parts.is_empty() {
            // the next few pieces that need at most `threads` different blocks
            let (mut n, mut blocks) = (0, vec![]);
            while n < parts.len() { let b = parts[n].0.block; if !blocks.contains(&b) { if blocks.len() == threads { break } blocks.push(b) } n += 1 }
            // block i goes to place i: from where it is already, else to a new place, else to that of the block not used for longest
            for (i, b) in blocks.iter().enumerate() {
                let j = match kit.iter().position(|k| k.3 == Some(*b)) { Some(j) => j, None => {
                    let old = if kit.len() < threads.min(CLASSES) { None } else { kit[i..].iter().rposition(|k| k.3.is_none_or(|x| !blocks.contains(&x))) };
                    old.map_or_else(|| { kit.push((a.worker()?, vec![], vec![], None)); Ok::<_, Error>(kit.len() - 1) }, |j| Ok(i + j))?
                } };
                kit[i..=j].rotate_right(1);
            }
            let job = |k: &mut Kit, b: u32| -> Result<()> { if k.3 != Some(b) { k.3 = None; a.block(b, &mut k.0, &mut k.1, &mut k.2)?; k.3 = Some(b) } Ok(()) };
            if blocks.len() == 1 { job(&mut kit[0], blocks[0])? } else {
                let todo = Mutex::new(kit.iter_mut().zip(&blocks)); let one = || -> Result<()> { loop { let Some((k, &b)) = todo.lock().unwrap().next() else { return Ok(()) }; job(k, b)? } };
                for r in team(blocks.len(), one) { r.unwrap_or_else(|| Err(corrupt("block")))? }
            }
            for &(p, line, i) in &parts[..n] {
                let k = kit.iter().find(|k| k.3 == Some(p.block)).unwrap(); let d = &k.2[p.off as usize..(p.off + p.len) as usize];
                let after = |s: usize, n: u64| memchr::memchr_iter(b'\n', &d[s..]).nth(n as usize).map(|x| s + x + 1); // the end of the nth line from there, counted from 0
                let skip = from.saturating_sub(line); let (gone, mut s) = mark.filter(|m| m.piece == i && m.lines <= skip && m.byte <= d.len()).map_or((0, 0), |m| (m.lines, m.byte));
                if skip > gone { s = after(s, skip - gone - 1).unwrap_or(d.len()) }
                let end = if line + p.lines as u64 > to { after(s, to - from.max(line)) } else { None };
                self.mark = Some(match end { Some(byte) => Mark { file: e.pieces.0, piece: i, line, lines: to - line + 1, byte }, None => Mark { file: e.pieces.0, piece: i, line, lines: p.lines as u64, byte: d.len() } });
                out.write_all(&d[s..end.unwrap_or(d.len())])?;
            }
            parts = &parts[n..];
        }
        Ok(())
    }
}

/// Opens an archive and locks it: until the file is closed nobody else changes it (`write`: nor reads it to make another from it). `compact` or `pack --force` may have
/// put another file in its place while we waited for the lock: then that one is opened. So the file is always the one that has the name.
pub fn hold(p: &Path, write: bool, how: Lock) -> Result<File> {
    for i in 0..20 {
        // a reader that looks whether an add is running holds the lock for a moment
        if i > 0 { std::thread::sleep(std::time::Duration::from_millis(10)) }
        let f = open(p, write)?;
        // where files cannot be locked, nothing can be changed; reading needs no more than that nobody is seen to change it
        if os::lock(&f, how).is_err_and(|e| write || e.kind() == std::io::ErrorKind::WouldBlock) { continue }
        if still(&f, p) { return Ok(f) }
    }
    Err(Error::new("busy", format!("another glasspack is changing {}, or reading it for a merge", p.display())).fix("wait until it is done"))
}
/// Does the name still lead to this file?
pub fn still(f: &File, p: &Path) -> bool { let a = os::id(f).ok(); a.is_some() && a == os::id_at(p).ok() }
fn set_time(f: &File, m: &Meta) -> Result<()> { Ok(os::set_time(f, (m.mtime, m.nanos))?) }
