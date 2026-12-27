//! Windows only: NOT WRITTEN YET. What each function promises stands in `mod.rs`; the text of each `todo!` is only a hint.
#![allow(unused_variables, unused_imports)] // only while this is a skeleton
use super::{Id, Lock, Stamp};
use std::{borrow::Cow, ffi::OsStr, fs::{self, File, Metadata}, io, mem::ManuallyDrop, os::windows::{ffi::{OsStrExt, OsStringExt}, fs::{FileExt, MetadataExt, OpenOptionsExt}}, path::{Path, PathBuf}, process::ExitCode};

// names
pub fn name_of(p: &Path) -> Cow<'_, [u8]> { todo!("as_encoded_bytes, with / for \\; borrowed if there is no \\") }
pub fn path_of(name: &[u8]) -> Result<Cow<'_, Path>, String> { todo!("the place where security is decided. Refuse: \\ and : anywhere, <>\"|?* and bytes below 32, a part that ends with a dot or a space, CON PRN AUX NUL COM1 LPT1 CONIN$ and COM with a raised 1, alone or before a dot, and what is neither UTF-8 nor half a surrogate pair as `name_of` writes it") }
pub fn refused<'a>(dest: &Path, names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> { todo!("what `path_of` refuses, and names that are one file: upper and lower case as the disk has them. A folder can be set to tell them apart, but a new one is not") }
pub fn word(b: &[u8]) -> &OsStr { todo!("OsStr::from_encoded_bytes_unchecked is right for what the promise allows; look at all callers") }
pub fn short(name: &OsStr) -> &OsStr { todo!("cut between two characters; 255 UTF-16 units are the most") }
pub fn quote(s: &str) -> String { todo!("PowerShell: '...' with '' for each '. For cmd.exe \"...\"; choose one form that both take, if there is one") }

// new files
pub fn new_file(p: &Path) -> io::Result<File> { todo!("create_new, read and write; sharing as std does it, so that it can be renamed and deleted while it is open") }
pub fn new_dir(p: &Path) -> io::Result<()> { fs::create_dir(p) }
pub fn nameless(dir: &Path) -> io::Result<File> { Err(io::ErrorKind::Unsupported.into()) }
pub fn can_give_name() -> bool { false }
pub fn give_name(f: &File, to: &Path) -> io::Result<()> { unreachable!("no nameless files") }
pub fn scratch(dir: &Path) -> io::Result<File> { todo!("FILE_FLAG_DELETE_ON_CLOSE and FILE_ATTRIBUTE_TEMPORARY") }
pub fn place(from: &Path, to: &Path) -> io::Result<()> { todo!("MoveFileExW without MOVEFILE_REPLACE_EXISTING and without MOVEFILE_COPY_ALLOWED; ERROR_FILE_EXISTS and ERROR_ALREADY_EXISTS are AlreadyExists") }
pub fn replace(from: &Path, to: &Path) -> io::Result<()> { todo!("fs::rename does this with POSIX semantics where the disk has them; else somebody who has `to` open stops it: a clear error") }
pub fn take_place(f: &File, t: &Path, dest: &Path, named: bool) -> io::Result<()> { todo!("`named` is always true, and `f` is still open, and so is the old archive, with our lock on it") }
pub fn unfinished(p: Option<&Path>) { todo!("remember it, and let SetConsoleCtrlHandler delete it") }
pub fn sync_dir(dir: &Path) {}

// files that are there
pub fn open_itself(p: &Path) -> io::Result<File> { todo!("FILE_FLAG_OPEN_REPARSE_POINT, and an error if it is a link or a junction; not every reparse point is one (OneDrive)") }
pub fn open_to_write(p: &Path) -> io::Result<File> { todo!("the same, to write") }
pub fn open_dir(p: &Path) -> io::Result<File> { todo!("FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES, all sharing") }
/// TODO: like std::os::unix::fs::FileExt: `seek_read` and `seek_write` in a loop, with every number of bytes; `read_exact_at` ends with UnexpectedEof, and Interrupted is tried again.
pub trait At { fn read_at(&self, b: &mut [u8], at: u64) -> io::Result<usize>; fn read_exact_at(&self, b: &mut [u8], at: u64) -> io::Result<()>; fn write_all_at(&self, b: &[u8], at: u64) -> io::Result<()>; }
impl At for File {
    fn read_at(&self, b: &mut [u8], at: u64) -> io::Result<usize> { todo!("seek_read; at the end of the file 0, not an error") }
    fn read_exact_at(&self, b: &mut [u8], at: u64) -> io::Result<()> { todo!() }
    fn write_all_at(&self, b: &[u8], at: u64) -> io::Result<()> { todo!() }
}
pub fn bad_spot(e: &io::Error) -> bool { todo!("ERROR_CRC, ERROR_IO_DEVICE, ERROR_SECTOR_NOT_FOUND") }
pub fn forget_cached(f: &File) {}
pub fn id(f: &File) -> io::Result<Id> { todo!("GetFileInformationByHandle: serial number of the volume, index of the file; ReFS has 128 bits") }
pub fn id_at(p: &Path) -> io::Result<Id> { todo!("open with no access rights at all and FILE_FLAG_BACKUP_SEMANTICS, so that also a file that is held open or a folder works") }
pub fn id_of(m: &Metadata, p: impl FnOnce() -> PathBuf) -> io::Result<Id> { todo!("the same with FILE_FLAG_OPEN_REPARSE_POINT") }
pub fn is(m: &Metadata, p: impl FnOnce() -> PathBuf, id: Id) -> bool { todo!("asked for every file of a folder: opening each costs more than packing it. The caller could give more than the Id, such as the time of creation: that would be a change of shared code") }
pub fn disk_of(m: &Metadata, p: &Path) -> io::Result<u64> { todo!("the first half of id_of") }
pub fn stamp(f: &File, m: &Metadata) -> io::Result<Stamp> { todo!("ctime: ChangeTime of GetFileInformationByHandleEx FileBasicInfo") }
pub fn stamp_at(p: &Path, m: &Metadata) -> io::Result<Stamp> { todo!() }
pub fn mtime(m: &Metadata) -> (i64, u32) { todo!("last_write_time: steps of 100 ns since 1601") }
pub fn set_time(f: &File, t: (i64, u32)) -> io::Result<()> { todo!("before 1601 the disk cannot; what then happens is to be said, not hidden") }
pub fn mode(m: &Metadata) -> u32 { todo!("0o644, 0o755 for a folder; & !0o222 if a file is read-only (for a folder that sign means something else)") }
pub fn set_mode(f: &File, mode: u32) -> io::Result<()> { todo!("read-only for a file if there is no 0o200") }
pub fn set_mode_at(p: &Path, mode: u32) -> io::Result<()> { todo!() }
pub fn usual_mode() -> u32 { 0o755 }
pub fn read_link(p: &Path) -> io::Result<Vec<u8>> { todo!("\\ becomes / in a relative target; what of C:\\ and \\\\?\\?") }
pub fn make_link(target: &[u8], at: &Path, time: (i64, u32)) -> io::Result<Option<String>> { todo!("symlink_file or symlink_dir, by what the target is, if it is there by now; ERROR_PRIVILEGE_NOT_HELD: Ok(Some(why)). A target may lead out of the folder, as on Linux; nothing is ever written through it") }

