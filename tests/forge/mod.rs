//! Writes archives that this glasspack would not: the index is taken apart, changed, and written again with its copy and right checksums. For tests of what a later version may write, and of what nobody should.
#![allow(dead_code)]
use xxhash_rust::xxh3::{xxh3_64, Xxh3};
fn get(b: &[u8], i: &mut usize) -> u64 { let (mut x, mut s) = (0u64, 0); loop { let c = b[*i]; *i += 1; x |= ((c & 127) as u64) << s; if c < 128 { return x } s += 7 } }
fn vint(o: &mut Vec<u8>, mut x: u64) { while x >= 128 { o.push(x as u8 | 128); x >>= 7 } o.push(x as u8) }
fn zig(x: i64) -> u64 { ((x << 1) ^ (x >> 63)) as u64 }
fn unzig(x: u64) -> i64 { (x >> 1) as i64 ^ -((x & 1) as i64) }
fn n(b: &[u8]) -> usize { u64::from_le_bytes(b[..8].try_into().unwrap()) as usize }

/// `off`: as if there were no copy.
pub struct Block { pub off: usize, pub len: usize, raw: u64, kind: u64, hash: u64 }
/// An archive taken apart. `body`: what is between header and index, without the copy, which stood at `copy`.
pub struct Parts { pub format: u8, pub body: Vec<u8>, pub copy: usize, pub streams: Vec<Vec<u8>> }
pub const COUNTS: usize = 0; pub const SHARED: usize = 1; pub const NAME_LEN: usize = 2; pub const NAME: usize = 3; pub const TARGET: usize = 13; pub const KIND: usize = 4; pub const BLOCKS: usize = 14; pub const BACKEND: usize = 15; pub const EXTRAS: usize = 16;

