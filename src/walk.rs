//! Reads many files of an archive in order while whole blocks are worked on side by side.
//! A job is a block with those of its pieces that come close together in the output. Workers turn each job into a result; the caller's
//! `eat` gets the pieces of the files in order, each with its job's result. A block that is needed again much later is read again: so
//! results never have to be kept for long, and memory stays bounded however files share their content.
use crate::{block::Worker, format::*, plan::{self, Limits}, read::Archive, transform::Class, util::*};
use std::{collections::{HashMap, HashSet}, sync::{Arc, Condvar, Mutex}};

/// A piece of a wanted file. It covers `rows` lines of the block from `row`; `line` is the file's line number at its start.
/// `head`: it begins inside a line that the piece before began. `tail`: its last line goes on in the next piece.
/// `raw`: its lines are not exactly lines of the block, so only its bytes (`off`, `len`) can be used.
#[derive(Clone, Copy, Debug)]
pub struct Use { pub file: u32, pub block: u32, pub off: u32, pub len: u32, pub row: u32, pub rows: u32, pub line: u64, pub first: bool, pub last: bool, pub head: bool, pub tail: bool, pub raw: bool, pub slot: u32, job: u32, more: bool }
const NONE: u32 = u32::MAX;
/// `at`, `len`: the job's part of the list of uses.
struct Job { block: u32, at: u32, len: u32 }
pub enum Flow { More, SkipFile, Stop }

/// One thread's tools.
pub struct Tool<'a> { pub a: &'a Archive, pub w: Worker, pub packed: Vec<u8>, pub raw: Vec<u8> }
impl Tool<'_> {
    /// All bytes of block `b`, whose packed form is in `packed`.
    pub fn unpack(&mut self, b: u32) -> Result<()> { self.unpack_if(b, &|_| true).map(|_| ()) }
    pub fn unpack_if(&mut self, b: u32, f: &dyn Fn(&[u8]) -> bool) -> Result<bool> { self.raw.clear(); self.w.unpack_if(&self.packed, self.a.index.blocks[b as usize].raw as usize, &mut self.raw, f) }
}
/// Does one job: uses of one block, in order of position. Returns the result and its size in bytes.
pub type Work<'w, R> = &'w (dyn Fn(&mut Tool, &[Use], &[u32]) -> Result<(R, usize)> + Sync);

/// The pieces of `files` (numbers of index entries), in order.
pub fn uses(ix: &Index, files: &[u32]) -> Vec<Use> {
    let mut v: Vec<Use> = Vec::with_capacity(files.iter().map(|&f| ix.entries[f as usize].pieces.1 as usize).sum());
    for &f in files {
        let p = ix.pieces(&ix.entries[f as usize]); let mut line = 1u64; let mut head = false;
        for (i, p) in p.iter().enumerate().filter(|(_, p)| p.len > 0) {
            let last = i + 1 == ix.entries[f as usize].pieces.1 as usize; let tail = p.open && !last;
            v.push(Use { file: f, block: p.block, off: p.off, len: p.len, row: p.row, rows: p.lines + (p.open && last) as u32, line, first: i == 0, last, head, tail, raw: head || tail || p.mid || (p.open && p.repeat), slot: 0, job: 0, more: false });
            line += p.lines as u64; head = p.open;
        }
    }
    v
}

/// Cuts the uses into jobs, numbered in the order in which they are first needed. A job's uses lie within `near` bytes of the output.
fn plan_jobs(uses: &mut [Use], blocks: usize, near: u64) -> (Vec<Job>, Vec<u32>) {
    let (mut jobs, mut open, mut pos) = (vec![], vec![(NONE, 0u64, 0u32); blocks], 0u64); // per block: its current job, where that began, its last use
    for i in 0..uses.len() {
        let (b, len) = (uses[i].block, uses[i].len); let o = &mut open[b as usize];
        if o.0 == NONE || pos - o.1 > near { *o = (jobs.len() as u32, pos, i as u32); jobs.push(Job { block: b, at: 0, len: 0 }) } else { uses[o.2 as usize].more = true; o.2 = i as u32 }
        uses[i].job = o.0; uses[i].more = false; jobs[o.0 as usize].len += 1; pos += len as u64;
    }
    let mut n = 0; for j in &mut jobs { j.at = n; n += j.len; j.len = 0 }
    let mut by = vec![0u32; uses.len()];
    for (i, u) in uses.iter().enumerate() { let j = &mut jobs[u.job as usize]; by[(j.at + j.len) as usize] = i as u32; j.len += 1 }
    for j in &jobs {
        let g = &mut by[j.at as usize..(j.at + j.len) as usize]; g.sort_by_key(|&i| { let u = &uses[i as usize]; (u.off, u.len) });
        for (s, &i) in g.iter().enumerate() { uses[i as usize].slot = s as u32 }
    }
    (jobs, by)
}

