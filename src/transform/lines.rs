//! Step 1, "lines": every line becomes a skeleton number plus values; each slot of each skeleton is a column.
//! Lines with a rare skeleton are kept whole.
//!
//! Main stream: lines, skeletons { length, rows, text }, skeleton number per line (0 = kept whole),
//! lines that have no line end, the whole lines, then per column: codec << 1 | separate, and its data; or, if separate, its summary.
//!
//! Step 2, "lines by content": the same, but every column goes to the stream of its kind, and the first stream serves as context when the
//! text is compressed. Streams: main; small number columns; text columns; then large number columns, each alone. Per column in the main
//! stream: codec << 2 | place. Place 0: its data follows (one value, or a list of values). 1, 2: its length in the stream of numbers or of
//! text, where columns lie in order, and its summary if it is not of numbers and has `KNOWN` bytes or more. 3: its summary.
//!
//! Steps 3 to 6 are steps 1 and 2 with columns of the block (`share.rs`): after the whole lines come their number and { rows, column }. In all steps the
//! last stream is the table of ids, if a column holds some.
use super::{column::{self, Link, Reader}, ids::{Ids, Table}, share::{self, Groups, Scan}, link::{self, Finder, Held}, split::{self, Val, SLOT}, *};
use crate::{block::Worker, crew::{Crew, COLUMNS}, mem::sparse};
use memchr::memchr;
use std::sync::Mutex;

pub const ID: u8 = 1;
pub const CONTENT: u8 = 2;
pub const SHARED: u8 = 3;
pub const SHARED_CONTENT: u8 = 4;
/// The same as 3 and 4 for a block without skeletons: there are no columns to look at, so readers put it together at once.
pub const WHOLE: u8 = 5;
pub const WHOLE_CONTENT: u8 = 6;
pub struct Lines;
pub struct Content;
/// Steps 3 to 6. What they write is step 1 or 2 if no values are shared (`Streams::step`). `whole`: all lines are kept whole, and values only cut out of them.
pub struct Shared { pub content: bool, pub whole: bool }
#[derive(Clone, Copy, PartialEq)]
enum Mode { /** No columns of ids, times and 32-bit numbers. */ Plain, /** No columns of the block. */ Old, Share, Whole }
const HERE: u64 = 0;
const NUMS: u64 = 1;
const TEXT: u64 = 2;
/// Number of the stream of text columns, the only one that has the main stream as context.
pub const TEXTS: usize = TEXT as usize;
const ALONE: u64 = 3;

const fn max_lines(block: usize) -> usize { block / 4 }
pub const fn max_values(block: usize) -> usize { block / 2 }
const MAX_SKELETONS: usize = 1 << 16;
/// Longer lines are kept whole: their skeletons would hardly ever repeat.
pub const MAX_SPLIT: usize = 1 << 16;
/// A skeleton needs this many lines to be worth its columns.
const MIN_ROWS: u32 = 6;
/// Columns at least this large get a stream of their own.
const SEPARATE: usize = 32 << 10;
/// Step 2: columns in a shared stream have a summary from this size on. Part of the format.
pub const KNOWN: usize = 256;
/// Fewer values than this are not worth the help of other threads.
const ALONE_BELOW: usize = 1 << 16;
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Line { skel: u32, val: u32, end: u32 }
struct Skel { at: u32, len: u32, hash: u64, rows: u32, /** The end of the text says which values have a look of their own, and is not stored. */ tail: u32 }
/// Such a value in a skeleton: its slot (2 bytes) and look (4).
const TAIL: usize = 6;

#[derive(Default)]
pub struct EncScratch {
    vals: Vec<Val>, lines: Vec<Line>, no_end: Vec<u32>, sk: Vec<u8>,
    text: Vec<u8>, skels: Vec<Skel>, slots: Vec<u32>, // skeleton table: texts back to back, records, hash -> number + 1
    rows: Vec<u32>, kit: Kit, ids: Ids,
}
/// What writing columns takes, for each thread.
#[derive(Default)]
struct Kit { col: Vec<u8>, dict: column::Dict, find: Finder, held: Held }
/// Upper bound on `EncScratch`.
pub const fn enc_max(block: usize) -> usize { max_values(block) * 8 + max_lines(block) * (12 + 4 + 4) + MAX_SPLIT * 2 + block + MAX_SKELETONS * (24 + 2 * 4) + max_encoded(block) + column::DICT_MAX + link::FIND_MAX + share::lists_max(block) + super::ids::table_max(block) }

