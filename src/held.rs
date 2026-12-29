//! Has an archive the originals that it was made from? One rule for `pack --verify`, which gives the archive its name after that, and for `--delete-originals`, which deletes them after that.
//! Everything that was packed is asked for, from the list of what was packed, and never from the archive. What nobody looked at is not the same.
use crate::{format::*, os::{self, At, Stamp}, pack::Doubt, plan::Limits, read::Archive, scan::{Item, Scan}, util::*};
use std::{collections::{HashMap, HashSet}, fs::File, io::{self, ErrorKind}, sync::{Mutex, OnceLock, atomic::{AtomicU8, AtomicUsize, Ordering::Relaxed}}, path::Path, time::{Duration, Instant, SystemTime}};

/// What is known of an original. `Same`: the archive has what stands there: every byte was compared, and nobody wrote to the file from before its first byte was read until all files were compared; a folder is a folder, a link leads where it led.
/// `Longer`: it has more bytes now than when it was packed, however that came about, and none that was compared was another one. `Changed`: something else is there now, or nothing. `Unread`: it cannot be read again; `true`: that came after it was compared, and was equal.
/// `Used`: as `Same`, but another program has it open to write, so nobody knows what is in it next, and not every disk would tell. For who deletes (`stop`) also: one had it open when it was compared.
/// `Other`: its size and time are as they were, its content is not: a fault of the disk or the memory, or somebody set the time. `Doubt`: `pack` has said already that the archive may not have it as it is.
pub enum Now { Same, Used, Longer, Changed, Unread(io::Error, bool), Other, Doubt }
/// One for each item: the number of its entry; how a file was when its first byte was compared, and still is if it is the `Same`; and what is known of it.
pub struct Held { pub entry: Vec<usize>, pub stamp: Vec<OnceLock<Stamp>>, pub now: Vec<Now> }

// What comparing found; all of it counts. MOVED: another thread had begun with another stamp; it is compared all the same. AWAY: at some moment there was no file, or a shorter one, so not all of it was compared.
const MOVED: u8 = 1; const UNREAD: u8 = 2; const OTHER: u8 = 4; const AWAY: u8 = 8;

/// Longer than any step but the coarse ones, with a tick of the clock.
const FINE: Duration = Duration::from_millis(30);
/// How long until a write moves this time, `None`: it does now. Another write in the same step leaves no sign. FAT32 and exFAT count in steps of 2 s, HFS+, ext3 and others in steps of 1 s, which shows as a whole second; exFAT under Linux in steps of 10 ms; and the clock that files get their times from ticks every 4 to 16 ms on many systems.
fn unsettled(mtime: (i64, i64)) -> Option<Duration> {
    const COARSE: i64 = 2_000_000_000; const FINE: i64 = self::FINE.as_nanos() as i64; let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).ok()?; let old = i64::try_from(now.as_nanos()).ok()?.checked_sub(mtime.0.checked_mul(1_000_000_000)?.checked_add(mtime.1)?)?;
    let end = if os::COARSE_TIMES_AHEAD { 0 } else { COARSE }; let left = if mtime.1 == 0 && (end - COARSE..end).contains(&old) { end - old + FINE } else if (0..FINE).contains(&old) { FINE - old } else { return None };
    Some(Duration::from_nanos(left as u64))
}
/// How long one run has waited so far, by the clock, and until when: for the end of a fine step, and of a coarse one. Who waits for a moment for which another thread waits already costs nothing.
#[derive(Default)]
pub struct Waits(Mutex<[(Option<Instant>, Duration); 2]>);
impl Waits {
    /// 81: a program that writes to many files without a pause would have each of them waited for again and again. One coarse step is enough for all that were written before: they end together.
    const MOST: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(2100)];
    /// `false`: that would be too long in all, and nobody has waited.
    fn wait(&self, t: Duration) -> bool {
        let (now, kind) = (Instant::now(), (t > FINE) as usize); let end = now + t;
        { let mut all = self.0.lock().unwrap(); let (until, sum) = &mut all[kind]; let from = until.map_or(now, |u| u.max(now)); let more = end.saturating_duration_since(from); if *sum + more > Self::MOST[kind] { return false } *sum += more; *until = Some(from.max(end)); }
        std::thread::sleep(t); true
    }
}
/// The stamp of a file that is about to be compared, such that every write after it moves it, as far as the system can tell. `None`: it is no file. `size`: what it had when it was packed; with another one it is not the same anyway.
/// This waits only for a file that was written to a moment ago: up to 30 ms, and up to 2 s on a disk with coarse times. All that were are over it at once. An error: programs write to it, or to others, so often that this would take too long.
pub fn before(f: &File, size: u64, waits: &Waits) -> io::Result<Option<Stamp>> {
    for _ in 0..3 { let m = f.metadata()?; if !m.is_file() { return Ok(None) } let s = os::stamp(f, &m)?; if s.size != size { return Ok(Some(s)) } match unsettled(s.mtime) { None => return Ok(Some(s)), Some(t) => if !waits.wait(t) { return Err(io::Error::other("it was written to a moment ago, and glasspack waits no longer")) } } }
    Err(io::Error::other("it is written to all the time"))
}

