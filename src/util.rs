//! Errors and checked byte-level reading and writing.
use std::{ffi::OsString, fmt, io, path::Path};

/// Every error has a fixed code (for scripts), a message, and where possible a way out, in words and as a command.
#[derive(Debug)]
pub struct Error { pub code: &'static str, pub msg: String, pub fix: Option<String>, pub run: Option<Run> }
/// The command that was typed, made right. `Swap`: with the second word in the place of the first. `Words`: what stands after `glass`.
#[derive(Debug, Clone)]
pub enum Run { Swap(OsString, OsString), Words(Vec<OsString>) }
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Self { Error { code, msg: msg.into(), fix: None, run: None } }
    pub fn fix(mut self, fix: impl Into<String>) -> Self { self.fix = Some(fix.into()); self.run = None; self }
    pub fn run(mut self, r: impl Into<Option<Run>>) -> Self { self.run = r.into(); self }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code, self.msg)?;
        if let Some(x) = &self.fix { write!(f, "\n  fix: {x}")? }
        Ok(())
    }
}
/// A pipe that nobody reads any more can only be the standard output here: what reads from other programs, and writes to them, looks at its errors itself.
impl From<io::Error> for Error { fn from(e: io::Error) -> Self { if e.kind() == io::ErrorKind::BrokenPipe { crate::os::nobody_reads() } Error::new("io", e.to_string()) } }
/// Byte order mark, as Windows programs write it at the start of a file. It is no part of the first line.
pub const BOM: &[u8] = "\u{feff}".as_bytes();
pub fn io_at(p: &Path) -> impl Fn(io::Error) -> Error + '_ { move |e| Error::new("io", format!("{}: {e}", p.display())) }
/// A path as it can be pasted into a shell.
pub fn shell(p: &Path) -> String {
    crate::os::quote(&p.to_string_lossy())
}
/// The same for a file on the disk: one that begins with `-` must not be taken for an option.
pub fn on_disk(p: &Path) -> String { if p.as_os_str().as_encoded_bytes().starts_with(b"-") { { let mut o = std::ffi::OsString::from("./"); o.push(p); shell(Path::new(&o)) } } else { shell(p) } }
/// A path that the user gave for a new file or folder: could the system take its last part for something else, such as a device?
pub fn no_file(p: &Path) -> Result<()> { let Some(n) = p.file_name() else { return Ok(()) }; crate::os::path_of(n.as_encoded_bytes()).map(|_| ()).map_err(|why| Error::new("name", format!("{}: {why}", p.display())).fix("choose another name with -o")) }
/// The name most like `s`: the same but for case, or with one or two letters wrong, missing, added or swapped (one in short names).
pub fn closest<'a>(s: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let low = |s: &str| s.to_lowercase().chars().take(100).collect::<Vec<char>>(); let a = low(s);
    let far = |b: &[char]| { // edit distance, a swap of neighbours counting once
        let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1]; for i in 0..=a.len() { d[i][0] = i } for j in 0..=b.len() { d[0][j] = j }
        for i in 1..=a.len() { for j in 1..=b.len() {
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1) }
        } } d[a.len()][b.len()]
    };
    let most = if a.len() < 3 { 0 } else if a.len() < 6 { 1 } else { 2 };
    names.into_iter().filter(|n| n.chars().count().abs_diff(a.len()) <= most).map(|n| (far(&low(n)), n)).filter(|x| x.0 <= most).min_by_key(|x| x.0).map(|x| x.1)
}
/// `1 file`, `2 files`
pub fn count(n: u64, what: &str) -> String { format!("{n} {what}{}", if n == 1 { "" } else { "s" }) }
/// Control characters, and the signs that turn the direction of the text: with them a name can look like another. The letters of languages that are written from right to left need none of these.
pub fn harmful(c: char) -> bool { c.is_control() || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') }
/// A name for the screen: there such characters could do anything. What is no UTF-8 stays, but for the bytes that are control characters in older encodings.
pub fn printable(p: &[u8], tty: bool) -> std::borrow::Cow<'_, [u8]> {
    if !tty || !p.iter().any(|&c| c < 32 || c >= 127) { return p.into() } let mut o = Vec::with_capacity(p.len());
    for x in p.utf8_chunks() { let mut at = 0; for (i, c) in x.valid().match_indices(harmful) { o.extend_from_slice(&x.valid().as_bytes()[at..i]); o.push(b'?'); at = i + c.len() } o.extend_from_slice(&x.valid().as_bytes()[at..]); o.extend(x.invalid().iter().map(|&c| if c < 0xa0 { b'?' } else { c })) } o.into()
}
/// Text of a message, in which these characters are written out: a file name must not begin a line of its own, such as `run: ...`. `lines`: but line ends stay.
pub fn plainly(s: &str, lines: bool) -> std::borrow::Cow<'_, str> {
    let odd = |c: char| harmful(c) && !(lines && c == '\n'); if !s.contains(odd) { return s.into() }
    s.chars().fold(String::with_capacity(s.len() + 8), |mut t, c| { match c { c if !odd(c) => t.push(c), '\n' | '\r' | '\t' => t.extend(c.escape_default()), c if c.is_ascii() => t += &format!("\\x{:02x}", c as u32), c => t.extend(c.escape_default()) } t }).into()
}
pub fn corrupt(what: &str) -> Error { Error::new("damaged", format!("the archive is damaged ({what})")) }

pub fn vint(o: &mut Vec<u8>, mut x: u64) { while x >= 128 { o.push(x as u8 | 128); x >>= 7 } o.push(x as u8) }
#[inline] pub fn zig(x: i64) -> u64 { ((x << 1) ^ (x >> 63)) as u64 }
#[inline] pub fn unzig(x: u64) -> i64 { (x >> 1) as i64 ^ -((x & 1) as i64) }

/// Has `n` threads do `work`, and waits for them; None: one that panicked. The system may allow fewer: then those must do, or this one alone.
pub fn team<T: Send>(n: usize, work: impl Fn() -> T + Sync) -> Vec<Option<T>> {
    std::thread::scope(|s| {
        let h: Vec<_> = (0..n).map_while(|_| std::thread::Builder::new().spawn_scoped(s, &work).ok()).collect();
        if h.is_empty() { return vec![std::panic::catch_unwind(std::panic::AssertUnwindSafe(&work)).ok()] } h.into_iter().map(|h| h.join().ok()).collect()
    })
}

/// Checked cursor over untrusted bytes.
#[derive(Clone, Copy)]
pub struct Cur<'a>(pub &'a [u8]);
impl<'a> Cur<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() { return Err(corrupt("data ends early")) }
        let (a, b) = self.0.split_at(n); self.0 = b; Ok(a)
    }
    pub fn u8(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    pub fn u32(&mut self) -> Result<u32> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    pub fn u64(&mut self) -> Result<u64> { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    #[inline] pub fn vint(&mut self) -> Result<u64> { if let [b @ 0..=127, r @ ..] = self.0 { self.0 = r; return Ok(*b as u64) } self.long_vint() }
    fn long_vint(&mut self) -> Result<u64> {
        let mut r = 0u64;
        for s in (0..64).step_by(7) { let c = self.u8()?; r |= ((c & 127) as u64) << s; if c < 128 { return Ok(r) } }
        Err(corrupt("bad number"))
    }
    /// A number that must not exceed `max` (sizes and counts, before anything is allocated).
    pub fn below(&mut self, max: usize) -> Result<usize> {
        let x = self.vint()?; if x > max as u64 { Err(corrupt("number out of range")) } else { Ok(x as usize) }
    }
}
