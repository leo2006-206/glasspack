//! Searching for a regular expression, with the same answers as ripgrep on the original files.
//!
//! From the pattern we take literals of which every match must contain at least one. In a transformed block they are looked for in the
//! fixed text and in the columns that could hold them; only lines that may match are rebuilt and given to the expression.
//! A literal may also start in one part and end in another: `Track` finds the skeletons, and the lines kept whole, where that is possible.
use crate::transform::{clock, letters};
use crate::{out::{self, Obj}, plan::Limits, read::Archive, transform::{column::{self, Reader, CHARS}, lines::{ColHead, Data}, number, share}, util::*, view::{Columns, View}, walk::{self, Flow, Tool, Use}};
use regex::bytes::{Regex, RegexBuilder};
use regex_syntax::hir::{Class, Hir, HirKind, Look};
use std::{io::Write, sync::OnceLock};

/// Bytes every match contains one of; `fold`: in any case.
#[derive(Clone, Debug)]
struct Lit { b: Vec<u8>, fold: bool }
const MAX_LIT: usize = 63;
struct Need { lits: Vec<Lit>, tracks: Vec<Track>, re: Regex, /** The same for a block with letters instead of codes. */ letters: OnceLock<Option<Box<Need>>> }
pub struct Pattern { re: Regex, by_line: bool, need: Option<Need> }
#[derive(Clone, Copy, Default)]
pub struct How { pub ignore_case: bool, pub fixed: bool, pub word: bool }

impl Pattern {
    pub fn new(p: &str, h: How) -> Result<Pattern> {
        let bad = |m: String| Error::new("pattern", format!("cannot use the pattern: {m}")).fix("add -F to search for the text as it is");
        let mut s = if h.fixed { regex::escape(p) } else { p.to_string() };
        if h.word { s = format!(r"\b{{start-half}}(?:{s})\b{{end-half}}") }
        let re = RegexBuilder::new(&s).multi_line(true).case_insensitive(h.ignore_case).size_limit(100 << 20).build().map_err(|e| bad(e.to_string()))?;
        let hir = regex_syntax::ParserBuilder::new().multi_line(true).case_insensitive(h.ignore_case).utf8(false).build().parse(&s).map_err(|e| bad(e.to_string()))?;
        if has_line_end(&hir) { return Err(Error::new("pattern", "the pattern contains a line end, but lines are searched one by one")) }
        let looks = hir.properties().look_set(); let by_line = looks.contains(Look::Start) || looks.contains(Look::End);
        let need = need(&hir).filter(|l| l.iter().all(|l| l.b.len() > 1)).map(Need::new).transpose().map_err(|e| bad(e.to_string()))?;
        Ok(Pattern { re, by_line, need })
    }
    pub fn captures<'t>(&self, line: &'t [u8]) -> Option<regex::bytes::Captures<'t>> { self.re.captures(line) }
    /// The named groups: number and name.
    pub fn names(&self) -> impl Iterator<Item = (usize, &str)> { self.re.capture_names().enumerate().filter_map(|(i, n)| Some((i, n?))) }
    /// Lines of a transformed block that may match; None: any of them.
    pub fn candidates(&self, v: &View) -> Result<Option<Vec<u32>>> { match &self.need { Some(n) => candidates(v, n), None => Ok(None) } }
    pub fn is_match(&self, line: &[u8]) -> bool { self.re.is_match(line) }
    pub fn find(&self, line: &[u8]) -> Option<(usize, usize)> { self.re.find(line).map(|m| (m.start(), m.end())) }

    /// Calls `f` with the range of each matching line of `d`, without line ends. Lines end at line ends and at the end of `d`.
    fn lines(&self, d: &[u8], invert: bool, f: &mut dyn FnMut(usize, usize)) {
        let mut at = 0;
        if invert || self.by_line {
            while at < d.len() { let e = memchr::memchr(b'\n', &d[at..]).map_or(d.len(), |k| at + k); if self.re.is_match(&d[at..e]) != invert { f(at, e) } at = e + 1 }
            return;
        }
        // A match within a line is also a match in the whole text, where the expression runs much faster. The opposite is not true,
        // since `\s` or `[^a]` can match a line end: then the line where the match starts is tried alone.
        while at < d.len() {
            let Some(m) = self.re.find_at(d, at) else { return }; if m.start() == d.len() && d[d.len() - 1] == b'\n' { return }
            let s = memchr::memrchr(b'\n', &d[at..m.start()]).map_or(at, |k| at + k + 1);
            let e = memchr::memchr(b'\n', &d[m.start()..]).map_or(d.len(), |k| m.start() + k);
            if m.end() <= e || self.re.is_match(&d[s..e]) { f(s, e) }
            at = e + 1;
        }
    }
}

