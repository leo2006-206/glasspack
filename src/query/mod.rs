//! `glass query`: filter and select on CSV, JSON and (with `--parse`) free text.
//!
//! In a transformed block the filter runs on the columns it names, and only matching rows are put together. That needs every line to be a
//! row by itself with a known shape; lines with quotes or an unusual shape are rebuilt and read as text. Where a record goes on over
//! several lines the rest of the file is read as a stream. All ways must give the same rows (`tests/search.rs`).
pub mod expr;
pub mod json;
pub mod order;
pub mod rows;
pub mod stats;
pub mod table;
pub mod value;

use crate::{screen, format::{Entry, Kind as Entries}, out, plan::{Held, Limits}, read::Archive, transform::{column::{self, Reader as Codec}, letters, Class}, util::*, view::{Columns, View}, walk::{self, Flow, Tool, Use}};
use expr::{Col, Expr};
use order::{Counted, Key, Sorted};
use rows::*;
use std::{collections::HashMap, io::Write, sync::atomic::Ordering::Relaxed};
use value::*;

/// What a file is, by its name first and then by what packing saw in it.
pub fn form(path: &[u8], class: Class) -> Option<Class> {
    let ext = path.rsplit(|&c| c == b'.' || c == b'/').next().unwrap_or(b"").to_ascii_lowercase();
    match (&ext[..], class) {
        (_, Class::Binary) => None,
        (b"csv", Class::Delimited(_)) | (b"tsv", Class::Delimited(_)) => Some(class),
        (b"csv", _) => Some(Class::Delimited(0)), // its first line tells the separator
        (b"tsv", _) => Some(Class::Delimited(b'\t')),
        (b"json" | b"jsonl" | b"ndjson", _) => Some(Class::Json),
        (_, Class::Text) => None, _ => Some(class),
    }
}

/// Between these a part of a template is all that stands there; everywhere else it is one word.
const PAIRS: [(char, char); 6] = [('"', '"'), ('\'', '\''), ('[', ']'), ('(', ')'), ('<', '>'), ('{', '}')];
/// `took {ms} ms on {host}`: a line's text with names for the parts that vary: one word each, or all between two quotes or brackets, as in `[{time}] "{request}"`.
/// Such a part ends at the first closing sign, but not at a quote after a backslash if the line fits without. Or a regular expression with named groups.
pub fn template(s: &str) -> Result<String> {
    if s.contains("(?P<") || s.contains("(?<") { return Ok(s.to_string()) }
    let v = parts(s)?; Ok(expression(&v.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>()))
}
/// A shape of lines as `--parse` takes it: `text` are the pieces between what varies, and those are called v1, v2, ... A template, but if the text itself has something
/// in it that would be a name there, the regular expression that a template of it would be.
pub fn shape(text: &[&str]) -> String {
    let n = text.len() - 1; let names: Vec<String> = (1..=n).map(|i| format!("v{i}")).collect(); let mut t = String::new(); for (i, x) in text.iter().enumerate() { t += x; if i < n { t += &format!("{{{}}}", names[i]) } }
    let same = !t.contains("(?P<") && !t.contains("(?<") && parts(&t).is_ok_and(|v| v.len() == text.len() && v.iter().zip(text).enumerate().all(|(i, (a, b))| a.0 == *b && a.1 == names.get(i).map(|n| &n[..])));
    if same { return t } let v: Vec<_> = text.iter().enumerate().map(|(i, x)| (*x, names.get(i).map(|n| &n[..]))).collect(); let e = expression(&v); if n > 0 { e } else { format!("(?P<v1>{e})") }
}
/// The pieces of a template: text, and the name of the part after it; the last has none.
fn parts(s: &str) -> Result<Vec<(&str, Option<&str>)>> {
    let (mut o, mut r, mut at) = (vec![], s, 0); // `at`: where the text began
    let mut names: Vec<&str> = vec![]; let bad = |m: String| Err(Error::new("parse", m).fix("write it like 'took {ms} ms on {host}'; {} for a part without a name"));
    while let Some(a) = r.find('{') {
        let Some(b) = r[a..].find('}') else { break }; let name = &r[a + 1..a + b]; let here = s.len() - r.len() + a;
        if !name.is_empty() && !name.chars().all(|c| c.is_alphanumeric() || c == '_') { r = &r[a + 1..]; continue }
        if name.starts_with(|c: char| c.is_numeric()) { return bad(format!("a name in --parse cannot begin with a digit: {{{name}}}")) }
        if !matches!(name, "" | "_") { if names.contains(&name) { return bad(format!("--parse has the name {{{name}}} twice")) } names.push(name) }
        o.push((&s[at..here], Some(name))); r = &r[a + b + 1..]; at = s.len() - r.len();
    }
    o.push((&s[at..], None)); Ok(o)
}
/// What these pieces stand for. What is before and after a part decides what may be in it.
fn expression(v: &[(&str, Option<&str>)]) -> String {
    let mut o = String::new();
    for (i, (text, name)) in v.iter().enumerate() {
        o.push_str(&regex::escape(text)); let Some(name) = name else { break }; let r = v[i + 1].0; let last = r.is_empty() && v[i + 1].1.is_none();
        let before = text.chars().next_back().or((i > 0).then_some('}')); let after = r.chars().next().or(v[i + 1].1.map(|_| '{')); // next to another part: its brackets
        let more = match PAIRS.iter().find(|p| (Some(p.0), Some(p.1)) == (before, after)) {
            Some(('"' | '\'', q)) => format!(r"(?-u:\\[^\n]|[^{q}\n])*"), Some((_, q)) => format!(r"(?-u:[^\x{:02x}\n])*", *q as u32), None if last => r"\S+".into(), None => r"\S+?".into(),
        };
        if name.is_empty() || *name == "_" { o.push_str(&format!("(?:{more})")) } else { o.push_str(&format!("(?P<{name}>{more})")) }
    }
    o
}

