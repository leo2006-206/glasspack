//! What comes in by the standard input: `pack -` and `add A -`.
use crate::{format::Meta, os, scan::{Given, Root}, util::*};
use std::{ffi::OsStr, fs::{self, FileTimes}, io::{ErrorKind, Read, Write}, path::{Path, PathBuf}, sync::Arc};

/// Is it `-`, the standard input? A file of that name is `./-`.
pub fn is_stdin(p: &Path) -> bool { p.as_os_str() == "-" }
/// The inputs under the names that the disk has for them: so a file goes in under its own name, whatever letters were typed.
pub fn as_called(paths: &[PathBuf]) -> Vec<PathBuf> { paths.iter().map(|p| if is_stdin(p) { p.clone() } else { os::as_called(p).into_owned() }).collect() }
/// What to say about links among the inputs: only the link itself goes in. `at`: the folder of the archive for them.
pub fn links(paths: &[PathBuf], at: &[u8], leave: Option<&crate::names::Leave>) -> Vec<String> {
    let goes = |p: &&PathBuf| leave.is_none_or(|l| crate::add::root(p, at, None).is_ok_and(|r| r.start.as_os_str().is_empty() || !l.out(&[&r.prefix[..], &os::name_of(&r.start)].concat(), false)));
    let one = |p: &PathBuf| Some(format!("{} is a link and went in as a link, without what is in {}", p.display(), fs::read_link(p).ok()?.display())); let mut v: Vec<String> = paths.iter().filter(|p| !is_stdin(p)).filter(goes).filter_map(one).collect();
    if v.len() > 5 { let n = v.len() - 5; v.truncate(5); v.push(format!("and {n} more links")) } v
}
/// A name for the archive from `--name`: folders in front are fine, but it must stay inside the folder it is unpacked into.
pub fn name(s: &OsStr) -> Result<Vec<u8>> {
    let b = &*os::name_of(Path::new(s)); let no = |m: String| Err(Error::new("name", m).fix("give the name it should have in the archive, e.g. --name app.log or --name logs/app.log"));
    if b.is_empty() { return no("--name is empty".into()) } if b[0] == b'/' { return no(format!("--name must not begin with /: {}", s.display())) } if b.ends_with(b"/") { return no(format!("--name is the name of a file, not of a folder: {}", s.display())) }
    let parts: Vec<&[u8]> = b.split(|&c| c == b'/').filter(|p| !p.is_empty() && *p != b".").collect();
    if parts.contains(&&b".."[..]) { return no(format!("--name must not contain ..: {}", s.display())) } if parts.is_empty() { return no("--name is the name of a file, not of a folder".into()) }
    if b.len() > 4000 { return no("--name is longer than a path can be".into()) } if parts.iter().any(|p| p.len() > 255) { return no("--name is longer than the 255 bytes that a file system allows".into()) } Ok(parts.join(&b'/'))
}

/// Copies the standard input into a nameless file in the folder of the archive, so that memory does not depend on its length, and the archive is the one a file
/// with the same content gives.
pub struct Taken(Arc<Given>);
pub fn take(archive: &Path) -> Result<Taken> {
    let dir = archive.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // not `std::io::stdin`: that takes a closed input for an empty one
    let mut input = os::stdin(); let bad = |e: std::io::Error| Error::new("io", format!("the standard input cannot be read: {e}; nothing was packed or added"));
    if let Some(e) = os::stdin_closed() { return Err(bad(e)) }
    let file = os::regular(&input).map_err(bad)?; let mut f = os::scratch(dir).map_err(|e| Error::new("io", format!("{}: {e}; the standard input is first copied to there", dir.display())).fix("save it to a file on another disk, and pack that"))?;
    let mut b = vec![0u8; 1 << 20]; let mut size = 0;
    loop { match input.read(&mut b) {
        Ok(0) => break, Err(e) if e.kind() == ErrorKind::Interrupted => {} Err(e) => return Err(bad(e)),
        Ok(n) => { size += n as u64; f.write_all(&b[..n]).map_err(|e| Error::new("io", format!("{}: {e}; the standard input is first copied to there, and nothing was packed or added", dir.display())))? }
    } }
    // a file keeps its time; what comes out of a program is of now
    if let Some(t) = file.as_ref().and_then(|m| m.modified().ok()) { let _ = f.set_times(FileTimes::new().set_modified(t)); }
    let (mtime, nanos) = os::mtime(&f.metadata()?); let mode = file.as_ref().map_or(0o666 & os::usual_mode(), |m| os::mode(m) & 0o777);
    Ok(Taken(Arc::new(Given { f, meta: Meta { mode, mtime, nanos }, size })))
}
/// `name`, in the folder `at` of the archive.
pub fn root(t: &Taken, at: &[u8], name: &[u8]) -> Root { let mut prefix = at.to_vec(); if !at.is_empty() { prefix.push(b'/') } Root { base: PathBuf::new(), prefix, start: PathBuf::from(os::word(name)), given: Some(t.0.clone()) } }