impl Parts {
    pub fn of(f: &[u8]) -> Parts {
        let format = if f[f.len() - 20] == 4 && &f[f.len() - 19..f.len() - 16] == [0; 3] { 4 } else { 3 }; let foot = &f[f.len() - if format == 4 { 56 } else { 40 }..]; let (at, len) = (n(foot), n(&foot[8..])); let ix = &f[at..at + len];
        let (mut streams, mut i) = (vec![], 0);
        while i < ix.len() { let mut v = vec![]; loop { let p = get(ix, &mut i) as usize; if p == 0 { break } let raw = get(ix, &mut i) as usize; if p == raw { v.extend_from_slice(&ix[i..i + p]) } else { v.extend(zstd::bulk::decompress(&ix[i..i + p], raw).unwrap()) } i += p } streams.push(v) }
        let (from, to) = if format == 4 { let end = n(&foot[24..]); let d = u32::from_le_bytes(foot[32..36].try_into().unwrap()) as usize; (end - 56 - if d > 0 { d } else { len }, end) } else { (at, at) };
        Parts { format, body: [&f[8..from], &f[to..at]].concat(), copy: from - 8, streams }
    }
    pub fn blocks(&self) -> Vec<Block> {
        let s = &self.streams[BLOCKS]; let (mut i, mut v, mut end) = (0, vec![], 8usize);
        while i < s.len() { let o = get(s, &mut i); let off = if self.format < 4 { o as usize } else { (end as i64 + unzig(o)) as usize }; let (len, raw, kind) = (get(s, &mut i) as usize, get(s, &mut i), get(s, &mut i)); let hash = u64::from_le_bytes(s[i..i + 8].try_into().unwrap()); i += 8; end = off + len; v.push(Block { off, len, raw, kind, hash }) } v
    }
    pub fn set_blocks(&mut self, v: &[Block]) {
        let (mut o, mut end) = (vec![], 8usize); for b in v { vint(&mut o, if self.format < 4 { b.off as u64 } else { zig(b.off as i64 - end as i64) }); for x in [b.len as u64, b.raw, b.kind] { vint(&mut o, x) } o.extend_from_slice(&b.hash.to_le_bytes()); end = b.off + b.len } self.streams[BLOCKS] = o
    }
    /// Gives a block other bytes, with a right checksum.
    pub fn put_block(&mut self, k: usize, data: &[u8]) { let mut b = self.blocks(); b[k].hash = xxh3_64(data); if data.len() == b[k].len { let at = b[k].off - 8; self.body[at..at + data.len()].copy_from_slice(data) } else { b[k].off = self.body.len() + 8; b[k].len = data.len(); self.body.extend_from_slice(data) } self.set_blocks(&b) }
    pub fn extra(&mut self, number: u64, mark: u8, data: &[u8]) { let s = &mut self.streams[EXTRAS]; vint(s, number); s.push(mark); vint(s, data.len() as u64); s.extend_from_slice(data) }
    /// The names of all files, folders and links, in their order. Each is stored as what it adds to the one before.
    pub fn names(&self) -> Vec<Vec<u8>> {
        let s = &self.streams; let (mut a, mut b, mut c) = (0, 0, 0); let (mut v, mut last) = (vec![], vec![]);
        while a < s[SHARED].len() { let k = get(&s[SHARED], &mut a) as usize; let l = get(&s[NAME_LEN], &mut b) as usize; last.truncate(k); last.extend_from_slice(&s[NAME][c..c + l]); c += l; v.push(last.clone()) } v
    }
    /// The permissions of all entries, in the same order.
    pub fn modes(&self) -> Vec<u64> { let s = &self.streams[5]; let mut i = 0; let mut v = vec![]; while i < s.len() { v.push(get(s, &mut i)) } v }
    /// Gives them other names, which no disk may ever have had.
    pub fn set_names(&mut self, v: &[Vec<u8>]) { for i in [SHARED, NAME_LEN, NAME] { self.streams[i].clear() } for n in v { vint(&mut self.streams[SHARED], 0); vint(&mut self.streams[NAME_LEN], n.len() as u64); self.streams[NAME].extend_from_slice(n) } }
    /// Puts it together. `version`: what header and footers call it.
    pub fn archive(&self, version: u8) -> Vec<u8> {
        let (mut ix, mut raw) = (vec![], 0u64); for s in &self.streams { for c in s.chunks(4 << 20) { vint(&mut ix, c.len() as u64); vint(&mut ix, c.len() as u64); ix.extend_from_slice(c); raw += c.len() as u64 } ix.push(0) }
        let mut o = b"\x89tfs\r\n\x00\n".to_vec(); o[6] = version;
        if self.format < 4 { o.extend_from_slice(&self.body); let at = o.len(); o.extend_from_slice(&ix); let mut h = Xxh3::new(); h.update(&ix); let mut foot = vec![]; for x in [at as u64, ix.len() as u64, raw] { foot.extend_from_slice(&x.to_le_bytes()) } h.update(&foot); foot.extend_from_slice(&h.digest().to_le_bytes()); foot.extend_from_slice(b"tfs-end\n"); o.extend_from_slice(&foot); return o }
        let copy = 8 + self.copy + ix.len() + 56; let at = copy + self.body.len() - self.copy; let mut foot = vec![]; for x in [at as u64, ix.len() as u64, raw, copy as u64] { foot.extend_from_slice(&x.to_le_bytes()) } foot.extend_from_slice(&[0, 0, 0, 0, version, 0, 0, 0]);
        let mut h = Xxh3::new(); h.update(&ix); h.update(&foot); foot.extend_from_slice(&h.digest().to_le_bytes());
        for (a, mark) in [(&self.body[..self.copy], b"tfs-copy"), (&self.body[self.copy..], b"tfs-end\n")] { o.extend_from_slice(a); o.extend_from_slice(&ix); o.extend_from_slice(&foot); o.extend_from_slice(mark) } o
    }
}
/// The same archive, in which these files, folders or links are called otherwise.
pub fn renamed(f: &[u8], to: &[(&str, &[u8])]) -> Vec<u8> { let mut p = Parts::of(f); let mut v = p.names(); for (old, new) in to { let n = v.iter_mut().find(|n| n[..] == *old.as_bytes()).unwrap_or_else(|| panic!("no {old}")); *n = new.to_vec() } p.set_names(&v); p.archive(p.format) }
/// Changes by name: `extra:NUMBER:MARK:LENGTH`, `raw:STREAM:HEX` (put behind what is there), `set:STREAM:PLACE:BYTE`, `stream`, `kind:N`, `bigblock:MB`, `backend:NAME`, `step:BLOCK`, `version:N`.
pub fn forge(f: &[u8], ops: &[&str]) -> Vec<u8> {
    let mut p = Parts::of(f); let mut version = p.format;
    for op in ops { let a: Vec<&str> = op.split(':').collect(); let x = |i: usize| a[i].parse::<usize>().unwrap(); match a[0] {
        "extra" => p.extra(x(1) as u64, x(2) as u8, &vec![7; x(3)]),
        "raw" => { let h = a[2]; let b: Vec<u8> = (0..h.len() / 2).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap()).collect(); p.streams[x(1)].extend_from_slice(&b) }
        "set" => p.streams[x(1)][x(2)] = x(3) as u8, "stream" => p.streams.push(b"extra data of a newer glasspack".to_vec()), "kind" => p.streams[KIND][0] = x(1) as u8, "bigblock" => p.streams[BACKEND][0] = x(1) as u8,
        "backend" => { p.streams[BACKEND] = vec![4, a[1].len() as u8]; p.streams[BACKEND].extend_from_slice(a[1].as_bytes()) }
        "step" => { let k = x(1); let b = &p.blocks()[k]; let mut d = p.body[b.off - 8..b.off - 8 + b.len].to_vec(); if d[0] == 0 { d.splice(0..1, [1, 99, 0]); } else { d[1] = 99 } p.put_block(k, &d) }
        "version" => version = x(1) as u8, _ => panic!("what is {op}?") } }
    p.archive(version)
}