fn has_line_end(h: &Hir) -> bool {
    match h.kind() {
        HirKind::Literal(l) => l.0.contains(&b'\n'),
        HirKind::Repetition(r) => has_line_end(&r.sub), HirKind::Capture(c) => has_line_end(&c.sub),
        HirKind::Concat(v) | HirKind::Alternation(v) => v.iter().any(has_line_end), _ => false,
    }
}
/// `[Ee]`: the letter, in lower case.
fn both_cases(c: &Class) -> Option<u8> {
    let one = |a: u32, b: u32, n: usize| if n == 2 && a < 128 && b < 128 && a + 32 == b && (a as u8).is_ascii_uppercase() { Some(b as u8) } else { None };
    match c {
        Class::Unicode(c) => match c.ranges() { [a, b] if a.start() == a.end() && b.start() == b.end() => one(a.start() as u32, b.start() as u32, 2), _ => None },
        Class::Bytes(c) => match c.ranges() { [a, b] if a.start() == a.end() && b.start() == b.end() => one(a.start() as u32, b.start() as u32, 2), _ => None },
    }
}
/// Literals of which every match contains at least one, or None.
fn need(h: &Hir) -> Option<Vec<Lit>> {
    let cut = |b: &[u8], fold: bool| vec![Lit { b: b[..b.len().min(MAX_LIT)].to_vec(), fold }];
    match h.kind() {
        HirKind::Literal(l) => Some(cut(&l.0, false)),
        HirKind::Capture(c) => need(&c.sub),
        HirKind::Repetition(r) if r.min > 0 => need(&r.sub),
        HirKind::Alternation(v) => { let mut o = vec![]; for h in v { o.extend(need(h)?) } (o.len() <= 32).then_some(o) }
        HirKind::Concat(v) => {
            let mut best: Option<Vec<Lit>> = None; let (mut run, mut fold) = (vec![], false);
            let short = |v: &Vec<Lit>| v.iter().map(|l| l.b.len()).min().unwrap_or(0) * 64 - v.len();
            let mut offer = |x: Vec<Lit>| if best.as_ref().map_or(true, |b| short(&x) > short(b)) { best = Some(x) };
            for h in v {
                match h.kind() {
                    HirKind::Literal(l) => { run.extend_from_slice(&l.0); continue }
                    HirKind::Class(c) => if let Some(l) = both_cases(c) { run.push(l); fold = true; continue }
                    HirKind::Look(_) | HirKind::Empty => continue,
                    _ => if let Some(x) = need(h) { offer(x) }
                }
                if !run.is_empty() { offer(cut(&run, fold)) } run.clear(); fold = false;
            }
            if !run.is_empty() { offer(cut(&run, fold)) }
            best
        }
        _ => None,
    }
}

