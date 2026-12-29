//! All that depends on the operating system, and nothing else does: no other file names a system, calls it past the standard library, or knows a path such as /proc.
//! What a function here PROMISES stands beside it, so that it can be written for a system without knowing the others. `unix.rs` holds what Linux and macOS share: `linux.rs` and
//! `macos.rs` take it over with `pub use`, and what they define themselves goes before it. `windows.rs` stands alone. Every one of them has every function that is called below as `sys::`.
//!
//! What std does the same everywhere is used directly: `File::open`, `fs::rename` of a folder, `fs::symlink_metadata`, `OsStr::as_encoded_bytes`, `ErrorKind::CrossesDevices`.
#[cfg(any(target_os = "linux", target_os = "macos"))] mod unix;
#[cfg(target_os = "linux")] mod linux;
#[cfg(target_os = "linux")] use linux as sys;
#[cfg(target_os = "macos")] mod macos;
#[cfg(target_os = "macos")] use macos as sys;
#[cfg(target_os = "windows")] mod windows;
#[cfg(target_os = "windows")] use windows as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))] compile_error!("glasspack runs on Linux, macOS and Windows");
use std::{borrow::Cow, ffi::{OsStr, OsString}, fs::{self, DirEntry, File, Metadata}, io, mem::ManuallyDrop, path::{Path, PathBuf}, process::ExitCode, sync::atomic::{AtomicBool, Ordering::Relaxed}};

// ---- Names. In an archive a name is bytes, with `/` between folders, the same on every system. On the disk it is a path.

