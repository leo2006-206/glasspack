//! Rows from text: what a line or record of a file holds, whether it passes the filter, and how it is printed.
use super::{expr::{Col, Expr, Names}, stats::Stats, json::{self, Found}, value::*};
use crate::{grep::Pattern, out, transform::split, util::*};
use std::{borrow::Cow, io::Write, sync::atomic::{AtomicU64, Ordering::Relaxed}};

/// How the rows of a file are found. `Csv` has the number of its schema. `Lines`: free text, taken apart by `--parse`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Form { Csv(u32), Json, Lines }

/// The columns of a delimited file. `head`: its first record, if that names them, and the `lines` it takes (0: it does not). `bom`: does it begin with a byte order mark? `map`: for each name of the query, the field.
/// `doubt`: nobody said whether it names them, and it was taken for a row, though there is text in it.
pub struct Schema { pub d: u8, pub names: Vec<String>, pub head: Option<Vec<u8>>, pub lines: u32, pub bom: bool, pub map: Vec<Option<usize>>, pub doubt: bool }

pub struct Query {
    pub names: Names, pub filter: Option<Expr>, pub select: Option<Vec<(String, Col)>>, pub json: bool, pub count: bool, /** Rows are made as for CSV, and put under each other by `table`. */ pub table: bool, /** Nobody asked for one: it is for a terminal, and only for rows that all have the same columns. */ pub window: bool, /** A format with columns was asked for. */ pub columns: bool, /** That was CSV: commas, whatever the file has, and one line with names. */ pub commas: bool,
    /// Named groups of `--parse`, and for each name of the query its group.
    pub parse: Option<(Pattern, Vec<Option<usize>>)>,
    pub limit: Option<u64>, pub skip: u64, pub plain: bool,
    /// The column to sort by (None, with `by`: the count), and whether the largest comes first.
    pub sort: Option<(Option<Col>, bool)>,
    /// `--count-by`: the columns in `select` are what is counted. The name of the column with the count.
    pub by: Option<&'static str>,
    /// `--avg` and the like: what is printed for each group of `by`, or for all rows; and by which of them to sort, and whether the largest comes first.
    pub stats: Stats, pub by_stat: Option<(usize, bool)>,
    /// Which names had a value somewhere.
    pub seen: AtomicU64,
    /// With `--parse`: lines looked at, and lines that fitted. Printed rows with more values than there are columns. Names compared with a value where the data has an object or a list.
    pub lines: AtomicU64, pub fits: AtomicU64, pub extra: AtomicU64, pub objects: AtomicU64,
    /// Names whose values were to be numbers, for a condition or to sort by, but are written such as `9,50`: see `almost`.
    pub almost: AtomicU64,
}
impl Query {
    pub fn tally(&self, o: &Rows) { if o.extra > 0 { self.extra.fetch_add(o.extra, Relaxed); } if o.lines > 0 { self.lines.fetch_add(o.lines, Relaxed); self.fits.fetch_add(o.fits, Relaxed); } }
    /// Does the filter need to know the line as a whole, or where it is?
    pub fn whole_line(&self) -> bool { self.filter.as_ref().is_some_and(|e| e.any(&mut |e| matches!(e, Expr::Leaf(c, _) if !matches!(c, Col::Data(_))))) }
    /// Rows that one piece may have to give: as many as are printed or left out, and one to know that there are more.
    pub fn most(&self) -> usize { if self.sort.is_some() || self.grouped() { return usize::MAX } self.limit.map_or(usize::MAX, |l| l.saturating_add(self.skip).saturating_add(1).min(1 << 40) as usize) }
    /// The column to put rows in order by. Values that occur equally often are sorted by the first column that is counted.
    pub fn order(&self) -> Option<Col> { match (self.sort, self.by) { (Some((Some(c), _)), _) => Some(c), (_, Some(_)) => self.select.iter().flatten().next().map(|s| s.1), _ => None } }
    /// If each row must carry its value of that column along: the column, or None for the line. The file's name and the line's number are known later anyway.
    pub fn key(&self) -> Option<Option<usize>> { match self.order() { Some(Col::Data(n)) => Some(Some(n)), Some(Col::Text) => Some(None), _ => None } }
    /// All that each row carries along: that value, and those for the statistics.
    pub fn keys(&self) -> impl Iterator<Item = Option<usize>> + '_ { self.key().into_iter().chain(self.stats.cols.iter().map(|c| Some(c.0))) }
    pub fn carried(&self) -> usize { self.key().is_some() as usize + self.stats.cols.len() }
    /// Are rows put together, and not printed one by one?
    pub fn grouped(&self) -> bool { self.by.is_some() || !self.stats.list.is_empty() }
    /// Are values looked at by the names of their columns, so that those behind the last name would be missed without a word? Whole rows show them, or are counted when they are printed.
    pub fn by_name(&self) -> bool {
        if self.select.is_none() && self.json && !self.count && !self.grouped() || self.select.iter().flatten().any(|s| matches!(s.1, Col::Text)) { return false }
        self.select.is_some() || self.grouped() || matches!(self.sort, Some((Some(Col::Data(_)), _))) || self.filter.as_ref().is_some_and(|e| e.any(&mut |e| matches!(e, Expr::Leaf(Col::Data(_), _))))
    }
    /// Columns that are put into a row when it is printed.
    pub fn places(&self) -> usize { self.select.iter().flatten().filter(|s| matches!(s.1, Col::File | Col::Line)).count() }
    pub fn negates(&self) -> bool { self.filter.as_ref().is_some_and(|e| e.any(&mut |e| matches!(e, Expr::Not(_)))) }
}