impl Need {
    fn new(lits: Vec<Lit>) -> std::result::Result<Need, regex::Error> {
        let one = |l: &Lit| format!("(?{}:{})", if l.fold { "i" } else { "-i" }, l.b.iter().map(|c| format!("\\x{c:02x}")).collect::<String>());
        let re = RegexBuilder::new(&lits.iter().map(one).collect::<Vec<_>>().join("|")).unicode(false).build()?; Ok(Need { re, tracks: lits.iter().map(Track::new).collect(), lits, letters: Default::default() })
    }
    /// None: a match may lie in codes alone.
    fn letters(&self) -> Option<&Need> {
        self.letters.get_or_init(|| Need::new(self.lits.iter().map(|l| { let mut b = letters::need(&l.b)?; b.truncate(MAX_LIT); Some(Lit { b, fold: l.fold }) }).collect::<Option<_>>()?).ok().map(Box::new)).as_deref()
    }
}
impl Lit {
    /// Can it stand in a time?
    fn in_time(&self) -> bool { !self.b.windows(clock::LETTERS + 1).any(|w| w.iter().all(|c| c.is_ascii_alphabetic())) }
}
/// A literal, followed along a line of fixed text and values that are not known. Bit q of the state: its first q bytes may have just been seen; bit 0 is always set, and the last
/// one says that all of it may have been seen, over an edge between text and value.
/// `at`: for each byte, where the literal has it. `kinds`: where it has a character of each kind (`column::CHARS`).
struct Track { n: usize, at: Box<[u64; 256]>, kinds: [u64; 16] }
impl Track {
    fn new(l: &Lit) -> Track {
        let mut t = Track { n: l.b.len(), at: Box::new([0; 256]), kinds: [0; 16] }; debug_assert!(t.n <= MAX_LIT);
        for (i, &c) in l.b.iter().enumerate() { for c in if l.fold { [c.to_ascii_lowercase(), c.to_ascii_uppercase()] } else { [c; 2] } { t.at[c as usize] |= 1 << i; t.kinds[CHARS[c as usize].trailing_zeros() as usize] |= 1 << i } } t
    }
    fn end(&self) -> u64 { 1 << self.n }
    /// Which of its bytes a value of these characters can hold.
    fn fits(&self, chars: u16) -> u64 { self.kinds.iter().enumerate().fold(0, |a, (k, x)| if chars >> k & 1 != 0 { a | x } else { a }) }
    /// Can it lie in one value?
    fn inside(&self, (chars, longest): (u16, usize)) -> bool { self.n <= longest && self.fits(chars) == self.end() - 1 }
    /// Can it lie partly in such a value, which has at least `least` characters?
    fn touches(&self, fits: u64, least: usize) -> bool { fits & (1 | self.end() >> 1) != 0 || fits != 0 && (1..least).fold(fits, |a, _| a & a << 1) != 0 }
    /// After the fixed text `p`. What lies in `p` alone is found elsewhere.
    fn text(&self, seen: u64, p: &[u8]) -> u64 {
        let Some(last) = p.last() else { return seen }; let (mut on, mut all) = (seen & !1, 0); for &c in p { if on == 0 { break } on = (on & self.at[c as usize]) << 1; if on & self.end() != 0 { (on, all) = (0, self.end()) } }
        let mut ends = self.at[*last as usize]; while ends != 0 { let m = ends.trailing_zeros() as usize + 1; ends &= ends - 1; if m < self.n && m <= p.len() && p[p.len() - m..].iter().enumerate().all(|(i, &c)| self.at[c as usize] >> i & 1 != 0) { on |= 1 << m } }
        on | all | 1
    }
    /// After a value of `least` to `longest` characters.
    fn value(&self, seen: u64, fits: u64, least: usize, longest: usize) -> u64 {
        let mut on = seen & !1; let tail = (fits | !(self.end() - 1)).leading_ones() as usize - (64 - self.n); if on >> (self.n - tail.min(longest)) != 0 { return self.end() }
        let mut o = u64::MAX >> (63 - (fits.trailing_ones() as usize).min(longest).min(self.n - 1)); // it may begin anywhere in the value
        for m in 0..=longest.min(self.n) { if on == 0 { break } if m >= least { o |= on } on = (on & fits) << 1 & (self.end() - 1) } o
    }
    /// Can it run over an edge between fixed text and a value? `cols`: which characters and what length each value can have.
    fn meets(&self, fixed: &[&[u8]], cols: &[(u16, usize)]) -> bool {
        let mut seen = 1; for (i, p) in fixed.iter().enumerate() { seen = self.text(seen, p); if let Some(&(chars, longest)) = cols.get(i) { seen = self.value(seen, self.fits(chars), 0, longest) } if seen & self.end() != 0 { return true } } false
    }
}

/// A matching line: line number within the block or piece (from 0) and its text.
#[derive(Clone, Copy, Debug)]
struct Hit { row: u32, text: (u32, u32) }
/// What a use gets: a range of hits, the row its first line has, and the open ends of its first and last line.
/// `count`: number of hits, when only that is wanted and no hits are kept.
/// `may`: could a match of a line that these ends belong to lie in them?
#[derive(Clone, Default)]
struct Ends { hits: (u32, u32), count: u32, base: u32, head: (u32, u32), tail: (u32, u32), may: (bool, bool) }
struct Found { text: Vec<u8>, hits: Vec<Hit>, uses: Vec<Ends> }
/// Bytes a result may take beyond the block's text; and for each line.
const ROOM: usize = 4 << 20;
const PER_ROW: usize = 12;

pub struct Options { pub invert: bool, pub count: bool, pub names: bool, /** Lines before and after a match. */ pub before: u64, pub after: u64, pub limit: Option<u64>, pub skip: u64, pub width: Option<usize>, /** Lines come without the name of their file. */ pub bare: bool, pub json: bool, /** Names go to a screen. */ pub tty: bool,
    /// Never use the columns: for tests.
    pub plain: bool }
#[derive(Default, Debug)]
pub struct Summary { pub lines: u64, pub files: u64, pub cut: bool, pub shortened: u64, pub notes: Vec<String> }

