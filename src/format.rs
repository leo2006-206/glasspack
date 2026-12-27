//! The archive file: header | blocks | copy of the index | the last blocks | index | footer.
//! Footer (`Foot`): where the index lies and how long it is, where its copy ends, the version of the format, a checksum of the index and these numbers, end mark.
//!
//! **The copy** stands before the last blocks, so that a run of bad bytes hits it or the index, not both. It ends with the numbers of the footer and a mark of its own, and names the length the
//! whole archive must have: it counts only in a file of exactly that length, so it never shows an older state as the present one. After `add` and `rm` it is only the difference from the index before.
//!
//! `glass add` appends: header | blocks | copy | blocks | index | footer | blocks | copy | more blocks | new index | new footer. The last footer counts. If the file does not end in
//! one, an add was interrupted (or a copy cut short), and the footer before is still good. `glass rm` does the same without blocks (`change.rs`).
//!
//! Everything about files lives in the index, as separate streams (all names, all sizes, ...) because they compress better that way.
//! New bytes of files fill the blocks of their class one after another, so an index entry only says how long each
//! piece is; only a repeat needs the block and offset where its bytes already are.
//!
//! Every block says which of the archive's backends packed it, so an archive can hold blocks of several, and a block can be copied into another archive as it is.
//!
//! Format 3 has no copy, no extras, a shorter footer, and the places of blocks as they are. It is read, and `add` and `rm` leave it at 3.
use crate::{backend::{Backend, Codec}, transform::{Class, BLOCK, CLASSES, MAX_BLOCK}, util::*};
use std::{cell::Cell, fs::File, os::unix::fs::FileExt};
use xxhash_rust::xxh3::Xxh3;

/// The version of the format that is written, and the oldest that is read.
pub const FORMAT: u8 = 4;
const OLDEST: u8 = 3;
pub const HEADER: &[u8; 8] = b"\x89tfs\r\n\x04\n"; // byte 6 is the version
/// Length of the footer; in format 3 it was shorter.
pub const FOOTER: usize = 56;
const FOOTER3: usize = 40;
const END: &[u8; 8] = b"tfs-end\n";
const COPY: &[u8; 8] = b"tfs-copy";
/// So much stands between the copy and the index, if the archive has it.
const APART: u64 = 1 << 20;
/// A small change of an archive of at least `APART` puts zeros between them, up to this.
const FILL: u64 = 8 << 10;
/// An index as large as this, unpacked, is not written as a difference.
const LARGE: usize = 16 << 20;
/// Extras that come together are no larger.
const EXTRA: usize = 1 << 20;
const DIR: u8 = 16;
const LINK: u8 = 17;

// Index streams
const COUNTS: usize = 0; const SHARED: usize = 1; const NAME_LEN: usize = 2; const NAME: usize = 3; const KIND: usize = 4; const MODE: usize = 5;
const SIZE: usize = 6; const MTIME: usize = 7; const NANO: usize = 8; const CRC: usize = 9; const NPIECES: usize = 10; const PIECE: usize = 11;
const NLINES: usize = 12; const TARGET: usize = 13; const BLOCKS: usize = 14; const BACKEND: usize = 15; const EXTRAS: usize = 16; const STREAMS: usize = 17;
fn streams(format: u8) -> usize { if format < 4 { EXTRAS } else { STREAMS } }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { File(Class), Dir, Link }
#[derive(Clone, Copy, Debug)]
pub struct Meta { pub mode: u32, pub mtime: i64, pub nanos: u32 }
#[derive(Clone, Copy, Debug)]
/// `backend`: its number in the list of the archive.
pub struct Block { pub off: u64, pub len: u32, pub raw: u32, pub class: Class, pub backend: u8, pub hash: u64 }
/// A backend as the archive names it, e.g. `zstd:9`, and the size of its blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Named { pub name: String, pub block: usize }
impl Named { pub fn of(b: &Backend) -> Named { Named { name: b.name(), block: b.block } } }
/// Blocks are a whole number of these.
const MIB: usize = 1 << 20;
/// The number of this backend in the list, where it is added if it is new.
pub fn number(list: &mut Vec<Named>, b: &Named) -> Result<u8> {
    let i = list.iter().position(|x| x == b).unwrap_or_else(|| { list.push(b.clone()); list.len() - 1 }); u8::try_from(i).map_err(|_| Error::new("backend", "an archive can hold blocks of 256 backends at most"))
}
/// `len` bytes of a file, found at `off` in a block. `lines`: line ends in it. `row`: number of the block's line it starts in, and
/// `mid`: not at the start of that line. `open`: its last byte is not a line end.
/// The lines of a block end at a line end, or where the last new piece of a file (or the last before a repeat) ends without one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece { pub block: u32, pub off: u32, pub len: u32, pub lines: u32, pub row: u32, pub mid: bool, pub open: bool, pub repeat: bool }

/// Something a later version put into the index. `mark` says what a program does that does not know the number: 0 *help*: leaves it out of what it writes; 1 *keep*: copies it;
/// 2 *read only*: does not change the archive; 3 *needed*: does not read it either. What speaks of blocks, places or numbers of files must never have mark 1.
/// Numbers 1 to 127 are for released versions, from 128 for trials; this version knows none.
#[derive(Clone, Debug, PartialEq)]
pub struct Extra { pub number: u64, pub mark: u8, pub data: Vec<u8> }
impl Extra {
    fn newer(&self) -> Error { newer(&format!("the archive has a part number {} that must be understood", self.number)) }
    fn parse(b: &[u8]) -> Result<Vec<Extra>> {
        let (mut c, mut v) = (Cur(b), Vec::<Extra>::new());
        while !c.0.is_empty() { let (number, mark) = (c.vint()?, c.u8()?); let n = c.below(c.0.len())?; if number <= v.last().map_or(0, |x| x.number) { return Err(corrupt("numbers of extras")) } v.push(Extra { number, mark, data: c.take(n)?.to_vec() }) } Ok(v)
    }
}
/// The archive holds something that only a later version knows. Never called damage, for that makes people throw it away.
pub fn newer(what: &str) -> Error { Error::new("newer", format!("{what}, which this glasspack does not know")).fix("update glasspack") }

