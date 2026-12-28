//! What a user meets when something goes wrong: answers that are true, advice that can be run, shortcuts, and examples.
//! `GLASS_BIN=/path/to/other/glass` runs the tests on another build.
use std::{fs, path::{Path, PathBuf}, process::{Output, Stdio}};

mod sys;
use sys::Command;
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("first-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(program()); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    /// Standard output and the error channel, if it ends with this code.
    fn ends(&self, a: &[&str], code: i32) -> (String, String) { let o = self.run(a); let r = (text(&o.stdout), text(&o.stderr)); assert_eq!(o.status.code(), Some(code), "{a:?} {:.500} {:.2000}", r.0, r.1); r }
    fn ok(&self, a: &[&str]) -> String { self.ends(a, 0).0 }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
use sys::clean;
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn program() -> std::ffi::OsString { std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into()) }
/// `d/` and `d.glass`: app.log of 100 lines, old/app.log of 2, web/ with access.log and t.csv, t.csv, users.jsonl, empty.txt, -dash.txt; `one.glass` with app.log alone.
fn project(name: &str) -> Dir {
    let t = Dir::new(name); let lines = |n: usize| (1..=n).map(|i| format!("line {i} took {} ms\n", i * 3)).collect::<String>();
    t.put("d/app.log", lines(100)); t.put("d/old/app.log", lines(2)); t.put("d/web/access.log", lines(30)); t.put("d/web/t.csv", "name,age\nann,31\nbob,\n"); t.put("d/empty.txt", ""); t.put("d/-dash.txt", "dash\n");
    t.put("d/t.csv", format!("host,status,ms\n{}", (1..=50).map(|i| format!("om{},{},{i}\n", i % 3, if i % 6 == 0 { 503 } else { 200 })).collect::<String>()));
    t.put("d/users.jsonl", (1..=20).map(|i| format!("{{\"id\":{i},\"user\":{{\"name\":\"u{i}\"}},\"none\":null}}\n")).collect::<String>());
    t.ok(&["pack", "d"]); t.ok(&["pack", "d/app.log", "-o", "one.glass"]); t
}

// --- A repair of 040 ---

/// A row of statistics has all its fields, also when the first ones are empty.
#[test] fn statistics_without_a_number() {
    let t = Dir::new("stats"); t.put("a.csv", "a,b\nx,5\ny,\n"); t.ok(&["pack", "a.csv"]); let q = |a: &[&str]| t.ok(&[&["query", "a.csv.glass"], a].concat());
    assert_eq!(q(&["--avg", "a", "--std", "a", "--percentile", "a P50"]), "avg_a,std_a,P50_a\n,,\n"); assert_eq!(q(&["--avg", "a"]), "avg_a\n\"\"\n");
    assert_eq!(q(&["--avg", "a,b"]), "avg_a,avg_b\n,5\n"); assert_eq!(q(&["--avg", "a,b", "--count-by", "a"]), "a,count,avg_a,avg_b\nx,1,,5\ny,1,,\n"); assert_eq!(q(&["--avg", "a,b", "--json"]), "{\"avg_a\":null,\"avg_b\":5}\n");
}

// --- Answers that are true ---

/// What `pack` and `add` count is what the archive holds.
#[test] fn files_that_cannot_be_read_are_not_counted() {
    let t = project("unread"); let shut = |f: &str| sys::chmod(t.at(f), 0).unwrap(); if !sys::rights() { return }
    shut("d/app.log"); shut("d/t.csv"); let (o, e) = t.ends(&["pack", "d", "-o", "x.glass"], 1); assert!(o.starts_with("x.glass: 6 files, ") && o.ends_with("; 2 files could not be read and are not in it\n"), "{o}"); assert!(e.contains("skipped app.log: ") && e.contains("--exclude"), "{e}");
    assert_eq!(t.ok(&["ls", "x.glass"]).lines().count(), 6); let size: u64 = t.ok(&["wc", "--fast", "x.glass"]).lines().last().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    let (o, _) = t.ends(&["pack", "d", "-o", "y.glass", "--json"], 1); assert!(o.contains(&format!("\"files\":6,\"bytes\":{size},")) && o.contains("\"skipped_or_changed\":2,\"unreadable\":2}"), "{o}");
    // a file that takes several pieces to read is one file; and nothing at all is left of a folder
    t.put("big/a", vec![b'x'; 9 << 20]); shut("big/a"); let (o, _) = t.ends(&["pack", "big"], 1); assert!(o.starts_with("big.glass: 0 files, 0B -> "), "{o}"); assert!(o.contains("1 file could not be read and is not in it"), "{o}");
    t.put("n/new", "n\n"); t.put("n/shut", "s\n"); shut("n/shut"); let (o, _) = t.ends(&["add", "d.glass", "n/new", "n/shut"], 1); assert!(o.starts_with("d.glass: added 1 file; 2B -> ") && o.contains("1 file could not be read"), "{o}");
    let (o, e) = t.ends(&["pack", "n", "--exclude", "shut"], 0); assert!(!o.contains("could not") && e.is_empty(), "{o} {e}");
}