/// `done`: results, or why there is none, with their size. `error`: a thread could not go on at all.
struct State<R> { next: usize, done: HashMap<u32, (Result<Arc<R>>, usize)>, running: HashSet<u32>, dead: HashSet<u32>, waiting: usize, stop: bool, error: Option<Error> }

/// Would `walk` have enough memory? The error names what it needs.
pub fn fits(a: &Archive, mut uses: Vec<Use>, l: &Limits, x: (usize, usize, usize)) -> Result<()> { layout(a, &mut uses, l, x).map(|_| ()) }
/// The jobs, how many threads, what to say about that, and the memory for results.
fn layout(a: &Archive, uses: &mut Vec<Use>, l: &Limits, (held, room, per_row): (usize, usize, usize)) -> Result<(Vec<Job>, Vec<u32>, usize, Vec<String>, usize)> {
    // a quarter of the memory is for results; if that leaves too little, the least that works, which is also what an error names
    let reading = a.reading(uses.iter().map(|u| u.block))?; const LEAST: usize = 16 << 20; let mut keep = (l.memory.saturating_sub(a.index.memory() + held) / 4).max(LEAST);
    loop {
        let (jobs, by) = plan_jobs(uses, a.index.blocks.len(), keep as u64 / 4);
        let used = held + a.index.memory() + uses.capacity() * std::mem::size_of::<Use>() + by.capacity() * 4 + jobs.capacity() * 64;
        let most = jobs.iter().map(|j| rows(uses, &by[j.at as usize..(j.at + j.len) as usize])).max().unwrap_or(0);
        match plan::search(l, &reading, used + keep, room + most * per_row, helpers(jobs.len())) { Ok((t, n)) => return Ok((jobs, by, t, n, keep)), Err(_) if keep > LEAST => keep = LEAST, Err(e) => return Err(e) }
    }
}

/// A thread has to fill its buffers first, which costs about as much as a few blocks: so many are worth starting.
fn helpers(jobs: usize) -> usize { jobs / 8 + 2 }