/// The numbers at the end of an index, and of its copy. `at`, `len`: where the index is; `total`: its length unpacked; `copy`: where the copy ends, with its foot; `diff`: its length if it is a difference, 0: it is the same bytes as the index.
#[derive(Clone, Copy, Debug)]
struct Foot { format: u8, at: u64, len: u64, total: u64, copy: u64, diff: u32, hash: u64 }
impl Foot {
    /// `b` ends with the mark. Of format 4 and later, or of 3.
    fn new(b: &[u8]) -> Option<Foot> { let b = &b[b.len().checked_sub(FOOTER)?..]; let n = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap()); Some(Foot { at: n(0), len: n(8), total: n(16), copy: n(24), diff: u32::from_le_bytes(b[32..36].try_into().unwrap()), format: b[36], hash: n(40) }).filter(|f| f.format > 4 || f.format == 4 && b[37..40] == [0; 3]) }
    fn old(b: &[u8]) -> Option<Foot> { let b = &b[b.len().checked_sub(FOOTER3)?..]; let n = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap()); Some(Foot { at: n(0), len: n(8), total: n(16), copy: 0, diff: 0, format: OLDEST, hash: n(24) }) }
    fn size(&self) -> usize { if self.format < 4 { FOOTER3 } else { FOOTER } }
    /// The length of the archive that ends with it.
    fn end(&self) -> Option<u64> { self.at.checked_add(self.len)?.checked_add(self.size() as u64) }
    /// Does its index lie right before it, if it ends at `end`? And, for the one of a copy, that copy?
    fn fits(&self, end: u64) -> bool { self.at >= 8 && self.end() == Some(end) && (self.format < 4 || self.copy <= self.at && self.copied().is_some()) }
    fn fits_copy(&self, end: u64) -> bool { self.format >= 4 && self.copy == end && self.copy <= self.at && self.end().is_some() && self.copied().is_some() }
    /// Where the bytes of the copy begin, and how many there are.
    fn copied(&self) -> Option<(u64, u64)> { let n = if self.diff > 0 { self.diff as u64 } else { self.len }; Some((self.copy.checked_sub(FOOTER as u64)?.checked_sub(n).filter(|&a| a >= 8)?, n)) }
    /// What the checksum covers besides the index.
    fn numbers(&self) -> Vec<u8> { let mut b = vec![]; for x in [self.at, self.len, self.total] { b.extend_from_slice(&x.to_le_bytes()) } if self.format >= 4 { b.extend_from_slice(&self.copy.to_le_bytes()); b.extend_from_slice(&self.diff.to_le_bytes()); b.extend_from_slice(&[self.format, 0, 0, 0]) } b }
    fn sealed(mut self, body: &[u8], mark: &[u8; 8]) -> Vec<u8> { let mut b = self.numbers(); let mut h = Xxh3::new(); h.update(body); h.update(&b); self.hash = h.digest(); b.extend_from_slice(&self.hash.to_le_bytes()); b.extend_from_slice(mark); b }
    /// Reads the `len` bytes at `at` that belong to it. The checksum comes before any limit: what a damaged number asks for says nothing. `left`: how many bytes may still be read in the search for a list that is whole.
    fn body(&self, f: &File, at: u64, len: u64, limit: usize, left: &Cell<u64>) -> Result<Vec<u8>> {
        left.set(left.get().checked_sub(len).ok_or_else(|| corrupt(CHECKSUM))?);
        let need = len.saturating_add(self.total.saturating_mul(2)); let mut h = Xxh3::new(); let mut b = vec![]; let mut from = 0; let hold = need <= limit as u64;
        while from < len { let n = (len - from).min(4 << 20) as usize; if !hold { b.clear() } let k = b.len(); b.resize(k + n, 0); patient(f, &mut b[k..], at + from)?; h.update(&b[k..]); from += n as u64 }
        h.update(&self.numbers()); if h.digest() != self.hash { return Err(corrupt(CHECKSUM)) } if !hold { return Err(too_large(need)) } Ok(b)
    }
}
const CHECKSUM: &str = "index checksum"; const BEFORE: &str = "index before the last";
/// Is it bytes that changed? Then another list may be whole. If the checksum is right and the content is not, somebody made it so, and nothing more is tried.
fn changed(e: &Error) -> bool { e.code == "damaged" && [CHECKSUM, BEFORE].iter().any(|w| e.msg.contains(w)) }
/// Reads, with zeros for what the disk cannot give any more: the checksum finds that.
fn patient(f: &File, b: &mut [u8], at: u64) -> Result<()> {
    match f.read_exact_at(b, at) { Err(e) if e.raw_os_error() == Some(libc::EIO) => {} r => return Ok(r?) }
    let (mut from, end) = (at, at + b.len() as u64); while from < end { let to = (from / 4096 * 4096 + 4096).min(end); let x = &mut b[(from - at) as usize..(to - at) as usize]; if let Err(e) = f.read_exact_at(x, from) { if e.raw_os_error() != Some(libc::EIO) { return Err(e.into()) } x.fill(0) } from = to } Ok(())
}

/// Bytes in 64 KiB pages: grows without ever copying what it holds.
#[derive(Default)]
struct Pages(Vec<Vec<u8>>);
const PAGE: usize = 64 << 10;
impl Pages {
    fn push(&mut self, mut b: &[u8]) {
        while !b.is_empty() {
            if self.0.last().map_or(true, |p| p.len() == PAGE) { self.0.push(Vec::with_capacity(PAGE)) }
            let p = self.0.last_mut().unwrap(); let n = b.len().min(PAGE - p.len());
            p.extend_from_slice(&b[..n]); b = &b[n..];
        }
    }
    fn vint(&mut self, mut x: u64) { let (mut b, mut n) = ([0u8; 10], 0); while x >= 128 { b[n] = x as u8 | 128; x >>= 7; n += 1 } b[n] = x as u8; self.push(&b[..=n]) }
}

