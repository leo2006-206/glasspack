//! One block: choose the transform, compress, check; and the way back.
//!
//! Bytes of a block: steps, { step id, length of parameters, parameters }, streams, { packed length, raw length }, the streams.
//! At most two steps, and the first of two is `letters`, whose parameters are the length of its text and whether its codes have capitals.
//! A stream whose two lengths are equal is stored uncompressed. In step 2 the first stream is the context of the text.
use crate::{backend::{Backend, Codec, Kind}, crew::{Alone, Crew, STREAMS}, transform::{self as t, letters, Class, Input, Scratch, Streams, max_encoded}, util::*};
use std::{cell::{OnceCell, RefCell}, cmp::Reverse, sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Mutex}};

/// One thread's tools for blocks.
pub struct Worker { block: usize, backend: Backend, codec: Box<dyn Codec>, s: Scratch, streams: Streams, tmp: Vec<u8>, sample: Vec<u8>, dec: Vec<u8>, raw: Vec<u8>, /** A block with letters instead of codes. */ text: Vec<u8>, pool: Vec<Vec<u8>>, pub shaped: u64, #[cfg(feature = "experimental")] ratio: f64 }

/// Upper bound on a `Worker` in bytes, for packing. Reading needs less.
pub fn worker_memory(b: &Backend) -> usize { t::scratch_max(b.block) + b.memory() + 2 * max_encoded(b.block) + 2 * b.block + SAMPLE * 2 + max_encoded(SAMPLE * 2) + if b.thorough() { b.block + b.block / 64 } else { 0 } }
/// Upper bound for reading only, without the decompressor: `Backend::read_memory`.
pub fn reader_memory(block: usize) -> usize { max_encoded(block) + t::lines::max_values(block) * 12 }

/// The choice between transformed and plain is made on this much of the block, in `SLICES` pieces.
const SAMPLE: usize = 256 << 10;
const SLICES: usize = 4;
/// A table with fewer lines than this in the sample has long ones: too few values in each column to say no by.
const FEW: usize = 512;
/// Other threads help only with blocks that have this much to compress, in at least two streams of `WORTH`.
const SHARED: usize = 512 << 10;
const WORTH: usize = 64 << 10;

/// What a sample says of a block: leave it plain, or split its lines as those of this class. `Both`: do both in full, and split only if that saves more than so many percent.
#[derive(Clone, Copy, PartialEq)]
enum Choice { Plain, Split(Class), Both(Class, usize), /** Keep all lines whole, and only cut values out. False: only if the whole block shows that it is worth it. */ Cut(bool) }
/// Columns of ids, times and 32-bit numbers have to save so much of a block that would be plain without them, in percent: it is slower to read. Not where a plain block is the slower one (`Backend::thorough`).
const SPECIAL: usize = 5;
/// If the sample promises less than this, the whole block has to show it. On real files the sample was at most two off; for prose with ids it can be five too high, but to look at more blocks would make packing half as slow again.
const SURE: usize = 6;
/// A sample of a block that is not text has to become this small, in percent: else the block is stored as it is.
const NOISE: usize = 98;
/// Cutting values out has to save so much of a block that would be split.
const CUT: usize = 3;

impl Worker {
    pub fn new(b: &Backend) -> Result<Worker> {
        Ok(Worker { block: b.block, backend: b.clone(), codec: b.codec()?, s: Scratch::new(b.block), streams: Streams::default(), tmp: vec![], sample: vec![], dec: vec![], raw: vec![], text: vec![], pool: vec![], shaped: 0, #[cfg(feature = "experimental")] ratio: 0. })
    }

    /// Makes it ready for a block of this backend. In an archive with one backend that costs nothing.
    pub fn turn(&mut self, b: &Backend) -> Result<()> {
        if self.backend != *b { self.codec = b.codec()?; self.backend = b.clone(); self.block = b.block; self.s.block = b.block } Ok(())
    }

    fn compress_streams(codec: &mut dyn Codec, streams: &Streams, tmp: &mut Vec<u8>, head: &mut Vec<u8>) -> Result<()> {
        tmp.clear(); vint(head, streams.iter().count() as u64);
        for (i, x) in streams.iter().enumerate() {
            let at = tmp.len(); Self::compress_stream(codec, streams, i, x, tmp)?;
            vint(head, (tmp.len() - at) as u64); vint(head, x.len() as u64);
        }
        Ok(())
    }
    /// Appends stream `i`, which is `x`, to `to`: compressed, or as it is if that is not longer.
    fn compress_stream(codec: &mut dyn Codec, streams: &Streams, i: usize, x: &[u8], to: &mut Vec<u8>) -> Result<()> {
        let text = streams.shared && i == t::lines::TEXTS; if x.is_empty() { return Ok(()) }
        // looking through the first stream takes time, which hardly pays for very little text; the reader need not know
        let context: &[u8] = if text && x.len() * 32 >= streams.main.len() { &streams.main } else { &[] };
        // the splitter looks at text for long and gains little there
        let at = to.len(); codec.compress_stream(context, x, !text, to)?;
        if to.len() - at >= x.len() { to.truncate(at); to.extend_from_slice(x) } Ok(())
    }
    /// Appends the streams with their lengths to `out`, the same bytes for any crew. Threads that help take one stream after another, the longest first.
    /// `whole`: the block itself, for a backend that packs both forms in full. If that is smaller than `out`, it is left alone in `tmp`, and the answer is true.
    fn put_streams(&mut self, out: &mut Vec<u8>, whole: Option<&[u8]>, crew: &dyn Crew) -> Result<bool> {
        let large = self.streams.iter().chain(whole).filter(|x| x.len() >= WORTH).count();
        if !crew.many() || large < 2 || self.streams.len() < SHARED {
            Self::compress_streams(&mut *self.codec, &self.streams, &mut self.tmp, out)?; out.extend_from_slice(&self.tmp); let Some(x) = whole else { return Ok(false) };
            self.tmp.clear(); self.codec.compress(x, &mut self.tmp)?; return Ok(self.tmp.len() < out.len())
        }
        let Worker { codec, streams, tmp, dec, .. } = self; let streams = &*streams; let mut v: Vec<&[u8]> = streams.iter().collect(); let n = v.len(); v.extend(whole); // the last one, if it is there
        let mut order: Vec<usize> = (0..v.len()).collect(); order.sort_by_key(|&i| Reverse(v[i].len())); let next = AtomicUsize::new(0);
        // finished streams lie in `tmp` in any order; for each, where. An error is that of the first stream that has one
        tmp.clear(); let done = Mutex::new((tmp, vec![(0, 0); v.len()], None::<(usize, Error)>));
        let work = |codec: &mut dyn Codec, buf: &mut Vec<u8>| while let Some(&i) = order.get(next.fetch_add(1, Relaxed)) {
            buf.clear(); let r = if i < n { Self::compress_stream(codec, streams, i, v[i], buf) } else { codec.compress(v[i], buf) }; let mut d = done.lock().unwrap();
            match r { Ok(()) => { let at = d.0.len(); d.0.extend_from_slice(buf); d.1[i] = (at, buf.len()) } Err(e) => if d.2.as_ref().is_none_or(|x| i < x.0) { d.2 = Some((i, e)) } }
        };
        crew.share(STREAMS.min(large - 1), &|w: &mut Worker| work(&mut *w.codec, &mut w.tmp), &mut || work(&mut **codec, dec))?;
        let (tmp, at, error) = done.into_inner().unwrap(); if let Some((_, e)) = error { return Err(e) }
        vint(out, n as u64); for (x, z) in v.iter().zip(&at).take(n) { vint(out, z.1 as u64); vint(out, x.len() as u64) }
        out.reserve(tmp.len()); for &(from, n) in &at[..n] { out.extend_from_slice(&tmp[from..from + n]) }
        let Some(&(from, len)) = at.get(n) else { return Ok(false) }; if len >= out.len() { return Ok(false) } tmp.copy_within(from..from + len, 0); tmp.truncate(len); Ok(true)
    }
    /// Buffers for packing, at full size at once.
    fn room(&mut self) { if self.tmp.capacity() == 0 { let n = max_encoded(self.block); self.tmp.reserve_exact(n + n / 64 + if self.backend.thorough() { self.block + self.block / 64 } else { 0 }); crate::mem::sparse(&mut self.tmp); self.dec.reserve_exact(n + n / 64); self.raw.reserve_exact(self.block) } }
    /// Has it packed a block? Then it has all its buffers.
    pub fn used(&self) -> bool { self.raw.capacity() > 0 }
    pub fn scratch(&mut self) -> &mut Scratch { &mut self.s }

    /// Would the transform make this block smaller? Tried on a few slices, both ways. And how should its lines be split?
    /// A log can look like a table (`time|part|7|text with numbers in it`), so a table with much text is tried as a log, too, if there is time.
    /// Takes a sample of the block; returns its breaks and starts.
    fn take_sample(&mut self, x: &Input) -> (Vec<u32>, Vec<u32>) {
        let d = x.data; let (mut breaks, mut starts) = (vec![], vec![]);
        self.sample.clear();
        if d.len() <= SAMPLE * 2 { self.sample.extend_from_slice(d); breaks.extend_from_slice(x.breaks); starts.extend_from_slice(x.starts) } else {
            for i in 0..SLICES {
                let from = (d.len() - SAMPLE / SLICES) / (SLICES - 1) * i;
                // start at a line start and end at a line end where there is one
                let from = if i == 0 { 0 } else { from + memchr::memchr(b'\n', &d[from..from + SAMPLE / SLICES]).map_or(0, |k| k + 1) };
                let to = (from + SAMPLE / SLICES).min(d.len());
                let to = memchr::memrchr(b'\n', &d[from..to]).map_or(to, |k| from + k + 1);
                let at = self.sample.len() as u32; let part = |v: &[u32], from: usize| { let a = v.partition_point(|&p| (p as usize) < from); a..v.partition_point(|&p| (p as usize) < to).max(a) };
                breaks.extend(x.breaks[part(x.breaks, from + 1)].iter().map(|&p| p - from as u32 + at));
                starts.extend(x.starts[part(x.starts, from)].iter().map(|&p| p - from as u32 + at));
                self.sample.extend_from_slice(&d[from..to]);
                if d[to - 1] != b'\n' { breaks.push(self.sample.len() as u32) }
            }
        }
        (breaks, starts)
    }
    /// How to store this block: split, plain, or whole lines with values cut out? Tried on a few slices.
    fn choose(&mut self, x: Input, step: &dyn t::Step) -> Result<Choice> {
        if x.data.len() < 256 { return Ok(Choice::Plain) }
        let (breaks, starts) = self.take_sample(&x); let sample = std::mem::take(&mut self.sample); let part = Input { data: &sample, breaks: &breaks, starts: &starts, class: x.class, sample: true };
        let r = self.try_sample(part, x.data.len() <= SAMPLE * 2, step); self.sample = sample; r
    }
    fn try_sample(&mut self, x: Input, whole: bool, step: &dyn t::Step) -> Result<Choice> {
        let (c, shaped, plain) = self.split_or_not(x, whole, step)?; let n = x.data.len();
        // Few lines may be alike, and still hold ids, times or numbers. A log or table that splits well is not looked at again. `--fast` has no time for lines that cannot be split at all: packing took 1.4 times as long.
        if shaped.zip(plain).is_some_and(|(s, p)| s * 10 < p * 8) || !matches!(c, Choice::Plain | Choice::Split(_) | Choice::Both(_, 0)) || self.backend.thorough() && shaped.is_some() || self.backend.hasty() && plain.is_none() { return Ok(c) }
        // Nothing is compressed yet? Then half the sample has to do, for both ways are new work.
        let half = if plain.is_none() && !whole { memchr::memrchr(b'\n', &x.data[..n / 2]).map_or(n, |k| k + 1) } else { n };
        let x = Input { data: &x.data[..half], breaks: &x.breaks[..x.breaks.partition_point(|&p| p as usize <= half)], starts: &x.starts[..x.starts.partition_point(|&p| (p as usize) < half)], ..x };
        if !t::cuts(self.backend.context()).encode(x, &mut self.s, &mut self.streams) || self.streams.len() * 100 > half * 99 { return Ok(c) }
        Self::compress_streams(&mut *self.codec, &self.streams, &mut self.tmp, &mut vec![])?; let cut = self.tmp.len();
        let plain = match plain { Some(p) => p, None => { self.tmp.clear(); self.codec.compress(x.data, &mut self.tmp)?; self.tmp.len() } };
        // Lines of logs and tables that will be split win from further behind: over the whole block their columns gain more than the slices show, and they are quicker to search.
        let split = shaped.map_or(plain, |s| if x.class != Class::Json && c != Choice::Plain { s * 85 / 100 } else { s }); Ok(if cut * 100 < split.min(plain) * (100 - CUT) && (self.backend.thorough() || cut * 100 < plain * (100 - SPECIAL)) { Choice::Cut(self.backend.thorough() || whole || cut * 100 < plain * (100 - SURE)) } else { c })
    }

    /// Would the transform make this block smaller? Tried on the sample `x`, both ways. And how should its lines be split? Also returns the two sizes, if they are known.
    /// A log can look like a table (`time|part|7|text with numbers in it`), so a table with much text is tried as a log, too, if there is time.
    fn split_or_not(&mut self, x: Input, whole: bool, step: &dyn t::Step) -> Result<(Choice, Option<usize>, Option<usize>)> {
        let n = x.data.len(); let table = matches!(x.class, Class::Delimited(_)); let (thorough, hasty) = (self.backend.thorough(), self.backend.hasty());
        let part = |class| Input { class, ..x }; let mut class = x.class;
        let few = table && !hasty && !whole && memchr::memchr_iter(b'\n', x.data).count() < FEW;
        if !step.encode(part(class), &mut self.s, &mut self.streams) { return Ok((if thorough { Choice::Both(class, 0) } else if few { Choice::Both(class, 2) } else { Choice::Plain }, None, None)) }
        if thorough && !table { return Ok((Choice::Both(class, 0), Some(self.streams.len()), None)) }
        // Not for less than 10%: a query reads the columns of a table, but has to put the lines of a log together. Where it is so much, the streams are
        // at least a quarter shorter before compression, too; most tables are not, and are not compressed once more.
        let mut special = self.streams.special; let mut log = Streams::default(); let wordy = table && !hasty && (!self.streams.shared || self.streams.text.len() * 4 >= n);
        let log = (wordy && step.encode(part(Class::Text), &mut self.s, &mut log) && log.len() * 4 < self.streams.len() * 3).then_some(&log); if thorough && log.is_none() { return Ok((Choice::Both(class, 0), Some(self.streams.len()), None)) }
        Self::compress_streams(&mut *self.codec, &self.streams, &mut self.tmp, &mut vec![])?;
        let much = n / 5 * 4; let (mut shaped, mut short) = (self.tmp.len(), self.streams.len() < much);
        if let Some(log) = log {
            Self::compress_streams(&mut *self.codec, log, &mut self.tmp, &mut vec![])?;
            if self.tmp.len() * 10 < shaped * 9 { (shaped, short, class, special) = (self.tmp.len(), log.len() < much, Class::Text, log.special) }
        }
        if thorough { return Ok((Choice::Both(class, 0), Some(shaped), None)) }
        self.tmp.clear(); self.codec.compress(x.data, &mut self.tmp)?;
        let plain = self.tmp.len(); let ratio = shaped as f64 / plain as f64; let with = |c| Ok((c, Some(shaped), Some(plain)));
        #[cfg(feature = "experimental")] { self.ratio = ratio }
        // Free text repeats its shapes over longer distances than the slices show, so it can win from further behind. But not if it is hardly shorter
        // before compression: that is mostly numbers without a pattern, slow to try and slow to read.
        // With streams by content the slices tell enough about JSON and tables: never both ways in full. A gain under 2% is not worth slower reading.
        let (sure, hopeless) = if whole { (1., 1.) } else if class == Class::Text { (0.97, if short { 1.15 } else { 0.97 }) } else if self.backend.context() { (0.98, 0.98) } else { (0.9, 1.) };
        let choice = |ratio: f64| if ratio < sure { Choice::Split(class) } else if few { Choice::Both(class, 2) } else if ratio >= hopeless { Choice::Plain } else { Choice::Both(class, 0) }; let c = choice(ratio);
        let under = |least: usize| ratio * 100. < (100 - least) as f64; if !special || under(if whole { SPECIAL } else { SURE }) || !matches!(c, Choice::Split(_)) { return with(c) } if under(SPECIAL) { return with(Choice::Both(class, 0)) }
        let without = self.without(x, class)?; if without.is_some_and(|n| choice(n as f64 / plain as f64) != Choice::Plain) { return with(c) } with(if class == Class::Text && !whole { Choice::Both(class, 0) } else { Choice::Plain })
    }
    /// The size of this block, compressed, if it is split without columns of ids, times and 32-bit numbers: like this class or like its own, whichever is smaller. Uses `streams` and `dec`.
    fn without(&mut self, x: Input, class: Class) -> Result<Option<usize>> {
        let mut least = None; for class in [Some(class), Some(x.class).filter(|c| *c != class)].into_iter().flatten() {
            if !t::ordinary(self.backend.context()).encode(Input { class, ..x }, &mut self.s, &mut self.streams) { continue }
            Self::compress_streams(&mut *self.codec, &self.streams, &mut self.dec, &mut vec![])?; let n = self.dec.len(); if least.is_none_or(|l| n < l) { least = Some(n) }
        } Ok(least)
    }

    /// Experiment: how good is the choice made by `choose`? Prints one line per block.
    #[cfg(feature = "experimental")]
    fn truth(&mut self, x: Input, step: &dyn t::Step) -> Result<()> {
        let guess = self.choose(x, step)?; let x = Input { class: if let Choice::Split(c) | Choice::Both(c, _) = guess { c } else { x.class }, ..x }; let ratio = self.ratio;
        let shaped = if step.encode(x, &mut self.s, &mut self.streams) { Self::compress_streams(&mut *self.codec, &self.streams, &mut self.tmp, &mut vec![])?; self.tmp.len() } else { usize::MAX };
        self.tmp.clear(); self.codec.compress(x.data, &mut self.tmp)?;
        eprintln!("truth {} {} {} {} {} {ratio:.3}", x.class.name(), x.data.len(), self.tmp.len(), shaped, match guess { Choice::Plain => 0, Choice::Split(_) => 1, Choice::Both(..) => 2, Choice::Cut(_) => 3 }); Ok(())
    }

    /// Speed of each phase of packing `x`, in MB/s of input. For `examples/parts.rs`.
    pub fn phases(&mut self, x: Input) -> Vec<(&'static str, f64)> {
        let mut v = vec![]; let Some(step) = t::step_for(x.class, self.backend.context()) else { return v };
        let mut time = |name, f: &mut dyn FnMut()| { let mut best = f64::MAX; for _ in 0..5 { let s = std::time::Instant::now(); f(); best = best.min(s.elapsed().as_secs_f64()) } v.push((name, x.data.len() as f64 / 1e6 / best)) };
        time("choose", &mut || { let _ = self.choose(x, step); });
        time("raw-zstd", &mut || { self.tmp.clear(); let _ = self.codec.compress(x.data, &mut self.tmp); });
        let mut ok = false; time("encode", &mut || ok = step.encode(x, &mut self.s, &mut self.streams));
        if ok {
            let mut head = vec![]; time("streams-zstd", &mut || { head.clear(); let _ = Self::compress_streams(&mut *self.codec, &self.streams, &mut self.tmp, &mut head); });
            let mut all = vec![]; for s in self.streams.iter() { all.extend_from_slice(s) }
            let mut at = 0; let s: Vec<&[u8]> = self.streams.iter().map(|s| { at += s.len(); &all[at - s.len()..at] }).collect();
            let mut out = vec![]; time("decode", &mut || { out.clear(); let _ = step.decode(&s, x.data.len(), &mut self.s, &mut out); });
        }
        v
    }

    /// Packs a block into `out`. The result has been unpacked and compared.
    pub fn pack(&mut self, x: Input, out: &mut Vec<u8>) -> Result<()> { self.pack_with(x, out, &Alone) }
    /// The same, and the same bytes, with the help of other threads.
    pub fn pack_with(&mut self, x: Input, out: &mut Vec<u8>, crew: &dyn Crew) -> Result<()> {
        out.clear(); self.room();
        if let Some((t, upper, [breaks, starts])) = (x.class == Class::Json).then(|| letters::read(&x)).flatten() {
            self.pack_block(Input { data: &t, breaks: &breaks, starts: &starts, ..x }, out, crew)?; self.raw.clear(); letters::print(&t, upper, x.data.len(), &mut self.raw);
            if self.raw == x.data {
                let mut head = vec![]; vint(&mut head, t.len() as u64); head.push(upper as u8); let n = head.len() as u8; head.splice(0..0, [out[0] + 1, letters::ID, n]); out.splice(0..1, head);
                // a few names again and again may not be worth it: a small block is packed both ways
                if x.data.len() <= SAMPLE { let mut o = vec![]; self.pack_block(x, &mut o, crew)?; if o.len() <= out.len() { *out = o } } return Ok(())
            }
            debug_assert!(false, "codes did not come back the same"); out.clear()
        }
        self.pack_block(x, out, crew)
    }
    fn pack_block(&mut self, x: Input, out: &mut Vec<u8>, crew: &dyn Crew) -> Result<()> {
        if let Some(step) = t::step_for(x.class, self.backend.context()) {
            #[cfg(feature = "experimental")] if std::env::var_os("GLASS_TRUTH").is_some() { self.truth(x, step)? }
            let (class, least) = match self.choose(x, step)? { Choice::Cut(sure) => return self.pack_cut(x, sure, out, crew), Choice::Plain => return self.plain(x, out, false), Choice::Split(c) => (c, None), Choice::Both(c, least) => (c, Some(least)) };
            std::mem::swap(&mut self.s.stage, &mut self.tmp); let mut encode = |class| step.encode_with(Input { class, ..x }, &mut self.s, &mut self.streams, crew);
            let shaped = encode(class) || class != x.class && encode(x.class); std::mem::swap(&mut self.s.stage, &mut self.tmp);
            if shaped {
                let both = least.is_some() && self.backend.thorough();
                out.extend_from_slice(&[1, self.streams.step, 0]); if self.put_streams(out, both.then_some(x.data), crew)? { out.clear(); return self.plain(x, out, true) }
                if let (Some(least), false) = (least, both) {
                    self.tmp.clear(); self.codec.compress(x.data, &mut self.tmp)?;
                    let plain = self.tmp.len(); let small = self.streams.special && out.len() * 100 > plain * (100 - SPECIAL); // then it stays only if the block is split without these columns, too
                    if plain < out.len() + out.len() * least / 100 || small && self.without(x, class)?.is_none_or(|n| plain < n + n * least / 100) { out.clear(); return self.plain(x, out, true) }
                }
                if self.check(x, out) { return Ok(()) }
            }
        }
        self.plain(x, out, false)
    }

    /// All lines whole, with values cut out.
    fn pack_cut(&mut self, x: Input, sure: bool, out: &mut Vec<u8>, crew: &dyn Crew) -> Result<()> {
        if t::cuts(self.backend.context()).encode(x, &mut self.s, &mut self.streams) {
            out.extend_from_slice(&[1, self.streams.step, 0]); if self.put_streams(out, self.backend.thorough().then_some(x.data), crew)? { out.clear(); return self.plain(x, out, true) }
            if !sure { self.tmp.clear(); self.codec.compress(x.data, &mut self.tmp)?; if out.len() * 100 > self.tmp.len() * (100 - SPECIAL) { out.clear(); return self.plain(x, out, true) } }
            if self.check(x, out) { return Ok(()) }
        }
        self.plain(x, out, false)
    }
    /// Does the transformed block come back? If not, `out` is cleared: never lose data to a transform bug.
    fn check(&mut self, x: Input, out: &mut Vec<u8>) -> bool {
        let mut raw = std::mem::take(&mut self.raw); raw.clear(); let ok = self.unpack(out, x.data.len(), &mut raw).is_ok() && raw == x.data; self.raw = raw;
        if ok { self.shaped += x.data.len() as u64 } else { debug_assert!(false, "a transformed block did not come back the same"); out.clear() } ok
    }
    /// Without a transform. `ready`: the compressed bytes are already in `tmp`.
    fn plain(&mut self, x: Input, out: &mut Vec<u8>, ready: bool) -> Result<()> {
        out.push(0); vint(out, 1);
        if !ready { self.tmp.clear() }
        // What is not text is often packed already. zstd, lz4 and `small` see that by themselves; for the others a sample tells it.
        let noise = x.class == Class::Binary && matches!(self.backend.kind, Kind::Xz | Kind::Command(_)) && x.data.len() > SAMPLE * 2 && {
            self.take_sample(&x); self.codec.compress(&self.sample, &mut self.tmp)?; let n = self.tmp.len(); self.tmp.clear(); n * 100 > self.sample.len() * NOISE };
        if !ready && !noise { self.codec.compress(x.data, &mut self.tmp)? }
        if x.class != Class::Binary || !noise && self.tmp.len() < x.data.len() {
            self.dec.clear(); let r = self.codec.decompress(&self.tmp, x.data.len(), &mut self.dec);
            if let Err(e) = r { if e.code != "damaged" { return Err(e) } self.dec.clear() }
            if self.dec != x.data { return Err(Error::new("backend", "the backend did not return the bytes it was given")) }
        }
        let body = if self.tmp.is_empty() || self.tmp.len() >= x.data.len() { x.data } else { &self.tmp };
        vint(out, body.len() as u64); vint(out, x.data.len() as u64); out.extend_from_slice(body);
        Ok(())
    }

    /// Appends the `raw_len` bytes of a packed block to `out`.
    pub fn unpack(&mut self, b: &[u8], raw_len: usize, out: &mut Vec<u8>) -> Result<()> { self.unpack_if(b, raw_len, out, &|_| true).map(|_| ()) }
    /// The same; but if the block is stored with letters, `f` sees that text first, and may say that no line in it is needed. Then the answer is false, and `out` gets only the first line and what is after the last line end.
    pub fn unpack_if(&mut self, b: &[u8], raw_len: usize, out: &mut Vec<u8>, f: &dyn Fn(&[u8]) -> bool) -> Result<bool> {
        if raw_len > self.block { return Err(corrupt("block size")) }
        let Head { letters, step, parts } = parse(b, self.block)?; let Some((n, upper)) = letters else { return self.join(step, parts, raw_len, out).map(|_| true) };
        let mut t = std::mem::take(&mut self.text); t.clear(); let r = self.join(step, parts, n, &mut t).and_then(|_| {
            let start = out.len(); if !f(&t) { let a = memchr::memchr(b'\n', &t).map_or(0, |k| k + 1); let z = memchr::memrchr(b'\n', &t).map_or(0, |k| k + 1); letters::print(&t[..a], upper, raw_len, out); letters::print(&t[z.max(a)..], upper, raw_len, out); return Ok(false) }
            room(out, raw_len); letters::print(&t, upper, raw_len, out); if out.len() - start == raw_len { Ok(true) } else { Err(corrupt("block length")) }
        }); self.text = t; r
    }
    fn join(&mut self, step: Option<&'static dyn t::Step>, parts: Vec<(&[u8], usize)>, raw_len: usize, out: &mut Vec<u8>) -> Result<()> {
        let start = out.len(); room(out, raw_len);
        match step {
            None => for &(x, r) in &parts { if x.len() == r { out.extend_from_slice(x) } else { self.codec.decompress(x, r, out)? } },
            Some(step) => {
                let all = parts.iter().map(|z| z.1).sum(); self.dec.clear(); room(&mut self.dec, all); let full = self.dec.capacity();
                for (i, &(x, r)) in parts.iter().enumerate() {
                    if x.len() == r { self.dec.extend_from_slice(x); continue }
                    // SAFETY: the context lies in the part of `dec` already written. The call only appends, within the room reserved above, so
                    // the bytes neither move nor change.
                    let context: &[u8] = if i == t::lines::TEXTS && content(step.id()) { unsafe { std::slice::from_raw_parts(self.dec.as_ptr(), parts[0].1) } } else { &[] };
                    self.codec.decompress_stream(context, x, r, &mut self.dec)?;
                }
                debug_assert_eq!(full, self.dec.capacity());
                let mut at = 0; let v: Vec<&[u8]> = parts.iter().map(|z| { at += z.1; &self.dec[at - z.1..at] }).collect();
                step.decode(&v, raw_len, &mut self.s, out)?;
            }
        }
        if out.len() - start != raw_len { return Err(corrupt("block length")) }
        Ok(())
    }

    /// The streams of a transformed block, each unpacked when first asked for. None: the block is plain, or has too many columns to look at it so.
    pub fn open<'a>(&'a mut self, b: &'a [u8]) -> Result<Option<Parts<'a>>> {
        let Head { letters, step, parts } = parse(b, self.block)?;
        let Some(s) = step.filter(|s| s.id() < t::lines::WHOLE) else { return Ok(None) };
        let p = Parts { letters: letters.map(|l| l.1), block: self.block, content: content(s.id()), shared: s.id() >= t::lines::SHARED, cells: parts.iter().map(|_| OnceCell::new()).collect(), parts, codec: RefCell::new(&mut *self.codec), pool: RefCell::new(&mut self.pool) };
        Ok(if t::lines::too_wide(p.get(0)?, self.block)? { None } else { Some(p) })
    }
}

/// Makes room for `n` bytes more, all of which will be written.
fn room(v: &mut Vec<u8>, n: usize) { if v.capacity() - v.len() < n { v.reserve_exact(crate::mem::whole(n)); crate::mem::dense(v) } }
/// The head of a packed block: the length of its text with letters and whether the codes have capitals, its step, and its streams (packed bytes, raw length).
struct Head<'a> { letters: Option<(usize, bool)>, step: Option<&'static dyn t::Step>, parts: Vec<(&'a [u8], usize)> }
fn parse(b: &[u8], block: usize) -> Result<Head<'_>> {
    let mut c = Cur(b); let (mut letters, mut step) = (None, None); let most = max_encoded(block);
    let n = c.below(16)?; let newer = || Error::new("newer", "the archive chains steps in a way this glasspack does not know").fix("update glasspack"); if n > 2 { return Err(newer()) }
    for i in 0..n {
        let id = c.u8()?; let k = c.below(c.0.len())?; let mut x = Cur(c.take(k)?);
        if id == letters::ID && i == 0 { letters = Some((x.below(block)?, x.u8()? == 1)) } else if i + 1 == n { step = Some(t::step(id)?) } else { return Err(newer()) }
    }
    if n == 2 && letters.is_none() { return Err(newer()) }
    let n = c.below(c.0.len())?; let mut sizes = Vec::with_capacity(n); let mut total = 0;
    for _ in 0..n { let (p, r) = (c.below(most * 2)?, c.below(most)?); total += r; sizes.push((p, r)) }
    if total > most { return Err(corrupt("stream sizes")) }
    Ok(Head { letters, step, parts: sizes.into_iter().map(|(p, r)| Ok((c.take(p)?, r))).collect::<Result<_>>()? })
}

/// Is it a step that orders its columns by content?
fn content(step: u8) -> bool { matches!(step, t::lines::CONTENT | t::lines::SHARED_CONTENT | t::lines::WHOLE_CONTENT) }
/// `letters`: its text has letters instead of codes; do these have capitals? `content`: the streams are those of step 2 or 4; `shared`: of step 3 or 4.
pub struct Parts<'a> { pub letters: Option<bool>, pub block: usize, pub content: bool, pub shared: bool, parts: Vec<(&'a [u8], usize)>, cells: Vec<OnceCell<Vec<u8>>>, codec: RefCell<&'a mut dyn Codec>, pool: RefCell<&'a mut Vec<Vec<u8>>> }

impl Parts<'_> {
    /// Keeps the buffers for the next block.
    pub fn done(self) { let mut p = self.pool.borrow_mut(); for c in self.cells { if let Some(mut v) = c.into_inner() { if p.len() < 16 && v.capacity() <= 1 << 20 { v.clear(); p.push(v) } } } }
    pub fn get(&self, i: usize) -> Result<&[u8]> {
        let &(x, r) = self.parts.get(i).ok_or_else(|| corrupt("missing stream"))?;
        if x.len() == r { return Ok(x) }
        if self.cells[i].get().is_none() { let mut v = self.pool.borrow_mut().pop().unwrap_or_default(); let context = if self.content && i == t::lines::TEXTS { self.get(0)? } else { &[] }; self.codec.borrow_mut().decompress_stream(context, x, r, &mut v)?; let _ = self.cells[i].set(v); }
        Ok(self.cells[i].get().unwrap())
    }
}