/// Works through `uses` in order. `held`: memory that the caller needs for itself. `room`, and `per_row` for every line of the job: most bytes a result may take, beyond the block itself.
pub fn walk<R: Send + Sync>(a: &Archive, mut uses: Vec<Use>, l: &Limits, (held, room, per_row): (usize, usize, usize), work: Work<R>, eat: &mut dyn FnMut(&Use, &R) -> Result<Flow>) -> Result<Vec<String>> {
    let (jobs, by, threads, notes, keep) = layout(a, &mut uses, l, (held, room, per_row))?;
    let (uses, by, jobs) = (&uses[..], &by[..], &jobs[..]);
    let m = Mutex::new(State::<R> { next: 0, done: HashMap::new(), running: HashSet::new(), dead: HashSet::new(), waiting: 0, stop: false, error: None }); let cv = Condvar::new();
    let tool = || -> Result<Tool> { Ok(Tool { a, w: a.worker()?, packed: vec![], raw: vec![] }) };
    let run = |t: &mut Tool, j: u32| -> Result<(R, usize)> { let j = &jobs[j as usize]; t.w.turn(a.of_block(j.block)?)?; a.load(j.block, &mut t.packed)?; work(t, uses, &by[j.at as usize..(j.at + j.len) as usize]) };
    let worker = || -> Result<()> {
        let mut t = tool()?; let mut st = m.lock().unwrap();
        loop {
            while st.next < jobs.len() && st.dead.contains(&(st.next as u32)) { st.next += 1 }
            if st.stop || st.next == jobs.len() { return Ok(()) }
            if st.waiting >= keep / 2 { st = cv.wait(st).unwrap(); continue }
            let b = st.next as u32; st.next += 1; st.running.insert(b); drop(st);
            let r = run(&mut t, b);
            st = m.lock().unwrap(); st.running.remove(&b);
            // an error waits for its turn like a result: what comes before it is still given out, and the first one is told, whatever the threads do
            if !st.dead.contains(&b) { let r = match r { Ok((x, n)) => (Ok(Arc::new(x)), n), Err(e) => (Err(e), 0) }; st.waiting += r.1; st.done.insert(b, r); }
            cv.notify_all();
        }
    };
    // the caller's side: one piece after another
    let consume = |eat: &mut dyn FnMut(&Use, &R) -> Result<Flow>| -> Result<()> {
        let mut own: Option<Tool> = None; let mut held: Vec<Option<Arc<R>>> = (0..jobs.len()).map(|_| None).collect(); let mut skip = NONE;
        for u in uses {
            let last = !u.more; let b = u.job as usize;
            if u.file == skip {
                if last && held[b].take().is_none() { let mut st = m.lock().unwrap(); st.dead.insert(u.job); if let Some(x) = st.done.remove(&u.job) { st.waiting -= x.1; cv.notify_all() } }
                continue;
            }
            if held[b].is_none() {
                let mut st = m.lock().unwrap();
                let r = loop {
                    if let Some(e) = st.error.take() { return Err(e) }
                    if let Some(x) = st.done.remove(&u.job) { st.waiting -= x.1; cv.notify_all(); break Some(x.0?) }
                    if st.running.contains(&u.job) { st = cv.wait(st).unwrap() } else { st.dead.insert(u.job); break None }
                };
                drop(st);
                let r = match r { Some(r) => r, None => { if own.is_none() { own = Some(tool()?) } Arc::new(run(own.as_mut().unwrap(), u.job)?.0) } };
                held[b] = Some(r);
            }
            let flow = eat(u, held[b].as_ref().unwrap())?;
            if last { held[b] = None }
            match flow { Flow::More => {} Flow::SkipFile => skip = u.file, Flow::Stop => break }
        }
        Ok(())
    };
    let extra = if threads > 1 { threads.min(helpers(jobs.len())) } else { 0 };
    std::thread::scope(|s| {
        for _ in 0..extra { let started = std::thread::Builder::new().spawn_scoped(s, || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&worker)).unwrap_or_else(|_| Err(Error::new("bug", "a reading thread failed")));
            if let Err(e) = r { let mut st = m.lock().unwrap_or_else(|p| p.into_inner()); st.stop = true; st.error.get_or_insert(e); cv.notify_all() }
        }); if started.is_err() { break } } // no more threads: those that run must do, and the one that prints works too
        let r = consume(eat); m.lock().unwrap_or_else(|p| p.into_inner()).stop = true; cv.notify_all(); r
    })?;
    Ok(notes)
}