/// Collects the index while packing. `old`: class and size of the blocks that were there before an add. `lanes`: per class, where the reader expects the next new piece.
#[derive(Default)]
pub struct IndexWriter { s: [Pages; STREAMS], path: Vec<u8>, mtime: i64, entries: u64, pieces: u64, held: Option<Piece>, class: u8, old: Vec<(u8, u32)>, lanes: [(u32, u32); CLASSES], root: Option<u32>, pub extras: Vec<Extra> }
impl IndexWriter {
    /// `root`: permissions of the packed folder itself; None: files were packed, or several folders.
    pub fn new(root: Option<u32>) -> Self { IndexWriter { root: root.map(|m| m & 0o7777), ..Default::default() } }
    /// For blocks that have all been written.
    pub fn over(blocks: &[Block], root: Option<u32>) -> Self { IndexWriter { old: blocks.iter().map(|b| (b.class.id(), b.raw)).collect(), ..Self::new(root) } }
    /// Starts with the entries of an archive that is being added to, but for those that `keep` refuses.
    pub fn from(ix: &Index, keep: &dyn Fn(usize) -> bool) -> Self {
        let mut w = Self::over(&ix.blocks, ix.root); w.extras = ix.kept();
        for (_, e) in ix.entries.iter().enumerate().filter(|x| keep(x.0)) {
            let p = ix.path(e);
            match e.kind { Kind::Dir => w.dir(p, e.meta), Kind::Link => w.link(p, e.meta, ix.target(e)), Kind::File(c) => { for x in ix.pieces(e) { w.piece(c, *x) } w.file(p, c, e.meta, e.size, e.crc) } }
        }
        w
    }
    /// Would the reader find this new piece without being told where it is? Not after a file that was dropped.
    fn follows(&mut self, p: &Piece) -> bool {
        let l = &mut self.lanes[self.class as usize];
        while let Some(&(c, raw)) = self.old.get(l.0 as usize) { if c == self.class && l.1 != raw { return (p.block, p.off) == *l } *l = (l.0 + 1, 0) }
        p.block as usize >= self.old.len() // pieces in blocks of this run always come in order
    }
    fn passed(&mut self, p: &Piece) { self.lanes[self.class as usize] = if (p.block as usize) < self.old.len() { (p.block, p.off + p.len) } else { (self.old.len() as u32, 0) } }
    /// Bytes held in memory.
    pub fn memory(&self) -> usize { self.s.iter().map(|p| p.0.len() * (PAGE + 24)).sum() }