/// Is it a tab-separated file by its name?
pub fn tabs(path: &[u8]) -> bool { path.len() > 4 && path[path.len() - 4..].eq_ignore_ascii_case(b".tsv") }
/// The first record of each delimited file, for the names of its columns. The third: a file whose first record was too long. The fourth: the memory this takes.
fn schemas(a: &Archive, files: &[(u32, u8)], header: Option<bool>, names: &expr::Names, l: &Limits) -> Result<(Vec<Schema>, HashMap<u32, u32>, Option<u32>, usize)> {
    let (mut list, mut of, mut known): (Vec<Schema>, _, HashMap<(u8, Vec<u8>), u32>) = (vec![], HashMap::new(), HashMap::new());
    let ids: Vec<u32> = files.iter().map(|f| f.0).collect(); let mut uses = walk::uses(&a.index, &ids); uses.retain(|u| u.first);
    let guess: HashMap<u32, u8> = files.iter().copied().collect(); let tab = |f: u32| tabs(a.index.path(&a.index.entries[f as usize]));
    let most = (l.memory / 64).clamp(1 << 20, 16 << 20); let mut long = None; let (mut held, mut done) = (files.len() * 64, 0usize);
    // None: the first record does not end in the first piece
    walk::walk(a, uses, l, (0, 1 << 20, 0), &|t: &mut Tool, uses, mine| {
        let mut o: Vec<Option<(u8, Vec<u8>)>> = vec![None; mine.len()]; let mut left = vec![];
        if let Some(parts) = t.w.open(&t.packed)? {
            { let v = View::new(&parts)?; let mut cols = Columns::default();
              for (s, &i) in mine.iter().enumerate() { let u = &uses[i as usize]; if u.row as usize + u.rows as usize > v.h.lines && !u.raw { return Err(corrupt("piece outside its block")) } if u.raw || u.row as usize >= v.h.lines { left.push(s) } else {
                  let mut l = vec![]; v.line(u.row as usize, &mut cols, &mut l)?; match rows::separator(&l, guess[&u.file], tab(u.file)) { Some(d) if !rows::open(&l) => o[s] = Some((d, l)), _ => {
                      // some more lines will tell
                      let quote = rows::open(&l); let one = l.len(); l.push(b'\n'); for r in 1..u.rows.min(100) { if l.len() > rows::LOOK { break } v.line((u.row + r) as usize, &mut cols, &mut l)?; l.push(b'\n') }
                      let (d, end) = rows::first(&l, guess[&u.file], tab(u.file)); if u.rows < 2 || quote && end == one { left.push(s) } else { l.truncate(end); o[s] = Some((d, l)) }
                  } } } } }
            parts.done();
        } else { left.extend(0..mine.len()) }
        if !left.is_empty() { t.unpack(uses[mine[0] as usize].block)? }
        for s in left {
            let u = &uses[mine[s] as usize]; let x = t.raw.get(u.off as usize..(u.off + u.len) as usize).ok_or_else(|| corrupt("piece outside its block"))?;
            let (d, end) = rows::first(x, guess[&u.file], tab(u.file)); if end < x.len() || u.last { o[s] = Some((d, x[..end].to_vec())) }
        }
        let n = o.iter().flatten().map(|x| x.1.len() + 32).sum(); Ok((o, n))
    }, &mut |u, r| {
        let (d, mut line) = match &r[u.slot as usize] { Some(x) => x.clone(), None => {
            let mut v = Start(vec![], most); if let Err(e) = a.cat(&a.index.entries[u.file as usize], None, l, &mut v) { if v.0.len() < most { return Err(e) } }
            let (d, end) = rows::first(&v.0, guess[&u.file], tab(u.file)); if end == most { long.get_or_insert(u.file); } v.0.truncate(end); (d, v.0)
        } };
        if line.len() > most { long.get_or_insert(u.file); line.truncate(most) }
        done += 1;
        let k = *known.entry((d, line)).or_insert_with_key(|k| {
            // a name with what it takes while the list is made, and the line itself: here, in the schema, and as names
            held += k.1.len() * 2 + (memchr::memchr_iter(d, &k.1).count() + 1) * 56 + 200; if held <= l.memory / 2 { list.push(Schema::new(&k.1, d, header, names)) } list.len().max(1) as u32 - 1
        });
        if held > l.memory / 2 {
            // a line of which only the start was read: how much the whole one needs
            if long == Some(u.file) { let mut f = First { d: b',', ..First::default() }; if let Some(k) = known.keys().find(|k| k.1.len() == most) { f.d = k.0; held -= k.1.len() * 2 + (memchr::memchr_iter(k.0, &k.1).count() + 1) * 56 } let _ = a.cat(&a.index.entries[u.file as usize], None, l, &mut f); held += f.len * 2 + (f.n + 1) * 56 }
            return Err(crate::plan::too_small((held as u64).saturating_mul(2 * files.len() as u64) / done as u64, "for the names of the columns")) }
        of.insert(u.file, k); Ok(Flow::More)
    })?;
    // a file of which the index says that its first piece is empty; glasspack does not write that
    for &(f, d) in files { if !of.contains_key(&f) { list.push(Schema::new(b"", if d == 0 { b',' } else { d }, None, names)); of.insert(f, list.len() as u32 - 1); } }
    Ok((list, of, long, held))
}
/// Counts the bytes and the delimiters of the first record.
#[derive(Default)]
struct First { d: u8, n: usize, len: usize, quoted: bool }
impl Write for First {
    fn write(&mut self, x: &[u8]) -> std::io::Result<usize> { for &c in x { match c { b'"' => self.quoted ^= true, b'\n' if !self.quoted => return Err(std::io::Error::other("enough")), c if c == self.d && !self.quoted => self.n += 1, _ => {} } self.len += 1 } Ok(x.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
/// Keeps so much of the start of a file.
pub struct Start(pub Vec<u8>, pub usize);
impl Write for Start {
    fn write(&mut self, x: &[u8]) -> std::io::Result<usize> { let n = x.len().min(self.1 - self.0.len()); self.0.extend_from_slice(&x[..n]); if n < x.len() { Err(std::io::Error::other("enough")) } else { Ok(n) } }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// A yes, no or unknown for each row of a skeleton, or the same for all.
enum Tri { All(u8), Rows(Vec<u8>) }
impl Tri { fn at(&self, i: usize) -> u8 { match self { Tri::All(x) => *x, Tri::Rows(v) => v[i] } } }
/// Where a column's values are in lines of one skeleton. `json`: Some(is text) in JSON files.
#[derive(Clone, Copy)]
enum Src { Missing, Slot(usize, Option<bool>) }
enum Plan { Text, Columns(Vec<Src>, Tri) }

fn raw_value<'t>(json: Option<bool>, t: &'t [u8], tmp: &'t mut Vec<u8>) -> Val<'t> {
    match json {
        None => (if t.is_empty() { Kind::None } else { Kind::Text }, t),
        Some(true) => { if t.contains(&b'\\') { *tmp = json::unescape(t); (Kind::Text, &tmp[..]) } else { (Kind::Text, t) } }
        Some(false) => (if t == b"null" { Kind::None } else { Kind::Bare }, t),
    }
}

/// How many values of a column in a block are looked at for `almost`.
const SOME: usize = 16;
/// One condition on a whole column. `sure`: "unknown" may be given as "no", since nothing turns it around. `odd`: set if the first values are almost numbers, where numbers are asked for.
fn condition<'p>(v: &View<'p>, cols: &mut Columns<'p>, k: usize, slot: usize, json: Option<bool>, t: &Test, sure: bool, odd: &mut bool) -> Result<Tri> {
    let h = *v.head(v.col(k, slot)); let numeric = column::numeric(h.codec);
    if let (true, Test::Num(c, Num::Dec(m, s), _)) = (numeric, t) {
        if let Some(x) = h.sum { // the range may already decide
            let at = |y: i64| Num::Dec(y as i128, x.decimals as u32).cmp(Num::Dec(*m, *s));
            if let (Some(a), Some(b)) = (at(x.min), at(x.max)) { let r = matches!(c, Cmp::Lt | Cmp::Le | Cmp::Gt | Cmp::Ge) || (a == b && a.is_ne()); if r && c.holds(a) == c.holds(b) { return Ok(Tri::All(c.holds(a) as u8)) } }
        }
        let x = cols.get(v, k, slot)?; let d = match x.r { Codec::Int { decimals, .. } => decimals as u32, Codec::Varying { most, .. } => most as u32, _ => 0 };
        if *s <= d { if let Some(y) = 10i128.checked_pow(d - s).and_then(|p| m.checked_mul(p)).and_then(|y| i64::try_from(y).ok()) {
            let n = x.nums.iter().map(|&x| x as i64);
            return Ok(Tri::Rows(match c { Cmp::Eq => n.map(|x| (x == y) as u8).collect(), Cmp::Ne => n.map(|x| (x != y) as u8).collect(), Cmp::Lt => n.map(|x| (x < y) as u8).collect(),
                Cmp::Le => n.map(|x| (x <= y) as u8).collect(), Cmp::Gt => n.map(|x| (x > y) as u8).collect(), Cmp::Ge => n.map(|x| (x >= y) as u8).collect() }));
        } }
    }
    if let (true, Test::Null(want)) = (numeric, t) { return Ok(Tri::All(!*want as u8)) }
    if let (Some(x), Test::Text(Cmp::Eq, y)) = (h.sum, t) {
        if v.letters.is_none() && (sure || json == Some(true)) && x.chars & column::BACKSLASH == 0 && (y.len() > x.longest as usize || column::chars(y) & !x.chars != 0) { return Ok(Tri::All(NO)) }
    }
    let rows = v.rows(k); let x = cols.get(v, k, slot)?; let mut tmp = vec![];
    if let (Test::Num(..), false) = (t, numeric) { let mut b = vec![]; for i in 0..rows.min(SOME) { b.clear(); x.text(i, &mut b)?; *odd |= rows::almost(&v.show(&b)) } }
    Ok(match &x.r {
        Codec::Const(c) => Tri::All(t.on(raw_value(json, &v.show(c), &mut tmp))),
        Codec::Dict { keys, .. } => { let r: Vec<u8> = keys.iter().map(|c| t.on(raw_value(json, &v.show(c), &mut tmp))).collect(); if r.windows(2).all(|w| w[0] == w[1]) { Tri::All(r.first().copied().unwrap_or(NO)) } else { Tri::Rows(x.nums.iter().map(|&i| r[i as usize]).collect()) } }
        _ => { let (mut o, mut b) = (Vec::with_capacity(rows), vec![]); for i in 0..rows { b.clear(); x.text(i, &mut b)?; o.push(t.on(raw_value(json, &v.show(&b), &mut tmp))) } Tri::Rows(o) }
    })
}
fn filter<'p>(q: &Query, e: &Expr, v: &View<'p>, cols: &mut Columns<'p>, k: usize, src: &[Src], sure: bool) -> Result<Tri> {
    let join = |v: &[Expr], cols: &mut Columns<'p>, view: &View<'p>, all: bool| -> Result<Tri> {
        let (end, go) = if all { (NO, YES) } else { (YES, NO) }; let mut r = Tri::All(go);
        for e in v {
            let x = filter(q, e, view, cols, k, src, sure)?;
            let one = |a: u8, b: u8| if a == end || b == end { end } else if a == UNKNOWN || b == UNKNOWN { UNKNOWN } else { go };
            r = match (r, x) { (Tri::All(a), Tri::All(b)) => Tri::All(one(a, b)), (Tri::All(a), Tri::Rows(mut v)) | (Tri::Rows(mut v), Tri::All(a)) => { if a == end { Tri::All(end) } else { for x in &mut v { *x = one(a, *x) } Tri::Rows(v) } }
                (Tri::Rows(mut a), Tri::Rows(b)) => { for (x, y) in a.iter_mut().zip(b) { *x = one(*x, y) } Tri::Rows(a) } };
            if matches!(r, Tri::All(x) if x == end) || matches!(&r, Tri::Rows(v) if v.iter().all(|&x| x == end)) { return Ok(Tri::All(end)) }
        }
        Ok(r)
    };
    Ok(match e {
        Expr::All(x) => join(x, cols, v, true)?, Expr::Any(x) => join(x, cols, v, false)?,
        Expr::Not(e) => match filter(q, e, v, cols, k, src, sure)? { Tri::All(x) => Tri::All(expr::not(x)), Tri::Rows(mut v) => { for x in &mut v { *x = expr::not(*x) } Tri::Rows(v) } },
        Expr::Leaf(Col::Data(n), t) => match src[*n] { Src::Missing => Tri::All(t.on((Kind::None, b""))), Src::Slot(s, json) => { let mut odd = false; let r = condition(v, cols, k, s, json, t, sure, &mut odd)?; if odd { q.almost.fetch_or(1 << n, Relaxed); } r } },
        Expr::Leaf(..) => return Err(Error::new("bug", "a line condition on columns")),
    })
}

struct Files<'a> { q: &'a Query, schemas: &'a [Schema], of: &'a HashMap<u32, u32>, a: &'a Archive }
impl Files<'_> {
    fn form(&self, f: u32) -> Form { if self.q.parse.is_some() { Form::Lines } else { self.of.get(&f).map_or(Form::Json, |&s| Form::Csv(s)) } }
    fn path(&self, f: u32) -> &[u8] { self.a.index.path(&self.a.index.entries[f as usize]) }
    fn schema(&self, f: Form) -> Option<&Schema> { if let Form::Csv(s) = f { Some(&self.schemas[s as usize]) } else { None } }

    fn plan<'p>(&self, v: &View<'p>, cols: &mut Columns<'p>, k: usize, form: Form) -> Result<Plan> {
        let q = self.q; if k == 0 || q.whole_line() { return Ok(Plan::Text) } let slots = (0..v.fixed(k).len() - 1).map(|i| v.col(k, i));
        let src: Vec<Src> = match form {
            Form::Lines => return Ok(Plan::Text),
            Form::Json => {
                let t = v.h.sk[k - 1].text; if t.first() != Some(&b'{') || v.letters.is_some() && t.contains(&letters::RAW) || slots.clone().any(|c| v.head(c).codec == column::SHARED) { return Ok(Plan::Text) } // a time without quotes is no JSON
                let mut f = vec![json::MISSING; q.names.0.len()];
                match json::find(t, 0, true, &q.names.0, &mut f) { Ok(e) if json::space(t, e) == t.len() => {} _ => return Ok(Plan::Text) }
                if f.iter().any(|f| f.kind == Kind::Json) { return Ok(Plan::Text) }
                q.seen.fetch_or(f.iter().enumerate().fold(0u64, |a, (i, f)| a | ((f.kind != Kind::None) as u64) << i), Relaxed);
                f.iter().map(|f| if f.kind == Kind::None { Src::Missing } else { Src::Slot(f.slot, Some(f.kind == Kind::Text)) }).collect()
            }
            Form::Csv(s) => {
                let s = &self.schemas[s as usize]; let p = v.fixed(k); let n = p.len() - 1;
                if n < 2 || !p[0].is_empty() || !matches!(p[n], b"" | b"\r") || p[1..n].iter().any(|x| *x != [s.d]) { return Ok(Plan::Text) }
                for g in slots.map(|c| v.values(c)) { let g = g?; if g.codec == column::CLOCK && g.sum.is_none_or(|x| x.chars & column::chars(&[s.d]) != 0) && column::look(&mut Cur(v.bytes(g)?))?.contains(&s.d) { return Ok(Plan::Text) } } // `10:00:07,819` may be one value, but is two cells
                for i in 0..n { // a quote anywhere moves the fields
                    let c = v.col(k, i); let h = v.head(c); if column::numeric(h.codec) { continue }
                    let quote = match h.sum { Some(x) => x.chars & column::QUOTE != 0, _ => v.bytes(h)?.contains(&b'"') && match &cols.get(v, k, i)?.r { Codec::Dict { keys, .. } => keys.iter().any(|k| k.contains(&b'"')), Codec::Const(t) => t.contains(&b'"'), Codec::Pattern { text, .. } => text.contains(&b'"'), Codec::Varying { odd, .. } => odd.iter().any(|x| x.2.contains(&b'"')), _ => true } };
                    if quote { return Ok(Plan::Text) }
                }
                s.map.iter().map(|m| match m { Some(i) if *i < n => Src::Slot(*i, None), _ => Src::Missing }).collect()
            }
        };
        let t = match &q.filter { Some(e) => filter(q, e, v, cols, k, &src, !q.negates())?, None => Tri::All(YES) };
        Ok(Plan::Columns(src, t))
    }

