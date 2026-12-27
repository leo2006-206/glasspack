//! `--where`: comparisons joined by and, or, not and parentheses. Left of the operator is a column, right of it a value.
use super::value::*;
use crate::util::*;

/// A column: one of the data's (its number in `Names`), or one that every row has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Col { Data(usize), File, Line, Text }
#[derive(Debug)]
pub enum Expr { All(Vec<Expr>), Any(Vec<Expr>), Not(Box<Expr>), Leaf(Col, Test) }

/// The data columns a query uses. The second: words without quotes that a condition compares with, which may be meant as columns; true: by `<` and the like.
#[derive(Default, Debug)]
pub struct Names(pub Vec<String>, pub Vec<(String, bool)>);
impl Names {
    pub fn col(&mut self, s: &str) -> Result<Col> {
        Ok(match s { "_file" => Col::File, "_line" => Col::Line, "_text" => Col::Text, _ => {
            let s = s.strip_prefix('.').unwrap_or(s); // as jq writes it
            if s.is_empty() { return Err(Error::new("column", "empty column name")) } self.data(s)?
        } })
    }
    /// The same for what is a column of the data, whatever it is called.
    pub fn data(&mut self, s: &str) -> Result<Col> {
        let i = self.0.iter().position(|n| n == s).unwrap_or_else(|| { self.0.push(s.to_string()); self.0.len() - 1 });
        if i >= 64 { return Err(Error::new("column", "a query can use at most 64 columns").fix("without --select every column comes")) }
        Ok(Col::Data(i))
    }
}

/// `--sort`: a column, with `desc` or `asc` after it or `-` before it. A name that ends in such a word, or begins with `-`, stands in quotes.
pub fn order(s: &str) -> Result<(String, bool)> {
    let t = s.trim(); let word = t.rsplit_once(char::is_whitespace).map(|(a, b)| (a.trim_end(), b.to_ascii_lowercase()));
    let (n, down) = match &word { Some((a, w)) if matches!(&w[..], "desc" | "descending") => (*a, true), Some((a, w)) if matches!(&w[..], "asc" | "ascending") => (*a, false), _ => match t.strip_prefix('-') { Some(r) => (r, true), None => (t, false) } };
    match &list(n)?[..] { [n] => Ok((n.clone(), down)), _ => Err(Error::new("column", "--sort takes one column").fix("e.g. --sort ms, or --sort 'ms desc'")) }
}
/// The names in `--select`: between commas. A name that has a comma in it stands in quotes, doubled inside, or in backticks.
pub fn list(s: &str) -> Result<Vec<String>> {
    let bad = || Error::new("column", format!("cannot read the quotes in '{s}'")).fix("write a name with a comma in it like: id, \"size, MB\"");
    let (mut v, mut r) = (vec![], s);
    loop {
        r = r.trim_start();
        let Some(q) = r.chars().next().filter(|c| matches!(c, '"' | '`' | '\'')) else { match r.split_once(',') { Some((n, rest)) => { v.push(n.trim().to_string()); r = rest; continue } None => { v.push(r.trim().to_string()); return Ok(v) } } };
        let mut n = String::new(); r = &r[1..];
        loop { let k = r.find(q).ok_or_else(bad)?; n.push_str(&r[..k]); r = &r[k + 1..]; if let Some(x) = r.strip_prefix(q) { n.push(q); r = x } else { break } }
        v.push(n); r = r.trim_start(); if r.is_empty() { return Ok(v) } r = r.strip_prefix(',').ok_or_else(bad)?;
    }
}

impl Expr {
    pub fn eval(&self, leaf: &mut dyn FnMut(Col, &Test) -> u8) -> u8 {
        match self {
            Expr::Leaf(c, t) => leaf(*c, t),
            Expr::Not(e) => not(e.eval(leaf)),
            Expr::All(v) => { let mut r = YES; for e in v { match e.eval(leaf) { NO => return NO, UNKNOWN => r = UNKNOWN, _ => {} } } r }
            Expr::Any(v) => { let mut r = NO; for e in v { match e.eval(leaf) { YES => return YES, UNKNOWN => r = UNKNOWN, _ => {} } } r }
        }
    }
    pub fn any(&self, f: &mut dyn FnMut(&Expr) -> bool) -> bool { f(self) || match self { Expr::All(v) | Expr::Any(v) => v.iter().any(|e| e.any(f)), Expr::Not(e) => e.any(f), _ => false } }
}
pub fn not(x: u8) -> u8 { [YES, NO, UNKNOWN][x as usize] }