    /// Adds a piece to the file being written; joins it to the piece before when they touch, unless a file ended there in the middle of a line.
    pub fn piece(&mut self, class: Class, p: Piece) {
        self.class = class.id();
        if let Some(q) = &mut self.held {
            if q.repeat == p.repeat && q.block == p.block && q.off + q.len == p.off && q.open == p.mid { q.len += p.len; q.lines += p.lines; q.open = p.open; return }
        }
        self.flush_piece(); self.held = Some(p);
    }
    pub fn held(&self) -> Option<Piece> { self.held }
    fn flush_piece(&mut self) {
        if let Some(p) = self.held.take() {
            self.pieces += 1;
            let told = p.repeat || !self.follows(&p); if !p.repeat { self.passed(&p) }
            self.s[PIECE].vint((p.len as u64) << 2 | (p.open as u64) << 1 | told as u64); self.s[NLINES].vint(p.lines as u64);
            if told { self.s[PIECE].vint(p.block as u64); self.s[PIECE].vint(p.off as u64); self.s[PIECE].vint((p.row as u64) << 2 | (!p.repeat as u64) << 1 | p.mid as u64) }
        }
    }
    fn entry(&mut self, path: &[u8], kind: u8, m: Meta) {
        let shared = path.iter().zip(&self.path).take_while(|(a, b)| a == b).count();
        self.s[SHARED].vint(shared as u64); self.s[NAME_LEN].vint((path.len() - shared) as u64); self.s[NAME].push(&path[shared..]);
        self.path.clear(); self.path.extend_from_slice(path);
        self.s[KIND].push(&[kind]); self.s[MODE].vint(m.mode as u64);
        self.s[MTIME].vint(zig(m.mtime.wrapping_sub(self.mtime))); self.mtime = m.mtime; self.s[NANO].push(&m.nanos.to_le_bytes());
        self.entries += 1;
    }
    /// Ends a file: its pieces have all been added.
    pub fn file(&mut self, path: &[u8], class: Class, m: Meta, size: u64, crc: u32) {
        // most files are one new piece, which needs no description beyond the size: 0, or 1 if it is `open`
        self.class = class.id();
        let held = self.held;
        match held { Some(p) if self.pieces == 0 && !p.repeat && self.follows(&p) => { self.held = None; self.passed(&p); self.s[NPIECES].vint(p.open as u64); self.s[NLINES].vint(p.lines as u64) }
            _ => { self.flush_piece(); self.s[NPIECES].vint(self.pieces + 2) } }
        self.pieces = 0;
        self.entry(path, class.id(), m); self.s[SIZE].vint(size); self.s[CRC].push(&crc.to_le_bytes());
    }
    pub fn dir(&mut self, path: &[u8], m: Meta) { self.entry(path, DIR, m) }
    pub fn link(&mut self, path: &[u8], m: Meta, target: &[u8]) { self.entry(path, LINK, m); self.s[TARGET].vint(target.len() as u64); self.s[TARGET].push(target) }
    /// The streams, one after another, with their lengths before them: what a difference is taken of.
    fn content<'s>(s: impl Iterator<Item = (usize, Vec<&'s [u8]>)>) -> Vec<u8> { let (mut o, mut all) = (vec![], vec![]); for (n, parts) in s { vint(&mut o, n as u64); for p in parts { all.extend_from_slice(p) } } o.append(&mut all); o }
    /// The packed index, and its length unpacked. Blocks from `from` on come to lie `pad` further back, and behind the copy; that is left out here, for its length depends on this.
    fn pack(&mut self, c: &Close, from: u64, pad: u64, codec: &mut dyn Codec) -> Result<(Vec<u8>, u64)> {
        for i in [BACKEND, BLOCKS, COUNTS, EXTRAS] { self.s[i] = Pages::default() } let format = c.format;
        for x in c.backends { debug_assert!(x.block % MIB == 0); self.s[BACKEND].vint((x.block / MIB) as u64); self.s[BACKEND].vint(x.name.len() as u64); self.s[BACKEND].push(x.name.as_bytes()) }
        let mut end = HEADER.len() as u64;
        for k in c.blocks {
            // from format 4 on: how far it is from the end of the one before in the list
            let off = if k.off < from { k.off } else { k.off + pad }; self.s[BLOCKS].vint(if format < 4 { off } else { zig(off.wrapping_sub(end) as i64) }); end = off + k.len as u64;
            self.s[BLOCKS].vint(k.len as u64); self.s[BLOCKS].vint(k.raw as u64);
            self.s[BLOCKS].vint(k.class.id() as u64 + CLASSES as u64 * k.backend as u64); self.s[BLOCKS].push(&k.hash.to_le_bytes());
        }
        for x in [self.entries, c.blocks.len() as u64] { self.s[COUNTS].vint(x) }
        if let Some(m) = self.root { self.s[COUNTS].vint(m as u64) }
        for x in &self.extras { self.s[EXTRAS].vint(x.number); self.s[EXTRAS].push(&[x.mark]); self.s[EXTRAS].vint(x.data.len() as u64); self.s[EXTRAS].push(&x.data) }
        // stream after stream: { packed length, raw length, bytes } per part of up to 4 MiB, then a zero
        let (mut all, mut raw, mut out, mut total) = (vec![], vec![], vec![], 0u64);
        for s in &self.s[..streams(format)] {
            for part in s.0.chunks(BLOCK / PAGE) {
                raw.clear(); for p in part { raw.extend_from_slice(p) }
                out.clear(); codec.compress(&raw, &mut out)?; if out.len() >= raw.len() { out.clear(); out.extend_from_slice(&raw) }
                vint(&mut all, out.len() as u64); vint(&mut all, raw.len() as u64); all.extend_from_slice(&out); total += raw.len() as u64;
            }
            all.push(0);
        }
        Ok((all, total))
    }
    /// Writes all that comes behind the blocks but the footer, and returns where that goes, and the footer: it must be written last. The last blocks move, to make room for the copy before them.
    pub fn close(mut self, f: &File, c: Close) -> Result<(u64, Vec<u8>)> {
        let format = c.format; let mut codec = c.by.for_index().codec()?; let first = c.old.map_or(0, |o| o.blocks.len());
        let odd = || Error::new("name", "the names and times of these files look like the end of an archive; nothing was changed").fix("leave out the file with the odd name");
        if format < 4 {
            let (ix, total) = self.pack(&c, u64::MAX, 0, &mut *codec)?; if apart(&tail(f, c.at)?, c.at, &ix) > 0 { return Err(odd()) } f.write_all_at(&ix, c.at)?;
            return Ok((c.at + ix.len() as u64, Foot { format, at: c.at, len: ix.len() as u64, total, copy: 0, diff: 0, hash: 0 }.sealed(&ix, END)))
        }
        let mut from = c.at; let mut new: Vec<u64> = c.blocks[first..].iter().map(|b| b.off).collect(); new.sort_unstable(); while c.at - from < APART { match new.pop() { Some(b) => from = b, None => break } }
        let mut moved = vec![0; (c.at - from) as usize]; f.read_exact_at(&mut moved, from)?; let before = tail(f, from)?;
        // zeros before the copy, until nothing in what is written now looks like an end made for its place
        for pad in 0..64u64 {
            let (ix, total) = self.pack(&c, from, pad, &mut *codec)?; let mut diff = None;
            if let Some(o) = c.old.filter(|o| !o.alone && o.foot.total.max(total) <= LARGE as u64) {
                let new = Self::content(self.s.iter().map(|s| (s.0.iter().map(|p| p.len()).sum(), s.0.iter().map(|p| &p[..]).collect()))); let mut d = vec![]; vint(&mut d, o.end); d.extend_from_slice(&o.foot.hash.to_le_bytes()); vint(&mut d, new.len() as u64);
                Backend::parse("zstd:3")?.codec()?.compress_stream(&Index::before(f, &o.foot, usize::MAX, &Cell::new(u64::MAX))?, &new, false, &mut d)?; diff = Some(d).filter(|d| d.len() < ix.len())
            }
            let body = diff.as_ref().unwrap_or(&ix); let fill = if c.old.is_some_and(|o| o.end >= APART) { FILL.saturating_sub(moved.len() as u64) } else { 0 };
            let copy = from + pad + body.len() as u64 + FOOTER as u64; let at = copy + moved.len() as u64 + fill; let foot = Foot { format, at, len: ix.len() as u64, total, copy, diff: diff.as_ref().map_or(0, |d| d.len() as u32), hash: 0 };
            let mut o = Vec::with_capacity((at - from) as usize + ix.len()); o.resize(pad as usize, 0); o.extend_from_slice(body); o.extend_from_slice(&foot.sealed(body, COPY)); o.extend_from_slice(&moved); o.resize((at - from) as usize, 0); o.extend_from_slice(&ix);
            if claims(&before, from, &o).any(|(end, says)| end == says && end != copy) { continue } f.write_all_at(&o, from)?; return Ok((at + ix.len() as u64, foot.sealed(&ix, END)))
        }
        Err(odd())
    }
}
/// What stands before the end of an archive. `format`: 3 only for one that is in it already; `at`: where the blocks end; `by`: how to pack the index; `old`: the archive that this is added to, whose blocks come first.
pub struct Close<'a> { pub format: u8, pub blocks: &'a [Block], pub backends: &'a [Named], pub by: &'a Backend, pub at: u64, pub old: Option<&'a Index> }
/// Longest name with its folders; the system allows 4096 bytes.
const MAX_NAME: usize = 1 << 20;
/// What most commands need besides the index, with the usual blocks: the backends are not known here yet.
pub const BESIDE: usize = 210 << 20;
fn too_large(need: u64) -> Error { crate::plan::too_small(need.saturating_add(BESIDE as u64), &format!("the index needs about {} of memory", crate::plan::show(need))) }
/// Does this file begin or end like an archive, whole or not?
pub fn like_archive(f: &File) -> std::io::Result<bool> {
    let size = f.metadata()?.len(); let mut head = [0u8; 6]; if size < 6 { return Ok(false) } f.read_exact_at(&mut head, 0)?; if head == HEADER[..6] { return Ok(true) }
    let n = size.min(FOOTER as u64); let mut foot = vec![0; n as usize]; f.read_exact_at(&mut foot, size - n)?; Ok(foot.ends_with(END) && [Foot::new(&foot), Foot::old(&foot)].iter().flatten().any(|x| x.fits(size)))
}
/// Every mark in `b`, which lies at `at` behind `before`: where it ends, and where it would have to end to count.
fn claims<'b>(before: &[u8], at: u64, b: &'b [u8]) -> impl Iterator<Item = (u64, u64)> + 'b {
    let start = at - before.len() as u64; let mut edge = before.to_vec(); edge.extend_from_slice(&b[..b.len().min(FOOTER - 1)]); let k = before.len(); // a mark near the start of `b` has numbers before it
    let says = |x: &[u8]| -> Vec<u64> { if x.ends_with(COPY) { Foot::new(x).map(|f| f.copy).into_iter().collect() } else { [Foot::new(x), Foot::old(x)].into_iter().flatten().filter(|f| f.at >= 8).filter_map(|f| f.end()).collect() } };
    let near: Vec<(u64, u64)> = marks(&edge).filter(|&i| i > k).flat_map(|i| says(&edge[..i]).into_iter().map(move |s| (start + i as u64, s))).collect();
    near.into_iter().chain(marks(b).filter(|&i| i >= FOOTER).flat_map(move |i| says(&b[..i]).into_iter().map(move |s| (at + i as u64, s))))
}
/// Where marks end in `b`, from the front.
fn marks(b: &[u8]) -> impl DoubleEndedIterator<Item = usize> + '_ { memchr::memmem::find_iter(b, b"tfs-").map(|i| i + 8).filter(|&i| i <= b.len() && matches!(b[i - 8..i].try_into(), Ok(END | COPY))).collect::<Vec<_>>().into_iter() }
/// How many zeros must stand before `b`, which would lie at `at`, so that nothing in it is taken for the end of an archive if the write is interrupted: the content of a file, stored as it is, may hold
/// a footer that fits its place. `before`: what lies there already, less than a footer.
pub fn apart(before: &[u8], at: u64, b: &[u8]) -> u64 {
    let mut bad: Vec<u64> = claims(&[], at, b).filter_map(|(end, says)| says.checked_sub(end)).collect(); bad.sort_unstable();
    (0..).find(|&pad| {
        let mut j = if pad < FOOTER as u64 { before.to_vec() } else { vec![] }; j.resize(j.len() + pad.min(FOOTER as u64) as usize, 0);
        bad.binary_search(&pad).is_err() && !claims(&j, at + pad, &b[..b.len().min(FOOTER - 1)]).any(|(end, says)| end == says)
    }).unwrap()
}
/// The last bytes before `at`, too few for a footer.
pub fn tail(f: &File, at: u64) -> Result<Vec<u8>> { until(f, at, FOOTER - 1) }
fn until(f: &File, end: u64, most: usize) -> Result<Vec<u8>> { let n = end.min(most as u64); let mut b = vec![0; n as usize]; patient(f, &mut b, end - n)?; Ok(b) }

