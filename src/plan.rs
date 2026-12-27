//! Turns `--threads` and `--memory` into thread count, table size and buffer counts.
//! The table comes before extra threads: it affects size, threads only time. So the archive never depends on the thread count.
use crate::{backend::Backend, block, chunk, pack::SEGMENT, scan::Scan, table::Table, transform::{BLOCK, CLASSES}, util::*};

/// Program, stacks, small allocations.
const BASE: usize = 24 << 20;
const MIN_TABLE: usize = 1 << 20;
/// With a light backend more threads than this mostly wait for each other.
const ENOUGH: usize = 16;
/// The same for reading: every thread fills buffers of its own first, which takes as long as a block.
const READERS: usize = 16;

#[derive(Clone, Copy)]
/// `free`: nobody asked for this number of threads, so fewer may be used. `held`: what the caller has already taken off `memory` for itself.
pub struct Limits { pub threads: usize, pub memory: usize, pub free: bool, pub held: Held }
#[derive(Clone, Copy)]
/// Bytes; or a quarter of the limit, at least 16 MiB.
pub enum Held { Bytes(usize), Quarter }
impl Held {
    pub fn of(self, limit: usize) -> usize { match self { Held::Bytes(n) => n, Held::Quarter => (limit / 4).max(16 << 20) } }
}
impl Limits {
    pub fn without(&self, held: Held) -> Limits { Limits { memory: self.memory.saturating_sub(held.of(self.memory)), held, ..*self } }
    /// Is `min` more than we have? Then the error names a limit from which it is not, with what the caller takes for itself.
    pub fn fits(&self, min: usize) -> Result<()> {
        if min <= self.memory { return Ok(()) }
        Err(too_small(match self.held { Held::Bytes(n) => min + n, Held::Quarter => (min + (16 << 20)).max(min / 3 * 4 + 4) } as u64, "one thread does not fit"))
    }
    /// The whole limit, as it was given.
    fn all(&self) -> u64 { match self.held { Held::Bytes(n) => (self.memory + n) as u64, Held::Quarter => (self.memory + (16 << 20)).max((self.memory * 4).div_ceil(3)) as u64 } }
}
#[derive(Debug)]
/// `flight`: how many segments, and how many blocks, may be in memory at once.
pub struct Plan { pub threads: usize, pub flight: usize, pub table: usize, pub pieces: usize, pub notes: Vec<String> }

pub fn show(b: u64) -> String {
    let u = ["B", "K", "M", "G", "T"]; let (mut x, mut i) = (b as f64, 0);
    while x >= 1024. && i < 4 { x /= 1024.; i += 1 }
    if i == 0 || x >= 100. { format!("{x:.0}{}", u[i]) } else { format!("{x:.1}{}", u[i]) }
}
pub fn parse_size(s: &str) -> std::result::Result<usize, String> {
    let t = s.trim().trim_end_matches(['B', 'b']).trim_end_matches(['i']); let n = t.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let m = match t[n.len()..].to_ascii_uppercase().as_str() { "" => 1., "K" => 1024., "M" => 1048576., "G" => 1073741824., "T" => 1099511627776., _ => return Err("use a size like 500M or 2G".into()) };
    match n.trim().parse::<f64>() { Ok(x) if x > 0. && x.is_finite() => Ok((x * m) as usize), _ => Err("use a size like 500M or 2G".into()) }
}
pub fn default_threads() -> usize { std::thread::available_parallelism().map_or(1, |n| n.get()) }
/// A quarter of RAM.
pub fn default_memory() -> usize {
    let kb = std::fs::read_to_string("/proc/meminfo").ok().and_then(|s| s.lines().find(|l| l.starts_with("MemTotal"))?.split_whitespace().nth(1)?.parse::<usize>().ok());
    kb.map_or(2 << 30, |k| k * 1024 / 4)
}
pub fn too_small(need: u64, why: &str) -> Error {
    // round up to a whole 10 MiB so that the number can be typed back
    let m = need.div_ceil(10 << 20) * 10;
    Error::new("memory", format!("the memory limit is too small ({why})")).fix(format!("use --memory {m}M or more"))
}

/// Memory for packing `files` files whose list takes `list` bytes: buffers that are in flight for each thread, all that a thread needs, and what is needed besides.
fn parts(b: &Backend, files: usize, list: usize, odd: usize, held: usize) -> (usize, usize, usize) {
    let block = b.block;
    // in flight per thread: one input segment with its chunk list, one block, one packed block
    let flight = SEGMENT + chunk::max_chunks(SEGMENT) * 32 + block + (1 << 20) + block + (1 << 18);
    // the file list, its copy in the index, an open block per class, and one round of buffers beyond the threads
    let index = list + files * 48 + (2 << 20) + block * 2;
    (flight, block::worker_memory(b) + flight, BASE + held * 2 + list + index + odd + CLASSES * block + flight + block)
}
/// What only an odd folder needs: long targets of links in the index, messages about what was left out, and the stretches of huge files. A little of it is in `BASE`.
pub fn odd(s: &Scan) -> usize { (s.targets * 2 + s.said * 3 + (s.bytes / SEGMENT as u64) as usize * 48).saturating_sub(BASE / 2) }
/// The smallest limit with which `pack` works.
pub fn least(b: &Backend, files: usize, list: usize, odd: usize, held: usize) -> usize { let (_, per, fixed) = parts(b, files, list, odd, held); fixed + per + MIN_TABLE + (1 << 20) }

