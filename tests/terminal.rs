//! What a person sees: the program runs in a pty, and the screen is read as an xterm shows it.
//! `GLASS_BIN=/path/to/other/glass` runs the tests on another build.
use std::{fs, io::Read, os::fd::{AsRawFd, FromRawFd}, path::{Path, PathBuf}, process::{Command, Stdio}};

struct Dir(PathBuf);
/// Where an output of the program goes.
#[derive(Clone, Copy, PartialEq)]
enum To { Screen, Pipe }
use To::*;
mod speed;
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("term-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).env("NO_COLOR", "1").env("TERM", "xterm").stdin(Stdio::null()); c }
    /// Through pipes: both outputs.
    fn piped(&self, a: &[&str]) -> (String, String) { let o = self.cmd(a).output().unwrap(); (text(&o.stdout), text(&o.stderr)) }
    /// What the terminal gets, and the pipe, if one of the two goes there.
    fn term(&self, cols: u16, a: &[&str], out: To, err: To, set: &dyn Fn(&mut Command)) -> (String, String) {
        let (mut m, mut s) = (0, 0); let size = libc::winsize { ws_row: 24, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }; assert_eq!(unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), &size) }, 0);
        let (mut master, slave) = unsafe { (fs::File::from_raw_fd(m), fs::File::from_raw_fd(s)) }; let to = |t: To| if t == Screen { slave.try_clone().unwrap().into() } else { Stdio::piped() };
        for fd in [master.as_raw_fd(), slave.as_raw_fd()] { unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) }; }
        let mut c = self.cmd(a); c.stdout(to(out)).stderr(to(err)); set(&mut c); let mut p = c.spawn().unwrap(); drop(c); drop(slave);
        let (a, b) = (p.stdout.take(), p.stderr.take()); let other = std::thread::spawn(move || { let mut t = vec![]; if let Some(mut a) = a { a.read_to_end(&mut t).unwrap(); } if let Some(mut b) = b { b.read_to_end(&mut t).unwrap(); } t });
        let mut t = vec![]; let mut b = [0; 65536]; while let Ok(n) = master.read(&mut b) { if n == 0 { break } t.extend_from_slice(&b[..n]) } p.wait().unwrap(); (text(&t).replace("\r\n", "\n"), text(&other.join().unwrap()))
    }
    fn see(&self, cols: u16, a: &[&str]) -> String { self.term(cols, a, Screen, Screen, &|_| {}).0 }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
fn clean(p: &Path) { let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(p).output(); let _ = fs::remove_dir_all(p); }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
/// Each line of these pages fits, except a command that is there to be copied.
fn fits(t: &str, cols: usize) { for l in t.lines() { assert!(l.chars().count() <= cols || l.contains("glass ") || l.split_whitespace().count() == 1, "{cols}: {l}") } }
fn project(name: &str) -> Dir {
    let t = Dir::new(name); t.put("d/a.log", (1..=30).map(|i| format!("line {i} took {} ms\n", i * 3)).collect::<String>()); t.put("d/open.log", "one\nlast"); t.put("d/x/open2.log", "end"); t.put("d/x/closed.log", "end\n");
    t.put("d/t.csv", format!("host,ms,note\n{}", (1..=9).map(|i| format!("om{},{}.5,{}\n", i % 3, i * i, "word ".repeat(i * 4).trim())).collect::<String>())); t.put("d/u.jsonl", "{\"a\":1,\"b\":[1,2]}\n{\"a\":2}\n");
    t.put("d/wide.csv", format!("{}\n{}\n", (0..22).map(|i| format!("column{i}")).collect::<Vec<_>>().join(","), (0..22).map(|i| format!("{i}00.25")).collect::<Vec<_>>().join(","))); t.piped(&["pack", "d"]); t
}