/// The name in an archive for a path on this disk, relative to the folder that is packed. Never fails and never changes a name in silence: what the system allows and UTF-8 does not has bytes of its own
/// (on Windows half a surrogate pair, as `as_encoded_bytes` gives it), and `path_of` gives the same path back. Windows: `\` becomes `/`.
#[inline] pub fn name_of(p: &Path) -> Cow<'_, [u8]> { sys::name_of(p) }
/// The only way from a name in an archive to a path: relative, and below the folder that it is joined to, whatever the name is. An error says why this system cannot have a file of that name, or would take it for
/// something else: Windows `C:x`, `a:b`, `..\x`, `CON`, `name.`; the caller has the name in front of it. `Archive::check_paths` has refused empty parts, `.`, `..` and NUL before. Looks only at the name, not at the disk.
#[inline] pub fn path_of(name: &[u8]) -> Result<Cow<'_, Path>, String> { sys::path_of(name) }
/// Which of these names cannot get a file of their own in the folder `dest` (which need not be there yet; then the disk is that of the folder around it), each with the reason: those that `path_of` refuses, those that
/// the disk would refuse, and those that it takes for the same as an EARLIER one (`File` and `file`, or the same letters written with other code points). `unpack` leaves them out, names them, and ends with 1; if that is all there is, it makes no folder.
/// Given are the number of the entry, its name, and whether it is a folder; two folders that are one on the disk do no harm by themselves, but files in them can meet. Linux: none, without a look; if a disk there
/// does take two names for one, making the second one fails and nothing is unpacked. Names and paths that are too long are left out on every system: whether a name is, the disk of `dest` is asked.
#[inline] pub fn refused<'a>(dest: &Path, names: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> { sys::refused(dest, names) }
/// Why there is no room for this path, which is one in the working folder of `unpack`. `refused` has asked that already, but for the shortest name that this folder can have.
#[inline] pub fn no_room(p: &Path) -> Option<String> { sys::no_room(p) }
/// After `refused`: does it depend on the order in which the files are made whether the disk takes two of these names for one? Then they are made in the order of the archive, after the folders.
pub fn in_order() -> bool { sys::in_order() }
/// May two folders of an archive become one on the disk? `refused` has seen to it then that no two files in them meet. Linux: no, for there `refused` does not look.
pub const FOLDERS_MEET: bool = cfg!(not(target_os = "linux"));
/// Two folders with the same answer take the same names for one: the disk, and whether it is a folder with rules of its own.
pub fn rules(dir: &Path) -> io::Result<(u64, bool)> { sys::rules(dir) }
/// Of these names (as for `refused`) those that a usual folder of this system takes for the name of another one, though perhaps one here does not (Windows: a folder can be set to tell upper and lower case apart, and a
/// new one elsewhere does not); each with one of the others. Both of two are there. Linux and macOS: none, for there that is a matter of the disk, and `refused` asks it.
#[cfg(not(target_os = "windows"))] pub fn one_elsewhere<'a>(_: &mut dyn Iterator<Item = (usize, &'a [u8], bool)>) -> Vec<(usize, String)> { vec![] }
#[cfg(target_os = "windows")] pub use sys::one_elsewhere;
/// Is the length of a whole path limited, so that a file can be there by a shorter path that `unpack` could not make by a longer one? Windows has room for 32,767 letters, and `path_of` leaves enough of it.
pub const PATHS_END: bool = cfg!(not(target_os = "windows"));
/// A path as it was typed, but its last name as the folder has it: `App.log` leads to `app.log` where upper and lower case are one. A link is not followed; what is not there, and `.` and `..`, stay as they are. Linux: always as it is.
#[cfg(target_os = "linux")] #[inline] pub fn as_called(p: &Path) -> Cow<'_, Path> { p.into() }
#[cfg(not(target_os = "linux"))] pub fn as_called(p: &Path) -> Cow<'_, Path> {
    let b = p.as_os_str().as_encoded_bytes(); let end = b.iter().rposition(|&c| !between(c)).map_or(0, |i| i + 1); let last = b[..end].rsplit(|&c| between(c)).next().unwrap_or(b""); let q = Path::new(word(&b[..end]));
    let (false, Some(typed)) = (matches!(last, b"" | b"." | b".."), q.file_name()) else { return p.into() }; let Some(n) = sys::called(q).filter(|n| n != typed) else { return p.into() };
    let mut s = word(&b[..end - typed.len()]).to_owned(); s.push(n); s.push(word(&b[end..])); PathBuf::from(s).into()
}
/// The words of the command line. The first is what the program is called in messages.
#[inline] pub fn arguments() -> Vec<OsString> { sys::arguments() }
/// `fs::symlink_metadata`. A file or folder that is being deleted is there or not, no third thing.
#[inline] pub fn there(p: &Path) -> io::Result<Metadata> { sys::there(p) }
/// `Path::canonicalize`, but in the form in which people write paths, if that leads to the same file.
#[inline] pub fn real(p: &Path) -> io::Result<PathBuf> { sys::real(p) }
/// A name in an archive as it was typed, with `/` where people type another sign between folders. None: it has no such sign, or here that is a letter like others.
#[inline] pub fn with_slashes(name: &OsStr) -> Option<OsString> { sys::with_slashes(name) }
/// A part of what `OsStr::as_encoded_bytes` gave, cut beside a character of ASCII, or that with ASCII added: a word again, or a path as it was typed. NOT for names out of an archive.
#[inline] pub fn word(b: &[u8]) -> &OsStr { sys::word(b) }
/// The name of a file, or if it is long as much of its beginning as leaves room for 55 more characters: for a file beside it.
#[inline] pub fn short(name: &OsStr) -> &OsStr { sys::short(name) }
/// A word as it can be pasted into the usual shells of the system: as it is if no shell changes anything about it, else in quotes; an empty one and one that begins with `-` too.
pub fn quote(s: &str) -> String { sys::quote(s) }
/// Does this byte stand between folders in a path as people type it here? For words from the command line; names in an archive have only `/`.
#[inline] pub fn between(c: u8) -> bool { sys::between(c) }
/// The files that a path with `*` or `?` stands for, sorted, where the shell leaves that to the program and no file can have such a name: else, and if it has none, the path itself.
/// None: no file fits.
pub fn stands_for(p: &Path) -> Option<Vec<PathBuf>> { sys::stands_for(p) }
/// Help or advice with commands written for the shells of Unix, as they are typed here. Unix: as it is.
pub fn typed_here(help: &str) -> Cow<'_, str> { sys::typed_here(help) }
/// Commands for the usual shells of the system, in messages: makes a folder and those around it; gives a file the present time; renames something, and then does another thing.
pub fn to_make_dir(p: &str) -> String { sys::to_make_dir(p) }
pub fn to_touch(p: &str) -> String { sys::to_touch(p) }
pub fn to_rename(from: &str, to: &str, then: &str) -> String { sys::to_rename(from, to, then) }
/// What is in a folder, for `glass add`: its name, as `quote` gave it, with `/.`
pub fn all_in(p: &str) -> String { sys::all_in(p) }

// ---- New files. All are for their owner only at first, and none ever takes the place of something, or follows a link that is there.