/// How a file, folder or link stands there once nothing is compared any more. `None`: it is something else by now, or leads elsewhere than to `target`. A file with its stamp, which tells with that of `before` whether somebody wrote to it meanwhile; `true`: another program has it open to write.
pub fn after(p: &Path, given: Option<&File>, kind: Kind, target: &[u8]) -> io::Result<Option<(Option<Stamp>, bool)>> {
    // opened once for both, the question before the stamp; what cannot be opened is looked at from outside
    if let (Kind::File(_), None, Ok(f)) = (kind, given, if matches!(kind, Kind::File(_)) && given.is_none() { os::open_itself(p) } else { Err(ErrorKind::Other.into()) }) {
        let used = os::written_by(&f) == Some(true); let m = f.metadata()?; return Ok(if m.is_file() { Some((Some(os::stamp(&f, &m)?), used)) } else { None })
    }
    // Windows: one that somebody has open for himself alone cannot be opened, and that counts as writing
    let used = matches!(kind, Kind::File(_)) && given.is_none() && os::written_to(p) == Some(true); let m = match given { Some(g) => g.metadata()?, None => os::there(p)? };
    Ok(match kind {
        Kind::Dir => m.is_dir().then_some((None, false)),
        Kind::Link => if !m.is_symlink() { None } else if os::leads_to(p, target) { Some((None, false)) } else { os::read_link(p)?; None },
        Kind::File(_) => if !m.is_file() { None } else { Some((Some(match given { Some(g) => os::stamp(g, &m)?, None => os::stamp_at(p, &m)? }), used)) },
    })
}
/// Something for each number below `n`, by several threads.
pub fn each<T: Send>(n: usize, l: &Limits, one: impl Fn(usize) -> T + Sync) -> Result<Vec<T>> {
    const PART: usize = 1000; let next = AtomicUsize::new(0); let some = || { let mut v = vec![]; loop { let a = next.fetch_add(PART, Relaxed); if a >= n { return v } v.push((a, (a..(a + PART).min(n)).map(&one).collect::<Vec<_>>())) } };
    let mut parts: Vec<_> = team(n.div_ceil(PART).clamp(1, l.threads.clamp(1, 8)), some).into_iter().flatten().flatten().collect(); parts.sort_unstable_by_key(|p| p.0);
    let v: Vec<T> = parts.into_iter().flat_map(|p| p.1).collect(); if v.len() != n { return Err(Error::new("bug", "a comparing thread failed")) } Ok(v)
}
/// Who writes through a map, or to a disk where the time moves only when he closes the file, leaves no sign in the stamp. So the files that another program has open to write, or had when they were compared the first time, are compared a second time, when all else is done; these are the ones that are something else now. What he writes after that nobody can know.
pub fn once_more(a: &Archive, used: HashSet<usize>, open: &(dyn Fn(usize) -> Option<File> + Sync), l: &Limits) -> Result<Vec<usize>> {
    if used.is_empty() { return Ok(vec![]) } let ix = &a.index; let names: HashSet<&[u8]> = used.iter().map(|&n| ix.path(&ix.entries[n])).collect(); let other = Mutex::new(HashSet::new());
    crate::progress::begin("compared", used.iter().map(|&n| ix.entries[n].size).sum());
    a.each(l, &|e| names.contains(ix.path(e)), &|| { let (mut at_hand, mut buf): (Option<(usize, Option<File>)>, Vec<u8>) = (None, vec![]); let other = &other; Box::new(move |n, at, d| {
        if at_hand.as_ref().is_none_or(|h| h.0 != n) { at_hand = Some((n, open(n))) } buf.resize(d.len(), 0); if !at_hand.as_ref().unwrap().1.as_ref().is_some_and(|f| f.read_exact_at(&mut buf, at).is_ok() && buf == d) { other.lock().unwrap().insert(n); } Ok(())
    }) }, &|_| Ok(()))?; Ok(other.into_inner().unwrap().into_iter().collect())
}

