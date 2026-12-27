//! Changing archives without the files they were made from: `rm`, `compact`, `merge`.
//!
//! `rm` appends an index without some of the entries (`add::append`). `compact` and `merge` write a new file, which gets its name when it is complete and `check` has found
//! in it all that it should hold. Both copy blocks as they are, by their number of backend; a block of which only a part is used, and small neighbours, `compact` packs again.
//!
//! What is used is known from the pieces alone: a file that stays may refer to what was first stored with one that is gone.
use crate::{add::{self, append, begin, clean, may_change, Next}, backend::Backend, block::Worker, crew::Alone, format::*, os::{self, At, Lock}, pack::Out, plan::{self, Limits}, read::{hold, Archive}, transform::{Class, Input, CLASSES}, util::*, walk};
use std::{collections::{BTreeMap, HashMap}, fs::File, path::{Path, PathBuf}, sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Condvar, Mutex}};
use xxhash_rust::xxh3::xxh3_64;

/// The pieces of each block, in order of position: `by[at[b]..at[b + 1]]` are their numbers. Empty ones are left out.
struct Order { by: Vec<u32>, at: Vec<u32> }
impl Order {
    fn new(ix: &Index, gone: &dyn Fn(usize) -> bool) -> Order {
        let mut by: Vec<u32> = Vec::with_capacity(ix.pieces.len()); for (i, e) in ix.entries.iter().enumerate() { if !gone(i) { by.extend((e.pieces.0..e.pieces.0 + e.pieces.1 as usize).filter(|&k| ix.pieces[k].len > 0).map(|k| k as u32)) } }
        by.sort_unstable_by_key(|&k| { let p = &ix.pieces[k as usize]; (p.block, p.off, p.len) }); let mut at = vec![0; ix.blocks.len() + 1]; for &k in &by { at[ix.pieces[k as usize].block as usize + 1] += 1 }
        for b in 1..at.len() { at[b] += at[b - 1] } Order { by, at }
    }
    fn of(&self, b: u32) -> &[u32] { &self.by[self.at[b as usize] as usize..self.at[b as usize + 1] as usize] }
    /// Stretches of a block that are used: from, to.
    fn used(&self, ix: &Index, b: u32, mut each: impl FnMut(u32, u32)) {
        let mut now: Option<(u32, u32)> = None;
        for &k in self.of(b) { let p = &ix.pieces[k as usize]; match &mut now { Some(n) if p.off <= n.1 => n.1 = n.1.max(p.off + p.len), _ => { if let Some((a, z)) = now { each(a, z) } now = Some((p.off, p.off + p.len)) } } }
        if let Some((a, z)) = now { each(a, z) }
    }
}
/// What nobody uses once the entries in `gone` are gone: bytes of content, and about how many bytes of the file that is, old lists of files among them.
pub fn spare(ix: &Index, gone: &dyn Fn(usize) -> bool) -> (u64, u64) {
    let o = Order::new(ix, gone); let (mut raw, mut packed, mut held) = (0, 0, 0u64);
    for (i, b) in ix.blocks.iter().enumerate() { let mut n = 0; o.used(ix, i as u32, |a, z| n += (z - a) as u64); let free = b.raw as u64 - n.min(b.raw as u64); raw += free; held += b.len as u64; if b.raw > 0 { packed += b.len as u64 * free / b.raw as u64 } }
    (raw, packed + ix.at.saturating_sub(HEADER.len() as u64 + held + ix.own))
}

/// `names`: what was removed, or would be. `spare`: about how many bytes of the archive nobody uses now.
pub struct Removed { pub names: Vec<Vec<u8>>, pub files: u64, pub folders: u64, pub links: u64, pub bytes: u64, pub spare: u64, pub notes: Vec<String> }
/// Takes entries off the list of an archive. `pick` chooses them, and may refuse. `dry`: only says what would go. `drop`: as in `begin`.
pub fn remove(archive: &Path, pick: &dyn Fn(&Archive) -> Result<Vec<u32>>, dry: bool, drop: bool, l: &Limits) -> Result<Removed> {
    let (f, a) = if dry { let a = Archive::open(archive, l.memory)?; if !a.busy { may_change(&a, archive, drop, l.memory)? } (a.file().try_clone()?, a) } else { begin(archive, drop, l)? }; let ix = &a.index;
    let mut gone = vec![false; ix.entries.len()]; for i in pick(&a)? { gone[i as usize] = true } let is = |i: usize| gone[i];
    let mut r = Removed { names: vec![], files: 0, folders: 0, links: 0, bytes: 0, spare: 0, notes: vec![] };
    for (_, e) in ix.entries.iter().enumerate().filter(|x| gone[x.0]) { r.names.push(ix.path(e).to_vec()); match e.kind { Kind::File(_) => { r.files += 1; r.bytes += e.size } Kind::Dir => r.folders += 1, Kind::Link => r.links += 1 } }
    plan::index_only(l, ix.memory() * 2 + r.names.iter().map(|n| n.len() + 24).sum::<usize>())?;
    r.spare = spare(ix, &is).1 + ix.end - ix.at + ix.own; if dry { return Ok(r) }
    r.notes.extend(clean(&f, &a, l.memory)?);
    append(&f, archive, &a, |_| Ok(Next { index: IndexWriter::from(ix, &|i| !gone[i]), blocks: ix.blocks.clone(), backends: ix.backends.clone(), by: Backend::for_index_of(&ix.backends[ix.main() as usize]), at: ix.end }))?;
    Ok(r)
}

