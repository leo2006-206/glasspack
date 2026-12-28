//! What is in the files: columns with types and examples, or the shapes of free text lines. Read from the start of each file.
use crate::{format::Kind as Entries, out::{self, Obj}, plan::{Held, Limits, show}, query::{self, json::{self, Bad}, rows::{self, Form, Records}, value::{Kind, Num, Val}}, read::Archive, transform::{split::{self, SLOT}, Class}, util::*, walk::{self, Flow, Use}};
use std::{collections::HashMap, io::Write};

/// At most this much of each file, and this many files, are looked at.
const BYTES: usize = 256 << 10;
/// Files that begin with a longer JSON value are looked at once more, so much of them all together.
const AGAIN: u64 = 1 << 30;
const ROWS: u64 = 1000;
const FILES: usize = 2000;
const COLUMNS: usize = 300;

/// What was seen of one column.
#[derive(Clone, Default)]
struct Column { name: String, some: u64, kinds: u8, examples: Vec<Vec<u8>> }
const TYPES: [&str; 7] = ["integer", "number", "true/false", "time", "text", "object", "list"];
impl Column {
    fn add(&mut self, (k, t): Val) {
        let kind = match k {
            Kind::None => return, Kind::Json => if t.first() == Some(&b'[') { 6 } else { 5 },
            _ => match Num::parse(t) { Some(Num::Dec(_, 0)) => 0, Some(_) => 1, None if t == b"true" || t == b"false" => 2, None if is_time(t) => 3, None => 4 },
        };
        self.some += 1; self.kinds |= 1 << kind;
        if self.examples.len() < 3 && kind < 5 && !self.examples.iter().any(|e| shorten(t) == e) { self.examples.push(shorten(t).to_vec()) }
    }
    fn join(&mut self, o: Column) { self.some += o.some; self.kinds |= o.kinds; for e in o.examples { if self.examples.len() < 3 && !self.examples.contains(&e) { self.examples.push(e) } } }
    /// None: every value was empty.
    fn types(&self) -> Vec<&'static str> {
        let k = if self.kinds & 3 == 3 { self.kinds & !1 } else { self.kinds }; // integers among numbers are numbers
        TYPES.iter().enumerate().filter(|(i, _)| k >> i & 1 == 1).map(|x| *x.1).collect()
    }
}
fn shorten(t: &[u8]) -> &[u8] { let (a, b) = out::window(t, 0, 40); &t[a..b] }
/// `2026-12-01`, alone or followed by a time.
fn is_time(t: &[u8]) -> bool { t.len() >= 10 && t.len() < 40 && t[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { matches!(c, b'-' | b'/') } else { c.is_ascii_digit() }) && matches!(t.get(10), None | Some(b'T' | b' ' | b't')) }

