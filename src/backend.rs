//! Backends: existing compressors behind one small interface.
use crate::{config, text, format::Named, transform::{max_encoded, BLOCK, MAX_BLOCK}, util::*};
use lzma_sys as xz;
use std::{ffi::c_void, io::{Read, Write}, process::{Command, Stdio}, ptr, sync::Arc};
use zstd::zstd_safe::{self as z, zstd_sys as sys};

#[derive(Clone, Debug, PartialEq)]
/// `Small`: for every stream the smallest of several compressors (`Small` below).
pub enum Kind { Store, Zstd, Xz, Lz4, Small, Command(Arc<Cmd>) }
/// `text`: what follows `cmd:`, as the user's config and the archive have it.
#[derive(Debug, PartialEq)]
pub struct Cmd { pub text: String, pub pack: Vec<String>, pub unpack: Vec<String> }
/// `block`: bytes of input in one block.
#[derive(Clone, Debug, PartialEq)]
pub struct Backend { pub kind: Kind, pub level: i32, pub block: usize }

/// One thread's compressor state. All calls append to `dst`.
pub trait Codec: Send {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()>;
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()>;
    /// For a stream of a transformed block, where one part may look unlike the next. `context`: bytes that the reader will have, too.
    /// Most backends cannot use them (`Backend::context`). `split`: look for places inside the stream where the content changes.
    fn compress_stream(&mut self, _context: &[u8], src: &[u8], _split: bool, dst: &mut Vec<u8>) -> Result<()> { self.compress(src, dst) }
    fn decompress_stream(&mut self, _context: &[u8], src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> { self.decompress(src, raw_len, dst) }
}

impl Backend {
    /// `zstd`, `zstd:19`, `xz:6`, `lz4`, `store`, `small` or `cmd:brotli -q 9`
    pub fn parse(s: &str) -> Result<Backend> {
        let bad = |m: String| Error::new("backend", m).fix("use zstd:LEVEL (1 to 19), xz:LEVEL (0 to 6), small, lz4, store, or 'cmd:PROGRAM OPTIONS' for a command that your config names");
        let (name, level) = match s.split_once(':') { Some((n, l)) => (n, Some(l)), None => (s, None) };
        if name == "cmd" { let c = config::command(level.unwrap_or(""))?; return Ok(Backend { kind: Kind::Command(c), level: 0, block: BLOCK * 2 }) }
        let (kind, usual, levels) = match name { "zstd" => (Kind::Zstd, 9, 1..=19), "xz" => (Kind::Xz, 6, 0..=6), "lz4" => (Kind::Lz4, 0, 0..=0), "small" => (Kind::Small, 0, 0..=0), "store" => (Kind::Store, 0, 0..=0), _ => return Err(bad(format!("unknown backend '{name}'"))) };
        let level = match level {
            None => usual,
            // The levels above these are the same but for looking back further than a block, up to 128 MiB: a plain tar would come out smaller.
            Some(l) if l.parse().is_ok_and(|n: i32| (name == "zstd" && (20..=22).contains(&n)) || (name == "xz" && (7..=9).contains(&n))) => return Err(bad(format!("{name}:{l} gains nothing here: it only looks back further than the blocks of an archive reach"))),
            Some(l) if levels.end() > &0 => l.parse().ok().filter(|l| levels.contains(l)).ok_or_else(|| bad(format!("bad level '{l}' for {name}")))?,
            Some(_) => return Err(bad(format!("{name} has no levels"))),
        };
        // compressors that look back further than a usual block would lose to themselves on a plain tar
        let block = match (&kind, level) { (Kind::Zstd, 17..) => BLOCK * 4, (Kind::Xz, 5..) | (Kind::Small, _) => BLOCK * 2, _ => BLOCK };
        #[cfg(feature = "experimental")] let block = std::env::var("GLASS_BLOCK").ok().and_then(|v| v.parse::<usize>().ok()).map_or(block, |m| m << 20);
        Ok(Backend { block, kind, level })
    }
    /// A backend that an archive names, with the block size it was used with.
    pub fn of_archive(n: &Named) -> Result<Backend> { debug_assert!(n.block <= MAX_BLOCK); Ok(Backend { block: n.block, ..Self::parse(&n.name).map_err(|e| if e.code == "backend" { crate::format::newer(&format!("the archive is packed with '{}'", n.name.escape_debug())) } else { e })? }) }
    pub fn name(&self) -> String { match &self.kind { Kind::Zstd => format!("zstd:{}", self.level), Kind::Xz => format!("xz:{}", self.level), Kind::Lz4 => "lz4".into(), Kind::Store => "store".into(), Kind::Small => "small".into(), Kind::Command(c) => format!("cmd:{}", c.text) } }
    /// The index is always packed with zstd, so that listing is fast and never runs a command.
    pub fn for_index(&self) -> Backend { let level = match self.kind { Kind::Zstd => self.level, Kind::Lz4 | Kind::Store => 3, _ => 19 }; Backend { kind: Kind::Zstd, level, block: BLOCK } }
    /// The same for the main backend of an archive, which may be a command that is not allowed here.
    pub fn for_index_of(n: &Named) -> Backend { Self::parse(&n.name).map_or(Backend { kind: Kind::Zstd, level: 19, block: BLOCK }, |b| b.for_index()) }