/// Lines that a file does not have are not an empty answer that looks like success.
#[test] fn lines_past_the_end() {
    let t = project("past");
    for c in [&["slice", "-L"][..], &["cat", "--lines"]] {
        let r = |f: &[&str], s: &str, code: i32| t.ends(&[&c[..1], &["d.glass"], f, &c[1..], &[s]].concat(), code); let app = &["app.log"][..];
        for (s, say) in [("101:110", "there is no line 101;"), ("101", "there is no line 101;"), ("500:", "there is no line 500;"), ("+500", "there is no line 500;"), ("-300:-200", "nothing stands at -300:-200;"), ("99:-50", "nothing stands at 99:-50;"), ("101:-1", "there is no line 101;")] {
            if s.starts_with('9') { let (o, e) = r(app, s, 1); assert!(o.is_empty() && e.contains("so there is"), "{s} {e}"); continue }
            let (o, e) = r(app, s, 1); assert!(o.is_empty() && e.starts_with(&format!("app.log has 100 lines, so {say} the last 10: glass slice d.glass app.log -L -10")), "{s} {e}") }
        for (s, n, say) in [("99:105", 2, "app.log ends at line 100\n"), ("1:101", 100, "app.log ends at line 100\n"), ("99:100", 2, ""), ("-500", 100, ""), ("-500:", 100, ""), (":500", 100, ""), (":", 100, ""), ("99:-1", 2, ""), ("-0", 0, ""), ("-3:-2", 2, "")] { let (o, e) = r(app, s, 0); assert!(o.lines().count() == n && e == say, "{s} {o} {e}") }
        let e = r(&["empty.txt"], "1:5", 1).1; assert_eq!(e, "empty.txt is empty\n"); assert_eq!(r(&["empty.txt"], ":5", 0).1, ""); assert_eq!(r(&["./-dash.txt"], "7", 1).1, "-dash.txt has 1 line, so there is no line 7; the last 10: glass slice d.glass ./-dash.txt -L -10\n");
        // several files: one note for all
        let two = &["app.log", "old/app.log"][..]; assert_eq!(r(two, "50:60", 0).1, "1 of 2 files has no line 50: old/app.log\n"); assert_eq!(r(two, "200:", 1).1, "none of the 2 files has line 200\n"); assert_eq!(r(two, "1:200", 0).1, ""); assert_eq!(r(&["app.log", "old/app.log", "empty.txt"], "50", 0).1, "2 of 3 files have no line 50: old/app.log, ...\n");
        let (o, e) = r(app, "20:10", 2); assert!(o.is_empty() && e.contains("error[lines]"), "{e}"); for (x, want) in [("20:10", "10:20"), ("1-3", "1:3"), ("1,3", "1:3"), ("1..3", "1:3"), ("98:end", "98:"), ("98:$", "98:"), ("-1:-3", "-3:-1"), ("98:+5", "98:103")] { assert!(r(app, x, 2).1.contains(&format!(" -L {want}\n")), "{x}") }
    }
    let (o, e) = t.ends(&["slice", "d.glass", "app.log", "-L", "101", "--json"], 1); assert!(o.is_empty() && e.starts_with("{\"note\":\"app.log has 100 lines"), "{e}");
    assert_eq!(t.ends(&["tail", "d.glass", "app.log", "-n", "+500"], 0), (String::new(), String::new())); // as GNU tail
}

/// A list of columns that was cut says so.
#[test] fn schema_of_many_columns() {
    let t = Dir::new("wide"); let names = |n: usize| (0..n).map(|i| format!("k{i}")).collect::<Vec<_>>().join(","); let json = |n: usize| (0..n).map(|i| format!("\"k{i}\":{i}")).collect::<Vec<_>>().join(",");
    for n in [300, 301, 900] { t.put(&format!("w/{n}.csv"), format!("{}\n{}\n", names(n), vec!["1"; n].join(","))); t.put(&format!("w/{n}.jsonl"), format!("{{{}}}\n", json(n))); } t.put("w/also.csv", format!("{}\n{}\n", names(900), vec!["2"; 900].join(","))); t.ok(&["pack", "w"]);
    for (f, cut) in [("300.csv", false), ("300.jsonl", false), ("301.csv", true), ("301.jsonl", true), ("900.jsonl", true)] { for more in [&[][..], &["--all"], &["--json"]] { let (o, e) = t.ends(&[&["schema", "w.glass", f], more].concat(), 0); assert_eq!(o.lines().filter(|l| l.contains('k')).count(), 300, "{f}"); assert_eq!(e.contains(&format!("only the first 300 columns are shown of {f}; query can use the others too")), cut, "{f} {e}"); assert_eq!(e.is_empty(), !cut) } }
    let e = t.ends(&["schema", "w.glass", "900.csv", "also.csv"], 0).1; assert!(e.contains(" and files like it"), "{e}"); assert_eq!(t.ok(&["query", "w.glass", "900.jsonl", "--select", "k899"]), "k899\n899\n");
}