/// Help, examples and messages: whole words, inside the window, the rest of a line under its own column. All words are there.
#[test] fn words_stay_whole() {
    let t = project("words"); let words = |s: &str| s.split_whitespace().map(|w| w.to_string()).collect::<Vec<_>>(); let names = ["pack", "add", "rm", "compact", "merge", "unpack", "cat", "head", "tail", "slice", "wc", "ls", "grep", "query", "schema", "info", "verify"];
    for cols in [40, 80, 120, 165] { for a in names.iter().flat_map(|n| [vec!["help", n], vec![n, "--help"], vec![n, "--examples"]]).chain([vec!["help"], vec!["--examples"], vec!["help", "agents"], vec!["help", "--all"], vec!["pack", "-h"]]) {
        let (s, p) = (t.see(cols, &a), t.piped(&a).0); fits(&s, cols as usize); assert_eq!(words(&s), words(&p), "{a:?} {cols}"); assert!(s.ends_with("\n\n") && !s.ends_with("\n\n\n"), "{a:?}"); if cols == 165 { assert!(s.lines().filter(|l| !l.contains("  glasspack ")).all(|l| l.len() <= 131), "{a:?}") }
    } }
    let s = t.see(80, &["pack", "-h"]); assert!(s.contains("\n      --fast                      Packs in about two thirds of the time; the\n                                  archive is about"), "{s}"); assert!(t.see(80, &["pack", "--examples"]).contains("\n  glass pack logs                                     makes logs.glass; the\n                                                      folder stays as it is\n"));
    assert!(t.see(80, &["query", "--examples"]).contains("\n  glass query logs.glass web/req.csv --count-by host\n        rows for each host, the most frequent first\n")); assert!(t.see(80, &[]).starts_with("Small archives"));
}

/// The prompt stands on a line of its own after an empty one; the parts of the answer are apart, and the result comes first.
#[test] fn parts_and_the_prompt() {
    let t = project("parts"); assert_eq!(t.see(80, &["tail", "-1", "d.glass", "open.log"]), "last\n\n"); assert_eq!(t.see(80, &["cat", "d.glass", "a.log", "-L", "1"]), "line 1 took 3 ms\n\n"); assert_eq!(t.see(80, &["cat", "d.glass", "open.log", "x/open2.log"]), "one\nlastend\n\n");
    assert_eq!(t.see(80, &["tail", "-1", "d.glass", "open.log", "x/open2.log", "x/closed.log"]), "==> open.log <==\nlast\n\n==> x/open2.log <==\nend\n\n==> x/closed.log <==\nend\n\n"); assert_eq!(t.see(80, &["cat", "d.glass", "a.log", "-L", "2:1"]).matches("\n\n").count(), 3);
    assert_eq!(t.see(80, &["slice", "d.glass", "open.log", "-L", "2:9"]), "last\n\nopen.log ends at line 2\n\n"); assert_eq!(t.see(80, &["grep", "zzz", "d.glass"]), "no line matches; -i also finds other upper and lower case\n\n");
    assert_eq!(t.see(80, &["cat", "d.glass", "a.lgo"]), "error[no-file]: the archive has no file a.lgo\n\n  fix: did you mean a.log?\n\n  run: glass cat d.glass a.log\n\n"); let long = t.see(60, &["query", "d.glass", "t.csv", "--where", "ms"]); fits(&long, 60); assert!(long.contains("\n\n  fix: write it like ms >= 500 or ms = 'om2'; in a shell the\n       whole condition"), "{long}");
    // what could not be read: a few after the result, many before it
    for n in [2, 12] { for i in 0..n { t.put(&format!("s{n}/f{i}"), "x"); fs::set_permissions(t.at(&format!("s{n}/f{i}")), std::os::unix::fs::PermissionsExt::from_mode(0)).unwrap() } t.put(&format!("s{n}/ok"), "x"); if fs::read(t.at("s2/f0")).is_ok() { return }
        let s = t.see(200, &["pack", &format!("s{n}")]); let (a, b) = (s.find(&format!("s{n}.glass: 1 file")).unwrap(), s.find("skipped f0").unwrap()); assert_eq!(a < b, n == 2, "{s}"); assert_eq!(s.matches("\n\n").count(), 3, "{s}"); }
}

