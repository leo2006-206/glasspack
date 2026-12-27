//! Seven changes of 2026-12-26. `GLASS_BIN=/path/to/other/glass` runs them on another build: on the one before, each fails.
use std::{ffi::OsStr, fs, io::Write, os::unix::fs::{symlink, PermissionsExt}, path::{Path, PathBuf}, process::{Command, Output, Stdio}};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("choices-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd<S: AsRef<OsStr>>(&self, a: &[S]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run<S: AsRef<OsStr>>(&self, a: &[S]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { self.both(a).0 }
    /// What it prints, and what it says beside that.
    fn both(&self, a: &[&str]) -> (String, String) { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); (text(&o.stdout), text(&o.stderr)) }
    /// A query that finds no rows ends with 1, as grep does.
    fn none(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(1), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    /// Fails with exit code 2 and this code; returns what it says.
    fn err(&self, a: &[&str], code: &str) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {} {e}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
fn clean(p: &Path) { let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(p).output(); let _ = fs::remove_dir_all(p); }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
/// Names of all that is in a folder, sorted.
fn tree(d: &Path) -> Vec<String> {
    let (mut v, mut todo) = (vec![], vec![d.to_path_buf()]); while let Some(x) = todo.pop() { for e in fs::read_dir(&x).unwrap() { let e = e.unwrap(); if e.file_type().unwrap().is_dir() { todo.push(e.path()) } else { v.push(e.path().strip_prefix(d).unwrap().to_str().unwrap().to_string()) } } } v.sort(); v
}

#[test] fn no_rows_is_1() {
    let t = Dir::new("rows"); t.put("d/a.csv", "id,ms\n1,2\n2,3\n"); t.put("d/b.jsonl", "{\"id\":7}\n"); t.put("d/c.log", "took 5 ms\n"); t.put("d/none.csv", "id,ms\n"); t.ok(&["pack", "d"]);
    let q = |a: &[&str]| { let o = t.run(&[&["query", "d.glass"], a].concat()); (o.status.code().unwrap(), text(&o.stdout)) };
    for p in [&[][..], &["--plain"], &["-j", "1"]] { for (a, code, want) in [(&["a.csv", "--where", "id > 5"][..], 1, "id,ms\n"), (&["a.csv", "--where", "id > 5", "--count"], 1, "0\n"), (&["a.csv", "--where", "id > 5", "--count", "--json"], 1, "{\"count\":0}\n"), (&["a.csv", "--where", "id > 5", "--json"], 1, ""), (&["a.csv", "--where", "id > 5", "--sort", "id"], 1, "id,ms\n"),
        (&["a.csv", "--where", "id > 5", "--count-by", "id"], 1, "id,count\n"), (&["none.csv"], 1, "id,ms\n"), (&["b.jsonl", "--where", "id > 9"], 1, ""), (&["c.log", "--parse", "none {x}"], 1, "x\n"), (&["a.csv", "--where", "id > 1", "--count"], 0, "1\n"), (&["a.csv", "-m", "1"], 0, "id,ms\n1,2\n"),
        // there are rows, only not shown: as `grep --skip`
        (&["a.csv", "--skip", "9", "--select", "id"], 0, "id\n")] { assert_eq!(q(&[a, p].concat()), (code, want.into()), "{a:?} {p:?}") } }
    assert_eq!(t.run(&["grep", "took", "d.glass", "--skip", "9"]).status.code(), Some(0)); t.err(&["query", "d.glass", "a.csv", "--where", "x > 5"], "no-column");
}
#[test] fn one_csv_has_one_set_of_columns() {
    let t = Dir::new("sets"); t.put("d/a.csv", "id,ms\n1,2\n"); t.put("d/b.csv", "\"id\",\"ms\"\r\n3,4\r\n"); t.put("d/c.csv", "ms,id\n5,6\n"); t.put("d/e.csv", "id;ms\n7;8\n"); t.put("d/f.csv", "id,ms,x\n9,9,9\n"); t.put("d/n.csv", "1,2\n3,4\n"); t.put("d/none.csv", "x\n"); t.ok(&["pack", "d"]);
    for other in ["c.csv", "f.csv", "n.csv", "none.csv"] { for more in [&[][..], &["--sort", "_line"], &["-m", "1"], &["--where", "_line = 2"]] {
        let a = [&["query", "d.glass", "a.csv", other, "--format", "csv"], more].concat(); let o = t.run(&a); assert_eq!(text(&o.stdout), "", "{a:?}"); let e = t.err(&a, "columns"); assert!(e.contains("--select") && (more.contains(&"--sort") || e.contains(&format!("a.csv and {other}"))), "{e}") } }
    assert!(t.err(&["query", "d.glass", "a.csv", "n.csv", "--format", "csv"], "columns").ends_with("--format jsonl\n")); t.put("w/a.csv", "id,2026\n1,2\n"); t.put("w/b.csv", "id,ms\n1,2\n"); t.ok(&["pack", "w"]); assert!(t.err(&["query", "w.glass", "--format", "csv"], "columns").contains("first line of a.csv names its columns: --header yes"));
    // the same names, however they are written, under one header; chosen columns; and without --format each under its own
    for p in [&[][..], &["--plain"]] {
        assert_eq!(t.ok(&[&["query", "d.glass", "a.csv", "b.csv", "e.csv", "--format", "csv"], p].concat()).replace('\r', ""), "id,ms\n1,2\n3,4\n7,8\n"); assert_eq!(t.ok(&[&["query", "d.glass", "a.csv", "b.csv", "e.csv", "--format", "csv", "--sort", "id desc"], p].concat()).replace("\r", "").lines().skip(1).collect::<Vec<_>>(), ["7,8", "3,4", "1,2"]);
        assert_eq!(t.ok(&[&["query", "d.glass", "a.csv", "c.csv", "--format", "csv", "--select", "id"], p].concat()), "id\n1\n6\n"); assert_eq!(t.ok(&[&["query", "d.glass", "a.csv", "c.csv", "--format", "csv", "--count-by", "id"], p].concat()), "id,count\n1,1\n6,1\n");
        assert_eq!(t.ok(&[&["query", "d.glass", "a.csv", "c.csv"], p].concat()), "id,ms\n1,2\nms,id\n5,6\n");
    }
    assert_eq!(t.ok(&["query", "d.glass", "a.csv", "c.csv", "--format", "table"]).matches("--").count(), 4);
}
#[test] fn csv_has_commas() {
    let t = Dir::new("commas"); t.put("d/a.csv", "id;name;note\r\n1;\"a \"\"b\"\"; c\";\r\n2;x, y;\"\"\r\n3;\"two\nlines\";5\" pipe\r\n4;short\r\n5;a;b;more\r\n"); t.put("d/b.tsv", "k\tv\n1,5\t\"q\"\n\t\n"); t.put("d/n.csv", "1|2\n3|4\n"); t.put("d/c.csv", "id,\"n\"\n1,\"q\"\n2, x\n");
    let many: String = (0..5000).map(|i| format!("{i}\t{}\t{},5\n", i * 7919 % 1000, i % 9)).collect(); t.put("d/m.tsv", format!("a\tb\tc\n{many}")); t.ok(&["pack", "d"]);
    for p in [&[][..], &["--plain"], &["-j", "1"]] { let q = |a: &[&str]| t.ok(&[&["query", "d.glass"], a, p].concat());
        assert_eq!(q(&["a.csv", "--format", "csv"]), "id,name,note\n1,\"a \"\"b\"\"; c\",\n2,\"x, y\",\"\"\n3,\"two\nlines\",\"5\"\" pipe\"\n4,short\n5,a,b,more\n", "{p:?}");
        assert_eq!(q(&["b.tsv", "--format", "csv"]), "k,v\n\"1,5\",q\n,\n"); assert_eq!(q(&["c.csv", "--format", "csv"]), "id,\"n\"\n1,\"q\"\n2, x\n"); // a CSV as it stands
        assert_eq!(q(&["m.tsv", "--format", "csv"]), format!("a,b,c\n{}", (0..5000).map(|i| format!("{i},{},\"{},5\"\n", i * 7919 % 1000, i % 9)).collect::<String>())); assert_eq!(q(&["m.tsv", "--format", "csv", "--where", "a = 7"]), "a,b,c\n7,433,\"7,5\"\n");
        assert_eq!(q(&["m.tsv"]), format!("a\tb\tc\n{many}")); assert!(q(&["a.csv"]).starts_with("id;name;note\r\n1;"));
        // names there are none: those that --select takes
        assert_eq!(q(&["n.csv", "--format", "csv"]), "c1,c2\n1,2\n3,4\n"); assert_eq!(q(&["n.csv"]), "1|2\n3|4\n"); assert_eq!(q(&["n.csv", "--header", "yes", "--format", "csv"]), "1,2\n3,4\n");
    }
    assert_eq!(t.none(&["query", "d.glass", "a.csv", "--format", "csv", "--where", "id > 9"]), "id,name,note\n");
}
#[test] fn parse_prints_the_parts() {
    let t = Dir::new("parts"); t.put("d/a.log", "took 5 ms on \"om 1\"\nother\ntook 12 ms on \"\"\ntook 7 ms on \"b,c\"\n"); t.ok(&["pack", "d"]); let line = "took {ms} ms on \"{host}\"";
    for p in [&[][..], &["--plain"]] { let q = |a: &[&str]| t.ok(&[&["query", "d.glass", "--parse"], a, p].concat());
        assert_eq!(q(&[line]), "ms,host\n5,om 1\n12,\n7,\"b,c\"\n"); assert_eq!(q(&[line]), q(&[line, "--format", "csv"])); assert_eq!(q(&[line, "-m", "1", "--skip", "1"]), "ms,host\n12,\n"); assert_eq!(q(&[line, "--sort", "ms desc", "--where", "ms > 5"]), "ms,host\n12,\n7,\"b,c\"\n");
        assert_eq!(q(&[line, "--select", "_text", "-m", "1"]), "_text\n\"took 5 ms on \"\"om 1\"\"\"\n"); assert_eq!(q(&[line, "--count"]), "3\n"); assert_eq!(q(&[line, "--count-by", "ms", "--sort", "ms"]), "ms,count\n5,1\n7,1\n12,1\n"); assert_eq!(q(&[line, "--json", "-m", "1"]), "{\"ms\":5,\"host\":\"om 1\"}\n");
        // without names there are no parts; a part may be called as a column that every row has; an expression names them too
        assert_eq!(q(&["took {} ms", "-m", "1"]), "took 5 ms on \"om 1\"\n"); assert_eq!(q(&["took {_line} ms on", "-m", "2"]), "_line\n5\n12\n"); assert_eq!(q(&[r"took (?P<n>\d)(\d?) (?P<unit>\w+)", "-m", "2"]), "n,unit\n5,ms\n1,ms\n");
    }
    let many: String = (0..70).map(|i| format!("{{p{i}}} ")).collect(); let many = many.trim(); t.put("e/a.log", format!("{}\n", vec!["x"; 70].join(" "))); t.ok(&["pack", "e"]); assert!(t.err(&["query", "e.glass", "--parse", many], "column").contains("--json")); assert_eq!(t.ok(&["query", "e.glass", "--parse", many, "--count"]), "1\n"); assert_eq!(t.ok(&["query", "e.glass", "--parse", many, "--select", "p69"]), "p69\nx\n");
}
#[test] fn grep_without_names() {
    let t = Dir::new("bare"); t.put("d/a.log", "one\ntwo\none\n"); t.put("d/b.log", "one\n"); t.ok(&["pack", "d"]); let g = |a: &[&str]| t.ok(&[&["grep"], a].concat());
    for h in ["-h", "--no-filename"] { assert_eq!(g(&[h, "one", "d.glass"]), "1:one\n3:one\n1:one\n"); assert_eq!(g(&[h, "-c", "one", "d.glass"]), "2\n1\n"); assert_eq!(g(&[h, "-C1", "two", "d.glass"]), "1-one\n2:two\n3-one\n"); assert_eq!(g(&[h, "two", "d.glass", "--json"]), "{\"line\":2,\"text\":\"two\"}\n"); assert_eq!(g(&[h, "-c", "two", "d.glass", "--json"]), "{\"count\":1}\n"); assert!(t.err(&["grep", h, "-l", "one", "d.glass"], "usage").contains("--no-filename (-h)")) }
    assert_eq!(g(&["-hi", "ONE", "d.glass", "-m", "1"]), "1:one\n"); assert_eq!(g(&["-h", "-H", "two", "d.glass"]), "a.log:2:two\n"); assert_eq!(g(&["-H", "-h", "two", "d.glass"]), "2:two\n"); assert_eq!(t.none(&["grep", "-h", "nope", "d.glass"]), "");
    assert!(g(&["--help"]).contains("Usage")); assert!(t.ok(&["query", "-h"]).contains("Usage")); assert!(t.err(&["grep", "-h"], "usage").contains("glass help grep"));
}