impl EncScratch {
    fn clear(&mut self, block: usize) {
        if self.vals.capacity() == 0 { // full size at once: growing step by step would need old and new copies together
            self.vals.reserve_exact(max_values(block)); self.lines.reserve_exact(max_lines(block)); self.no_end.reserve_exact(max_lines(block));
            self.rows.reserve_exact(max_lines(block)); self.text.reserve_exact(block); self.skels.reserve_exact(MAX_SKELETONS);
            sparse(&mut self.lines); sparse(&mut self.no_end); sparse(&mut self.rows); sparse(&mut self.text); sparse(&mut self.skels);
        }
        self.vals.clear(); self.lines.clear(); self.no_end.clear(); self.text.clear(); self.skels.clear();
        self.slots.clear(); self.slots.resize(1024, 0);
    }
    /// Number of the skeleton in `self.sk`; None when there are too many.
    #[inline] fn skeleton(&mut self, last: u32, tail: usize, block: usize) -> Option<u32> {
        let h = column::hash(&self.sk);
        let same = |s: &Skel, text: &[u8], sk: &[u8]| s.hash == h && &text[s.at as usize..(s.at + s.len) as usize] == sk;
        if last != NONE && same(&self.skels[last as usize], &self.text, &self.sk) { return Some(last) }
        let mut mask = self.slots.len() - 1; let mut p = h as usize & mask;
        while self.slots[p] != 0 {
            let i = self.slots[p] - 1; if same(&self.skels[i as usize], &self.text, &self.sk) { return Some(i) }
            p = (p + 1) & mask;
        }
        if self.skels.len() == MAX_SKELETONS || self.text.len() + self.sk.len() > block { return None }
        self.skels.push(Skel { at: self.text.len() as u32, len: self.sk.len() as u32, hash: h, rows: 0, tail: tail as u32 });
        self.text.extend_from_slice(&self.sk);
        self.slots[p] = self.skels.len() as u32;
        if self.skels.len() * 2 > self.slots.len() {
            let n = self.slots.len() * 2; self.slots.clear(); self.slots.resize(n, 0); mask = n - 1;
            for (i, s) in self.skels.iter().enumerate() { let mut p = s.hash as usize & mask; while self.slots[p] != 0 { p = (p + 1) & mask } self.slots[p] = i as u32 + 1 }
        }
        Some(self.skels.len() as u32 - 1)
    }
}

impl Step for Lines {
    fn id(&self) -> u8 { ID }
    fn encode_with(&self, x: Input, s: &mut Scratch, o: &mut Streams, crew: &dyn Crew) -> bool { encode(x, s, o, false, Mode::Plain, crew) }
    fn decode(&self, streams: &[&[u8]], raw_len: usize, s: &mut Scratch, out: &mut Vec<u8>) -> Result<()> { decode(streams, raw_len, s, out, false, false) }
}
impl Step for Content {
    fn id(&self) -> u8 { CONTENT }
    fn encode_with(&self, x: Input, s: &mut Scratch, o: &mut Streams, crew: &dyn Crew) -> bool { encode(x, s, o, true, Mode::Plain, crew) }
    fn decode(&self, streams: &[&[u8]], raw_len: usize, s: &mut Scratch, out: &mut Vec<u8>) -> Result<()> { decode(streams, raw_len, s, out, true, false) }
}
impl Step for Shared {
    fn id(&self) -> u8 { if self.whole { WHOLE + self.content as u8 } else { SHARED + self.content as u8 } }
    fn encode_with(&self, x: Input, s: &mut Scratch, o: &mut Streams, crew: &dyn Crew) -> bool { encode(x, s, o, self.content, if self.whole { Mode::Whole } else { Mode::Share }, crew) }
    fn decode(&self, streams: &[&[u8]], raw_len: usize, s: &mut Scratch, out: &mut Vec<u8>) -> Result<()> { decode(streams, raw_len, s, out, self.content, true) }
}

/// Puts a finished column in its place. False: the block has become longer than it was, so the transform is no use.
fn place(o: &mut Streams, col: &[u8], sum: &Summary, content: bool, most: usize) -> bool {
    o.special |= matches!(sum.codec, column::HEX | column::CLOCK | column::FLOAT);
    let large = col.len() >= if column::linked(sum.codec) { link::SEPARATE } else { SEPARATE };
    if !content {
        vint(&mut o.main, (sum.codec as u64) << 1 | large as u64);
        if large { put_summary(&mut o.main, sum); o.big.extend_from_slice(col); o.ends.push(o.big.len()) } else { o.main.extend_from_slice(col) }
        return o.main.len() + o.big.len() <= most
    }
    let place = match sum.codec { column::CONST | column::DICT => HERE, column::TEXT => TEXT, _ if large => ALONE, _ => NUMS };
    vint(&mut o.main, (sum.codec as u64) << 2 | place);
    let to = match place { HERE => &mut o.main, NUMS => { vint(&mut o.main, col.len() as u64); &mut o.nums } TEXT => { vint(&mut o.main, col.len() as u64); &mut o.text } _ => &mut o.big };
    to.extend_from_slice(col);
    if place == ALONE { o.ends.push(o.big.len()) }
    if place == ALONE || place != HERE && known(sum.codec, col.len()) { put_summary(&mut o.main, sum) }
    o.len() <= most
}