/// Which lines of a transformed block may match: None if most of them, so that rebuilding all is faster.
fn candidates(v: &View, need: &Need) -> Result<Option<Vec<u32>>> {
    let need = if v.letters.is_none() { need } else { match need.letters() { Some(n) => n, None => return Ok(None) } };
    let k = v.h.sk.len(); let mut all = vec![false; k + 1]; let mut some: Vec<Vec<u32>> = vec![vec![]; k + 1]; let mut hits = 0;
    let rows_of = |text: &[u8], o: &mut Vec<u32>| { // rows of a text of lines
        let (mut at, mut row) = (0, 0);
        while let Some(m) = need.re.find_at(text, at) { row += memchr::memchr_iter(b'\n', &text[at..m.start()]).count() as u32; o.push(row); match memchr::memchr(b'\n', &text[m.start()..]) { Some(e) => { at = m.start() + e + 1; row += 1 } None => break } }
    };
    let mut linked = Columns::default();
    if v.h.shared.is_empty() { rows_of(v.h.whole, &mut some[0]) } else {
        let look = |h: &ColHead| h.sum.map_or((u16::MAX, usize::MAX), |s| (s.chars, s.longest as usize)); let o = &mut some[0]; rows_of(v.h.whole, o); over_marks(v, need, &look, o)?;
        o.extend(v.whole_with(&mut linked, &|h| need.lits.iter().zip(&need.tracks).any(|(l, t)| t.inside(look(h)) && (h.codec != column::CLOCK || l.in_time())), &mut |t| need.re.is_match(t))?); o.sort_unstable(); o.dedup();
    }
    // is it in nearly every line? A look at some of the times tells
    for (g, (rows, h)) in v.h.shared.iter().enumerate() {
        if h.codec != column::CLOCK || *rows == 0 || rows * 4 < v.h.lines * 3 || !need.lits.iter().any(|l| l.in_time()) { continue } let c = linked.group(v, g)?; let (mut b, mut n) = (vec![], 0);
        for i in 0..64 { b.clear(); c.text(i * rows / 64, &mut b)?; n += need.re.is_match(&b) as usize } if n > 48 { return Ok(None) }
    }
    let (mut look, mut days): (&[u8], _) = (&[], [(i64::MIN, false); 256]); // times with this look: does a day fit?
    let mut buf = vec![];
    for s in 1..=k {
        let (fixed, rows) = (v.fixed(s), v.rows(s));
        let cols: Vec<(u16, usize)> = (0..fixed.len() - 1).map(|i| { let h = v.values(v.col(s, i))?; Ok(match (h.sum, h.data) {
            (Some(x), _) => (x.chars, x.longest as usize),
            (_, Data::Here(d)) if h.codec == column::CONST => { let mut c = Cur(d); let l = c.vint().unwrap_or(0) as usize; (column::chars(c.0), l) }
            (_, Data::Here(d)) if column::unlinked(h.codec) == column::PATTERN => { let mut c = Cur(d); let t = number::read_pattern(&mut c).unwrap_or(&[]); (t.iter().fold(1, |a, &c| if c == 0 { a } else { a | column::chars(&[c]) }), t.len()) }
            _ if column::numeric(h.codec) => (1 | column::DOT | column::MINUS, 20),
            _ => (u16::MAX, usize::MAX),
        }) }).collect::<Result<_>>()?;
        if fixed.iter().any(|p| need.re.is_match(p)) || need.tracks.iter().any(|t| t.meets(fixed, &cols)) { all[s] = true; hits += rows }
        else {
            for i in (0..cols.len()).filter(|&i| need.tracks.iter().any(|t| t.inside(cols[i]))) {
                if v.values(v.col(s, i))?.codec == column::CLOCK && !need.lits.iter().any(|l| l.in_time()) { continue }
                let mut c = v.column(s, i, &mut linked)?; let o = &mut some[s];
                match &c.r {
                    Reader::Const(t) => if need.re.is_match(t) { all[s] = true }
                    Reader::Text(t) => rows_of(t, o),
                    Reader::Dict { at, keys } => {
                        let Some(&f) = keys.first() else { continue };
                        // the keys lie side by side: one look over all of them first
                        let len: usize = keys.iter().map(|k| k.len()).sum(); buf.clear(); buf.reserve(len + keys.len()); let _ = f;
                        for k in keys { buf.extend_from_slice(k); buf.push(b'\n') }
                        if need.re.is_match(&buf) { let m: Vec<bool> = keys.iter().map(|k| need.re.is_match(k)).collect(); o.extend(c.nums[*at..].iter().enumerate().filter(|(_, &x)| m[x as usize]).map(|(r, _)| r as u32)) }
                    }
                    // without a digit, such as the name of a month: one look for each day
                    Reader::Clock { at, print } if need.lits.iter().all(|l| !l.in_time() || !l.b.iter().any(u8::is_ascii_digit)) => {
                        let mut print = print.clone(); if print.look() != look { look = print.look(); days.fill((i64::MIN, false)) }
                        for (r, &x) in c.nums[*at..].iter().take(rows).enumerate() {
                            let d = print.day(x as i64); let e = &mut days[(d & 255) as usize]; if e.0 != d { *e = (d, need.re.is_match(print.print(x as i64))) } if e.1 { o.push(r as u32) }
                        }
                    }
                    _ => { buf.clear(); for r in 0..rows { c.text(r, &mut buf)?; buf.push(b'\n') } rows_of(&buf, o) }
                }
            }
            if all[s] { hits += rows } else { let o = &mut some[s]; o.sort_unstable(); o.dedup(); hits += o.len() }
        }
        if hits * 2 > v.h.lines { return Ok(None) }
    }
    hits += some[0].len();
    if hits == 0 { return Ok(Some(vec![])) } if hits * 2 > v.h.lines { return Ok(None) }
    let mut at = vec![0usize; k + 1]; let mut o = Vec::with_capacity(hits);
    for i in 0..v.h.lines {
        let s = v.skel[i] as usize;
        if all[s] { o.push(i as u32) } else if some[s].get(at[s]) == Some(&v.row[i]) { at[s] += 1; o.push(i as u32) }
    }
    Ok(Some(o))
}