/// A name of a column that no JSON file has: never empty rows without a word.
#[test] fn columns_that_json_does_not_have() {
    let t = project("nocolumn"); let q = |a: &[&str], code: i32| t.ends(&[&["query", "d.glass", "users.jsonl"], a].concat(), code); let schema = "the names: glass schema d.glass users.jsonl";
    for f in [&[][..], &["--format", "table"], &["--json"], &["-j", "1"]] {
        let say = |a: &[&str]| q(&[a, f].concat(), 0).1;
        let e = say(&["--select", "id,name", "-m", "2"]); assert!(e.contains(&format!("none of the 2 rows shown has a value in 'name'; {schema}")), "{e}"); assert!(say(&["--select", "name", "-m", "1"]).contains("the row shown has no value in 'name'; "));
        assert!(say(&["--select", "name,typ", "-m", "3", "--skip", "4"]).contains("none of the 3 rows shown has a value in 'name' or 'typ'; ")); assert!(say(&["--select", "name"]).contains(&format!("no row has a value in 'name'; {schema}")));
        for a in [&["--select", "id,user.name,user", "-m", "2"][..], &["--select", "user.name", "-m", "2"], &["--select", "_file,_line", "-m", "2"]] { assert!(!say(a).contains("has a value") && !say(a).contains("no value"), "{a:?}") }
    }
    let e = q(&["--count-by", "typ"], 2).1; assert!(e.contains("error[no-column]") && e.contains("'typ'") && e.contains("glass schema d.glass users.jsonl"), "{e}"); assert!(q(&["--count-by", "typ", "--json"], 2).0.is_empty()); assert_eq!(q(&["--count-by", "typ,user.name", "-m", "1", "--sort", "user.name"], 0).0, "typ,user.name,count\n,u1,1\n");
    assert!(q(&["--where", "name = u1"], 2).1.contains(&schema[11..]));
    // a value that comes later, in a row that is not shown: the note is about the rows shown, however many threads read ahead
    t.put("late.jsonl", format!("{}{}", "{\"a\":1}\n".repeat(5), "{\"a\":1,\"b\":\"x\"}\n".repeat(200_000))); t.ok(&["pack", "late.jsonl"]);
    for _ in 0..20 { let (o, e) = t.ends(&["query", "late.jsonl.glass", "--select", "a,b", "-m", "5"], 0); assert!(o == "a,b\n1,\n1,\n1,\n1,\n1,\n" && e.contains("none of the 5 rows shown has a value in 'b'"), "{e}"); assert!(!t.ends(&["query", "late.jsonl.glass", "--select", "a,b", "-m", "6"], 0).1.contains("has a value")) }
}

// --- Advice that can be run ---

impl Dir {
    /// Fails with 2; the message has these words, and proposes this command, which then works in a shell. "" stands for: no command.
    fn advises(&self, a: &[&str], say: &str, run: &str) {
        let run = &sys::typed(run)[..];
        let (_, e) = self.ends(a, 2); assert!(e.contains(say), "{a:?} wants {say:?}: {e}"); let got = e.lines().find_map(|l| l.strip_prefix("  run: ").or_else(|| l.split_once("comes first: ").map(|x| x.1))).unwrap_or(""); assert_eq!(got, run, "{a:?} {e}");
        if run.is_empty() { return } let o = self.shell(run); assert!(o.status.success(), "{run} {}", text(&o.stderr));
    }
    /// In a shell in which `glass` is this program.
    fn shell(&self, line: &str) -> Output { let mut c = sys::bash(&format!("glass() {{ \"$GLASS_PROGRAM\" \"$@\"; }}; {line}")); c.env("GLASS_PROGRAM", program()).env("XDG_CONFIG_HOME", self.at("home")).current_dir(&self.0).stdin(Stdio::null()); c.output().unwrap() }
}