/// The columns of one skeleton with many of them, made side by side: each group that is searched for links together is one piece of work. Gives them to `place` in order.
fn wide(b: &[u8], n: usize, slots: usize, get: &(impl Fn(usize, usize) -> (u32, u32) + Sync), kit: &mut Kit, nums: &mut Vec<u64>, stage: &mut Vec<u8>, crew: &dyn Crew, most: usize, place: &mut dyn FnMut(&[u8], &Summary) -> bool) -> bool {
    stage.clear();
    // the first column nobody has taken; finished columns in any order, and where each lies: slot, summary, place in `stage`
    let next = Mutex::new(0); let done = Mutex::new((stage, Vec::<(usize, Summary, usize, usize)>::with_capacity(slots), false));
    let work = |kit: &mut Kit, nums: &mut Vec<u64>| loop {
        let Kit { col, dict, find, held } = &mut *kit; let mut mine = vec![];
        let (from, to, cols) = { let mut next = next.lock().unwrap(); let from = *next; if from >= slots { return } let cols = find.sample(b, n, &mut next, slots, get, nums); (from, *next, cols) };
        let links = find.links(&cols, b, n, get, held, nums, dict, col); col.clear();
        for slot in from..to {
            let mut sum = Summary::default(); let at = col.len(); let link = Link { slot, terms: links.iter().find(|l| l.0 as usize == slot).map(|l| &l.1), get, held: &mut *held };
            column::encode(b, n, |r| get(slot, r), if links.is_empty() { None } else { Some(link) }, nums, dict, col, &mut sum); mine.push((slot, sum, at, col.len()));
            if col.len() > most { break }
        }
        let mut d = done.lock().unwrap(); let at = d.0.len();
        if d.2 || at + col.len() > most { d.2 = true; *next.lock().unwrap() = slots; return } // longer than the block: one after another it would have ended the same way
        d.0.extend_from_slice(col); d.1.extend(mine.into_iter().map(|(s, q, a, e)| (s, q, at + a, at + e)));
    };
    let r = crew.share(COLUMNS, &|w: &mut Worker| { let s = w.scratch(); work(&mut s.enc.kit, &mut s.nums) }, &mut || work(kit, nums));
    let (stage, mut list, full) = done.into_inner().unwrap(); if r.is_err() || full { return false }
    list.sort_unstable_by_key(|c| c.0); debug_assert!(list.iter().enumerate().all(|(i, c)| i == c.0) && list.len() == slots);
    list.iter().all(|(_, sum, from, to)| place(&stage[*from..*to], sum))
}