/// Blocks of input `from` that become one: copied as it is, or, `again`, cut to what is used and packed.
struct Part { from: u32, blocks: Vec<u32>, again: bool }
/// Where a piece of a block that was packed again lies now.
struct Moved { piece: u32, off: u32, row: u32, mid: bool }
/// A finished part, before it is written. `blocks`: packed bytes, length of the content, checksum. `moved` is empty if the blocks are those of the part as they were.
struct Done { blocks: Vec<(Vec<u8>, u32, u64)>, moved: Vec<Moved> }

/// Which blocks of an archive to copy, and which to pack again together. Small ones, of less than half the size, are joined with those of the same class and backend beside them.
fn parts(ix: &Index, o: &Order) -> Vec<Part> {
    // per class: its open part, the bytes in it, how many line ends it may need that are not in the data, and the backend
    let mut v: Vec<Part> = vec![]; let mut open: [Option<(usize, u32, usize, u8)>; CLASSES] = [None; CLASSES];
    for (i, b) in ix.blocks.iter().enumerate() {
        let i = i as u32; let (mut n, mut ends) = (0, 1); o.used(ix, i, |a, z| { n += z - a; ends += 2 }); if n == 0 { continue }
        ends += o.of(i).iter().filter(|&&k| { let p = &ix.pieces[k as usize]; p.open && !p.repeat }).count(); let lane = &mut open[b.class.id() as usize]; let block = b.class.block(ix.backends[b.backend as usize].block);
        let whole = n == b.raw; if whole && n as usize >= block / 2 { v.push(Part { from: 0, blocks: vec![i], again: false }); *lane = None; continue }
        match lane {
            Some((k, size, all, backend)) if *backend == b.backend && (*size + n) as usize <= block && *all + ends <= block / 16 => { v[*k].blocks.push(i); v[*k].again = true; *size += n; *all += ends }
            _ => { *lane = Some((v.len(), n, ends, b.backend)); v.push(Part { from: 0, blocks: vec![i], again: !whole }) }
        }
    }
    v
}

/// Unpacks blocks, keeps what is used, and packs that as one. Every end of a stretch that is kept is the end of a line of the block, as the end of a file is.
fn again(a: &Archive, o: &Order, first: &[bool], blocks: &[u32], w: &mut Worker) -> Result<Done> {
    let ix = &a.index; let class = ix.blocks[blocks[0] as usize].class; let lines = class != Class::Binary; let (mut packed, mut raw) = (vec![], vec![]);
    let (mut data, mut breaks, mut starts, mut moved) = (Vec::<u8>::new(), Vec::<u32>::new(), Vec::<u32>::new(), Vec::<Moved>::new());
    for &b in blocks {
        a.block(b, w, &mut packed, &mut raw)?; let mut shift = vec![]; // stretches: where each began, and where it is now
        o.used(ix, b, |x, z| { shift.push((x, data.len() as u32)); data.extend_from_slice(&raw[x as usize..z as usize]); if lines && raw[z as usize - 1] != b'\n' { breaks.push(data.len() as u32) } });
        let (mut s, mut before) = (0, (0, 0));
        for &k in o.of(b) {
            let p = &ix.pieces[k as usize]; while shift.get(s + 1).is_some_and(|x| x.0 <= p.off) { s += 1 } let off = p.off - shift[s].0 + shift[s].1; let to = off + p.len;
            if before != (p.off, p.len) { before = (p.off, p.len); if data.get(off as usize..to as usize) != raw.get(p.off as usize..(p.off + p.len) as usize) { return Err(Error::new("bug", "a piece was cut in the wrong place; the archive was left alone")) } }
            if lines && !p.mid && off > 0 && data[off as usize - 1] != b'\n' { breaks.push(off) } if lines && p.open && !p.repeat { breaks.push(to) }
            if first[k as usize] && !p.repeat && matches!(class, Class::Delimited(_)) { starts.push(off) }
            moved.push(Moved { piece: k, off, row: 0, mid: false });
        }
    }
    drop((packed, raw)); breaks.sort_unstable(); breaks.dedup(); starts.sort_unstable(); starts.dedup(); moved.sort_unstable_by_key(|m| m.off);
    // the line of the block that each piece begins in
    let (mut row, mut at, mut b) = (0, 0, 0);
    for m in &mut moved {
        let off = m.off as usize; row += memchr::memchr_iter(b'\n', &data[at..off]).count() as u32; at = off; while breaks.get(b).is_some_and(|&x| x <= m.off) { b += 1; row += 1 }
        m.row = row; m.mid = off > 0 && data[off - 1] != b'\n' && (b == 0 || breaks[b - 1] != m.off); let p = &ix.pieces[m.piece as usize];
        if lines && (breaks.get(b).is_some_and(|&x| x < m.off + p.len) || m.mid && !p.repeat) { return Err(corrupt("a piece runs over the end of a line")) }
    }
    let mut bytes = vec![]; w.pack_with(Input { data: &data, breaks: &breaks, starts: &starts, class, sample: false }, &mut bytes, &Alone)?; bytes.shrink_to_fit();
    // now and then it takes more room than before, for blocks are packed one way or another by a sample of them: then they stay as they were
    if bytes.len() as u64 >= blocks.iter().map(|&b| ix.blocks[b as usize].len as u64).sum() { return as_it_was(a, blocks) }
    Ok(Done { blocks: vec![(bytes, data.len() as u32, 0)], moved }).map(|mut d| { d.blocks[0].2 = xxh3_64(&d.blocks[0].0); d })
}

/// Blocks of an archive, with their checksums looked at.
fn as_it_was(a: &Archive, blocks: &[u32]) -> Result<Done> { Ok(Done { blocks: blocks.iter().map(|&b| { let mut x = vec![]; a.load(b, &mut x)?; let k = &a.index.blocks[b as usize]; Ok((x, k.raw, k.hash)) }).collect::<Result<_>>()?, moved: vec![] }) }