/// Printed rows. `ins`: for each row, where the file's name and the line number go (columns `_file` and `_line`).
/// `room`: when the text is longer than that, rows are kept as the line they come from, and made only when they are printed: as JSON every row repeats all
/// names, which for a wide table can be many times the size of the file. 0: never. `late`: the first such row.
#[derive(Default)]
pub struct Rows { pub text: Vec<u8>, pub rows: Vec<Row>, pub ins: Vec<u32>, pub room: usize, pub late: Option<u32>, pub lines: u64, pub fits: u64, pub extra: u64, /** The end of each value in `kt` that a row carries along (`Query::keys`), and what it is. */ pub keys: Vec<(u32, Kind)>, pub kt: Vec<u8> }
#[derive(Clone, Copy, Debug)]
pub struct Row { pub row: u32, pub text: (u32, u32) }

#[derive(PartialEq, Debug)]
pub enum Is { Row, NoMatch, Nothing, /** Not a row by itself: a record over several lines, or damaged. */ Odd }

/// Splits a delimited line: the range of each field and whether it was in quotes. False if a quote stays open. If text follows the closing quote, `"a"b`, the range
/// goes on to its end, over that quote: `field` makes `ab` of it, as Python does. Only white space there is left out.
pub fn fields(l: &[u8], d: u8, o: &mut Vec<(usize, usize, bool)>) -> bool {
    o.clear(); let mut i = 0;
    loop {
        if l.get(i) == Some(&b'"') {
            let s = i + 1; let mut e = s;
            loop { match memchr::memchr(b'"', &l[e..]) { None => { o.push((s, l.len(), true)); return false } Some(k) => { e += k; if l.get(e + 1) == Some(&b'"') { e += 2 } else { break } } } }
            let end = memchr::memchr(d, &l[e..]).map_or(l.len(), |k| e + k); let more = !l[(e + 1).min(end)..end].iter().all(|c| matches!(c, b' ' | b'\t' | b'\r'));
            o.push((s, if more { end } else { e }, true)); if end == l.len() { return true } i = end + 1
        } else { match memchr::memchr(d, &l[i..]) { Some(k) => { o.push((i, i + k, false)); i += k + 1 } None => { o.push((i, l.len(), false)); return true } } }
    }
}
pub fn field<'a>(l: &'a [u8], (a, b, quoted): (usize, usize, bool)) -> (Kind, Cow<'a, [u8]>) {
    let t = &l[a..b]; if t.is_empty() && !quoted { return (Kind::None, Cow::Borrowed(b"")) }
    if quoted && t.contains(&b'"') { let mut v = Vec::with_capacity(t.len()); let mut i = 0; while i < t.len() { if t[i] == b'"' { if t.get(i + 1) != Some(&b'"') { v.extend_from_slice(&t[i + 1..]); break } i += 1 } v.push(t[i]); i += 1 } return (Kind::Text, Cow::Owned(v)) }
    (Kind::Text, Cow::Borrowed(t))
}
pub fn trim_cr(l: &[u8]) -> &[u8] { l.strip_suffix(b"\r").unwrap_or(l) }

