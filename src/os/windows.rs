//! Windows only. What each function promises stands in `mod.rs`.
use super::{Id, Lock, Stamp};
use std::{borrow::Cow, collections::{BTreeMap, HashMap, HashSet}, ffi::{c_void, OsStr, OsString}, fs::{self, DirEntry, File, Metadata, OpenOptions}, io::{self, ErrorKind}, mem::{size_of, zeroed, ManuallyDrop}, path::{Component, Path, PathBuf, Prefix}, process::ExitCode, ptr::{null, null_mut}, sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, time::Duration,
    os::windows::{ffi::{OsStrExt, OsStringExt}, fs::{FileExt, FileTypeExt, MetadataExt, OpenOptionsExt}, io::{AsRawHandle, FromRawHandle}}};
use windows_sys::Win32::{Foundation::*, Security::*, Storage::FileSystem::*, System::{Console::*, Ioctl::FSCTL_SET_COMPRESSION, Memory::*, ProcessStatus::*, SystemInformation::*, Threading::{GetCurrentProcess, OpenProcessToken}, IO::{DeviceIoControl, OVERLAPPED}}};

fn h(f: &File) -> HANDLE { f.as_raw_handle() as HANDLE }
fn done(r: i32) -> io::Result<()> { if r != 0 { Ok(()) } else { Err(io::Error::last_os_error()) } }
fn code(e: &io::Error) -> u32 { e.raw_os_error().unwrap_or(0) as u32 }
/// What the system tells of an open file, as the structure that belongs to `class`.
fn info<T>(f: &File, class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<T> { unsafe { let mut t: T = zeroed(); done(GetFileInformationByHandleEx(h(f), class, (&mut t as *mut T).cast(), size_of::<T>() as u32))?; Ok(t) } }
fn tell<T>(f: &File, class: FILE_INFO_BY_HANDLE_CLASS, t: &T) -> io::Result<()> { done(unsafe { SetFileInformationByHandle(h(f), class, (t as *const T).cast(), size_of::<T>() as u32) }) }
/// Opens what is there with these rights, a folder too, and lets others do what they like meanwhile. `itself`: a link and not what it leads to.
fn open(p: &Path, access: u32, itself: bool) -> io::Result<File> { OpenOptions::new().access_mode(access).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | if itself { FILE_FLAG_OPEN_REPARSE_POINT } else { 0 }).open(p) }
/// A path for the system itself: complete, and in the form that may be longer than 260 characters.
fn wide(p: &Path) -> io::Result<Vec<u16>> {
    let a = std::path::absolute(p)?; let s: Vec<u16> = a.as_os_str().encode_wide().collect(); if s.contains(&0) { return Err(ErrorKind::InvalidInput.into()) } let long = |start: &str, s: &[u16]| start.encode_utf16().chain(s.iter().copied()).chain([0]).collect();
    Ok(match a.components().next() { Some(Component::Prefix(x)) => match x.kind() { Prefix::Disk(_) => long(r"\\?\", &s), Prefix::UNC(..) => long(r"\\?\UNC\", &s[2..]), _ => long("", &s) }, _ => long("", &s) })
}
/// The path of an open file.
fn path(f: &File) -> io::Result<PathBuf> {
    let mut b = vec![0u16; 1 << 15]; let n = unsafe { GetFinalPathNameByHandleW(h(f), b.as_mut_ptr(), b.len() as u32, 0) } as usize; if n == 0 { return Err(io::Error::last_os_error()) } if n >= b.len() { return Err(ErrorKind::InvalidFilename.into()) } Ok(OsString::from_wide(&b[..n]).into())
}
/// What the file system of this file can do (`FILE_SUPPORTS_...`).
fn abilities(f: &File) -> u32 { let mut n = 0; if unsafe { GetVolumeInformationByHandleW(h(f), null_mut(), 0, null_mut(), null_mut(), &mut n, null_mut(), 0) } != 0 { n } else { 0 } }
/// Can rename and delete files that are open, at once. A disk of another computer says so too, but not every Windows can ask it for that.
fn at_once(f: &File) -> bool { abilities(f) & 0x400 != 0 && !elsewhere(f) }
/// Is it on a disk of another computer? `FileFsDeviceInformation` tells, with the sign FILE_REMOTE_DEVICE.
fn elsewhere(f: &File) -> bool { let mut d = [0u32; 2]; unsafe { NtQueryVolumeInformationFile(h(f), &mut [0; 2], d.as_mut_ptr().cast(), 8, 4) >= 0 && d[1] & 0x10 != 0 } }
const ACCESS_LISTS: u32 = 8;

/// Without `\\?\` where the path means the same without it.
pub fn real(p: &Path) -> io::Result<PathBuf> {
    let r = fs::canonicalize(p)?; let mut c = r.components(); let start = match c.next() { Some(Component::Prefix(x)) => match x.kind() { Prefix::VerbatimDisk(d) => format!("{}:", d as char), Prefix::VerbatimUNC(a, b) if a.to_str().is_some() && b.to_str().is_some() => format!("\\\\{}\\{}", a.display(), b.display()), _ => return Ok(r) }, _ => return Ok(r) };
    let rest = c.as_path(); if rest.components().any(|c| matches!(c, Component::Normal(n) if bad(n.as_encoded_bytes()).is_some())) { return Ok(r) } let mut s = OsString::from(start); s.push(rest); Ok(s.into())
}
/// Who opens something that is being deleted is refused, until it is gone.
pub fn there(p: &Path) -> io::Result<Metadata> { patiently(|| fs::symlink_metadata(p)) }
/// Nothing in a folder may be open when it is renamed. Virus scanners let go after a moment, other programs do not.
pub fn move_away(from: &Path, to: &Path) -> io::Result<Option<String>> {
    let held = || Ok(Some("another program has something there open, or it is the current folder of one".into()));
    match patiently(|| fs::rename(from, to)) { Ok(()) => Ok(None), Err(e) if matches!(code(&e), ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION) && open(from, DELETE, true).is_ok_and(|f| abilities(&f) != 0) => held(), Err(e) if code(&e) == ERROR_SHARING_VIOLATION => held(), Err(e) => Err(e) }
}
/// `glass`, not `glass.exe`.
pub fn arguments() -> Vec<OsString> { let mut v: Vec<_> = std::env::args_os().collect(); if let Some(p) = v.first_mut().filter(|p| Path::new(p).extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))) { *p = Path::new(p).with_extension("").into() } v }

// ---- names
pub fn with_slashes(name: &OsStr) -> Option<OsString> { match name_of(Path::new(name)) { Cow::Owned(b) => Some(word(&b).to_owned()), _ => None } }
pub fn name_of(p: &Path) -> Cow<'_, [u8]> { let b = p.as_os_str().as_encoded_bytes(); if memchr::memchr(b'\\', b).is_none() { b.into() } else { b.iter().map(|&c| if c == b'\\' { b'/' } else { c }).collect::<Vec<u8>>().into() } }
/// Security is decided here: whatever would be more than the name of a file in the folder of that name is refused.
pub fn path_of(name: &[u8]) -> Result<Cow<'_, Path>, String> {
    let units; let path: Cow<OsStr> = match std::str::from_utf8(name) { Ok(s) => OsStr::new(s).into(), Err(_) => { units = halves(name).ok_or("it is not text (UTF-8), and Windows has only names that are")?; OsString::from_wide(&units).into() } };
    if name.len() > 30_000 { return Err("it is longer than a path can be on Windows".into()) }
    for part in name.split(|&c| c == b'/') { if let Some(why) = bad(part) { return Err(why) } }
    Ok(match path { _ if memchr::memchr(b'/', name).is_some() => Cow::Owned(PathBuf::from_iter(Path::new(&path).components())), Cow::Borrowed(p) => Cow::Borrowed(Path::new(p)), Cow::Owned(p) => Cow::Owned(p.into()) })
}
/// Why no file of Windows can have this name, or why it would be taken for something else.
fn bad(part: &[u8]) -> Option<String> {
    if matches!(part, b"" | b"." | b"..") { return Some("it leads to another folder".into()) }
    if let Some(&c) = part.iter().find(|&&c| c < 32 || b"\\:<>\"|?*".contains(&c)) { return Some(if c < 32 { "Windows allows no control characters in a name".into() } else { format!("Windows allows no {} in a name", c as char) }) }
    if part.ends_with(b".") || part.ends_with(b" ") { return Some("Windows drops a dot or a space at the end of a name".into()) }
    let first = part.split(|&c| c == b'.').next().unwrap_or(b"").trim_ascii_end().to_ascii_uppercase();
    let device = matches!(&first[..], b"CON" | b"PRN" | b"AUX" | b"NUL" | b"CONIN$" | b"CONOUT$") || (first.starts_with(b"COM") || first.starts_with(b"LPT")) && matches!(&first[3..], [b'1'..=b'9'] | b"\xc2\xb9" | b"\xc2\xb2" | b"\xc2\xb3");
    if device { return Some(format!("{} is a device on Windows", String::from_utf8_lossy(&first))) }
    (part.len() > 255 && String::from_utf8_lossy(part).encode_utf16().count() > 255).then(|| "it is longer than the 255 characters that Windows allows".into())
}
/// Text with halves of surrogate pairs, as `as_encoded_bytes` writes them. None: something else, or two halves that belong together, which it would have written as one character.
fn halves(b: &[u8]) -> Option<Vec<u16>> {
    let mut v: Vec<u16> = vec![]; let mut rest = b; while !rest.is_empty() {
        let x = rest.utf8_chunks().next()?; v.extend(x.valid().encode_utf16()); rest = &rest[x.valid().len()..]; if rest.is_empty() { break }
        let [0xed, a @ 0xa0..=0xbf, c @ 0x80..=0xbf, ..] = rest else { return None }; let u = 0xd000 | (*a as u16 & 0x3f) << 6 | *c as u16 & 0x3f; if u >= 0xdc00 && v.last().is_some_and(|l| (0xd800..0xdc00).contains(l)) { return None } v.push(u); rest = &rest[3..];
    } Some(v)
}
// Whether a disk is one of another computer, and extended attributes, are told nowhere else in the interface of the system.
#[link(name = "ntdll")] extern "system" {
    fn RtlUpcaseUnicodeChar(c: u16) -> u16;
    fn NtQueryVolumeInformationFile(f: HANDLE, state: *mut [usize; 2], b: *mut c_void, n: u32, class: i32) -> i32;
    fn NtQueryEaFile(f: HANDLE, state: *mut [usize; 2], b: *mut c_void, n: u32, one: u8, list: *const c_void, list_n: u32, from: *const u32, again: u8) -> i32;
}
/// A name in which letters that NTFS takes for the same are the same. By the table of the system: small and capital letters, one by one.
fn fold(name: &[u8], to: &mut Vec<u8>) {
    to.clear(); if name.is_ascii() { to.extend(name.iter().map(u8::to_ascii_uppercase)); return }
    for x in name.utf8_chunks() { for c in x.valid().chars() { let u = u16::try_from(c as u32).ok().and_then(|c| char::from_u32(unsafe { RtlUpcaseUnicodeChar(c) } as u32)).unwrap_or(c); to.extend_from_slice(u.encode_utf8(&mut [0; 4]).as_bytes()) } to.extend_from_slice(x.invalid()) }
}
pub fn no_room(_: &Path) -> Option<String> { None } // `path_of` leaves room for every working folder
/// A folder can be set to tell `File` and `file` apart, and mostly new ones in it take that over: then ours will.
pub fn refused<'a>(dest: &Path, names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> {
    let there = fs::symlink_metadata(dest).is_ok(); let base = if there { dest } else { dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")) }; let top = open(base, 0, false); let is = |f: &io::Result<File>| f.as_ref().is_ok_and(tells_apart);
    let apart = is(&top) && Probe::new(base).is_ok_and(|p| is(&open(&p.dir, 0, false))); let known = top.as_ref().map_or(true, |f| matches!(&kind(f)[..], "NTFS" | "ReFS")); drop(top);
    let mut v = vec![]; let mut list: Vec<(usize, &'a [u8], bool)> = vec![]; for (i, name, dir) in names { match path_of(name) { Err(why) => v.push((i, why)), Ok(_) => list.push((i, name, dir)) } }
    let ask = list.iter().any(|x| x.1.split(|&c| c == b'/').any(|p| given(p) || !known && letters(p))); IN_ORDER.store(ask, Relaxed); let mut keys = if ask { ones(dest, there, base, apart, known, &list, &mut v) } else { vec![] }.into_iter();
    let mut key = vec![]; let mut have: HashMap<u128, (&'a [u8], usize, bool)> = HashMap::new(); // by the sum of the name in which all that are one are the same: who has it, in how much of its name, and whether that is a folder
    'names: for (i, name, dir) in list {
        let ends: Vec<(usize, usize)> = if ask { let Some(k) = keys.next().unwrap() else { continue }; key.clear(); key.extend(k.iter().flat_map(|n| n.to_le_bytes())); memchr::memchr_iter(b'/', name).chain([name.len()]).enumerate().map(|(k, n)| (n, 4 * k + 4)).collect() }
            else { if apart { key.clear(); key.extend_from_slice(name) } else { fold(name, &mut key) } memchr::memchr_iter(b'/', name).zip(memchr::memchr_iter(b'/', &key)).chain([(name.len(), key.len())]).collect() };
        let sum = |k: usize| xxhash_rust::xxh3::xxh3_128(&key[..k]);
        for &(n, k) in &ends { let folder = dir || n < name.len(); if let Some(&(first, end, is)) = have.get(&sum(k)) { if !(folder && is) { let show = |b: &[u8]| String::from_utf8_lossy(b).into_owned(); v.push((i, if first[..end] == name[..n] { format!("{} comes first in the archive, so {} cannot be {} here", show(first), show(&name[..n]), if is { "anything but a folder" } else { "a folder" }) } else { format!("on this disk {} is the same name as {}, which comes first in the archive", show(&name[..n]), show(&first[..end])) })); continue 'names } } }
        for &(n, k) in &ends { have.entry(sum(k)).or_insert((name, n, dir || n < name.len())); }
    } v.sort_by_key(|x| x.0); v
}
pub fn one_elsewhere<'a>(names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> {
    let names: Vec<_> = names.collect(); let mut key = vec![]; let mut each = |(_, name, dir): (usize, &'a [u8], bool), f: &mut dyn FnMut(u128, &'a [u8], bool)| {
        fold(name, &mut key); for (n, k) in memchr::memchr_iter(b'/', name).zip(memchr::memchr_iter(b'/', &key)).chain([(name.len(), key.len())]) { f(xxhash_rust::xxh3::xxh3_128(&key[..k]), &name[..n], dir || n < name.len()) } };
    // by the sum of the name in capital letters: the first that has it, whether that is a folder, and another one if not both are folders
    let mut have: HashMap<u128, (&[u8], bool, Option<&[u8]>)> = HashMap::new(); for &x in &names { each(x, &mut |k, n, folder| { let h = have.entry(k).or_insert((n, folder, None)); if h.0 != n && !(h.1 && folder) { h.2 = Some(n) } }) }
    // names in the form of a short one, by the folder in which they are; what else is there and could get that name
    let part = |n: &'a [u8]| { let k = memchr::memrchr(b'/', n).map_or(0, |k| k + 1); (&n[..k], &n[k..]) }; let mut up = vec![]; let mut folder_of = |n: &'a [u8]| { fold(part(n).0, &mut up); xxhash_rust::xxh3::xxh3_128(&up) };
    let mut short: HashMap<u128, Vec<(u128, &[u8])>> = HashMap::new(); for (&k, x) in &have { if given(part(x.0).1) { short.entry(folder_of(x.0)).or_default().push((k, x.0)) } }
    if !short.is_empty() { let mut met = vec![]; for (&k, x) in &have { for &(s, n) in short.get(&folder_of(x.0)).into_iter().flatten() { if s != k && could_get(part(x.0).1, part(n).1) { met.push((k, n)); met.push((s, x.0)) } } } met.sort_unstable(); for (k, n) in met { if let Some(h) = have.get_mut(&k) { h.2.get_or_insert(n); } } }
    let mut v = vec![]; for &x in &names { let mut other = None; each(x, &mut |k, n, _| if let (first, _, Some(o)) = have[&k] { other.get_or_insert(if first == n { o } else { first }); }); if let Some(o) = other { v.push((x.0, String::from_utf8_lossy(o).into_owned())) } } v
}
static IN_ORDER: AtomicBool = AtomicBool::new(false);
pub fn in_order() -> bool { IN_ORDER.load(Relaxed) }
/// What kind of file system: `NTFS`, `FAT32`, `exFAT`.
fn kind(f: &File) -> String { let mut b = [0u16; 32]; if unsafe { GetVolumeInformationByHandleW(h(f), null_mut(), 0, null_mut(), null_mut(), null_mut(), b.as_mut_ptr(), 32) } == 0 { return String::new() } String::from_utf16_lossy(&b).trim_end_matches('\0').into() }
/// Has it the form of the short names that a disk gives to files with longer ones, as `PROGRA~1`? Then it can lead to one of those.
fn given(p: &[u8]) -> bool {
    if memchr::memchr(b'~', p).is_none() { return false } let p = String::from_utf8_lossy(p); let (a, b) = p.split_once('.').unwrap_or((&p, "")); let Some((_, n)) = a.rsplit_once('~') else { return false };
    a.chars().count() <= 8 && b.chars().count() <= 3 && !b.contains('.') && !p.contains(' ') && !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())
}
/// Could a disk give the file `name` the short name `short`? That has the first letters (two of them, if many are alike) and the ending. A name that is short itself gets none; what comes of other letters nobody knows.
fn could_get(name: &[u8], short: &[u8]) -> bool {
    if !name.is_ascii() { return true } let bare = &name[name.iter().take_while(|c| matches!(c, b'.' | b' ')).count()..]; let odd = |c: &u8| b" +,;=[]".contains(c); let cut = |p: &[u8]| { let k = memchr::memrchr(b'.', p).unwrap_or(p.len()); let clean = |b: &[u8]| -> Vec<u8> { b.iter().filter(|c| !matches!(c, b' ' | b'.')).map(|c| if odd(c) { b'_' } else { c.to_ascii_uppercase() }).collect() }; let mut end = clean(&p[k..]); end.truncate(3); (k, clean(&p[..k]), end) };
    let ((k, a, end), (_, s, e)) = (cut(bare), cut(short)); if bare.len() == name.len() && k > 0 && k <= 8 && name.len() <= k + 4 && !name[..k].contains(&b'.') && !name.iter().any(odd) { return false } let s = &s[..memchr::memrchr(b'~', &s).unwrap_or(s.len())]; let n = 2.min(a.len()).min(s.len()); end == e && a[..n] == s[..n]
}
/// Has it letters of which a disk that is no NTFS may think in its own way? FAT32 takes many with an accent for those without. Of Chinese, Japanese and Korean there are no two forms.
fn letters(p: &[u8]) -> bool { !p.is_ascii() && String::from_utf8_lossy(p).chars().any(|c| matches!(c as u32, 0x80..0x2e80 | 0xff00..)) }
/// With what a short name begins that is made of this one; None: nobody knows.
fn begin_of(p: &[u8]) -> Option<u8> { p.iter().find(|c| !matches!(c, b'.' | b' ')).filter(|c| c.is_ascii()).map(|c| if b"+,;=[]".contains(c) { b'_' } else { c.to_ascii_uppercase() }) }
/// For each name of `list` a number for each part of it, equal where the disk takes two for one; None: it is refused, and why is in `v`. Folder by folder, for what two folders that are one hold can meet too. Where there is
/// doubt the disk is asked, with the names in the order in which `unpack` makes them: what short name a file gets depends on those before it.
fn ones<'a>(dest: &Path, there: bool, base: &Path, apart: bool, known: bool, list: &[(usize, &'a [u8], bool)], v: &mut Vec<(usize, String)>) -> Vec<Option<Vec<u32>>> {
    let mut trials = Trials(vec![], known); let mut keys: Vec<Option<Vec<u32>>> = vec![Some(vec![]); list.len()]; let mut last = 0u32; let mut fold_of = vec![];
    for depth in 0.. {
        // the parts at this depth, each once: the folder, by its number; the name up to its end; is it a folder. `one`: their numbers
        struct Part<'a> { up: u32, to: &'a [u8], from: usize, dir: bool }
        let mut parts: Vec<Part> = vec![]; let mut number: HashMap<(u32, &[u8]), usize> = HashMap::new(); let mut of = vec![usize::MAX; list.len()];
        for (k, &(_, name, dir)) in list.iter().enumerate() {
            let Some(key) = &keys[k] else { continue }; if key.len() < depth { continue }
            let mut ends = memchr::memchr_iter(b'/', name).chain([name.len()]).skip(depth.max(1) - 1); let from = if depth == 0 { 0 } else { match ends.next() { Some(n) if n < name.len() => n + 1, _ => continue } }; let Some(to) = ends.next() else { continue };
            let up = key.last().copied().unwrap_or(0); let n = *number.entry((up, &name[from..to])).or_insert_with(|| { parts.push(Part { up, to: &name[..to], from, dir: false }); parts.len() - 1 }); parts[n].dir |= dir || to < name.len(); of[k] = n;
        }
        if parts.is_empty() { return keys }
        let mut order: Vec<usize> = (0..parts.len()).collect(); order.sort_by(|&a, &b| { let (x, y) = (&parts[a], &parts[b]); x.up.cmp(&y.up).then(y.dir.cmp(&x.dir)).then_with(|| if x.dir { x.to.cmp(y.to) } else { a.cmp(&b) }) });
        let mut why: HashMap<usize, String> = HashMap::new(); let mut one = vec![0u32; parts.len()];
        for group in order.chunk_by(|&a, &b| parts[a].up == parts[b].up) {
            let mut first: HashMap<Vec<u8>, u32> = HashMap::new(); let mut new = vec![]; // one of each that are the same by the table
            for &n in group { let p = &parts[n].to[parts[n].from..]; if apart { fold_of.clear(); fold_of.extend_from_slice(p) } else if known { fold(p, &mut fold_of) } else { fold_of.clear(); fold_of.extend(p.iter().map(u8::to_ascii_uppercase)) } one[n] = *first.entry(fold_of.clone()).or_insert_with(|| { last += 1; new.push((n, last)); last }) }
            let name = |n: usize| &parts[n].to[parts[n].from..]; let units = |p: &[u8]| String::from_utf8_lossy(p).encode_utf16().count(); let (mut begins, mut long): (HashSet<Option<u8>>, HashSet<usize>) = Default::default();
            for &(n, _) in &new { let p = name(n); if given(p) { begins.insert(begin_of(p)); } if !known && letters(p) { long.insert(units(p)); } }
            let some: Vec<(usize, u32)> = new.into_iter().filter(|&(n, _)| { let p = name(n); !begins.is_empty() && { let b = begin_of(p); b.is_none() || begins.contains(&None) || begins.contains(&b) } || !long.is_empty() && long.contains(&units(p)) }).collect();
            if some.len() > 1 { if let Ok(probe) = Probe::new(base) { let met = probe.meet(some.iter().map(|x| name(x.0))); let same: HashMap<u32, u32> = some.iter().zip(&met).filter(|(x, m)| some[**m].1 != x.1).map(|(x, &m)| (x.1, some[m].1)).collect(); for &n in group { if let Some(&x) = same.get(&one[n]) { one[n] = x } } trials.0.push(probe) } }
            // what is there under another name already
            if there { for &n in group { let p = &parts[n]; let part = &p.to[p.from..]; if !(given(part) || !known && letters(part)) { continue } let Some(real) = path_of(p.to).ok().and_then(|x| called(&dest.join(x))).map(|n| n.to_string_lossy().into_owned()) else { continue };
                let (mut a, mut b) = (vec![], vec![]); fold(part, &mut a); fold(real.as_bytes(), &mut b); if a != b { why.insert(n, format!("on this disk {} is another name of {real}, which is there already", String::from_utf8_lossy(p.to))); } } }
        }
        for (k, &n) in of.iter().enumerate() { if n == usize::MAX { continue } if let Some(w) = why.get(&n) { v.push((list[k].0, w.clone())); keys[k] = None } else { keys[k].as_mut().unwrap().push(one[n]) } }
    } keys
}
/// The name that the folder has: with its own small and capital letters, and the long one for a short one (`ALONGF~1.TXT`).
pub fn called(p: &Path) -> Option<OsString> {
    if p.file_name()?.as_encoded_bytes().iter().any(|c| b"*?<>\"".contains(c)) { return None } // no name has these: `FindFirstFileW` takes them for a pattern
    let w = wide(p).ok()?; let mut d: WIN32_FIND_DATAW = unsafe { zeroed() }; let f = unsafe { FindFirstFileW(w.as_ptr(), &mut d) }; if f == INVALID_HANDLE_VALUE { return None } unsafe { FindClose(f) };
    let n = d.cFileName.iter().position(|&c| c == 0)?; Some(OsString::from_wide(&d.cFileName[..n]))
}
pub fn rules(dir: &Path) -> io::Result<(u64, bool)> { let f = open(dir, 0, false)?; Ok((id_only(&f)?.0, tells_apart(&f))) }
/// An empty folder of ours for a moment, to ask the disk something. The files in it go when they are closed, however the program ends.
struct Probe { dir: PathBuf }
impl Probe {
    fn new(base: &Path) -> io::Result<Probe> { let mut n = 0; loop { let dir = base.join(format!(".glass-names-{}-{n}", std::process::id())); match fs::create_dir(&dir) { Ok(()) => return Ok(Probe { dir }), Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1, Err(e) => return Err(e) } } }
    /// For each name the number of the one before it that the disk takes for the same, or its own.
    fn meet<'a>(&self, names: impl Iterator<Item = &'a [u8]>) -> Vec<usize> {
        let mut held = vec![]; let mut ids: HashMap<Id, usize> = HashMap::new();
        names.enumerate().map(|(k, n)| { let Ok(p) = path_of(n) else { return k }; let p = self.dir.join(p);
            match OpenOptions::new().write(true).access_mode(DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE).create_new(true).custom_flags(FILE_FLAG_DELETE_ON_CLOSE).open(&p) {
                Ok(f) => { if let Ok(i) = id_only(&f) { ids.insert(i, k); } held.push(f); k }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => open(&p, 0, true).and_then(|f| id_only(&f)).ok().and_then(|i| ids.get(&i).copied()).unwrap_or(k), Err(_) => k,
            } }).collect()
    }
}
/// All that were made for one question. None may go before the last one is made: FAT remembers for 15 seconds what short names the files in a deleted folder had, and a new folder in the same place that was made in the
/// same hundredth of a second gets them. For the same reason a moment has to pass before the folders of `unpack` are made. NTFS (`known`) has numbers for its folders that do not come back.
struct Trials(Vec<Probe>, bool);
impl Drop for Trials { fn drop(&mut self) { if !self.0.is_empty() { self.0.clear(); if !self.1 { std::thread::sleep(std::time::Duration::from_millis(30)) } } } }
impl Drop for Probe { fn drop(&mut self) { let _ = patiently(|| fs::remove_dir(&self.dir)); } }
// SAFETY: the callers give what `as_encoded_bytes` gave, cut beside ASCII, or with ASCII added
pub fn word(b: &[u8]) -> &OsStr { unsafe { OsStr::from_encoded_bytes_unchecked(b) } }
/// 200 bytes are never more than 200 units.
pub fn short(name: &OsStr) -> &OsStr { let b = name.as_encoded_bytes(); let mut n = b.len().min(200); while n < b.len() && b[n] & 0xc0 == 0x80 { n -= 1 } word(&b[..n]) }
/// `"..."` is one word for cmd.exe, for PowerShell and for the shell of Git; only what is no plain name needs the form of PowerShell.
pub fn quote(s: &str) -> String {
    if !s.is_empty() && !s.starts_with('-') && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-+:=".contains(&c)) { return s.into() }
    if s.contains(['"', '$', '`']) { format!("'{}'", s.replace('\'', "''")) } else { format!("\"{s}{}\"", if s.ends_with('\\') { "\\" } else { "" }) }
}
pub fn between(c: u8) -> bool { c == b'/' || c == b'\\' }
/// `*`: any letters, `?`: one. The folders are read one after the other; no name has these signs, and `\\?\` in front of a path is none.
pub fn stands_for(p: &Path) -> Option<Vec<PathBuf>> {
    let odd = |c: &OsStr| c.as_encoded_bytes().iter().any(|c| matches!(c, b'*' | b'?')); if !p.components().any(|c| matches!(c, Component::Normal(c) if odd(c))) { return Some(vec![p.into()]) }
    let mut v = vec![PathBuf::new()];
    for c in p.components() { match c {
        Component::Normal(c) if odd(c) => {
            let like: Vec<u16> = folded(c); v = v.iter().flat_map(|d| { let mut names: Vec<OsString> = fs::read_dir(if d.as_os_str().is_empty() { Path::new(".") } else { d }).into_iter().flatten().flatten().map(|e| e.file_name()).filter(|n| fits(&like, &folded(n))).collect(); names.sort(); names.into_iter().map(|n| d.join(n)).collect::<Vec<_>>() }).collect();
        }
        c => { for d in &mut v { d.push(c) } }
    } } v.retain(|p| fs::symlink_metadata(p).is_ok()); (!v.is_empty()).then_some(v)
}
fn folded(n: &OsStr) -> Vec<u16> { n.encode_wide().map(|c| unsafe { RtlUpcaseUnicodeChar(c) }).collect() }
fn fits(like: &[u16], n: &[u16]) -> bool {
    let (mut i, mut k, mut star) = (0, 0, None);
    while k < n.len() { if i < like.len() && like[i] == b'*' as u16 { star = Some((i, k)); i += 1 } else if i < like.len() && (like[i] == b'?' as u16 || like[i] == n[k]) { i += 1; k += 1 } else if let Some((s, at)) = star { i = s + 1; k = at + 1; star = Some((s, at + 1)) } else { return false } }
    like[i..].iter().all(|&c| c == b'*' as u16)
}
/// cmd.exe knows no '...': `'*.csv'` becomes `"*.csv"`, and quotes inside it `'...'`. A text in a condition, such as `host = 'om2'`, stays as it is.
pub fn typed_here(help: &str) -> Cow<'_, str> {
    let (mut o, mut rest, mut before) = (String::new(), help, ' ');
    while let Some(c) = rest.chars().next() {
        let open = matches!(c, '\'' | '"') && matches!(before, ' ' | '=' | '(' | '\n'); let end = if open { rest[1..].find(c).filter(|&n| n > 0 && !rest[1..=n].contains('\n')) } else { None };
        let Some(n) = end else { o.push(c); before = c; rest = &rest[c.len_utf8()..]; continue }; let inner = &rest[1..=n]; let after = o.trim_end();
        let word = c == '\'' && (inner.contains([' ', ',', '*', '?', '{', '|', '<', '>', '(', '[']) || inner.len() > 1 && inner.ends_with('/')) && !after.ends_with('~') && !after.ends_with("in (") && (!after.ends_with(',') || inner.starts_with("/*") || inner.starts_with("**/") || inner.ends_with('/')) && (!after.ends_with('=') || o.ends_with('='));
        if word { o.push('"'); if inner.contains('{') { o += &inner.replace('"', "\\\"") } else { o += &inner.replace('"', "'") } o.push('"') } else { o += &rest[..n + 2] } before = c; rest = &rest[n + 2..];
    }
    let o = o.replace("put the whole condition in '...', and texts inside it in \"...\"", "put the whole condition in \"...\", and texts inside it in '...'"); if o == help { help.into() } else { o.into() }
}
// These work in cmd and in PowerShell. `mkdir` and `move` of cmd take what follows a `/` for an option.
pub fn to_make_dir(p: &str) -> String { format!("mkdir {}", p.replace('/', "\\")) }
pub fn to_touch(p: &str) -> String { let p = if p.starts_with('\'') { p.into() } else { format!("'{}'", p.trim_matches('"').replace('\'', "''")) }; format!("powershell \"(Get-Item -Force -LiteralPath {}).LastWriteTime=Get-Date\"", p.replace('/', "\\")) }
/// PowerShell takes what follows `"..."` for another word.
pub fn all_in(p: &str) -> String { match p.strip_suffix('"').or(p.strip_suffix('\'')) { Some(s) => format!("{s}/.{}", &p[s.len()..]), None => format!("{p}/.") } }
pub fn to_rename(from: &str, to: &str, then: &str) -> String { format!("move {} {}   and then: {then}", from.replace('/', "\\"), to.replace('/', "\\")) }