/// Words and options that do not exist lead to the one that was meant, or to nothing.
#[test] fn words_that_do_not_exist() {
    let t = project("words"); let nothing = |a: &[&str]| { let (_, e) = t.ends(a, 2); assert!(!e.contains("did you mean") && !e.contains("run:"), "{e}") };
    for w in ["more", "less", "view", "show", "print", "get", "open", "read"] { t.advises(&[w, "d.glass", "app.log"], "to print a file: glass cat ARCHIVE FILE", "glass cat d.glass app.log"); t.advises(&[w, "d.glass"], "to print a file", "glass ls d.glass") }
    for w in ["foo", "install", "rmm", "dump", "lock"] { nothing(&[w, "d.glass", "app.log"]) } for (w, c) in [("quary", "query"), ("unpak", "unpack"), ("lst", "ls"), ("serach", "search")] { let (_, e) = t.ends(&[w, "d.glass"], 2); assert!(e.contains(&format!("did you mean {c}?")), "{e}") }
    t.advises(&["version"], "fix: glass --version", ""); t.advises(&["grep", "line", "d.glass", "--max-count", "3"], "-m N", "glass grep line d.glass --limit 3"); t.advises(&["pack", "d", "--ignore", "*.log", "-o", "z.glass"], "--exclude PATTERN", "glass pack d --exclude '*.log' -o z.glass");
    t.advises(&["cat", "d.glass", "app.log", "--line=3"], "did you mean --lines?", "glass cat d.glass app.log --lines=3"); nothing(&["cat", "d.glass", "app.log", "--zebra"]);
    // what is known of an option counts more than how it is spelled; and an option that is only a little alike is not named in passing
    t.advises(&["pack", "d", "--best", "-o", "z2.glass"], "--small gives the smallest", ""); for (a, bad) in [(&["query", "d.glass", "t.csv", "--columns", "host"][..], "--count"), (&["query", "d.glass", "t.csv", "--delimiter", ";"], "--limit"), (&["--verbose", "ls", "d.glass"], "--version")] { let (_, e) = t.ends(a, 2); assert!(!e.contains(bad) && e.contains("glass help"), "{e}") }
}

/// No advice leads from reading to removing, and none takes a file away: such a command is never written out.
#[test] fn advice_that_removes_nothing() {
    let t = project("safe"); let letters = "abcdefghijklmnopqrstuvwxyz"; let mut words: Vec<String> = "more less view show print get open read list dump type find look see peek copy extract stats rn rmm rm- mr ram rme rmeove delet drop".split(' ').map(|w| w.into()).collect();
    for w in ["cat", "ls", "read", "head", "tail", "wc", "grep"] { for i in 0..w.len() { words.push(format!("{}{}", &w[..i], &w[i + 1..])); for c in letters.chars().step_by(3) { words.push(format!("{}{c}{}", &w[..i], &w[i..])); words.push(format!("{}{c}{}", &w[..i], &w[i + 1..])) } } }
    for w in words.iter().filter(|w| *w != "gc") { let (_, e) = { let o = t.run(&[w, "d.glass", "app.log"]); (0, text(&o.stderr)) }; for bad in ["glass rm", "remove", "mean rm", "compact", "--force", "--delete-originals"] { assert!(!e.contains(bad), "{w}: {e}") } }
    for a in [&["rm", "d.glass", "app.lgo"][..], &["remov", "d.glass", "app.log"], &["rm", "d.galss", "app.log"], &["rm", "app.log", "d.glass"], &["pack", "d", "-o", "one.glass", "--forc"], &["add", "d.galss", "d/app.log", "--force"], &["add", "d.galss", "d/app.log", "--delete-originals"], &["pack", "d", "--delete-original"]] {
        let (_, e) = t.ends(a, 2); assert!(e.contains("fix: ") && !e.contains("run: "), "{a:?} {e}"); assert!(!t.ends(&[&["--json"], a].concat(), 2).1.contains("\"run\"")) }
    assert_eq!(t.ok(&["ls", "d.glass"]).lines().count(), 8); assert!(t.at("d/app.log").exists());
}

/// Names of files with a slip, in the wrong folder, or like several.
#[test] fn names_that_are_nearly_right() {
    let t = project("names"); t.advises(&["cat", "d.glass", "app.lgo"], "did you mean app.log?", "glass cat d.glass app.log"); t.advises(&["head", "d.glass", "ap.log", "-n", "3"], "mean app.log?", "glass head d.glass app.log -n 3"); t.advises(&["slice", "d.glass:ap.log", "-L", "5"], "mean app.log?", "glass slice d.glass:app.log -L 5");
    t.advises(&["cat", "d.glass", "old/ap.log"], "mean old/app.log?", "glass cat d.glass old/app.log"); t.advises(&["cat", "d.glass", "web/tt.csv"], "mean web/t.csv?", "glass cat d.glass web/t.csv"); t.advises(&["cat", "d.glass", "foo/t.csv"], "mean t.csv?", "glass cat d.glass t.csv"); t.advises(&["cat", "d.glass", "d/app.log"], "mean app.log?", "glass cat d.glass app.log");
    t.advises(&["cat", "d.glass", "dash.txt"], "mean -dash.txt?", "glass cat d.glass ./-dash.txt"); let (_, e) = t.ends(&["slice", "d.glass", "-L", "1"], 2); assert!(e.contains("e.g. glass slice d.glass ./-dash.txt -L 1 "), "{e}"); assert!(t.shell("glass slice d.glass ./-dash.txt -L 1").status.success());
    assert_eq!(t.ends(&["cat", "d.glass", "app.lgo", "--json"], 2).1, "{\"error\":\"no-file\",\"message\":\"the archive has no file app.lgo\",\"fix\":\"did you mean app.log?\",\"run\":\"glass cat d.glass app.log --json\"}\n");
    t.advises(&["grep", "line", "d.glass", "app.log,old/app.log"], "names stand apart, without a comma: app.log old/app.log", ""); t.advises(&["grep", "line", "d.glass", "app.lgo,app.log"], "fix: ", "");
    t.put("e/x/a b.log", "1\n"); t.put("e/y/a b.log", "2\n"); t.put("e/x/z/deep.log", "3\n"); t.ok(&["pack", "e"]); t.advises(&["cat", "e.glass", "a b.log"], "did you mean x/a b.log or y/a b.log?", ""); t.advises(&["cat", "e.glass", "x/ab.log"], "mean x/a b.log?", "glass cat e.glass 'x/a b.log'");
}