/// The blocks of a new archive. `at`: where they end; `place`: for each input and each of its blocks the number of the new one, if it is used; `moved`: pieces that lie elsewhere in it.
struct Written { blocks: Vec<Block>, at: u64, place: Vec<Vec<u32>>, moved: Vec<Moved> }
/// Writes the blocks of a new archive to `f`, in this order for any number of threads. `order`: for parts that are packed again, of input 0: its pieces, and which of them are the first of a file.
fn write(from: &[Archive], parts: &[Part], backends: &[Vec<u8>], order: Option<(&Order, &[bool])>, f: &File, threads: usize) -> Result<Written> {
    struct State<'f> { next: usize, written: usize, done: BTreeMap<usize, Done>, f: &'f File, w: Written, error: Option<(usize, Error)> }
    let w = Written { blocks: Vec::with_capacity(parts.len()), at: HEADER.len() as u64, place: from.iter().map(|a| vec![u32::MAX; a.index.blocks.len()]).collect(), moved: vec![] };
    let m = Mutex::new(State { next: 0, written: 0, done: BTreeMap::new(), f, w, error: None }); let cv = Condvar::new();
    let one = |p: &Part, tools: &mut Option<(u8, Worker)>| -> Result<Done> {
        let (a, b) = (&from[p.from as usize], &from[p.from as usize].index.blocks[p.blocks[0] as usize]);
        if !p.again { return as_it_was(a, &p.blocks) }
        if tools.as_ref().is_none_or(|t| t.0 != b.backend) { *tools = None; *tools = Some((b.backend, Worker::new(a.backend(b.backend)?)?)) }
        let (o, first) = order.expect("only compact packs again"); again(a, o, first, &p.blocks, &mut tools.as_mut().unwrap().1)
    };
    let work = || {
        let mut tools = None; let mut st = m.lock().unwrap();
        loop {
            if st.error.is_some() || st.next == parts.len() { return }
            if st.next > st.written + threads { st = cv.wait(st).unwrap(); continue }
            let n = st.next; st.next += 1; drop(st);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(&parts[n], &mut tools))).unwrap_or_else(|_| Err(Error::new("bug", "a packing thread failed; nothing was changed")));
            st = m.lock().unwrap(); match r { Ok(d) => { st.done.insert(n, d); } Err(e) => if st.error.as_ref().is_none_or(|x| n < x.0) { st.error = Some((n, e)) } }
            while st.error.is_none() {
                let n = st.written; let Some(d) = st.done.remove(&n) else { break }; let (p, whole) = (&parts[n], d.moved.is_empty()); st.written += 1; let State { f, w, error, .. } = &mut *st;
                for (i, (bytes, raw, hash)) in d.blocks.into_iter().enumerate() {
                    let b = &from[p.from as usize].index.blocks[p.blocks[i] as usize]; if let Err(e) = f.write_all_at(&bytes, w.at) { *error = Some((n, e.into())); break }
                    for &x in if whole { &p.blocks[i..=i] } else { &p.blocks[..] } { w.place[p.from as usize][x as usize] = w.blocks.len() as u32 }
                    w.blocks.push(Block { off: w.at, len: bytes.len() as u32, raw, class: b.class, backend: backends[p.from as usize][b.backend as usize], hash }); w.at += bytes.len() as u64;
                }
                w.moved.extend(d.moved);
            }
            cv.notify_all();
        }
    };
    if team(threads.min(parts.len()), work).iter().any(|x| x.is_none()) { return Err(Error::new("bug", "a packing thread failed; nothing was changed")) }
    let st = m.into_inner().unwrap(); match st.error { Some((_, e)) => Err(e), None => Ok(st.w) }
}

/// An entry of the new archive, with its pieces as they are there.
struct Shown<'a> { path: &'a [u8], kind: Kind, meta: Meta, target: &'a [u8], size: u64, crc: u32, pieces: &'a [Piece] }
type Eat<'e> = &'e mut dyn FnMut(Shown) -> Result<()>;
/// The same stretches of the same blocks, however they are cut into pieces.
fn runs(p: impl Iterator<Item = (u32, u32, u32)>) -> Vec<(u32, u32, u32)> { let mut v: Vec<(u32, u32, u32)> = vec![]; for (b, off, len) in p { match v.last_mut() { _ if len == 0 => {} Some(l) if l.0 == b && l.1 + l.2 == off => l.2 += len, _ => v.push((b, off, len)) } } v }