// ---- new files
pub fn new_file(p: &Path) -> io::Result<File> { OpenOptions::new().read(true).write(true).create_new(true).open(p) }
pub fn new_dir(p: &Path) -> io::Result<()> { fs::create_dir(p) }
pub fn nameless(_: &Path) -> io::Result<File> { Err(ErrorKind::Unsupported.into()) }
pub fn can_give_name() -> bool { false }
pub fn give_name(_: &File, _: &Path) -> io::Result<()> { Err(ErrorKind::Unsupported.into()) }
pub fn scratch(dir: &Path) -> io::Result<File> {
    let mut n = 0; loop { let t = dir.join(format!(".glass-stdin-{}-{n}", std::process::id())); match OpenOptions::new().read(true).write(true).create_new(true).custom_flags(FILE_FLAG_DELETE_ON_CLOSE).attributes(FILE_ATTRIBUTE_TEMPORARY).open(&t) { Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1, r => return r } }
}
/// Virus scanners and the search of Windows open new files for a moment, and nothing in a folder may be open when it is renamed: so what is refused for that reason is tried again for two seconds.
fn patiently<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut wait = 5; loop { match f() { Err(e) if matches!(code(&e), ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION) && wait < 1000 => { std::thread::sleep(Duration::from_millis(wait)); wait *= 2 } r => return r } }
}
pub fn place(from: &Path, to: &Path) -> io::Result<()> { stays(from)?; let (a, b) = (wide(from)?, wide(to)?); patiently(|| done(unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), MOVEFILE_WRITE_THROUGH) }).map_err(|e| if code(&e) == ERROR_ACCESS_DENIED && fs::symlink_metadata(to).is_ok() { ErrorKind::AlreadyExists.into() } else { e })) }
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    drop(patiently(|| open(from, DELETE | SYNCHRONIZE, true))?); // before the system is told not to delete it any more
    stays(from)?; let (a, b) = (wide(from)?, wide(to)?); let name = size_of::<u16>() * (b.len() - 1);
    // a FILE_RENAME_INFO with room for the name; readers of the old file keep it, and it may be read-only, which Windows 10 can only since 2018 (1809)
    let mut x = vec![0u64; (size_of::<FILE_RENAME_INFO>() + name).div_ceil(8) + 1]; let p = x.as_mut_ptr().cast::<FILE_RENAME_INFO>(); unsafe { (*p).FileNameLength = name as u32; std::ptr::copy_nonoverlapping(b.as_ptr(), (&raw mut (*p).FileName).cast::<u16>(), b.len()) }
    let alone = LET_GO.lock().unwrap().take().filter(|x| x.0 == to);
    patiently(|| { if let Some((_, was)) = &alone { if stamp_at(to, &fs::symlink_metadata(to)?)? != *was { return Err(io::Error::other("another program changed it just now, so it was left alone")) } }
        let f = open(from, DELETE | SYNCHRONIZE, true)?; let go = |flags: u32| done(unsafe { (*p).Anonymous.Flags = 1 | 2 | flags /* replace, POSIX semantics */; SetFileInformationByHandle(h(&f), FileRenameInfoEx, p.cast(), (x.len() * 8) as u32) });
        match go(0x40).or_else(|e| if code(&e) == ERROR_INVALID_PARAMETER { go(0) } else { Err(e) }) {
        Err(e) if matches!(code(&e), ERROR_INVALID_PARAMETER | ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_CALL_NOT_IMPLEMENTED) => { drop(f); done(unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }) } r => r } })
        .map_err(|e| if alone.is_some() && matches!(code(&e), ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION) { io::Error::other("another program has it open, and on this disk it cannot be replaced then") } else { e })
}
/// The archive that `let_go` closed, as it was then. FAT, exFAT and some disks of other computers replace nothing that is open, also not by the one who has it open.
static LET_GO: Mutex<Option<(PathBuf, Stamp)>> = Mutex::new(None);
pub fn let_go(held: &mut Option<File>, dest: &Path) -> io::Result<()> {
    let Some(f) = held.as_ref().filter(|f| !at_once(f)) else { return Ok(()) }; let s = stamp(f, &f.metadata()?)?; *LET_GO.lock().unwrap() = Some((dest.into(), s)); *held = None; Ok(())
}
pub fn take_place(_: &File, t: &Path, dest: &Path, _: bool) -> io::Result<()> { replace(t, dest)?; let _ = fs::remove_file(stream(dest)); Ok(()) }
/// The file that is not complete, and a handle of it that deletes it when it is closed: the system closes it, however the program ends. None: this disk cannot take that back; then only Ctrl-C deletes it.
static UNFINISHED: Mutex<Option<(PathBuf, Option<File>)>> = Mutex::new(None);
pub fn unfinished(p: Option<&Path>) {
    static ONCE: std::sync::Once = std::sync::Once::new(); ONCE.call_once(|| { unsafe { SetConsoleCtrlHandler(Some(ended), 1) }; });
    let new = p.and_then(|p| { let p = std::path::absolute(p).ok()?; let able = open(&p, 0, true).is_ok_and(|f| at_once(&f));
        let f = if able { OpenOptions::new().access_mode(DELETE).custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT).open(&p).ok() } else { None }; Some((p, f)) });
    *UNFINISHED.lock().unwrap() = new;
}
unsafe extern "system" fn ended(_: u32) -> i32 { if let Ok(mut u) = UNFINISHED.try_lock() { if let Some((p, None)) = u.take() { let _ = fs::remove_file(p); } } 0 }
/// Before it gets its last name: it is not deleted any more. If that cannot be done nothing is renamed, so that nothing takes the place of an archive and then goes away.
fn stays(p: &Path) -> io::Result<()> {
    let mut u = UNFINISHED.lock().unwrap(); let Some((q, held)) = &*u else { return Ok(()) };
    if std::path::absolute(p).is_ok_and(|p| p != *q) { let same = match held { Some(f) => id_only(f)? == id_only(&open(p, 0, true)?)?, None => false }; if !same { return Ok(()) } }
    if let Some((_, Some(f))) = &*u { tell(f, FileDispositionInfoEx, &FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_FLAG_DO_NOT_DELETE | FILE_DISPOSITION_FLAG_ON_CLOSE })?; } *u = None; drop(u); fs::symlink_metadata(p).map(|_| ())
}
pub fn sync_dir(dir: &Path) { if let Ok(d) = open(dir, GENERIC_WRITE, false) { let _ = d.sync_all(); } }