/// Each output is judged for itself: what goes into a pipe is what it always was.
#[test] fn a_pipe_gets_every_byte() {
    let t = project("bytes"); let all: &[&[&str]] = &[&["tail", "-1", "d.glass", "open.log"], &["query", "d.glass", "t.csv", "-m", "2"], &["query", "d.glass", "t.csv", "--avg", "ms"], &["query", "d.glass", "t.csv", "--format", "table"], &["ls", "-l", "d.glass"], &["wc", "d.glass"], &["info", "d.glass"], &["schema", "d.glass"], &["cat", "d.glass", "a.lgo"], &["pack", "-h"], &["help", "agents"], &["verify", "d.glass", "d"], &["grep", "line", "d.glass", "-m", "2"]];
    let time = |s: &str| s.split(" in 0.").next().unwrap().to_string();
    for a in all { let (o, e) = t.piped(a); assert_eq!(time(&t.term(50, a, Pipe, Screen, &|_| {}).1), time(&o), "{a:?}"); assert_eq!(t.term(50, a, Screen, Pipe, &|_| {}).1, e, "{a:?}");
        // records are the same on a screen, too
        if a[0] != "pack" && a[0] != "help" { let j = [&["--json"], &a[..]].concat(); if a.contains(&"--format") { continue } let (o, e) = t.piped(&j); let s = t.see(50, &j); assert!(s == o.clone() + &e || s == e.clone() + &o, "{j:?} {s}") } }
    for f in [&["--format", "csv"][..], &["--format=csv"], &["--format", "jsonl"], &["--format=jsonl"]] { let a = [&["query", "d.glass", "t.csv", "-m", "2"], f].concat(); let (o, e) = t.piped(&a); assert_eq!(t.see(50, &a), o + &e) }
    // a note on the screen beside a result in a pipe: at once, and no empty line, for the next program may still print
    assert_eq!(t.term(80, &["slice", "d.glass", "open.log", "-L", "2:9"], Pipe, Screen, &|_| {}).0, "open.log ends at line 2\n");
}

/// The table of `query`: the default on a screen, inside the window, and what is not shown is told.
#[test] fn tables() {
    let t = project("tables"); let q = |cols: u16, a: &[&str]| t.see(cols, &[&["query", "d.glass"], a].concat());
    assert_eq!(q(80, &["t.csv", "--avg", "ms", "--std", "ms"]), "avg_ms  std_ms\n------  ------\n 32.17   28.08\n\n"); assert_eq!(q(80, &["t.csv", "--count-by", "host", "--avg", "ms"]), "host  count  avg_ms\n----  -----  ------\nom0       3    42.5\nom1       3    22.5\nom2       3    31.5\n\n");
    assert_eq!(t.piped(&["query", "d.glass", "t.csv", "--avg", "ms"]).0, "avg_ms\n32.166666666666664\n"); assert_eq!(q(80, &["t.csv", "--avg", "ms", "--format", "csv"]), "avg_ms\n32.166666666666664\n");
    for c in [60, 80, 120] { let s = q(c, &["t.csv"]); fits(&s, c as usize); assert!(s.contains(" ...\n") && s.contains("texts that end in ... are cut") && s.lines().filter(|l| l.starts_with("om")).count() == 9, "{s}") } assert!(!q(250, &["t.csv"]).contains("..."));
    let s = q(80, &["wide.csv"]); fits(&s, 80); assert!(s.starts_with("column0  column1  ") && s.lines().next().unwrap().ends_with("  ...") && s.contains(" do not fit in the window: column") && s.contains("column21; --select"), "{s}"); assert!(!q(250, &["wide.csv"]).contains("window"));
    let named = s.split("window: ").nth(1).unwrap().split(';').next().unwrap().split(',').count(); let shown = s.lines().next().unwrap().split_whitespace().count() - 1; assert_eq!(named + shown, 22);
    // rows of JSON stay as they are; their columns can be chosen
    assert_eq!(q(80, &["u.jsonl"]), "{\"a\":1,\"b\":[1,2]}\n{\"a\":2}\n\n"); assert_eq!(q(80, &["u.jsonl", "--select", "a,b"]), "a  b\n-  -----\n1  [1,2]\n2  \n\n"); assert_eq!(q(80, &["t.csv", "-c"]), "9\n\n"); assert!(q(80, &["open.log", "--parse", "one"]).starts_with("one\n\n1 of 2 lines"));
    assert_eq!(t.see(80, &["query", "d.glass", "a.log", "open.log", "--parse", "line {n} took", "--count-by", "n", "-m", "1"]), "n  count\n-  -----\n1      1\n\n2 of 32 lines do not fit --parse and were left out\n\n1 of 30 different values shown; --skip 1 shows the next, without -m come all\n\n");
}

