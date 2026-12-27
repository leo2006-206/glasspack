//! What the UX review of 2026-12-22 found (docs/UX.md): small slips must give an error or a note, never a plausible wrong number.
//! `GLASS_BIN=/path/to/other/glass` runs them on another build: on the one from before the fixes each of them fails.
use std::{ffi::OsStr, fs, io::Read, os::unix::fs::{symlink, MetadataExt, PermissionsExt}, path::{Path, PathBuf}, process::{Command, Output, Stdio}, time::{Duration, Instant}};
mod speed;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ux-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn cmd(&self, args: &[&OsStr]) -> Command {
        let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(args).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")); c
    }
    fn run(&self, args: &[&OsStr]) -> Output { within(20, self.cmd(args)) }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
fn clean(p: &Path) { let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(p).output(); let _ = fs::remove_dir_all(p); }
/// Runs a command; kills it and fails after `secs` seconds.
fn within(secs: u64, mut c: Command) -> Output {
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); let secs = secs * speed::slack() as u64; let end = Instant::now() + Duration::from_secs(secs);
    fn all(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> { std::thread::spawn(move || { let mut v = vec![]; let _ = r.read_to_end(&mut v); v }) }
    let (o, e) = (all(p.stdout.take().unwrap()), all(p.stderr.take().unwrap()));
    let status = loop { if let Some(s) = p.try_wait().unwrap() { break s } if Instant::now() > end { let _ = p.kill(); let _ = p.wait(); panic!("still running after {secs} s: {c:?}") } std::thread::sleep(Duration::from_millis(2)) };
    Output { status, stdout: o.join().unwrap(), stderr: e.join().unwrap() }
}
macro_rules! glass { ($d:expr, $($a:expr),*) => { $d.run(&[$(AsRef::<OsStr>::as_ref(&$a)),*]) } }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn ok(o: Output) -> String { assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr)); text(&o.stdout) }
/// A query that finds no rows ends with 1, as grep does.
fn none(o: Output) -> String { assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr)); text(&o.stdout) }
fn err(o: Output, code: &str) -> String { let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{:?} {} {e}", o.status, text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
fn put(p: &Path, b: impl AsRef<[u8]>) { fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }

/// A folder with orders, a log, events and an archive of it, `d.glass`.
fn project(name: &str) -> Dir {
    let t = Dir::new(name); let mut csv = String::from("order id,country,Total,note\n");
    for i in 0..500 { csv += &format!("{i},{},{}.5,{}\n", ["UK", "DE"][i % 2], i, ["", "gift", "\"a, b\"", "\"say \"\"hi\"\"\"", ""][i % 5]) }
    put(&t.at("d/data/orders.csv"), csv); put(&t.at("d/data/more.csv"), "id,total\n1,900\n");
    let mut log = String::new(); for i in 0..3000 { log += &format!("GET /a status={} took {} ms\n", [200, 500][(i % 10 == 0) as usize], i % 700); if i % 100 == 0 { log += "ERROR Timeout of pay\n" } }
    put(&t.at("d/logs/web.log"), log); put(&t.at("d/ev.jsonl"), "{\"tool\":{\"name\":\"Bash\"},\"error\":null}\n{\"tool\":{\"name\":\"Read\"},\"error\":\"x\"}\n");
    ok(glass!(t, "pack", "d")); t
}
fn notes(o: &Output) -> String { text(&o.stderr) }

/// Where the index of an archive begins, and the middle of the blocks that stand between it and its copy.
fn at_index(b: &[u8]) -> usize { u64::from_le_bytes(b[b.len() - 56..b.len() - 48].try_into().unwrap()) as usize }
#[allow(dead_code)] fn in_block(b: &[u8]) -> usize { (u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize + at_index(b)) / 2 }
#[test] fn numbers_in_quotes_are_numbers_for_less_and_more() {
    let t = project("numbers"); let c = |w: &str| ok(glass!(t, "query", "d.glass", "orders.csv", "-c", "-w", w)).trim().to_string();
    for w in ["Total > '400'", "Total > \"400\"", "Total > 400", "Total between 400 and 9999"] { assert_eq!(c(w), "100", "{w}") }
    assert_eq!(none(glass!(t, "query", "d.glass", "orders.csv", "-c", "-w", "Total = '400'")), "0\n"); assert_eq!(c("Total = '400.5'"), "1");
    assert!(err(glass!(t, "query", "d.glass", "orders.csv", "-c", "-w", "Total > 400ms"), "where").contains("write 400"));
}
#[test] fn equal_to_nothing_finds_empty_values() {
    let t = project("empty"); let c = |g: &str, w: &str| ok(glass!(t, "query", "d.glass", g, "-c", "-w", w)).trim().to_string();
    for w in ["note = ''", "note is null", "note in ('')", "not note != ''"] { assert_eq!(c("orders.csv", w), "200", "{w}") }
    assert_eq!(c("orders.csv", "note != ''"), "300"); assert_eq!((c("ev.jsonl", "error = ''"), c("ev.jsonl", "error != ''")), ("1".into(), "1".into()));
}
#[test] fn last_lines() {
    let t = project("last"); assert_eq!(ok(glass!(t, "cat", "d.glass", "logs/web.log", "--lines", "-3")), ok(glass!(t, "cat", "d.glass", "logs/web.log", "--lines", "-3:")));
}
#[test] fn names_that_match_nothing() {
    let t = project("names"); put(&t.at("local.csv"), "a,b\n1,2\n");
    for a in [&["grep", "x", "d.glass"][..], &["query", "d.glass"], &["ls", "d.glass"], &["schema", "d.glass"], &["unpack", "d.glass"]] {
        let mut v: Vec<&OsStr> = a.iter().map(|x| x.as_ref()).collect(); v.extend(["orders.csv", "nofile*"].map(OsStr::new)); err(t.run(&v), "no-match");
    }
    assert!(!t.at("d.glass-partial").exists());
    assert!(err(glass!(t, "query", "d.glass", "*.csv", "Total > 400"), "no-match").contains("--where"));
    assert!(err(glass!(t, "query", "d.glass", "local.csv"), "no-match").contains("quotes"));
    for (n, want) in [("d/logs/web.log", "logs/web.log"), ("d/logs", "did you mean logs?"), ("web.lgo", "logs/web.log")] { assert!(err(glass!(t, "ls", "d.glass", n), "no-match").contains(want), "{n}") }
    assert_eq!(ok(glass!(t, "ls", "d.glass", "/ev.jsonl")), "ev.jsonl\n"); assert_eq!(ok(glass!(t, "cat", "d.glass", "logs")), ok(glass!(t, "cat", "d.glass", "logs/**")));
    put(&t.at("e/a[1].log"), "x\n"); ok(glass!(t, "pack", "e")); assert_eq!(ok(glass!(t, "ls", "e.glass", "a[1].log")), "a[1].log\n");
}
#[test] fn archive_names() {
    let t = project("archives"); assert!(err(glass!(t, "ls", "d"), "not-glass").contains("d.glass")); fs::rename(t.at("d.glass"), t.at("project.glass")).unwrap();
    assert!(err(glass!(t, "ls", "projct.glass"), "io").contains("project.glass")); assert!(err(glass!(t, "grep", "project.glass", "Timeout"), "io").contains("glass grep Timeout project.glass"));
}
#[test] fn lines_that_do_not_fit_are_counted() {
    let t = project("fit"); let q = |p: &str, plain: bool| { let mut a = vec!["query", "d.glass", "web.log", "-c", "-p", p]; if plain { a.push("--plain") } let o = t.run(&a.iter().map(OsStr::new).collect::<Vec<_>>()); let n = notes(&o); (if p.starts_with("took") { ok(o) } else { none(o) }, n) };
    for plain in [false, true] {
        let (n, e) = q("took {ms} ms", plain); assert_eq!(n, "3000\n"); assert!(e.contains("30 of 3030 lines do not fit"), "{e}");
        let (n, e) = q("stat={x}", plain); assert_eq!(n, "0\n"); assert!(e.contains("no line fits"), "{e}");
    }
    err(glass!(t, "query", "d.glass", "web.log", "-p", "{a} {a}"), "parse"); err(glass!(t, "query", "d.glass", "web.log", "-p", "{1}"), "parse");
}
#[test] fn columns() {
    let t = project("columns"); let o = glass!(t, "query", "d.glass", "*.csv", "-c", "-w", "Total > 400"); assert!(notes(&o).contains("1 of 2 CSV files have no column 'Total'") && notes(&o).contains("'total'"), "{}", notes(&o)); assert_eq!(ok(o), "100\n");
    assert!(err(glass!(t, "query", "d.glass", "orders.csv", "-w", "total > 1"), "no-column").contains("did you mean Total"));
    assert!(err(glass!(t, "query", "d.glass", "orders.csv", "-w", "order id > 1"), "where").contains("\"order id\""));
    assert!(notes(&glass!(t, "query", "d.glass", "ev.jsonl", "-c", "-w", "tool = Bash")).contains("tool.name"));
    let o = glass!(t, "query", "d.glass", "ev.jsonl", "-c", "-w", "name = Bash"); assert_eq!(text(&o.stdout), ""); err(o, "no-column");
    assert!(notes(&glass!(t, "query", "d.glass", "orders.csv", "-w", "country = 'uk'")).contains("no row meets"));
    assert!(ok(glass!(t, "schema", "d.glass", "orders.csv")).contains("say \"hi\""));
}
#[test] fn schema_says_what_it_hides() {
    let t = Dir::new("shapes"); put(&t.at("d/a.log"), (0..13u8).map(|i| format!("{} done\n", ((b'a' + i) as char).to_string().repeat(4)).repeat(20 - i as usize)).collect::<String>()); ok(glass!(t, "pack", "d"));
    assert!(notes(&glass!(t, "schema", "d.glass")).contains("3 rarer shapes")); assert!(!notes(&glass!(t, "schema", "d.glass", "--all")).contains("rarer"));
}
#[test] fn grep_habits() {
    let t = project("grep"); let none = glass!(t, "grep", r"Timeout\|GET", "d.glass"); assert_eq!(none.status.code(), Some(1)); assert!(notes(&none).contains("without a backslash"));
    assert!(notes(&glass!(t, "grep", "timeout", "d.glass")).contains("-i")); assert_eq!(ok(glass!(t, "grep", "-rnE", "Timeout", "d.glass")), ok(glass!(t, "grep", "Timeout", "d.glass")));
    put(&t.at("d/b.log"), "Timeout\n"); ok(glass!(t, "add", "d.glass", "d/.")); assert!(notes(&glass!(t, "grep", "-c", "Timeout", "d.glass")).contains("31 lines in 2 files"));
    // context before and after, against the lines themselves
    let l: Vec<String> = fs::read_to_string(t.at("d/logs/web.log")).unwrap().lines().map(String::from).collect();
    for (a, b) in [(0usize, 2usize), (3, 0), (60, 45), (1, 99)] {
        let want = (0..l.len()).filter(|&i| (i.saturating_sub(a)..=(i + b).min(l.len() - 1)).any(|j| l[j].contains("Timeout"))).map(|i| format!("{}{}", i + 1, l[i])).collect::<Vec<_>>();
        let o = ok(glass!(t, "grep", "Timeout", "d.glass", "web.log", "--all", "-A", a.to_string(), "-B", b.to_string()));
        let got = o.lines().filter(|x| *x != "--").map(|x| { let x = &x["logs/web.log".len() + 1..]; let k = x.find([':', '-']).unwrap(); format!("{}{}", &x[..k], &x[k + 1..]) }).collect::<Vec<_>>(); assert_eq!(got, want, "-A {a} -B {b}");
    }
}
#[test] fn wrong_arguments() {
    let t = project("usage");
    for (a, want) in [(&["pack", "d", "--delete"][..], "--delete-originals"), (&["pack", "d", "x.glass"], "-o"), (&["pack"], "glass pack <INPUT>..."), (&["tail", "d.glass", "-c", "5"], "glass cat"), (&["d.glass"], "glass ls d.glass"), (&["d"], "glass pack d"), (&["query", "d.glass", "--desc"], "--sort"), (&["query", "d.glass", "--distinct"], "--count-by"), (&["diff", "d.glass", "d"], "glass verify ARCHIVE FOLDER"), (&["grep", "x", "d.glass", "--contxt", "1"], "--context")] {
        let e = err(t.run(&a.iter().map(OsStr::new).collect::<Vec<_>>()), "usage"); assert!(e.contains(want), "{a:?} {e}");
    }
    let o = glass!(t, "ls", "--json"); assert!(notes(&o).starts_with("{\"error\":\"usage\"") && notes(&o).lines().count() == 1, "{}", notes(&o)); assert_eq!(o.status.code(), Some(2));
    assert_eq!(glass!(t, "--help").status.code(), Some(0)); assert!(ok(glass!(t, "extract", "d.glass", "ev.jsonl", "-C", "out")).contains("1 file,")); assert!(ok(glass!(t, "list", "d.glass")).contains("ev.jsonl"));
}
#[test] fn damage_names_the_files() {
    let t = project("damage"); let mut b = fs::read(t.at("d.glass")).unwrap(); let k = in_block(&b); for x in &mut b[k..k + 8] { *x ^= 0x55 } put(&t.at("bad.glass"), b);
    let o = glass!(t, "verify", "bad.glass"); let bad: Vec<String> = text(&o.stdout).lines().map(|l| l.strip_prefix("damaged: ").unwrap().split("  ").next().unwrap().to_string()).collect(); assert!(!bad.is_empty()); assert!(err(o, "damaged").contains(" damaged, the other "));
    for f in ok(glass!(t, "ls", "bad.glass")).lines() { assert_eq!(glass!(t, "cat", "bad.glass", f).status.success(), !bad.iter().any(|b| b == f), "{f}") }
}