/// What an entry of an archive is.
pub enum What<'a> { Folder, Link(&'a [u8]), File(&'a [u8]) }
/// An archive with these entries and nothing asked of any disk: names, targets of links, permissions and times that this system does not have, or that nobody should. Written with the library, for the checksums must be right.
/// (name, permissions, seconds and nanoseconds since 1970, what)
pub fn made(list: &[(&[u8], u32, (i64, u32), What)]) -> Vec<u8> {
    use glasspack::{backend::Backend, block::Worker, format::*, transform::{Class, Input}}; use std::sync::atomic::{AtomicU32, Ordering::Relaxed}; static N: AtomicU32 = AtomicU32::new(0);
    let b = Backend::parse("zstd:9").unwrap(); let (mut o, mut blocks) = (HEADER.to_vec(), vec![]);
    for (_, _, _, w) in list { if let What::File(d) = w { if d.is_empty() { continue } let mut p = vec![]; Worker::new(&b).unwrap().pack(Input { data: d, breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut p).unwrap(); blocks.push(glasspack::format::Block { off: o.len() as u64, len: p.len() as u32, raw: d.len() as u32, class: Class::Text, backend: 0, hash: xxh3_64(&p) }); o.extend(p) } }
    let mut w = IndexWriter::over(&blocks, None); let mut k = 0;
    for (n, mode, (s, nanos), what) in list { let m = Meta { mode: *mode, mtime: *s, nanos: *nanos }; match what {
        What::Folder => w.dir(n, m), What::Link(t) => w.link(n, m, t),
        What::File(d) => { if !d.is_empty() { w.piece(Class::Text, Piece { block: k, off: 0, len: d.len() as u32, lines: d.iter().filter(|&&c| c == b'\n').count() as u32, row: 0, mid: false, open: d.last() != Some(&b'\n'), repeat: false }); k += 1 } w.file(n, Class::Text, m, d.len() as u64, crc32fast::hash(d)) } } }
    let p = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("made-{}-{}", std::process::id(), N.fetch_add(1, Relaxed))); std::fs::write(&p, &o).unwrap(); let f = std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
    { use glasspack::os::At; let (at, foot) = w.close(&f, Close { format: FORMAT, blocks: &blocks, backends: &[Named::of(&b)], by: &b, at: o.len() as u64, old: None }).unwrap(); f.write_all_at(&foot, at).unwrap() } drop(f); let v = std::fs::read(&p).unwrap(); std::fs::remove_file(&p).unwrap(); v
}