/// The lists of files have names over their columns.
#[test] fn lists() {
    let t = project("lists");
    let s = t.see(80, &["ls", "-l", "d.glass"]); assert!(s.starts_with("bytes  lines  changed (UTC)        name\n") && s.contains("  x/\n"), "{s}"); let s = t.see(80, &["wc", "d.glass", "x"]); assert_eq!(s, "lines  words  bytes  name\n-----  -----  -----  ------------\n    1      1      4  x/closed.log\n    0      1      3  x/open2.log\n    1      2      7  total\n\n");
    let s = t.see(80, &["info", "d.glass"]); assert!(s.contains("\n\nkind   files  ") && s.contains("\n-----  -----  --"), "{s}"); let s = t.see(60, &["schema", "d.glass", "a.log"]); fits(&s, 60); assert!(s.contains("line {v1} took {v2} ms"), "{s}");
    t.put("d/new", "x"); t.put("d/open.log", "other"); assert!(t.see(80, &["verify", "d.glass", "d"]).contains("not in the archive: new\n\nd.glass: ok, but d differs"));
}

/// Bold and colour only mark words that are there without them, and can be switched off.
#[test] fn colour() {
    let t = project("colour"); let a = &["cat", "d.glass", "a.lgo"]; let bare = t.see(80, a); let strip = |s: &str| { let mut o = String::new(); let mut on = true; for c in s.chars() { if c == '\x1b' { on = false } if on { o.push(c) } if c == 'm' { on = true } } o };
    let s = t.term(80, a, Screen, Screen, &|c| { c.env_remove("NO_COLOR"); }).0; assert!(s.contains("\x1b[1;31merror[no-file]:\x1b[0m") && s.contains("\x1b[1mrun:\x1b[0m"), "{s:?}"); assert_eq!(strip(&s), bare); assert!(!bare.contains('\x1b'));
    assert_eq!(t.term(80, a, Screen, Screen, &|c| { c.env_remove("NO_COLOR").env("TERM", "dumb"); }).0, bare); let h = t.term(80, &["pack", "-h"], Screen, Screen, &|c| { c.env_remove("NO_COLOR"); }).0; assert!(h.contains('\x1b')); assert_eq!(strip(&h), t.see(80, &["pack", "-h"]));
}