fn encode(x: Input, scratch: &mut Scratch, o: &mut Streams, content: bool, mode: Mode, crew: &dyn Crew) -> bool {
    let (b, s, nums, stage, block) = (x.data, &mut scratch.enc, &mut scratch.nums, &mut scratch.stage, scratch.block);
    o.clear(); o.shared = content; o.step = if content { CONTENT } else { ID }; s.clear(block); s.ids.clear(block);
    let marked = memchr(SLOT, b).is_some(); let (old, none) = (matches!(mode, Mode::Old | Mode::Plain), mode == Mode::Plain); let mut mode = if marked || none { Mode::Old } else { mode }; let (mut scan, mut tail) = (Scan::default(), vec![0u8; 0]);
    let (mut i, mut last, mut breaks) = (0, NONE, x.breaks.iter().map(|&p| p as usize).peekable());
    let mut starts = x.starts.iter().map(|&p| p as usize).peekable();
    while i < b.len() {
        while breaks.next_if(|&p| p <= i).is_some() {}
        let stop = breaks.peek().copied().unwrap_or(b.len()).min(b.len());
        let (end, next) = match memchr(b'\n', &b[i..stop]) { Some(k) => (i + k, i + k + 1), None => { s.no_end.push(s.lines.len() as u32); (stop, stop) } };
        let line = &b[i..end];
        if s.lines.len() == max_lines(block) { return false }
        let val = s.vals.len() as u32; let mut skel = NONE;
        if mode == Mode::Whole { s.lines.push(Line { skel, val, end: end as u32 }); i = next; continue }
        while starts.next_if(|&p| p < i).is_some() {}
        // names of columns stay out of the columns, so that numbers can be stored as numbers
        let header = starts.next_if_eq(&i).is_some() && split::is_header(x.class, line, &b[next..stop.min(starts.peek().map_or(stop, |&p| p.max(next)))]);
        if !header && line.len() < MAX_SPLIT && !(marked && memchr(SLOT, line).is_some()) {
            if s.vals.len() + line.len() + 1 > max_values(block) { return false }
            if mode == Mode::Share && x.class == Class::Text {
                tail.clear(); let mut special = |l: &[u8], at: usize, from: usize, n: usize| { let (a, e, k) = scan.special(l, at, from)?; let slot = u16::try_from(n - val as usize).ok()?; tail.extend_from_slice(&slot.to_le_bytes()); tail.extend_from_slice(&k.to_le_bytes()); Some((a, e)) };
                split::split_special(line, i as u32, &mut s.sk, &mut s.vals, &mut special); s.sk.extend_from_slice(&tail);
            } else { split::split(x.class, line, i as u32, &mut s.sk, &mut s.vals); }
            let Some(k) = s.skeleton(last, tail.len(), block) else { return false };
            s.skels[k as usize].rows += 1; skel = k; last = k;
        }
        s.lines.push(Line { skel, val, end: end as u32 });
        // hopeless: nearly every line has a shape of its own
        if s.lines.len() % 4096 == 0 && s.skels.len() * 2 > s.lines.len() { return false }
        i = next;
    }

    let (min_rows, share) = if x.sample { (2, 4) } else { (MIN_ROWS, 2) };
    // number the skeletons that are frequent enough: 1, 2, ...; 0 = line kept whole
    let kept: Vec<usize> = (0..s.skels.len()).filter(|&i| s.skels[i].rows >= min_rows).collect();
    let covered: usize = kept.iter().map(|&i| s.skels[i].rows as usize).sum();
    if mode != Mode::Whole && (covered * share < s.lines.len() || kept.is_empty()) { return false }
    let mut number = vec![0u32; s.skels.len()];
    for (n, &i) in kept.iter().enumerate() { number[i] = n as u32 + 1 }

    let m = &mut o.main;
    vint(m, s.lines.len() as u64); vint(m, kept.len() as u64);
    let skel_text = |i: usize| { let k = &s.skels[i]; &s.text[k.at as usize..(k.at + k.len - k.tail) as usize] };
    for &i in &kept { let k = &s.skels[i]; vint(m, (k.len - k.tail) as u64); vint(m, s.skels[i].rows as u64); m.extend_from_slice(skel_text(i)) }
    nums.clear(); nums.extend(s.lines.iter().map(|l| if l.skel == NONE { 0 } else { number[l.skel as usize] as u64 }));
    column::planes(m, nums);
    vint(m, s.no_end.len() as u64); let mut p = 0; for &x in &s.no_end { vint(m, (x - p) as u64); p = x }

    // which values go to columns of the block: `cuts` out of whole lines, `shared` whole slots, by skeleton: slot and group
    let (mut cuts, mut groups) = (vec![], Groups::default()); let mut shared: Vec<Vec<(u16, u8)>> = vec![vec![]; kept.len()];
    let special = |i: usize| { let k = &s.skels[i]; s.text[(k.at + k.len - k.tail) as usize..(k.at + k.len) as usize].chunks_exact(TAIL).map(|t| (u16::from_le_bytes([t[0], t[1]]), u32::from_le_bytes([t[2], t[3], t[4], t[5]]))) };
    let values: usize = kept.iter().map(|&i| special(i).count() * s.skels[i].rows as usize).sum(); let slots: usize = if mode == Mode::Old { 0 } else { kept.iter().map(|&i| memchr::memchr_iter(SLOT, skel_text(i)).count()).sum() };
    if values > share::most(block) || slots > many(block) { mode = Mode::Old } // then they are columns like others
    if mode != Mode::Old {
        let (mut start, mut no_end) = (0usize, s.no_end.iter().peekable()); let mut seen = vec![false; kept.len()]; let mut room = share::most(block) - values;
        for (n, l) in s.lines.iter().enumerate() {
            let k = if l.skel == NONE { 0 } else { number[l.skel as usize] as usize };
            if k == 0 {
                let mut before = 0; scan.cuts(&b[start..l.end as usize], &mut |a, e, look| if room > 0 { let again = std::mem::replace(&mut before, look) == look; if let Some(g) = groups.of(b, start + a, look, again, 1, false) { room -= 1; cuts.push(((start + a) as u32, (start + e) as u32, g)) } });
            } else if !std::mem::replace(&mut seen[k - 1], true) {
                let mut before = 0; for (slot, look) in special(l.skel as usize) { let again = std::mem::replace(&mut before, look) == look; match groups.of(b, s.vals[l.val as usize + slot as usize].0 as usize, look, again, s.skels[l.skel as usize].rows, true) { Some(g) => shared[k - 1].push((slot, g)), None => mode = Mode::Old } }
            }
            start = l.end as usize + no_end.next_if(|&&x| x as usize == n).is_none() as usize;
        }
    }
    if mode == Mode::Share {
        // a process id goes to a column of the block only if it changes there less often than in the columns of its lines
        let at: Vec<Option<(u16, u8)>> = shared.iter().map(|v| v.iter().copied().find(|x| groups.process(x.1))).collect(); let mut last = vec![(0, 0); kept.len()]; let mut of = vec![((0, 0), 0u32, 0u32); 256];
        if at.iter().any(|x| x.is_some()) { for l in &s.lines {
            let k = if l.skel == NONE { 0 } else { number[l.skel as usize] as usize }; let Some((slot, g)) = k.checked_sub(1).and_then(|k| at[k]) else { continue };
            let v = s.vals[l.val as usize + slot as usize]; let same = |w: Val| b[v.0 as usize..v.1 as usize] == b[w.0 as usize..w.1 as usize]; let o = &mut of[g as usize];
            o.1 += !same(o.0) as u32; o.2 += !same(last[k - 1]) as u32; o.0 = v; last[k - 1] = v;
        } }
        let no = |g: u8| of[g as usize].1 as u64 * 10 > of[g as usize].2 as u64 * 9; for v in &mut shared { v.retain(|x| { let no = groups.process(x.1) && no(x.1); if no { groups.leave(x.1) } !no }) }
    }
    let Some((to, looks)) = groups.columns(s.lines.len()).filter(|_| mode != Mode::Old).or(Some((vec![], vec![]))) else { unreachable!() };
    if looks.is_empty() && values > 0 { return encode(x, scratch, o, content, Mode::Old, crew) } // then lines are split as if nobody had looked for such values
    if looks.is_empty() { if mode == Mode::Whole { return false } cuts.clear(); shared.iter_mut().for_each(|v| v.clear()) }
    cuts.retain(|c| to[c.2 as usize].is_some()); let mut taken: Vec<Vec<Val>> = looks.iter().map(|l| Vec::with_capacity(l.1 as usize)).collect(); let mut cuts = cuts.into_iter().peekable();
    for v in &mut shared { for x in v { x.1 = to[x.1 as usize].expect("a slot has its column") } }

    // the whole lines, and per skeleton the first value of each of its lines
    let mut fill: Vec<u32> = kept.iter().scan(0, |a, &i| { let r = *a; *a += s.skels[i].rows; Some(r) }).collect();
    s.rows.clear(); s.rows.resize(covered, 0); let whole = &mut s.kit.col; whole.clear();
    let (mut start, mut no_end) = (0usize, s.no_end.iter().peekable());
    for (n, l) in s.lines.iter().enumerate() {
        let k = if l.skel == NONE { 0 } else { number[l.skel as usize] as usize };
        if k == 0 {
            while let Some((a, e, g)) = cuts.next_if(|c| c.0 < l.end) { let g = to[g as usize].expect("others were left out") as usize; whole.extend_from_slice(&b[start..a as usize]); whole.extend_from_slice(&[SLOT, share::letter(g)]); taken[g].push((a, e)); start = e as usize }
            whole.extend_from_slice(&b[start..l.end as usize]); whole.push(b'\n')
        } else { for &(slot, g) in &shared[k - 1] { taken[g as usize].push(s.vals[l.val as usize + slot as usize]) } s.rows[fill[k - 1] as usize] = l.val; fill[k - 1] += 1 }
        start = l.end as usize + no_end.next_if(|&&x| x as usize == n).is_none() as usize;
    }
    vint(m, whole.len() as u64); m.extend_from_slice(whole);

    // columns
    let (mut at, most) = (0, b.len() + b.len() / 8);
    if !looks.is_empty() { o.special = true; o.step += if mode == Mode::Whole { WHOLE - ID } else { SHARED - ID }; vint(&mut o.main, looks.len() as u64) }
    for (v, &(look, _)) in taken.iter().zip(&looks) {
        let Kit { col, dict, .. } = &mut s.kit; col.clear(); let sum = share::encode(b, v, look, &mut s.ids, nums, dict, col); vint(&mut o.main, v.len() as u64); if !place(o, col, &sum, content, most) { return false }
    }
    drop(taken); let mut again = vec![];
    for (&i, shared) in kept.iter().zip(&shared) {
        let rows = &s.rows[at..at + s.skels[i].rows as usize]; at += rows.len();
        let slots = memchr::memchr_iter(SLOT, skel_text(i)).count(); let of = |slot: usize| shared.iter().find(|x| x.0 as usize == slot).map(|x| x.1);
        let get = |slot: usize, r: usize| if !shared.is_empty() && of(slot).is_some() { (0, 0) } else { s.vals[rows[r] as usize + slot] };
        // a finished column goes to its place: as ids, if that is what it holds; the values of a shared slot are there already
        let ids = &mut s.ids; let mut put = |o: &mut Streams, slot: usize, col: &[u8], mut sum: Summary, dict: &mut column::Dict, nums: &mut Vec<u64>| {
            if let Some(g) = of(slot) { vint(&mut o.main, (column::SHARED as u64) << if content { 2 } else { 1 }); vint(&mut o.main, g as u64); return o.len() <= most }
            if none && sum.codec == column::FLOAT { again.clear(); let sum = column::words(b, rows.len(), |r| get(slot, r), nums, dict, &mut again); if sum.codec == column::DICT { column::planes(&mut again, nums) } return place(o, &again, &sum, content, most) }
            if old || !matches!(sum.codec, column::TEXT | column::DICT) { return place(o, col, &sum, content, most) }
            again.clear(); again.extend_from_slice(col); ids.column(b, rows.len(), &|r| get(slot, r), nums, dict, &mut again, &mut sum); place(o, &again, &sum, content, most)
        };
        if crew.many() && !x.sample && slots > link::WINDOW && rows.len() * slots > ALONE_BELOW {
            let (mut slot, mut more) = (0, (column::Dict::default(), vec![]));
            if !wide(b, rows.len(), slots, &get, &mut s.kit, nums, stage, crew, most, &mut |col, sum| { slot += 1; put(o, slot - 1, col, *sum, &mut more.0, &mut more.1) }) { return false }
            continue
        }
        let Kit { col, dict, find, held } = &mut s.kit;
        let (mut links, mut searched) = (vec![], if x.sample { slots } else { 0 }); // each group of columns is searched just before it is written
        for slot in 0..slots {
            if slot == searched { links = find.find(b, rows.len(), &mut searched, slots, &get, held, nums, dict, col) }
            let mut sum = Summary::default();
            col.clear(); let link = Link { slot, terms: links.iter().find(|l| l.0 as usize == slot).map(|l| &l.1), get: &get, held: &mut *held };
            column::encode(b, rows.len(), |r| get(slot, r), if links.is_empty() { None } else { Some(link) }, nums, dict, col, &mut sum);
            if !put(o, slot, col, sum, dict, nums) { return false }
        }
    }
    if s.ids.write(&mut s.kit.dict, &mut o.big) { o.ends.push(o.big.len()) }
    o.len() <= most
}