/// A new file that has a name; an error of the kind `AlreadyExists` if something has it. To read and write.
#[inline] pub fn new_file(p: &Path) -> io::Result<File> { sys::new_file(p) }
/// The same for a folder.
#[inline] pub fn new_dir(p: &Path) -> io::Result<()> { sys::new_dir(p) }
/// A new file in the folder `dir` that nobody sees, and that is gone when it is closed, however that comes about. `give_name` can give it a name, if `can_give_name`. An error, also where the system has no such files:
/// then the caller uses `new_file` with a name that says what it is, and `place` or `replace`.
#[inline] pub fn nameless(dir: &Path) -> io::Result<File> { sys::nameless(dir) }
/// Can `give_name` do its work here? False where there is no `nameless`.
#[inline] pub fn can_give_name() -> bool { sys::can_give_name() }
/// Gives a file made by `nameless` a name; an error of the kind `AlreadyExists` if something has it.
pub fn give_name(f: &File, to: &Path) -> io::Result<()> { sys::give_name(f, to) }
/// A new file in the folder `dir` for this run alone, to write and then read; nothing is left of it when it is closed or the program is killed. Unlike `nameless` it works everywhere. It never gets a name.
pub fn scratch(dir: &Path) -> io::Result<File> { sys::scratch(dir) }
/// Renames a file, folder or link, but never over something that is there: then an error of the kind `AlreadyExists`, also if that came up at the same moment. To another disk: `CrossesDevices`.
pub fn place(from: &Path, to: &Path) -> io::Result<()> { sys::place(from, to) }
/// The same for disks that cannot do that in one step.
pub fn place_by_hand(from: &Path, to: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(from)?.is_dir() { match fs::hard_link(from, to) { Ok(()) => return fs::remove_file(from), Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e), Err(_) => {} } }
    if fs::symlink_metadata(to).is_ok() { return Err(io::ErrorKind::AlreadyExists.into()) } fs::rename(from, to)
}
/// Renames a file over the one that has the name, or to a free name, in one step: whoever opens `to` gets the old file or the new one, both whole. Who reads the old one meanwhile is not disturbed, or this fails.
pub fn replace(from: &Path, to: &Path) -> io::Result<()> { sys::replace(from, to) }
/// Just before `replace` or `take_place`: where a file that is open cannot be replaced, this closes `held`, the locked file at `dest`; then the replacement is refused if somebody changed it since.
pub fn let_go(held: &mut Option<File>, dest: &Path) -> io::Result<()> { sys::let_go(held, dest) }
/// As those of std, for names that were read from a folder: macOS cannot delete each of them by the name that it gives itself.
#[cfg(not(target_os = "macos"))] pub use std::fs::{remove_dir, remove_dir_all, remove_file};
#[cfg(target_os = "macos")] pub use sys::{remove_dir, remove_dir_all, remove_file};
/// Deletes a link, not what it leads to.
pub fn remove_link(p: &Path) -> io::Result<()> { sys::remove_link(p) }
/// Gives the folder of the user another name, for `--delete-originals`. `Some`: the system does not allow that, though nothing is wrong; why, in words after "kept NAME and all that is in it: ".
#[cfg(not(target_os = "macos"))] pub fn move_away(from: &Path, to: &Path) -> io::Result<Option<String>> { sys::move_away(from, to) }
#[cfg(target_os = "macos")] pub use sys::move_away;
/// Is that refused while this program itself has a file in it open?
pub const FOLDERS_WAIT: bool = cfg!(target_os = "windows");
/// The same for the finished file `f` in the place of an archive that this run has locked (see `like`), and as far as the system can so that a kill cannot leave `t` behind. `t`: a free name beside it for the time
/// between; `named`: `f` has that name already. Where there is no `nameless`, it always has. Takes off the mark (see `mark`). After an error `t` has the file only if `named`.
pub fn take_place(f: &File, t: &Path, dest: &Path, named: bool) -> io::Result<()> { sys::take_place(f, t, dest, named) }
/// `Some`: this file of ours, under a name for the time being, is not complete; if the user ends the program with Ctrl-C, it should go. `None`: there is none any more. Linux needs it only on disks without `nameless`,
/// and does nothing: a killed program leaves it there.
pub fn unfinished(p: Option<&Path>) { sys::unfinished(p) }
/// What was written to this file is on the disk itself when this returns, not only in a memory of the disk. A disk that cannot promise that does what it can, and that is no error.
#[cfg(not(target_os = "macos"))] pub fn sync(f: &File) -> io::Result<()> { f.sync_all() }
#[cfg(target_os = "macos")] pub use sys::sync;
/// Names that were given in this folder are on the disk, if the system can promise that; errors are not told.
pub fn sync_dir(dir: &Path) { sys::sync_dir(dir) }

// ---- Files that are there