/// Archives that are not there, words in the wrong order, a folder to unpack into, `-o -`.
#[test] fn places_that_are_mixed_up() {
    let t = project("places"); for u in ["u5", "u7"] { fs::create_dir(t.at(u)).unwrap() } t.put("note.txt", "n\n"); t.put("many/f", "");
    t.advises(&["ls", "e.glass"], "the archives here: d.glass, one.glass", ""); t.advises(&["ls", "on.glass"], "the archives here", ""); t.advises(&["ls", "d"], "mean d.glass?", "glass ls d.glass"); t.advises(&["ls", "d.galss"], "mean d.glass?", "glass ls d.glass"); t.put("report.glass", fs::read(t.at("d.glass")).unwrap()); t.advises(&["ls", "reprot.glass"], "mean report.glass?", "glass ls report.glass");
    for i in 1..7 { t.put(&format!("many/{i}.glass"), "") } t.advises(&["ls", "many/zz.glass"], "the archives in many: 1.glass, 2.glass, 3.glass, 4.glass, 5.glass, ...", "");
    for c in ["cat", "head", "tail", "wc", "ls", "unpack"] { t.advises(&[c, "app.log", "one.glass"], "the archive comes first", &format!("glass {c} one.glass app.log")) }
    t.advises(&["slice", "app.log", "one.glass", "-L", "5"], "comes first", "glass slice one.glass app.log -L 5"); t.advises(&["query", "t.csv", "d.glass", "--where", "status = 503"], "comes first", "glass query d.glass t.csv --where 'status = 503'"); t.advises(&["grep", "d.glass", "line"], "the pattern comes first", "glass grep line d.glass"); t.advises(&["rm", "app.log", "one.glass"], "comes first", "");
    t.advises(&["cat", "app.log", "t.csv", "d.glass"], "comes first", "glass cat d.glass app.log t.csv"); t.advises(&["grep", "line", "app.log", "one.glass"], "comes first", "glass grep line one.glass app.log"); t.advises(&["grep", "-c", "took", "3", "ms", "d.glass"], "needs quotes", "glass grep -c 'took 3 ms' d.glass"); t.advises(&["verify", "d", "d.glass"], "comes first", "glass verify d.glass d");
    t.advises(&["unpack", "one.glass", "u5/"], "belongs to -o", "glass unpack one.glass -o u5"); t.advises(&["unpack", "one.glass", "u7"], "belongs to -o", "glass unpack one.glass -o u7"); t.advises(&["unpack", "one.glass", "u6"], "glass ls one.glass", "");
    t.advises(&["add", "new.glass", "note.txt"], "to make one: glass pack", "glass pack note.txt -o new.glass"); assert_eq!(t.ok(&["ls", "new.glass"]), "note.txt\n"); t.advises(&["add", "repotr.glass", "note.txt"], "did you mean report.glass? To make a new archive: glass pack", "");
    t.advises(&["unpack", "one.glass", "-o", "-"], "-o names a folder", "glass cat one.glass"); t.advises(&["unpack", "d.glass", "app.log", "-o", "-"], "to print files", "glass cat d.glass app.log"); assert!(!t.at("-").exists()); t.ok(&["unpack", "one.glass", "-o", "./-"]); assert!(t.at("-/app.log").exists());
}

/// A condition that the shell has cut into pieces.
#[test] fn a_condition_without_quotes() {
    let t = project("where"); let q = |line: &str| { let o = t.shell(line); assert_eq!(o.status.code(), Some(2)); text(&o.stderr) };
    t.advises(&["query", "d.glass", "t.csv", "--where", "host", "=", "om1"], "quotes", "glass query d.glass t.csv --where 'host = om1'"); t.advises(&["query", "d.glass", "--where", "host", "=", "om1", "t.csv"], "quotes", "glass query d.glass --where 'host = om1' t.csv"); t.advises(&["query", "d.glass", "t.csv", "--where", "status"], "without an operator and a value", "");
    let e = q("glass query d.glass t.csv --where status >= 500"); assert!(e.contains("emptied the file =\n") && e.contains(&sys::typed("run: glass query d.glass t.csv --where 'status >= 500'\n")), "{e}"); let e = q("glass query d.glass t.csv --where ms > 40"); assert!(e.contains("emptied the file 40\n") && e.contains(&sys::typed("--where 'ms > 40'\n")), "{e}");
    let e = q("glass query d.glass t.csv --where status > out.csv"); assert!(!e.contains("run:") && e.contains("status >= 500 or"), "{e}");
}