#[derive(Clone, Debug)]
pub struct Entry { pub path: (usize, u32), pub kind: Kind, pub meta: Meta, pub size: u64, pub crc: u32, pub pieces: (usize, u32), pub target: (usize, u32) }

/// The index in memory.
/// `backends`: at least one; `block`: size of the largest blocks; `at`: where the index begins in the file, and `end`: the length of the archive up to its last footer. `root`: permissions of the packed folder, if known.
/// `harm`: what of it is damaged, though all of it could be read; `older`: a later state is damaged, and this one is what is left of the archive; `alone`: it comes from its copy, the index itself is not whole; `later`: where the copy of a later index ends that is not complete; `own`: bytes of the copy and what stands with it.
pub struct Index { foot: Foot, pub harm: Option<&'static str>, pub older: bool, alone: bool, pub later: Option<u64>, pub own: u64, pub extras: Vec<Extra>, pub backends: Vec<Named>, pub block: usize, pub at: u64, pub end: u64, pub root: Option<u32>, pub entries: Vec<Entry>, pub pieces: Vec<Piece>, pub blocks: Vec<Block>, names: Vec<u8> }
impl Index {
    /// The backend that packed most of the content: its number. `add` goes on with it.
    pub fn main(&self) -> u8 { let mut n = vec![0u64; self.backends.len()]; for b in &self.blocks { n[b.backend as usize] += b.raw as u64 } (0..n.len()).rev().max_by_key(|&i| n[i]).unwrap_or(0) as u8 }
    pub fn path(&self, e: &Entry) -> &[u8] { &self.names[e.path.0..][..e.path.1 as usize] }
    pub fn target(&self, e: &Entry) -> &[u8] { &self.names[e.target.0..][..e.target.1 as usize] }
    pub fn pieces(&self, e: &Entry) -> &[Piece] { &self.pieces[e.pieces.0..][..e.pieces.1 as usize] }
    /// Line ends.
    pub fn lines(&self, e: &Entry) -> u64 { self.pieces(e).iter().map(|p| p.lines as u64).sum() }
    /// Lines; a last one without a line end counts too.
    pub fn all_lines(&self, e: &Entry) -> u64 { self.lines(e) + self.pieces(e).iter().rev().find(|p| p.len > 0).is_some_and(|p| p.open) as u64 }
    pub fn memory(&self) -> usize {
        self.names.capacity() + self.entries.capacity() * std::mem::size_of::<Entry>() + self.pieces.capacity() * std::mem::size_of::<Piece>() + self.blocks.capacity() * std::mem::size_of::<Block>()
    }