// ---- files that are there

/// Is it a link, a junction, or something else that leads to another place? Files that are only in the cloud, or packed by the system, are none, though they are made the same way. Gives the kind.
fn leads(f: &File) -> Option<u32> { let t: FILE_ATTRIBUTE_TAG_INFO = info(f, FileAttributeTagInfo).ok()?; (t.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && t.ReparseTag & 0x2000_0000 != 0).then_some(t.ReparseTag) }
const JUNCTION: u32 = 0xa000_0003;
fn itself(p: &Path, o: &mut OpenOptions) -> io::Result<File> {
    let f = o.clone().custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(p)?; if leads(&f).is_some() { return Err(io::Error::other("it is a link")) }
    if !info::<FILE_ATTRIBUTE_TAG_INFO>(&f, FileAttributeTagInfo).is_ok_and(|t| t.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0) { return Ok(f) }
    let g = o.open(p)?; if id(&f)? == id(&g)? { Ok(g) } else { Err(io::Error::other("it is a link")) } // read as every program does, so that its content is fetched
}
pub fn open_itself(p: &Path) -> io::Result<File> { itself(p, OpenOptions::new().read(true)) }
pub fn open_at_once(p: &Path) -> io::Result<File> { File::open(p) }
pub fn open_to_write(p: &Path) -> io::Result<File> { itself(p, OpenOptions::new().write(true)) }
pub fn open_dir(p: &Path) -> io::Result<File> { open(p, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE, false) }
/// As `std::os::unix::fs::FileExt`. Every call has its own place, so threads do not disturb each other; but where the file stands for `Read` and `Write` is moved.
pub trait At { fn read_at(&self, b: &mut [u8], at: u64) -> io::Result<usize>; fn read_exact_at(&self, b: &mut [u8], at: u64) -> io::Result<()>; fn write_all_at(&self, b: &[u8], at: u64) -> io::Result<()>; }
/// The number of bytes for one call has 32 bits.
const MOST: usize = 1 << 30;
impl At for File {
    fn read_at(&self, b: &mut [u8], at: u64) -> io::Result<usize> { let n = b.len().min(MOST); match self.seek_read(&mut b[..n], at) { Err(e) if code(&e) == ERROR_INVALID_PARAMETER => sectors(self, b, at), r => r } }
    fn read_exact_at(&self, mut b: &mut [u8], mut at: u64) -> io::Result<()> { while !b.is_empty() { match self.read_at(b, at) { Ok(0) => return Err(ErrorKind::UnexpectedEof.into()), Ok(n) => { b = &mut b[n..]; at += n as u64 } Err(e) if e.kind() == ErrorKind::Interrupted => {} Err(e) => return Err(e) } } Ok(()) }
    fn write_all_at(&self, mut b: &[u8], mut at: u64) -> io::Result<()> { while !b.is_empty() { match self.seek_write(&b[..b.len().min(MOST)], at) { Ok(0) => return Err(ErrorKind::WriteZero.into()), Ok(n) => { b = &b[n..]; at += n as u64 } Err(e) if e.kind() == ErrorKind::Interrupted => {} Err(e) => return Err(e) } } Ok(()) }
}
pub fn bad_spot(e: &io::Error) -> bool { matches!(code(e), ERROR_CRC | ERROR_IO_DEVICE | ERROR_SECTOR_NOT_FOUND | ERROR_READ_FAULT | ERROR_SEEK) }
/// Past the memory of the system: it never forgets a file that somebody has open in the usual way, and we have.
pub fn from_disk(f: &File) -> io::Result<Option<File>> {
    // what Windows compresses it reads through its memory whatever the handle asks for. An archive of this run is not compressed; another one stays as it is, for a handle that only reads cannot change that
    let packed = || f.metadata().is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_COMPRESSED != 0); if packed() { uncompressed(f); let _ = f.sync_all(); if packed() { return Ok(None) } }
    let g = unsafe { ReOpenFile(h(f), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, FILE_FLAG_NO_BUFFERING) }; if g == INVALID_HANDLE_VALUE { return Ok(None) }
    let g = unsafe { File::from_raw_handle(g as _) }; match sectors(&g, &mut [0], 0) { Err(e) if !bad_spot(&e) => Ok(None), _ => Ok(Some(g)) } // a spot that cannot be read is no reason to look into the memory instead
}
pub fn uncompressed(f: &File) { let (how, mut n) = (COMPRESSION_FORMAT_NONE, 0); unsafe { DeviceIoControl(h(f), FSCTL_SET_COMPRESSION, (&raw const how).cast(), size_of_val(&how) as u32, null_mut(), 0, &mut n, null_mut()) }; }
/// Such a file gives only whole sectors, and only into memory that begins like one; anything else is an invalid parameter. `PART` is a multiple of the sectors of every disk.
fn sectors(f: &File, b: &mut [u8], at: u64) -> io::Result<usize> {
    const PART: usize = 64 << 10; let skip = (at % PART as u64) as usize; let n = (skip + b.len().min(1 << 20)).next_multiple_of(PART); let mut v = vec![0u8; n + PART]; let k = v.as_ptr().align_offset(PART); let v = &mut v[k..k + n];
    let n = f.seek_read(v, at - skip as u64)?.saturating_sub(skip).min(b.len()); b[..n].copy_from_slice(&v[skip..skip + n]); Ok(n)
}