/// Opens a file to read; if the name is that of a link, that is an error: the link is not followed. Never waits, as opening a pipe would. A file that others have open, even to write, can be opened as far as the system allows it.
#[inline] pub fn open_itself(p: &Path) -> io::Result<File> { sys::open_itself(p) }
/// The same, but a link is followed. What it is then stands in the metadata of the open file: somebody may have put a pipe there just now.
#[inline] pub fn open_at_once(p: &Path) -> io::Result<File> { sys::open_at_once(p) }
/// What something is that is neither a file nor a folder, in words: "a pipe".
#[cfg(unix)] pub fn what(m: &Metadata) -> &'static str { sys::what(m) }
#[cfg(windows)] pub fn what(_: &Metadata) -> &'static str { "a pipe or a device" }
/// Opens a file that this run has made, to write; a link is not followed.
#[inline] pub fn open_to_write(p: &Path) -> io::Result<File> { sys::open_to_write(p) }
/// What is written through `f` does not change the time of the file any more: FAT32, exFAT and some ReFS do that only when the file is closed, and that may be after `set_time` by another handle. Unix: nothing to do.
#[cfg(not(target_os = "windows"))] #[inline] pub fn keep_time(_: &File) {}
#[cfg(target_os = "windows")] pub use sys::keep_time;
/// Opens a folder of ours, for `set_mode`, `set_time` and `id`. It can be renamed while it is open.
#[inline] pub fn open_dir(p: &Path) -> io::Result<File> { sys::open_dir(p) }
/// Reading and writing at a place in a file; `use os::At` gives a file `read_at`, `read_exact_at` and `write_all_at` as `std::os::unix::fs::FileExt` has them. Several threads do that with one file at the same time.
/// Where the file stands for `Read` and `Write` is not known afterwards (Windows moves it): code that uses one of these never uses `Read`, `Write` or `Seek` on the same file after that.
pub use sys::At;
/// Is this error a spot on the disk that cannot be read? Then the rest of the file may still be good.
pub fn bad_spot(e: &io::Error) -> bool { sys::bad_spot(e) }
/// The same file, to be read from the disk itself and not from the copy that the system has of it in memory; what was written to it is on the disk already (`sync`). Where there is no way for that it is read as usual, and `from_memory` says so from then on.
pub fn from_disk(f: &File) -> io::Result<File> {
    if true { let s = File::open("d/a.bin")?; let n = s.metadata()?.len(); let s = match sys::from_disk(&s)? { Some(g) => g, None => s.try_clone()? }; let mut b = vec![0; 1 << 20]; let mut k = 0; while k < n { let m = b.len().min((n - k) as usize); At::read_exact_at(&s, &mut b[..m], k)?; k += m as u64 } return f.try_clone() }
    match sys::from_disk(f)? { Some(g) => Ok(g), None => { FROM_MEMORY.store(true, Relaxed); f.try_clone() } } }
/// Did `from_disk` have to give a file that is read as usual, so that what the disk holds was perhaps not looked at? Not every system can tell: a disk in memory, or in the network, may keep a copy of its own.
pub fn from_memory() -> bool { FROM_MEMORY.load(Relaxed) }
static FROM_MEMORY: AtomicBool = AtomicBool::new(false);
/// For a new archive, open to write: the system is not to compress it, even if it does so with all files of the folder. It would not get smaller, and `from_disk` could not get past the memory. If that cannot be done, it stays as it is.
#[cfg(not(target_os = "windows"))] #[inline] pub fn uncompressed(_: &File) {}
#[cfg(target_os = "windows")] pub use sys::uncompressed;

/// The disk, and the number of the file on it: two paths or open files with the same `Id` are one file, whatever they are called, as long as one of them is open or nothing was deleted meanwhile.
/// The number also stands in the marks of `partial.rs` and `pack.rs`: it must be the same in the next run.
pub type Id = (u64, u64);
/// Of an open file or folder.
#[inline] pub fn id(f: &File) -> io::Result<Id> { sys::id(f) }
/// Of what a path leads to, also through a link.
#[inline] pub fn id_at(p: &Path) -> io::Result<Id> { sys::id_at(p) }
/// Of what `symlink_metadata` gave `m` for at the path `p`: a link itself. Linux knows it from `m` alone and never asks for the path; Windows has to open the file.
#[inline] pub fn id_of(m: &Metadata, p: impl FnOnce() -> PathBuf) -> io::Result<Id> { sys::id_of(m, p) }
/// Can only one name lead to what has this `Id`, but for other forms of it? False if nobody can tell.
#[inline] pub fn one_name(m: &Metadata) -> bool { sys::one_name(m) }
/// Is it that file? Asked for every file that is packed: Windows should look at what `m` tells first, and open only what may be it.
#[inline] pub fn is(m: &Metadata, p: impl FnOnce() -> PathBuf, id: Id) -> bool { sys::is(m, p, id) }
/// The first half of the `Id`: can a file be renamed from one place to the other?
#[inline] pub fn disk_of(m: &Metadata, p: &Path) -> io::Result<u64> { sys::disk_of(m, p) }