/// What was seen of one file, or of a group of files alike.
#[derive(Clone)]
struct Seen { kind: &'static str, columns: Vec<Column>, rows: u64, files: u64, bytes: u64, example: u32, shapes: HashMap<Vec<u8>, (u64, Vec<u8>)>, /** Not one record ended in what was looked at. */ long: bool, /** There are more columns than are shown. */ more: bool }

/// Calls `f` with the path of each value of a JSON text: `a.b`, `list[0].x` (only the first item of a list).
fn each(b: &[u8], i: usize, path: &mut String, depth: u32, f: &mut dyn FnMut(&str, Val)) -> std::result::Result<usize, Bad> {
    let i = json::space(b, i); let e = json::find(b, i, false, &[], &mut [])?; let c = b[i];
    if !path.is_empty() { match c {
        b'"' => { let t = json::unescape(&b[i + 1..e - 1]); f(path, (Kind::Text, &t)) } b'n' if &b[i..e] == b"null" => f(path, (Kind::None, b"")), b'{' | b'[' => f(path, (Kind::Json, &b[i..e])), _ => f(path, (Kind::Bare, &b[i..e])) } }
    if depth >= 5 || !matches!(c, b'{' | b'[') { return Ok(e) }
    let mut j = json::space(b, i + 1); let len = path.len();
    while !matches!(b[j], b'}' | b']') {
        if c == b'{' {
            let k = json::find(b, j, false, &[], &mut [])?; let key = json::unescape(&b[j + 1..k - 1]);
            if len > 0 { path.push('.') } path.push_str(&String::from_utf8_lossy(&key)); j = json::space(b, k) + 1;
        } else { path.push_str("[0]") }
        j = json::space(b, each(b, j, path, depth + 1, f)?); path.truncate(len);
        if c == b'[' { break } if b[j] == b',' { j = json::space(b, j + 1) }
    }
    Ok(e)
}

/// `text`: the start of a file. `cut`: the file goes on after it.
fn look(text: &[u8], cut: bool, class: Option<Class>, header: Option<bool>, tab: bool) -> Seen {
    let mut s = Seen { kind: "text", columns: vec![], rows: 0, files: 1, bytes: 0, example: 0, shapes: HashMap::new(), long: false, more: false };
    // the last line may be only a part
    let text = if cut && !matches!(class, Some(Class::Json)) { &text[..memchr::memrchr(b'\n', text).map_or(text.len(), |k| k + 1)] } else { text };
    match class {
        Some(Class::Delimited(d)) => {
            s.kind = Class::Delimited(d).name(); let (d, end) = rows::first(text, d, tab);
            let sc = rows::Schema::new(&text[..end], d, header, &Default::default()); let d = sc.d; s.more = sc.names.len() > COLUMNS; s.columns = sc.names.iter().take(COLUMNS).map(|n| Column { name: n.clone(), ..Default::default() }).collect();
            let from = if sc.head.is_some() { (end + 1).min(text.len()) } else { 0 }; let mut f = vec![];
            let mut r = Records::new(Form::Csv(0), d, 1, usize::MAX, Box::new(|l, _| {
                let l = rows::trim_cr(l); if l.is_empty() { return Ok(true) } rows::fields(l, d, &mut f); s.rows += 1;
                for (c, &x) in s.columns.iter_mut().zip(&f) { let (k, t) = rows::field(l, x); c.add((k, &t)) } Ok(s.rows < ROWS)
            }));
            let _ = r.all(&text[from..]);
        }
        Some(_) => {
            s.kind = "json"; let mut at: HashMap<String, usize> = HashMap::new();
            let mut r = Records::new(Form::Json, 0, 1, usize::MAX, Box::new(|t, _| {
                s.rows += 1; let (cols, more) = (&mut s.columns, &mut s.more);
                let _ = each(t, 0, &mut String::new(), 0, &mut |p, v| {
                    let i = match at.get(p) { Some(&i) => i, None if cols.len() == COLUMNS => { *more = true; return } None => { at.insert(p.to_string(), cols.len()); cols.push(Column { name: p.to_string(), ..Default::default() }); cols.len() - 1 } };
                    cols[i].add(v)
                });
                Ok(s.rows < ROWS)
            }));
            let _ = if cut { r.write_all(text).map_err(Error::from) } else { r.all(text) }; drop(r); // the last record may be only a part too
            s.long = s.rows == 0 && cut;
        }
        None => {
            let (mut sk, mut v) = (vec![], vec![]);
            for l in text.split(|&c| c == b'\n').take(ROWS as usize) {
                let l = rows::trim_cr(l); if l.is_empty() { continue } s.rows += 1; if l.contains(&SLOT) || l.len() > 2000 { continue }
                v.clear(); split::split(Class::Text, l, 0, &mut sk, &mut v); s.shapes.entry(sk.clone()).or_insert_with(|| (0, l.to_vec())).0 += 1;
            }
        }
    }
    s
}

/// A shape as `--parse` takes it: `took {v1} ms on {v2}`.
fn template(sk: &[u8]) -> String { let s = String::from_utf8_lossy(sk); query::shape(&s.split(SLOT as char).collect::<Vec<_>>()) }

/// What a job has of a file: what was seen, if its piece holds all that is looked at; else where these bytes are in its text.
enum Part { Seen(Seen), Bytes(u32, u32) }
/// The pieces that hold the first `most` bytes of each file.
fn begins(a: &Archive, files: &[u32], most: usize) -> Vec<Use> {
    let mut uses = walk::uses(&a.index, files); let mut at = (u32::MAX, 0usize); uses.retain(|u| { if at.0 != u.file { at = (u.file, 0) } let keep = at.1 < most; at.1 += u.len as usize; keep }); uses
}
/// What `walk` has to keep free: the start of a file put together, and what is seen in one block.
fn room(most: usize) -> (usize, usize, usize) { (most, 2 << 20, 0) }
/// Looks at the first `most` bytes of each file of `begins`, however it is cut into pieces: so the answer does not depend on the blocks. `eat` gets them in order.
fn starts(a: &Archive, uses: Vec<Use>, most: usize, l: &Limits, look: &(dyn Fn(u32, &[u8], bool) -> Seen + Sync), eat: &mut dyn FnMut(u32, Seen)) -> Result<Vec<String>> {
    let of = |f: u32| { let n = a.index.entries[f as usize].size; (n.min(most as u64) as usize, n > most as u64) }; // so much is looked at; is there more?
    let (mut b, mut file) = (vec![], u32::MAX);
    walk::walk(a, uses, l, room(most), &|t, uses, mine| {
        t.unpack(uses[mine[0] as usize].block)?; let mut v = Vec::with_capacity(mine.len()); let mut size = 0;
        for &i in mine {
            let u = &uses[i as usize]; let x = t.raw.get(u.off as usize..(u.off + u.len) as usize).ok_or_else(|| corrupt("piece outside its block"))?; let (n, cut) = of(u.file);
            v.push(if u.first && x.len() >= n { let s = look(u.file, &x[..n], cut); size += 200 + s.columns.len() * 160 + s.shapes.iter().map(|x| x.0.len() + x.1 .1.len() + 80).sum::<usize>(); Part::Seen(s) } else { Part::Bytes(u.off, u.off + u.len.min(most as u32)) });
        }
        let mut r: Vec<(u32, u32)> = v.iter().map(|p| if let Part::Bytes(x, y) = p { (*x, *y) } else { (0, 0) }).collect(); let b = walk::compact(&t.raw, &mut r.iter_mut());
        for (p, r) in v.iter_mut().zip(r) { if let Part::Bytes(x, y) = p { (*x, *y) = r } } size += b.len() + v.len() * std::mem::size_of::<Part>(); Ok(((v, b), size))
    }, &mut |u, (v, text)| {
        match &v[u.slot as usize] {
            Part::Seen(s) => eat(u.file, s.clone()),
            Part::Bytes(x, y) => { if file != u.file { file = u.file; b.clear() } let (n, cut) = of(u.file); let x = &text[*x as usize..*y as usize]; if b.is_empty() { b.reserve(n) } b.extend_from_slice(&x[..x.len().min(n - b.len())]); if b.len() == n { eat(u.file, look(u.file, &b, cut)) } }
        }
        Ok(Flow::More)
    })
}

/// Prints what the files hold, those alike together. `most`: groups and shapes to show. `window`: columns of a terminal, where a line stands under the names.
pub fn schema(a: &Archive, files: &[u32], header: Option<bool>, js: bool, window: Option<usize>, most: Option<usize>, l: &Limits, o: &mut dyn Write) -> Result<Vec<String>> {
    let step = files.len().div_ceil(FILES).max(1); let some: Vec<u32> = files.iter().step_by(step).copied().collect();
    let class = |f: u32| { let e = &a.index.entries[f as usize]; let Entries::File(c) = e.kind else { return None }; query::form(a.index.path(e), c) };
    let look = |f: u32, x: &[u8], cut: bool| look(x, cut, class(f), header, query::tabs(a.index.path(&a.index.entries[f as usize])));
    let mut groups: Vec<Seen> = vec![]; let mut of: HashMap<Vec<String>, usize> = HashMap::new(); 
    // a quarter of the memory is for the groups, if that leaves enough for the search
    let first = begins(a, &some, BYTES); let less = l.without(Held::Quarter); let (less, space) = if walk::fits(a, first.clone(), &less, room(BYTES)).is_ok() { (less, Held::Quarter.of(l.memory)) } else { (*l, 4 << 20) }; let (mut held, mut dropped) = (0, 0u64);
    let mut add = |f: u32, s: Seen| {
        let size = a.index.entries[f as usize].size;
        let mut key: Vec<String> = s.columns.iter().map(|c| c.name.clone()).collect(); if s.kind == "json" { key.sort_unstable() } key.push(s.kind.into());
        if !of.contains_key(&key) { let n: usize = key.iter().map(|k| k.len() * 2 + 400).sum(); if held + n > space { dropped += 1; return } held += n } // a name twice, and three examples
        let i = *of.entry(key).or_insert_with(|| { groups.push(Seen { example: f, files: 0, rows: 0, columns: s.columns.iter().map(|c| Column { name: c.name.clone(), ..Default::default() }).collect(), ..s.clone() }); let g = groups.last_mut().unwrap(); g.shapes.clear(); groups.len() - 1 });
        let g = &mut groups[i]; g.files += 1; g.rows += s.rows; g.bytes += size; g.more |= s.more;
        for (i, c) in s.columns.iter().enumerate() { let x = if s.kind == "json" { g.columns.iter_mut().find(|x| x.name == c.name) } else { g.columns.get_mut(i) }; if let Some(x) = x { x.join(c.clone()) } } // a table can have a name twice
        for (k, (n, x)) in &s.shapes { if let Some(y) = g.shapes.get_mut(k) { y.0 += n } else if g.shapes.len() < 100_000 && held < space { held += k.len() + x.len() + 150; g.shapes.insert(k.clone(), (*n, x.clone())); } }
    };
    let (mut later, mut sum, mut long) = (vec![], 0u64, vec![]); let much = (l.memory / 32).clamp(1 << 20, 16 << 20);
    let mut notes = starts(a, first, BYTES, &less, &look, &mut |f, s| if !s.long { add(f, s) } else { sum += a.index.entries[f as usize].size.min(much as u64); if sum <= AGAIN { later.push(f) } else { long.push(f) } })?;
    let second = begins(a, &later, much);
    if walk::fits(a, second.clone(), &less, room(much)).is_err() { long.append(&mut later) } // too little memory for them
    else if !later.is_empty() { for n in starts(a, second, much, &less, &look, &mut |f, s| if s.long { long.push(f) } else { add(f, s) })? { if !notes.contains(&n) { notes.push(n) } } }
    groups.sort_by_key(|g| std::cmp::Reverse((g.kind != "text", g.files, g.bytes))); let total = groups.len(); if let Some(m) = most { groups.truncate(m) }
    let mut b = vec![]; let mut hidden = 0; let blank = |c: char| c.is_control() || window.is_some() && harmful(c); // one line for each; a pipe gets all else as it is
    for (i, g) in groups.iter().enumerate() {
        let path = a.index.path(&a.index.entries[g.example as usize]); let text = g.kind == "text";
        let mut shapes: Vec<_> = g.shapes.iter().collect(); shapes.sort_unstable_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0))); let kinds = shapes.len(); if let Some(m) = most { shapes.truncate(m) } hidden += kinds - shapes.len();
        if js {
            let start = |b: &mut Vec<u8>| { let mut j = Obj::new(b); j.num("group", i as u64 + 1).str("kind", g.kind.as_bytes()).num("files", g.files).str("example_file", path).num("rows_read", g.rows); };
            for c in &g.columns { start(&mut b); b.push(b','); let mut t = vec![]; { let mut j = Obj::new(&mut t); j.str("column", c.name.as_bytes()).raw("types", &format!("[{}]", c.types().iter().map(|&t| format!("\"{}\"", if t == "true/false" { "boolean" } else { t })).collect::<Vec<_>>().join(","))).num("with_value", c.some);
                let e = j.key(b"examples"); e.push(b'['); for (i, x) in c.examples.iter().enumerate() { if i > 0 { e.push(b',') } out::string(e, x) } e.push(b']'); j.line() } b.extend_from_slice(&t[1..]) }
            for (s, (n, x)) in shapes { start(&mut b); b.push(b','); let mut t = vec![]; { let mut j = Obj::new(&mut t); j.str("shape", template(s).as_bytes()).num("lines", *n).str("example", x); j.line() } b.extend_from_slice(&t[1..]) }
            continue;
        }
        if i > 0 { b.push(b'\n') }
        let _ = write!(b, "{}: {} file{}, {}, e.g. ", g.kind, g.files, if g.files == 1 { "" } else { "s" }, show(g.bytes)); b.extend_from_slice(&printable(path, window.is_some())); b.push(b'\n');
        if text {
            let rule = window.is_some(); let head = format!("shape of the line, as --parse takes it ({} in {} read)", count(kinds as u64, "shape"), count(g.rows as u64, "line")); let _ = writeln!(b, "  {:>7}  {head}", "lines"); if rule { let _ = writeln!(b, "  {0:->7}  {0:-<1$}", "", head.len()); }
            for (s, (n, _)) in shapes { let t = template(s); let t = String::from_utf8_lossy(&printable(t.as_bytes(), window.is_some())).into_owned(); let (x, y) = out::window(t.as_bytes(), 0, 300); let _ = writeln!(b, "  {n:>7}  {}{}", &t[x..y], if y < t.len() { " ..." } else { "" }); }
        } else {
            let w = g.columns.iter().map(|c| c.name.chars().count()).max().unwrap_or(6).clamp(6, 50); let head = format!("examples ({} read)", count(g.rows as u64, "row")); let head = if window.is_some_and(|x| w + 28 + head.len() > x) { "examples" } else { &head }; let rule = window.is_some();
            let gap = if rule { "  " } else { " " }; let _ = writeln!(b, "  {:w$}  {:<14}{gap}{:>6}  {head}", "column", "type", "filled"); if rule { let _ = writeln!(b, "  {0:-<w$}  {0:-<14}  {0:->6}  {0:-<1$}", "", head.len()); }
            for c in &g.columns {
                let filled = if c.some == g.rows { "100%".into() } else if c.some * 100 < g.rows { "<1%".to_string() } else { format!("{}%", (c.some * 100 / g.rows.max(1)).min(99)) };
                let _ = write!(b, "  {:w$}  {:<14}{gap}{filled:>6}  ", c.name.replace(blank, " "), if c.some == 0 { "always empty".into() } else { c.types().join(" or ") });
                for (i, x) in c.examples.iter().enumerate() { if i > 0 { b.extend_from_slice(b" | ") } b.extend(String::from_utf8_lossy(x).chars().map(|c| if blank(c) { ' ' } else { c }).collect::<String>().bytes()) } b.push(b'\n');
            }
        }
    }
    o.write_all(&b)?; o.flush()?;
    if step > 1 { notes.push(format!("looked at {} of {} files", some.len(), files.len())) }
    if let Some(&f) = long.iter().min() { notes.push(format!("{} with a JSON value that is too long to look at, so {} not shown{} {}", if long.len() == 1 { "1 file begins".into() } else { format!("{} files begin", long.len()) }, if long.len() == 1 { "it is" } else { "they are" }, if long.len() == 1 { ":" } else { ", the first is" }, String::from_utf8_lossy(a.index.path(&a.index.entries[f as usize])))) }
    if let Some(g) = groups.iter().find(|g| g.more) { notes.push(format!("only the first {COLUMNS} columns are shown of {}{}; query can use the others too", String::from_utf8_lossy(a.index.path(&a.index.entries[g.example as usize])), if g.files > 1 || groups.iter().filter(|g| g.more).count() > 1 { " and files like it" } else { "" })) }
    if dropped > 0 { notes.push(format!("{dropped} files with other columns are not shown, for want of memory: give a larger --memory, or name fewer files")) }
    if hidden > 0 { notes.push(format!("{hidden} rarer shapes of lines are not shown; --all shows them")) }
    if groups.len() < total { notes.push(format!("showed {} of {total} groups of files; --all shows every group, a name or '*.csv' narrows it down", groups.len())) }
    Ok(notes)
}