/// A folder with files of several kinds of names.
fn site(t: &Dir) { let _ = fs::remove_dir_all(t.at("d")); for f in ["a.log", "x.tmp", "web/a.log", "web/y.tmp", "web/tmp/k", "tmp/1", "tmp/deep/2", "e/z.tmp"] { t.put(&format!("d/{f}"), f) } }
#[test] fn exclude() {
    let t = Dir::new("exclude"); site(&t); symlink("a.log", t.at("d/link")).unwrap(); let names = |a: &str| t.ok(&["ls", a]).lines().map(String::from).collect::<Vec<_>>();
    // the patterns mean what they mean for `rm`: what it takes out of an archive of everything is what --exclude leaves out
    for x in [&["*.tmp"][..], &["/*.tmp"], &["tmp"], &["**/tmp"], &["tmp/"], &["**/tmp/"], &["/tmp"], &["web"], &["web/"], &["web/tmp"], &["web/**"], &["*.tmp", "a.log"], &["./web/a.log"], &["/a.log"], &["**/a.log"], &["link"], &["{a,b}.log"], &["*/tmp/*"], &["web/*/"], &["*"]] {
        let _ = fs::remove_file(t.at("all.glass")); t.ok(&["pack", "d", "-o", "all.glass"]); let all = names("all.glass").len(); t.ok(&[&["rm", "all.glass"], x].concat()); let mut a = vec!["pack", "d", "-o", "x.glass", "--force"]; for p in x { a.extend(["--exclude", p]) }
        let o = t.ok(&a); let n = names("x.glass").len(); assert!(o.contains(&format!("; left out: {} file", all - n)), "{x:?} {o}"); assert_eq!(t.ok(&["ls", "-l", "x.glass"]), t.ok(&["ls", "-l", "all.glass"]), "{x:?}"); t.ok(&["verify", "x.glass"]);
    }
    let (o, e) = t.both(&["pack", "d", "-o", "j.glass", "--exclude", "tmp", "--json"]); assert!(o.contains("\"excluded\":2,\"excluded_folders\":2}"), "{o}"); assert!(e.contains("**/tmp"), "{e}"); assert!(t.ok(&["pack", "d", "-o", "deep.glass", "--exclude", "deep"]).contains("left out: 1 file, 1 folder")); let (o, e) = t.both(&["pack", "d", "-o", "k.glass", "--exclude=*.nope"]); assert!(o.contains("left out: 0 files") && e.contains("'*.nope' fits nothing"), "{o} {e}"); let o = t.ok(&["pack", "d", "-o", "l.glass"]); assert!(!o.contains("left out"));
    for (x, code) in [("", "name"), ("/", "name"), ("./", "name"), ("a[", "glob")] { t.err(&["pack", "d", "-o", "no.glass", "--exclude", x], code); t.err(&["add", "l.glass", "d/.", "--exclude", x], code); } assert!(!t.at("no.glass").exists());
    // what is left out is not opened, and nothing about it is said; but it is not taken for lost
    if unsafe { libc::geteuid() } != 0 { fs::set_permissions(t.at("d/tmp"), fs::Permissions::from_mode(0)).unwrap(); fs::set_permissions(t.at("d/x.tmp"), fs::Permissions::from_mode(0)).unwrap(); assert_eq!(t.run(&["pack", "d", "-o", "m.glass"]).status.code(), Some(1)); let (o, e) = t.both(&["pack", "d", "-o", "n.glass", "--exclude", "/tmp", "--exclude", "x.tmp"]); assert_eq!(e, ""); assert!(o.contains("left out: 1 file, 1 folder (1 not looked into)"), "{o}"); for (f, m) in [("d/tmp", 0o755), ("d/x.tmp", 0o644)] { fs::set_permissions(t.at(f), fs::Permissions::from_mode(m)).unwrap() } }
    let (_, e) = t.both(&["pack", "d", "-o", "l.glass", "--force", "--exclude", "a.log"]); assert_eq!(e, "--exclude a.log is the one at the top, and others of that name went in; for every one: --exclude '**/a.log'\n"); fs::remove_file(t.at("d/web/a.log")).unwrap(); let (_, e) = t.both(&["pack", "d", "-o", "l.glass", "--force", "--exclude", "**/a.log"]); assert!(e.contains("web/a.log was only in the archive that was replaced"), "{e}");
    // the archive in the folder is none of the files, and the standard input is never read for nothing
    let (o, _) = t.both(&["pack", "d", "-o", "d/in.glass", "--force", "--exclude", "e"]); assert!(o.contains("left out: 1 file, 1 folder")); let (o, _) = t.both(&["add", "d/in.glass", "d/.", "--exclude", "*.glass"]); assert!(o.contains("left out: 0 files"), "{o}");
    let mut c = t.cmd(&["pack", "-", "--name", "s/x.log", "-o", "s.glass", "--exclude", "*.log"]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); let _ = c.stdin.take().unwrap().write_all(b"x"); let o = c.wait_with_output().unwrap(); assert!(o.status.code() == Some(2) && text(&o.stderr).contains("nothing was read")); assert!(!t.at("s.glass").exists());
    assert!(t.err(&["pack", "d", "-o", "l.glass", "--exclude", "it's"], "exists").contains("glass add l.glass d/. --exclude='it'\\''s'"));
}
#[test] fn exclude_and_add() {
    let t = Dir::new("exclude-add"); site(&t); t.ok(&["pack", "d", "--exclude", "*.tmp"]); t.put("d/new.log", "n"); let before = t.ok(&["ls", "d.glass"]);
    // what the archive has stays, also if a pattern fits it; a changed file that is left out is no conflict
    t.put("d/a.log", "changed"); t.err(&["add", "d.glass", "d/."], "exists"); let o = t.ok(&["add", "d.glass", "d/.", "--exclude", "/a.log", "--exclude", "*.tmp"]); assert!(o.contains("added 1 file; 4 already there") && o.contains("left out: 4 files"), "{o}"); assert_eq!(t.ok(&["ls", "d.glass"]), before.replace("tmp/1", "new.log\ntmp/1")); assert_eq!(t.ok(&["cat", "d.glass", "a.log"]), "a.log");
    // names are those in the archive, with --at and with the folder's own name
    t.ok(&["add", "d.glass", "d/web", "--at", "in/it", "--exclude", "/in/it/web/tmp"]); assert_eq!(t.ok(&["ls", "d.glass", "in"]), "in/it/web/a.log\nin/it/web/y.tmp\n"); let b = fs::read(t.at("d.glass")).unwrap(); let o = t.ok(&["add", "d.glass", "d/web", "--at", "tmp/x", "--exclude", "tmp"]); assert!(o.contains("added 0 files") && o.contains("left out: 3 files, 2 folders"), "{o}"); assert!(fs::read(t.at("d.glass")).unwrap() == b);
}
#[test] fn exclude_and_delete() {
    let t = Dir::new("exclude-delete"); let all = |a: &str| t.ok(&["ls", a]).lines().map(String::from).collect::<Vec<_>>();
    site(&t); let o = t.both(&["pack", "d", "--delete-originals", "--exclude", "*.tmp"]); assert!(o.0.contains("left out: 3 files") && o.0.contains("deleted 5 files") && o.1 == "d stays, with what --exclude left out\n", "{o:?}"); assert_eq!(tree(&t.at("d")), ["e/z.tmp", "web/y.tmp", "x.tmp"]); assert!(!t.at("d/tmp").exists() && !t.at("d.glass-deleting").exists()); assert_eq!(all("d.glass"), ["a.log", "tmp/1", "tmp/deep/2", "web/a.log", "web/tmp/k"]);
    // the same with add: also what was there already goes, and the folder too if nothing is left
    site(&t); t.ok(&["pack", "d", "-o", "b.glass"]); let o = t.ok(&["add", "b.glass", "d/.", "--delete-originals", "--exclude", "tmp"]); assert!(o.contains("deleted 6 files"), "{o}"); assert_eq!(tree(&t.at("d")), ["tmp/1", "tmp/deep/2"]);
    // a pattern that fits nothing may be misspelled: what it was to spare must not go
    site(&t); for a in [&["pack", "d", "-o", "c.glass"][..], &["add", "b.glass", "d"]] { let b = fs::read(t.at("b.glass")).unwrap(); let e = t.err(&[a, &["--delete-originals", "--exclude", "*.tmp", "--exclude", "d2/keep"]].concat(), "no-match"); assert!(e.contains("d2/keep"), "{e}"); assert_eq!(tree(&t.at("d")).len(), 8); assert!(!t.at("c.glass").exists() && fs::read(t.at("b.glass")).unwrap() == b) } let o = t.ok(&["pack", "d", "-o", "c0.glass", "--delete-originals", "--exclude", "tmp", "--exclude", "deep"]); assert!(o.contains("left out: 2 files"), "{o}"); // one that fits only in a folder that is left out fits
    // the same file under two inputs, left out under one of its names
    site(&t); let o = t.run(&["pack", "d/web/a.log", "d/web", "d", "-o", "e.glass", "--delete-originals", "--exclude", "/d/web"]); assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stderr).contains("kept a.log: --exclude leaves it out as d/web/a.log"), "{}", text(&o.stderr)); assert_eq!(tree(&t.at("d")), ["web/a.log", "web/tmp/k", "web/y.tmp"]);
    site(&t); symlink("d", t.at("way")).unwrap(); let o = t.run(&["pack", "way/web/a.log", "d", "-o", "f.glass", "--delete-originals", "--exclude", "d/web"]); assert_eq!(o.status.code(), Some(1)); assert!(t.at("d/web/a.log").exists());
    // something new beside what was left out is still told
    site(&t); let o = t.ok(&["pack", "d", "-o", "g.glass", "--delete-originals", "--exclude", "*"]); assert!(o.contains(": 0 files") && o.contains("deleted 0 files"), "{o}"); assert_eq!(tree(&t.at("d")).len(), 8);
}