fn decode(streams: &[&[u8]], raw_len: usize, scratch: &mut Scratch, out: &mut Vec<u8>, content: bool, shared: bool) -> Result<()> {
    let (main, _) = streams.split_first().ok_or_else(|| corrupt("no streams"))?;
    if too_wide(main, scratch.block)? { return if shared { Err(corrupt("too many columns")) } else { decode_wide(streams, raw_len, scratch, out, content) } }
    let nums = &mut scratch.nums; let cap = out.len() + raw_len;
    let h = Head::read_as(main, nums, scratch.block, content, shared)?; let stream = |i: usize| streams.get(i).copied().ok_or_else(|| corrupt("missing stream")); let table = h.table(stream)?;
    // all memory at once: growing step by step takes twice as much, and for one small file that is half of the time
    let mut cols = Vec::with_capacity(h.cols.len()); nums.reserve_exact(h.sk.iter().map(|s| s.rows * s.slots).sum::<usize>() + h.shared.iter().map(|s| s.0).sum::<usize>()); out.reserve(raw_len);
    let (mut terms, mut links) = (None, vec![]);
    let mut shared = Groupings(h.shared.iter().map(|(rows, c)| { let r = Reader::open_with(c.codec, &mut Cur(c.data.bytes(stream)?), *rows, nums, &mut terms, &table)?; if terms.is_some() { return Err(link::no_number()) } Ok((r, 0, *rows)) }).collect::<Result<_>>()?);
    for s in &h.sk { links.clear(); for (slot, c) in h.cols[s.first_col..s.first_col + s.slots].iter().enumerate() {
        let x = c.data.bytes(stream)?;
        cols.push(Reader::open_with(c.codec, &mut Cur(x), s.rows, nums, &mut terms, &table)?); if let Some(t) = terms { links.push((slot, t)) }
    } link::resolve(&cols[s.first_col..], &links, s.rows, nums)? }
    if h.sk.is_empty() { // line ends and all: only the marks have to be found. A line without an end is mostly the last one
        let (mut t, mut line) = (h.whole, 0); if memchr::memchr_iter(b'\n', t).count() != h.lines { return Err(corrupt("whole lines")) }
        let mut put = |mut t: &[u8], out: &mut Vec<u8>| { while let Some(m) = share::mark(t) { let (i, g) = m?; column::put(&t[..i], cap, out)?; shared.next(g, nums, cap, out)?; t = &t[i + 2..] } column::put(t, cap, out) };
        for &n in &h.no_end { let e = if n as usize + 1 == h.lines { t.len().checked_sub(1) } else { memchr::memchr_iter(b'\n', t).nth((n as usize).wrapping_sub(line)) }.ok_or_else(|| corrupt("whole lines"))?; put(&t[..e], out)?; t = &t[e + 1..]; line = n as usize + 1 }
        put(t, out)?; if out.len() != cap { return Err(corrupt("block length")) } return Ok(())
    }
    let (mut no_end, mut whole, mut seen) = (h.no_end.iter().peekable(), h.whole, vec![0usize; h.sk.len()]);
    for i in 0..h.lines {
        let k = nums[i] as usize;
        if k == 0 {
            let e = memchr(b'\n', whole).ok_or_else(|| corrupt("whole lines"))?;
            let mut line = &whole[..e]; if !shared.0.is_empty() { while let Some(m) = share::mark(line) { let (i, g) = m?; column::put(&line[..i], cap, out)?; shared.next(g, nums, cap, out)?; line = &line[i + 2..] } }
            column::put(line, cap, out)?; whole = &whole[e + 1..];
        } else {
            let s = &h.sk[k - 1]; let r = seen[k - 1]; seen[k - 1] += 1;
            column::put(h.parts[s.first_part], cap, out)?;
            for (col, part) in cols[s.first_col..s.first_col + s.slots].iter_mut().zip(&h.parts[s.first_part + 1..]) {
                if let Reader::Shared(g) = col { shared.next(*g, nums, cap, out)? } else { col.next(r, nums, cap, out)? } column::put(part, cap, out)?;
            }
        }
        if no_end.next_if(|&&n| n as usize == i).is_none() { column::put(b"\n", cap, out)? }
    }
    if out.len() != cap { return Err(corrupt("block length")) }
    Ok(())
}

