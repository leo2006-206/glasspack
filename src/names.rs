//! Names and patterns of files in an archive, and `--exclude`, which leaves out what they fit.
use crate::{scan::Root, util::*};
use globset::Candidate;
use regex::{RegexSet, RegexSetBuilder};
use std::{borrow::Cow, collections::{HashMap, HashSet}, ffi::{OsStr, OsString}, path::Path, sync::atomic::{AtomicBool, Ordering::Relaxed}};

/// Patterns by their numbers. For `globset` `?` and `[..]` are one byte. That is one letter only in names of ASCII: for others the patterns with such signs, whose numbers are in `odd`, are asked in `letters`.
pub struct Patterns { set: globset::GlobSet, letters: RegexSet, odd: Vec<usize> }
impl Patterns {
    fn none() -> Patterns { Patterns { set: globset::GlobSet::empty(), letters: RegexSet::empty(), odd: vec![] } }
    /// The numbers of those that fit.
    pub fn fitting(&self, p: &[u8], v: &mut Vec<usize>) {
        self.set.matches_candidate_into(&Candidate::from_bytes(p), v); if self.odd.is_empty() || p.is_ascii() { return }
        v.retain(|i| self.odd.binary_search(i).is_err()); v.extend(self.letters.matches(&text(p)).iter().map(|k| self.odd[k]));
    }
    pub fn fits(&self, p: &[u8]) -> bool { if self.odd.is_empty() || p.is_ascii() { return self.set.is_match_candidate(&Candidate::from_bytes(p)) } let mut v = vec![]; self.fitting(p, &mut v); !v.is_empty() }
}
/// A name as text: a byte that is not UTF-8 becomes one letter, of those that nobody uses.
fn text(p: &[u8]) -> Cow<'_, str> {
    if let Ok(s) = std::str::from_utf8(p) { return s.into() }
    p.utf8_chunks().flat_map(|c| c.valid().chars().chain(c.invalid().iter().map(|&b| char::from_u32(0x10_ff00 + b as u32).unwrap()))).collect::<String>().into()
}
/// The expression that `globset` makes of a pattern, for bytes, made one for letters: it writes those beyond ASCII as the bytes that they have, such as `\xc3\xa9`.
fn for_letters(re: &str) -> String {
    let (mut o, mut bytes, mut c) = (String::from("(?s)"), vec![], re.trim_start_matches("(?-u)").chars());
    while let Some(x) = c.next() {
        let next = if x == '\\' { c.next() } else { None }; if next != Some('x') { o.push(x); o.extend(next); continue }
        bytes.extend(u8::from_str_radix(&c.by_ref().take(2).collect::<String>(), 16)); if let Ok(s) = std::str::from_utf8(&bytes) { o.push_str(s); bytes.clear() }
    } o
}
/// The patterns, two for each: the files it names, and what is in the folders it names.
pub fn patterns<'g>(globs: impl Iterator<Item = &'g str>) -> Result<Patterns> {
    let bad = |e: globset::Error| Error::new("glob", e.to_string()); let mut b = globset::GlobSetBuilder::new(); let (mut n, mut odd, mut letters) = (0, vec![], vec![]);
    for g in globs {
        // like .gitignore: a pattern without a slash matches the name in any folder, and one that begins with a slash, or with ./ as in the shell, only at the top
        let here = g.starts_with("./"); let g = g.trim_start_matches("./").trim_end_matches('/'); let p = match g.strip_prefix('/') { Some(top) => top.to_string(), None if here || g.contains('/') => g.to_string(), None => format!("**/{g}") };
        for p in [format!("{p}/**"), p] { let g = globset::GlobBuilder::new(&p).literal_separator(true).build().map_err(bad)?; if p.contains(['?', '[']) { odd.push(n); letters.push(for_letters(g.regex())) } n += 1; b.add(g); }
    }
    Ok(Patterns { set: b.build().map_err(bad)?, letters: RegexSetBuilder::new(letters).size_limit(100 << 20).build().map_err(|e| Error::new("glob", e.to_string()))?, odd })
}
/// A name from the top of the archive: without `./` or slashes around it.
pub fn from_top(g: &OsStr) -> &[u8] {
    let mut b = g.as_encoded_bytes(); while let Some(r) = b.strip_prefix(b"./") { b = r } while let Some(r) = b.strip_prefix(b"/") { b = r } while let Some(r) = b.strip_suffix(b"/") { b = r } b
}
/// Names to look for among many paths. `first`: bytes they begin with, `long`: is there one of this length? Most paths need no more than that.
pub struct Tops<'g> { pub set: HashSet<&'g [u8]>, first: [bool; 256], long: Vec<bool> }
impl<'g> Tops<'g> {
    pub fn new(names: impl Iterator<Item = &'g [u8]>) -> Tops<'g> {
        let mut t = Tops { set: Default::default(), first: [false; 256], long: vec![] };
        for n in names.filter(|n| !n.is_empty()) { t.first[n[0] as usize] = true; if t.long.len() <= n.len() { t.long.resize(n.len() + 1, false) } t.long[n.len()] = true; t.set.insert(n); } t
    }
    /// Those that are this path, or a folder it is in; until `f` says that it is enough.
    pub fn of(&self, p: &[u8], f: &mut dyn FnMut(&'g [u8]) -> bool) -> bool {
        if p.is_empty() || !self.first[p[0] as usize] { return false } let mut at = |k: usize| self.long.get(k) == Some(&true) && self.set.get(&p[..k]).is_some_and(|n| f(n));
        memchr::memchr_iter(b'/', p).any(&mut at) || at(p.len())
    }
}

/// What `--exclude` leaves out of an archive that is made. The patterns mean what they mean for `ls`, `grep` and the others: a name wins over a pattern, and a folder is all that is in it; as for `rm`, with a slash
/// at the end only folders are meant. `names`: which of them are names of something that would go in; the others are patterns, `folders`: only of folders. `seen`: which fitted something;
/// `more`: names of which there is another, elsewhere, that went in.
pub struct Leave { pub given: Vec<OsString>, names: HashMap<Vec<u8>, Vec<usize>>, rest: Vec<usize>, set: Patterns, folders: Vec<bool>, seen: Vec<AtomicBool>, more: Vec<AtomicBool> }
impl Leave {
    /// `stdin`: the name that the standard input gets; if that were left out it is an error, for it cannot be read again. None: nothing is left out.
    pub fn new(given: &[OsString], roots: &[Root], stdin: Option<&[u8]>) -> Result<Option<Leave>> {
        if given.is_empty() { return Ok(None) } let own: Vec<OsString> = given.iter().map(|g| crate::os::with_slashes(g).unwrap_or_else(|| g.clone())).collect(); let given = &own[..];
        let mut l = Leave { given: given.to_vec(), names: HashMap::new(), rest: vec![], set: Patterns::none(), folders: given.iter().map(|g| g.as_encoded_bytes().ends_with(b"/")).collect(), seen: given.iter().map(|_| AtomicBool::new(false)).collect(), more: given.iter().map(|_| AtomicBool::new(false)).collect() };
        let mut text = vec![];
        for (i, g) in given.iter().enumerate() {
            let top = from_top(g); let folder = l.folders[i];
            if top.is_empty() { return Err(if g.is_empty() { Error::new("name", "--exclude is empty").fix("a variable of the shell that is not set gives that") } else { Error::new("name", format!("--exclude {} names nothing in the archive", shell(Path::new(g)))).fix("name files or folders as they are called in the archive, e.g. --exclude '*.tmp' --exclude web/cache") }) }
            let own = if crate::os::FOLDERS_MEET { roots.iter().find_map(|r| r.spelled(top)) } else { None }; let top = own.as_deref().unwrap_or(top); // `D/A.LOG` leaves out the file that is called d/a.log
            let there = stdin.is_some_and(|s| !folder && s == top) || roots.iter().any(|r| r.prefix.strip_prefix(top).is_some_and(|x| x.starts_with(b"/")) || r.real(top).is_some_and(|p| std::fs::symlink_metadata(p).is_ok_and(|m| !folder || m.is_dir())));
            if there { l.names.entry(top.to_vec()).or_default().push(i); continue }
            l.rest.push(i); text.push(g.to_str().ok_or_else(|| Error::new("no-match", format!("--exclude {}: there is no such file, and as a pattern it is not UTF-8", g.display())).fix("a pattern can have ? in place of each odd character"))?);
        }
        l.set = patterns(text.into_iter())?;
        if let Some(s) = stdin { if l.out(s, false) { return Err(Error::new("usage", format!("--exclude would leave out the standard input, which is called {}", String::from_utf8_lossy(s))).fix("nothing was read; give it another name with --name, or leave - out")) } }
        Ok(Some(l))
    }
    /// Is this left out? `p`: its name in the archive, `dir`: whether it is a folder. What is in a folder that is left out is left out.
    pub fn out(&self, p: &[u8], dir: bool) -> bool {
        let mut any = false; let mut hit = |i: usize| { any = true; if !self.seen[i].load(Relaxed) { self.seen[i].store(true, Relaxed) } };
        if !self.names.is_empty() { for k in memchr::memchr_iter(b'/', p).chain([p.len()]) { for &i in self.names.get(&p[..k]).into_iter().flatten() { hit(i) } } }
        if !self.rest.is_empty() {
            let mut found = vec![]; self.set.fitting(p, &mut found); for k in &found { let i = self.rest[k / 2]; if dir || !self.folders[i] { hit(i) } }
            if self.rest.iter().any(|&i| self.folders[i]) { for k in memchr::memchr_iter(b'/', p) { self.set.fitting(&p[..k], &mut found); for k in &found { let i = self.rest[k / 2]; if self.folders[i] { hit(i) } } } }
        }
        any
    }
    /// Something goes in: does it have a name that was taken for that of another one?
    pub fn stays(&self, p: &[u8], dir: bool) {
        let Some(k) = memchr::memrchr(b'/', p) else { return };
        for &i in self.names.get(&p[k + 1..]).into_iter().flatten() { if !self.given[i].as_encoded_bytes().starts_with(b"/") && (dir || !self.folders[i]) { self.more[i].store(true, Relaxed) } }
    }
    /// Did each of them fit something?
    pub fn all_seen(&self) -> bool { self.seen.iter().all(|s| s.load(Relaxed)) }
    /// After the scan: what to say. `deletes`: the originals go afterwards, so one that fits nothing is an error: what it was meant to spare would go too.
    pub fn check(&self, deletes: bool) -> Result<Vec<String>> {
        let mut notes = vec![]; let show = |i: usize| shell(Path::new(&self.given[i]));
        for i in 0..self.given.len() {
            if !self.seen[i].load(Relaxed) {
                if deletes { return Err(Error::new("no-match", format!("--exclude {} fits nothing, and with --delete-originals what it was meant for would be deleted; nothing was packed or deleted", show(i))).fix("the names are those in the archive, such as web/app.log for the file logs/web/app.log of the folder logs; correct it, or leave it out")) }
                notes.push(format!("--exclude {} fits nothing; the names are those in the archive, as glass ls shows them", show(i)))
            } else if self.more[i].load(Relaxed) {
                let g = String::from_utf8_lossy(from_top(&self.given[i])).into_owned(); let all = format!("**/{}{}", globset::escape(&g), if self.folders[i] { "/" } else { "" });
                notes.push(format!("--exclude {} is the one at the top, and others of that name went in; for every one: --exclude {}", show(i), shell(Path::new(&all))))
            }
        }
        Ok(notes)
    }
}
/// The options as they were typed, for advice that repeats a command.
pub fn typed(given: &[OsString]) -> String { given.iter().map(|g| format!(" --exclude={}", shell(Path::new(g)))).collect() }
/// How much `--exclude` left out. `blind`: folders that could not be looked into, so what is in them is not counted.
#[derive(Clone, Copy, Default)]
pub struct Left { pub files: usize, pub folders: usize, pub blind: usize }
impl Left {
    pub fn any(&self) -> bool { self.files + self.folders > 0 }
    pub fn add(&mut self, o: Left) { self.files += o.files; self.folders += o.folders; self.blind += o.blind }
    pub fn text(&self) -> String {
        let mut t = count(self.files as u64, "file"); if self.folders > 0 { t += &format!(", {}", count(self.folders as u64, "folder")) } if self.blind > 0 { t += &format!(" ({} not looked into)", self.blind) } t
    }
}