/// A line of a file without the byte order mark that the first one may have. Only one: another is text.
pub fn begin(line: &[u8], no: u64) -> &[u8] { if no == 1 { line.strip_prefix(BOM).unwrap_or(line) } else { line } }
fn bare(line: &[u8]) -> &[u8] { trim_cr(line.strip_prefix(BOM).unwrap_or(line)) }
/// The separator of a delimited file, if its first line alone tells it. `guess`: what packing saw in the lines, 0: nothing. It takes the first of
/// `, ; tab |` that every line has equally often, which may be a decimal comma or part of the text. `tab`: the name says that it is a tab.
pub fn separator(line: &[u8], guess: u8, tab: bool) -> Option<u8> {
    let l = bare(line); let n = |d| split::separators(l, d);
    if tab && (guess == 0 || n(b'\t') > 0) { return Some(b'\t') }
    let d = if guess == 0 { split::delimiter(l) } else { guess }; SEPARATORS.iter().all(|&x| x == d || n(x) == 0).then_some(d)
}
const SEPARATORS: [u8; 4] = [b',', b';', b'\t', b'|'];
/// Several may be: the one that most often stands in every line of `text` as in the first. A header without the guessed one is reason enough for another if nearly all lines agree.
fn choose(text: &[u8], guess: u8) -> u8 {
    let mut lines = text[..text.len().min(LOOK)].split_inclusive(|&c| c == b'\n').take(100); let first = bare(lines.next().map_or(b"", |l| l.strip_suffix(b"\n").unwrap_or(l)));
    let rest: Vec<&[u8]> = lines.filter_map(|l| l.strip_suffix(b"\n").or((text.len() < LOOK).then_some(l)).filter(|l| !trim_cr(l).is_empty())).collect();
    let d = if guess == 0 { split::delimiter(first) } else { guess }; let has = split::separators(first, d);
    let steady = |x: u8| { let n = split::separators(first, x); let same = rest.iter().filter(|l| split::separators(l, x) == n).count(); (n > 0 && !rest.is_empty() && if has > 0 { same == rest.len() } else { same * 10 >= rest.len() * 8 }).then_some(n).unwrap_or(0) };
    let mut best = (steady(d), d); for x in SEPARATORS { if steady(x) > best.0 { best = (steady(x), x) } } best.1
}
/// How much of a file is looked at to find its separator.
pub const LOOK: usize = 64 << 10;
/// The separator of a file and the end of its first record, which can take several lines if a quoted name holds a line end. `text`: from the start of the file.
pub fn first(text: &[u8], guess: u8, tab: bool) -> (u8, usize) {
    let bom = if text.starts_with(BOM) { 3 } else { 0 }; let end = memchr::memchr(b'\n', text).unwrap_or(text.len());
    let sure = separator(&text[..end], guess, tab); let look = sure.unwrap_or_else(|| choose(text, guess));
    if end < text.len() && open(&text[..end]) {
        let e = |x| csv_end(text, bom, x, true).filter(|&e| e > end); if let Some(e) = e(look) { return (look, e) }
        if split::separators(&text[..end], look) == 0 { for x in SEPARATORS { if let Some(e) = e(x) { return (x, e) } } }
    }
    (look, end)
}
/// May a quoted field go on after this line?
pub fn open(line: &[u8]) -> bool { memchr::memchr_iter(b'"', line).count() % 2 == 1 }
impl Schema {
    /// `line`: the first record of a file; `d`: the separator.
    pub fn new(line: &[u8], d: u8, header: Option<bool>, names: &Names) -> Schema {
        let bom = line.starts_with(BOM); let line = line.strip_prefix(BOM).unwrap_or(line); let mut f = vec![]; fields(trim_cr(line), d, &mut f);
        let cells: Vec<String> = f.iter().map(|&x| String::from_utf8_lossy(&field(line, x).1).trim().to_string()).collect();
        let named = header.unwrap_or_else(|| cells.iter().all(|c| !c.is_empty() && Num::parse(c.as_bytes()).is_none()) && { let mut s: Vec<&String> = cells.iter().collect(); s.sort_unstable(); s.windows(2).all(|w| w[0] != w[1]) });
        let words = cells.iter().any(|c| !c.is_empty() && Num::parse(c.as_bytes()).is_none()); let cols: Vec<String> = if named { cells } else { (1..=cells.len()).map(|i| format!("c{i}")).collect() };
        // `.x` is x, as jq writes it; but a column may be called so
        let map = names.0.iter().map(|n| cols.iter().position(|c| c == n).or_else(|| cols.iter().position(|c| c.strip_prefix('.') == Some(n)))).collect(); let doubt = !named && header.is_none() && words;
        Schema { d, bom, names: cols, lines: if named { 1 + memchr::memchr_iter(b'\n', line).count() as u32 } else { 0 }, head: named.then(|| line.to_vec()), map, doubt }
    }
}