pub type Owner = ();
pub type OwnerNames = ();
pub fn mine(m: &Metadata) -> bool { todo!("it guards against folders that another user made to look like ours; without an answer, say no and see what then happens in partial.rs") }
pub fn same_owner(a: &Metadata, b: &Metadata) -> bool { todo!() }
pub fn born(dir: &Path) -> Option<Owner> { None }
pub fn foreign(m: &Metadata, back: Option<Owner>, names: &mut OwnerNames) -> Option<String> { None }
pub fn special(p: &Path, m: &Metadata) -> Option<String> { todo!("alternate streams (FindFirstStreamW) other than Zone.Identifier; hidden, system, encrypted; an access list that is not inherited") }
pub fn limit(f: &File, from: &[Metadata]) {}
pub fn like(f: &File, old: &File) -> io::Result<Vec<String>> { todo!("the access list if it is not inherited; hidden and the like; other names (hard links)") }
pub fn mark(f: &File, value: &[u8]) { todo!("an alternate stream of the file, opened through its handle") }
pub fn marked(f: &File) -> Option<Vec<u8>> { todo!() }

// locks
pub fn lock(f: &File, how: Lock) -> io::Result<()> { todo!("LockFileEx with LOCKFILE_FAIL_IMMEDIATELY on one byte far behind the end; ERROR_LOCK_VIOLATION is WouldBlock") }
pub fn unlock(f: &File) { todo!("UnlockFileEx") }
pub fn hold_dir(p: &Path) -> io::Result<File> { todo!("a folder cannot be locked: open it without sharing; ERROR_SHARING_VIOLATION is WouldBlock") }
pub fn hold_new_dir(p: &Path) -> io::Result<File> { todo!("it must be possible to rename it while this is open, and to open files in it") }

// standard input and output
/// Rust leaves a closed input alone here: `stdin_closed` can ask at any time.
#[macro_export] macro_rules! at_start { () => {} }
pub fn stdin_closed() -> Option<io::Error> { todo!("GetStdHandle is null or INVALID_HANDLE_VALUE") }
pub fn stdin() -> ManuallyDrop<File> { todo!("the handle itself; the end of a pipe is ERROR_BROKEN_PIPE") }
pub fn stdin_file() -> Option<Metadata> { todo!("GetFileType is FILE_TYPE_DISK") }
pub fn stdout_file() -> Option<PathBuf> { todo!("GetFinalPathNameByHandleW") }
pub fn stdout_is_pipe() -> bool { todo!("GetFileType is FILE_TYPE_PIPE") }
pub fn columns(fd: i32) -> Option<usize> { todo!("GetConsoleScreenBufferInfo") }
pub fn colours() -> bool { todo!("ENABLE_VIRTUAL_TERMINAL_PROCESSING could be set; there is no TERM") }
pub fn pipe_errors_here() {}

// the program
pub fn run(f: fn() -> ExitCode) -> ExitCode { todo!("in a thread with a stack of 8 MB") }
pub fn begin() { todo!("nothing for pipes: writing gives an error, ERROR_NO_DATA or ERROR_BROKEN_PIPE, which must end the program quietly, in one place. Console to UTF-8, and back at the end?") }
pub fn give_back_from(bytes: usize) {}
pub fn memory() -> Option<usize> { todo!("GlobalMemoryStatusEx") }
pub fn peak() -> String { todo!("K32GetProcessMemoryInfo PeakWorkingSetSize") }
pub fn config_dir() -> Option<PathBuf> { todo!("XDG_CONFIG_HOME, else %APPDATA%; what the help says about ~/.config is then wrong") }

// memory
pub unsafe fn map(n: usize, align: usize) -> *mut u8 { todo!("VirtualAlloc MEM_RESERVE | MEM_COMMIT: committed memory counts against the page file, touched or not") }
pub unsafe fn unmap(p: *mut u8, n: usize) { todo!("VirtualFree with size 0 and MEM_RELEASE") }
pub unsafe fn large_pages(p: *mut u8, n: usize) {}
pub unsafe fn small_pages(p: *mut u8, n: usize) {}