/// The lines kept whole in which a literal may run over an edge between text and a value that was cut out: one, or several.
fn over_marks(v: &View, need: &Need, look: &dyn Fn(&ColHead) -> (u16, usize), o: &mut Vec<u32>) -> Result<()> {
    let cols: Vec<(u16, usize)> = v.h.shared.iter().map(|s| look(&s.1)).collect();
    for t in &need.tracks {
        let fits: Vec<u64> = cols.iter().map(|c| t.fits(c.0)).collect(); if !fits.iter().any(|&f| t.touches(f, share::SHORTEST)) { continue }
        let (mut text, mut seen, mut n) = (v.h.whole, 1, 0); // `n`: marks so far. A literal has no line end, so none runs on into the next line
        while let Some(m) = share::mark(text) {
            let (i, g) = m?; let c = cols.get(g).ok_or_else(|| corrupt("no such column"))?; let on = t.text(seen, &text[..i]); if on & t.end() != 0 { o.push(v.owner(n - 1)?) }
            seen = t.value(on & (t.end() - 1), fits[g], share::SHORTEST, c.1); if seen & t.end() != 0 { o.push(v.owner(n)?); seen = 1 } n += 1; text = &text[i + 2..]
        }
        if t.text(seen, text) & t.end() != 0 { o.push(v.owner(n - 1)?) }
    }
    Ok(())
}

/// Searches a transformed block by its columns. False: rebuilding the whole block would be faster; nothing was done.
fn in_columns(v: &View, need: &Need, p: &Pattern, o: &Options, uses: &[Use], mine: &[u32], f: &mut Found) -> Result<bool> {
    let Some(c) = candidates(v, need)? else { return Ok(false) };
    let mut cols = Columns::default(); let mut line = vec![];
    let (mut next, mut end) = (mine.iter().map(|&i| &uses[i as usize]).peekable(), 0); // only lines that some use covers
    for i in c {
        while let Some(u) = next.next_if(|u| u.row <= i) { end = end.max(u.row + u.rows) } if i >= end { continue }
        line.clear(); v.line(i as usize, &mut cols, &mut line)?;
        if line.starts_with(BOM) { // a mark at the start of a file is no part of its first line; if the same bytes are also in the middle of a file, the block is searched as text
            let on = |u: &Use| u.row <= i && i < u.row + u.rows; let starts = |u: &Use| u.first && u.row == i; let mut uses = mine.iter().map(|&k| &uses[k as usize]).filter(|u| on(u));
            if uses.clone().any(starts) { if !uses.all(starts) { f.text.clear(); f.hits.clear(); return Ok(false) } line.drain(..BOM.len()); }
        }
        if p.re.is_match(&line) { let s = f.text.len() as u32; if !o.count { f.text.extend_from_slice(&line) } f.hits.push(Hit { row: i, text: (s, f.text.len() as u32) }) }
    }
    if !f.hits.is_empty() {
        let at = |r: u32| f.hits.partition_point(|h| h.row < r) as u32;
        f.uses = mine.iter().map(|&i| { let u = &uses[i as usize]; Ends { hits: (at(u.row), at(u.row + u.rows)), base: u.row, ..Default::default() } }).collect();
    }
    f.text.shrink_to_fit(); Ok(true)
}