    /// The uses whose lines are lines of the block. The others, and files that are one record over many lines, are put in `later`.
    fn in_columns(&self, v: &View, uses: &[Use], mine: &[u32], o: &mut Rows, ends: &mut [Ends], later: &mut Vec<usize>) -> Result<()> {
        let q = self.q; let mut cols = Columns::default(); let mut plans: HashMap<Form, Vec<Option<Plan>>> = HashMap::new(); let mut rd = Reader::default(); let mut line = vec![]; let keys: Vec<Option<usize>> = q.keys().collect(); let by_name = q.by_name();
        let may = match &q.parse { Some((p, _)) if !q.plain => p.candidates(v)?, _ => None }; // free text: lines that can match
        for (s, &i) in mine.iter().enumerate() {
            let u = &uses[i as usize]; if u.raw { later.push(s); continue }
            if (u.row + u.rows) as usize > v.h.lines { return Err(corrupt("piece outside its block")) }
            let form = self.form(u.file); let extra = o.extra; let schema = self.schema(form); let e = &mut ends[s]; e.base = u.row; e.rows.0 = o.rows.len() as u32;
            let plans = plans.entry(form).or_insert_with(|| (0..=v.h.sk.len()).map(|_| None).collect());
            if u.first && long(schema) { e.rows.1 = e.rows.0; e.odd = schema.map(|s| s.lines); continue }
            let from = u.row + (u.first && schema.is_some_and(|s| s.head.is_some())) as u32; let to = u.row + u.rows; let most = q.most();
            let mut list = may.as_ref().map(|c| c[c.partition_point(|&r| r < from)..c.partition_point(|&r| r < to)].iter().copied()); let mut all = from..to;
            if let Some(l) = &list { o.lines += (to - from) as u64 - l.len() as u64 } // the others cannot fit
            while let Some(r) = match &mut list { Some(l) => l.next(), None => all.next() } {
                let (k, row) = (v.skel[r as usize] as usize, v.row[r as usize] as usize);
                let mark = r == u.row && u.first && schema.is_some_and(|s| s.bom); // the first value has the byte order mark before it
                if plans[k].is_none() { plans[k] = Some(self.plan(v, &mut cols, k, form)?) }
                match plans[k].as_ref().unwrap() {
                    Plan::Columns(src, t) if !mark => {
                        if let Some(s) = schema.filter(|s| by_name && v.fixed(k).len() > s.names.len() + 1) { for i in s.names.len()..v.fixed(k).len() - 1 { line.clear(); cols.value(v, k, i, row, &mut line)?; if !line.is_empty() { o.extra += 1; break } } }
                        if t.at(row) != YES { continue }
                        let from = o.text.len();
                        if !q.count { self.print(v, &mut cols, k, row, r as usize, src, schema, o)? }
                        for c in &keys {
                            let mut tmp = vec![]; line.clear();
                            match c.map(|c| src[c]) { None => { v.line(r as usize, &mut cols, &mut line)?; o.put_key((Kind::Text, &line)) } Some(Src::Missing) => o.put_key((Kind::None, b"")), Some(Src::Slot(s, j)) => { cols.value(v, k, s, row, &mut line)?; o.put_key(raw_value(j, &line, &mut tmp)) } }
                        }
                        o.end(r, from);
                    }
                    _ => {
                        line.clear(); v.line(r as usize, &mut cols, &mut line)?;
                        let no = u.line + (r - u.row) as u64; if rd.row(q, form, self.schemas, begin(&line, no), (self.path(u.file), no), r, o)? == Is::Odd {
                            if u.first && u.last { o.undo(e.rows.0 as usize); o.extra = extra; later.push(s) } else { e.odd = Some(r - u.row) } break;
                        }
                    }
                }
                if !q.count && o.rows.len() - e.rows.0 as usize >= most { break }
            }
            e.rows.1 = o.rows.len() as u32;
        }
        Ok(())
    }
    fn print<'p>(&self, v: &View<'p>, cols: &mut Columns<'p>, k: usize, row: usize, r: usize, src: &[Src], schema: Option<&Schema>, o: &mut Rows) -> Result<()> {
        let q = self.q; let mut b = vec![]; let mut tmp = vec![];
        if let (None, Some(s), true) = (&q.select, schema, q.json) { let n = v.fixed(k).len() - 1; for i in s.names.len()..n { b.clear(); cols.value(v, k, i, row, &mut b)?; if !b.is_empty() { o.extra += 1; break } } }
        if o.put_off(q, q.places()) { return v.line(r, cols, &mut o.text) }
        match (&q.select, schema) {
            (Some(sel), _) => o.select(q, sel, &mut |c, t| {
                b.clear();
                match c.map(|c| src[c]) {
                    None => { v.line(r, cols, &mut b)?; cell(t, q.json, false, (Kind::Text, &b)) }
                    Some(Src::Missing) => cell(t, q.json, false, (Kind::None, b"")),
                    Some(Src::Slot(s, j)) => { cols.value(v, k, s, row, &mut b)?; cell(t, q.json, j.is_none(), raw_value(j, &b, &mut tmp)) }
                }
                Ok(())
            }),
            (None, Some(s)) if q.json => { let n = v.fixed(k).len() - 1; object(&mut o.text, &s.names, |i, t| { b.clear(); if i < n { cols.value(v, k, i, row, &mut b)? } cell(t, true, true, raw_value(None, &b, &mut tmp)); Ok(()) }) }
            (None, Some(s)) if q.commas && s.d != b',' => { let n = v.fixed(k).len() - 1; for i in 0..n { if i > 0 { o.text.push(b',') } let at = o.text.len(); cols.value(v, k, i, row, &mut o.text)?; // no quotes are here (`plan`), so few need any
                if !column::numeric(v.head(v.col(k, i)).codec) && special(&o.text[at..]) { b.clear(); b.extend_from_slice(&o.text[at..]); o.text.truncate(at); cell(&mut o.text, false, false, (Kind::Text, &b)) } } Ok(()) }
            _ => { let at = o.text.len(); v.line(r, cols, &mut o.text)?; if q.json { if o.text.last() == Some(&b'\r') { o.text.pop(); } o.clean(at) } Ok(()) }
        }
    }

    fn block(&self, t: &mut Tool, uses: &[Use], mine: &[u32]) -> Result<(Found, usize)> {
        let q = self.q; let mut o = Rows { room: ROOM, ..Default::default() }; walk::reserve(&mut o.rows, walk::rows(uses, mine)); let mut ends = vec![Ends::default(); mine.len()]; let mut later = vec![];
        let parts = if q.plain { None } else { t.w.open(&t.packed)? };
        if let Some(parts) = parts { self.in_columns(&View::new(&parts)?, uses, mine, &mut o, &mut ends, &mut later)?; parts.done() } else { later.extend(0..mine.len()) }
        let mut rd = Reader::default(); let mut frags = vec![];
        if !later.is_empty() { t.unpack(uses[mine[0] as usize].block)? }
        for s in later {
            let u = &uses[mine[s] as usize]; let form = self.form(u.file); let schema = self.schema(form);
            let all = t.raw.get(u.off as usize..(u.off + u.len) as usize).ok_or_else(|| corrupt("piece outside its block"))?;
            let from = if u.head { memchr::memchr(b'\n', all).map_or(all.len(), |k| k + 1) } else { 0 };
            let to = if u.tail { memchr::memrchr(b'\n', &all[from..]).map_or(from, |k| from + k + 1) } else { all.len() };
            let e = &mut ends[s]; *e = Ends { rows: (o.rows.len() as u32, 0), ..Default::default() };
            for (x, y) in [(&mut e.head, &all[..from]), (&mut e.tail, &all[to..])] { x.0 = frags.len() as u32; frags.extend_from_slice(y); x.1 = frags.len() as u32 }
            if u.first && long(schema) { e.rows.1 = e.rows.0; e.odd = schema.map(|s| s.lines); continue }
            let (mut at, mut row) = (from, (from > 0) as u32); let path = self.path(u.file); let most = q.most();
            while at < to {
                let end = memchr::memchr(b'\n', &all[at..to]).map_or(to, |k| at + k);
                if !(u.first && row == 0 && schema.is_some_and(|s| s.head.is_some())) && rd.row(q, form, self.schemas, begin(&all[at..end], u.line + row as u64), (path, u.line + row as u64), row, &mut o)? == Is::Odd {
                    if u.first && u.last { // the whole file is here
                        let d = schema.map_or(0, |s| s.d); let mut left = Reader::default(); let o = &mut o; let mut bad = Bad::default();
                        let mut r = Records::new(form, d, u.line + row as u64, usize::MAX, Box::new(|t, n| { if left.row(q, form, self.schemas, t, (path, n), (n - u.line) as u32, o)? == Is::Odd { bad.add(1, u.file, n) } Ok(true) }));
                        r.all(&all[at..])?; let b = (r.bad, r.first_bad); drop(r); bad.add(b.0, u.file, b.1); e.bad = bad;
                    } else { e.odd = Some(row) }
                    break;
                }
                if !q.count && o.rows.len() - e.rows.0 as usize >= most { break }
                at = end + 1; row += 1;
            }
            e.rows.1 = o.rows.len() as u32;
        }
        q.tally(&o); o.text.shrink_to_fit(); walk::shrink(&mut o.rows);
        walk::shrink(&mut o.keys); o.kt.shrink_to_fit(); let n = o.text.capacity() + o.kt.capacity() + o.keys.capacity() * 8 + o.rows.len() * 12 + o.ins.capacity() * 4 + frags.capacity() + ends.len() * std::mem::size_of::<Ends>() + 64;
        Ok((Found { o, frags, ends }, n))
    }
}
/// Does the header take several lines? Then the file is read as a stream, from the line after it.
fn long(s: Option<&Schema>) -> bool { s.is_some_and(|s| s.lines > 1) }
/// What a use gets: a range of rows, the open ends of its first and last line, and the line from which the file must be read as a stream.
#[derive(Clone, Default)]
struct Ends { rows: (u32, u32), base: u32, head: (u32, u32), tail: (u32, u32), odd: Option<u32>, bad: Bad }
/// Lines and records that could not be read: how many, and the file and line of the first.
#[derive(Clone, Copy, Default)]
struct Bad { n: u64, first: (u32, u64) }
impl Bad {
    fn add(&mut self, n: u64, file: u32, line: u64) { if n > 0 { if self.n == 0 || (file, line) < self.first { self.first = (file, line) } self.n += n } }
}
struct Found { o: Rows, frags: Vec<u8>, ends: Vec<Ends> }
/// Text of the rows of one job, beyond the block itself.
const ROOM: usize = 16 << 20;