/// Lines `from..=to` (counted from 1) of the file with this number in the index.
#[derive(Clone, Copy, Debug)]
pub struct Want { pub file: u32, pub from: u64, pub to: u64 }
/// The pieces that hold wanted lines; and for each, which of the `want`s it is for.
fn wanted(ix: &Index, want: &[Want]) -> (Vec<Use>, Vec<u32>) {
    let files: Vec<u32> = want.iter().map(|w| w.file).collect(); let mut uses = uses(ix, &files);
    let mut of: Vec<u32> = Vec::with_capacity(uses.len()); for (k, &f) in files.iter().enumerate() { let n = ix.pieces(&ix.entries[f as usize]).iter().filter(|p| p.len > 0).count(); of.resize(of.len() + n, k as u32) }
    let all = |w: &Want| (w.from, w.to) == (1, u64::MAX);
    if !want.iter().all(all) {
        let keep: Vec<bool> = uses.iter().zip(&of).map(|(u, &k)| { let w = &want[k as usize]; u.line <= w.to && u.line + u.rows as u64 + u.tail as u64 > w.from }).collect();
        let mut i = 0; uses.retain(|_| { i += 1; keep[i - 1] }); let mut i = 0; of.retain(|_| { i += 1; keep[i - 1] });
    }
    (uses, of)
}
/// Part of a piece: its lines from number `from` to `to`. `line`: the number of its first one.
fn part(d: &[u8], line: u64, w: &Want) -> (usize, usize) {
    let nth = |n: u64| memchr::memchr_iter(b'\n', d).nth(n as usize).map_or(d.len(), |x| x + 1);
    let to = if w.to == u64::MAX { d.len() } else { nth(w.to - line) }; (if w.from > line { nth(w.from - line - 1).min(to) } else { 0 }, to)
}
/// The lines that are wanted, in order: `eat` gets the number of the want, some bytes, and whether they are its last. Nothing comes for a want that no line fits.
pub fn cat(a: &Archive, want: &[Want], l: &Limits, eat: &mut dyn FnMut(usize, &[u8], bool) -> Result<()>) -> Result<()> {
    let (uses, of) = wanted(&a.index, want); let (held, mut at) = (uses.len() * 8 + of.capacity() * 4 + std::mem::size_of_val(want), 0);
    walk(a, uses, l, (held, a.index.block, 0), &|t, u, mine| {
        t.unpack(u[mine[0] as usize].block)?;
        let mut r = mine.iter().map(|&i| { let (u, w) = (&u[i as usize], &want[of[i as usize] as usize]);
            if (w.from, w.to) == (1, u64::MAX) { return Ok((u.off, u.off + u.len)) }
            let d = t.raw.get(u.off as usize..(u.off + u.len) as usize).ok_or_else(|| corrupt("piece outside its block"))?; let (x, y) = part(d, u.line, w); Ok((u.off + x as u32, u.off + y as u32)) }).collect::<Result<Vec<(u32, u32)>>>()?;
        let b = compact(&t.raw, &mut r.iter_mut()); let n = b.len() + r.len() * 8; Ok(((b, r), n))
    }, &mut |u, (b, r)| {
        let k = of[at]; at += 1; let r = r[u.slot as usize]; eat(k as usize, &b[r.0 as usize..r.1 as usize], of.get(at) != Some(&k))?; Ok(Flow::More)
    })?;
    Ok(())
}

/// What a character is for GNU `wc` in a UTF-8 locale: it separates words, it is seen, or neither, as control characters and bytes that are not UTF-8.
/// A word stands between separators and has something that is seen. Characters that Unicode has not given out count as seen: telling them apart takes a table of 711 ranges.
const SEEN: u8 = 1; const SPACE: u8 = 2;
/// Of a character beyond ASCII at the start of `d`: what it is, and its length. None: it is cut off by the end of `d`. Every byte that begins no character stands for itself.
fn wide(d: &[u8]) -> Option<(u8, usize)> {
    let (n, low, high) = match d[0] { 0xc2..=0xdf => (2, 0x80, 0xbf), 0xe0 => (3, 0xa0, 0xbf), 0xed => (3, 0x80, 0x9f), 0xe1..=0xef => (3, 0x80, 0xbf), 0xf0 => (4, 0x90, 0xbf), 0xf1..=0xf3 => (4, 0x80, 0xbf), 0xf4 => (4, 0x80, 0x8f), _ => return Some((0, 1)) };
    let mut c = d[0] as u32 & (0x7f >> n);
    for i in 1..n { let Some(&x) = d.get(i) else { return None }; if !(if i == 1 { low..=high } else { 0x80..=0xbf }).contains(&x) { return Some((0, 1)) } c = c << 6 | x as u32 & 0x3f }
    let kind = match c { 0xa0 | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x2060 | 0x3000 => SPACE, 0x80..=0x9f | 0x2028 | 0x2029 | 0x40000..=0xe0000 | 0xe01f0..=0xeffff => 0, _ => SEEN }; Some((kind, n))
}
/// Up to three bytes of a character that the edge of a piece cuts.
#[derive(Clone, Copy, Default)]
struct Cut { b: [u8; 3], n: u8 }
impl Cut { fn of(d: &[u8]) -> Cut { let mut c = Cut { n: d.len() as u8, ..Cut::default() }; c.b[..d.len()].copy_from_slice(d); c } fn get(&self) -> &[u8] { &self.b[..self.n as usize] } }
/// The words of a piece, but for what depends on its neighbours.
#[derive(Clone, Copy, Default)]
struct Words { n: u64, /** Before the first separator, and after the last: is something seen there? */ head: bool, tail: bool, /** No separator at all. */ one: bool,
    /** Bytes at the start that may end a character of the piece before, and whether there is nothing else; bytes at the end that begin one. */ first: Cut, only: bool, last: Cut }