/// When each file was made of which `id`, `id_at` or `id_of` was asked: see `is`.
static MADE: Mutex<Option<HashMap<Id, u64>>> = Mutex::new(None);
fn known(f: &File) -> io::Result<Id> { let id = id_only(f)?; if let Ok(m) = info::<FILE_BASIC_INFO>(f, FileBasicInfo) { let mut k = MADE.lock().unwrap(); let k = k.get_or_insert_default(); if k.len() > 1000 { k.clear() } k.insert(id, m.CreationTime as u64); } Ok(id) }
fn id_only(f: &File) -> io::Result<Id> {
    // the number has 128 bits; on NTFS the upper half is empty
    if let Ok(x) = info::<FILE_ID_INFO>(f, FileIdInfo) { let b = x.FileId.Identifier; let n = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap()); return Ok((x.VolumeSerialNumber, if n(&b[8..]) == 0 { n(&b[..8]) } else { xxhash_rust::xxh3::xxh3_64(&b) })) }
    unsafe { let mut x: BY_HANDLE_FILE_INFORMATION = zeroed(); done(GetFileInformationByHandle(h(f), &mut x))?; Ok((x.dwVolumeSerialNumber as u64, (x.nFileIndexHigh as u64) << 32 | x.nFileIndexLow as u64)) }
}
pub fn id(f: &File) -> io::Result<Id> { known(f) }
pub fn id_at(p: &Path) -> io::Result<Id> { known(&open(p, 0, false)?) }
pub fn one_name(_: &Metadata) -> bool { false }
pub fn id_of(_: &Metadata, p: impl FnOnce() -> PathBuf) -> io::Result<Id> { known(&open(&p(), 0, true)?) }
/// Opened is only what was made at the same moment: that stands in the folder, and is the same under every name of a file.
pub fn is(m: &Metadata, p: impl FnOnce() -> PathBuf, id: Id) -> bool { if MADE.lock().unwrap().as_ref().and_then(|k| k.get(&id)).is_some_and(|&t| t != m.creation_time()) { return false } open(&p(), 0, true).and_then(|f| id_only(&f)).is_ok_and(|x| x == id) }
pub fn disk_of(_: &Metadata, p: &Path) -> io::Result<u64> { Ok(id_only(&open(p, 0, true)?)?.0) }
/// What stands in the folder may be old: a file with two names, or one that is being written to, or the time of a folder, is told right only by itself. Without that `add` could take a log that has grown for unchanged.
pub fn metadata(e: &DirEntry) -> io::Result<Metadata> { fs::symlink_metadata(e.path()) }
pub fn regular(f: &File) -> io::Result<Option<Metadata>> { match unsafe { SetLastError(0); GetFileType(h(f)) } { FILE_TYPE_DISK => f.metadata().map(Some), 0 => { let e = io::Error::last_os_error(); if code(&e) == 0 { Ok(None) } else { Err(e) } } _ => Ok(None) } }