#[derive(Clone, PartialEq, Debug)]
enum Tok { Word(String), Quoted(String), Op(&'static str), End }
fn tokens(s: &str) -> Result<Vec<(Tok, usize)>> {
    let b = s.as_bytes(); let (mut v, mut i) = (vec![], 0);
    while i < b.len() {
        let at = i; let c = b[i];
        if c.is_ascii_whitespace() { i += 1; continue }
        if matches!(c, b'\'' | b'"' | b'`') {
            let mut t = vec![]; i += 1;
            loop { match b.get(i) {
                None => return Err(Error::new("where", format!("the quote at position {} is not closed", at + 1))),
                Some(&x) if x == c && b.get(i + 1) == Some(&c) => { t.push(c); i += 2 }
                Some(&x) if x == c => { i += 1; break }
                // the last quote of all closes, also after a backslash: 'C:\logs\'
                Some(b'\\') if b.get(i + 1) == Some(&c) && b[i + 2..].contains(&c) => { t.push(c); i += 2 }
                Some(&x) => { t.push(x); i += 1 }
            } }
            v.push((Tok::Quoted(String::from_utf8(t).unwrap_or_default()), at)); continue;
        }
        if let Some(o) = ["==", "!=", "<>", "<=", ">=", "!~", "&&", "||", "=", "<", ">", "~", "(", ")", ",", "!"].iter().find(|o| s[i..].starts_with(**o)) { i += o.len(); v.push((Tok::Op(o), at)); continue }
        while i < b.len() && !b[i].is_ascii_whitespace() && !b"'\"`=<>~(),!".contains(&b[i]) && !s.as_bytes()[i..].starts_with(b"&&") && !s.as_bytes()[i..].starts_with(b"||") { i += 1 }
        v.push((Tok::Word(s[at..i].to_string()), at));
    }
    v.push((Tok::End, b.len())); Ok(v)
}

/// Most parentheses and `not`s inside each other: each takes some of the stack.
const MAX_DEPTH: usize = 200;
struct Parser<'a> { t: Vec<(Tok, usize)>, i: usize, depth: usize, names: &'a mut Names }
pub fn parse(s: &str, names: &mut Names) -> Result<Expr> {
    let mut p = Parser { t: tokens(s)?, i: 0, depth: 0, names }; let e = p.any()?;
    if p.t[p.i].0 != Tok::End { return Err(p.wrong("'and' or 'or'")) } Ok(e)
}
impl Parser<'_> {
    fn wrong(&self, want: &str) -> Error {
        let (t, at) = &self.t[self.i]; let got = match t { Tok::End => "the end".to_string(), Tok::Word(w) | Tok::Quoted(w) => format!("'{w}'"), Tok::Op(o) => format!("'{o}'") };
        Error::new("where", format!("expected {want} at position {}, found {got}", at + 1)).fix("write it like: status >= 500 and (host = 'om2' or path ~ '^/api') and user is not null")
    }
    fn word(&mut self, w: &str) -> bool { let ok = matches!(&self.t[self.i].0, Tok::Word(x) if x.eq_ignore_ascii_case(w)); self.i += ok as usize; ok }
    fn op(&mut self, o: &[&str]) -> Option<&'static str> { if let Tok::Op(x) = self.t[self.i].0 { if o.contains(&x) { self.i += 1; return Some(x) } } None }
    fn any(&mut self) -> Result<Expr> { let mut v = vec![self.all()?]; while self.word("or") || self.op(&["||"]).is_some() { v.push(self.all()?) } Ok(if v.len() == 1 { v.pop().unwrap() } else { Expr::Any(v) }) }
    fn all(&mut self) -> Result<Expr> { let mut v = vec![self.one()?]; while self.word("and") || self.op(&["&&"]).is_some() { v.push(self.one()?) } Ok(if v.len() == 1 { v.pop().unwrap() } else { Expr::All(v) }) }
    fn one(&mut self) -> Result<Expr> {
        if self.depth == MAX_DEPTH { return Err(Error::new("where", format!("more than {MAX_DEPTH} parentheses or 'not' inside each other"))) }
        self.depth += 1; let r = self.simple(); self.depth -= 1; r
    }
    fn simple(&mut self) -> Result<Expr> {
        if self.word("not") || self.op(&["!"]).is_some() { return Ok(Expr::Not(Box::new(self.one()?))) }
        if self.op(&["("]).is_some() { let e = self.any()?; if self.op(&[")"]).is_none() { return Err(self.wrong("')'")) } return Ok(e) }
        let c = match &self.t[self.i].0 { Tok::Word(w) | Tok::Quoted(w) => { let w = w.clone(); self.i += 1; self.names.col(&w)? } _ => return Err(self.wrong("a column name")) };
        if self.word("is") { let n = self.word("not"); if !self.word("null") { return Err(self.wrong("'null'")) } return Ok(Expr::Leaf(c, Test::Null(!n))) }
        let neg = self.word("not");
        if self.word("in") {
            if self.op(&["("]).is_none() { return Err(self.wrong("'('")) }
            let mut v = vec![]; loop { v.push(Expr::Leaf(c, self.compare(Cmp::Eq)?)); if self.op(&[","]).is_none() { break } }
            if self.op(&[")"]).is_none() { return Err(self.wrong("')' or ','")) }
            return Ok(if neg { Expr::Not(Box::new(Expr::Any(v))) } else { Expr::Any(v) });
        }
        if self.word("between") {
            let a = self.compare(Cmp::Ge)?; if !self.word("and") { return Err(self.wrong("'and'")) } let e = Expr::All(vec![Expr::Leaf(c, a), Expr::Leaf(c, self.compare(Cmp::Le)?)]);
            return Ok(if neg { Expr::Not(Box::new(e)) } else { e });
        }
        if self.word("contains") { let x = self.text()?; return self.regex(c, &regex::escape(&x), !neg) }
        if self.word("like") {
            let x = self.text()?; let mut r = String::from("(?s)^");
            for ch in x.chars() { match ch { '%' => r.push_str(".*"), '_' => r.push('.'), _ => r.push_str(&regex::escape(ch.encode_utf8(&mut [0; 4]))) } } r.push('$');
            return Ok(Expr::Leaf(c, Test::Like(regex::Regex::new(&r).map_err(|e| Error::new("where", format!("bad pattern: {e}")))?, !neg)));
        }
        if neg { return Err(self.wrong("'in', 'like', 'contains' or 'between'")) }
        let Some(o) = self.op(&["=", "==", "!=", "<>", "<", "<=", ">", ">=", "~", "!~"]) else {
            let mut e = self.wrong("an operator (= != < <= > >= ~ !~ in like contains between is)");
            // `order id > 5`: more likely a name with a space than a forgotten operator
            if let (Tok::Word(a), Tok::Word(b), Tok::Op(_)) = (&self.t[self.i - 1].0, &self.t[self.i].0, &self.t.get(self.i + 1).map_or(&Tok::End, |t| &t.0)) { e = e.fix(format!("a column with a space in its name stands in quotes: \"{a} {b}\"")) }
            return Err(e)
        };
        let cmp = match o { "=" | "==" => Cmp::Eq, "!=" | "<>" => Cmp::Ne, "<" => Cmp::Lt, "<=" => Cmp::Le, ">" => Cmp::Gt, ">=" => Cmp::Ge, _ => { let x = self.text()?; return self.regex(c, &x, o == "~") } };
        Ok(Expr::Leaf(c, self.compare(cmp)?))
    }
    fn regex(&self, c: Col, x: &str, want: bool) -> Result<Expr> { Ok(Expr::Leaf(c, Test::Match(regex::bytes::Regex::new(x).map_err(|e| Error::new("where", format!("bad expression: {e}")))?, want))) }
    fn text(&mut self) -> Result<String> { match &self.t[self.i].0 { Tok::Word(w) | Tok::Quoted(w) => { let w = w.clone(); self.i += 1; Ok(w) } _ => Err(self.wrong("a value")) } }
    fn compare(&mut self, c: Cmp) -> Result<Test> {
        let quoted = matches!(self.t[self.i].0, Tok::Quoted(_)); let x = self.text()?;
        // '400' in quotes is text for = and !=, but as text 45 would be more than '400', which nobody means
        let exact = matches!(c, Cmp::Eq | Cmp::Ne); if let Some(n) = Num::parse(x.as_bytes()).filter(|_| !(quoted && exact)) { return Ok(Test::Num(c, n.short(), x.into_bytes())) }
        if quoted { return Ok(Test::Text(c, x.into_bytes())) }
        let end = x.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        if !exact && end.is_empty() { self.i -= 1; return Err(Error::new("where", format!("'{x}' is not a number")).fix(format!("write '{x}' in quotes to compare text"))) }
        if !exact && end.len() < x.len() && end.bytes().all(|c| c.is_ascii_alphabetic()) { self.i -= 1; return Err(Error::new("where", format!("'{x}' is not a number")).fix(format!("write {} to compare numbers, or '{x}' in quotes to compare text", &x[..x.len() - end.len()]))) }
        let l = x.to_ascii_lowercase();
        if l == "null" { self.i -= 1; return Err(Error::new("where", "nothing equals null").fix("write: COLUMN is null, or COLUMN is not null")) }
        if (l == "true" || l == "false") && matches!(c, Cmp::Eq | Cmp::Ne) { return Ok(Test::Bool(c, l == "true")) }
        self.names.1.push((x.clone(), !exact));
        Ok(Test::Text(c, x.into_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(w: &str, row: &[(&str, Val)]) -> u8 {
        let mut n = Names::default(); let e = parse(w, &mut n).unwrap_or_else(|e| panic!("{w}: {e}"));
        e.eval(&mut |c, t| match c { Col::Data(i) => t.on(row.iter().find(|r| r.0 == n.0[i]).map_or((Kind::None, b""), |r| r.1)), _ => UNKNOWN })
    }
    #[test] fn conditions() {
        let r: &[(&str, Val)] = &[("ms", (Kind::Bare, b"31.50")), ("host", (Kind::Text, b"om2")), ("n", (Kind::Text, b"0500")), ("ok", (Kind::Bare, b"true")), ("a.b", (Kind::Text, b"it's"))];
        for w in ["ms > 31", "ms = 31.5", "ms == 3.15e1", "ms<32 and ms>=31.5", "host = om2", "host='om2'", "n = 500", "n != '500'", "ok = true", "ok != false", "a.b = 'it''s'", "a.b = \"it's\"", "host in (rs1, om2)", "host not in ('x')",
            "x is null", "ms is not null", "not (ms < 3)", "ms < 3 or host ~ '^om\\d'", "host !~ rs", "host like 'o%2'", "host contains m", "NOT host = rs1 AND .ms > 1", "host != 5", "ms>3&&host=om2", "!(ms<3)", "ms < '100'", "ms between 31 and 32 and host = om2", "ms not between 1 and 2", "ms > \"4\"", "host > 'om1'", "host between \"om\" and \"on\"", "x = ''", "ms != ''", "not host = ''"] { assert_eq!(t(w, r), YES, "{w}") }
        for w in ["ms > 31.5", "host = 'om'", "n = '500'", "ok = false", "ms is null", "host like 'o%1'", "ms > '100'", "x != ''", "ms = ''"] { assert_eq!(t(w, r), NO, "{w}") }
        for w in ["x = 1", "x != 1", "not x = 1", "x ~ 'a'", "x > 1 and ms > 1", "x > 1 or ms > 99", "host > 5", "not host > 5"] { assert_eq!(t(w, r), UNKNOWN, "{w}") }
        for w in ["", "ms", "ms >", "ms > 1 host = 2", "(ms > 1", "ms = 'x", "ms = null", "= 1", "ms is 5", "ms ~ '('", "ms not 5", "ms > 400ms", "ms between 1 or 2"] { assert!(parse(w, &mut Names::default()).is_err(), "{w}") }
    }
    #[test] fn numbers() {
        let c = |a: &str, b: &str| { let e = compare(a.as_bytes(), b.as_bytes()); if let Some(x) = Num::parse(a.as_bytes()).unwrap().cmp(Num::parse(b.as_bytes()).unwrap()) { assert_eq!(x, e, "{a} {b}") } e as i8 };
        assert_eq!(c("9007199254740993", "9007199254740992"), 1); assert_eq!(c("1.0", "1"), 0); assert_eq!(c("-0.1", "0"), -1); assert_eq!(c("1e3", "1000"), 0); assert_eq!(c("123456789012345678901234567890123", "1"), 1); assert_eq!(c(" .5 ", "0.50"), 0); assert_eq!(c("11111111111111111111111111111116", "11111111111111111111111111111119"), -1); assert_eq!(c("-1e40", "-1e41"), 1); assert_eq!(c("7e-2", "0.07"), 0); assert_eq!(c("0e5", "-0.0"), 0); assert_eq!(c("1.5e+3", "1500"), 0); assert_eq!(c("1e99999999999999999999", "1e400"), 1); assert_eq!(c("-1", "1e-99"), -1);
        for x in ["", "-", ".", "1.2.3", "1x", "e5", "1e", "1e+", "1e5x", "1e1.5", "nan", "0x10", "1 2"] { assert!(Num::parse(x.as_bytes()).is_none(), "{x}") }
    }
}