#[derive(Default, Debug)]
pub struct Summary { pub rows: u64, /** Rows that were found, those that `skip` left out among them. */ pub found: u64, /** Of how many, if that is known: rows, or with `--count-by` different values. */ pub of: Option<u64>, pub cut: bool, pub no_columns: usize, pub notes: Vec<String>, /** What does not fit in the window. */ pub fit: Vec<String> }

struct Print<'a, 'w> { f: &'a Files<'a>, out: &'w mut dyn Write, buf: Vec<u8>, n: u64, cut: bool, header: Option<u32>, places: Vec<bool> /* true: the name, false: the line number */, line: Vec<u8>, late: Late, table: Option<table::Table>, sorted: Option<Sorted>, counted: Option<Counted>, notes: Vec<String>, /** `Query::carried` */ carried: usize, /** With `-m`: chosen columns, by their place, that no row printed so far has a value in; only those of JSON, which may not exist. */ bare: u64 }
impl Print<'_, '_> {
    /// Prints a row; false: enough.
    fn row(&mut self, o: &Rows, i: usize, file: u32, line: u64) -> Result<bool> {
        let q = self.f.q; self.n += 1; if q.count { return Ok(true) }
        if self.sorted.is_some() || self.counted.is_some() { return self.hold(o, i, file, line).map(|_| true) }
        if self.n <= q.skip { return Ok(true) }
        if q.limit.is_some_and(|l| self.n > q.skip.saturating_add(l)) { self.n -= 1; self.cut = true; return Ok(false) }
        if let (None, false, Form::Csv(s)) = (&q.select, q.json, self.f.form(file)) { // original lines: under the header they belong to
            self.head(s);
        }
        if let Some(t) = &mut self.table { self.line.clear(); whole(self.f, &self.places, &mut self.late, o, i, file, line, &mut self.line)?; if self.bare > 0 { self.bare &= !filled(q, &self.line) } t.row(&self.line, &mut self.buf) }
        else { let at = self.buf.len(); whole(self.f, &self.places, &mut self.late, o, i, file, line, &mut self.buf)?; if self.bare > 0 { self.bare &= !filled(q, &self.buf[at..]) } self.buf.push(b'\n') }
        self.flush(1 << 16)?; Ok(true)
    }
    fn flush(&mut self, most: usize) -> Result<()> { if self.buf.len() > most { self.out.write_all(&self.buf)?; self.buf.clear() } Ok(()) }
    /// Prints a row that is ready.
    fn put(&mut self, t: &[u8]) { if let Some(x) = &mut self.table { x.row(t, &mut self.buf) } else { self.buf.extend_from_slice(t); self.buf.push(b'\n') } }
    fn head(&mut self, s: u32) { if self.f.q.commas && self.header.is_some() { return } if self.header != Some(s) { self.header = Some(s); let c = &self.f.schemas[s as usize]; if let Some(t) = &mut self.table { return t.start(c.names.iter().map(|n| n.as_bytes()), c.d, &mut self.buf) } match &c.head { Some(h) => { if self.f.q.commas { commas(h, c.d, &mut vec![], &mut self.buf) } else { self.buf.extend_from_slice(h) } self.buf.push(b'\n') }
        None if self.f.q.commas => { for (i, n) in c.names.iter().enumerate() { if i > 0 { self.buf.push(b',') } cell(&mut self.buf, false, false, (Kind::Text, n.as_bytes())) } self.buf.push(b'\n') } None => {} } } }
    /// Keeps a row for later.
    fn hold(&mut self, o: &Rows, i: usize, file: u32, line: u64) -> Result<()> {
        let (q, n) = (self.f.q, self.carried); self.line.clear(); whole(self.f, &self.places, &mut self.late, o, i, file, line, &mut self.line)?;
        let key = || match q.order() { Some(Col::File) => Key::Text(self.f.path(file).into()), Some(Col::Line) => Key::num(line as i128, 0), Some(c) => { let (k, t) = o.key(i * n); if let (Col::Data(n), Kind::Text) = (c, k) { if rows::almost(t) { q.almost.fetch_or(1 << n, Relaxed); } } Key::new(k, t) } None => Key::None };
        if let Some(c) = &mut self.counted { let k = q.stats.cols.len(); return c.add(&self.line, key, (i * n + n - k..i * n + n).map(|j| o.key(j))) }
        let head = match self.f.form(file) { Form::Csv(s) if q.select.is_none() && !q.json => Some(s), _ => None }; self.sorted.as_mut().unwrap().add(key(), self.n, head, &self.line)
    }
    /// Prints what was kept. Returns how many rows there were to choose from.
    fn held(&mut self) -> Result<Option<u64>> {
        let q = self.f.q; let (from, most) = (q.skip.min(1 << 40) as usize, q.limit.map_or(usize::MAX, |l| l.min(1 << 40) as usize));
        if let Some(s) = self.sorted.take() {
            for k in s.done().into_iter().skip(from) { if let (Some(h), None) = (k.head, self.header) { self.head(h) } /* the same columns, however each file writes its first line */ self.put(&k.text); self.flush(1 << 16)? } return Ok(Some(self.n))
        }
        let Some(c) = self.counted.take() else { return Ok(None) }; let stats = &q.stats.list;
        let (mut v, g) = c.done(q.sort.map_or(true, |s| s.0.is_none()), q.sort.map_or(true, |s| s.1), q.by_stat.map(|(i, down)| (&stats[i], down))); let n = v.len(); self.notes = g.notes(&q.stats, &q.names);
        if v.is_empty() && q.by.is_none() { v.push((if q.json { &b"{}"[..] } else { b"" }.into(), 0, 0)) } // one row in any case, as in SQL
        for (t, n, group) in v.into_iter().skip(from).take(most) {
            let mut t = t.into_vec(); if q.json { t.pop(); } let mut first = q.by.is_none(); let mut next = |name: &str, k: Kind, v: &str| { if !std::mem::take(&mut first) { t.push(b',') } if q.json { out::string(&mut t, name.as_bytes()); t.push(b':') } cell(&mut t, q.json, true, (k, v.as_bytes())) };
            if let Some(name) = q.by { next(name, Kind::Bare, &n.to_string()) }
            for s in stats { match g.get(group, s) { Some(x) => next(&s.name, Kind::Bare, &stats::text(x)), None => next(&s.name, Kind::None, "") } }
            if q.json { t.push(b'}') } else if t.is_empty() { t.extend_from_slice(b"\"\"") } // an empty line would be no row to other programs
            if q.json { self.buf.extend_from_slice(&t); self.buf.push(b'\n') } else { self.put(&t) } self.flush(1 << 16)?
        }
        Ok(Some(n as u64))
    }
}

/// Which of the chosen columns have a value in this row, as it is printed.
fn filled(q: &Query, t: &[u8]) -> u64 {
    let (mut r, sel) = (0, q.select.as_deref().unwrap_or_default());
    if !q.json { let mut f = vec![]; rows::fields(t, b',', &mut f); for (i, x) in f.iter().enumerate().take(64) { if !t[x.0 as usize..x.1 as usize].is_empty() && !(sel.len() == 1 && t == b"\"\"") { r |= 1 << i } } return r }
    let (mut at, mut k) = (1, vec![]);
    for (i, s) in sel.iter().enumerate().take(64) { k.clear(); out::string(&mut k, s.0.as_bytes()); at += k.len() + 1; let Ok(e) = json::find(t, at, false, &[], &mut []) else { return !0 }; if &t[at..e] != b"null" { r |= 1 << i } at = e + 1 } r
}
/// What makes rows that were kept as lines.
#[derive(Default)]
struct Late(Reader, Rows);
/// A row's text with the file's name and the line's number put in.
fn whole(f: &Files, places: &[bool], late: &mut Late, o: &Rows, i: usize, file: u32, line: u64, to: &mut Vec<u8>) -> Result<()> {
    let (o, i) = if o.is_late(i) {
        let (a, b) = o.rows[i].text; late.1.clear(); let is = late.0.make(f.q, f.form(file), f.schemas, &o.text[a as usize..b as usize], (f.path(file), line), 0, false, &mut late.1)?;
        if is != Is::Row { return Err(Error::new("bug", "a row that was kept as a line is none")) } (&late.1, 0)
    } else { (o, i) };
    let (mut a, b) = o.rows[i].text; let k = places.len();
    for (j, &name) in places.iter().enumerate() {
        let at = o.ins[i * k + j]; to.extend_from_slice(&o.text[a as usize..at as usize]); a = at;
        if name { cell(to, f.q.json, false, (Kind::Text, f.path(file))) } else { let _ = write!(to, "{line}"); }
    }
    to.extend_from_slice(&o.text[a as usize..b as usize]); Ok(())
}

/// Runs a query over files (numbers of index entries, in order). `header`: whether delimited files begin with column names; None: look.
pub fn query(a: &Archive, files: &[u32], q: &Query, header: Option<bool>, l: &Limits, out: &mut dyn Write) -> Result<Summary> {
    let mut sum = Summary::default(); let (mut list, mut csv, mut json) = (vec![], vec![], 0);
    for &f in files {
        let e: &Entry = &a.index.entries[f as usize]; let Entries::File(class) = e.kind else { continue };
        if q.parse.is_some() { list.push(f); continue }
        match form(a.index.path(e), class) { None => { sum.no_columns += 1; continue } Some(Class::Delimited(d)) => if e.size > 0 { csv.push((f, d)) }, _ => json += 1 }
        list.push(f);
    }
    if list.is_empty() { return Err(Error::new("no-columns", "none of these files are CSV or JSON").fix("for free text name the parts of a line, e.g. --parse 'took {ms} ms on {host}'; glass schema shows the shapes of the lines")) }
    let of_names = schemas(a, &csv, header, &q.names, l); let less = if q.sort.is_some() || q.grouped() { l.without(Held::Quarter) } else { *l };
    let places: Vec<bool> = q.select.iter().flatten().filter_map(|s| match s.1 { Col::File => Some(true), Col::Line => Some(false), _ => None }).collect(); let per_row = 12 + 4 * places.len() + 8 * q.carried();
    if of_names.as_ref().is_err_and(|e| e.code == "memory") { walk::fits(a, walk::uses(&a.index, &list), &less, (csv.len() * 64, ROOM, per_row))? } // the search needs more: name that
    let (schemas, of, wide, names) = of_names?;
    if let Some(f) = wide { sum.notes.push(format!("the first line of {} is too long to look at all of it, so its last columns are not known", String::from_utf8_lossy(a.index.path(&a.index.entries[f as usize])))) }
    let unknown = |i: usize| q.parse.is_none() && !schemas.iter().any(|s| s.map[i].is_some());
    let no_column = |i: usize, seen: bool| {
        let mut n: Vec<&str> = schemas.iter().flat_map(|s| s.names.iter().map(|n| n.as_str())).collect(); n.sort_unstable(); n.dedup(); let more = n.len() > 40;
        let like = n.iter().find(|x| x.eq_ignore_ascii_case(&q.names.0[i])).map_or(String::new(), |x| format!("did you mean {x}? Upper and lower case differ. ")); n.truncate(40);
        let plain = if header.is_none() && schemas.iter().any(|s| s.head.is_none()) { "; where the first line names the columns, but does not look like it: --header yes" } else { "" };
        Error::new("no-column", format!("no {} column '{}'", if seen { "row has a value in a" } else { "file has a" }, q.names.0[i])).fix(if n.is_empty() { "see the columns with: glass schema ARCHIVE FILE".into() } else { format!("{like}columns: {}{}{plain}", n.join(", "), if more { ", ..." } else { "" }) })
    };
    if json == 0 { if let Some(i) = (0..q.names.0.len()).find(|&i| unknown(i)) { return Err(no_column(i, false)) } }
    if q.sort.is_some() && q.by.is_none() && q.select.is_none() && !q.json && q.parse.is_none() { // whole lines of several sorts would come mixed
        let mut n: Vec<_> = schemas.iter().map(|s| (&s.names, if q.commas { b',' } else { s.d })).collect(); n.sort_unstable(); n.dedup();
        if n.len() + (json > 0) as usize > 1 { return Err(Error::new("columns", "these files do not all have the same columns, so their sorted rows would be mixed").fix("choose columns with --select, or use --json")) }
    }
    if q.columns && !q.count && q.by.is_none() && q.select.is_none() && json > 0 { return Err(Error::new("columns", "rows of JSON files do not all have the same columns, so CSV or a table of them needs their names").fix("name them with --select a,b (glass schema shows them), or use --format jsonl")) }
    if q.commas && !q.count && q.by.is_none() && q.select.is_none() && !csv.is_empty() { // one CSV has one line with names; an empty file has none
        let first = &schemas[of[&csv[0].0] as usize]; if let Some(o) = csv.iter().map(|c| c.0).find(|f| schemas[of[f] as usize].names != first.names) {
            let name = |f: u32| String::from_utf8_lossy(a.index.path(&a.index.entries[f as usize])).into_owned(); let doubt = csv.iter().map(|c| c.0).find(|f| schemas[of[f] as usize].doubt);
            return Err(Error::new("columns", format!("{} and {} do not have the same columns, so one CSV cannot hold both", name(csv[0].0), name(o))).fix(format!("choose columns with --select, or use --format jsonl{}", doubt.map_or(String::new(), |f| format!("; if the first line of {} names its columns: --header yes", name(f))))))
        }
    }
    // `used < total`: a column cannot be compared with another one, and compared with the word every number is unknown
    let mut words = vec![];
    if !q.names.1.is_empty() {
        let mut start = Start(vec![], rows::LOOK); if let Some(&f) = list.iter().find(|f| q.parse.is_none() && !of.contains_key(f)) { let _ = a.cat(&a.index.entries[f as usize], None, &Limits { threads: 1, ..*l }, &mut start); } // of JSON files the first tells it
        for (w, order) in &q.names.1 {
            let n = w.strip_prefix('.').unwrap_or(w).to_string(); let one = [n.clone()]; let mut there = matches!(&n[..], "_file" | "_line" | "_text") || schemas.iter().any(|s| s.names.contains(&n) || s.names.contains(w)) || q.parse.as_ref().is_some_and(|p| p.0.names().any(|x| x.1 == n));
            if !there && !start.0.is_empty() { let _ = Records::new(Form::Json, 0, 1, usize::MAX, Box::new(|t, _| { let mut v = [json::MISSING]; there |= json::find(t, 0, false, &one, &mut v).is_ok() && v[0] != json::MISSING; Ok(!there) })).write_all(&start.0); }
            if there && *order { return Err(Error::new("where", format!("'{w}' is a column, and a column cannot be compared with another one")).fix(format!("to compare with the text, write it in quotes: '{w}'; to compare columns, pipe them into awk or DuckDB with --select"))) }
            if there && !words.contains(&w) { words.push(w) }
        }
    }
    let f = Files { q, schemas: &schemas, of: &of, a }; let uses = walk::uses(&a.index, &list);
    let mut p = Print { f: &f, out, buf: vec![], n: 0, cut: false, header: None, places, line: vec![], late: Late::default(), table: (q.table && !q.count && !(q.window && q.select.is_none() && (json > 0 || q.parse.is_some()))).then(|| table::Table::new(screen::on(1).then(|| screen::columns(1)), q.stats.list.len())), sorted: None, counted: None, notes: vec![], carried: q.carried(),
        bare: if q.limit.is_some() && !q.grouped() && q.sort.is_none() { q.select.iter().flatten().enumerate().take(64).filter(|(_, s)| matches!(s.1, Col::Data(i) if unknown(i))).fold(0, |a, (k, _)| a | 1 << k) } else { 0 } };
    // a quarter of the memory for rows that are held, at least 16 MiB; the search gets the rest
    let room = Held::Quarter.of(l.memory);
    if q.grouped() { p.counted = Some(Counted::new(room, &q.stats)) } else if let Some((_, down)) = q.sort { p.sorted = Some(Sorted::new(down, q.limit.map_or(usize::MAX, |l| l.saturating_add(q.skip).min(1 << 40) as usize), room)) }
    if let (Some(s), Some(t)) = (&q.select, &mut p.table) { t.start(s.iter().map(|x| x.0.as_bytes()).chain(q.by.map(|n| n.as_bytes())).chain(q.stats.list.iter().map(|s| s.name.as_bytes())), b',', &mut p.buf) }
    else if let (Some(s), false, false) = (&q.select, q.json, q.count) { for (i, n) in s.iter().map(|x| &x.0[..]).chain(q.by).chain(q.stats.list.iter().map(|s| &s.name[..])).enumerate() { if i > 0 { p.buf.push(b',') } cell(&mut p.buf, false, false, (Kind::Text, n.as_bytes())) } p.buf.push(b'\n') }
    let (mut rd, mut join, mut at) = (Reader::default(), vec![], 0u64); let mut bad = Bad::default(); let most = (less.memory / 8).max(8 << 20);
    let limits = Limits { threads: l.threads.min(4), ..less };
    let stream = |p: &mut Print, bad: &mut Bad, file: u32, line: u64| -> Result<Flow> {
        let form = f.form(file); let mut rd = Reader::default(); let mut go = true; let odd = std::cell::Cell::new(Bad::default());
        { let mut o = Rows::default();
          let mut r = Records::new(form, f.schema(form).map_or(0, |s| s.d), line, most, Box::new(|t, n| {
            o.clear();
            let is = rd.row(q, form, &schemas, t, (f.path(file), n), 0, &mut o)?; q.tally(&o); match is { Is::Row => go = p.row(&o, 0, file, n)?, Is::Odd => { let mut b = odd.get(); b.add(1, file, n); odd.set(b) } _ => {} } Ok(go) }));
          if let Err(e) = a.cat(&a.index.entries[file as usize], Some((line, u64::MAX)), &limits, &mut r) { if r.error.is_none() && !r.stopped { return Err(e) } }
          r.finish()?; bad.add(r.bad, file, r.first_bad) }
        let b = odd.get(); bad.add(b.n, b.first.0, b.first.1);
        Ok(if go { Flow::SkipFile } else { Flow::Stop })
    };
    let said = walk::walk(a, uses, &less, (names, ROOM, per_row), &|t, uses, mine| f.block(t, uses, mine), &mut |u, r: &Found| {
        let e = &r.ends[u.slot as usize]; let frag = |x: (u32, u32)| &r.frags[x.0 as usize..x.1 as usize];
        bad.add(e.bad.n, e.bad.first.0, e.bad.first.1);
        if u.head {
            join.extend_from_slice(frag(e.head)); if join.len() > most { return Err(Error::new("memory", format!("line {at} of {} is longer than {}", String::from_utf8_lossy(f.path(u.file)), crate::plan::show(most as u64))).fix("give a larger --memory")) }
            if !u.tail || u.rows > 0 {
                let form = f.form(u.file); let line = join.strip_suffix(b"\n").unwrap_or(&join); let mut o = Rows::default();
                if !(at == 1 && f.schema(form).is_some_and(|s| s.head.is_some())) { let is = rd.row(q, form, &schemas, begin(line, at), (f.path(u.file), at), 0, &mut o)?; q.tally(&o); match is {
                    Is::Odd => return stream(&mut p, &mut bad, u.file, at), Is::Row => if !p.row(&o, 0, u.file, at)? { return Ok(Flow::Stop) }, _ => {}
                } }
            }
        }
        for i in e.rows.0..e.rows.1 { if !p.row(&r.o, i as usize, u.file, u.line + (r.o.rows[i as usize].row - e.base) as u64)? { return Ok(Flow::Stop) } }
        if let Some(o) = e.odd { return stream(&mut p, &mut bad, u.file, u.line + o as u64) }
        if u.tail && !(u.head && u.rows == 0) { join.clear(); at = u.line + u.rows as u64; join.extend_from_slice(frag(e.tail)) }
        Ok(Flow::More)
    })?;
    sum.notes.extend(said); let name = |i: usize| &q.names.0[i]; let seen = q.seen.load(Relaxed);
    let empty = if p.cut { None } else { (0..q.names.0.len()).find(|&i| unknown(i) && seen >> i & 1 == 0) }; if let (Some(i), 0) = (empty, p.n) { return Err(no_column(i, true)) } // before a number is printed
    if q.by.is_some() { let by: Vec<_> = q.select.iter().flatten().map(|s| match s.1 { Col::Data(i) if unknown(i) && seen >> i & 1 == 0 => Some(i), _ => None }).collect(); if let (Some(&Some(i)), true) = (by.first(), by.iter().all(|x| x.is_some())) { return Err(no_column(i, true)) } } // it would count nothing
    if q.count { if q.json { let mut j = out::Obj::new(&mut p.buf); j.num("count", p.n); j.line() } else { let _ = writeln!(p.buf, "{}", p.n); } }
    sum.of = p.held()?; sum.notes.append(&mut p.notes);
    // no row, but it is known what its columns would be
    if p.header.is_none() && q.select.is_none() && q.parse.is_none() && !q.json && !q.count && json == 0 && schemas.windows(2).all(|w| w[0].names == w[1].names) && !schemas.is_empty() { p.head(0) }
    if let Some(t) = &mut p.table {
        t.end(&mut p.buf); if t.short { sum.fit.push("texts that end in ... are cut to fit the window; --format csv shows them whole".into()) }
        if !t.gone.is_empty() { let n = t.gone.len(); sum.fit.push(format!("{} not fit in the window: {}{}; --select NAME,NAME chooses, --format csv shows all", if n == 1 { "1 column does".into() } else { format!("{n} columns do") }, t.gone[..n.min(40)].join(", "), if n > 40 { ", ..." } else { "" })) }
    }
    p.out.write_all(&p.buf)?; p.out.flush()?;
    if bad.n > 0 { let b = bad.first; sum.notes.push(format!("{} could not be read as {} and {} left out, the first at {}:{}", if bad.n == 1 { "1 line or record".into() } else { format!("{} lines or records", bad.n) }, if of.contains_key(&b.0) { "CSV" } else { "JSON" }, if bad.n == 1 { "was" } else { "were" }, String::from_utf8_lossy(f.path(b.0)), b.1)) }
    sum.rows = p.n.saturating_sub(q.skip); sum.found = p.n; sum.cut = p.cut || matches!((sum.of, q.limit), (Some(n), Some(l)) if n > q.skip.saturating_add(l)); let (lines, fits) = (q.lines.load(Relaxed), q.fits.load(Relaxed));
    if let Some(i) = empty { sum.notes.push(format!("no row has a value in '{}'{}", name(i), if json > 0 { "; the names: glass schema ARCHIVE FILE" } else { "" })) }
    for i in 0..q.names.0.len() { // a column that only some of the CSV files have
        let without: Vec<u32> = csv.iter().map(|c| c.0).filter(|c| schemas[of[c] as usize].map[i].is_none()).collect(); if without.is_empty() || without.len() == csv.len() { continue }
        let like = schemas[of[&without[0]] as usize].names.iter().find(|n| n.eq_ignore_ascii_case(name(i))).map_or(String::new(), |n| format!(", which has '{n}'"));
        sum.notes.push(format!("{} of {} CSV files have no column '{}', so it is empty there: {}{like}{}", without.len(), csv.len(), name(i), String::from_utf8_lossy(f.path(without[0])), if without.len() > 1 { ", ..." } else { "" }))
    }
    let uses = |c: Col| q.select.iter().flatten().any(|s| s.1 == c) || matches!(q.sort, Some((Some(x), _)) if x == c) || q.filter.as_ref().is_some_and(|e| e.any(&mut |e| matches!(e, Expr::Leaf(x, _) if *x == c)));
    let has = |n: &str| schemas.iter().any(|s| s.names.iter().any(|x| x == n)); let twice = |n: &String| schemas.iter().any(|s| s.names.iter().filter(|x| *x == n).count() > 1);
    for w in words { sum.notes.push(format!("'{w}' was compared as text, though it is a column too: a column cannot be compared with another one; '{w}' in quotes says that the text is meant")) }
    for (n, c, what) in [("_file", Col::File, "the name of the file"), ("_line", Col::Line, "the number of the line"), ("_text", Col::Text, "the whole line")] { if uses(c) && has(n) { sum.notes.push(format!("{n} is {what} here, not the column of that name, which only whole rows show")) } }
    if let Some(n) = q.names.0.iter().find(|n| twice(n)) { sum.notes.push(format!("several columns have the name '{n}', and it stands for the first of them; --header no gives all, as c1, c2, ...")) }
    else if let Some(n) = schemas.iter().filter(|_| q.json && q.select.is_none() && !q.count && p.n > 0).find_map(|s| { let mut seen = std::collections::HashSet::new(); s.names.iter().find(|n| !seen.insert(*n)) }) { sum.notes.push(format!("several columns have the name '{n}', so it is several times in a row, of which most programs keep only the last; --header no gives all, as c1, c2, ...")) }
    let almost = q.almost.load(Relaxed); for i in (0..q.names.0.len()).filter(|&i| almost >> i & 1 == 1) { sum.notes.push(format!("values of '{}' are written like 9,50 or 1,234 or $5; those are text here, which is not less or more than a number, and is sorted as text", name(i))) }
    // who asks for c1 knows it
    let asked = q.names.0.iter().any(|n| n.strip_prefix('c').is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))); let doubt: Vec<u32> = csv.iter().map(|c| c.0).filter(|c| schemas[of[c] as usize].doubt).collect();
    if let (Some(&d), false) = (doubt.first(), asked) {
        let d = String::from_utf8_lossy(f.path(d)); let which = if doubt.len() == 1 { d.into() } else { format!("{} CSV files, {d} among them,", doubt.len()) };
        sum.notes.push(format!("the first line of {which} was read as a row, not as names of columns (it has a number, an empty name or a name twice), so these are c1, c2, ...; if it names them: --header yes, else --header no"))
    }
    if p.cut {
        let none: Vec<_> = q.select.iter().flatten().enumerate().take(64).filter(|(k, _)| p.bare >> k & 1 == 1).map(|(_, s)| format!("'{}'", s.0)).collect(); let n = q.limit.unwrap_or(0);
        if !none.is_empty() { sum.notes.push(format!("{} value in {}; the names: glass schema ARCHIVE FILE", if n == 1 { "the row shown has no".into() } else { format!("none of the {n} rows shown has a") }, none.join(" or "))) } return Ok(sum)
    }
    let extra = q.extra.load(Relaxed); if extra > 0 && q.by_name() { sum.notes.push(format!("{} more values than there are names of columns; those behind the last name are only in _text, the whole line", if extra == 1 { "1 row has".into() } else { format!("{extra} rows have") })) }
    else if extra > 0 { sum.notes.push(format!("{} more values than there are names of columns; --json leaves those out", if extra == 1 { "1 row has".into() } else { format!("{extra} rows have") })) }
    if json > 0 && !csv.is_empty() { for i in (0..q.names.0.len()).filter(|&i| Some(i) != empty) { // a column that only one kind of file has
        let kind = match (unknown(i), seen >> i & 1 == 1) { (true, true) => "no CSV file has a column", (false, false) => "no JSON file has a value in", _ => continue }; sum.notes.push(format!("{kind} '{}', so it is empty there", name(i)))
    } }
    if lines > 0 && fits == 0 { sum.notes.push("no line fits --parse, where {name} is one word, or all between quotes or brackets: \"{name}\", [{name}]; glass schema shows the shapes of the lines".into()) }
    else if lines > fits { sum.notes.push(format!("{} of {lines} lines do not fit --parse and were left out", lines - fits)) }
    let objects = q.objects.load(Relaxed);
    if p.n > 0 || (lines > 0 && fits == 0) {} else if let Some(i) = (0..q.names.0.len()).find(|&i| objects >> i & 1 == 1) { sum.notes.push(format!("no row meets the condition; '{0}' is an object or a list: compare what is in it, e.g. {0}.name or {0}[0] (glass schema shows the names)", name(i))) }
    else if q.filter.is_some() && almost == 0 { sum.notes.push("no row meets the condition (upper and lower case differ; glass schema shows examples of the values)".into()) }
    Ok(sum)
}