/// `held`: bytes already in use, and `known`: bytes of an archive whose content goes into the table too, both for `add`.
pub fn pack(l: &Limits, b: &Backend, s: &Scan, held: usize, known: u64) -> Result<Plan> {
    let block = b.block; let chunks = chunk::expected(s.bytes + known);
    let (flight, per, fixed) = parts(b, s.files, s.memory(), odd(s), held);
    let want_pieces = chunk::expected(s.bytes) as usize * 8;
    let min = least(b, s.files, s.memory(), odd(s), held);
    l.fits(min)?;
    let free = l.memory - fixed - per;
    let pieces = want_pieces.clamp(1 << 20, (free / 8).max(1 << 20));
    let want = Table::bytes_for(chunks);
    let table = want.min(free - pieces);
    let wanted = if l.free && b.light() { l.threads.min(ENOUGH) } else { l.threads };
    let threads = wanted.min(1 + (free - pieces - table) / per).max(1);
    // work waiting for a thread, from what memory is left: threads come first
    let flight = threads + threads.min((free - pieces - table - (threads - 1) * per) / flight);
    let mut notes = vec![]; let useful = wanted.min((s.bytes / block as u64) as usize + 1);
    if threads < useful { notes.push(format!("using {threads} of {} threads to stay under {}", wanted, show(l.all()))) }
    if table < want { notes.push(format!("the repeat table holds {}% of the data; more --memory may give a smaller archive", table as u64 * 100 / want as u64)) }
    Ok(Plan { threads, flight, table, pieces, notes })
}

/// What reading blocks takes, of one backend or of several: `per`: bytes for a thread's tools; `block`: size of the largest blocks; `quick`: see `Backend::quick`.
#[derive(Clone, Copy, Debug)]
pub struct Reading { pub per: usize, pub block: usize, pub quick: bool }
impl Reading {
    pub fn of<'a>(list: impl Iterator<Item = &'a Backend>) -> Reading {
        let (mut block, mut codec, mut quick) = (BLOCK, 0, true); for b in list { block = block.max(b.block); codec = codec.max(b.read_memory()); quick &= b.quick() }
        Reading { per: block::reader_memory(block) + codec, block, quick }
    }
}
/// `add` first reads the archive, perhaps blocks of another backend than it writes: what a thread needs for that beyond what it needs to pack.
pub fn recall(r: &Reading, b: &Backend) -> usize { (r.per + r.block * 3).saturating_sub(parts(b, 0, 0, 0, 0).1) }
/// How many threads can do that where `threads` can pack.
pub fn recallers(threads: usize, r: &Reading, b: &Backend) -> usize { let per = parts(b, 0, 0, 0, 0).1; ((threads * per + recall(r, b)) / (r.per + r.block * 3)).clamp(1, threads.max(1)) }
/// Threads that copy blocks from one archive to another, or pack them again with one of these backends. `held`: memory already in use.
pub fn rewrite<'a>(l: &Limits, again: impl Iterator<Item = &'a Backend>, block: usize, held: usize) -> Result<usize> {
    // for each thread: a packed block, its content, what is kept of it, and two that wait to be written
    let (mut per, mut light) = (block * 4, true); for b in again { per = per.max(block::worker_memory(b) + b.block * 8); light &= b.light() }
    l.fits(BASE + held + per)?; let wanted = if l.free && light { l.threads.min(ENOUGH) } else { l.threads }; Ok(wanted.min((l.memory - BASE - held) / per).max(1))
}
/// Does work that only needs the index fit?
pub fn index_only(l: &Limits, held: usize) -> Result<()> { l.fits(BASE + held + (32 << 20)) }

/// Does what only shows the index fit?
pub fn listing(memory: usize, index: usize) -> Result<()> { let need = index + (8 << 20); if need <= memory { Ok(()) } else { Err(too_small(need as u64, "the list of files does not fit")) } }

fn readers(l: &Limits, b: &Reading) -> usize { if l.free && b.quick { l.threads.min(READERS) } else { l.threads } }

/// Threads for searching: like `read`, but every thread may also hold a result of `room` bytes, and the caller works too. `useful`: more would find nothing to do,
/// so that fewer than wanted, but as many as these, are not worth a word.
pub fn search(l: &Limits, b: &Reading, used: usize, room: usize, useful: usize) -> Result<(usize, Vec<String>)> {
    let per = b.per + b.block * 5 + room; let min = BASE + used + per;
    l.fits(min)?;
    let wanted = readers(l, b); let threads = wanted.min(1 + (l.memory - min) / per).max(1);
    let notes = if threads < wanted.min(useful) { vec![format!("using {threads} of {wanted} threads to stay under {}", show(l.all()))] } else { vec![] };
    Ok((threads, notes))
}

/// The smallest limit for reading when `used` bytes are taken.
pub fn least_to_read(b: &Reading, used: usize) -> usize { BASE + used + b.per + b.block * 3 }
/// Threads for reading, once the index (`used` bytes) is in memory.
pub fn read(l: &Limits, b: &Reading, used: usize, useful: usize) -> Result<(usize, Vec<String>)> {
    let per = b.per + b.block * 3; let min = BASE + used + per;
    l.fits(min)?;
    let wanted = readers(l, b); let threads = wanted.min(1 + (l.memory - min) / per);
    let notes = if threads < wanted.min(useful) { vec![format!("using {threads} of {wanted} threads to stay under {}", show(l.all()))] } else { vec![] };
    Ok((threads, notes))
}