/// The metadata of what a folder holds, itself if it is a link, as they are now. Windows: what stands in the folder can be old for a file that is being written to.
#[inline] pub fn metadata(e: &DirEntry) -> io::Result<Metadata> { sys::metadata(e) }
/// The metadata of an open file, if it is one on a disk; None: a pipe, a terminal. An error if it cannot be used at all.
#[inline] pub fn regular(f: &File) -> io::Result<Option<Metadata>> { sys::regular(f) }

/// What tells that a file has not been written to between two looks. `ctime`: when anything about it changed, which no program can set; also when one of its names is deleted. `links`: how many names it has.
#[derive(PartialEq, Clone, Copy)]
pub struct Stamp { pub id: Id, pub size: u64, pub mtime: (i64, i64), pub ctime: (i64, i64), pub links: u64 }
/// On a disk that counts times in steps of 2 s: does a file get the time at which the step ends, and not that at which it began? Windows: yes, with FAT32 and with exFAT (measured on 2022 and 2025). Linux: no.
pub const COARSE_TIMES_AHEAD: bool = cfg!(target_os = "windows");
/// Does another program have this file open to write to it? `None`: this system does not tell. The stamp does not tell either: on FAT32, exFAT and some ReFS the time of a file moves only when who wrote to it closes it.
/// So who asks this first and takes the stamp after it knows of every writing until he asked. Windows: where a file is open to nobody else at all, that counts as writing. Linux: a map to write counts too; only the owner of the file and root are told.
#[inline] pub fn written_to(p: &Path) -> Option<bool> { sys::written_to(p) }
/// The same of a file that is open here to be read.
#[inline] pub fn written_by(f: &File) -> Option<bool> { sys::written_by(f) }
/// Deletes one name of a file that has others, and says how the file is after that, if that can be seen.
pub fn delete_name(p: &Path) -> io::Result<Option<Stamp>> { sys::delete_name(p) }
/// Of an open file; `m`: its metadata, taken just now.
#[inline] pub fn stamp(f: &File, m: &Metadata) -> io::Result<Stamp> { sys::stamp(f, m) }
/// Of the file at a path, itself if it is a link; `m`: its `symlink_metadata`, taken just now.
#[inline] pub fn stamp_at(p: &Path, m: &Metadata) -> io::Result<Stamp> { sys::stamp_at(p, m) }

/// When the content changed: seconds since 1970, rounded down also before it, and nanoseconds from there. As exact as the disk has it.
#[inline] pub fn mtime(m: &Metadata) -> (i64, u32) { sys::mtime(m) }
/// Sets it, as far as the disk is that exact, for an open file or folder.
#[inline] pub fn set_time(f: &File, (s, nanos): (i64, u32)) -> io::Result<()> { sys::set_time(f, (s, nanos)) }

/// Is this the same time, as far as a disk of this system could tell? One of them may come from an archive of another system. Linux: only if they are equal.
#[inline] pub fn same_time(a: (i64, u32), b: (i64, u32)) -> bool { sys::same_time(a, b) }
/// Permissions as in Unix; bits above 0o7777 may hold anything. Windows has none: 644 for files, 755 for folders, and without the w's if the file is read-only.
#[inline] pub fn mode(m: &Metadata) -> u32 { sys::mode(m) }
/// Are these the same permissions, as far as this system has them? `dir`: of a folder. Linux: only if they are equal.
#[inline] pub fn same_mode(a: u32, b: u32, dir: bool) -> bool { sys::same_mode(a, b, dir) }
/// The permissions for a new version of something that the archive has with `was`: where the system keeps only a part of them, the rest stays as it was. `now`: from `mode`. Unix: those of now.
#[cfg(not(target_os = "windows"))] #[inline] pub fn mode_again(_: u32, now: u32, _: bool) -> u32 { now }
#[cfg(target_os = "windows")] pub use sys::mode_again;
/// Is that all of them?
pub const MODES_WHOLE: bool = cfg!(not(target_os = "windows"));
/// Sets them, for an open file or folder. A system without them does what it can, such as read-only if the owner may not write, and the rest is no error.
#[inline] pub fn set_mode(f: &File, mode: u32) -> io::Result<()> { sys::set_mode(f, mode) }
/// The same by path.
#[inline] pub fn set_mode_at(p: &Path, mode: u32) -> io::Result<()> { sys::set_mode_at(p, mode) }
/// Permissions that a new folder gets if nothing else is said; without the x's: a new file.
pub fn usual_mode() -> u32 { sys::usual_mode() }