/// `alone`: the archive was made of these items, so it has nothing else, and all of it is checked as `verify` does. `stop`: the first original that is not the same ends it with this error; without it each of them is looked at.
/// An error `damaged` if the archive is, or if something that was packed is not in it: once, of the same kind, and as long as it was.
pub fn held(a: &Archive, scan: &Scan, items: &[&Item], alone: bool, doubts: &[Doubt], stop: Option<&(dyn Fn(usize, Now) -> Error + Sync)>, l: &Limits) -> Result<Held> {
    let ix = &a.index; let doubts: HashSet<&[u8]> = doubts.iter().map(|d| &d.name[..]).collect(); const NONE: usize = usize::MAX;
    let bad = |p: &[u8], why: &str| Err(Error::new("damaged", format!("{} {why}", String::from_utf8_lossy(p)))); let known: HashMap<&[u8], usize> = items.iter().enumerate().map(|(k, i)| (scan.path(i), k)).collect();
    let (mut entry, mut of) = (vec![NONE; items.len()], vec![NONE; ix.entries.len()]); // `of`: the item that an entry is to be compared with
    for (n, e) in ix.entries.iter().enumerate() {
        let p = ix.path(e); let Some(&k) = known.get(p) else { if alone { return bad(p, "is in the archive, and was not packed") } continue }; if entry[k] != NONE { return bad(p, "is in the archive twice") } entry[k] = n;
        if doubts.contains(p) { continue } let i = items[k]; if !match (i.kind, e.kind) { (Kind::File(_), Kind::File(_)) => i.size == e.size, (x, y) => x == y } { return bad(p, "is not in the archive as it was packed") } of[n] = k;
    }
    for (i, _) in items.iter().zip(&entry).filter(|(_, n)| **n == NONE) { if !doubts.contains(scan.path(i)) { return bad(scan.path(i), "was packed, and is not in the archive") } }

    let stamp: Vec<OnceLock<Stamp>> = items.iter().map(|_| OnceLock::new()).collect(); let state: Vec<AtomicU8> = items.iter().map(|_| AtomicU8::new(0)).collect(); let why = Mutex::new(HashMap::new());
    let odd = |k: usize, s: u8, e: Option<io::Error>| { if let Some(f) = stop { return Err(f(k, match (s, e) { (_, Some(e)) => Now::Unread(e, false), (OTHER, _) => Now::Other, _ => Now::Changed })) } state[k].fetch_or(s, Relaxed); if let Some(e) = e { why.lock().unwrap().entry(k).or_insert(e); } Ok(()) };
    let waits = Waits::default(); let look = |i: &Item| -> io::Result<(File, Option<Stamp>)> { let f = match scan.given(i) { Some(g) => g.try_clone()?, None => os::open_itself(&scan.real(i))? }; let s = before(&f, i.size, &waits)?; Ok((f, s)) };
    // Who had it open to write when it was opened here. Asked after the stamp and before the first byte is read: who opens or maps it later than that moves its time with his first write.
    let early = Mutex::new(HashSet::new());
    // several threads can have parts of the same file: only if all of them find it with the same stamp it is the same; a log that grows meanwhile has another one for each of them, and is longer
    let open = |k: usize| -> Result<Option<File>> { let i = items[k]; let away = || odd(k, AWAY, None).map(|_| None); match look(i) {
        Ok((f, Some(s))) => { let first = *stamp[k].get_or_init(|| s) == s; if s.size < i.size || stop.is_some() && !(first && s.size == i.size) { return away() } if !first { odd(k, MOVED, None)? } if scan.given(i).is_none() && os::written_by(&f) == Some(true) { early.lock().unwrap().insert(k); } Ok(Some(f)) }
        Ok(_) => away(), Err(e) if e.kind() == ErrorKind::NotFound || scan.given(i).is_none() && os::there(&scan.real(i)).is_ok_and(|m| !m.is_file()) => away(), Err(e) => odd(k, UNREAD, Some(e)).map(|_| None),
    } };
    crate::progress::begin("compared", items.iter().map(|i| i.size).sum()); let (of, open, odd) = (&of, &open, &odd);
    let sink = || -> crate::read::Sink {
        let (mut at_hand, mut buf): ((usize, Option<File>), Vec<u8>) = ((NONE, None), vec![]);
        Box::new(move |n, at, d| {
            let k = of[n]; if k == NONE { return Ok(()) } if at_hand.0 != k { at_hand = (k, None); at_hand.1 = open(k)? } let Some(f) = &at_hand.1 else { return Ok(()) };
            buf.resize(d.len(), 0); match f.read_exact_at(&mut buf, at) { Ok(()) if buf == d => Ok(()), Err(e) if e.kind() != ErrorKind::UnexpectedEof => odd(k, UNREAD, Some(e)), _ => odd(k, OTHER, None) }
        })
    };
    if alone { a.verify(l, &sink)? } else { a.each(l, &|e| known.contains_key(ix.path(e)), &sink, &|_| Ok(()))? };

    // Now that nothing is read any more: is each still what was compared?
    let early = early.into_inner().unwrap();
    let gone = |k: usize, e: io::Error| if e.kind() == ErrorKind::NotFound { Now::Changed } else { Now::Unread(e, state[k].load(Relaxed) == 0) };
    let one = |k: usize| -> Now {
        let i = items[k]; if entry[k] == NONE || of[entry[k]] == NONE { return Now::Doubt }
        let (s, used) = match after(&scan.real(i), scan.given(i), i.kind, ix.target(&ix.entries[entry[k]])) { Ok(Some((Some(s), used))) => (s, used), Ok(Some((None, _))) => return Now::Same, Ok(None) => return Now::Changed, Err(e) => return gone(k, e) };
        let as_packed = s.size == i.size && s.mtime == (i.meta.mtime, i.meta.nanos as i64);
        match (state[k].load(Relaxed), stamp[k].get()) {
            (0, Some(t)) if *t == s && s.size == i.size => if used { Now::Used } else { Now::Same }, (0 | MOVED, Some(_)) if s.size > i.size => Now::Longer, (0, None) => Now::Other,
            (b, Some(t)) if b & !UNREAD == OTHER && *t == s && as_packed && !used && !early.contains(&k) => Now::Other, (UNREAD, _) if as_packed => Now::Unread(why.lock().unwrap().remove(&k).unwrap_or(ErrorKind::Other.into()), false), _ => Now::Changed,
        }
    };
    let mut now = each(items.len(), l, one)?;
    // Who had it open then and has let go of it by now may have written through a map until he did, and the time tells nothing. Who deletes keeps it, and need not know more.
    if stop.is_some() { for &k in &early { if matches!(now[k], Now::Same) { now[k] = Now::Used } } }
    let used: Vec<usize> = if stop.is_some() { vec![] } else { now.iter().enumerate().filter(|(k, x)| matches!(x, Now::Used) || matches!(x, Now::Same) && early.contains(k)).map(|(k, _)| k).collect() };
    for n in once_more(a, used.iter().map(|&k| entry[k]).collect(), &|n| os::open_itself(&scan.real(items[of[n]])).ok(), l)? { now[of[n]] = Now::Changed }
    if let (Some(f), Some(k)) = (stop, now.iter().position(|x| !matches!(x, Now::Same | Now::Used))) { return Err(f(k, now.swap_remove(k))) }
    Ok(Held { entry, stamp, now })
}

#[cfg(test)] mod tests {
    use super::*;
    /// One coarse step fits in, for all threads together, and after it the fine ones still do; but there is an end to both.
    #[test] fn waiting_has_an_end() {
        let (w, s) = (Waits::default(), Instant::now()); let coarse = Duration::from_millis(1990);
        std::thread::scope(|t| { for _ in 0..20 { t.spawn(|| assert!(w.wait(coarse))); } }); assert!(s.elapsed() >= coarse && s.elapsed() < coarse * 2, "{:?}", s.elapsed());
        assert!(!w.wait(coarse)); let n = (0..100).filter(|_| w.wait(FINE)).count(); assert!((5..=17).contains(&n), "{n}"); assert!(s.elapsed() < coarse * 3, "{:?}", s.elapsed());
    }
}