/// Seconds from 1601, where Windows begins to count, to 1970, and steps in a second.
const BEGIN: i64 = 11_644_473_600; const STEPS: i64 = 10_000_000;
fn since(t: i64) -> (i64, u32) { (t.div_euclid(STEPS) - BEGIN, t.rem_euclid(STEPS) as u32 * 100) }
/// The nearest time that Windows can hold. 0 would mean: leave it as it is.
fn steps((s, nanos): (i64, u32)) -> i64 { ((s as i128 + BEGIN as i128) * STEPS as i128 + (nanos.min(999_999_999) / 100) as i128).clamp(1, i64::MAX as i128) as i64 }
pub fn stamp(f: &File, _: &Metadata) -> io::Result<Stamp> {
    let (b, s): (FILE_BASIC_INFO, FILE_STANDARD_INFO) = (info(f, FileBasicInfo)?, info(f, FileStandardInfo)?); let t = |t| { let (s, n) = since(t); (s, n as i64) };
    Ok(Stamp { id: id_only(f)?, size: s.EndOfFile as u64, mtime: t(b.LastWriteTime), ctime: t(b.ChangeTime), links: s.NumberOfLinks as u64 })
}
/// A link to a folder is deleted as a folder is.
pub fn remove_link(p: &Path) -> io::Result<()> { if fs::symlink_metadata(p)?.file_type().is_symlink_dir() { fs::remove_dir(p) } else { fs::remove_file(p) } }
/// A name is only gone when nobody has it open any more, and then ChangeTime moves. So the file is not held by this name, but opened by its number afterwards, which goes over one that is left.
pub fn delete_name(p: &Path) -> io::Result<Option<Stamp>> {
    let number = open(p, 0, true).and_then(|f| info::<FILE_ID_INFO>(&f, FileIdInfo)).ok(); let near = p.parent().map(|d| if d.as_os_str().is_empty() { Path::new(".") } else { d }).and_then(|d| open(d, FILE_READ_ATTRIBUTES | SYNCHRONIZE, false).ok()); fs::remove_file(p)?;
    let (Some(n), Some(near)) = (number, near) else { return Ok(None) }; let d = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: ExtendedFileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { ExtendedFileId: n.FileId } };
    let g = unsafe { OpenFileById(h(&near), &d, FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, null(), FILE_FLAG_OPEN_REPARSE_POINT) }; if g == INVALID_HANDLE_VALUE { return Ok(None) }
    let f = unsafe { File::from_raw_handle(g as _) }; Ok(f.metadata().and_then(|m| stamp(&f, &m)).ok())
}
/// Who opens a file and does not allow others to write is refused as long as somebody has it open to write.
pub fn written_to(p: &Path) -> Option<bool> { match OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(p) { Ok(_) => Some(false), Err(e) if code(&e) == ERROR_SHARING_VIOLATION => Some(true), Err(_) => None } }
/// As above, without the way through the folders.
pub fn written_by(f: &File) -> Option<bool> {
    let g = unsafe { ReOpenFile(h(f), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_DELETE, FILE_FLAG_OPEN_REPARSE_POINT) }; if g != INVALID_HANDLE_VALUE { drop(unsafe { File::from_raw_handle(g as _) }); return Some(false) }
    (code(&io::Error::last_os_error()) == ERROR_SHARING_VIOLATION).then_some(true)
}
pub fn stamp_at(p: &Path, m: &Metadata) -> io::Result<Stamp> { stamp(&open(p, 0, true)?, m) }
pub fn mtime(m: &Metadata) -> (i64, u32) { since(m.last_write_time() as i64) }
pub fn set_time(f: &File, t: (i64, u32)) -> io::Result<()> {
    let set = |t: i64| { let t = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }; done(unsafe { SetFileTime(h(f), null(), null(), &t) }) }; let t = steps(t);
    match set(t) { Err(e) if code(&e) == ERROR_INVALID_PARAMETER => { let _ = set(t.clamp(steps((315_619_200, 0)), steps((4_354_732_800, 0)))); Ok(()) } r => r } // FAT holds 1980 to 2107
}
/// -1 means: this handle leaves it alone.
pub fn keep_time(f: &File) { let t = FILETIME { dwLowDateTime: u32::MAX, dwHighDateTime: u32::MAX }; unsafe { SetFileTime(h(f), null(), null(), &t) }; }
pub fn same_time(a: (i64, u32), b: (i64, u32)) -> bool { a == b || steps(a) == steps(b) }
fn read_only(attributes: u32) -> bool { attributes & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_DIRECTORY) == FILE_ATTRIBUTE_READONLY }
pub fn mode(m: &Metadata) -> u32 { if m.is_dir() { 0o755 } else if read_only(m.file_attributes()) { 0o444 } else { 0o644 } }
/// All that is left of permissions here is whether the owner may write to a file.
pub fn same_mode(a: u32, b: u32, dir: bool) -> bool { dir || (a ^ b) & 0o200 == 0 }
pub fn mode_again(was: u32, now: u32, dir: bool) -> u32 { if same_mode(was, now, dir) { was } else if now & 0o200 == 0 { was & !0o222 } else { was | 0o200 } }
pub fn set_mode(f: &File, mode: u32) -> io::Result<()> {
    let mut b: FILE_BASIC_INFO = info(f, FileBasicInfo)?; let a = b.FileAttributes; if a & FILE_ATTRIBUTE_DIRECTORY != 0 || read_only(a) == (mode & 0o200 == 0) { return Ok(()) }
    b = FILE_BASIC_INFO { FileAttributes: match a ^ FILE_ATTRIBUTE_READONLY { 0 => FILE_ATTRIBUTE_NORMAL, a => a }, ..unsafe { zeroed() } }; tell(f, FileBasicInfo, &b) // times that are 0 stay as they are
}
pub fn set_mode_at(p: &Path, mode: u32) -> io::Result<()> { if fs::metadata(p)?.is_dir() { return Ok(()) } set_mode(&open(p, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE, false)?, mode) }
pub fn usual_mode() -> u32 { 0o755 }