/// Goes through characters: `n` words have ended, something is `seen` since the last separator, and `any` separator came; `head`: what was seen before the first.
#[derive(Default)]
struct Count { n: u64, seen: bool, any: bool, head: bool }
impl Count { fn take(&mut self, kind: u8) { if kind == SPACE { if self.any { self.n += self.seen as u64 } else { self.any = true; self.head = self.seen } self.seen = false } else { self.seen |= kind == SEEN } } }
fn words(d: &[u8]) -> Words {
    static KIND: [u8; 256] = { let mut t = [0; 256]; let mut i = 33; while i < 127 { t[i] = SEEN; i += 1 } let s = b" \t\n\r\x0b\x0c"; let mut i = 0; while i < s.len() { t[s[i] as usize] = SPACE; i += 1 } t };
    let k = d.iter().take(3).take_while(|&&c| c & 0xc0 == 0x80).count(); let (first, d) = (Cut::of(&d[..k]), &d[k..]);
    let (mut c, mut i, mut last) = (Count::default(), 0, Cut::default());
    while i < d.len() {
        let part = &d[i..(i + 64).min(d.len())];
        if c.any && part.is_ascii() { // nearly all text: without a jump for each character
            let (mut n, mut seen) = (0u8, c.seen as u8); for &x in part { let k = KIND[x as usize]; let space = k >> 1; n += seen & space; seen = (seen | k & 1) & !space } c.n += n as u64; c.seen = seen != 0; i += part.len(); continue
        }
        let end = i + part.len(); while i < end { if d[i] < 0x80 { c.take(KIND[d[i] as usize]); i += 1 } else { match wide(&d[i..]) { Some((k, n)) => { c.take(k); i += n } None => { last = Cut::of(&d[i..]); i = d.len() } } } }
    }
    Words { n: c.n, head: if c.any { c.head } else { c.seen }, tail: c.seen, one: !c.any, first, only: d.is_empty(), last }
}
/// Puts the pieces of a file together. `cut`: the start of a character that goes on in the next piece.
#[derive(Default)]
struct Joined { n: u64, open: bool, cut: Cut }
impl Joined {
    fn add(&mut self, w: &Words) {
        if self.cut.n > 0 {
            let mut b = self.cut.get().to_vec(); b.extend_from_slice(w.first.get());
            match wide(&b) { None if w.only => { self.cut = Cut::of(&b); return } Some((SPACE, _)) => { self.n += self.open as u64; self.open = false } Some((SEEN, _)) => self.open = true, _ => {} }
        }
        if w.one { self.open |= w.head } else { self.n += (self.open | w.head) as u64 + w.n; self.open = w.tail } self.cut = w.last;
    }
    fn end(&mut self) -> u64 { let n = self.n + self.open as u64; *self = Joined::default(); n }
}
/// How many words each of these files has.
pub fn count_words(a: &Archive, files: &[u32], l: &Limits) -> Result<Vec<u64>> {
    let mut o = vec![0u64; files.len()]; let want: Vec<Want> = files.iter().map(|&file| Want { file, from: 1, to: u64::MAX }).collect(); let (uses, of) = wanted(&a.index, &want); drop(want);
    let (mut at, mut sum) = (0, Joined::default()); let held = uses.len() * std::mem::size_of::<Words>() + of.capacity() * 4 + o.len() * 8;
    walk(a, uses, l, (held, 0, 0), &|t, u, mine| {
        t.unpack(u[mine[0] as usize].block)?; let mut v: Vec<Words> = Vec::with_capacity(mine.len()); let mut before = None;
        for &i in mine { let u = &u[i as usize]; if before == Some((u.off, u.len)) { v.push(*v.last().unwrap()); continue } before = Some((u.off, u.len)); v.push(words(t.raw.get(u.off as usize..(u.off + u.len) as usize).ok_or_else(|| corrupt("piece outside its block"))?)) }
        let n = v.len() * std::mem::size_of::<Words>(); Ok((v, n))
    }, &mut |u, v| {
        let k = of[at]; at += 1; sum.add(&v[u.slot as usize]); if of.get(at) != Some(&k) { o[k as usize] = sum.end() } Ok(Flow::More)
    })?;
    Ok(o)
}