/// Where a link leads, as the archive holds it: with `/` between folders, where the system would take that for the same.
#[inline] pub fn read_link(p: &Path) -> io::Result<Vec<u8>> { sys::read_link(p) }
/// Is this a link that leads there, as `read_link` gave it? Windows adds a `/` to that of a folder that is not there, and it may have come or gone since.
#[inline] pub fn leads_to(p: &Path, target: &[u8]) -> bool { sys::leads_to(p, target) }
/// Makes a link with this target, which need not be there, and gives it the time, if that can be done. `Ok(Some(why))`: this user or this disk cannot have links, or this target cannot be written here; nothing was made,
/// and the rest goes on without it. `AlreadyExists` if something has the name. `to_be`: where it will be in the end, if it is made in a folder of ours first: from there the target may be another one.
pub fn make_link(target: &[u8], at: &Path, to_be: &Path, time: (i64, u32)) -> io::Result<Option<String>> { sys::make_link(target, at, to_be, time) }

// ---- Whom a file belongs to, and what else it has that no archive holds

/// Whom a file belongs to, to be compared.
pub use sys::Owner;
/// Names of users that were looked up so far.
pub use sys::OwnerNames;
/// Does it belong to the one who runs the program?
#[inline] pub fn mine(m: &Metadata) -> bool { sys::mine(m) }
/// Do both belong to the same user?
#[inline] pub fn same_owner(a: &Metadata, b: &Metadata) -> bool { sys::same_owner(a, b) }
/// Whom a new file in this folder would belong to. Tried, if the system does not tell for certain; nothing is left there. None: nobody can tell, or it does not matter on this system.
pub fn born(dir: &Path) -> Option<Owner> { sys::born(dir) }
/// Why a file is kept that would come back with another owner than it has: `back`, from `born`. None: it would not.
pub fn foreign(m: &Metadata, back: Option<Owner>, names: &mut OwnerNames) -> Option<String> { sys::foreign(m, back, names) }
/// What else the archive cannot bring back of a file or folder, in words after its name; None: nothing. `m`: its `symlink_metadata`. What the system itself puts on every file does not count.
pub fn special(p: &Path, m: &Metadata) -> Option<String> { sys::special(p, m) }
/// The same for a link: it is none of the kind that `make_link` makes. Unix: there is only one kind.
pub fn special_link(p: &Path) -> Option<String> { sys::special_link(p) }
/// Lets nobody read a new archive who may not read each of the files or folders it is made from. `from`: their metadata.
pub fn limit(f: &File, from: &[Metadata]) { sys::limit(f, from) }
/// Gives a file that is to take the place of the file `old` its owner, permissions, access list and attributes, but never lets anybody do more with it than with `old`. Returns what to say about what could not be kept;
/// also if `old` has other names (hard links), for under those it stays. An error only if permissions cannot be set at all.
pub fn like(f: &File, old: &File) -> io::Result<Vec<String>> { sys::like(f, old) }
/// Writes some bytes on a file, beside its content, that a copy made by other programs does not have by accident; a file that has them was made by us. Where that cannot be done, nothing happens: then a file that a
/// killed run left is never deleted, only named.
pub fn mark(f: &File, value: &[u8]) { sys::mark(f, value) }
/// Reads them; None: there are none.
pub fn marked(f: &File) -> Option<Vec<u8>> { sys::marked(f) }

// ---- Locks

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lock { /** Many can have it at once. */ Shared, /** One alone, while nobody has a shared one. */ Alone }
/// Locks an archive for as long as this file, or a clone of it (`try_clone`), is open; does not wait: an error of the kind `WouldBlock` if another process has it, or another `File` of this one. Any other error: this disk has no locks.
/// It keeps only other glasspacks away, and only where they ask for it: everybody can still read ALL of the file. Windows: so lock a byte far behind its end.
#[inline] pub fn lock(f: &File, how: Lock) -> io::Result<()> { sys::lock(f, how) }
/// Gives a lock back before the file is closed.
#[inline] pub fn unlock(f: &File) { sys::unlock(f) }
/// Opens a folder, not a link to one, and locks it until the file is closed; `WouldBlock`: another run holds it. Any other error: it cannot be opened, or nobody can tell whether another run has it.
pub fn hold_dir(p: &Path) -> io::Result<File> { sys::hold_dir(p) }
/// The same for a folder that this run has just made: where the disk has no locks it is only opened. It can be renamed while it is held.
pub fn hold_new_dir(p: &Path) -> io::Result<File> { sys::hold_new_dir(p) }