/// `C:/x` for `C:\x`, also where Windows writes `\\?\C:\x`; a share stays recognizable as `//server/share`.
pub fn read_link(p: &Path) -> io::Result<Vec<u8>> {
    let t = fs::read_link(p)?; let b = name_of(&t); if let Some(r) = b.strip_prefix(b"//?/UNC/") { return Ok([b"//", r].concat()) } let r = b.strip_prefix(b"//?/").unwrap_or(&b);
    if r.starts_with(b"Volume{") { return Err(io::Error::other("another disk is mounted here")) } let mut r = r.to_vec();
    // a link to a folder that is not there now: `/` at the end keeps what kind of link it is
    if !r.ends_with(b"/") && fs::symlink_metadata(p)?.file_type().is_symlink_dir() && !fs::metadata(p).is_ok_and(|m| m.is_dir()) { r.push(b'/') } Ok(r)
}
/// Whether the folder is there may have changed since: the `/` alone makes no other link.
pub fn leads_to(p: &Path, target: &[u8]) -> bool { let end = |t: &[u8]| t.strip_suffix(b"/").unwrap_or(t).to_vec(); read_link(p).is_ok_and(|t| end(&t) == end(target)) }
/// Why this target is not written down; None: it is fine.
fn far(t: &[u8]) -> Option<String> {
    if t.starts_with(b"//") || t.starts_with(b"\\\\") { return Some("the link leads to another computer, to which Windows would send your login".into()) }
    let rest = match t { [c, b':', b'/', r @ ..] if c.is_ascii_alphabetic() => r, _ => t }; if rest.is_empty() && t.len() > 1 { return None } if t.is_empty() { return Some("the link leads nowhere".into()) }
    rest.split(|&c| c == b'/').filter(|p| !matches!(*p, b"" | b"." | b"..")).find_map(bad).map(|why| format!("the link leads to {}: {why}", String::from_utf8_lossy(t)))
}
/// A link to a folder is another thing than one to a file: what it leads to decides, where it is made or where it will be, or a `/` at its end. If there is nothing it is one to a file, until a link to a folder is made there.
pub fn make_link(target: &[u8], at: &Path, to_be: &Path, time: (i64, u32)) -> io::Result<Option<String>> {
    if let Some(why) = far(target) { return Ok(Some(why)) } let name: Vec<u16> = match std::str::from_utf8(target) { Ok(s) => s.encode_utf16().collect(), Err(_) => match halves(target) { Some(v) => v, None => return Ok(Some("the link leads to a name that is not text (UTF-8)".into())) } };
    let folder = target.len() > 1 && target.ends_with(b"/"); let name = if folder && !target.ends_with(b":/") { &name[..name.len() - 1] } else { &name[..] }; let t = PathBuf::from(OsString::from_wide(&name.iter().map(|&c| if c == b'/' as u16 { b'\\' as u16 } else { c }).collect::<Vec<_>>()));
    let link = Waiting { leads: leads_where(&t, at, to_be), at: at.into(), t, time }; let folder = folder || link.to_folder();
    match link.make(folder) { Ok(()) => {} Err(e) => return match code(&e) { ERROR_PRIVILEGE_NOT_HELD => Ok(Some(NO_LINKS.into())), ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED => Ok(Some("this disk has no links".into())), ERROR_INVALID_REPARSE_DATA | ERROR_FILENAME_EXCED_RANGE => Ok(Some("it leads to a path that is longer than Windows allows in a link".into())), _ => Err(e) } }
    let mut waiting = WAITING.lock().unwrap(); if !folder { for p in link.leads.clone() { waiting.entry(key(&p)).or_default().push(link.clone()) } return Ok(None) }
    let mut new = vec![link]; while let Some(l) = new.pop() {
        let k = key(&std::path::absolute(&l.at)?); let below = [&k[..], &[b'\\' as u16]].concat(); let mut found: Vec<Vec<u16>> = waiting.contains_key(&k).then(|| k.clone()).into_iter().collect(); found.extend(waiting.range(below.clone()..).map(|x| x.0).take_while(|x| x.starts_with(&below)).cloned());
        for k in found { for l in waiting.remove(&k).unwrap() { if !l.to_folder() { waiting.entry(k.clone()).or_default().push(l) } else if fs::symlink_metadata(&l.at).is_ok_and(|m| m.file_type().is_symlink_file()) { fs::remove_file(&l.at)?; l.make(true)?; new.push(l) } } }
    } Ok(None)
}
const NO_LINKS: &str = "Windows does not let you make links; the developer mode in its settings allows it, or run glass as an administrator";
/// A link that is to be made, or was made as one to a file though a folder may still come. `leads`: where it leads now, and where what will be there stands until then.
#[derive(Clone)] struct Waiting { t: PathBuf, at: PathBuf, leads: Vec<PathBuf>, time: (i64, u32) }
impl Waiting {
    fn to_folder(&self) -> bool { self.leads.iter().any(|p| fs::metadata(p).is_ok_and(|m| m.is_dir()) || fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink_dir())) }
    fn make(&self, folder: bool) -> io::Result<()> {
        if folder { std::os::windows::fs::symlink_dir(&self.t, &self.at)? } else { std::os::windows::fs::symlink_file(&self.t, &self.at)? }
        if let Ok(f) = open(&self.at, FILE_WRITE_ATTRIBUTES | SYNCHRONIZE, true) { let _ = set_time(&f, self.time); } Ok(())
    }
}
/// Those made as links to files, by the path to which they lead.
static WAITING: Mutex<BTreeMap<Vec<u16>, Vec<Waiting>>> = Mutex::new(BTreeMap::new());
fn key(p: &Path) -> Vec<u16> { folded(p.as_os_str()) }
/// `at` and `to_be` end the same: a complete path into the folder that is unpacked leads, until that has its place, into the folder where it is made.
fn leads_where(t: &Path, at: &Path, to_be: &Path) -> Vec<PathBuf> {
    let from = |p: &Path| p.parent().and_then(|d| std::path::absolute(d.join(t)).ok()); let mut v: Vec<PathBuf> = from(at).into_iter().chain(from(to_be)).collect();
    if let (Ok(a), Ok(b)) = (std::path::absolute(at), std::path::absolute(to_be)) { let n = a.components().rev().zip(b.components().rev()).take_while(|x| x.0 == x.1).count(); if let (Some(a), Some(b)) = (a.ancestors().nth(n), b.ancestors().nth(n)) { let x = v.last().and_then(|p| p.strip_prefix(b).ok()).map(|r| a.join(r)); v.extend(x) } }
    v.dedup(); v
}

// ---- whom a file belongs to, and what else it has