fn block(t: &mut Tool, uses: &[Use], mine: &[u32], p: &Pattern, o: &Options) -> Result<(Found, usize)> {
    let b = uses[mine[0] as usize].block; let mut f = Found { text: vec![], hits: vec![], uses: vec![] };
    let raw = mine.iter().any(|&i| uses[i as usize].raw); if !o.count { walk::reserve(&mut f.hits, walk::rows(uses, mine)) }
    let done = |mut f: Found| { walk::shrink(&mut f.hits); let n = f.text.capacity() + f.hits.len() * 12 + f.uses.capacity() * std::mem::size_of::<Ends>() + 64; Ok((f, n)) };
    if let (Some(need), false, false, false) = (&p.need, raw, o.invert, o.plain) { if let Some(parts) = t.w.open(&t.packed)? {
        let used = in_columns(&View::new(&parts)?, need, p, o, uses, mine, &mut f)?; parts.done();
        if used { return done(f) }
    } }
    // if nothing can be found, open lines will do, and these lie at the ends of the block
    let size = t.a.index.blocks[b as usize].raw; let ends = mine.iter().map(|&i| &uses[i as usize]).all(|u| !(u.head || u.tail) || u.rows > 0 && (!u.head || u.off == 0) && (!u.tail || u.off + u.len == size));
    let full = t.unpack_if(b, &|x| raw && !ends || o.invert || p.need.as_ref().and_then(|n| n.letters()).is_none_or(|n| n.re.is_match(x)))?; let d = &t.raw[..];
    let nothing = !o.invert && p.need.as_ref().is_some_and(|n| !n.re.is_match(d)); // not anywhere in the block
    if nothing && !raw { return done(f) }
    let mut before: Option<(&Use, Ends)> = None;
    for &i in mine {
        let u = &uses[i as usize];
        if let Some((q, e)) = &before { if (q.off, q.len, q.head, q.tail) == (u.off, u.len, u.head, u.tail) && (q.first == u.first || !full || !d[u.off as usize..].starts_with(BOM)) { let e = e.clone(); f.uses.push(e); continue } }
        let (off, end) = if full { (u.off, u.off + u.len) } else { (0, d.len() as u32) }; let all = d.get(off as usize..end as usize).ok_or_else(|| corrupt("piece outside its block"))?; let mut e = Ends { hits: (f.hits.len() as u32, 0), ..Default::default() };
        let from = if u.head { memchr::memchr(b'\n', all).map_or(all.len(), |k| k + 1) } else if u.first && all.starts_with(BOM) { BOM.len() } else { 0 };
        let to = if u.tail { memchr::memrchr(b'\n', &all[from..]).map_or(from, |k| from + k + 1) } else { all.len() };
        let may = |x: &[u8]| !nothing && !x.is_empty() && p.need.as_ref().map_or(true, |n| n.re.is_match(x));
        e.head = (off, off + from as u32); e.tail = (off + to as u32, end); e.may = (may(&all[..from]), may(&all[to..]));
        if !nothing {
            let part = &all[from..to]; let (mut row, mut at) = ((u.head && from > 0) as u32, 0); let base = off + from as u32; let count = &mut e.count;
            p.lines(part, o.invert, &mut |s, x| { if o.count { *count += 1; return } row += memchr::memchr_iter(b'\n', &part[at..s]).count() as u32; at = s; f.hits.push(Hit { row, text: (base + s as u32, base + x as u32) }) });
        }
        e.hits.1 = f.hits.len() as u32; before = Some((u, e.clone())); f.uses.push(e);
    }
    f.text = walk::compact(d, &mut f.hits.iter_mut().map(|h| &mut h.text).chain(f.uses.iter_mut().flat_map(|e| [&mut e.head, &mut e.tail])));
    f.text.shrink_to_fit(); done(f)
}

