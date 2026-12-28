//! What the two reviews of 2026-12-26 found. `GLASS_BIN=/path/to/other/glass` runs them
//! on another build: on the one before, each fails.
#![cfg_attr(not(target_os = "linux"), allow(unused))] // what only tests for other systems need
use std::{ffi::{OsStr, OsString}, fs, path::{Path, PathBuf}, process::{Output, Stdio}};

mod sys;
use sys::Command;
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("review2-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd<S: AsRef<OsStr>>(&self, a: &[S]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run<S: AsRef<OsStr>>(&self, a: &[S]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { self.both(a).0 }
    /// What it prints, and what it says beside that.
    fn both(&self, a: &[&str]) -> (String, String) { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); (text(&o.stdout), text(&o.stderr)) }
    /// A query that finds no rows ends with 1, as grep does.
    fn none(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(1), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// The same as `both` for a query, which may find nothing.
    fn asked(&self, a: &[&str]) -> (String, String) { let o = self.run(a); assert!(matches!(o.status.code(), Some(0 | 1)), "{a:?} {}", text(&o.stderr)); (text(&o.stdout), text(&o.stderr)) }
    /// Fails with exit code 2 and this code; returns what it says.
    fn err(&self, a: &[&str], code: &str) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {} {e}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
    /// The same on a terminal.
    #[cfg(unix)] fn screen(&self, line: &str) -> String { let c = self.cmd::<&str>(&[]); let exe = c.get_program().to_str().unwrap().to_string(); text(&sys::script(&line.replace("glass ", &format!("'{exe}' "))).current_dir(&self.0).stdin(Stdio::null()).output().unwrap().stdout) }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
use sys::clean;
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
const MARK: &str = "\u{feff}";

/// As JSON every row repeats all names, so a wide table took many times `--memory`. Past some size rows are made only when they are printed: they must be the same rows.
#[test] fn json_of_a_wide_table() {
    let t = Dir::new("wide"); let names: Vec<String> = (0..400).map(|i| format!("question_{i:03}_answer")).collect(); let mut s = format!("id,{}\n", names.join(",")); let mut quoted = s.clone();
    for i in 0..30_000usize { for (o, q) in [(&mut s, ""), (&mut quoted, "\"")] { *o += &format!("{i}"); for k in 0..400 { *o += ","; if k == i * 7 % 400 { *o += &format!("{q}{}{q}", i % 6) } } *o += "\n" } }
    t.put("d/plain.csv", &s); t.put("d/quoted.csv", &quoted); t.ok(&["pack", "d"]);
    for f in ["plain.csv", "quoted.csv"] {
        let want = |i: usize| { let mut w = format!("{{\"id\":{i}"); for (k, n) in names.iter().enumerate() { w += &format!(",\"{n}\":"); if k == i * 7 % 400 { w += &(i % 6).to_string() } else { w += "null" } } w + "}" };
        let o = t.cmd(&["query", "d.glass", f, "--json", "-j", "4", "--memory", "300M"]).env("GLASS_STATS", "1").output().unwrap(); let e = text(&o.stderr); let mb = e.lines().rev().find_map(|l| l.strip_prefix("peak ")).unwrap().split_whitespace().next().unwrap().parse::<f64>().unwrap() / 1024.;
        assert!(mb > 1. && mb < 300., "{f}: {mb} MB under 300"); let mut n = 0; for (i, l) in text(&o.stdout).lines().enumerate() { assert!(l == want(i), "{f} {i}"); n += 1 } assert_eq!(n, 30_000);
    }
    // with chosen columns, sorted and counted, by a condition, and with places for the file and the line: each column many times makes it long enough
    let sel = |c: &str| vec![c; 200].join(","); let long = format!("_line,id,{},_file", sel("question_007_answer"));
    let o = t.ok(&["query", "d.glass", "plain.csv", "--json", "--select", &long, "--where", "id >= 5"]); let l: Vec<&str> = o.lines().collect(); assert_eq!(l.len(), 29_995);
    for i in [5usize, 401, 29_999] { let v = if i * 7 % 400 == 7 { (i % 6).to_string() } else { "null".into() }; assert!(l[i - 5].starts_with(&format!("{{\"_line\":{},\"id\":{i},\"question_007_answer\":{v},", i + 2)) && l[i - 5].ends_with(&format!(":{v},\"_file\":\"plain.csv\"}}")), "{i}: {:.90}", l[i - 5]) }
    let o = t.ok(&["query", "d.glass", "plain.csv", "--json", "--sort", "id desc", "-m", "2"]); assert!(o.starts_with("{\"id\":29999,") && o.lines().nth(1).unwrap().starts_with("{\"id\":29998,"));
}
/// `grep` takes the end of a line in Windows files for text, but `{name}` is one word.
#[test] fn parse_windows_lines() {
    let t = Dir::new("cr"); t.put("d/a.log", "took 5 ms on om1\r\ntook 7 ms on om2\r\nthe end \r\n"); t.ok(&["pack", "d"]); let q = |a: &[&str]| t.ok(&[&["query", "d.glass", "--parse"], a].concat());
    assert_eq!(q(&["took {ms} ms on {host}", "--json"]), "{\"ms\":5,\"host\":\"om1\"}\n{\"ms\":7,\"host\":\"om2\"}\n"); assert_eq!(q(&["took {ms} ms on {host}", "--where", "host = om2", "--count"]), "1\n");
    assert_eq!(q(&["took {ms} ms on {host}", "--select", "_text"]), "_text\n\"took 5 ms on om1\r\"\n\"took 7 ms on om2\r\"\n"); assert_eq!(q(&["took {ms} ms on {host}"]), "ms,host\n5,om1\n7,om2\n"); assert_eq!(q(&["took {}"]), "took 5 ms on om1\r\ntook 7 ms on om2\r\n"); // whole lines as they are
    assert_eq!(q(&["on (?P<h>.*)$", "--json"]), "{\"h\":\"om1\"}\n{\"h\":\"om2\"}\n"); assert_eq!(q(&["(?P<h>\\w+)\\r", "--select", "h"]), "h\nom1\nom2\n"); assert_eq!(t.none(&["query", "d.glass", "--parse", "the end {x}", "--count"]), "0\n");
}
/// What `schema` prints is given to `--parse`: also if the lines themselves have braces.
#[test] fn shapes_with_braces() {
    let t = Dir::new("braces"); let kinds = ["GET /users/{id}/posts/{id} took 5 ms", "x{} is 5", "(?P<a>b) 5", "only {name}", "at {5} and \"7\" of {5a}", "plain 5 text", "v {5}{6}"];
    for (i, k) in kinds.iter().enumerate() { t.put(&format!("d{i}/a.log"), format!("{k}\n{k}\n")); let (d, a) = (format!("d{i}"), format!("d{i}.glass")); t.ok(&["pack", &d]);
        let s = t.ok(&["schema", &a, "--json"]); let s = s.split("\"shape\":\"").nth(1).unwrap().split("\",\"lines\"").next().unwrap().replace("\\\"", "\"").replace("\\\\", "\\"); assert_eq!(t.ok(&["query", &a, "--parse", &s, "--count"]), "2\n", "{k}: {s}"); assert_eq!(s.contains("(?P<v1>"), !matches!(i, 4 | 5 | 6), "{k}: {s}") }
    assert_eq!(t.ok(&["query", "d0.glass", "--parse", r"/posts/\{id\} took (?P<ms>\S+) ms", "--json", "-m", "1"]), "{\"ms\":5}\n");
}
/// An archive that was made by hand: its index says 6 lines of a file with 5. `query` panicked, `verify` said ok.
#[test] fn more_lines_than_there_are() {
    let t = Dir::new("lines"); let b64 = "iXRmcw0KAwoBAgADKUciigEAACi1L/0gRwUBAMAtAQUsAQEAAQAIYTt4LGIsYwpJLkkuSS4CAOBstDotKLUv/SCKzQAAUAABAAIAAQAOuQMFAPUiXxAgJnPBQUKACAQEAQH9AwABAQAAAQEFAAUFdC5jc3YAAQEDAAICtAMAAgLZAgAFBay1+rINAAQEjjdJMgAEBIYT5qsAAQEAAAABAS4AAA0NCFbZAgNmP5KNQ7muswAICAQGenN0ZDo5AF4AAAAAAAAAYAAAAAAAAAA0AAAAAAAAAN8xY3h3YFxpdGZzLWVuZAo=";
    let of = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|&x| x == c).unwrap_or(0) as u32; let end = b64.trim_end_matches('=').len() * 3 / 4;
    let mut b: Vec<u8> = b64.as_bytes().chunks(4).flat_map(|c| (c.iter().fold(0, |x, &c| x << 6 | of(c)) << 8).to_be_bytes().into_iter().take(3).collect::<Vec<u8>>()).collect(); b.truncate(end); t.put("h.glass", b);
    t.err(&["query", "h.glass"], "damaged"); t.err(&["verify", "h.glass"], "damaged"); t.put("d/t.csv", t.run(&["cat", "h.glass"]).stdout); t.err(&["verify", "h.glass", "d"], "damaged");
}
/// Only the first mark of a file is none of its text.
#[test] fn two_byte_order_marks() {
    let t = Dir::new("marks"); t.put("d/a.log", format!("{MARK}{MARK}one\ntwo\n")); t.put("d/a.csv", format!("{MARK}{MARK}a,b\n1,2\n")); t.put("d/b.csv", format!("{MARK}{MARK}5,b\n1,2\n")); t.ok(&["pack", "d"]);
    assert_eq!(t.ok(&["grep", "one", "d.glass"]), format!("a.log:1:{MARK}one\n")); assert_eq!(t.ok(&["grep", "two", "d.glass", "-B", "1"]), format!("a.log-1-{MARK}one\na.log:2:two\n")); assert_eq!(t.ok(&["grep", "one", "d.glass", "-c"]), "a.log:1\n");
    for p in [&[][..], &["--plain"]] { assert_eq!(t.ok(&[&["query", "d.glass", "a.log", "--parse", "{x}", "--json", "-m", "1"], p].concat()), format!("{{\"x\":\"{MARK}one\"}}\n")); assert_eq!(t.ok(&[&["query", "d.glass", "b.csv", "--json", "--header", "no", "-m", "1"], p].concat()), format!("{{\"c1\":\"{MARK}5\",\"c2\":\"b\"}}\n")) }
}
/// A name wins over a pattern, in every command: it is the file at the top, or the folder, and not everything of that name.
#[test] fn a_name_is_one_file() {
    let t = Dir::new("names"); for p in ["t.csv", "web/t.csv", "web/in/t.csv", "old/web/t.csv", "old/x.csv"] { t.put(&format!("d/{p}"), format!("ms\n{}\n", p.len())) } t.ok(&["pack", "d"]);
    let every = |g: &[&str], want: &[&str]| {
        let list = |s: String| { let mut v: Vec<String> = s.lines().map(|l| l.to_string()).collect(); v.sort(); v }; let with = |a: &[&str]| t.ok(&[a, g].concat()); let mut want: Vec<String> = want.iter().map(|s| s.to_string()).collect(); want.sort();
        assert_eq!(list(with(&["ls", "d.glass"])), want, "ls {g:?}"); assert_eq!(list(with(&["grep", "-l", "ms", "d.glass"])), want, "grep {g:?}"); let q = with(&["query", "d.glass", "--select", "_file"]); assert_eq!(list(q.strip_prefix("_file\n").unwrap().into()), want, "query {g:?}");
        assert!(with(&["schema", "d.glass"]).contains(&format!("csv: {} file", want.len())), "schema {g:?}"); let _ = fs::remove_dir_all(t.at("o")); t.ok(&[&["unpack", "d.glass"], g, &["-o", "o"]].concat()); assert_eq!(sys::files(&t.at("o")), want, "unpack {g:?}");
    };
    every(&["t.csv"], &["t.csv"]); every(&["/t.csv"], &["t.csv"]); every(&["./t.csv"], &["t.csv"]); every(&["web/t.csv"], &["web/t.csv"]); every(&["web"], &["web/t.csv", "web/in/t.csv"]); every(&["web/"], &["web/t.csv", "web/in/t.csv"]); every(&["web", "t.csv"], &["t.csv", "web/t.csv", "web/in/t.csv"]);
    every(&["**/t.csv"], &["t.csv", "web/t.csv", "web/in/t.csv", "old/web/t.csv"]); every(&["x.csv"], &["old/x.csv"]); every(&["in"], &["web/in/t.csv"]); every(&["t.csv", "o*"], &["t.csv", "old/web/t.csv", "old/x.csv"]); every(&["*.csv"], &["t.csv", "web/t.csv", "web/in/t.csv", "old/web/t.csv", "old/x.csv"]);
    every(&["t.csv/"], &["t.csv"]); assert_eq!(t.ok(&["query", "d.glass:t.csv", "--count"]), "1\n"); t.err(&["ls", "d.glass", "t.csv", "nope"], "no-match");
    // as `cat`, `wc` and `rm` do it
    assert_eq!(t.ok(&["wc", "--fast", "d.glass", "t.csv"]).split_whitespace().last(), Some("t.csv")); t.ok(&["rm", "d.glass", "web"]); every(&["web"], &["old/web/t.csv"]); assert_eq!(t.ok(&["ls", "d.glass", "t.csv"]), "t.csv\n");
}
/// Only Linux: other disks refuse such names
#[cfg(target_os = "linux")] #[test] fn names_that_are_not_utf8() {
    use std::os::unix::ffi::OsStringExt; let t = Dir::new("latin"); let name = OsString::from_vec(b"caf\xe9.txt".to_vec()); fs::create_dir(t.at("d")).unwrap(); fs::write(t.at("d").join(&name), "hello 5\n").unwrap(); t.put("d/b.txt", "hello 6\n"); t.ok(&["pack", "d"]); let n = &name[..];
    for a in [&["grep", "hello", "d.glass"][..], &["ls", "d.glass"], &["schema", "d.glass"], &["query", "--parse", "hello {n}", "d.glass"], &["unpack", "-o", "o", "d.glass"]] { let mut v: Vec<&OsStr> = a.iter().map(OsStr::new).collect(); v.push(n); let o = t.run(&v); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); assert!(!text(&o.stdout).contains("6\n") && !text(&o.stdout).contains("b.txt"), "{a:?}") }
    assert_eq!(fs::read_dir(t.at("o")).unwrap().count(), 1); let no = OsString::from_vec(b"x\xe9".to_vec()); let o = t.run(&[OsStr::new("ls"), OsStr::new("d.glass"), &no]); assert!(o.status.code() == Some(2) && text(&o.stderr).contains("no-match")); assert_eq!(t.run(&["ls", "d.glass", "caf?.txt"]).stdout, b"caf\xe9.txt\n");
}
#[test] fn an_empty_name() {
    let t = Dir::new("empty"); t.put("d/a", "x 1\n"); t.put("d/b", "x 2\n"); t.ok(&["pack", "d"]);
    for a in [&["grep", "x", "d.glass", ""][..], &["ls", "d.glass", ""], &["unpack", "d.glass", "", "-o", "o"], &["query", "d.glass", "a", "", "--parse", "x {n}"], &["schema", "d.glass", ""]] { t.err(a, "name"); } assert!(!t.at("o").exists());
}
/// `used < total` compared each number with the word, and every row was right.
#[test] fn a_column_against_a_column() {
    let t = Dir::new("columns"); t.put("d/u.csv", "name,used,total\na,5,100\nb,90,80\n"); t.put("d/x.log", "a b\n"); t.ok(&["pack", "d"]); let q = |w: &str| t.asked(&["query", "d.glass", "u.csv", "--where", w, "--select", "name"]);
    for w in ["used < total", "used>=total", "used between 1 and total", "not used < .total", "used < _line"] { assert!(t.err(&["query", "d.glass", "u.csv", "--where", w], "where").contains("in quotes"), "{w}") }
    let (o, e) = q("used = total"); assert!(o == "name\n" && e.contains("'total' was compared as text"), "{e}"); let (_, e) = q("used != total"); assert!(e.contains("'total' was compared")); let (_, e) = q("name in (a, used)"); assert!(e.contains("'used' was compared"));
    for w in ["used = 'total'", "name = a", "name in (a, b)", "name < 'b'", "name < b", "name between 'a' and 'b'", "used < '100'"] { let (_, e) = q(w); assert!(!e.contains("compared"), "{w} {e}") } assert_eq!(q("name < 'b'").0, "name\na\n");
    assert!(t.asked(&["query", "d.glass", "x.log", "--parse", "{l} {r}", "--where", "l = r"]).1.contains("'r' was compared")); t.err(&["query", "d.glass", "x.log", "--parse", "{l} {r}", "--where", "l > r"], "where");
    t.put("j/a.json", "[\n {\"used\": 5, \"of\": {\"all\": 100}},\n {\"used\": 90}]\n"); t.put("j/z.csv", "a,used\n1,2\n"); t.ok(&["pack", "j"]); t.err(&["query", "j.glass", "--where", "used < of.all"], "where"); assert!(t.both(&["query", "j.glass", "a.json", "--where", "used != of.all"]).1.contains("'of.all' was compared")); assert_eq!(t.both(&["query", "j.glass", "a.json", "--where", "used != off"]).1, "");
}
/// The advice for a second `pack` did not say what `--force` loses, and with `--delete-originals` it was an error.
#[test] fn what_force_loses() {
    let t = Dir::new("lost"); t.put("d/mon.log", "monday\n"); t.ok(&["pack", "d", "--delete-originals"]); assert!(!t.at("d").exists()); t.put("d/tue.log", "tuesday\n");
    let e = t.err(&["pack", "d", "--delete-originals"], "exists"); assert!(!e.contains("--force") && e.contains("glass add d.glass d/. --delete-originals   "), "{e}"); let e = t.err(&["pack", "d"], "exists"); assert!(e.contains("only the old one holds: --force"), "{e}");
    t.put("copy.glass", fs::read(t.at("d.glass")).unwrap()); let (_, e) = t.both(&["pack", "d", "--force"]); assert!(e.contains("mon.log was only in the archive that was replaced"), "{e}"); let (_, e) = t.both(&["pack", "d", "--force"]); assert_eq!(e, "");
    t.ok(&["add", "copy.glass", "d/.", "--delete-originals"]); assert_eq!(t.ok(&["ls", "copy.glass"]), "mon.log\ntue.log\n");
    t.put("a", "1\n"); t.put("b", "2\n"); let e = t.err(&["pack", "a", "b", "-o", "copy.glass", "--delete-originals"], "exists"); let c = e.split("new to it: glass ").nth(1).unwrap().split("   ").next().unwrap(); t.ok(&c.split(' ').collect::<Vec<_>>()); assert!(!t.at("a").exists() && !t.at("b").exists());
}
#[test] fn one_column_without_a_value() {
    let t = Dir::new("blank"); t.put("d/u.csv", "id,user\n1,ann\n2,\n3,\"\"\n4,\"b,c\"\n"); t.put("d/u.jsonl", "{\"user\":null}\n{\"id\":5}\n"); t.ok(&["pack", "d"]);
    for p in [&[][..], &["--plain"]] { let q = |a: &[&str]| t.ok(&[&["query", "d.glass"], a, p].concat()); assert_eq!(q(&["u.csv", "--select", "user"]), "user\nann\n\"\"\n\"\"\n\"b,c\"\n"); assert_eq!(q(&["u.jsonl", "--select", "user"]), "user\n\"\"\n\"\"\n"); assert_eq!(q(&["u.csv", "--select", "id,user", "--where", "id = 2"]), "id,user\n2,\n"); assert_eq!(q(&["u.csv", "--count-by", "user", "--sort", "user"]), "user,count\nann,1\n\"b,c\",1\n,2\n") }
    assert_eq!(t.ok(&["query", "d.glass", "u.csv", "--select", "user", "--where", "id = 2", "--format", "table"]).lines().count(), 3);
}
/// `"a"b` was `a`: text was lost without a word. Python and others make `ab` of it.
#[test] fn text_after_a_closing_quote() {
    let t = Dir::new("quote"); t.put("d/q.csv", "a,b\n\"6\"\" pipe\" long,1\n\"x\"y\"z,2\n\"in\" ,3\n\"end\"!\n"); t.ok(&["pack", "d"]);
    assert_eq!(t.ok(&["query", "d.glass", "--json"]), "{\"a\":\"6\\\" pipe long\",\"b\":1}\n{\"a\":\"xy\\\"z\",\"b\":2}\n{\"a\":\"in\",\"b\":3}\n{\"a\":\"end!\",\"b\":null}\n"); assert_eq!(t.ok(&["query", "d.glass", "--where", "a = 'in'", "--count"]), "1\n");
}
/// `9,50` is text to glasspack. That stays, but it is said.
#[test] fn numbers_with_a_comma() {
    let t = Dir::new("comma"); t.put("d/p.csv", "item;price\na;9,50\nb;10,50\nc;200,50\n"); t.put("d/q.csv", "item,price\na,\"1,234.50\"\nb,950\n"); t.put("d/r.csv", "item,note\na,\"Smith, John\"\nb,x\n"); t.ok(&["pack", "d"]); let said = |a: &[&str]| t.asked(&[&["query", "d.glass"], a].concat()).1;
    for p in [&[][..], &["--plain"]] { for a in [&["p.csv", "--where", "price > 10"][..], &["p.csv", "--sort", "price desc", "-m", "1"], &["q.csv", "--where", "price > 500"], &["q.csv", "--where", "not price > 500"]] { let e = said(&[a, p].concat()); assert!(e.contains("values of 'price' are written like") && !e.contains("upper and lower"), "{a:?} {e}") } }
    for a in [&["p.csv", "--where", "price = '9,50'"][..], &["p.csv", "--where", "item = a"], &["r.csv", "--sort", "note"], &["r.csv", "--where", "note > 5"], &["p.csv", "--count-by", "item"]] { let e = said(a); assert!(!e.contains("written like"), "{a:?} {e}") }
}
#[test] fn a_name_twice() {
    let t = Dir::new("twice"); t.put("d/t.csv", "id,name,name\n1,x,y\n"); t.ok(&["pack", "d"]); let said = |a: &[&str]| t.both(&[&["query", "d.glass"], a].concat()).1;
    assert!(said(&["--header", "yes", "--json"]).contains("several times in a row")); assert!(said(&["--header", "yes", "--select", "name"]).contains("the first of them")); for a in [&["--header", "yes"][..], &["--header", "yes", "--json", "--select", "id"], &["--header", "no", "--json"], &["--header", "yes", "--count"]] { assert!(!said(a).contains("several"), "{a:?}") }
}
#[test] fn a_header_without_rows() {
    let t = Dir::new("norows"); t.put("d/a.csv", "id,ms\n1,2\n"); t.put("d/b.csv", "id,ms\n3,4\n"); t.put("d/c.csv", "x,y\n3,4\n"); t.put("d/j.jsonl", "{\"ms\":1}\n"); t.ok(&["pack", "d"]); let q = |a: &[&str]| t.ok(&[&["query", "d.glass"], a].concat()); let none = |a: &[&str]| t.none(&[&["query", "d.glass"], a].concat());
    for more in [&[][..], &["--plain"], &["--sort", "ms"], &["--format", "csv"]] { assert_eq!(none(&[&["a.csv", "b.csv", "--where", "ms > 5"], more].concat()), "id,ms\n", "{more:?}") } assert_eq!(q(&["a.csv", "--skip", "9"]), "id,ms\n"); assert_eq!(none(&["a.csv", "--where", "ms > 5", "--format", "table"]).lines().next(), Some("id  ms"));
    assert_eq!(none(&["a.csv", "--where", "ms > 5", "--json"]), ""); assert_eq!(none(&["a.csv", "--where", "ms > 5", "--count"]), "0\n"); assert_eq!(q(&["a.csv", "c.csv", "--skip", "9"]), ""); assert_eq!(none(&["a.csv", "j.jsonl", "--where", "ms > 5"]), ""); assert_eq!(q(&["a.csv", "--where", "ms > 1"]), "id,ms\n1,2\n");
}
#[test] fn columns_with_a_point_or_a_line() {
    let t = Dir::new("point"); t.put("d/a.csv", "_line,.x,v\n70,80,90\n"); t.put("d/b.csv", ".x,x\n1,2\n"); t.ok(&["pack", "d"]); for s in [".x", "x", "\".x\""] { assert_eq!(t.ok(&["query", "d.glass", "a.csv", "--select", s]).lines().last(), Some("80"), "{s}") } assert_eq!(t.ok(&["query", "d.glass", "b.csv", "--select", "x"]), "x\n2\n");
    let (o, e) = t.both(&["query", "d.glass", "a.csv", "--select", "_line"]); assert!(o == "_line\n2\n" && e.contains("_line is the number of the line here"), "{e}"); assert_eq!(t.both(&["query", "d.glass", "b.csv", "--select", "_line"]).1, "");
    let many = (1..=70).map(|i| format!("k{i}")).collect::<Vec<_>>().join(","); t.put("e/w.csv", format!("{many}\n{many}\n")); t.ok(&["pack", "e"]); assert!(t.err(&["query", "e.glass", "--select", &many], "column").contains("without --select")); assert!(t.ok(&["help", "query"]).contains("At most 64"));
}
#[test] fn which_archive() {
    let t = Dir::new("which"); t.put("d/x", "x\n"); t.ok(&["pack", "d"]); t.ok(&["pack", "d/x", "-o", "b.glass"]); t.put("c.glass", "junk\n"); t.put("today.log", "note\n");
    assert!(t.err(&["merge", "d.glass", "b.glass", "c.glass", "-o", "all.glass"], "not-glass").contains("c.glass: ")); assert!(t.err(&["ls", "today.log"], "not-glass").contains("today.log: ")); assert!(t.err(&["add", "today.log", "d.glass"], "not-glass").contains("the archive comes first: glass add d.glass today.log")); t.ok(&["add", "d.glass", "today.log"]);
}
/// Advice that did not work, or led to the command that takes files out.
#[test] fn advice() {
    let t = Dir::new("advice"); t.put("d/a.csv", "ms\n1\n"); t.put("d/b.csv", "ms\n2\n"); t.ok(&["pack", "d"]); t.put("locked.glass", fs::read(t.at("d.glass")).unwrap()); let fix = |a: &[&str]| { let o = t.run(a); assert_eq!(o.status.code(), Some(2), "{a:?}"); text(&o.stderr).split("fix: ").nth(1).unwrap_or("").trim_end().to_string() };
    for w in ["restore", "rename", "mv", "move", "recover", "replace", "untar"] { let f = fix(&[w, "d.glass", "a.csv"]); assert!(!f.contains("mean") && f.contains("glass "), "{w}: {f}") } assert!(fix(&["l", "d.glass"]).contains("glass ls ")); assert!(fix(&["-tf", "d.glass"]).contains("glass ls ")); assert!(!fix(&["-y", "d.glass"]).contains("help d.glass"));
    let f = fix(&["query", "d.glass", "a.csv", "ms > 0"]); assert!(f.ends_with(&sys::typed("glass query d.glass a.csv --where 'ms > 0'")), "{f}"); let f = fix(&["query", "d.glass", "select(.ms > 0)"]); assert!(f.ends_with(&sys::typed("--where '.ms > 0'")), "{f}"); assert!(!fix(&["query", "d.glass", "map(.ms) = ("]).contains(&sys::typed("--where 'map")));
    assert!(fix(&["grep", "x", "d.glass", "locked.glass"]).contains("another archive")); assert!(fix(&["grep", "-o", "x", "d.glass"]).contains(&sys::typed("glass cat ARCHIVE '*' | grep -o"))); sys::chmod(t.at("locked.glass"), 0).unwrap(); if fs::File::open(t.at("locked.glass")).is_err() { assert_eq!(fix(&["ls", "locked.glass"]), "") }
    for a in [&["pack", "d", "-o", "x.glass", "-j", "-1"][..], &["grep", "ms", "d.glass", "--threads", "0"], &["cat", "d.glass", "a.csv", "-j0"]] { assert!(t.err(a, "usage").contains("a number from 1"), "{a:?}") } for a in [&["ls", "d.glass"][..], &["info", "d.glass"], &["wc", "--fast", "d.glass"]] { t.err(&[a, &["--memory", "1K"]].concat(), "memory"); t.ok(&[a, &["--memory", "10M"]].concat()); }
}
/// Fewer threads than allowed are worth a note only if more would have had something to do.
#[test] fn threads_that_nobody_needs() {
    let t = Dir::new("threads"); t.put("d/a.csv", "ms\n1\n2\n"); t.ok(&["pack", "d", "--small"]); for a in [&["query", "d.glass", "--sort", "ms"][..], &["schema", "d.glass"], &["verify", "d.glass"], &["cat", "d.glass"]] { let (_, e) = t.both(&[a, &["-j", "900", "--memory", "3G"]].concat()); assert_eq!(e, "", "{a:?}") }
}
/// Names of files can hold what a terminal takes for commands.
/// Only Unix: on Windows no file can have such a name
#[cfg(unix)] #[test] fn names_on_a_terminal() {
    if Command::new("script").arg("--version").stdin(Stdio::null()).output().is_err() { return } let t = Dir::new("tty"); t.put("d/\u{1b}]0;TITLE\u{7}a.txt", "hit\nnot\n"); t.put("d/b", "x\n"); t.ok(&["pack", "d"]);
    for a in ["glass grep hit d.glass", "glass grep -c hit d.glass", "glass grep -l hit d.glass", "glass cat d.glass", "glass grep -C1 hit d.glass"] { let s = t.screen(a); assert!(s.contains("?]0;TITLE?a.txt") && !s.contains('\u{1b}'), "{a}: {s:?}") } assert!(t.ok(&["grep", "hit", "d.glass"]).contains('\u{1b}')); // in a pipe as it is
}
/// Only Unix: a shell that closes it
#[cfg(unix)] #[test] fn a_closed_input() {
    let t = Dir::new("closed"); let exe = t.cmd::<&str>(&[]).get_program().to_str().unwrap().to_string(); t.put("d/x", "x\n"); t.ok(&["pack", "d"]); let size = fs::metadata(t.at("d.glass")).unwrap().len();
    for a in ["pack - --name a -o a.glass", "add d.glass - --name a"] { let o = sys::sh(&format!("'{exe}' {a} <&-")).current_dir(&t.0).output().unwrap(); assert_eq!(o.status.code(), Some(2), "{a}"); assert!(text(&o.stderr).contains("cannot be read")) } assert!(!t.at("a.glass").exists()); assert_eq!(fs::metadata(t.at("d.glass")).unwrap().len(), size);
    t.ok(&["pack", "-", "--name", "a", "-o", "a.glass"]); assert_eq!(t.ok(&["wc", "--fast", "a.glass"]).split_whitespace().next(), Some("0")); // an empty one is none that is closed
}
/// Only Unix: a pipe with a name
#[cfg(unix)] #[test] fn nothing_to_add() {
    let t = Dir::new("nothing"); t.put("d/x", "x\n"); t.ok(&["pack", "d"]); sys::fifo(t.at("pipe")); let old = fs::read(t.at("d.glass")).unwrap();
    for a in [&["add", "d.glass", "pipe"][..], &["add", "d.glass", "pipe", "--at", "new"]] { let o = t.run(a); assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stderr).contains("skipped pipe")); assert!(fs::read(t.at("d.glass")).unwrap() == old, "{a:?}") }
}