/// Nothing is made of owners here: a new file belongs to whom Windows says, and the metadata do not tell. Folders and files that look like ours but are somebody else's hold only what that one put there.
pub type Owner = ();
pub type OwnerNames = ();
pub fn mine(_: &Metadata) -> bool { true }
pub fn same_owner(_: &Metadata, _: &Metadata) -> bool { true }
pub fn born(_: &Path) -> Option<Owner> { None }
pub fn foreign(_: &Metadata, _: Option<Owner>, _: &mut OwnerNames) -> Option<String> { None }
/// The names of the streams that a file or folder has beside its content.
fn streams(p: &Path) -> io::Result<Vec<String>> {
    let p = wide(p)?; let mut v = vec![]; unsafe {
        let mut d: WIN32_FIND_STREAM_DATA = zeroed(); let f = FindFirstStreamW(p.as_ptr(), FindStreamInfoStandard, (&raw mut d).cast(), 0);
        if f == INVALID_HANDLE_VALUE { let e = io::Error::last_os_error(); return if matches!(code(&e), ERROR_HANDLE_EOF | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION | ERROR_CALL_NOT_IMPLEMENTED) { Ok(v) } else { Err(e) } } // none, or a disk that has no such thing
        loop { let n = d.cStreamName.iter().position(|&c| c == 0).unwrap_or(d.cStreamName.len()); let n = String::from_utf16_lossy(&d.cStreamName[..n]); if n != "::$DATA" { v.push(n) } if FindNextStreamW(f, (&raw mut d).cast()) == 0 { break } } FindClose(f);
    } Ok(v)
}
/// The access list of an open file, as the system writes it down. None: this disk has none.
fn access(f: &File) -> io::Result<Option<Vec<u64>>> {
    if abilities(f) & ACCESS_LISTS == 0 { Ok(None) } else { security(f, DACL_SECURITY_INFORMATION).map(Some) }
}
fn security(f: &File, what: u32) -> io::Result<Vec<u64>> {
    let mut n = 0; unsafe { GetKernelObjectSecurity(h(f), what, null_mut(), 0, &mut n) }; let mut b = vec![0u64; (n as usize).div_ceil(8).max(1)]; done(unsafe { GetKernelObjectSecurity(h(f), what, b.as_mut_ptr().cast(), n, &mut n) })?; Ok(b)
}
/// An entry of an access list: whether somebody may or may not, what comes along, what for, and who.
type Entry = (u8, u8, u32, Vec<u8>);
unsafe fn entries(acl: *const ACL) -> Vec<Entry> {
    let mut v = vec![]; for i in 0..(*acl).AceCount as u32 {
        let mut a = null_mut::<c_void>(); if GetAce(acl, i, &mut a) == 0 { continue } let head = *a.cast::<ACE_HEADER>(); let b = std::slice::from_raw_parts(a.cast::<u8>(), head.AceSize as usize);
        let mut what = u32::from_le_bytes(b[4..8].try_into().unwrap()); for (all, each) in [(GENERIC_ALL, FILE_ALL_ACCESS), (GENERIC_READ, FILE_GENERIC_READ), (GENERIC_WRITE, FILE_GENERIC_WRITE), (GENERIC_EXECUTE, FILE_GENERIC_EXECUTE)] { if what & all != 0 { what = what & !all | each } }
        let mut who = b[8..].to_vec(); if who.len() == 20 && who[..12] == [1, 3, 0, 0, 0, 0, 0, 5, 5, 0, 0, 0] { who.truncate(12) } // whoever is logged on: another number each time
        v.push((head.AceType, head.AceFlags, what, who));
    } v
}
/// What a new file, or folder, would get in the folder of this one.
fn usual(p: &Path, dir: bool, owner: Option<&[u64]>) -> io::Result<Vec<Entry>> {
    let up = p.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")); let from = security(&open(up, READ_CONTROL, false)?, OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION)?;
    unsafe {
        let mut t = null_mut(); done(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t))?; let t = File::from_raw_handle(t as _); let map = GENERIC_MAPPING { GenericRead: FILE_GENERIC_READ, GenericWrite: FILE_GENERIC_WRITE, GenericExecute: FILE_GENERIC_EXECUTE, GenericAll: FILE_ALL_ACCESS };
        let mut new: PSECURITY_DESCRIPTOR = null_mut(); done(CreatePrivateObjectSecurityEx(from.as_ptr() as _, owner.map_or(null_mut(), |o| o.as_ptr() as _), &mut new, null(), dir as i32, SEF_DACL_AUTO_INHERIT | SEF_AVOID_OWNER_CHECK | SEF_AVOID_PRIVILEGE_CHECK, h(&t), &map))?;
        let v = list_of(new).map(|l| entries(l)); DestroyPrivateObjectSecurity(&raw mut new); Ok(v.unwrap_or_default())
    }
}
/// The entries of a list. None: there is no list, and everybody may do everything.
unsafe fn list_of(d: PSECURITY_DESCRIPTOR) -> Option<*mut ACL> { let (mut acl, mut is, mut x) = (null_mut::<ACL>(), 0, 0); (GetSecurityDescriptorDacl(d, &mut is, &mut acl, &mut x) != 0 && is != 0 && !acl.is_null()).then_some(acl) }
/// Does it belong to this user, or to a group of this user? The descriptor holds the owner.
fn ours(d: &[u64]) -> bool { let (mut o, mut x, mut is) = (null_mut(), 0, 0); unsafe { GetSecurityDescriptorOwner(d.as_ptr() as PSECURITY_DESCRIPTOR, &mut o, &mut x) != 0 && !o.is_null() && CheckTokenMembership(null_mut(), o, &mut is) != 0 && is != 0 } }
/// Does it hold more than what a new one in its place would get? Entries that came from a folder mostly say so; on some disks they do not, and have to be compared.
fn of_its_own(f: &File, list: &[u64], p: &Path, dir: bool) -> io::Result<bool> {
    let d = list.as_ptr() as PSECURITY_DESCRIPTOR; let (mut control, mut x) = (0, 0); if unsafe { GetSecurityDescriptorControl(d, &mut control, &mut x) } != 0 && control & SE_DACL_PROTECTED != 0 { return Ok(true) }
    let Some(l) = (unsafe { list_of(d) }) else { return Ok(true) }; let mut v = unsafe { entries(l) }; v.retain(|e| e.1 as u32 & INHERITED_ACE == 0); if v.is_empty() { return Ok(false) }
    // It is the usual one if each entry is in the list that a new one would get, and each of that list here: it may allow neither more nor less. An entry may also lie within another for the same user, as the system joins two
    // into one when it can; but not where somebody may not do something, for then the order counts.
    let all = unsafe { entries(l) }; let flags = |e: &Entry| e.1 & !(INHERITED_ACE as u8);
    let same = |new: Vec<Entry>| { let never = new.iter().chain(&all).any(|n| n.0 != 0); let within = |e: &Entry, n: &Entry| (e.0, flags(e), e.2, &e.3) == (n.0, flags(n), n.2, &n.3) || !never && (flags(e) | flags(n)) & !3 == 0 && flags(e) & !flags(n) == 0 && e.2 & !n.2 == 0 && e.3 == n.3; v.iter().all(|e| new.iter().any(|n| within(e, n))) && new.iter().all(|n| all.iter().any(|e| within(n, e))) };
    if same(usual(p, dir, None)?) { return Ok(false) }
    // the owner has an entry too; and who comes by the network can be another owner here, such as the group of administrators. If the system does not say what that one would get, it stays a list of its own
    Ok(!security(f, OWNER_SECURITY_INFORMATION).ok().filter(|o| ours(o)).and_then(|o| usual(p, dir, Some(&o)).ok()).is_some_and(same))
}
pub fn special(p: &Path, m: &Metadata) -> Option<String> {
    let a = m.file_attributes(); for (sign, what) in [(FILE_ATTRIBUTE_HIDDEN, "is hidden"), (FILE_ATTRIBUTE_SYSTEM, "is marked as a file of the system"), (FILE_ATTRIBUTE_ENCRYPTED, "is encrypted by Windows")] { if a & sign != 0 { return Some(format!("it {what}, which the archive cannot keep")) } }
    match streams(p) { Ok(v) if v.is_empty() => {} Ok(v) => return Some(format!("it has more than its content ({}), which the archive cannot keep", v.iter().map(|s| s.trim_start_matches(':').trim_end_matches(":$DATA")).collect::<Vec<_>>().join(", "))), Err(e) => return Some(format!("its streams cannot be read: {e}")) }
    if m.is_dir() && open(p, 0, true).is_ok_and(|f| tells_apart(&f)) { return Some("it tells upper and lower case apart, which the archive cannot keep".into()) }
    match open(p, FILE_READ_EA, true).and_then(|f| attributes(&f)) { Ok(v) if v.is_empty() => {} Ok(v) => return Some(format!("it has extended attributes ({}), which the archive cannot keep", v.join(", "))), Err(e) => return Some(format!("its extended attributes cannot be read: {e}")) }
    match open(p, READ_CONTROL, true).and_then(|f| access(&f)?.map_or(Ok(false), |l| of_its_own(&f, &l, p, m.is_dir()))) { Ok(true) => Some("it has an access list of its own, which the archive cannot keep".into()), Ok(false) => None, Err(e) => Some(format!("its access list cannot be read: {e}")) }
}
pub fn special_link(p: &Path) -> Option<String> {
    if open(p, 0, true).ok().and_then(|f| leads(&f)) == Some(JUNCTION) { return Some("it is a junction, and unpack would make a link of it".into()) }
    if fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0) { return Some("it is hidden, which the archive cannot keep".into()) }
    match read_link(p) { Ok(t) => far(&t).or_else(|| (!may_link()).then(|| NO_LINKS.into())).map(|why| format!("unpack would leave it out: {why}")), Err(e) => Some(e.to_string()) }
}
/// May this user make links? Tried once.
fn may_link() -> bool {
    static MAY: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *MAY.get_or_init(|| { let p = std::env::temp_dir().join(format!(".glass-link-{}", std::process::id())); match std::os::windows::fs::symlink_file("x", &p) { Ok(()) => { let _ = fs::remove_file(&p); true } Err(e) => code(&e) != ERROR_PRIVILEGE_NOT_HELD } })
}
/// The names of extended attributes, but for those that Windows itself puts on programs that it has looked at.
fn attributes(f: &File) -> io::Result<Vec<String>> {
    // each: where the next one begins (4 bytes), signs, length of the name, length of the value (2), the name; a file has 64 KB of them at most
    let mut b = vec![0u32; 1 << 14]; let mut state = [0usize; 2]; let r = unsafe { NtQueryEaFile(h(f), &mut state, b.as_mut_ptr().cast(), 1 << 16, 0, null(), 0, null(), 1) } as u32;
    match r { 0 => {} 0xc000_0052 /* none */ | 0xc000_004f /* this disk has none */ | 0xc000_0010 | 0xc000_00bb => return Ok(vec![]), r => return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(r as i32) } as i32)) }
    let b = unsafe { std::slice::from_raw_parts(b.as_ptr().cast::<u8>(), 1 << 16) }; let (mut v, mut at) = (vec![], 0);
    loop { let n = b[at + 5] as usize; let name = String::from_utf8_lossy(&b[at + 8..at + 8 + n]).into_owned(); if !name.starts_with("$KERNEL.") && !name.starts_with("$CI.") { v.push(name) } let next = u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize; if next == 0 { return Ok(v) } at += next }
}
/// Does this folder tell `File` and `file` apart?
fn tells_apart(f: &File) -> bool { info::<FILE_CASE_SENSITIVE_INFO>(f, FileCaseSensitiveInfo).is_ok_and(|x| x.Flags & 1 != 0) }
pub fn limit(_: &File, _: &[Metadata]) {}
pub fn like(f: &File, old: &File) -> io::Result<Vec<String>> {
    let mut said = vec![];
    if let (Some(mut was), Some(now)) = (access(old)?, access(f)?) { if was != now {
        // exactly this list, not one that the folder adds to. The second and third byte say of what kind it is: a list that was inherited stays one
        unsafe { let c = was.as_mut_ptr().cast::<u16>().add(1); if *c & SE_DACL_AUTO_INHERITED != 0 { *c |= SE_DACL_AUTO_INHERIT_REQ } }
        let g = open(&path(f)?, WRITE_DAC | READ_CONTROL, true)?; done(unsafe { SetKernelObjectSecurity(h(&g), DACL_SECURITY_INFORMATION, was.as_ptr() as PSECURITY_DESCRIPTOR) })?;
    } }
    let (a, mut b): (FILE_BASIC_INFO, FILE_BASIC_INFO) = (info(old, FileBasicInfo)?, info(f, FileBasicInfo)?); let keep = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED; let n = b.FileAttributes & !keep | a.FileAttributes & keep;
    if n != b.FileAttributes { b = FILE_BASIC_INFO { FileAttributes: match n & !FILE_ATTRIBUTE_NORMAL { 0 => FILE_ATTRIBUTE_NORMAL, n => n }, ..unsafe { zeroed() } }; tell(f, FileBasicInfo, &b)? }
    if a.FileAttributes & FILE_ATTRIBUTE_ENCRYPTED != 0 && n & FILE_ATTRIBUTE_ENCRYPTED == 0 { said.push("the archive was encrypted by Windows, and is not any more".into()) }
    if path(old).and_then(|p| streams(&p)).is_ok_and(|v| !v.is_empty()) { said.push("the archive had streams beside its content that could not be kept".into()) }
    if info::<FILE_STANDARD_INFO>(old, FileStandardInfo)?.NumberOfLinks > 1 { said.push("the archive has other names (hard links); under those it stays as it was".into()) } Ok(said)
}
/// The mark is a stream beside the content.
fn stream(p: &Path) -> PathBuf { let mut s = p.as_os_str().to_owned(); s.push(":glass.compact"); s.into() }
/// Writing it leaves the times of the file alone.
pub fn mark(f: &File, value: &[u8]) {
    let Ok(p) = path(f) else { return }; let was = f.metadata().and_then(|m| m.modified()); let Ok(s) = OpenOptions::new().write(true).create(true).truncate(true).open(stream(&p)) else { return };
    let _ = tell(&s, FileBasicInfo, &FILE_BASIC_INFO { LastWriteTime: -1, ChangeTime: -1, LastAccessTime: -1, ..unsafe { zeroed() } }); let _ = std::io::Write::write_all(&mut &s, value); drop(s); if let Ok(t) = was { let _ = f.set_modified(t); }
}
pub fn marked(f: &File) -> Option<Vec<u8>> { fs::read(stream(&path(f).ok()?)).ok().filter(|v| !v.is_empty()) }

// ---- locks

/// A lock keeps everybody from the bytes it covers. This one covers a byte where no archive reaches.
fn far_behind() -> OVERLAPPED { let mut o: OVERLAPPED = unsafe { zeroed() }; o.Anonymous.Anonymous.OffsetHigh = 1 << 30; o }
pub fn lock(f: &File, how: Lock) -> io::Result<()> {
    done(unsafe { LockFileEx(h(f), LOCKFILE_FAIL_IMMEDIATELY | match how { Lock::Shared => 0, Lock::Alone => LOCKFILE_EXCLUSIVE_LOCK }, 0, 1, 0, &mut far_behind()) }).map_err(|e| if matches!(code(&e), ERROR_LOCK_VIOLATION | ERROR_IO_PENDING) { ErrorKind::WouldBlock.into() } else { e })
}
pub fn unlock(f: &File) { unsafe { UnlockFileEx(h(f), 0, 1, 0, &mut far_behind()) }; }
/// A folder cannot be locked. Who holds it has it open to make files in it, and lets nobody else open it for that; all else is allowed, also to make files in it by their paths, and to rename it.
pub fn hold_dir(p: &Path) -> io::Result<File> {
    let f = OpenOptions::new().access_mode(FILE_ADD_FILE | FILE_READ_ATTRIBUTES | SYNCHRONIZE).share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(p).map_err(|e| if code(&e) == ERROR_SHARING_VIOLATION { ErrorKind::WouldBlock.into() } else { e })?;
    if leads(&f).is_some() || !f.metadata()?.is_dir() { return Err(ErrorKind::NotADirectory.into()) } Ok(f)
}
pub fn hold_new_dir(p: &Path) -> io::Result<File> { hold_dir(p) }