/// The columns of a block, read from the first line on: for each, the next row and how many there are.
struct Groupings<'a>(Vec<(Reader<'a>, usize, usize)>);
impl Groupings<'_> {
    #[inline] fn next(&mut self, g: usize, nums: &[u64], cap: usize, out: &mut Vec<u8>) -> Result<()> {
        let (r, at, rows) = self.0.get_mut(g).ok_or_else(|| corrupt("no such column"))?; if at == rows { return Err(corrupt("a column of the block is too short")) } *at += 1; r.next(*at - 1, nums, cap, out)
    }
}

/// Step 2: does a column in a shared stream have a summary? For numbers of this size a look at the range is not worth its bytes.
fn known(codec: u8, len: usize) -> bool { !column::numeric(codec) && len >= KNOWN }

fn put_summary(o: &mut Vec<u8>, s: &Summary) {
    o.extend_from_slice(&s.chars.to_le_bytes()); vint(o, s.longest as u64);
    if column::numeric(s.codec) { o.push(s.decimals); vint(o, zig(s.min)); vint(o, s.max.wrapping_sub(s.min) as u64) }
}
fn read_summary(c: &mut Cur, codec: u8) -> Result<Summary> {
    let mut s = Summary { codec, chars: u16::from_le_bytes([c.u8()?, c.u8()?]), longest: c.below(MAX_BLOCK)? as u32, ..Default::default() };
    if column::numeric(codec) { s.decimals = c.u8()?; if s.decimals > 18 { return Err(corrupt("bad number format")) } s.min = unzig(c.vint()?); s.max = s.min.wrapping_add(c.vint()? as i64) }
    Ok(s)
}