    /// Reads the index of a file of `size` bytes: the last one, or its copy, or if neither is there or whole, the last state before of which one of the two is. All that is tried reads no more than twice the file.
    pub fn read(f: &File, size: u64, limit: usize) -> Result<Index> {
        let not = || Error::new("not-glass", "this is not a complete glasspack archive").fix("check the file name; an interrupted copy or download also looks like this"); if size < (8 + FOOTER3) as u64 { return Err(not()) }
        let mut head = [0u8; 8]; patient(f, &mut head, 0)?; let version = (head[..6] == HEADER[..6] && head[7] == HEADER[7]).then_some(head[6]); let b = until(f, size, FOOTER)?;
        // the footer itself says which format it is; the header need not be right
        let left = Cell::new(size.saturating_mul(2)); let mut first = None; let feet = [Foot::new(&b), Foot::old(&b)]; for foot in feet.iter().flatten().filter(|x| x.fits(size)) { match Self::at(f, foot, limit, &left) {
            Ok(mut ix) => { if version != Some(foot.format) { ix.harm = Some("the first bytes of the archive are damaged; reading does not need them") } else if !b.ends_with(END) { ix.harm = Some("the last bytes of the archive are damaged; reading does not need them") } return Ok(ix) }
            Err(e) if changed(&e) => first = Some(e), Err(e) => return Err(e) } }
        let marked = b.ends_with(END); if version.is_none() && !marked { return Err(not()) }
        match version { Some(v) if v > FORMAT => return Err(newer(&format!("the archive has format {v} (if byte 7 of the file is not damaged)"))), Some(v) if v < OLDEST => return Err(Error::new("format", format!("the archive has format {v}, and this glasspack reads formats {OLDEST} and {FORMAT}")).fix("use the version of glasspack that wrote it")), _ => {} }
        // Look for marks from the back. One inside packed data does not fit its position. A copy is the present state only if it names just the length of this file. If it names a longer one, its end is missing; if a
        // shorter one, it is an older state, as an end before the end of the file is: then the archive is not complete, and nothing changes it unless --drop-unfinished gives up what comes after.
        const PART: u64 = 4 << 20; let (mut to, mut b, mut later) = (size, vec![], None);
        while to > (8 + FOOTER3) as u64 {
            let from = to.saturating_sub(PART); b.resize((to - from) as usize, 0); patient(f, &mut b, from)?;
            for i in marks(&b).rev() {
                let e = from + i as u64; let x = if i >= FOOTER { b[i - FOOTER..i].to_vec() } else { until(f, e, FOOTER)? };
                if x.ends_with(COPY) {
                    let Some(foot) = Foot::new(&x).filter(|x| x.fits_copy(e)) else { continue }; let now = foot.end() == Some(size); if foot.end() > Some(size) { later.get_or_insert(e); continue }
                    match Self::from_copy(f, &foot, limit, &left) { Ok(mut ix) => { (ix.alone, ix.older, ix.later) = (true, !now, later); if now { ix.harm = Some("the list of files at the end of the archive is damaged, so its second copy was used") } return Ok(ix) } Err(e) if changed(&e) => { first.get_or_insert(e); } Err(e) => return Err(e) }
                } else if e < size { for foot in [Foot::new(&x), Foot::old(&x)].into_iter().flatten().filter(|x| x.fits(e)) { match Self::at(f, &foot, limit, &left) { Ok(mut ix) => { (ix.older, ix.later) = (first.is_some(), later); return Ok(ix) } Err(e) if changed(&e) => { first.get_or_insert(e); } Err(e) => return Err(e) } } }
            }
            if from == 0 { break } to = from + 7; // a mark may lie across the border
        }
        Err(first.unwrap_or_else(|| if marked { corrupt("footer") } else { not() }))
    }
    /// The index that this footer speaks of.
    fn at(f: &File, foot: &Foot, limit: usize, left: &Cell<u64>) -> Result<Index> { let b = foot.body(f, foot.at, foot.len, limit, left)?; Self::known(foot)?; let s = Self::unpack(&b, foot)?; drop(b); Self::parse(&s, *foot, limit) }
    fn known(foot: &Foot) -> Result<()> { if foot.format > FORMAT { Err(newer(&format!("the archive has format {}", foot.format))) } else { Ok(()) } }
    /// The same from its copy.
    fn from_copy(f: &File, foot: &Foot, limit: usize, left: &Cell<u64>) -> Result<Index> { let s = Self::copy(f, foot, limit, left)?; Self::parse(&s, *foot, limit) }
    fn copy(f: &File, foot: &Foot, limit: usize, left: &Cell<u64>) -> Result<Vec<Vec<u8>>> {
        let (at, len) = foot.copied().ok_or_else(|| corrupt("copy of the index"))?; let b = foot.body(f, at, len, limit, left)?; Self::known(foot)?; if foot.diff == 0 { return Self::unpack(&b, foot) }
        let mut c = Cur(&b); let (end, hash, n) = (c.vint()?, c.u64()?, c.below(foot.total as usize + STREAMS * 10)?); if end > at || n > LARGE * 2 { return Err(corrupt("copy of the index")) }
        let mut x = [0; FOOTER]; patient(f, &mut x, end.checked_sub(FOOTER as u64).ok_or_else(|| corrupt("copy of the index"))?)?; let old = Foot::new(&x).filter(|o| o.fits(end) && o.hash == hash && o.total <= LARGE as u64).ok_or_else(|| corrupt(BEFORE))?;
        let mut all = vec![]; Backend::parse("zstd")?.codec()?.decompress_stream(&Self::before(f, &old, limit, left)?, c.0, n, &mut all)?;
        let mut c = Cur(&all); let n = (0..streams(foot.format)).map(|_| c.below(all.len())).collect::<Result<Vec<_>>>()?; let s = n.into_iter().map(|n| Ok(c.take(n)?.to_vec())).collect::<Result<Vec<_>>>()?; if !c.0.is_empty() { return Err(corrupt("copy of the index")) } Ok(s)
    }
    /// The content of an index, as `IndexWriter::content` puts it.
    fn before(f: &File, foot: &Foot, limit: usize, left: &Cell<u64>) -> Result<Vec<u8>> { let s = Self::unpack(&foot.body(f, foot.at, foot.len, limit, left)?, foot)?; Ok(IndexWriter::content(s.iter().map(|x| (x.len(), vec![&x[..]])))) }
    /// Is the copy what it should be? For `verify`, and for an archive just written.
    pub fn check_copy(&self, f: &File, limit: usize) -> Result<()> {
        if self.foot.format < 4 || self.harm.is_some() { return Ok(()) } let bad = || Error::new("damaged", "the second copy of the list of files in the archive is damaged; the list and every file are good").fix("glass compact ARCHIVE writes both lists anew"); let of = |e: Error| if e.code == "damaged" { bad() } else { e };
        let mut x = [0; FOOTER]; patient(f, &mut x, self.foot.copy - FOOTER as u64)?; let foot = Foot::new(&x).filter(|c| x.ends_with(COPY) && c.numbers() == self.foot.numbers()).ok_or_else(bad)?; let all = Cell::new(u64::MAX); let s = Self::copy(f, &foot, limit, &all).map_err(of)?;
        if self.foot.diff > 0 && s != Self::unpack(&self.foot.body(f, self.foot.at, self.foot.len, limit, &all)?, &self.foot)? { return Err(bad()) } Ok(())
    }
    /// The list of files that the end which is missing had, if its copy is there: what is given up with it.
    pub fn lost_end(&self, f: &File, limit: usize) -> Option<Index> { let e = self.later?; let mut x = [0; FOOTER]; patient(f, &mut x, e - FOOTER as u64).ok()?; Self::from_copy(f, &Foot::new(&x).filter(|c| c.fits_copy(e))?, limit, &Cell::new(u64::MAX)).ok() }
    /// The version of the format it is in.
    pub fn format(&self) -> u8 { self.foot.format }
    /// May this glasspack change the archive? Not if it holds something that would become wrong.
    pub fn changeable(&self) -> Result<()> { self.extras.iter().find(|x| x.mark > 1).map_or(Ok(()), |x| Err(newer(&format!("the archive can be read, but not changed: it has a part number {}", x.number)))) }
    pub fn kept(&self) -> Vec<Extra> { self.extras.iter().filter(|x| x.mark == 1).cloned().collect() }
    /// What to say of the parts that this glasspack does not know.
    pub fn unknown(&self) -> Option<String> { let k = self.extras.len(); let mut n: Vec<String> = self.extras.iter().take(3).map(|x| x.number.to_string()).collect(); if k > 3 { n.push("...".into()) } (k > 0).then(|| format!("it holds {k} {} that this glasspack does not know (number {}); a newer glasspack does", if k == 1 { "part" } else { "parts" }, n.join(", "))) }