// Three open points of a review.

fn mode(p: &Path, m: u32) { fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap() }
fn root() -> bool { unsafe { libc::geteuid() == 0 } }
/// Everything in a folder: names, kinds, permissions, times and contents.
fn state(p: &Path) -> Vec<(String, u32, i64, i64, Vec<u8>)> {
    let (mut v, mut todo) = (vec![], vec![p.to_path_buf()]);
    while let Some(d) = todo.pop() { for e in fs::read_dir(&d).unwrap() { let e = e.unwrap(); let (q, m) = (e.path(), e.metadata().unwrap());
        let c = if m.is_dir() { todo.push(q.clone()); vec![] } else if m.is_symlink() { fs::read_link(&q).unwrap().into_os_string().into_encoded_bytes() } else { fs::read(&q).unwrap() };
        v.push((q.strip_prefix(p).unwrap().to_str().unwrap().into(), m.mode(), m.mtime(), m.mtime_nsec(), c)) } }
    v.sort(); v
}
#[test] fn verify_against_the_folder() {
    let t = project("same"); let v = |a: &[&str]| { let o = t.run(&[&["verify", "d.glass", "d"], a].concat().iter().map(OsStr::new).collect::<Vec<_>>()); (o.status.code(), text(&o.stdout), notes(&o)) };
    let (c, o, e) = v(&[]); assert_eq!((c, &e[..]), (Some(0), "")); assert!(o.contains("d holds the same 4 files"), "{o}"); assert!(v(&["--json"]).1.contains("\"equal\":true"));
    // other content with the same size and time; another size; a link and a folder in place of a file; new, gone, and an empty folder
    let f = t.at("d/data/orders.csv"); let time = fs::metadata(&f).unwrap().modified().unwrap(); let mut b = fs::read(&f).unwrap(); let k = b.len() - 3; b[k] ^= 1; fs::write(&f, b).unwrap(); fs::File::open(&f).unwrap().set_modified(time).unwrap();
    put(&t.at("d/new.txt"), "n"); fs::create_dir(t.at("d/none")).unwrap(); fs::remove_file(t.at("d/ev.jsonl")).unwrap(); fs::create_dir(t.at("d/ev.jsonl")).unwrap(); fs::remove_file(t.at("d/data/more.csv")).unwrap(); fs::File::open(t.at("d/logs/web.log")).unwrap().set_modified(time + Duration::from_secs(5)).unwrap();
    let want = "changed: data/orders.csv\nchanged: ev.jsonl\nnot in the archive: new.txt\nnot in the archive: none\nnot in the folder: data/more.csv\n"; let (c, o, e) = v(&[]);
    assert_eq!(c, Some(1)); assert!(o.starts_with(want) && o.contains("1 the same, 2 changed, 2 not in the archive, 1 not in the folder") && !o.contains("all that the folder"), "{o}"); assert!(e.contains("1 of the same files has another time"), "{e}"); assert_eq!(v(&["-j", "1"]).1, o);
    let (c, o, _) = v(&["--json"]); assert_eq!(c, Some(1)); assert!(o.contains("{\"file\":\"data/more.csv\",\"state\":\"missing\"}") && o.contains("\"equal\":false,\"same\":1,\"changed\":2,\"new\":2,\"missing\":1,\"unread\":0"), "{o}");
    // files that are only in the archive: nothing in the folder would be lost
    ok(glass!(t, "pack", "d", "-o", "e.glass")); fs::remove_file(t.at("d/new.txt")).unwrap(); let o = glass!(t, "verify", "e.glass", "d"); assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stdout).contains("all that the folder holds is in the archive"));
    // the archive itself does not count; links are compared by where they lead
    symlink("a", t.at("d/link")).unwrap(); ok(glass!(t, "pack", "d", "-o", "d/in.glass")); ok(glass!(t, "verify", "d/in.glass", "d")); fs::remove_file(t.at("d/link")).unwrap(); symlink("b", t.at("d/link")).unwrap(); assert!(text(&glass!(t, "verify", "d/in.glass", "d").stdout).starts_with("changed: link\n"));
    if !root() { // what cannot be read is neither the same nor gone
        mode(&f, 0); mode(&t.at("d/logs"), 0); let o = glass!(t, "verify", "d/in.glass", "d"); mode(&f, 0o644); mode(&t.at("d/logs"), 0o755);
        assert_eq!(o.status.code(), Some(1)); assert!(text(&o.stdout).contains("cannot read: data/orders.csv\ncannot read: logs/web.log\n"), "{}", text(&o.stdout));
    }
    err(glass!(t, "verify", "d.glass", "nofolder"), "io"); err(glass!(t, "verify", "d.glass", "d/data/orders.csv"), "folder"); assert!(notes(&glass!(t, "verify", "d.glass", "d/data")).contains("no name is on both sides"));
    let mut b = fs::read(t.at("d.glass")).unwrap(); let k = in_block(&b); for x in &mut b[k..k + 8] { *x ^= 0x55 } put(&t.at("bad.glass"), b); let o = glass!(t, "verify", "bad.glass", "d"); assert!(text(&o.stdout).contains("damaged: ")); err(o, "damaged");
}
#[test] fn sort_and_count_by() {
    let t = Dir::new("sort"); put(&t.at("s/a.csv"), "id,host,ms\n1,b,10\n2,a,9.5\n3,,n/a\n4,b,\n5,\"\",-1\n6,a,100\n7,b,9.50\n"); put(&t.at("s/b.csv"), "id,count\n8,x\n9,x\n"); put(&t.at("s/e.jsonl"), "{\"t\":{\"n\":\"B\"}}\n{\"t\":{\"n\":\"A\"}}\n{\"t\":null}\n{\"t\":{\"n\":\"\"}}\n{\"t\":{\"n\":\"B\"}}\n"); put(&t.at("s/x.log"), "took 5 ms on h2\ntook 31 ms on h1\ntook 4 ms on h1\n"); ok(glass!(t, "pack", "s"));
    let q = |a: &[&str]| { let v: Vec<&OsStr> = ["query", "s.glass"].iter().chain(a).map(OsStr::new).collect(); ok(t.run(&v)) }; let ids = |s: &str| q(&["a.csv", "--select", "id", "--sort", s]).lines().skip(1).collect::<String>();
    // numbers, then text, then nothing, in both directions; equal ones in the order of the file
    for s in ["ms", "ms asc", "\"ms\" ASC"] { assert_eq!(ids(s), "5271634", "{s}") } for s in ["ms desc", "-ms", "ms DESC"] { assert_eq!(ids(s), "6127534", "{s}") }
    assert_eq!(ids("_line desc"), "7654321"); assert_eq!(q(&["a.csv", "--sort", "ms desc", "-m", "1"]), "id,host,ms\n6,a,100\n"); assert_eq!(q(&["a.csv", "--sort", "-ms", "-m", "2", "--skip", "1", "--select", "id", "--json"]), "{\"id\":1}\n{\"id\":2}\n");
    // no value and empty text are one
    assert_eq!(q(&["a.csv", "--count-by", "host"]), "host,count\nb,3\na,2\n,2\n"); assert_eq!(q(&["a.csv", "--count-by", "host", "--json", "--sort", "host desc"]), "{\"host\":\"b\",\"count\":3}\n{\"host\":\"a\",\"count\":2}\n{\"host\":null,\"count\":2}\n");
    assert_eq!(q(&["e.jsonl", "--count-by", "t.n"]), "t.n,count\nB,2\n,2\nA,1\n"); assert_eq!(q(&["b.csv", "--count-by", "count"]), "count,_count\nx,2\n"); assert_eq!(q(&["b.csv", "--count-by", "id", "--where", "id > 8"]), "id,count\n9,1\n");
    assert_eq!(q(&["*.csv", "--count-by", "_file,host", "--sort", "count", "-m", "1"]), "_file,host,count\na.csv,,2\n"); assert_eq!(q(&["x.log", "--parse", "took {ms} ms on {h}", "--count-by", "h", "--sort", "h"]), "h,count\nh1,2\nh2,1\n"); assert_eq!(q(&["x.log", "--parse", "took {ms} ms on {h}", "--sort", "ms desc", "-m", "1"]), "ms,h\n31,h1\n");
    assert_eq!(none(glass!(t, "query", "s.glass", "a.csv", "--count-by", "host", "--where", "id > 99")), "host,count\n");
    assert!(notes(&glass!(t, "query", "s.glass", "a.csv", "--count-by", "id", "-m", "2")).contains("2 of 7 different values shown")); assert!(notes(&glass!(t, "query", "s.glass", "a.csv", "--sort", "id", "-m", "2")).contains("2 of 7 rows shown"));
    let bad = |a: &[&str], c: &str| { let v: Vec<&OsStr> = ["query", "s.glass"].iter().chain(a).map(OsStr::new).collect(); err(t.run(&v), c) };
    bad(&["*.csv", "--sort", "id"], "columns"); bad(&["a.csv", "--sort", "id, ms"], "column"); bad(&["a.csv", "--count-by", "host", "--sort", "ms"], "column"); assert!(bad(&["a.csv", "--sort", "Ms"], "no-column").contains("did you mean ms")); bad(&["a.csv", "--count-by", "host", "-c"], "usage"); bad(&["a.csv", "--count-by", "host", "--select", "id"], "usage");
}
/// What a killed `unpack` leaves: a folder with the mark of glasspack in it (tests/partial.rs has real ones).
fn left(p: &Path, name: &str, b: &str) { put(&p.join("files").join(name), b); fs::write(p.join("glass-unpack.txt"), format!("working folder of glass unpack, inode {}\n", std::os::unix::fs::MetadataExt::ino(&fs::metadata(p).unwrap()))).unwrap() }
#[test] fn unpack_into_a_folder() {
    let t = project("into"); mode(&t.at("d/logs"), 0o750); symlink("ev.jsonl", t.at("d/link")).unwrap(); fs::create_dir_all(t.at("d/x/y")).unwrap(); put(&t.at("d/x/y/z.txt"), "z"); mode(&t.at("d/x/y"), 0o555); ok(glass!(t, "pack", "d", "--force")); let all = state(&t.at("d"));
    // a folder with other files: they stay, everything else comes back as it was
    put(&t.at("o/mine.txt"), "mine"); put(&t.at("o/data/mine.csv"), "a"); mode(&t.at("o/data"), 0o700); ok(glass!(t, "unpack", "d.glass", "-o", "o")); let now = state(&t.at("o"));
    for x in &all { if x.0 != "data" { assert!(now.contains(x), "{}", x.0) } } assert_eq!(now.len(), all.len() + 2); assert_eq!(fs::metadata(t.at("o/data")).unwrap().mode() & 0o777, 0o700); assert_eq!(fs::read(t.at("o/mine.txt")).unwrap(), b"mine");
    // anything in the way: nothing is changed at all
    let same = |o: Output, want: &str| { let e = err(o, "exists"); assert!(e.contains(want), "{e}"); assert!(state(&t.at("o")) == now) };
    same(glass!(t, "unpack", "d.glass", "-o", "o"), "6 files in o would be overwritten"); fs::rename(t.at("d.glass"), t.at("o.glass")).unwrap(); same(glass!(t, "unpack", "o.glass"), "-o o"); same(glass!(t, "unpack", "o.glass", "link", "-o", "o"), "1 file in o would be overwritten, so nothing was unpacked: link");
    // what is gone comes back by name, and then the two are the same
    fs::remove_file(t.at("d/link")).unwrap(); fs::remove_dir_all(t.at("d/data")).unwrap(); ok(glass!(t, "unpack", "o.glass", "link", "data", "-o", "d")); ok(glass!(t, "verify", "o.glass", "d")); assert!(state(&t.at("d")) == all);
    // a link in place of a folder is not followed; a file in place of a folder, and a folder in place of a file, are in the way too
    fs::create_dir(t.at("p")).unwrap(); fs::create_dir(t.at("away")).unwrap(); symlink("../away", t.at("p/data")).unwrap(); err(glass!(t, "unpack", "o.glass", "-o", "p"), "exists"); assert_eq!(fs::read_dir(t.at("away")).unwrap().count(), 0); assert_eq!(state(&t.at("p")).len(), 1);
    put(&t.at("r/logs"), "a file"); assert!(err(glass!(t, "unpack", "o.glass", "-o", "r"), "exists").contains("logs")); fs::create_dir_all(t.at("u/ev.jsonl")).unwrap(); err(glass!(t, "unpack", "o.glass", "-o", "u"), "exists"); assert_eq!((state(&t.at("r")).len(), state(&t.at("u")).len()), (1, 1));
    // what an interrupted run left is removed; a damaged file leaves nothing; so does a folder that cannot be written to, though others were moved already
    put(&t.at("k/a.txt"), "a"); left(&t.at("k/.glass-partial"), "old", "x"); ok(glass!(t, "unpack", "o.glass", "-o", "k")); assert!(!t.at("k/.glass-partial").exists()); assert_eq!(state(&t.at("k")).len(), all.len() + 1);
    put(&t.at("w/a.txt"), "a"); let mut b = fs::read(t.at("o.glass")).unwrap(); let k = in_block(&b); for x in &mut b[k..k + 8] { *x ^= 0x55 } put(&t.at("bad.glass"), b); err(glass!(t, "unpack", "bad.glass", "data/orders.csv", "-o", "w"), "damaged"); assert_eq!(state(&t.at("w")).len(), 1);
    if !root() { fs::create_dir(t.at("w/logs")).unwrap(); mode(&t.at("w/logs"), 0o555); let before: Vec<_> = state(&t.at("w")).into_iter().map(|x| (x.0, x.1)).collect(); err(glass!(t, "unpack", "o.glass", "-o", "w"), "io"); assert_eq!(state(&t.at("w")).into_iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), before) }
    let mut c = t.cmd(&["unpack", "../o.glass", "-o", "."].map(OsStr::new)); fs::create_dir(t.at("here")).unwrap(); c.current_dir(t.at("here")); ok(within(20, c)); ok(glass!(t, "verify", "o.glass", "here"));
}