// ---- standard input and output

/// Rust leaves a closed input alone here: `stdin_closed` can ask at any time.
#[macro_export] macro_rules! at_start { () => {} }
fn standard(fd: i32) -> HANDLE { unsafe { GetStdHandle(match fd { 0 => STD_INPUT_HANDLE, 1 => STD_OUTPUT_HANDLE, _ => STD_ERROR_HANDLE }) } }
fn standard_file(fd: i32) -> Option<ManuallyDrop<File>> { let h = standard(fd); (!h.is_null() && h != INVALID_HANDLE_VALUE).then(|| ManuallyDrop::new(unsafe { File::from_raw_handle(h as _) })) }
pub fn stdin_closed() -> Option<io::Error> { standard_file(0).is_none().then(|| io::Error::from_raw_os_error(ERROR_INVALID_HANDLE as i32)) }
pub fn stdin() -> ManuallyDrop<File> { standard_file(0).unwrap_or_else(|| ManuallyDrop::new(unsafe { File::from_raw_handle(INVALID_HANDLE_VALUE as _) })) }
pub fn stdin_file() -> Option<Metadata> { { let f = standard_file(0)?; regular(&f).ok()? } }
pub fn stdout_file() -> Option<PathBuf> { let f = standard_file(1)?; regular(&f).ok()??; path(&f).ok() }
pub fn stdout_is_pipe() -> bool { unsafe { GetFileType(standard(1)) == FILE_TYPE_PIPE } }
pub fn columns(fd: i32) -> Option<usize> { unsafe { let mut b: CONSOLE_SCREEN_BUFFER_INFO = zeroed(); if GetConsoleScreenBufferInfo(standard(fd), &mut b) == 0 { return None } usize::try_from(b.srWindow.Right as i32 - b.srWindow.Left as i32 + 1).ok().filter(|&n| n > 0) } }
/// A console that does not know the signs, as the old one can be set to.
static OLD: AtomicBool = AtomicBool::new(false);
pub fn colours() -> bool { !OLD.load(Relaxed) && std::env::var_os("TERM").is_none_or(|t| t != "dumb") }
pub fn pipe_errors_here() {}
/// Exits as programs elsewhere do that a pipe without a reader ends.
pub fn nobody_reads() { std::process::exit(141) }
/// Rust writes to a console as text, and refuses all of it if there is something else: that is shown as U+FFFD. A character may come in two parts: the first one waits here for the second.
pub fn for_terminal(b: &[u8]) -> Cow<'_, [u8]> {
    static PART: Mutex<Vec<u8>> = Mutex::new(vec![]); let mut part = PART.lock().unwrap(); if part.is_empty() && std::str::from_utf8(b).is_ok() { return b.into() }
    let all = [&part[..], b].concat(); part.clear(); let mut o = Vec::with_capacity(all.len() + 8); let mut rest = &all[..];
    loop { match std::str::from_utf8(rest) { Ok(_) => { o.extend_from_slice(rest); break } Err(e) => { o.extend_from_slice(&rest[..e.valid_up_to()]); rest = &rest[e.valid_up_to()..]; match e.error_len() { None => { part.extend_from_slice(rest); break } Some(n) => { o.extend_from_slice("\u{fffd}".as_bytes()); rest = &rest[n..] } } } } } o.into()
}

// ---- the program
/// `GLASS_ENDS=256` is what the Python module says: then 256 is added to the exit code. Whoever ends a program from outside gives it a code too, mostly 1, and that must not look like a result.
pub fn run(f: fn() -> ExitCode) -> ExitCode {
    let c = match std::thread::Builder::new().stack_size(8 << 20).spawn(f) { Ok(t) => t.join().unwrap_or(ExitCode::from(101)), Err(_) => f() };
    if std::env::var_os("GLASS_ENDS").is_some_and(|v| v == "256") { if let Some(n) = (0..3u8).find(|&n| c == ExitCode::from(n)) { std::process::exit(256 + n as i32) } } c
}
pub fn begin() { for fd in [1, 2] { let mut m = 0; unsafe { if GetConsoleMode(standard(fd), &mut m) != 0 && m & ENABLE_VIRTUAL_TERMINAL_PROCESSING == 0 && SetConsoleMode(standard(fd), m | ENABLE_VIRTUAL_TERMINAL_PROCESSING | ENABLE_PROCESSED_OUTPUT) == 0 { OLD.store(true, Relaxed) } } } }
pub fn give_back_from(_: usize) {} // Windows gives back what is freed in pieces of half a megabyte and more
pub fn memory() -> Option<usize> { unsafe { let mut m: MEMORYSTATUSEX = zeroed(); m.dwLength = size_of::<MEMORYSTATUSEX>() as u32; (GlobalMemoryStatusEx(&mut m) != 0).then_some(m.ullTotalPhys as usize) } }
/// What was asked for counts here as well as what was used: the system has to keep room for all of it.
pub fn peak() -> String { unsafe { let mut m: PROCESS_MEMORY_COUNTERS = zeroed(); if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) == 0 { return String::new() } format!("{} kB", m.PeakWorkingSetSize.max(m.PeakPagefileUsage) >> 10) } }
pub fn config_dir() -> Option<PathBuf> { let dir = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute()); dir("XDG_CONFIG_HOME").or_else(|| dir("APPDATA")) }

// ---- memory
pub unsafe fn map(n: usize, _: usize) -> *mut u8 { VirtualAlloc(null(), n, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast() }
pub unsafe fn unmap(p: *mut u8, _: usize) { VirtualFree(p.cast(), 0, MEM_RELEASE); }
pub unsafe fn large_pages(_: *mut u8, _: usize) {}
pub unsafe fn small_pages(_: *mut u8, _: usize) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn who_could_get_a_short_name() {
        for (name, short, can) in [("a long file name.txt", "ALONGF~1.TXT", true), ("a long file name.txt", "ALONGF~12.TXT", true), ("a long file name.text", "AL3F2A~1.TEX", true), ("a long file name.txt", "ALONGF~1", false), ("a long folder", "ALONGF~1", true), ("b long folder", "ALONGF~1", false), ("ab.txt", "AB~1.TXT", false), ("ab .txt", "AB~1.TXT", true),
            ("x.y.txt", "XY~1.TXT", true), (".profile", "PROFIL~1", true), (".a", "A~1", true), (".a.txt", "A~1.TXT", true), ("a+b.c", "A_B~1.C", true), ("\u{e9}t\u{e9}.txt", "T~1.TXT", true), ("ALONGF~2.TXT", "ALONGF~1.TXT", false), ("a", "A~1", false), ("a.html", "A~1.HTM", true)] { assert_eq!(could_get(name.as_bytes(), short.as_bytes()), can, "{name} {short}") }
        let met = |v: &[(&str, bool)]| -> Vec<usize> { one_elsewhere(&mut v.iter().enumerate().map(|(i, x)| (i, x.0.as_bytes(), x.1))).into_iter().map(|x| x.0).collect() };
        assert_eq!(met(&[("ALONGF~1.TXT", false), ("a long file name.txt/y", false), ("other name.txt", false), ("in/a long file name.txt", false)]), [0, 1]); assert_eq!(met(&[("D/ALONGF~1.TXT", false), ("d/a long file name.txt", false), ("File", false), ("file", false), ("in/file", false)]), [0, 1, 2, 3]); assert!(met(&[("Sub", true), ("sub", true), ("ALONGF~1.TXT", false)]).is_empty());
    }
    #[test] fn help_for_cmd() {
        for (a, b) in [("glass rm A '*.csv'  x", "glass rm A \"*.csv\"  x"), ("--where 'path ~ \"^/api\"' -c", "--where \"path ~ '^/api'\" -c"), ("--where \"host = 'om2' and ms > 1\"", ""), ("--parse 'took {ms} ms' --where 'ms > 5'", "--parse \"took {ms} ms\" --where \"ms > 5\""), ("(host = 'om2' or path ~ '^/a b')", ""), ("like 'a%' and that's it, isn't it", ""), ("'[{t}] \"{r}\"'", "\"[{t}] \\\"{r}\\\"\""), ("'", ""), ("''", ""), ("'*.log' fits in every folder, '/*.log' only at the top", "\"*.log\" fits in every folder, \"/*.log\" only at the top"), ("web/cache is a folder, 'tmp/' fits only folders", "web/cache is a folder, \"tmp/\" fits only folders"), ("host in ('a b', 'c d')", ""), ("if there is one, '**/t.csv' every file of that name", "if there is one, \"**/t.csv\" every file of that name"), ("ms, or 'ms,size'; with", "ms, or \"ms,size\"; with"), ("path,ms or \"id,'size, MB'\"", ""), ("a '*\n*'", "")] { assert_eq!(typed_here(a), if b.is_empty() { a } else { b }) }
    }
    #[test] fn words() {
        for (a, b) in [("a/b.log", "a/b.log"), (r"C:\x\a.log", r#""C:\x\a.log""#), (r"C:\x y\", r#""C:\x y\\""#), ("-x", "\"-x\""), ("a,b", "\"a,b\""), ("it's", "\"it's\""), ("$a's", "'$a''s'"), ("", "\"\"")] { assert_eq!(quote(a), b) }
        let like = |a: &str, b: &str| fits(&folded(a.as_ref()), &folded(b.as_ref())); for (a, b, is) in [("*.log", "A.LOG", true), ("*.log", "a.logs", false), ("a*b*c", "aXbYbc", true), ("?", "", false), ("*", "", true), ("*\u{e4}", "x\u{c4}", true), ("a?c", "abc", true)] { assert_eq!(like(a, b), is, "{a} {b}") }
    }
    /// Text comes in pieces that may end inside a character; what is no text is shown, not refused.
    #[test] fn pieces_for_a_console() { let all: Vec<u8> = "\u{e9}\u{4f60}\u{1f600}x".bytes().collect(); let mut o = vec![]; for c in &all { o.extend_from_slice(&for_terminal(&[*c])) } assert_eq!(o, all); assert_eq!(&*for_terminal(b"a\xffb\xe4\xf6."), "a\u{fffd}b\u{fffd}\u{fffd}.".as_bytes()) }
}