/// A long result comes while it is made, is not held, and ends when nobody reads it.
#[test] fn a_long_result_flows() {
    let t = Dir::new("flow"); t.put("big.csv", format!("a,b\n{}", (0..600_000).map(|i| format!("{i},{}\n", i * 7)).collect::<String>())); t.piped(&["pack", "big.csv"]); let (mut m, mut s) = (0, 0); assert_eq!(unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) }, 0);
    let (mut master, slave) = unsafe { (fs::File::from_raw_fd(m), fs::File::from_raw_fd(s)) }; unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) }; let mut p = t.cmd(&["query", "big.csv.glass"]).stdout(slave.try_clone().unwrap()).stderr(slave).spawn().unwrap();
    let mut b = [0; 4096]; let mut got = 0; while got < 100_000 { got += master.read(&mut b).unwrap() } assert!(p.try_wait().unwrap().is_none(), "all of it was held"); drop(master); // the window is closed
    let from = std::time::Instant::now(); loop { if p.try_wait().unwrap().is_some() { break } assert!(from.elapsed().as_secs() < 10 * speed::slack() as u64, "it goes on without a window"); std::thread::sleep(std::time::Duration::from_millis(20)) }
}
/// Characters that could steer a terminal or turn the direction of the text are made harmless on the screen, in names, values and messages; letters of every language stay. A pipe gets the bytes as they are, but for messages.
#[test] fn harmless() {
    let t = Dir::new("harmless"); let bad: Vec<char> = (0x80..0xa0).chain([0x200e, 0x200f]).chain(0x202a..0x202f).chain(0x2066..0x206a).chain([0x61c]).map(|c| char::from_u32(c).unwrap()).collect(); let good = "\u{fc}\u{df}\u{4e2d}\u{6587}\u{5e9}\u{5dc}\u{5d5}\u{5dd}\u{645}\u{631}\u{1f469}\u{200d}\u{1f4bb}\u{a0}";
    let seen = |s: &str| s.chars().filter(|c| bad.contains(c)).map(|c| c as u32).collect::<Vec<_>>(); let mut names = vec![];
    for (i, c) in bad.iter().enumerate() { let n = format!("n{i}{c}{good}.csv"); t.put(&format!("d/{n}"), format!("id,na{c}me,note{good}\n1,a{c}b,{good}\n2,c{c}d,x\n")); names.push(n) } t.put(&format!("d/l{}.log", bad[27]), format!("took {} 3 ms\n", bad[34])); t.put(&format!("d/u{}.jsonl", bad[34]), format!("{{\"k{}\":\"v{}\"}}\n", bad[34], bad[2])); std::os::unix::fs::symlink(format!("to{}", bad[34]), t.at("d/link")).unwrap(); t.piped(&["pack", "d"]);
    let one = &names[34][..]; let gone = format!("gone{}{}", bad[27], bad[34]);
    for a in [&["ls", "d.glass"][..], &["ls", "-l", "d.glass"], &["wc", "d.glass"], &["grep", "-c", "a", "d.glass"], &["grep", "-l", "a", "d.glass"], &["head", "d.glass", "*.csv", "-n", "0"], &["query", "d.glass", one], &["query", "d.glass", one, "--count-by", "id"], &["schema", "d.glass"], &["schema", "d.glass", one], &["schema", "d.glass", "*.log"], &["info", "d.glass"], &["rm", "d.glass", "*", "--dry-run"], &["cat", "d.glass", &gone], &["rm", "d.glass", &gone], &["pack", &gone], &["verify", &gone], &["query", "d.glass", one, "--select", &gone], &["verify", "d.glass", "d"]] {
        let s = t.see(200, a); assert!(seen(&s).is_empty(), "{a:?} {:x?} {s:?}", seen(&s)); assert!(!s.is_empty()); let e = t.piped(a).1; assert!(seen(&e).is_empty(), "{a:?} {e:?}");
    }
    assert!(t.see(200, &["ls", "d.glass"]).matches(good).count() == names.len()); assert!(t.see(200, &["query", "d.glass", one]).contains(good) && t.see(200, &["cat", "d.glass", &format!("no{good}")]).contains(good));
    // through a pipe the bytes are what they were
    let s = t.piped(&["ls", "d.glass"]).0; assert!(names.iter().all(|n| s.contains(&format!("{n}\n")))); assert_eq!(t.piped(&["cat", "d.glass", one]).0, text(&fs::read(t.at("d").join(one)).unwrap())); assert!(!seen(&t.piped(&["query", "d.glass", one]).0).is_empty() && !seen(&t.piped(&["schema", "d.glass", one]).0).is_empty());
    let e = t.piped(&["cat", "d.glass", &gone]).1; assert!(e.contains("\\u{9b}") && e.contains("\\u{202a}"), "{e}");
}
/// `boolean` for programs, `true/false` for people.
#[test] fn boolean() { let t = Dir::new("boolean"); t.put("d/a.jsonl", "{\"a\":true}\n{\"a\":false}\n"); t.piped(&["pack", "d"]); assert!(t.piped(&["schema", "d.glass", "--json"]).0.contains("\"types\":[\"boolean\"]")); assert!(t.see(100, &["schema", "d.glass"]).contains("true/false") && t.piped(&["schema", "d.glass"]).0.contains("true/false")); }