// --- Shortcuts ---

/// `wc -l`, `head -5` and `tail -5` answer as the programs of that name do.
#[test] fn shortcuts_as_in_gnu() {
    let t = project("gnu"); t.put("d/no-end", "a\nb"); t.ok(&["pack", "d", "-o", "g.glass"]); let gnu = |a: &[&str]| {
        // macOS has the programs of BSD: `wc` fills up to 8 columns, GNU to the longest number of these files; `head -n 0` is an error, and `tail -n 0` prints the names
        if cfg!(target_os = "macos") && a[..3] == ["tail", "-n", "0"] { return String::new() }
        if cfg!(target_os = "macos") && a[..3] == ["head", "-n", "0"] { return if a.len() == 4 { String::new() } else { a[3..].iter().map(|f| format!("==> {f} <==\n")).collect::<Vec<_>>().join("\n") } }
        let o = Command::new(a[0]).args(&a[1..]).current_dir(t.at("d")).env("LC_ALL", "C").output().unwrap(); assert!(o.status.success(), "{a:?}"); let s = text(&o.stdout); if !cfg!(target_os = "macos") || a[0] != "wc" { return s }
        let v: Vec<(&str, &str)> = s.lines().map(|l| l.trim_start().split_once(' ').unwrap()).collect(); let w = if a.len() == 3 { 0 } else { a[2..].iter().map(|f| fs::metadata(t.at("d").join(f)).unwrap().len()).sum::<u64>().to_string().len() }; v.iter().map(|(n, f)| format!("{n:>w$} {f}\n")).collect() };
    for f in [&["app.log"][..], &["empty.txt"], &["no-end"], &["app.log", "web/t.csv", "empty.txt", "no-end"]] {
        assert_eq!(t.ok(&[&["wc", "-l", "g.glass"], f].concat()), gnu(&[&["wc", "-l"], f].concat()), "{f:?}"); assert_eq!(t.ok(&[&["wc", "g.glass"], f, &["--lines"]].concat()), gnu(&[&["wc", "-l"], f].concat()));
        for c in ["head", "tail"] { for n in ["-0", "-1", "-5", "-200"] { let want = gnu(&[&[c, "-n", &n[1..]], f].concat()); assert_eq!(t.ok(&[&[c, n, "g.glass"], f].concat()), want, "{c} {n} {f:?}"); assert_eq!(t.ok(&[&[c, "g.glass"], f, &[n]].concat()), want); assert_eq!(t.ok(&[&["--json", c, n, "g.glass"], f].concat()), t.ok(&[&[c, "-n", &n[1..], "g.glass"], f, &["--json"]].concat())) } }
    }
    assert_eq!(t.ok(&["wc", "-l", "g.glass", "app.log", "old/app.log", "--json"]), "{\"file\":\"app.log\",\"lines\":100}\n{\"file\":\"old/app.log\",\"lines\":2}\n{\"files\":2,\"lines\":102}\n"); assert_eq!(t.ok(&["wc", "-l", "g.glass"]).lines().count(), 10);
    // -n -5 is something else, and the value of an option stays one
    assert_eq!(t.ok(&["head", "d.glass", "app.log", "-n", "-98"]).lines().count(), 2); assert_eq!(t.ok(&["head", "d.glass", "app.log", "--lines", "-98"]).lines().count(), 2); for a in [&["head", "d.glass", "app.log", "-j", "-5"][..], &["ls", "-5", "d.glass"], &["cat", "-5", "d.glass"], &["head", "-5x", "d.glass"]] { t.ends(a, 2); }
    t.advises(&["head", "-5", "d.glass", "ap.log"], "mean app.log?", "glass head -5 d.glass app.log");
}

/// `-L -100:0` and `cat -L`.
#[test] fn ranges_in_short() {
    let t = project("ranges"); let r = |c: &str, o: &str, l: &str| t.ok(&[c, "d.glass", "app.log", o, l]);
    for (c, o) in [("slice", "-L"), ("slice", "--lines"), ("cat", "-L"), ("cat", "--lines")] { assert_eq!(r(c, o, "-3:0"), "line 98 took 294 ms\nline 99 took 297 ms\nline 100 took 300 ms\n"); assert_eq!(r(c, o, "-3:0"), r(c, o, "-3")); assert_eq!(r(c, o, "-300:0").lines().count(), 100); assert_eq!(r(c, o, "7:8").lines().count(), 2); for l in ["5:0", ":0", "0:0", "+3:0"] { assert!(t.ends(&[c, "d.glass", "app.log", o, l], 2).1.contains("error[lines]"), "{l}") } }
}

