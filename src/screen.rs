//! What a person sees in a terminal: text broken at whole words, an empty line between the parts, a line end before the prompt. Standard output and standard error
//! are judged each for itself. In a pipe or a file, and with `--json`, `--format csv` or `--format jsonl`, every byte is what the command gives.
use crate::util::{plainly, printable};
use std::{io::{self, IsTerminal, StdoutLock, Write}, sync::{atomic::{AtomicBool, AtomicU16, AtomicU8, Ordering::Relaxed}, Mutex}};

/// Text of this width is easy to read; a wider window does not make it wider.
const TEXT: usize = 100;
/// A second column narrower than this is put on lines of its own.
const NARROW: usize = 24;
/// More notes than this come before the result, so that it stays in view.
const MANY: usize = 10;

/// The parts of an answer. An empty line stands between two that differ.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum Part { Result = 1, /** What there is to know about it. */ Fact, /** What can be done next. */ Next, Error }

static PLAIN: AtomicBool = AtomicBool::new(false);
/// The part that was printed last; 0: nothing yet.
static ABOVE: AtomicU8 = AtomicU8::new(0);
/// The last byte of the result, and 1 more; 0: none.
static LAST: AtomicU16 = AtomicU16::new(0);
/// Notes that wait for the end of the result.
static HELD: Mutex<Vec<(Part, String)>> = Mutex::new(vec![]);

/// Every byte as it is, whatever the output leads to.
pub fn plain() { PLAIN.store(true, Relaxed) }
/// Is there a person before standard output (1) or standard error (2)?
pub fn on(fd: i32) -> bool { !PLAIN.load(Relaxed) && if fd == 1 { io::stdout().is_terminal() } else { io::stderr().is_terminal() } }
/// Columns of the window; one that does not say has 80.
pub fn columns(fd: i32) -> usize { let mut w: libc::winsize = unsafe { std::mem::zeroed() }; if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut w) } == 0 && w.ws_col > 0 { w.ws_col as usize } else { 80 } }
/// Bold and colour are wanted.
pub fn styled(fd: i32) -> bool { on(fd) && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && std::env::var_os("TERM").is_some_and(|t| t != "dumb") }