/// Writes the list of files and the end, reads all of it back and compares it with `each`, which gives the entries one by one. Returns the size of the file.
fn finish(out: &Out, blocks: &[Block], backends: &[Named], root: Option<u32>, extras: Vec<Extra>, at: u64, l: &Limits, each: &dyn Fn(Eat) -> Result<()>) -> Result<u64> {
    let f = &out.f; let mut w = IndexWriter::over(blocks, root); w.extras = extras;
    each(&mut |e| { match e.kind { Kind::Dir => w.dir(e.path, e.meta), Kind::Link => w.link(e.path, e.meta, e.target), Kind::File(c) => { for p in e.pieces { if p.len > 0 { w.piece(c, *p) } } w.file(e.path, c, e.meta, e.size, e.crc) } } Ok(()) })?;
    let mut n = vec![0u64; backends.len()]; for b in blocks { n[b.backend as usize] += b.raw as u64 } let main = (0..n.len()).rev().max_by_key(|&i| n[i]).unwrap_or(0);
    let (end, footer) = w.close(f, Close { format: FORMAT, blocks, backends, by: &Backend::for_index_of(&backends[main]), at, old: None })?; f.write_all_at(&footer, end)?; let size = end + footer.len() as u64;
    // what counts from here on is what the file says
    let bug = |what: &str| Error::new("bug", format!("the new archive is not what it should be ({what}); it was thrown away, and nothing was changed"));
    let new = Archive::of(out.f.try_clone()?, size, l.memory)?; let ix = &new.index; if new.torn > 0 || ix.harm.is_some() || ix.root != root || ix.backends != backends || ix.blocks.len() != blocks.len() { return Err(bug("its end")) } ix.check_copy(&out.f, l.memory).map_err(|_| bug("the copy of its list"))?;
    let mut i = 0;
    each(&mut |e| {
        let x = ix.entries.get(i).ok_or_else(|| bug("a missing file"))?; i += 1; let time = |m: &Meta| (m.mode, m.mtime, m.nanos); let lines = |p: &[Piece]| p.iter().map(|p| p.lines as u64).sum::<u64>(); let of = |p: &[Piece]| runs(p.iter().map(|p| (p.block, p.off, p.len)));
        let open = |p: &[Piece]| p.iter().rev().find(|p| p.len > 0).is_some_and(|p| p.open); let p = ix.pieces(x);
        if ix.path(x) != e.path || x.kind != e.kind || time(&x.meta) != time(&e.meta) || (e.kind == Kind::Link && ix.target(x) != e.target) { return Err(bug("a file")) }
        if matches!(e.kind, Kind::File(_)) && ((x.size, x.crc) != (e.size, e.crc) || lines(p) != lines(e.pieces) || open(p) != open(e.pieces) || of(p) != of(e.pieces) || e.pieces.iter().map(|p| p.len as u64).sum::<u64>() != e.size) { return Err(bug("the content of a file")) } Ok(())
    })?;
    if i != ix.entries.len() { return Err(bug("a file too many")) }
    let next = AtomicUsize::new(0); let look = || -> Result<()> { let mut b = vec![]; loop { let i = next.fetch_add(1, Relaxed); if i >= ix.blocks.len() { return Ok(()) } new.load(i as u32, &mut b).map_err(|_| bug("a block"))? } };
    for r in team(l.threads.clamp(1, 4).min(blocks.len().max(1)), look) { r.unwrap_or_else(|| Err(bug("a block")))? } Ok(size)
}

/// An archive that is complete, and whose blocks do not lie one over another: a small file must not give a huge one. `anew`: a sound one is made of it elsewhere, so the copy of the list will do.
fn sound(a: &Archive, path: &Path, anew: bool, drop: bool, l: &Limits) -> Result<()> {
    a.index.changeable()?; if a.torn > 0 && !drop { return Err(a.no_end(path, l.memory, "nothing was changed")) } if !anew { may_change(a, path, false, l.memory)? }
    let mut v: Vec<(u64, u64)> = a.index.blocks.iter().map(|b| (b.off, b.len as u64)).collect(); v.sort_unstable();
    if v.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) { return Err(corrupt("blocks lie one over another")) } Ok(())
}

/// `None` in `after`: there was nothing to gain, and nothing was written.
pub struct Compacted { pub before: u64, pub after: Option<u64>, pub notes: Vec<String> }
/// Writes an archive anew without what no file uses, in its own place or to `to`. In its own place it also repairs: if the list of files, its copy, or the first or last bytes are damaged, both lists are
/// written anew, though there may be nothing to gain; but only if all blocks are good, for the damaged archive is gone then. `give_up`: the same without an end that is not complete.
pub fn compact(archive: &Path, to: Option<&Path>, give_up: bool, l: &Limits) -> Result<Compacted> {
    let real = os::real(archive).map_err(crate::read::missing(archive))?; // the archive that a link leads to is replaced, not the link
    let old = hold(&real, to.is_none(), if to.is_none() { Lock::Alone } else { Lock::Shared })?; let mut a = Archive::open(&real, (l.memory / 2).max(l.memory.saturating_sub(BESIDE)))?;
    if !crate::read::still(a.file(), &real) { return Err(Error::new("busy", "the archive was replaced just now").fix("try again")) } sound(&a, archive, true, give_up, l)?; a.check_paths()?;
    let end = (a.torn > 0).then(|| add::given_up(&a, "left out", &add::end_of(&a, l.memory))); let hurt = if end.is_some() || to.is_some() { end } else { match a.index.harm { Some(h) if h.starts_with("the list") => Some("the list of files was damaged and is good again".to_string()), Some(h) => Some(format!("{} were damaged and are good again", h.split(" are ").next().unwrap_or(h))),
        None => a.index.check_copy(a.file(), l.memory).is_err_and(|e| e.code == "damaged").then(|| "the second copy of the list of files was damaged and is good again".into()) } };
    if hurt.is_some() && to.is_none() { a.whole(archive, l)? }
    let beside = crate::pack::left_beside(&real, to.is_none());
    let ix = &a.index; let before = a.size + a.torn; let nothing = |notes| Ok(Compacted { before, after: None, notes });
    let order = Order::new(ix, &|_| false); let parts = parts(ix, &order); let stored: u64 = ix.blocks.iter().map(|b| b.len as u64).sum();
    let right = to.is_none() && hurt.is_none();
    if right && parts.len() == ix.blocks.len() && parts.iter().all(|p| !p.again) && ix.at == HEADER.len() as u64 + stored + ix.own { return nothing(beside) } if right { a.unread(archive)? }
    let mut first = vec![false; ix.pieces.len()]; for e in &ix.entries { if e.pieces.1 > 0 { first[e.pieces.0] = true } }
    let mut need: Vec<u8> = parts.iter().filter(|p| p.again).map(|p| ix.blocks[p.blocks[0] as usize].backend).collect(); need.sort_unstable(); need.dedup();
    let need = need.into_iter().map(|b| a.backend(b)).collect::<Result<Vec<_>>>()?; let held = ix.memory() * 3 + ix.pieces.len() * 24; let threads = plan::rewrite(l, need.into_iter(), ix.block, held)?;
    let (out, mut notes, _old) = match to { Some(t) => (Out::create(t, &[], &[old.metadata()?], false, "")?, vec![], Some(old)), None => { let (o, n) = Out::instead(&real, old)?; (o, n, None) } }; notes.extend(beside.iter().cloned());
    let wrong = |e: Error| if e.code == "io" { Error { msg: format!("{}: {}", to.unwrap_or(archive).display(), e.msg), ..e } } else { e };
    // the backends that are still in use; at least one
    let mut kept = vec![]; let mut numbers = vec![0u8; ix.backends.len()]; for p in &parts { let b = ix.blocks[p.blocks[0] as usize].backend; numbers[b as usize] = number(&mut kept, &ix.backends[b as usize])? } if kept.is_empty() { kept.push(ix.backends[ix.main() as usize].clone()) }
    out.f.write_all_at(HEADER, 0).map_err(Error::from).map_err(wrong)?;
    let w = write(std::slice::from_ref(&a), &parts, &[numbers], Some((&order, &first)), &out.f, threads).map_err(wrong)?; drop((order, first));
    for m in w.moved { let p = &mut a.index.pieces[m.piece as usize]; (p.off, p.row, p.mid) = (m.off, m.row, m.mid) } for p in a.index.pieces.iter_mut().filter(|p| p.len > 0) { p.block = w.place[0][p.block as usize] }
    let ix = &a.index; let left = Limits { memory: l.memory.saturating_sub(ix.memory() * 2), ..*l };
    let after = finish(&out, &w.blocks, &kept, ix.root, ix.kept(), w.at, &left, &|eat| { for e in &ix.entries { eat(Shown { path: ix.path(e), kind: e.kind, meta: e.meta, target: ix.target(e), size: e.size, crc: e.crc, pieces: ix.pieces(e) })? } Ok(()) }).map_err(wrong)?;
    if right && after >= before { return nothing(beside) } drop(a) /* not every disk can replace a file that is open */; out.finish()?; notes.extend(hurt.map(|h| if to.is_none() { h + "; every file was checked and is good" } else { h })); Ok(Compacted { before, after: Some(after), notes })
}