/// A number to people, but not to `Num`: with a comma in it, or a sign for money or percent: `9,50`, `1,234.50`, `1.234,50`, `$5`, `7%`.
pub fn almost(t: &[u8]) -> bool {
    if t.len() > 40 || !t.iter().any(|&c| c == b',' || c == b'$' || c == b'%' || c > 127) { return false }
    let Ok(s) = std::str::from_utf8(t) else { return false }; let money = |c: char| matches!(c, '$' | '€' | '£' | '¥' | '%' | ' '); let s = s.trim_start_matches(['-', '+', ' ']); let n = s.trim_matches(money).trim_start_matches(['-', '+']);
    if !n.starts_with(|c: char| c.is_ascii_digit()) || !n.ends_with(|c: char| c.is_ascii_digit()) || !n.bytes().all(|c| c.is_ascii_digit() || matches!(c, b',' | b'.')) { return false }
    let mut v = n.split(','); let first = v.next().unwrap(); let rest: Vec<&str> = v.collect(); let three = |s: &str| s.split('.').next().unwrap().len() == 3;
    match &rest[..] { [] => n.len() < s.len() && Num::parse(n.as_bytes()).is_some(), [x] => !x.contains('.') || three(x) && !first.contains('.'), _ => first.len() <= 3 && !first.contains('.') && rest.iter().all(|x| three(x)) && rest[..rest.len() - 1].iter().all(|x| !x.contains('.')) }
}

/// Does CSV need quotes for this?
pub fn special(t: &[u8]) -> bool { t.iter().any(|c| matches!(c, b',' | b'"' | b'\n' | b'\r')) }
/// Prints one value. `guess`: text that looks like a number, true or false is written to JSON as such (files that know only text).
pub fn cell(o: &mut Vec<u8>, json: bool, guess: bool, (k, t): Val) {
    if json { match k { Kind::None => o.extend_from_slice(b"null"), Kind::Text if !(guess && (json::number(t) || t == b"true" || t == b"false")) => out::string(o, t), Kind::Json => o.extend_from_slice(&json::clean(t)), Kind::Bare if !json::known(t) => out::string(o, t), _ => o.extend_from_slice(t) } return }
    match k {
        Kind::None => {}
        _ if (t.is_empty() && k == Kind::Text) || special(t) => { o.push(b'"'); for &c in t { if c == b'"' { o.push(b'"') } o.push(c) } o.push(b'"') }
        _ => o.extend_from_slice(t),
    }
}

/// A line of a delimited file with commas. One that has them already stays as it is.
pub fn commas(line: &[u8], d: u8, f: &mut Vec<(usize, usize, bool)>, o: &mut Vec<u8>) {
    if d == b',' { return o.extend_from_slice(line) }
    let l = trim_cr(line); fields(l, d, f); for (i, &x) in f.iter().enumerate() { if i > 0 { o.push(b',') } let (k, t) = field(l, x); cell(o, false, false, (k, &t)) }
}