/// Standard output, which remembers how it ended.
pub struct Stdout(io::Stdout);
pub struct Out { w: StdoutLock<'static>, on: bool }
pub fn stdout() -> Stdout { Stdout(io::stdout()) }
impl Stdout { pub fn lock(&self) -> Out { Out { w: self.0.lock(), on: on(1) } } }
impl Out {
    fn before(&mut self, b: &[u8]) -> io::Result<()> { if let (true, Some(&c)) = (self.on, b.last()) { if ABOVE.swap(Part::Result as u8, Relaxed) > Part::Result as u8 { self.w.write_all(b"\n")? } LAST.store(c as u16 + 1, Relaxed) } Ok(()) }
}
impl Write for Out {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> { if self.on { self.write_all(b).map(|_| b.len()) } else { self.w.write(b) } }
    fn write_all(&mut self, b: &[u8]) -> io::Result<()> { self.before(b)?; self.w.write_all(b) }
    fn flush(&mut self) -> io::Result<()> { self.w.flush() }
}
/// One line of the result, in words.
pub fn line(s: &str) -> io::Result<()> { let mut o = stdout().lock(); if on(1) { o.write_all(fold(&clean(s), columns(1), 2).as_bytes())? } else { o.write_all(s.as_bytes())? } o.write_all(b"\n") }
/// A page of help. `styled`: the same with the marks for bold.
pub fn page(s: &str, styled: &str, fd: i32) -> io::Result<()> {
    if !on(fd) { return if fd == 1 { io::stdout().write_all(s.as_bytes()).and_then(|_| io::stdout().flush()) } else { io::stderr().write_all(s.as_bytes()) } }
    let s = if self::styled(fd) { styled } else { s }; let t: String = s.trim_end().split('\n').map(|l| wrap(l, columns(fd)) + "\n").collect(); if fd == 1 { stdout().lock().write_all(t.as_bytes()) } else { show(Part::Error, &t); Ok(()) }
}

/// Notes: at once if a program reads them, else after the result.
pub fn notes(part: Part, n: &[String]) {
    if !on(2) { let b: String = n.iter().map(|x| format!("{}\n", plainly(x, false))).collect(); let _ = io::stderr().write_all(b.as_bytes()); return }
    let n = n.iter().map(|x| (part, fold(&clean(x), columns(2), 2) + "\n")); if n.len() > MANY || !on(1) { n.for_each(|(p, t)| show(p, &t)) } else { HELD.lock().unwrap().extend(n) }
}
/// An error: what happened, what to do, and the command for it.
pub fn error(code: &str, msg: &str, fix: Option<&str>, run: Option<&str>) {
    let own = matches!(code, "pattern" | "config" | "where"); if !on(2) {
        let msg = plainly(msg, own); let more = |k: &str, t: Option<&str>| t.map_or(String::new(), |t| format!("  {k}: {}\n", plainly(t, own))); let _ = io::stderr().write_all(format!("error[{code}]: {msg}\n{}{}", more("fix", fix), more("run", run)).as_bytes()); return }
    release(); let label = |s: &str, how: &str| if styled(2) { format!("\x1b[{how}m{s}\x1b[0m") } else { s.into() }; let w = columns(2);
    // these errors show where in several lines something is wrong; elsewhere a line end can only come from a name
    let (first, more) = msg.split_once('\n').filter(|_| own).unwrap_or((msg, "")); let more: String = more.lines().map(|l| clean(l) + "\n").collect();
    show(Part::Error, &(fold(&format!("{} {}", label(&format!("error[{code}]:"), "1;31"), clean(first)), w, 2) + "\n" + &more));
    if let Some(f) = fix { show(Part::Error, &(fold(&format!("  {} {}", label("fix:", "1"), clean(f)), w, 7) + "\n")) } if let Some(r) = run { show(Part::Error, &format!("  {} {}\n", label("run:", "1"), clean(r))) }
}
fn clean(s: &str) -> String { String::from_utf8_lossy(&printable(s.as_bytes(), true)).into_owned() }
/// Prints a part on the terminal.
fn show(part: Part, t: &str) {
    let mut b = String::new(); if on(1) { let _ = io::stdout().flush(); if ends_open() { b.push('\n') } } let above = ABOVE.swap(part as u8, Relaxed);
    if above > 0 && (above != part as u8 || part == Part::Error) { b.push('\n') } b += t; let _ = io::stderr().write_all(b.as_bytes());
}
/// The result ended within a line; from now on it does not.
fn ends_open() -> bool { !matches!(LAST.swap(b'\n' as u16 + 1, Relaxed), 0 | 11) }
fn release() { let mut h = std::mem::take(&mut *HELD.lock().unwrap()); h.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap()); for (p, t) in h { show(p, &t) } }
/// The end: what waited, and an empty line before the prompt. After a pipe there is none, for another program may still print.
pub fn end() {
    release(); let (out, err) = (on(1), on(2)); if ABOVE.load(Relaxed) == 0 || !out && !err { return } let _ = io::stdout().flush();
    let t = if out && ends_open() { "\n\n" } else { "\n" }; let mut s: libc::stat = unsafe { std::mem::zeroed() };
    if out { let _ = io::stdout().write_all(t.as_bytes()); } else if unsafe { libc::fstat(1, &mut s) } != 0 || !matches!(s.st_mode & libc::S_IFMT, libc::S_IFIFO | libc::S_IFSOCK) { let _ = io::stderr().write_all(t.as_bytes()); }
}

/// Columns that a character takes: 2 in most writing of East Asia and for pictures, none if it is put on the one before.
fn wide(c: char) -> usize { match c as u32 { 0x300..=0x36F | 0x200B..=0x200F | 0xFE00..=0xFE0F => 0, 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD => 2, _ => 1 } }
/// Columns of a text; marks for bold and colour take none.
pub fn width(s: &str) -> usize { let mut mark = false; s.chars().map(|c| if mark { mark = c != 'm'; 0 } else if c == '\x1b' { mark = true; 0 } else { wide(c) }).sum() }
/// The start of a text that is too long, with `...` at its end: at most `most` columns.
pub fn cut(s: &str, most: usize) -> String { if width(s) <= most { return s.into() } let mut n = 0; let mut t: String = s.chars().take_while(|&c| { n += wide(c); n + 3 <= most }).collect(); t += "..."; t }