/// What to do about a name that is in two archives with different content.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conflict { Error, First, Last }
/// `prefix`: none, or a folder for each input; empty: the top.
pub struct Merge { pub prefix: Vec<Vec<u8>>, pub conflict: Conflict, pub force: bool, pub limits: Limits }
/// `same`: files that were in more than one input under the same name with the same content; `chosen`: of which one of several versions was taken; `shared`: that have another name but the content of one that is there.
/// `inputs`: their size in all; `spare`: as in `Removed`.
/// `notes`: what there is to say.
pub struct Merged { pub notes: Vec<String>, pub files: u64, pub bytes: u64, pub inputs: u64, pub size: u64, pub same: u64, pub chosen: u64, pub shared: u64, pub spare: u64 }

/// An entry that goes into the new archive: its number in input `from`; `like`: the file whose pieces it takes, if it has the content of one that came before.
/// `met`: what became of the others of its name: the same content, another, or not known.
struct Pick { from: u32, entry: u32, like: Option<(u32, u32)>, name: Vec<u8>, met: [bool; 3] }
/// Files shorter than this are not looked for under other names: telling where the first copy is takes as much room as they do.
const SHARE: u64 = 256;

/// The memory that `equal` needs.
fn to_compare(x: &Archive, y: &Archive, pairs: &[(u32, u32)]) -> Result<usize> {
    let need = |a: &Archive, file: &dyn Fn(&(u32, u32)) -> u32| -> Result<usize> { let ix = &a.index; let of = || pairs.iter().flat_map(|p| ix.pieces(&ix.entries[file(p) as usize])); Ok(plan::least_to_read(&a.reading(of().map(|p| p.block))?, ix.memory() + of().count() * 160 + pairs.len() * 48) + ix.block * 6 + (24 << 20)) };
    Ok(2 * need(x, &|p| p.0)?.max(need(y, &|p| p.1)?))
}
/// Compares files of two archives byte for byte, each pair of the list; the two have the same size. Both archives are read from the front to the back, side by side.
fn equal(x: &Archive, y: &Archive, pairs: &[(u32, u32)], l: &Limits) -> Result<Vec<bool>> {
    if pairs.is_empty() { return Ok(vec![]) }
    let list = |f: &dyn Fn(&(u32, u32)) -> u32| pairs.iter().map(|p| walk::Want { file: f(p), from: 1, to: u64::MAX }).collect::<Vec<_>>(); let (la, lb) = (list(&|p| p.0), list(&|p| p.1));
    let half = Limits { memory: l.memory / 2 - (l.memory / 2).min(x.index.block.max(y.index.block) * 3), threads: l.threads.div_ceil(2), ..*l };
    std::thread::scope(|s| {
        let read = |a, want: Vec<walk::Want>| { let (to, from) = std::sync::mpsc::sync_channel::<Vec<u8>>(1); (from, s.spawn(move || walk::cat(a, &want, &half, &mut |_, b, _| to.send(b.to_vec()).map_err(|_| Error::new("stopped", "the other side ended"))))) };
        let ((ra, ha), (rb, hb)) = (read(x, la), read(y, lb)); let mut same = vec![true; pairs.len()]; let (mut a, mut b, mut i, mut j) = (vec![], vec![], 0, 0);
        let whole = same.iter_mut().zip(pairs).try_for_each(|(ok, p)| {
            let mut left = x.index.entries[p.0 as usize].size;
            while left > 0 {
                while i == a.len() { a = ra.recv().ok()?; i = 0 } while j == b.len() { b = rb.recv().ok()?; j = 0 }
                let n = (a.len() - i).min(b.len() - j).min(left as usize); *ok &= a[i..i + n] == b[j..j + n]; i += n; j += n; left -= n as u64;
            } Some(())
        });
        drop((ra, rb)); for h in [ha, hb] { match h.join().unwrap_or_else(|_| Err(Error::new("bug", "a reading thread failed"))) { Err(e) if e.code != "stopped" => return Err(e), _ => {} } }
        if whole.is_none() { return Err(corrupt("a file is shorter than the index says")) } Ok(same)
    })
}