    /// Can one stream be the context of another? Then the streams of a block are ordered by content (`transform::step_for`).
    pub fn context(&self) -> bool { matches!(self.kind, Kind::Zstd | Kind::Small) }
    /// Is it there for speed (`--fast`, lz4)? Then a table is not tried as a log, and one with long lines not in full.
    pub fn hasty(&self) -> bool { matches!(self.kind, Kind::Lz4 | Kind::Store) || matches!(self.kind, Kind::Zstd) && self.level <= 3 }
    /// Made for size: a block is packed in full with and without the transform, whatever a sample says.
    pub fn thorough(&self) -> bool { self.kind == Kind::Small }
    /// Fast enough that packing is held up by what one thread does alone, not by the compressor.
    pub fn light(&self) -> bool { match self.kind { Kind::Zstd => self.level <= 12, Kind::Lz4 | Kind::Store => true, Kind::Xz | Kind::Small | Kind::Command(_) => false } }

    /// Unpacks so fast, whatever the level, that memory is what holds many threads up.
    pub fn quick(&self) -> bool { !matches!(self.kind, Kind::Xz | Kind::Small | Kind::Command(_)) }

    pub fn codec(&self) -> Result<Box<dyn Codec>> {
        Ok(match &self.kind {
            Kind::Zstd => Box::new(Zstd::new(self.level)), Kind::Small => Box::new(Small::new()),
            Kind::Xz => Box::new(Xz(self.level as u32)), Kind::Lz4 => Box::new(Lz4), Kind::Store => Box::new(Store), Kind::Command(c) => Box::new(c.clone()),
        })
    }
    /// Upper bound on one thread's compressor + decompressor memory. A command is a program of its own and not counted.
    pub fn memory(&self) -> usize { let n = max_encoded(self.block); match self.kind {
        Kind::Small => { let of = |kind, level| Backend { kind, level, block: self.block }.memory(); of(Kind::Zstd, ZSTD) + of(Kind::Xz, XZ).max(text::memory(n).0) + n + n / 64 } // xz and the text coder work one after the other
        // Smaller inputs can select different parameters, so take the largest over all sizes.
        Kind::Zstd => {
            let one = |n: usize| unsafe { sys::ZSTD_estimateCCtxSize_usingCParams(sys::ZSTD_getCParams(self.level, n as u64, 0)) };
            let mut m = 0; let mut s = 1024; while s < n { m = m.max(one(s)); s *= 2 }
            // a context: its description for the decompressor. The sizes above cover it, since context and stream together are not longer than `n`.
            m.max(one(n)) + unsafe { sys::ZSTD_estimateDDictSize(0, sys::ZSTD_dictLoadMethod_e::ZSTD_dlm_byRef) } + unsafe { sys::ZSTD_estimateDCtxSize() }
        }
        Kind::Xz => filter(self.level as u32, n, |f| unsafe { xz::lzma_raw_encoder_memusage(f).saturating_add(xz::lzma_raw_decoder_memusage(f)) } as usize) + (1 << 20),
        Kind::Lz4 => 1 << 20, Kind::Store => 0, Kind::Command(_) => 1 << 20,
    } }
    /// The same for a decompressor alone.
    pub fn read_memory(&self) -> usize { match self.kind {
        Kind::Small => { let of = |kind| Backend { kind, level: 0, block: self.block }.read_memory(); of(Kind::Zstd) + of(Kind::Xz).max(text::memory(max_encoded(self.block)).1) }
        Kind::Zstd => unsafe { sys::ZSTD_estimateDCtxSize() + sys::ZSTD_estimateDDictSize(0, sys::ZSTD_dictLoadMethod_e::ZSTD_dlm_byRef) }, Kind::Xz => filter(0, max_encoded(self.block), |f| unsafe { xz::lzma_raw_decoder_memusage(f) } as usize) + (1 << 20), _ => 1 << 20,
    } }
}

struct Store;
impl Codec for Store {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()> { dst.extend_from_slice(src); Ok(()) }
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> { if src.len() != raw_len { return Err(corrupt("stored data")) } dst.extend_from_slice(src); Ok(()) }
}

struct Lz4;
impl Codec for Lz4 {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()> {
        let at = dst.len(); dst.resize(at + lz4_flex::block::get_maximum_output_size(src.len()), 0);
        let n = lz4_flex::block::compress_into(src, &mut dst[at..]).map_err(|e| Error::new("backend", format!("lz4: {e}")))?; dst.truncate(at + n); Ok(())
    }
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> {
        let at = dst.len(); dst.resize(at + raw_len, 0);
        match lz4_flex::block::decompress_into(src, &mut dst[at..]) { Ok(n) if n == raw_len => Ok(()), _ => { dst.truncate(at); Err(corrupt("compressed data")) } }
    }
}

/// Raw LZMA2: the archive has its own checksums, and the .xz frame would cost 60 bytes per stream.
struct Xz(u32);
extern "C" fn xz_alloc(_: *mut c_void, n: usize, size: usize) -> *mut c_void { match n.checked_mul(size) { Some(n) => unsafe { crate::mem::c_alloc(ptr::null_mut(), n) }, None => ptr::null_mut() } }
extern "C" fn xz_free(_: *mut c_void, p: *mut c_void) { unsafe { crate::mem::c_free(ptr::null_mut(), p) } }
const XZ_MEMORY: xz::lzma_allocator = xz::lzma_allocator { alloc: Some(xz_alloc), free: Some(xz_free), opaque: ptr::null_mut() };
/// Calls `f` with the settings of a level for `n` bytes of input. The window need not be larger than the input, which also saves memory.
fn filter<T>(level: u32, n: usize, f: impl FnOnce(*const xz::lzma_filter) -> T) -> T {
    unsafe {
        let mut o: xz::lzma_options_lzma = std::mem::zeroed(); xz::lzma_lzma_preset(&mut o, level); o.dict_size = (n as u32).clamp(4096, o.dict_size.max(4096));
        let v = [xz::lzma_filter { id: xz::LZMA_FILTER_LZMA2, options: (&mut o as *mut xz::lzma_options_lzma).cast() }, xz::lzma_filter { id: xz::LZMA_VLI_UNKNOWN, options: ptr::null_mut() }];
        f(v.as_ptr())
    }
}
fn xz_result(r: xz::lzma_ret) -> Result<()> { match r { xz::LZMA_OK => Ok(()), xz::LZMA_MEM_ERROR => Err(Error::new("memory", "not enough memory for xz")), r => Err(Error::new("backend", format!("xz: error {}", r as u32))) } }
impl Codec for Xz {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()> {
        dst.reserve(src.len() + src.len() / 1024 + 1024); // LZMA2 stores what does not shrink, with 3 bytes per 64 KiB
        let to = dst.spare_capacity_mut(); let mut n = 0;
        xz_result(filter(self.0, src.len(), |f| unsafe { xz::lzma_raw_buffer_encode(f, &XZ_MEMORY, src.as_ptr(), src.len(), to.as_mut_ptr().cast(), &mut n, to.len()) }))?;
        unsafe { dst.set_len(dst.len() + n) } Ok(()) // xz has written these n bytes
    }
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> {
        dst.reserve(raw_len); let to = dst.spare_capacity_mut(); let (mut i, mut n) = (0, 0);
        // The window never reaches back before the start, so the length is enough whatever the level was.
        let r = filter(9, raw_len, |f| unsafe { xz::lzma_raw_buffer_decode(f, &XZ_MEMORY, src.as_ptr(), &mut i, src.len(), to.as_mut_ptr().cast(), &mut n, raw_len) });
        if r == xz::LZMA_MEM_ERROR { return xz_result(r) }
        if r != xz::LZMA_OK || n != raw_len || i != src.len() { return Err(corrupt("compressed data")) }
        unsafe { dst.set_len(dst.len() + n) } Ok(()) // xz has written these n bytes
    }
}

impl Codec for Arc<Cmd> {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()> { run(&self.pack, src, src.len() * 2 + (64 << 10), dst) }
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> {
        let at = dst.len(); run(&self.unpack, src, raw_len, dst)?;
        if dst.len() - at != raw_len { return Err(corrupt("compressed data")) } Ok(())
    }
}
/// Sends `src` through a command. More than `most` bytes of output is an error.
fn run(c: &[String], src: &[u8], most: usize, dst: &mut Vec<u8>) -> Result<()> {
    let fail = |m: String| Error::new("command", format!("'{}' {m}", c.join(" "))).fix("try the command by hand: it must read stdin and write stdout");
    let mut p = Command::new(&c[0]).args(&c[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| fail(format!("did not start: {e}")))?;
    let (mut to, from, at) = (p.stdin.take().unwrap(), p.stdout.take().unwrap(), dst.len()); dst.reserve(most.min(src.len().max(4096)));
    let read = std::thread::scope(|s| {
        s.spawn(move || {
            // a command that stops reading must give an error here, not end glasspack
            unsafe { let mut set: libc::sigset_t = std::mem::zeroed(); libc::sigemptyset(&mut set); libc::sigaddset(&mut set, libc::SIGPIPE); libc::pthread_sigmask(libc::SIG_BLOCK, &set, ptr::null_mut()); }
            let _ = to.write_all(src); // too few bytes sent shows in what comes back
        });
        let r = from.take(most as u64 + 1).read_to_end(dst); // the pipe closes here, so the writer always ends
        if r.is_err() || dst.len() - at > most { let _ = p.kill(); } r
    });
    let end = p.wait()?; read?;
    if dst.len() - at > most { dst.truncate(at); return Err(fail("gave more output than expected".into())) }
    if !end.success() { return Err(fail(format!("failed ({end})"))) }
    Ok(())
}

/// A window that reaches from the end of any stream to the start of its context; zstd lowers it to what the lengths need.
const WINDOW: i32 = 25;
struct Zstd { level: i32, c: *mut sys::ZSTD_CCtx, d: *mut sys::ZSTD_DCtx }
unsafe impl Send for Zstd {} // the contexts belong to this value alone
impl Drop for Zstd { fn drop(&mut self) { unsafe { sys::ZSTD_freeCCtx(self.c); sys::ZSTD_freeDCtx(self.d); } } }
fn memory() -> sys::ZSTD_customMem { sys::ZSTD_customMem { customAlloc: Some(crate::mem::c_alloc), customFree: Some(crate::mem::c_free), opaque: std::ptr::null_mut() } }
fn result(n: usize) -> Result<usize> {
    if unsafe { sys::ZSTD_isError(n) } == 0 { Ok(n) } else { Err(Error::new("backend", format!("zstd: {}", z::get_error_name(n)))) }
}
impl Zstd {
    fn new(level: i32) -> Zstd { Zstd { level, c: ptr::null_mut(), d: ptr::null_mut() } }
    fn packer(&mut self) -> Result<*mut sys::ZSTD_CCtx> {
        if self.c.is_null() { self.c = unsafe { sys::ZSTD_createCCtx_advanced(memory()) }; if self.c.is_null() { return Err(Error::new("memory", "not enough memory for zstd")) } } Ok(self.c)
    }
    fn unpacker(&mut self) -> Result<*mut sys::ZSTD_DCtx> {
        if self.d.is_null() { self.d = unsafe { sys::ZSTD_createDCtx_advanced(memory()) }; if self.d.is_null() { return Err(Error::new("memory", "not enough memory for zstd")) } } Ok(self.d)
    }
}
impl Codec for Zstd {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()> {
        let c = self.packer()?; dst.reserve(z::compress_bound(src.len())); let to = dst.spare_capacity_mut();
        unsafe {
            let n = result(sys::ZSTD_compressCCtx(c, to.as_mut_ptr().cast(), to.len(), src.as_ptr().cast(), src.len(), self.level))?;
            dst.set_len(dst.len() + n); // zstd has written these n bytes
        }
        Ok(())
    }
    fn compress_stream(&mut self, context: &[u8], src: &[u8], split: bool, dst: &mut Vec<u8>) -> Result<()> {
        use sys::ZSTD_cParameter as P;
        let c = self.packer()?; dst.reserve(z::compress_bound(src.len())); let to = dst.spare_capacity_mut();
        unsafe {
            result(sys::ZSTD_CCtx_reset(c, sys::ZSTD_ResetDirective::ZSTD_reset_session_and_parameters))?;
            result(sys::ZSTD_CCtx_setParameter(c, P::ZSTD_c_compressionLevel, self.level))?;
            // ZSTD_c_splitAfterSequences: a new block, with codes of its own, where the content changes
            if split { result(sys::ZSTD_CCtx_setParameter(c, P::ZSTD_c_experimentalParam13, sys::ZSTD_ParamSwitch_e::ZSTD_ps_enable as i32))?; }
            if !context.is_empty() {
                result(sys::ZSTD_CCtx_setParameter(c, P::ZSTD_c_windowLog, WINDOW))?;
                result(sys::ZSTD_CCtx_refPrefix(c, context.as_ptr().cast(), context.len()))?; // for the next call only
            }
            let n = result(sys::ZSTD_compress2(c, to.as_mut_ptr().cast(), to.len(), src.as_ptr().cast(), src.len()))?;
            dst.set_len(dst.len() + n); // zstd has written these n bytes
        }
        Ok(())
    }
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> { self.decompress_stream(&[], src, raw_len, dst) }
    fn decompress_stream(&mut self, context: &[u8], src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> {
        let d = self.unpacker()?; dst.reserve(raw_len); let to = dst.spare_capacity_mut();
        unsafe {
            if !context.is_empty() { result(sys::ZSTD_DCtx_refPrefix(d, context.as_ptr().cast(), context.len()))?; } // for the next call only
            match result(sys::ZSTD_decompressDCtx(d, to.as_mut_ptr().cast(), raw_len, src.as_ptr().cast(), src.len())) {
                Ok(n) if n == raw_len => dst.set_len(dst.len() + n), // zstd has written these n bytes
                _ => return Err(corrupt("compressed data")),
            }
        }
        Ok(())
    }
}

/// The level `--small`. Every packed stream begins with one byte, its coder; the smallest result is kept.
struct Small { zstd: Zstd, xz: Xz, other: Vec<u8> }
const ZSTD: i32 = 9;
const XZ: i32 = 6;
const BY_ZSTD: u8 = 1;
const BY_XZ: u8 = 2;
// 3 is `text::ID`
/// A stream this long that zstd shortens by less than 1/64 is digits or keys without a pattern: the others would look at it for seconds and find nothing.
const NOISE: usize = 256 << 10;
impl Small { fn new() -> Small { Small { zstd: Zstd::new(ZSTD), xz: Xz(XZ as u32), other: vec![] } } }
impl Codec for Small {
    fn compress(&mut self, src: &[u8], dst: &mut Vec<u8>) -> Result<()> { self.compress_stream(&[], src, false, dst) }
    fn decompress(&mut self, src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> { self.decompress_stream(&[], src, raw_len, dst) }
    fn compress_stream(&mut self, context: &[u8], src: &[u8], split: bool, dst: &mut Vec<u8>) -> Result<()> {
        let at = dst.len(); dst.push(BY_ZSTD); self.zstd.compress_stream(context, src, split, dst)?; let zstd = dst.len() - at - 1;
        if src.len() >= NOISE && zstd + src.len() / 64 > src.len() { return Ok(()) }
        let mut keep = |id: u8, new: &[u8]| { let better = new.len() < dst.len() - at - 1; if better { dst.truncate(at); dst.push(id); dst.extend_from_slice(new) } };
        let mut text = usize::MAX; if src.len() <= text::MAX { self.other.clear(); text::pack(src, &mut self.other)?; text = self.other.len(); keep(text::ID, &self.other) }
        // xz takes ten times as long as the text coder, and never wins where that one is far ahead of zstd
        if text > zstd / 5 * 4 { self.other.clear(); self.xz.compress(src, &mut self.other)?; keep(BY_XZ, &self.other) } Ok(())
    }
    fn decompress_stream(&mut self, context: &[u8], src: &[u8], raw_len: usize, dst: &mut Vec<u8>) -> Result<()> {
        let Some((&id, src)) = src.split_first() else { return Err(corrupt("compressed data")) };
        match id {
            BY_ZSTD => self.zstd.decompress_stream(context, src, raw_len, dst), BY_XZ => self.xz.decompress(src, raw_len, dst), text::ID => text::unpack(src, raw_len, dst),
            _ => Err(Error::new("newer", format!("the archive uses compressor number {id}, which this glasspack does not know")).fix("update glasspack")),
        }
    }
}