/// Starts and ends of printed rows, shared by both ways of making them.
impl Rows {
    /// Keeps only the first `n` rows.
    pub fn undo(&mut self, n: usize) { let (k, c) = if self.rows.is_empty() { (0, 0) } else { (self.ins.len() / self.rows.len(), self.keys.len() / self.rows.len()) }; self.ins.truncate(n * k); if let Some(r) = self.rows.get(n) { self.text.truncate(r.text.0 as usize) } self.rows.truncate(n); self.late = self.late.filter(|&l| (l as usize) < n); self.keys.truncate(n * c); self.kt.truncate(self.keys.last().map_or(0, |k| k.0 as usize)) }
    /// Makes the JSON from `at` on such that every program can read it.
    pub fn clean(&mut self, at: usize) { let c = match json::clean(&self.text[at..]) { Cow::Borrowed(_) => return, Cow::Owned(c) => c }; self.text.truncate(at); self.text.extend_from_slice(&c) }
    pub fn clear(&mut self) { self.text.clear(); self.rows.clear(); self.ins.clear(); self.keys.clear(); self.kt.clear(); self.extra = 0; self.late = None }
    /// Is the next row to be kept as its line? `places`: how many columns are put in later.
    pub fn put_off(&mut self, q: &Query, places: usize) -> bool {
        if self.late.is_none() && self.room > 0 && self.text.len() > self.room && (q.json || q.select.is_some()) { self.late = Some(self.rows.len() as u32) }
        if self.late.is_some() { self.ins.extend(std::iter::repeat_n(0, places)) } self.late.is_some()
    }
    pub fn is_late(&self, i: usize) -> bool { self.late.is_some_and(|l| i >= l as usize) }
    pub fn key(&self, i: usize) -> Val<'_> { let (b, k) = self.keys[i]; (k, &self.kt[if i > 0 { self.keys[i - 1].0 as usize } else { 0 }..b as usize]) }
    pub fn put_key(&mut self, (k, t): Val) { self.kt.extend_from_slice(t); self.keys.push((self.kt.len() as u32, k)) }
    pub fn end(&mut self, row: u32, from: usize) { self.rows.push(Row { row, text: (from as u32, self.text.len() as u32) }) }
    /// Prints the chosen columns; `get` appends a data column's value (or the whole line for `None`).
    pub fn select(&mut self, q: &Query, sel: &[(String, Col)], get: &mut dyn FnMut(Option<usize>, &mut Vec<u8>) -> Result<()>) -> Result<()> {
        let start = self.text.len(); if q.json { self.text.push(b'{') }
        for (i, (name, c)) in sel.iter().enumerate() {
            if i > 0 { self.text.push(b',') } if q.json { out::string(&mut self.text, name.as_bytes()); self.text.push(b':') }
            let from = self.text.len();
            match c { Col::File | Col::Line => self.ins.push(self.text.len() as u32), Col::Text => get(None, &mut self.text)?, Col::Data(n) => get(Some(*n), &mut self.text)? }
            if q.by.is_some() && self.text[from..] == *b"\"\"" { self.text.truncate(from); if q.json { self.text.extend_from_slice(b"null") } } // empty text and no value are one, as in = ''
        }
        if !q.json && q.by.is_none() && sel.len() == 1 && self.text.len() == start && matches!(sel[0].1, Col::Data(_) | Col::Text) { self.text.extend_from_slice(b"\"\"") } // an empty line would be no row to other programs
        if q.json { self.text.push(b'}') } Ok(())
    }
}