/// A folder stands for all files in it, as '<folder>/**' does; but the name of a file comes first.
#[test] fn folders_by_name() {
    let t = project("folders"); t.put("f/a/x", "x\n"); t.put("f/a/b/y", "y\n"); t.put("f/a.b", "z\n"); t.put("f/b/a", "file\n"); t.put("f/s p/[1]/q", "q\n"); fs::create_dir_all(t.at("f/none/in")).unwrap(); sys::symlink("a", t.at("f/link")).unwrap(); t.ok(&["pack", "f"]);
    for (c, o) in [("cat", &[][..]), ("cat", &["-L", "1"]), ("head", &[]), ("tail", &["-1"]), ("slice", &["-L", "1"]), ("wc", &[]), ("wc", &["-l"]), ("cat", &["--json"])] {
        let r = |f: &[&str]| t.ok(&[&[c, "f.glass"], f, o].concat()); for f in ["a", "a/", "./a", "/a", "a//"] { assert_eq!(r(&[f]), r(&["a/**"]), "{c} {f}") } assert_eq!(r(&["a/b"]), r(&["a/b/y"])); assert_eq!(r(&["b", "a"]), r(&["b/a", "a/**"])); assert_eq!(r(&["s p/[1]"]), r(&["s p/[1]/q"])); assert_eq!(t.ok(&[&[c, "f.glass:a"], o].concat()), r(&["a"]));
        assert!(t.ends(&[&[c, "f.glass", "none"], o].concat(), 2).1.contains("the folder none holds no files")); assert!(t.ends(&[&[c, "f.glass", "link"], o].concat(), 2).1.contains("link is a link to a")); t.ends(&[&[c, "f.glass", "a.b/"], o].concat(), 2);
        if c != "wc" { let (_, e) = t.ends(&[&[c, "f.glass", "a", "--one"], o].concat(), 2); assert!(e.contains("a is a folder, and this takes one file"), "{e}"); assert_eq!(t.ok(&[&[c, "f.glass", "a/x", "--one"], o].concat()), r(&["a/x"])) }
    }
}

// --- Examples ---

/// The folder that the examples speak of.
fn demo(name: &str) -> Dir {
    let t = Dir::new(name); let log = |n: usize| (0..n).map(|i| format!("2026-12-01 10:{:02}:{:02} {} took {} ms on om{} [{}]\n", i / 60, i % 60, if i % 5 == 0 { "ERROR" } else { "INFO" }, i * 37 % 1000, i % 3 + 1, i % 2)).collect::<String>();
    t.put("logs/app.log", log(400)); t.put("logs/web/app.log", log(50)); t.put("logs/web/req.csv", format!("host,status,ms,path\n{}", (0..300).map(|i| format!("om{},{},{},{}\n", i % 3 + 1, [200, 200, 404, 503][i % 4], i * 37 % 900, ["/api/a", "/x"][i % 2])).collect::<String>()));
    t.put("logs/events.jsonl", (0..9).map(|i| format!("{{\"id\":{i},\"user\":{{\"name\":\"u{i}\"}},\"tags\":[\"a\",\"b\"]}}\n")).collect::<String>()); t.put("today.log", log(5)); t
}

/// Every example there is runs, prints something and gives no advice; and each command has some.
#[test] fn every_example_runs() {
    let t = demo("examples"); let all = t.ok(&["--examples"]); for a in [&["help", "examples"][..], &["examples"], &["help", "--examples"]] { assert_eq!(t.ok(a), all, "{a:?}") }
    let help = t.ok(&["help"]); assert!(help.contains("glass --examples") && help.contains("glass help agents")); let names: Vec<&str> = help.lines().skip_while(|l| *l != "Commands:").skip(1).take_while(|l| !l.is_empty()).map(|l| l.split_whitespace().next().unwrap()).filter(|n| *n != "help").collect(); assert_eq!(names.len(), 17);
    let agents = t.ok(&["help", "agents"]); assert_eq!(agents, t.ok(&["help", "agent"])); assert!(agents.lines().count() < 70 && agents.lines().all(|l| l.chars().count() < 140)); let mut run = 0;
    for n in names.iter().copied().chain(["", "agents"]) {
        let page = match n { "" => all.clone(), "agents" => agents.clone(), n => { let p = t.ok(&[n, "--examples"]); assert_eq!(p, t.ok(&["help", n, "--examples"])); for h in &[&["help", n][..], &[n, "--help"], &[n, "-h"]][..if n == "grep" { 2 } else { 3 }] { assert!(t.ok(h).ends_with(&format!("Examples to copy: glass {n} --examples\n")), "{h:?}") } assert!(all.contains(p.lines().find(|l| l.starts_with(&format!("  glass {n} "))).unwrap().trim_end().split("   ").next().unwrap())); p } };
        assert!(page.lines().all(|l| l.trim_end() == l)); let lines: Vec<&str> = page.lines().filter(|l| l.starts_with("  ") && l.contains("glass ")).map(|l| l.trim_start()).filter(|l| l.starts_with("glass ") || l.starts_with("date ")).map(|l| l.split("   ").next().unwrap()).collect(); assert!(lines.len() >= 2, "{n}");
        let new = |all: bool| { for f in fs::read_dir(&t.0).unwrap().flatten() { let n = f.file_name().into_string().unwrap(); if !["logs", "today.log", "home"].contains(&&n[..]) { let p = f.path(); if p.is_dir() { fs::remove_dir_all(p).unwrap() } else { fs::remove_file(p).unwrap() } } }
            if all { t.ok(&["pack", "logs"]); t.ok(&["pack", "logs/app.log", "-o", "one.glass"]); t.ok(&["pack", "logs/web/.", "-o", "mon.glass"]); t.ok(&["pack", "today.log", "logs/web/req.csv", "-o", "tue.glass"]); } };
        for l in lines { new(!l.starts_with("glass pack")); let o = t.shell(l); let (out, e) = (text(&o.stdout), text(&o.stderr)); assert!(o.status.success() && !out.is_empty() && !e.contains("fix:"), "{n}: {l}\n{out:.300} {e}"); run += 1; }
    }
    assert!(run > 90, "{run}"); // names in the text of the pages
    let words = |s: &str| s.split(|c: char| !c.is_ascii_lowercase() && c != '-').filter(|w| w.starts_with("--") && w.len() > 2).map(|w| w.to_string()).collect::<std::collections::BTreeSet<_>>(); let every = words(&(t.ok(&["help", "--all"]) + " --examples --all")); for w in words(&agents) { assert!(every.contains(&w), "{w}") }
    for a in [&["foo", "--examples"][..], &["cat", "--", "--examples"], &["help", "foo"]] { t.ends(a, 2); }
}