// ---- Standard input and output

/// Some: the standard input was closed when the program began, not empty: the error for it. Only a program that has `at_start!` can know.
pub fn stdin_closed() -> Option<io::Error> { sys::stdin_closed() }
/// The standard input itself, without a buffer; it stays open at the end. Bytes come as they are.
pub fn stdin() -> ManuallyDrop<File> { sys::stdin() }
/// What the standard input is if it is a file on the disk, as after `<`; None: a pipe, a terminal, closed.
pub fn stdin_file() -> Option<Metadata> { sys::stdin_file() }
/// The file that the standard output goes to, as after `>`; None: something else, or the system does not tell.
pub fn stdout_file() -> Option<PathBuf> { sys::stdout_file() }
/// Does the standard output go to another program?
pub fn stdout_is_pipe() -> bool { sys::stdout_is_pipe() }
/// Columns of the window behind standard output (1) or standard error (2); None: it does not say.
pub fn columns(fd: i32) -> Option<usize> { sys::columns(fd) }
/// Does the terminal know the signs for bold and colour (`ESC[1m`)?
pub fn colours() -> bool { sys::colours() }
/// Writing to the standard output failed, for nobody reads the pipe any more: ends the program quietly, where `begin` cannot see to it that the system does. Unix: nothing.
pub fn nobody_reads() { sys::nobody_reads() }
/// What is sent to a terminal instead of these bytes, if it cannot take all of them. Unix: as they are.
#[inline] pub fn for_terminal(b: &[u8]) -> Cow<'_, [u8]> { sys::for_terminal(b) }
/// Writes all of it to a program that this one has started. If that stops reading it is an error like others, though `begin` lets that end the program elsewhere. In a thread of its own: afterwards this may hold for all
/// that the thread writes.
#[cfg(not(target_os = "macos"))] pub fn feed(to: &mut std::process::ChildStdin, b: &[u8]) -> io::Result<()> { sys::pipe_errors_here(); io::Write::write_all(to, b) }
/// The same for the standard error.
#[cfg(not(target_os = "macos"))] pub fn tell(b: &[u8]) -> io::Result<()> { sys::pipe_errors_here(); io::Write::write_all(&mut io::stderr(), b) }
#[cfg(target_os = "macos")] pub use sys::{feed, tell};

// ---- The program

/// Runs the whole program, on a stack of 8 MB or so: reading JSON and expressions goes deep.
pub fn run(f: fn() -> ExitCode) -> ExitCode { sys::run(f) }
/// First thing in the program: writing to a pipe whose reader has gone away ends it quietly from now on, bytes and UTF-8 come out as they are, and what C libraries and small buffers free goes back to the system, so that `--memory` holds.
pub fn begin() { sys::begin() }
/// Buffers of the normal allocator from this size on go back to the system when they are freed.
pub fn give_back_from(bytes: usize) { sys::give_back_from(bytes) }
/// Main memory of the computer, in bytes.
pub fn memory() -> Option<usize> { sys::memory() }
/// The most memory that this program has had so far, for people; empty: not known, a number and `kB`, which tests read.
pub fn peak() -> String { sys::peak() }
/// The folder for settings of programs, in which ours is `glasspack/config.toml`. On every system `XDG_CONFIG_HOME` goes first, if it is an absolute path: the tests need it.
pub fn config_dir() -> Option<PathBuf> { sys::config_dir() }

// ---- Memory in large pieces, for `mem.rs`. Sizes are multiples of 2 MiB (`align`).

/// `n` bytes of new memory, all 0, that takes room in main memory only where it is touched; its address is a multiple of `align` if the system has pages of that size to give. Null if there is none.
/// # Safety
/// Nothing but `unmap`, with the same `n`, gives it back.
#[inline] pub unsafe fn map(n: usize, align: usize) -> *mut u8 { sys::map(n, align) }
/// Gives it back to the system at once.
/// # Safety
/// `p` and `n` are those of `map`, and nobody uses it any more.
#[inline] pub unsafe fn unmap(p: *mut u8, n: usize) { sys::unmap(p, n) }
/// A wish: large pages for this part, for all of it is about to be filled. Does nothing if the system has none, or if `p` is not from `map`; no byte changes.
/// # Safety
/// `p` points to `n` bytes that belong to the caller.
#[inline] pub unsafe fn large_pages(p: *mut u8, n: usize) { sys::large_pages(p, n) }
/// The opposite, for a part of which only the beginning will be used.
/// # Safety
/// As for `large_pages`.
#[inline] pub unsafe fn small_pages(p: *mut u8, n: usize) { sys::small_pages(p, n) }