// The second review, 2026-12-23 (docs/UX.md): on the build of 7265bfc each of them fails.

#[test] fn more_slips() {
    let t = project("slips"); fs::create_dir(t.at("other")).unwrap(); put(&t.at("other/x"), "x");
    for (a, code, want) in [(&["query", "d.glass", "orders.csv", "--top", "5"][..], "usage", "--limit"), (&["query", "d.glass", "orders.csv", "-n", "5"], "usage", "--limit"), (&["unpack", "d.glass", "-o", "d", "--force"], "usage", "never overwrites"), (&["unpack", "d.glass", "-f"], "usage", "never overwrites"),
        (&["verify", "d", "d.glass"], "not-glass", "glass verify d.glass d"), (&["verify", "d.glass", "d", "*.log"], "usage", "whole folder"), (&["unpack", "d.glass", "-o", "no/such/place"], "io", "there is no folder no/such"), (&["query", "d.glass", "orders.csv", "--count", "country"], "no-match", "--count-by country")] {
        let e = err(t.run(&a.iter().map(OsStr::new).collect::<Vec<_>>()), code); assert!(e.contains(want), "{a:?} {e}");
    }
    assert_eq!(ok(glass!(t, "query", "d.glass", "orders.csv", "--sort", "Total descending", "-m", "1", "--select", "Total")), "Total\n499.5\n"); assert_eq!(ok(glass!(t, "query", "d.glass", "orders.csv", "--sort", "Total ascending", "-m", "1", "--select", "Total")), "Total\n0.5\n");
}
#[test] fn columns_that_only_one_kind_of_file_has() {
    let t = project("kinds"); let o = glass!(t, "query", "d.glass", "orders.csv", "ev.jsonl", "--count-by", "country"); assert!(notes(&o).contains("no JSON file has a value in 'country', so it is empty there"), "{}", notes(&o)); assert!(ok(o).contains(",2\n"));
    let o = glass!(t, "query", "d.glass", "orders.csv", "ev.jsonl", "--count-by", "tool.name"); assert!(notes(&o).contains("no CSV file has a column 'tool.name', so it is empty there"), "{}", notes(&o)); ok(o);
    assert_eq!(notes(&glass!(t, "query", "d.glass", "ev.jsonl", "--count-by", "tool.name")), ""); assert_eq!(notes(&glass!(t, "query", "d.glass", "orders.csv", "--count-by", "country")), "");
}