/// What the page for agents says of exit codes and errors.
#[test] fn the_page_for_agents_is_true() {
    let t = demo("agents"); t.ok(&["pack", "logs"]); let page = t.ok(&["help", "agents"]); let code = |a: &[&str]| t.run(a).status.code().unwrap();
    for a in [&["grep", "nothing-such", "logs.glass"][..], &["query", "logs.glass", "web/req.csv", "--where", "ms > 9999"], &["slice", "logs.glass", "app.log", "-L", "9000"], &["cat", "logs.glass", "app.log", "--lines", "9000"]] { assert_eq!(code(a), 1, "{a:?}") }
    let (_, e) = t.ends(&["cat", "logs.glass", "ap.log", "--json"], 2); assert!(e.contains("\"run\":\"glass cat logs.glass app.log --json\"") && page.contains("\"run\":\"glass cat logs.glass app.log\""), "{e}");
    let list = page.split("test for:").nth(1).unwrap().split("\"message\"").next().unwrap(); for (a, w) in [(&["cat", "logs.glass", "zz"][..], "no-file"), (&["grep", "x", "logs.glass", "zz"], "no-match"), (&["query", "logs.glass", "*.csv", "--where", "zz = 1"], "no-column"), (&["query", "logs.glass", "*.csv", "--where", "ms >"], "where"), (&["pack", "logs"], "exists"), (&["ls", "today.log"], "not-glass"), (&["ls", "zz.glass"], "io"), (&["ls"], "usage")] { let (_, e) = t.ends(&[&["--json"], a].concat(), 2); assert!(e.contains(&format!("\"error\":\"{w}\"")) && list.contains(w), "{w} {e}") }
    assert_eq!(code(&["verify", "logs.glass", "logs"]), 0); t.put("logs/new", "x"); assert_eq!(code(&["verify", "logs.glass", "logs"]), 1);
}
/// Many names are looked up in another way than a few: the answers are the same, in the order they were given.
#[test] fn many_names() {
    let t = demo("many"); t.ok(&["pack", "logs", "-f"]); let names: Vec<String> = t.ok(&["ls", "logs.glass"]).lines().map(|l| l.to_string()).collect(); assert!(names.len() > 2);
    for form in ["", "./", "/"] { let few: String = names.iter().map(|n| t.ok(&["cat", "logs.glass", &format!("{form}{n}")])).collect(); let mut all = vec!["cat".to_string(), "logs.glass".into()]; for _ in 0..12 { all.extend(names.iter().map(|n| format!("{form}{n}"))) } assert!(t.ok(&all.iter().map(|s| &s[..]).collect::<Vec<_>>()) == few.repeat(12), "{form}");
        let last = all.len() - 1; all[last] = "nope".into(); assert!(t.ends(&all.iter().map(|s| &s[..]).collect::<Vec<_>>(), 2).1.contains("error[no-file]")) }
    let folder = names.iter().find_map(|n| n.split_once('/')).unwrap().0.to_string(); let inside = names.iter().filter(|n| n.starts_with(&format!("{folder}/"))).count(); let mut a = vec!["rm".to_string(), "logs.glass".into(), "--dry-run".into(), format!("{folder}/")]; a.extend(names.iter().filter(|n| !n.contains('/')).cloned()); let one = t.ok(&["rm", "logs.glass", "--dry-run", &folder]); assert_eq!(one.lines().count(), inside + 1, "{one}");
    assert_eq!(t.ok(&a.iter().map(|s| &s[..]).collect::<Vec<_>>()).lines().count(), names.len() + 1);
}