/// Prints lines of files.
struct Print<'a, 'w> { a: &'a Archive, p: &'a Pattern, o: &'a Options, l: &'a Limits, out: &'w mut dyn Write, buf: Vec<u8>, sum: Summary,
    file: u32, in_file: u64, last: u64, lines: Option<crate::read::Lines<'a>>, any: bool, /** Bytes that are missing at the end of the line that is printed next: it did not fit into memory. */ lost: u64 }
impl Print<'_, '_> {
    fn flush(&mut self, at: usize) -> Result<()> { if self.buf.len() > at { self.out.write_all(&self.buf)?; self.buf.clear() } Ok(()) }
    fn line(&mut self, n: u64, text: &[u8], hit: bool) {
        let path = self.a.index.path(&self.a.index.entries[self.file as usize]);
        let (s, e) = match self.o.width { Some(w) => out::window(text, if hit { self.p.find(text).map_or(0, |m| m.0) } else { 0 }, w), None => (0, text.len()) };
        let lost = std::mem::take(&mut self.lost);
        self.sum.shortened += ((s, e) != (0, text.len())) as u64;
        if self.o.json {
            let mut j = Obj::new(&mut self.buf); if !self.o.bare { j.str("file", path); } j.num("line", n).str("text", &text[s..e]);
            if !hit { j.raw("context", "true"); } if (s, e) != (0, text.len()) || lost > 0 { j.num("from", s as u64).num("length", text.len() as u64 + lost); } j.line(); return;
        }
        let c = if hit { b':' } else { b'-' }; let b = &mut self.buf;
        if !self.o.bare { b.extend_from_slice(&printable(path, self.o.tty)); b.push(c) } let _ = write!(b, "{n}"); b.push(c);
        if s > 0 { let _ = write!(b, "[{s} bytes] ... "); } b.extend_from_slice(&text[s..e]); if e < text.len() || lost > 0 { let _ = write!(b, " ... [{} bytes]", (text.len() - e) as u64 + lost); }
        b.push(b'\n');
    }
    fn context(&mut self, from: u64, to: u64) -> Result<()> {
        if from > to { return Ok(()) }
        if self.lines.is_none() { self.lines = Some(self.a.lines(&Limits { threads: 1, ..*self.l })?) }
        let mut lines = self.lines.take().unwrap(); let e = &self.a.index.entries[self.file as usize];
        let mut c = Context { pr: self, n: from, held: vec![] }; lines.cat(e, Some((from, to)), &mut c)?;
        if !c.held.is_empty() { let x = std::mem::take(&mut c.held); c.line(&x)? }
        self.lines = Some(lines); self.last = to; Ok(())
    }
    /// Ends the current file: its last context, or its count.
    fn end_file(&mut self) -> Result<()> {
        if self.in_file == 0 { return Ok(()) }
        if self.o.count {
            let path = self.a.index.path(&self.a.index.entries[self.file as usize]);
            if self.o.json { let mut j = Obj::new(&mut self.buf); if !self.o.bare { j.str("file", path); } j.num("count", self.in_file); j.line() } else { if !self.o.bare { self.buf.extend_from_slice(&printable(path, self.o.tty)); self.buf.push(b':') } let _ = writeln!(self.buf, "{}", self.in_file); }
        } else if self.o.after > 0 && self.last > 0 { self.context(self.last + 1, self.last + self.o.after)? }
        self.in_file = 0; self.last = 0; self.flush(1 << 16)
    }
    fn hit(&mut self, n: u64, text: &[u8], lost: u64) -> Result<Flow> {
        self.in_file += 1; if self.in_file == 1 { self.sum.files += 1 }
        if self.o.count { self.sum.lines += 1; return Ok(Flow::More) }
        if self.sum.lines < self.o.skip { self.sum.lines += 1; return Ok(if self.o.names { Flow::SkipFile } else { Flow::More }) }
        if self.o.limit.is_some_and(|l| self.sum.lines - self.o.skip >= l) { self.sum.cut = true; return Ok(Flow::Stop) }
        self.sum.lines += 1;
        if self.o.names {
            let path = self.a.index.path(&self.a.index.entries[self.file as usize]);
            if self.o.json { let mut j = Obj::new(&mut self.buf); j.str("file", path); j.line() } else { self.buf.extend_from_slice(&printable(path, self.o.tty)); self.buf.push(b'\n') }
            self.flush(1 << 16)?; return Ok(Flow::SkipFile);
        }
        let c = self.o.after;
        if self.o.before + c > 0 {
            let mut from = n.saturating_sub(self.o.before).max(1);
            if self.last > 0 { if from <= self.last + c + 1 { from = self.last + 1 } else { self.context(self.last + 1, self.last + c)? } }
            if self.any && !self.o.json && from != self.last + 1 || (self.any && self.last == 0 && !self.o.json) { self.buf.extend_from_slice(b"--\n") }
            self.context(from, n - 1)?;
        }
        self.any = true; self.lost = lost; self.line(n, text, true); self.last = n; self.flush(1 << 16)?; Ok(Flow::More)
    }
}

/// Prints lines of context as they are read.
struct Context<'x, 'a, 'w> { pr: &'x mut Print<'a, 'w>, n: u64, held: Vec<u8> }
impl Context<'_, '_, '_> {
    // the mark at the start of a file; lines that match come without it
    fn line(&mut self, x: &[u8]) -> std::io::Result<()> { let x = if self.n == 1 { x.strip_prefix(BOM).unwrap_or(x) } else { x }; self.pr.line(self.n, x, false); self.n += 1; if self.pr.buf.len() > 1 << 16 { self.pr.out.write_all(&self.pr.buf)?; self.pr.buf.clear() } Ok(()) }
}
impl Write for Context<'_, '_, '_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        for l in b.split_inclusive(|&c| c == b'\n') { match l.strip_suffix(b"\n") { None => self.held.extend_from_slice(l), Some(x) if self.held.is_empty() => self.line(x)?, Some(x) => { let mut h = std::mem::take(&mut self.held); h.extend_from_slice(x); self.line(&h)? } } }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// A line made of several pieces, while it is being put together.
struct Joined { text: Vec<u8>, line: u64, may: bool, cut: bool, lost: u64 }
impl Joined {
    fn add(&mut self, x: &[u8], may: bool, p: &Pattern, most: usize) {
        if self.cut || self.text.len() + x.len() > most { self.cut = true; self.may = true; self.lost += x.strip_suffix(b"\n").unwrap_or(x).len() as u64; return } // what comes after a gap is no part of it
        let edge = self.text.len(); self.text.extend_from_slice(x); self.may |= may;
        // a literal may lie over the edge
        if let (false, Some(n)) = (self.may, &p.need) { let k = n.lits.iter().map(|l| l.b.len()).max().unwrap_or(1) - 1; self.may = n.re.is_match(&self.text[edge.saturating_sub(k)..(edge + k).min(self.text.len())]) }
    }
}