/// Looks at one line or record at a time.
#[derive(Default)]
pub struct Reader { found: Vec<Found>, fields: Vec<(usize, usize, bool)> }
impl Reader {
    /// `line`: without its line end, and without a byte order mark: see `begin`. `at`: the file's name and the line's number. `row`: what to call it in `o`.
    pub fn row(&mut self, q: &Query, form: Form, schemas: &[Schema], line: &[u8], at: (&[u8], u64), row: u32, o: &mut Rows) -> Result<Is> { self.make(q, form, schemas, line, at, row, true, o) }
    /// `ask`: does the filter still have to say yes?
    pub fn make(&mut self, q: &Query, form: Form, schemas: &[Schema], line: &[u8], (path, no): (&[u8], u64), row: u32, ask: bool, o: &mut Rows) -> Result<Is> {
        let n = q.names.0.len(); let mut vals: Vec<(Kind, Cow<[u8]>)> = Vec::with_capacity(n);
        const NOTHING: (Kind, Cow<[u8]>) = (Kind::None, Cow::Borrowed(b""));
        let mut caps = None;
        match form {
            Form::Csv(s) => {
                let l = trim_cr(line); if l.is_empty() { return Ok(Is::Nothing) }
                if !fields(l, schemas[s as usize].d, &mut self.fields) { return Ok(Is::Odd) }
                let n = schemas[s as usize].names.len(); if self.fields.len() > n && q.by_name() && self.fields[n..].iter().any(|x| x.0 < x.1) { o.extra += 1 }
                vals.extend(schemas[s as usize].map.iter().map(|m| m.and_then(|i| self.fields.get(i)).map_or(NOTHING, |&f| field(l, f))));
            }
            Form::Json => {
                let i = json::space(line, 0); if i == line.len() { return Ok(Is::Nothing) }
                if line[i] == b'[' && matches!(line.get(json::space(line, i + 1)), None | Some(b'{')) { return Ok(Is::Odd) } // a list of rows
                self.found.resize(n, json::MISSING);
                match json::find(line, i, false, &q.names.0, &mut self.found) { Ok(e) if json::space(line, e) == line.len() => {} _ => return Ok(Is::Odd) }
                vals.extend(self.found.iter().map(|f| { let t = &line[f.a..f.b]; (f.kind, if f.kind == Kind::Text && t.contains(&b'\\') { Cow::Owned(json::unescape(t)) } else { Cow::Borrowed(t) }) }));
                let seen = self.found.iter().enumerate().fold(0u64, |a, (i, f)| a | ((f.kind != Kind::None) as u64) << i); if seen & !q.seen.load(Relaxed) != 0 { q.seen.fetch_or(seen, Relaxed); }
            }
            Form::Lines => {
                let (p, groups) = q.parse.as_ref().unwrap(); o.lines += 1; let l = trim_cr(line); // the end of a line in Windows files is no part of its last word; but an expression may name it
                let Some(c) = p.captures(l).or_else(|| if l.len() < line.len() { p.captures(line) } else { None }) else { return Ok(Is::Nothing) }; o.fits += 1;
                vals.extend(groups.iter().map(|g| match g.and_then(|g| c.get(g)) { Some(m) if !m.is_empty() => (Kind::Text, Cow::Borrowed(m.as_bytes())), _ => NOTHING })); caps = Some(c);
            }
        }
        if let Some(e) = q.filter.as_ref().filter(|_| ask) {
            let mut b = [0u8; 20]; let k = { let mut c = &mut b[..]; let _ = write!(c, "{no}"); 20 - c.len() };
            let y = e.eval(&mut |c, t| { if let (Col::Data(i), Test::Num(..)) = (c, t) { if vals[i].0 == Kind::Text && almost(&vals[i].1) { q.almost.fetch_or(1 << i, Relaxed); } } t.on(match c { Col::Data(i) => { if vals[i].0 == Kind::Json && !matches!(t, Test::Null(_) | Test::Match(..)) { q.objects.fetch_or(1 << i, Relaxed); } (vals[i].0, &vals[i].1) } Col::File => (Kind::Text, path), Col::Line => (Kind::Bare, &b[..k]), Col::Text => (Kind::Text, line) }) });
            if y != YES { return Ok(Is::NoMatch) }
        }
        let from = o.text.len();
        if !q.count {
            let guess = form != Form::Json; let whole = q.select.is_none() && q.json;
            if let (true, Form::Csv(s)) = (whole, form) { let n = schemas[s as usize].names.len(); if self.fields.get(n..).is_some_and(|x| x.iter().any(|x| x.0 < x.1)) { o.extra += 1 } }
            if o.put_off(q, q.places()) { o.text.extend_from_slice(line) } else { match (&q.select, form) {
                (Some(sel), _) => o.select(q, sel, &mut |c, t| { match c { Some(i) => cell(t, q.json, guess, (vals[i].0, &vals[i].1)), None => cell(t, q.json, false, (Kind::Text, line)) } Ok(()) })?,
                (None, Form::Csv(s)) if q.json => { object(&mut o.text, &schemas[s as usize].names, |i, t| { let v = self.fields.get(i).map_or(NOTHING, |&f| field(line, f)); cell(t, true, true, (v.0, &v.1)); Ok(()) })? }
                (None, Form::Lines) if q.json => { let (p, _) = q.parse.as_ref().unwrap(); let c = caps.unwrap(); let mut j = out::Obj::new(&mut o.text);
                    for (i, n) in p.names() { let m = c.get(i).map_or(&b""[..], |m| m.as_bytes()); cell(j.key(n.as_bytes()), true, true, (if m.is_empty() { Kind::None } else { Kind::Text }, m)) } j.end() }
                _ if q.json => { let at = o.text.len(); o.text.extend_from_slice(trim_cr(line)); o.clean(at) } // a record over several lines: one line
                (None, Form::Csv(s)) if q.commas => commas(line, schemas[s as usize].d, &mut self.fields, &mut o.text),
                _ => o.text.extend_from_slice(line),
            } }
        }
        if let Some(c) = q.key() { match c { Some(i) => o.put_key((vals[i].0, &vals[i].1)), None => o.put_key((Kind::Text, line)) } }
        for c in &q.stats.cols { o.put_key((vals[c.0].0, &vals[c.0].1)) }
        o.end(row, from); Ok(Is::Row)
    }
}
/// A JSON object of all columns.
pub fn object(o: &mut Vec<u8>, names: &[String], mut get: impl FnMut(usize, &mut Vec<u8>) -> Result<()>) -> Result<()> {
    o.push(b'{'); for (i, n) in names.iter().enumerate() { if i > 0 { o.push(b',') } out::string(o, n.as_bytes()); o.push(b':'); get(i, o)? } o.push(b'}'); Ok(())
}