/// Lines in a job; the same piece used again counts once.
pub fn rows(uses: &[Use], mine: &[u32]) -> usize {
    let (mut n, mut last) = (0, None);
    for &i in mine { let u = &uses[i as usize]; if last != Some((u.off, u.len)) { n += u.rows as usize; last = Some((u.off, u.len)) } } n
}
/// Makes room for a long list of results once: growing it bit by bit would need two copies. Memory that is not used is not taken.
pub fn reserve<T>(v: &mut Vec<T>, n: usize) { if n > 1 << 16 { v.reserve_exact(n) } }
/// Gives back what a short list does not use.
pub fn shrink<T>(v: &mut Vec<T>) { if v.len() < 1 << 16 { v.shrink_to_fit() } }

/// Can lines of this file be searched?
pub fn is_text(k: Kind) -> bool { matches!(k, Kind::File(c) if c != Class::Binary) }

/// Returns only the parts of `text` that the ranges cover, and moves the ranges to match.
pub fn compact(text: &[u8], ranges: &mut dyn Iterator<Item = &mut (u32, u32)>) -> Vec<u8> {
    let mut v: Vec<&mut (u32, u32)> = ranges.filter_map(|r| if r.0 < r.1 { Some(r) } else { *r = (0, 0); None }).collect(); v.sort_unstable_by_key(|r| (r.0, r.1));
    let mut out = vec![]; let (mut from, mut to, mut at) = (0u32, 0u32, 0u32); // text[from..to] is at `at` in `out`
    for r in v {
        if r.0 >= to { from = r.0; to = r.0; at = out.len() as u32 }
        if r.1 > to { out.extend_from_slice(&text[to as usize..r.1 as usize]); to = r.1 }
        *r = (r.0 - from + at, r.1 - from + at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// However the text is cut into pieces, also inside a character, the number is the same as for the whole.
    #[test] fn words_of_pieces() {
        let of = |parts: &[&[u8]]| { let mut j = Joined::default(); for p in parts { j.add(&words(p)) } j.end() };
        for (t, n) in [(&b"\xe4\xbd\xa0\xe5\xa5\xbd \xe4\xb8\x96\xe7\x95\x8c"[..], 2), ("a\u{3000}b\u{a0}\u{2028} é\u{85}\n😀\u{2003}😀".as_bytes(), 5), (b"\xff \xe4\xbd \xa0 a\xff\xffb \xf0\x9f\x98", 1), (b"\xe4\xe2\x80\x83b\xe2\x80", 1), (b"", 0), ("\u{feff}".as_bytes(), 1), (b"a\xe3\x80\x80", 1), (b"\xf0\x9f\x98\x80\x80\x80\x80\x80 x", 2)] {
            assert_eq!(of(&[t]), n, "{t:?}"); let one: Vec<&[u8]> = t.chunks(1).collect(); assert_eq!(of(&one), n, "{t:?}");
            for i in 0..=t.len() { for k in i..=t.len() { let v: Vec<&[u8]> = [&t[..i], &t[i..k], &t[k..]].into_iter().filter(|p| !p.is_empty()).collect(); assert_eq!(of(&v), n, "{t:?} {i} {k}") } }
        }
    }
}