/// Puts archives together in a new one, `to`. Their blocks are copied; nothing is packed again, and no command is run.
pub fn merge(inputs: &[PathBuf], to: &Path, o: &Merge) -> Result<Merged> {
    let l = &o.limits; let mut from: Vec<Archive> = vec![]; let (mut locks, mut metas) = (vec![], vec![]); let there = os::id_at(to).ok(); let mut held = 0;
    let show = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
    for p in inputs {
        let f = hold(p, false, Lock::Shared)?; let m = f.metadata()?; if Some(os::id(&f)?) == there { return Err(Error::new("exists", format!("{} is one of the archives to be merged, and they are not touched", to.display())).fix("choose another name with -o")) }
        let a = Archive::open(p, (l.memory / 2).saturating_sub(held * 2).max(16 << 20))?; if !crate::read::still(a.file(), p) { return Err(Error::new("busy", format!("{} was replaced just now", p.display())).fix("try again")) }
        sound(&a, p, false, false, l)?; a.check_paths().map_err(|e| Error { msg: format!("{}: {}", p.display(), e.msg), ..e })?; held += a.index.memory(); from.push(a); locks.push(f); metas.push(m);
    }
    let count: usize = from.iter().map(|a| a.index.entries.len()).sum(); let held = held * 3 + count * 160 + o.prefix.iter().zip(&from).map(|(p, a)| p.len() * a.index.entries.len() * 2).sum::<usize>(); let block = from.iter().map(|a| a.index.block).max().unwrap_or(0);
    let threads = plan::rewrite(l, std::iter::empty(), block, held)?; let l = &l.without(plan::Held::Bytes(held));

    // blocks that two inputs both have, byte for byte: `twin[a][b]` is the first of them
    let mut twin: Vec<Vec<(u32, u32)>> = Vec::with_capacity(from.len());
    {   let mut seen: HashMap<(u64, u32, u32, u8), (u32, u32)> = HashMap::new(); let (mut x, mut y) = (vec![], vec![]);
        for (i, a) in from.iter().enumerate() {
            let mut v: Vec<(u32, u32)> = (0..a.index.blocks.len() as u32).map(|b| (i as u32, b)).collect();
            for (b, k) in a.index.blocks.iter().enumerate() { match seen.entry((k.hash, k.len, k.raw, k.class.id())) {
                std::collections::hash_map::Entry::Vacant(e) => { e.insert((i as u32, b as u32)); }
                std::collections::hash_map::Entry::Occupied(e) => { let q = *e.get(); let z = &from[q.0 as usize]; if z.index.backends[z.index.blocks[q.1 as usize].backend as usize] == a.index.backends[k.backend as usize] { z.load(q.1, &mut x)?; a.load(b as u32, &mut y)?; if x == y { v[b] = q } } }
            } }
            twin.push(v);
        }
    }
    // where the content of an entry lies: two entries with the same stretches are equal
    let stretches = |a: u32, e: u32| -> Vec<((u32, u32), u32, u32)> { let ix = &from[a as usize].index; let mut v: Vec<((u32, u32), u32, u32)> = vec![];
        for p in ix.pieces(&ix.entries[e as usize]).iter().filter(|p| p.len > 0) { let t = twin[a as usize][p.block as usize]; match v.last_mut() { Some(x) if x.0 == t && x.1 + x.2 == p.off => x.2 += p.len, _ => v.push((t, p.off, p.len)) } } v };
    // can both be read here without running a command?
    let readable = |a: u32, e: u32| { let ix = &from[a as usize].index; ix.pieces(&ix.entries[e as usize]).iter().all(|p| !ix.backends[ix.blocks[p.block as usize].backend as usize].name.starts_with("cmd:")) };
    // pairs of files, by the two archives they are in, and what is known of each in the end. `must`: if there is too little memory to compare some, that is an error; else they count as different
    let compare = |mut v: Vec<((u32, u32), (u32, u32), usize)>, must: bool, tell: &mut dyn FnMut(usize, bool)| -> Result<()> {
        v.sort_unstable(); v.sort_by_key(|p| (p.0 .0, p.1 .0)); let mut todo = vec![];
        for g in v.chunk_by(|x, y| (x.0 .0, x.1 .0) == (y.0 .0, y.1 .0)) { let (x, y) = (&from[g[0].0 .0 as usize], &from[g[0].1 .0 as usize]); let pairs: Vec<(u32, u32)> = g.iter().map(|p| (p.0 .1, p.1 .1)).collect(); todo.push((to_compare(x, y, &pairs)?, x, y, pairs, g)) }
        if must { l.fits(todo.iter().map(|t| t.0).max().unwrap_or(0))? } else { todo.retain(|t| t.0 <= l.memory) }
        for (_, x, y, pairs, g) in todo { for (ok, p) in equal(x, y, &pairs, l)?.into_iter().zip(g) { tell(p.2, ok) } } Ok(())
    };

    // which entry each name gets
    let mut picks: Vec<Option<Pick>> = Vec::with_capacity(count); let mut names: HashMap<Vec<u8>, u32> = HashMap::with_capacity(count); 
    let mut ask: Vec<((u32, u32), (u32, u32), usize)> = vec![]; let clash = |p: &[u8]| Error::new("conflict", format!("{} is a folder in one of the archives and a file in another; nothing was written", show(p))).fix("--prefix FOLDER, once for each archive, puts each into a folder of its own");
    for (i, a) in from.iter().enumerate() { let ix = &a.index; for (n, e) in ix.entries.iter().enumerate() {
        let (i, n) = (i as u32, n as u32); let mut name = o.prefix.get(i as usize).cloned().unwrap_or_default(); if !name.is_empty() { name.push(b'/') } name.extend_from_slice(ix.path(e)); let file = |k: Kind| matches!(k, Kind::File(_));
        let mut pick = Pick { from: i, entry: n, like: None, name, met: [false; 3] }; let Some(&k) = names.get(&pick.name) else { names.insert(pick.name.clone(), picks.len() as u32); picks.push(Some(pick)); continue };
        let q = picks[k as usize].as_ref().unwrap(); let (z, x) = (&from[q.from as usize].index, &from[q.from as usize].index.entries[q.entry as usize]); if (x.kind == Kind::Dir) != (e.kind == Kind::Dir) { return Err(clash(&pick.name)) }
        // equal, different, or not known yet
        let is = if e.kind == Kind::Dir { Some(true) } else if e.kind == Kind::Link && x.kind == Kind::Link { Some(z.target(x) == ix.target(e)) } else if !file(e.kind) || !file(x.kind) || (x.size, x.crc) != (e.size, e.crc) { Some(false) } else if e.size == 0 || stretches(q.from, q.entry) == stretches(i, n) { Some(true) } else { None };
        let what = match (o.conflict, is) {
            (Conflict::Error, None) => if readable(q.from, q.entry) && readable(i, n) { ask.push(((q.from, q.entry), (i, n), k as usize)); None } else { Some(2) },
            (_, Some(true)) => if file(e.kind) { Some(0) } else { None }, _ => Some(1),
        };
        if let Some(w) = what { picks[k as usize].as_mut().unwrap().met[w] = true }
        if o.conflict == Conflict::Last { pick.met = picks[k as usize].as_ref().unwrap().met; names.insert(pick.name.clone(), picks.len() as u32); picks[k as usize] = None; picks.push(Some(pick)) }
    } }
    compare(ask, true, &mut |k, ok| picks[k].as_mut().unwrap().met[!ok as usize] = true)?;
    let of = |is: &dyn Fn(&[bool; 3]) -> bool| picks.iter().flatten().filter(|q| is(&q.met)).count(); let (same, chosen, unknown) = (of(&|m| m[0] && !m[1]) as u64, of(&|m| m[1]) as u64, of(&|m| m[2] && !m[1]));
    if o.conflict == Conflict::Error && chosen as usize + unknown > 0 {
        let mut differ: Vec<&[u8]> = picks.iter().flatten().filter(|q| q.met[1] || q.met[2]).map(|q| &q.name[..]).collect();
        differ.sort_unstable(); let n = differ.len(); let few = differ.iter().take(3).map(|p| show(p)).collect::<Vec<_>>().join(", ");
        return Err(Error::new("conflict", format!("{} in more than one of the archives{}: {few}{}{}; nothing was written", if n == 1 { "1 name is".into() } else { format!("{n} names are") }, if unknown == n { ", perhaps with different content" } else { " with different content" }, if n > 3 { ", ..." } else { "" }, if unknown == n { " (they could not be compared, for merge does not run the command that packed them)".into() } else if unknown > 0 { format!(" ({unknown} of them could not be compared, for merge does not run the command that packed them)") } else { String::new() }))
            .fix("--on-conflict keep-first or keep-last takes the version of the first or the last archive; --prefix FOLDER, once for each archive, keeps them all"));
    }
    // folders that --prefix names get an entry, so that they come back with usual permissions, or with those of the folder that was packed
    let mut extra: Vec<(Vec<u8>, Meta)> = vec![];
    let is_dir = |p: &[u8]| names.get(p).is_none_or(|&k| { let q = picks[k as usize].as_ref().unwrap(); from[q.from as usize].index.entries[q.entry as usize].kind == Kind::Dir });
    for (p, a) in o.prefix.iter().zip(&from).filter(|x| !x.0.is_empty()) { let newest = a.index.entries.iter().map(|e| e.meta.mtime).max().unwrap_or(0); for k in memchr::memchr_iter(b'/', p).chain([p.len()]) {
        if !is_dir(&p[..k]) { return Err(clash(&p[..k])) }
        let meta = Meta { mode: if k == p.len() { a.index.root.unwrap_or(0o755) & 0o777 } else { 0o755 }, mtime: newest, nanos: 0 };
        if let Some(x) = extra.iter_mut().find(|x| x.0 == p[..k]) { x.1.mode &= if k == p.len() { meta.mode } else { 0o777 }; continue } if !names.contains_key(&p[..k]) { extra.push((p[..k].to_vec(), meta)) }
    } }
    let mut last: Vec<u8> = vec![];
    for q in picks.iter().flatten() { let Some(k) = memchr::memrchr(b'/', &q.name) else { continue }; if last == q.name[..k] { continue } last = q.name[..k].to_vec(); let mut p = &q.name[..k]; loop { if !is_dir(p) { return Err(clash(p)) } match memchr::memrchr(b'/', p) { Some(k) => p = &p[..k], None => break } } }
    drop(names); let mut picks: Vec<Pick> = picks.into_iter().flatten().collect();

    // the same content under another name: kept once, if it can be compared
    let mut seen: HashMap<(u64, u32), u32> = HashMap::new(); let mut ask = vec![]; let entry = |q: &Pick| &from[q.from as usize].index.entries[q.entry as usize];
    for (k, q) in picks.iter().enumerate() { let e = entry(q); if !matches!(e.kind, Kind::File(_)) || e.size < SHARE { continue }
        match seen.entry((e.size, e.crc)) { std::collections::hash_map::Entry::Vacant(v) => { v.insert(k as u32); } std::collections::hash_map::Entry::Occupied(v) => { let z = &picks[*v.get() as usize];
            if z.from != q.from && stretches(z.from, z.entry) != stretches(q.from, q.entry) && readable(z.from, z.entry) && readable(q.from, q.entry) { ask.push(((z.from, z.entry), (q.from, q.entry), k)) } } } }
    drop(seen); let mut like: Vec<(usize, (u32, u32))> = vec![]; let of: HashMap<usize, (u32, u32)> = ask.iter().map(|x| (x.2, x.0)).collect(); compare(ask, false, &mut |k, ok| if ok { like.push((k, of[&k])) })?; let shared = like.len() as u64; for (k, x) in like { picks[k].like = Some(x) }

    // the blocks that are used, in the order of the inputs
    let mut used: Vec<Vec<bool>> = from.iter().map(|a| vec![false; a.index.blocks.len()]).collect();
    for q in &picks { let (a, e) = q.like.unwrap_or((q.from, q.entry)); let ix = &from[a as usize].index; for p in ix.pieces(&ix.entries[e as usize]).iter().filter(|p| p.len > 0) { let t = twin[a as usize][p.block as usize]; used[t.0 as usize][t.1 as usize] = true } }
    let (mut parts, mut kept, mut numbers) = (vec![], vec![], vec![]);
    for (i, a) in from.iter().enumerate() { let mut v = vec![0u8; a.index.backends.len()];
        for (b, k) in a.index.blocks.iter().enumerate() { if used[i][b] { parts.push(Part { from: i as u32, blocks: vec![b as u32], again: false }); v[k.backend as usize] = number(&mut kept, &a.index.backends[k.backend as usize])? } } numbers.push(v) }
    if kept.is_empty() { kept.push(from[0].index.backends[from[0].index.main() as usize].clone()) }
    // nobody may see more than each of the packed folders allowed
    let root = from.iter().enumerate().filter(|(i, _)| o.prefix.get(*i).is_none_or(|p| p.is_empty())).filter_map(|(_, a)| a.index.root).reduce(|a, b| a & b);

    // what a later glasspack put into them: kept if all that have it have the same
    let (mut extras, mut notes): (Vec<Extra>, Vec<String>) = (vec![], vec![]); let mut of: BTreeMap<u64, Vec<&Extra>> = BTreeMap::new(); for x in from.iter().flat_map(|a| &a.index.extras).filter(|x| x.mark == 1) { of.entry(x.number).or_default().push(x) }
    for (n, v) in of { if v.iter().all(|x| *x == v[0]) { extras.push(v[0].clone()) } else { notes.push(format!("part {n} of the archives, which this glasspack does not know, differs between them and was left out")) } }

    let out = Out::create(to, &[], &metas, o.force, "to replace it: --force   ")?; let wrong = |e: Error| if e.code == "io" { Error { msg: format!("{}: {}", to.display(), e.msg), ..e } } else { e };
    out.f.write_all_at(HEADER, 0).map_err(Error::from).map_err(wrong)?; let w = write(&from, &parts, &numbers, None, &out.f, threads).map_err(wrong)?;
    let each = |eat: Eat| -> Result<()> {
        for (p, m) in &extra { eat(Shown { path: p, kind: Kind::Dir, meta: *m, target: b"", size: 0, crc: 0, pieces: &[] })? }
        let mut pieces = vec![];
        for q in &picks {
            let (ix, e) = (&from[q.from as usize].index, entry(q)); let (a, n) = q.like.unwrap_or((q.from, q.entry)); let z = &from[a as usize].index; pieces.clear();
            pieces.extend(z.pieces(&z.entries[n as usize]).iter().filter(|p| p.len > 0).map(|p| { let t = twin[a as usize][p.block as usize]; Piece { block: w.place[t.0 as usize][t.1 as usize], repeat: p.repeat || q.like.is_some() || t != (a, p.block), ..*p } }));
            eat(Shown { path: &q.name, kind: e.kind, meta: e.meta, target: ix.target(e), size: e.size, crc: e.crc, pieces: &pieces })?
        } Ok(())
    };
    let size = finish(&out, &w.blocks, &kept, root, extras, w.at, l, &each).map_err(wrong)?; let new = Archive::of(out.f.try_clone()?, size, l.memory)?; let spare = spare(&new.index, &|_| false).1;
    if o.force { let has: std::collections::HashSet<&[u8]> = new.index.entries.iter().map(|e| new.index.path(e)).collect(); notes.extend(crate::pack::replaced(to, &Default::default(), &|p| has.contains(p), l.memory / 2, l.memory)?) } drop(new); out.finish()?; drop(locks);
    let (files, bytes) = picks.iter().filter(|q| matches!(entry(q).kind, Kind::File(_))).fold((0, 0), |s, q| (s.0 + 1, s.1 + entry(q).size));
    Ok(Merged { notes, files, bytes, inputs: from.iter().map(|a| a.size).sum(), size, same, chosen, shared, spare })
}