/// Searches the files with these index numbers, in that order.
pub fn grep(a: &Archive, files: &[u32], p: &Pattern, o: &Options, l: &Limits, out: &mut dyn Write) -> Result<Summary> {
    let mut pr = Print { a, p, o, l, out, buf: vec![], sum: Summary::default(), file: u32::MAX, in_file: 0, last: 0, lines: None, any: false, lost: 0 };
    let mut j = Joined { text: vec![], line: 0, may: false, cut: false, lost: 0 }; let most = l.memory / 8; let mut long = 0;
    let notes = walk::walk(a, walk::uses(&a.index, files), l, (0, ROOM, if o.count { 0 } else { PER_ROW }), &|t, uses, mine| block(t, uses, mine, p, o), &mut |u, r: &Found| {
        if u.file != pr.file { pr.end_file()?; pr.file = u.file }
        let none = Ends::default(); let e = r.uses.get(u.slot as usize).unwrap_or(&none);
        let text = |x: (u32, u32)| &r.text[x.0 as usize..x.1 as usize];
        if u.head {
            j.add(text(e.head), e.may.0, p, most);
            if !u.tail || u.rows > 0 { // the line is complete
                long += j.cut as u64; let whole = j.text.strip_suffix(b"\n").unwrap_or(&j.text);
                if (o.invert || j.may) && p.re.is_match(whole) != o.invert { match pr.hit(j.line, whole, j.lost)? { Flow::More => {} f => return Ok(f) } }
            }
        }
        if e.count > 0 { if pr.in_file == 0 { pr.sum.files += 1 } pr.in_file += e.count as u64; pr.sum.lines += e.count as u64 }
        for h in &r.hits[e.hits.0 as usize..e.hits.1 as usize] { match pr.hit(u.line + (h.row - e.base) as u64, text(h.text), 0)? { Flow::More => {} f => return Ok(f) } }
        if u.tail && !(u.head && u.rows == 0) { j.text.clear(); j.line = u.line + u.rows as u64; j.may = p.need.is_none(); j.cut = false; j.lost = 0; j.add(text(e.tail), e.may.1, p, most) }
        Ok(Flow::More)
    })?;
    pr.end_file()?; pr.flush(0)?; pr.out.flush()?;
    let mut s = pr.sum; s.notes = notes; if long > 0 { s.notes.push(format!("{} searched and printed only in {} first {}; with more --memory, all of it", if long == 1 { "1 very long line was".into() } else { format!("{long} very long lines were") }, if long == 1 { "its" } else { "their" }, crate::plan::show(most as u64))) }
    Ok(s)
}
