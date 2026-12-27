//! `--progress`: how far `pack`, `add` and `unpack` are, on the standard error. The threads that work only add to a number; one more looks at it now and then, and prints.
use crate::out::Obj;
use std::{io::Write, sync::{atomic::{AtomicU64, Ordering::Relaxed}, mpsc::{channel, RecvTimeoutError, Sender}, Mutex}, thread::JoinHandle, time::{Duration, Instant}};

/// What is quicker than this shows nothing.
const AFTER: Duration = Duration::from_secs(3);
const REDRAW: Duration = Duration::from_millis(200);
/// Between two lines; in a long run a twentieth of the time so far, so that the log of a night has some dozens of them.
const LINES: Duration = Duration::from_secs(5);

static DONE: AtomicU64 = AtomicU64::new(0);
/// What is being done, to how many bytes, and since when.
static WORK: Mutex<Option<(&str, u64, Instant)>> = Mutex::new(None);
/// Work begins on so many bytes. `what`: `packed`, for example.
pub fn begin(what: &'static str, total: u64) { let mut w = WORK.lock().unwrap(); DONE.store(0, Relaxed); *w = Some((what, total, Instant::now())) }
/// So many bytes more are done.
pub fn add(n: u64) { DONE.fetch_add(n, Relaxed); }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Bar, Lines, Json }
/// Shows it until this is dropped; then the bar is gone, and other things can be printed.
pub struct Shown(Option<(Sender<()>, JoinHandle<()>)>);
pub fn show(mode: Option<Mode>) -> Shown {
    let Some(mode) = mode else { return Shown(None) }; let (tx, rx) = channel(); let start = Instant::now();
    Shown(std::thread::Builder::new().spawn(move || {
        // if nobody reads it any more, the work still goes on
        unsafe { let mut set: libc::sigset_t = std::mem::zeroed(); libc::sigemptyset(&mut set); libc::sigaddset(&mut set, libc::SIGPIPE); libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()); }
        let mut wait = AFTER; let mut drawn = false;
        while rx.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
            wait = REDRAW; let Some((done, total, t)) = state() else { continue }; let mut b = vec![];
            match mode {
                Mode::Bar => { b.extend_from_slice(bar(done, total, &t, crate::screen::columns(2)).as_bytes()); drawn = true }
                Mode::Lines => { b.extend_from_slice(t.as_bytes()); b.push(b'\n') } Mode::Json => { let mut j = Obj::new(&mut b); j.str("progress", t.as_bytes()).num("done", done).num("total", total); j.line() }
            }
            let _ = std::io::stderr().write_all(&b); if mode != Mode::Bar { wait = LINES.max(start.elapsed() / 20) }
        }
        if drawn { let _ = std::io::stderr().write_all(b"\r\x1b[K"); }
    }).ok().map(|h| (tx, h)))
}
impl Drop for Shown { fn drop(&mut self) { if let Some((tx, h)) = self.0.take() { drop(tx); let _ = h.join(); } } }

/// Bytes done, of how many, and that in words. None: nothing to say yet.
fn state() -> Option<(u64, u64, String)> {
    let (what, total, since) = (*WORK.lock().unwrap())?; if total == 0 { return None } let done = DONE.load(Relaxed).min(total); Some((done, total, words(what, done, total, since.elapsed().as_secs_f64())))
}
/// `packed 40%, 2.1 of 5.2 GB, about 8 s left`. The units are those of the line that `glass` ends with.
fn words(what: &str, done: u64, total: u64, secs: f64) -> String {
    let (mut unit, mut name) = (1u64, "B"); for n in ["KB", "MB", "GB", "TB"] { if total / unit >= 1024 { unit *= 1024; name = n } }
    let size = |x: u64| { let x = x as f64 / unit as f64; if unit == 1 || total / unit >= 100 { format!("{x:.0}") } else { format!("{x:.1}") } };
    let left = if done == total { ", finishing".into() } else if done == 0 || secs < 1. { String::new() } else {
        let s = secs * (total - done) as f64 / done as f64; if s < 90. { format!(", about {:.0} s left", s.max(1.)) } else if s < 5400. { format!(", about {:.0} min left", s / 60.) } else { format!(", about {:.1} h left", s / 3600.) } };
    format!("{what} {}%, {} of {} {name}{left}", (done as u128 * 100 / total as u128), size(done), size(total))
}
/// One line of the terminal, which takes the place of the one before. If it is narrow, only the words.
fn bar(done: u64, total: u64, words: &str, columns: usize) -> String {
    const N: usize = 24; let full = (done as u128 * N as u128 / total as u128) as usize; let s = if words.len() + N + 3 < columns { format!("[{}{}] {words}", "#".repeat(full), "-".repeat(N - full)) } else { words.chars().take(columns.saturating_sub(1)).collect() }; format!("\r{s}\x1b[K")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn in_words() {
        const G: u64 = 1 << 30; for (done, total, secs, want) in [(G * 21 / 10, G * 52 / 10, 5.4, "packed 40%, 2.1 of 5.2 GB, about 8 s left"), (0, 700, 4., "packed 0%, 0 of 700 B"), (5 << 20, 200 << 20, 60., "packed 2%, 5 of 200 MB, about 39 min left"), (G, 40 * G, 600., "packed 2%, 1.0 of 40.0 GB, about 6.5 h left"), (1500, 1500, 9., "packed 100%, 1.5 of 1.5 KB, finishing"), (u64::MAX / 2, u64::MAX, 1e6, "packed 49%, 8388608 of 16777216 TB, about 277.8 h left")] { assert_eq!(words("packed", done, total, secs), want) }
        assert_eq!(bar(1, 2, "packed 50%", 80), "\r[############------------] packed 50%\x1b[K"); assert_eq!(bar(1, 2, "packed 50%", 30), "\rpacked 50%\x1b[K"); assert_eq!(bar(1, 2, "packed 50%", 7), "\rpacked\x1b[K"); assert_eq!(bar(1, 2, "packed", 0), "\r\x1b[K");
    }
}