    /// Takes a packed index apart into its streams. A part that must be known is looked at before anything is made of them.
    fn unpack(b: &[u8], foot: &Foot) -> Result<Vec<Vec<u8>>> {
        let mut codec = Backend::parse("zstd")?.codec()?; let (mut c, mut s, mut sum) = (Cur(b), vec![], 0);
        for i in 0..streams(foot.format) {
            let mut v = vec![];
            loop {
                let p = c.below(c.0.len())?; if p == 0 { break }
                let r = c.below(BLOCK)?; let x = c.take(p)?; sum += r as u64; if sum > foot.total || i == EXTRAS && v.len() + r > EXTRA { return Err(corrupt("index size")) }
                if p == r { v.extend_from_slice(x) } else { codec.decompress(x, r, &mut v)? }
            }
            s.push(v);
        }
        if !c.0.is_empty() || sum != foot.total { return Err(corrupt("bytes left over in the index")) } Ok(s)
    }

    fn parse(s: &[Vec<u8>], foot: Foot, limit: usize) -> Result<Index> {
        let extras = s.get(EXTRAS).map_or(Ok(vec![]), |x| Extra::parse(x))?; if let Some(x) = extras.iter().find(|x| x.mark > 2) { return Err(x.newer()) } let blocks_end = foot.at;
        let mut c: Vec<Cur> = s.iter().map(|v| Cur(v)).collect();
        // each entry and block takes at least one byte in its streams, which bounds the counts
        let n = c[COUNTS].below(s[KIND].len())?; let nb = c[COUNTS].below(s[BLOCKS].len())?;
        let root = if c[COUNTS].0.is_empty() { None } else { Some(c[COUNTS].below(0o7777)? as u32) };
        let mut backends = vec![]; let b = &mut c[BACKEND];
        while !b.0.is_empty() {
            let block = b.vint()?; if block > (MAX_BLOCK / MIB) as u64 { return Err(newer(&format!("the archive has blocks of {block} MB"))) } let block = block as usize * MIB; if block < BLOCK { return Err(corrupt("block size")) } let n = b.below(b.0.len())?;
            backends.push(Named { block, name: String::from_utf8(b.take(n)?.to_vec()).map_err(|_| corrupt("backend"))? }); if backends.len() > 256 { return Err(corrupt("number of backends")) }
        }
        let block = backends.iter().map(|b| b.block).max().ok_or_else(|| corrupt("backend"))?;
        // Names are stored as what differs from the one before, but held in full: add up what everything will take before taking it.
        let (mut names, mut np, mut len) = (s[TARGET].len(), n, 0); let (mut shared, mut own, mut c2) = (c[SHARED], c[NAME_LEN], c[NPIECES]);
        for _ in 0..n { len = shared.below(len)? + own.below(MAX_NAME)?; if len > MAX_NAME { return Err(corrupt("name length")) } names = names.saturating_add(len) }
        while !c2.0.is_empty() { np = np.saturating_add((c2.vint()? as usize).saturating_sub(3)) } if np > n + s[PIECE].len() { return Err(corrupt("number of pieces")) }
        let need = names.saturating_add(s.iter().map(|x| x.capacity()).sum::<usize>() + n * std::mem::size_of::<Entry>() + np * std::mem::size_of::<Piece>() + nb * std::mem::size_of::<Block>());
        if need > limit { return Err(too_large(need as u64)) }
        let mut blocks = Vec::with_capacity(nb); let (mut before, mut last) = (HEADER.len() as u64, 0); let copy = foot.copied().filter(|_| foot.format > 3).unwrap_or((u64::MAX, 0)); // `before`: where the one before ended
        for _ in 0..nb {
            let c = &mut c[BLOCKS];
            let n = c.vint()?; let mut off = if foot.format < 4 { n } else { before.wrapping_add(unzig(n) as u64) }; let (len, raw) = (c.vint()?, c.vint()?); let kind = c.below(CLASSES * backends.len() - 1)?; let (class, backend) = (Class::from_id((kind % CLASSES) as u8)?, (kind / CLASSES) as u8);
            let most = backends[backend as usize].block as u64; if raw > most || len > most * 2 { return Err(corrupt("block size")) }
            before = off.wrapping_add(len); if off >= copy.0 { off = off.saturating_add(copy.1 + FOOTER as u64) } // it lies behind the copy, and is counted without it
            let k = Block { off, len: len as u32, raw: raw as u32, class, backend, hash: c.u64()? };
            if k.off < 8 || k.off.checked_add(k.len as u64).map_or(true, |e| e > blocks_end) { return Err(corrupt("block position")) }
            last = last.max(k.off + k.len as u64); blocks.push(k);
        }
        let own = if foot.format > 3 { copy.1 + FOOTER as u64 + foot.at - foot.copy.max(last) } else { 0 };
        // where the next new piece of each class goes
        let mut lanes = [(0usize, 0u32, 0u32); CLASSES];
        let mut next = |class: Class, len: u32, lines: u32, open: bool, jump: Option<(u32, u32, u32)>| -> Result<Piece> {
            let (b, off, row) = &mut lanes[class.id() as usize];
            if let Some(j) = jump { if blocks.get(j.0 as usize).map_or(true, |k| k.class != class || j.1 == k.raw) { return Err(corrupt("piece in a wrong block")) } (*b, *off, *row) = (j.0 as usize, j.1, j.2) }
            loop {
                let k = blocks.get(*b).ok_or_else(|| corrupt("piece outside the blocks"))?;
                if k.class != class || *off == k.raw { *b += 1; *off = 0; *row = 0; continue }
                if *off > k.raw || len > k.raw - *off { return Err(corrupt("piece crosses a block")) }
                let p = Piece { block: *b as u32, off: *off, len, lines, row: *row, mid: false, open, repeat: false };
                // an open piece ends its line: new bytes that go on with it would have been joined to it, or are in the next block
                *off += len; *row += lines + open as u32; return Ok(p)
            }
        };
        let mut names: Vec<u8> = Vec::with_capacity(names);
        let (mut entries, mut pieces) = (Vec::with_capacity(n), Vec::with_capacity(np));
        let (mut prev, mut mtime) = ((0usize, 0u32), 0i64);
        for _ in 0..n {
            let shared = c[SHARED].below(prev.1 as usize)?; let l = c[NAME_LEN].below(MAX_NAME)?; let tail = c[NAME].take(l)?;
            let at = names.len(); names.extend_from_within(prev.0..prev.0 + shared); names.extend_from_slice(tail);
            prev = (at, (shared + l) as u32);
            let kind = match c[KIND].u8()? { DIR => Kind::Dir, LINK => Kind::Link, k => Kind::File(Class::from_id(k)?) };
            mtime = mtime.wrapping_add(unzig(c[MTIME].vint()?));
            let meta = Meta { mode: c[MODE].below(u32::MAX as usize)? as u32, mtime, nanos: c[NANO].u32()? };
            let mut e = Entry { path: prev, kind, meta, size: 0, crc: 0, pieces: (pieces.len(), 0), target: (0, 0) };
            match kind {
                Kind::Dir => {}
                Kind::Link => { let l = c[TARGET].below(1 << 20)?; let t = c[TARGET].take(l)?; e.target = (names.len(), l as u32); names.extend_from_slice(t) }
                Kind::File(class) => {
                    e.size = c[SIZE].vint()?; e.crc = c[CRC].u32()?;
                    let n = c[NPIECES].vint()?;
                    if n < 2 {
                        let len = u32::try_from(e.size).map_err(|_| corrupt("piece size"))?;
                        pieces.push(next(class, len, c[NLINES].below(len as usize)? as u32, n == 1, None)?);
                    }
                    let mut sum = if n < 2 { e.size } else { 0 };
                    for _ in 2..n {
                        let x = c[PIECE].below(block * 4 + 3)?; let (len, open) = ((x >> 2) as u32, x & 2 != 0); let lines = c[NLINES].below(len as usize)? as u32;
                        let p = if x & 1 == 0 { next(class, len, lines, open, None)? } else {
                            let (at, off, row) = (c[PIECE].below(u32::MAX as usize)? as u32, c[PIECE].below(block)? as u32, c[PIECE].below(block * 4 + 3)?);
                            if blocks.get(at as usize).map_or(true, |k| off as u64 + len as u64 > k.raw as u64) { return Err(corrupt("piece outside its block")) }
                            if row & 2 != 0 { next(class, len, lines, open, Some((at, off, (row >> 2) as u32)))? }
                            else { Piece { block: at, off, len, lines, row: (row >> 2) as u32, mid: row & 1 == 1, open, repeat: true } }
                        };
                        pieces.push(p); sum += len as u64;
                    }
                    if sum != e.size { return Err(corrupt("file size")) }
                    e.pieces.1 = (pieces.len() - e.pieces.0) as u32;
                }
            }
            entries.push(e);
        }
        if c[..EXTRAS].iter().any(|c| !c.0.is_empty()) { return Err(corrupt("bytes left over in the index")) } // whoever puts more in must say so, with another format or an extra
        Ok(Index { foot, harm: None, older: false, alone: false, later: None, own, extras, backends, block, at: blocks_end, end: foot.end().unwrap(), root, entries, pieces, blocks, names })
    }
}