/// `parts` from `first_part`: the fixed text around the slots.
pub struct Sk<'a> { pub text: &'a [u8], pub rows: usize, pub first_part: usize, pub first_col: usize, pub slots: usize }
/// Where a column's bytes are: in the main stream, a stream of its own (the main one is number 0), or part of a shared one: its number, from, to.
#[derive(Clone, Copy)]
pub enum Data<'a> { Here(&'a [u8]), Stream(usize), Part(usize, usize, usize) }
impl<'a> Data<'a> {
    pub fn bytes(self, stream: impl FnOnce(usize) -> Result<&'a [u8]>) -> Result<&'a [u8]> { match self {
        Data::Here(d) => Ok(d), Data::Stream(i) => stream(i), Data::Part(i, from, to) => stream(i)?.get(from..to).ok_or_else(|| corrupt("column length")),
    } }
}
/// `sum` is there when the column has its own stream, and for larger text in a shared one.
#[derive(Clone, Copy)]
pub struct ColHead<'a> { pub codec: u8, pub data: Data<'a>, pub sum: Option<Summary> }
/// Reads the heads of the columns, which stand one after another: which stream and which part of a shared one comes next.
struct Next { content: bool, streams: usize, at: [usize; 2] }
impl Next {
    fn new(content: bool) -> Next { Next { content, streams: if content { 2 } else { 0 }, at: [0; 2] } }
    fn head<'a>(&mut self, c: &mut Cur<'a>, rows: usize, block: usize) -> Result<ColHead<'a>> {
        let d = c.vint()?; let codec = |d: u64| u8::try_from(d).map_err(|_| corrupt("bad column"));
        if !self.content {
            let codec = codec(d >> 1)?;
            return Ok(if d & 1 == 0 { ColHead { codec, data: Data::Here(column::skip(codec, c, rows)?), sum: None } }
                else { self.streams += 1; ColHead { codec, sum: Some(read_summary(c, codec)?), data: Data::Stream(self.streams) } })
        }
        let codec = codec(d >> 2)?;
        Ok(match d & 3 {
            HERE => ColHead { codec, data: Data::Here(column::skip(codec, c, rows)?), sum: None },
            ALONE => { self.streams += 1; ColHead { codec, sum: Some(read_summary(c, codec)?), data: Data::Stream(self.streams) } }
            k => { let len = c.below(max_encoded(block))?; let a = &mut self.at[k as usize - 1]; *a += len;
                ColHead { codec, data: Data::Part(k as usize, *a - len, *a), sum: if known(codec, len) { Some(read_summary(c, codec)?) } else { None } } }
        })
    }
}
/// Most columns of a block whose heads and readers may all be in memory together: with them, a block takes what `reader_memory` says. More is only possible
/// with few lines for each column, and rare: then the block is read one skeleton after another.
pub fn many(block: usize) -> usize { max_values(block) * 4 / (2 * std::mem::size_of::<&[u8]>() + std::mem::size_of::<ColHead>() + std::mem::size_of::<Option<crate::view::Column>>()) }
/// Does the block have more columns than that? `main`: its first stream.
pub fn too_wide(main: &[u8], block: usize) -> Result<bool> {
    if main.len() <= many(block) { return Ok(false) } // a column takes more than a byte
    let mut c = Cur(main); let lines = c.below(max_lines(block))?; let count = c.below(MAX_SKELETONS)?; let mut slots = 0;
    for _ in 0..count { let len = c.below(MAX_SPLIT * 2)?; c.below(lines)?; slots += memchr::memchr_iter(SLOT, c.take(len)?).count(); }
    Ok(slots > many(block))
}
/// `decode` for such a block: the lines of each skeleton are made together, and then put in order.
fn decode_wide(streams: &[&[u8]], raw_len: usize, scratch: &mut Scratch, out: &mut Vec<u8>, content: bool) -> Result<()> {
    let (nums, block, cap) = (&mut scratch.nums, scratch.block, out.len() + raw_len); let mut c = Cur(streams[0]); nums.clear();
    let lines = c.below(max_lines(block))?; let count = c.below(MAX_SKELETONS)?; let mut sk = Vec::with_capacity(count.min(c.0.len())); let mut values = lines;
    for _ in 0..count {
        let len = c.below(MAX_SPLIT * 2)?; let rows = c.below(lines)?; let text = c.take(len)?;
        values += rows * memchr::memchr_iter(SLOT, text).count(); if values > max_values(block) + max_lines(block) { return Err(corrupt("too many values")) }
        sk.push((text, rows));
    }
    column::read_planes(&mut c, lines, nums)?; let skel: Vec<u32> = nums.iter().map(|&k| k as u32).collect();
    let mut seen = vec![0usize; sk.len() + 1]; for &k in &skel { *seen.get_mut(k as usize).ok_or_else(|| corrupt("bad skeleton number"))? += 1 }
    if sk.iter().zip(&seen[1..]).any(|(s, &n)| s.1 != n) { return Err(corrupt("row counts")) }
    let no_end = no_ends(&mut c, lines)?; let mut no_end = no_end.iter().peekable();
    let n = c.below(c.0.len())?; let mut whole = c.take(n)?;
    // the lines in the order of their skeletons, and where each ends; `at`: which of them is the next of each skeleton
    let mut table: Option<Table> = None;
    let (mut text, mut ends, mut at) = (Vec::with_capacity(raw_len), Vec::with_capacity(lines), Vec::with_capacity(sk.len())); let mut next = Next::new(content); let (mut cols, mut links, mut terms) = (vec![], vec![], None);
    for &(t, rows) in &sk {
        let parts: Vec<&[u8]> = t.split(|&c| c == SLOT).collect(); cols.clear(); links.clear(); nums.clear(); at.push(ends.len());
        for slot in 0..parts.len() - 1 {
            let h = next.head(&mut c, rows, block)?; let x = h.data.bytes(|i| streams.get(i).copied().ok_or_else(|| corrupt("missing stream")))?;
            if h.codec == column::HEX && table.is_none() { table = Some(Table::read(streams[streams.len() - 1])?) }
            cols.push(Reader::open_with(h.codec, &mut Cur(x), rows, nums, &mut terms, table.as_ref().unwrap_or(&Table::default()))?); if let Some(t) = terms.take() { links.push((slot, t)) }
        }
        link::resolve(&cols, &links, rows, nums)?;
        for r in 0..rows {
            column::put(parts[0], raw_len, &mut text)?; for (col, part) in cols.iter_mut().zip(&parts[1..]) { col.next(r, nums, raw_len, &mut text)?; column::put(part, raw_len, &mut text)? } ends.push(text.len() as u32);
        }
    }
    out.reserve(raw_len);
    for (i, &k) in skel.iter().enumerate() {
        if k == 0 { let e = memchr(b'\n', whole).ok_or_else(|| corrupt("whole lines"))?; column::put(&whole[..e], cap, out)?; whole = &whole[e + 1..] }
        else { let a = &mut at[k as usize - 1]; column::put(&text[if *a > 0 { ends[*a - 1] as usize } else { 0 }..ends[*a] as usize], cap, out)?; *a += 1 }
        if no_end.next_if(|&&n| n as usize == i).is_none() { column::put(b"\n", cap, out)? }
    }
    if out.len() != cap { return Err(corrupt("block length")) }
    Ok(())
}
/// The lines without a line end.
fn no_ends(c: &mut Cur, lines: usize) -> Result<Vec<u32>> { let n = c.below(lines)?; let mut p = 0; (0..n).map(|_| { p += c.below(lines)?; Ok(p as u32) }).collect() }
/// The main stream, read but for the values. The skeleton number of each line (0 = kept whole) is put in the caller's `nums`.
pub struct Head<'a> { pub lines: usize, pub sk: Vec<Sk<'a>>, pub parts: Vec<&'a [u8]>, pub no_end: Vec<u32>, pub whole: &'a [u8], pub cols: Vec<ColHead<'a>>,
    /// The columns of the block: rows and head.
    pub shared: Vec<(usize, ColHead<'a>)>, /** The stream after those of the columns: the table of ids, if there is one. */ last: usize }
impl<'a> Head<'a> {
    pub fn read(main: &'a [u8], nums: &mut Vec<u64>, block: usize, content: bool) -> Result<Head<'a>> { Head::read_as(main, nums, block, content, false) }
    /// The table of ids; an empty one if no column needs it.
    pub fn table<'t>(&self, stream: impl FnOnce(usize) -> Result<&'t [u8]>) -> Result<Table<'t>> { if self.cols.iter().chain(self.shared.iter().map(|s| &s.1)).any(|c| c.codec == column::HEX) { Table::read(stream(self.last)?) } else { Ok(Table::default()) } }
    /// `shared`: the block has columns of its own.
    pub fn read_as(main: &'a [u8], nums: &mut Vec<u64>, block: usize, content: bool, shared: bool) -> Result<Head<'a>> {
        let mut c = Cur(main); nums.clear();
        let lines = c.below(max_lines(block))?; nums.reserve(lines); let count = c.below(MAX_SKELETONS)?;
        let mut sk: Vec<Sk> = Vec::with_capacity(count.min(c.0.len()));
        let mut parts: Vec<&[u8]> = vec![]; let mut values = lines;
        for _ in 0..count {
            let len = c.below(MAX_SPLIT * 2)?; let rows = c.below(lines)?; let text = c.take(len)?;
            let first_part = parts.len(); parts.extend(text.split(|&c| c == SLOT));
            let slots = parts.len() - first_part - 1;
            values += rows * slots; if values > max_values(block) + max_lines(block) { return Err(corrupt("too many values")) }
            sk.push(Sk { text, rows, first_part, first_col: first_part - sk.len(), slots });
        }
        column::read_planes(&mut c, lines, nums)?;
        let mut seen = vec![0usize; sk.len() + 1];
        for &k in &nums[..] { *seen.get_mut(k as usize).ok_or_else(|| corrupt("bad skeleton number"))? += 1 }
        if sk.iter().zip(&seen[1..]).any(|(s, &n)| s.rows != n) { return Err(corrupt("row counts")) }
        let no_end = no_ends(&mut c, lines)?;
        let n = c.below(c.0.len())?; let whole = c.take(n)?;
        let mut cols = Vec::with_capacity(parts.len() - sk.len()); let mut next = Next::new(content); let mut groups = vec![];
        if shared { for _ in 0..c.below(share::MOST)? {
            let rows = c.below(max_values(block))?; values += rows; if values > max_values(block) + max_lines(block) { return Err(corrupt("too many values")) }
            let h = next.head(&mut c, rows, block)?; if h.codec == column::SHARED { return Err(corrupt("a column of the block stands in another")) } groups.push((rows, h));
        } }
        for s in &sk { for _ in 0..s.slots {
            cols.push(next.head(&mut c, s.rows, block)?);
        } }
        Ok(Head { lines, sk, parts, no_end, whole, cols, shared: groups, last: next.streams + 1 })
    }
}
