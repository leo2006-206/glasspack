//! macOS only: NOT WRITTEN YET. What each function promises stands in `mod.rs`; the text of each `todo!` is only a hint. What is right in `unix.rs` as it is needs nothing here; a function of that name
//! defined here goes before it.
#![allow(unused_variables, unused_imports)] // only while this is a skeleton
pub use super::unix::*;
use std::{fs::{File, Metadata}, io, path::{Path, PathBuf}};

pub fn refused<'a>(dest: &Path, names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> { todo!("names that are not UTF-8, and names that are one file on this disk: upper and lower case, composed and decomposed letters. Ask the disk of `dest` (pathconf _PC_CASE_SENSITIVE), or try it out") }

/// There are none: the callers then use a file with a name.
#[inline] pub fn nameless(dir: &Path) -> io::Result<File> { Err(io::ErrorKind::Unsupported.into()) }
#[inline] pub fn can_give_name() -> bool { false }
pub fn give_name(f: &File, to: &Path) -> io::Result<()> { unreachable!("no nameless files") }
pub fn scratch(dir: &Path) -> io::Result<File> { unnamed(dir) }
pub fn place(from: &Path, to: &Path) -> io::Result<()> { todo!("renamex_np with RENAME_EXCL; ENOTSUP: super::place_by_hand") }
pub fn take_place(f: &File, t: &Path, dest: &Path, named: bool) -> io::Result<()> { todo!("`named` is always true: rename(2) is one step; then take off the mark") }
pub fn unfinished(p: Option<&Path>) { todo!("remember it, and let SIGINT delete it before the program ends with that signal, so that the shell sees 130") }

pub fn forget_cached(f: &File) { todo!("fcntl F_NOCACHE holds for this open file only: look whether that is enough for `replace.rs`, which opens the archive again") }

pub fn born(dir: &Path) -> Option<Owner> { born_by(dir, nameless) }
pub fn special(p: &Path, m: &Metadata) -> Option<String> { todo!("special bits as in linux.rs; file flags (st_flags: uchg and others); listxattr with XATTR_NOFOLLOW, where com.apple.provenance does not count; an access list (acl_get_link_np)") }
pub fn like(f: &File, old: &File) -> io::Result<Vec<String>> { like_by(f, old, |from, to| todo!("fcopyfile with COPYFILE_ACL | COPYFILE_XATTR, but not our mark; false: not all could be kept")) }
pub fn mark(f: &File, value: &[u8]) { todo!("fsetxattr user.glass.compact; it has two more arguments here than on Linux") }
pub fn marked(f: &File) -> Option<Vec<u8>> { todo!("fgetxattr") }

/// See linux.rs. TODO: the same in the section `__DATA,__mod_init_func`, if Rust opens /dev/null for a closed input here too; it does so by poll(2).
#[macro_export] macro_rules! at_start { () => {} }
pub fn stdin_file() -> Option<Metadata> { todo!("does fs::metadata(\"/dev/stdin\") tell the size of a file here? else fstat(0) through a clone of the File") }
pub fn stdout_file() -> Option<PathBuf> { todo!("fcntl F_GETPATH on 1, if it is a file") }

pub fn begin() { todo!("signal SIGPIPE SIG_DFL; there is no mallopt: look at how much memory stays with the C library, `--memory` must hold") }
pub fn give_back_from(bytes: usize) { todo!("no mallopt here; perhaps nothing") }
pub fn memory() -> Option<usize> { todo!("sysctlbyname hw.memsize") }
pub fn peak() -> String { todo!("getrusage ru_maxrss: bytes here, as text like '123 kB'") }

/// `MAP_NORESERVE` and an address at 2 MiB do no harm in `unix::map`; there are no large pages to ask for on Apple silicon. TODO: look whether memory that is freed goes back at once.
#[inline] pub unsafe fn large_pages(p: *mut u8, n: usize) {}
#[inline] pub unsafe fn small_pages(p: *mut u8, n: usize) {}