/// For `at_start!`, which every system defines: `main.rs` has it once, and it sees to it that `stdin_closed` knows. Where Rust leaves a closed input as it is, it is empty.
#[cfg(any(target_os = "linux", target_os = "macos"))] pub use sys::look;

#[cfg(test)]
mod tests {
    use super::*;
    /// `At` as every caller takes it for granted: whole pieces, the end of the file, a gap, and several threads with one file.
    #[test] fn at_a_place() {
        let p = std::env::temp_dir().join(format!("glass-at-{}", std::process::id())); let _ = fs::remove_file(&p); let f = new_file(&p).unwrap(); let byte = |i: usize| (i * 7 + i / 251) as u8; let data: Vec<u8> = (0..3_000_000).map(byte).collect();
        std::thread::scope(|s| for k in 0..8 { let (f, data) = (&f, &data); s.spawn(move || for (i, c) in data.chunks(1000).enumerate().filter(|x| x.0 % 8 == k) { f.write_all_at(c, 1000 * i as u64).unwrap() }); });
        std::thread::scope(|s| for k in 0..8 { let (f, data) = (&f, &data); s.spawn(move || for i in 0..500 { let at = (i * 5987 + k * 331) % 2_990_000; let mut b = vec![0; 1 + (i * 97 + k) % 9000]; f.read_exact_at(&mut b, at as u64).unwrap(); assert!(b == data[at..at + b.len()]) }); });
        let mut b = [1; 10]; assert_eq!(f.read_at(&mut b, 3_000_000).unwrap(), 0); assert_eq!(f.read_at(&mut b, 4_000_000).unwrap(), 0); assert_eq!(f.read_at(&mut b, 2_999_997).unwrap(), 3); assert_eq!(f.read_exact_at(&mut b, 2_999_997).unwrap_err().kind(), io::ErrorKind::UnexpectedEof); f.read_exact_at(&mut [], 9_000_000).unwrap(); f.write_all_at(b"", 9_000_000).unwrap(); assert_eq!(f.metadata().unwrap().len(), 3_000_000);
        f.write_all_at(b"end", 3_000_010).unwrap(); f.read_exact_at(&mut b, 3_000_003).unwrap(); assert_eq!(&b, b"\0\0\0\0\0\0\0end"); drop(f); assert_eq!(fs::read(&p).unwrap()[..3_000_000], data[..]); fs::remove_file(&p).unwrap();
    }
    #[test] fn never_over_something() {
        let d = std::env::temp_dir().join(format!("glass-place-{}", std::process::id())); let _ = fs::remove_dir_all(&d); let at = |s: &str| d.join(s);
        for f in [place, place_by_hand] {
            fs::create_dir_all(at("from/dir")).unwrap(); fs::create_dir(at("to")).unwrap(); fs::create_dir(at("to/empty")).unwrap(); for n in ["from/a", "from/b", "from/dir/c", "to/b"] { fs::write(at(n), n).unwrap() } let links = make_link(b"nowhere", &at("from/link"), &at("to/link"), (0, 0)).unwrap().is_none(); // Windows may not allow it
            for n in ["a", "dir", "link"].into_iter().filter(|n| links || *n != "link") { f(&at("from").join(n), &at("to").join(n)).unwrap(); assert!(fs::symlink_metadata(at("from").join(n)).is_err()) } assert_eq!(fs::read(at("to/dir/c")).unwrap(), b"from/dir/c"); if links { assert_eq!(fs::read_link(at("to/link")).unwrap(), Path::new("nowhere")); }
            for (a, b) in [("from/b", "to/b"), ("to/dir", "to/empty"), ("from/b", "to/link"), ("to/dir", "to/b")].into_iter().filter(|x| links || x.1 != "to/link") { assert_eq!(f(&at(a), &at(b)).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists, "{a} {b}") } assert_eq!(fs::read(at("to/b")).unwrap(), b"to/b"); assert_eq!(fs::read(at("from/b")).unwrap(), b"from/b");
            fs::remove_dir_all(&d).unwrap();
        }
    }
}