/// Takes the text of a file bit by bit and cuts it into records that may span lines: quoted line ends in CSV, laid-out JSON, JSON lists.
/// Text that is no record is left out line by line, and counted.
pub struct Records<'q> { form: Form, d: u8, buf: Vec<u8>, line: u64, list: bool, started: bool, wait: usize, most: usize, pub bad: u64, pub first_bad: u64, pub stopped: bool, each: Box<dyn FnMut(&[u8], u64) -> Result<bool> + 'q>, pub error: Option<Error> }
impl<'q> Records<'q> {
    /// `line`: number of the first line it will get. `most`: longest record in bytes. `each` gets a record and its line number, and returns whether to go on.
    pub fn new(form: Form, d: u8, line: u64, most: usize, each: Box<dyn FnMut(&[u8], u64) -> Result<bool> + 'q>) -> Self { Records { form, d, buf: vec![], line, list: false, started: false, wait: 0, most, bad: 0, first_bad: 0, stopped: false, each, error: None } }
    pub fn all(&mut self, text: &[u8]) -> Result<()> { let used = self.cut(text, true)?; debug_assert!(used == text.len() || self.stopped); Ok(()) }
    pub fn finish(&mut self) -> Result<()> { if let Some(e) = self.error.take() { return Err(e) } if self.stopped { return Ok(()) } let b = std::mem::take(&mut self.buf); self.cut(&b, true)?; Ok(()) }
    fn cut(&mut self, b: &[u8], end: bool) -> Result<usize> {
        let mut i = 0;
        if self.line == 1 && !self.started { if b.starts_with(BOM) { i = 3 } else if !end && BOM.starts_with(b) { return Ok(0) } }
        while !self.stopped {
            if let Form::Csv(_) = self.form {
                if i == b.len() { break }
                let Some(e) = csv_end(b, i, self.d, end) else { break };
                let r = &b[i..e]; let go = (self.each)(r, self.line)?; self.stopped = !go;
                let next = (e + 1).min(b.len()); self.line += memchr::memchr_iter(b'\n', &b[i..next]).count() as u64; i = next; continue;
            }
            // JSON
            let mut j = i; while matches!(b.get(j), Some(b' ' | b'\t' | b'\r' | b'\n')) || (self.list && b.get(j) == Some(&b',')) { self.line += (b[j] == b'\n') as u64; j += 1 }
            i = j; let Some(&c) = b.get(i) else { break };
            if self.list && c == b']' { self.list = false; i += 1; continue }
            if !self.list && c == b'[' {
                let k = json::space(b, i + 1); if k == b.len() && !end { break }
                if !self.started || b.get(k) == Some(&b'{') { self.started = true; self.list = true; i += 1; continue }
            }
            self.started = true;
            match json::find(b, i, false, &[], &mut []) {
                Ok(e) if end || e < b.len() || matches!(b[e - 1], b'}' | b']' | b'"') => { let go = (self.each)(&b[i..e], self.line)?; self.stopped = !go; self.line += memchr::memchr_iter(b'\n', &b[i..e]).count() as u64; i = e }
                Ok(_) | Err(json::Bad::Ends) if !end => break,
                _ => {
                    self.bad += 1; if self.first_bad == 0 { self.first_bad = self.line }
                    match memchr::memchr(b'\n', &b[i..]) { Some(k) => { i += k + 1; self.line += 1 } None if end => i = b.len(), None => break }
                }
            }
        }
        Ok(i)
    }
}
impl Write for Records<'_> {
    fn write(&mut self, x: &[u8]) -> std::io::Result<usize> {
        let stop = || std::io::Error::other("stopped");
        if self.stopped { return Err(stop()) }
        self.buf.extend_from_slice(x); if self.buf.len() < self.wait { return Ok(x.len()) }
        let b = std::mem::take(&mut self.buf);
        match self.cut(&b, false) {
            Ok(n) => { self.buf = b; self.buf.drain(..n); self.wait = self.buf.len() * 2 } // look again only when there is much more
            Err(e) => { self.error = Some(e); return Err(stop()) }
        }
        if self.buf.len() > self.most { self.error = Some(Error::new("memory", format!("the record at line {} is longer than {}", self.line, crate::plan::show(self.most as u64))).fix("give a larger --memory")); return Err(stop()) }
        if self.stopped { Err(stop()) } else { Ok(x.len()) }
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
/// Where the record that starts at `from` ends: at a line end, or, if nothing comes after `b`, at its `end`. None: more text is needed.
/// A quote that opens a field but is never closed, or only in another line and in the middle of some field, was just a character: then the
/// record is its first line, so that it does not take the rows after it along.
fn csv_end(b: &[u8], from: usize, d: u8, end: bool) -> Option<usize> {
    let first = || memchr::memchr(b'\n', &b[from..]).map_or(b.len(), |k| from + k);
    let (mut i, mut fresh) = (from, true); // `fresh`: at the start of a field
    loop {
        let Some(&c) = b.get(i) else { return end.then_some(b.len()) };
        if c == b'\n' { return Some(i) }
        if fresh && c == b'"' {
            let open = i; i += 1;
            loop {
                let Some(k) = b.get(i..).and_then(|r| memchr::memchr(b'"', r)) else { return end.then(first) }; i += k;
                match b.get(i + 1) {
                    Some(b'"') => i += 2, None => return end.then_some(b.len()),
                    Some(&x) => { i += 1; if x != d && !matches!(x, b'\r' | b'\n') && memchr::memchr(b'\n', &b[open..i]).is_some() { return Some(first()) } break }
                }
            }
            fresh = false; continue;
        }
        fresh = c == d; i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cut(form: Form, text: &str, step: usize) -> (Vec<(String, u64)>, u64) {
        let v = std::cell::RefCell::new(vec![]); let bad;
        { let mut r = Records::new(form, b',', 1, 1 << 20, Box::new(|t, n| { v.borrow_mut().push((String::from_utf8(t.to_vec()).unwrap(), n)); Ok(true) }));
          for c in text.as_bytes().chunks(step) { r.write_all(c).unwrap() } r.finish().unwrap(); bad = r.bad; }
        (v.into_inner(), bad)
    }
    #[test] fn records() {
        for step in [1, 2, 7, 1000] {
            let s = |v: &[(&str, u64)]| v.iter().map(|x| (x.0.to_string(), x.1)).collect::<Vec<_>>();
            assert_eq!(cut(Form::Csv(0), "a,\"b\nc\",d\n1,2\"\n\n\"x\"\"\n\"", step), (s(&[("a,\"b\nc\",d", 1), ("1,2\"", 3), ("", 4), ("\"x\"\"\n\"", 5)]), 0), "{step}");
            assert_eq!(cut(Form::Csv(0), "1,\"x\n2,y\n\"a\nb\",3\n4,\"z\n5,6", step), (s(&[("1,\"x", 1), ("2,y", 2), ("\"a\nb\",3", 3), ("4,\"z", 5), ("5,6", 6)]), 0), "{step}");
            assert_eq!(cut(Form::Json, "[\n {\"a\": 1},\n {\"a\":\n 2}\n]\n", step), (s(&[("{\"a\": 1}", 2), ("{\"a\":\n 2}", 3)]), 0));
            assert_eq!(cut(Form::Json, "{\n\"a\": [1]\n}\n{\"b\":2} 17\nfoo\n{\"c\":\n", step), (s(&[("{\n\"a\": [1]\n}", 1), ("{\"b\":2}", 4), ("17", 4)]), 2));
            assert_eq!(cut(Form::Json, "[1,2]", step).0, s(&[("1", 1), ("2", 1)]));
        }
    }
    #[test] fn nearly_numbers() {
        for t in ["9,50", "1,234.50", "1,234,567", "1.234,50", "-9,5", "$5", "-$5.10", "$-5", "€ 9,50", "9,50 €", "7%", "12,5 %"] { assert!(almost(t.as_bytes()), "{t}") }
        for t in ["", "5", "9.50", "-1e3", ",", "$", "5,", ",5", "1,2,3", "1,2.3.4", "Smith, John", "a,b", "$x", "2026-12-01", "1,23.4", "é"] { assert!(!almost(t.as_bytes()), "{t}") }
    }
    #[test] fn splits() {
        let f = |l: &str| { let mut o = vec![]; let ok = fields(l.as_bytes(), b',', &mut o); (ok, o.iter().map(|&x| { let (k, t) = field(l.as_bytes(), x); if k == Kind::None { "-".into() } else { String::from_utf8(t.into_owned()).unwrap() } }).collect::<Vec<String>>()) };
        assert_eq!(f("a,,\"b,\"\"c\"\"\",\"\",5\""), (true, vec!["a".into(), "-".into(), "b,\"c\"".into(), "".into(), "5\"".into()])); assert_eq!(f("a,\"b").0, false); assert_eq!(f("").1, ["-"]);
        assert_eq!(f("\"a\"b,1"), (true, vec!["ab".into(), "1".into()])); assert_eq!(f("\"a \"\"b\"\"\" c \"d\"\"e,\"x\"  ,\"\"y"), (true, vec!["a \"b\" c \"d\"\"e".into(), "x".into(), "y".into()]));
    }
}