/// A line of a page: its second column, if there is one, stays a column; a command is never broken.
fn wrap(l: &str, window: usize) -> String {
    if l.contains('-') && l.bytes().all(|c| matches!(c, b'-' | b' ')) { return l[..l.len().min(window)].trim_end().into() } // the line under names of columns
    let indent = l.len() - l.trim_start().len(); let body = &l[indent..]; let two = body.rfind("  ").map(|i| (body[..i].trim_end(), &body[i + 2..])).filter(|x| !x.0.is_empty());
    let Some((a, b)) = two else { return if width(l) <= window.min(TEXT) || indent > 0 && body.starts_with("glass ") || body.contains("| glass ") { l.into() } else { fold(l, window, if indent < 8 { indent + 2 } else { indent }) } };
    let at = width(l) - width(b); if width(l) <= window.min(TEXT.max(at + 60)) { return l.into() }
    let lay = |at: usize| fold(&format!("{}{b}", " ".repeat(at)), window.min(TEXT.max(at + 60)).max(at + 1), at); let most = |t: &str| t.lines().map(width).max().unwrap_or(0);
    // on lines of its own if there is little room, or if a command in it, which is not broken, fits only there
    let mut lines = lay(at); let below = lay(indent + 6); let own = at + NARROW > window || most(&lines) > window && most(&below) <= window; if own { lines = below }
    let (a, start) = if own { (a, "\n") } else { (&l[indent..l.len() - b.len()], "") }; format!("{}{a}{start}{}", &l[..indent], if start.is_empty() { &lines[at..] } else { &lines })
}
/// Breaks a line at whole words; what follows stands under column `hang`. Together stay: a command after a colon, and what is between quotes.
pub fn fold(l: &str, window: usize, hang: usize) -> String {
    let most = window.min(TEXT.max(hang + 60)); let quoted = 50.min(most.saturating_sub(hang)); let mut words: Vec<String> = vec![]; let mut all = l.split(' ').peekable(); let indent = l.len() - l.trim_start_matches(' ').len(); for _ in 0..indent { all.next(); }
    while let Some(w) = all.next() {
        let mut w = w.to_string(); let quote = w.trim_start_matches('(').chars().next().filter(|c| matches!(c, '\'' | '"')); let shut = |w: &str, q: char| w.len() > 1 && w.trim_end_matches(['.', ',', ';', ':', ')', '?']).ends_with(q);
        if w == "glass" && words.last().is_some_and(|p| p.trim_end_matches("\x1b[0m").ends_with(':')) { while let Some(n) = all.next_if(|_| !w.ends_with([';', '.'])) { w += " "; w += n } }
        else if let Some(q) = quote.filter(|&q| !shut(&w, q)) { let mut t = w.clone(); let mut n = 0; for x in all.clone() { t += " "; t += x; n += 1; if shut(x, q) || width(&t) > quoted { break } } if shut(&t, q) && width(&t) <= quoted { w = t; for _ in 0..n { all.next(); } } }
        words.push(w)
    }
    let mut o = " ".repeat(indent); let mut at = indent; let mut first = true;
    for w in words { let n = width(&w); if !first && at + 1 + n > most && at > hang { while o.ends_with(' ') { o.pop(); } o += "\n"; o += &" ".repeat(hang); at = hang } else if !first { o.push(' '); at += 1 } o += &w; at += n; first = false }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn folding() {
        assert_eq!(fold("one two three", 8, 2), "one two\n  three"); assert_eq!(fold("one two three", 13, 2), "one two three"); assert_eq!(fold("a longerthanthewindow b", 10, 2), "a longerthanthewindow\n  b"); assert_eq!(fold("", 10, 2), ""); assert_eq!(fold("  a  b", 80, 2), "  a  b");
        assert_eq!(fold("the last: glass slice a.glass b -L -10; more", 20, 2), "the last:\n  glass slice a.glass b -L -10;\n  more"); assert_eq!(fold("it is ('a b c'), or not", 12, 0), "it is\n('a b c'),\nor not"); assert_eq!(fold("it isn't a 'thing here", 12, 0), "it isn't a\n'thing here");
        assert_eq!(fold("\x1b[1mbold\x1b[0m word", 9, 0), "\x1b[1mbold\x1b[0m word"); assert_eq!(fold(&"word ".repeat(60), 300, 2).lines().next().unwrap().len(), 99);
    }
    #[test] fn wrapping() {
        assert_eq!(wrap("  -x, --long   the first and the second one", 42), "  -x, --long   the first and the second\n               one"); assert_eq!(wrap("  -x, --long   what is it", 30), "  -x, --long   what is it"); assert_eq!(wrap("  -x, --long   what is it", 24), "  -x, --long\n        what is it");
        assert_eq!(wrap("  glass query a.glass --where 'a = 1' --select b,c,d", 20), "  glass query a.glass --where 'a = 1' --select b,c,d"); assert_eq!(wrap("          a b c d", 14), "          a b\n          c d"); assert_eq!(wrap("a b c d", 5), "a b c\n  d");
    }
    #[test] fn commands_stay_whole() {
        assert_eq!(wrap("glasspack for all. A line of text, no command", 20), "glasspack for all. A\n  line of text, no\n  command"); assert_eq!(wrap("  a: NAME    only there: glass unpack A.glass NAME -o FOLDER", 46), "  a: NAME\n        only there:\n        glass unpack A.glass NAME -o FOLDER");
    }
    #[test] fn widths() { assert_eq!(width("a\u{301}中\x1b[1mb"), 4); assert_eq!(cut("abcdef", 6), "abcdef"); assert_eq!(cut("abcdefg", 6), "abc..."); assert_eq!(cut("中中中中", 7), "中中..."); }
}
