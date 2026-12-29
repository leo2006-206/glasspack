//! The commands of step 1 of INTERFACE.md: files and the standard input as archives, `head`, `tail`, `slice`, `wc`, no limit unless asked for, tables, `A.glass:FILE`.
//! What GNU has too is compared with GNU `head`, `tail`, `wc` and `sed -n`.
#![cfg_attr(not(target_os = "linux"), allow(unused))] // what only tests for other systems need
use std::{fs::{self, File}, io::{Read, Write}, path::{Path, PathBuf}, process::{Output, Stdio}};

mod sys;
use sys::Command;
use sys::Meta;
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("commands-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn bytes(&self, a: &[&str]) -> Vec<u8> { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); o.stdout }
    fn ok(&self, a: &[&str]) -> String { text(&self.bytes(a)) }
    fn notes(&self, a: &[&str]) -> String { text(&self.run(a).stderr) }
    fn err(&self, a: &[&str], code: &str) -> String { failed(self.run(a), a, code) }
    /// With this on the standard input.
    fn fed(&self, a: &[&str], input: &[u8]) -> Output { let mut c = self.cmd(a).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); let mut i = c.stdin.take().unwrap(); std::thread::scope(|s| { s.spawn(move || { let _ = i.write_all(input); }); c.wait_with_output().unwrap() }) }
    fn names(&self) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != "home").collect(); v.sort(); v }
    /// A GNU tool in the folder `d`.
    fn gnu(&self, tool: &str, a: &[&str]) -> Vec<u8> { let o = Command::new(tool).args(a).current_dir(self.at("d")).env("LC_ALL", if tool == "wc" { "C.UTF-8" } else { "C" }).output().unwrap(); assert!(o.status.success(), "{tool} {a:?} {}", text(&o.stderr)); o.stdout }
}
impl Dir {
    /// A query that finds no rows ends with 1, as grep does.
    fn none(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(1), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
use sys::clean;
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
fn failed(o: Output, a: &[&str], code: &str) -> String { let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {:.300} {e}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{a:?} {e}"); assert!(o.stdout.is_empty(), "{a:?}"); e }
fn same(a: &[u8], b: &[u8], what: &str) { if a != b { let i = a.iter().zip(b).position(|x| x.0 != x.1).unwrap_or(a.len().min(b.len())); let near = |x: &[u8]| text(&x[i.saturating_sub(40).min(x.len())..(i + 40).min(x.len())]); panic!("{what}: {} and {} bytes, first different at {i}: {:?} {:?}", a.len(), b.len(), near(a), near(b)) } }
/// Small numbers that look random.
struct Dice(u64);
impl Dice { fn roll(&mut self, n: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 % n } }

/// Files of every kind that a tool for lines can stumble over.
fn odd_files(t: &Dir) -> Vec<String> {
    let mut d = Dice(20261225); let mut v: Vec<(String, Vec<u8>)> = vec![];
    let log = |d: &mut Dice, n: u64| (0..n).flat_map(|i| format!("2026-12-25 01:{:02}:{:02} host{} took {} ms\n", i / 60 % 60, i % 60, d.roll(5), d.roll(9000)).into_bytes()).collect::<Vec<u8>>();
    for (n, b) in [("empty", &b""[..]), ("one-end", b"\n"), ("ends", b"\n\n\n"), ("no-end", b"abc"), ("two", b"a\nb"), ("cr", b"a\rb\r"), ("spaces", b" \t\x0b\x0c\r \n  "), ("odd-words", b"a \x01 b\xff \xff\n\x80\x81 \xc3\xa9 \x7f x\x01\x01"), ("bom", b"\xef\xbb\xbfx y\n"), ("chinese", "你好 世界\n这是　一个测试。\n".as_bytes()), ("russian", "Привет, мир — это тест\n".as_bytes()), ("no-break", "a\u{a0}b\u{2060}c \u{2028} \u{85} \u{200b}\n".as_bytes()), ("cut", b"\xe4\xbd \xa0 \xe4\xe2\x80\x83b \xed\xa0\x80 \xc0\x80 \xf4\x90\x80\x80 \xf0\x9f\x98"), ("nul.bin", b"a\0b\nc \0 d\n\0")] { v.push((n.into(), b.into())) }
    v.push(("crlf.txt".into(), (0..300).flat_map(|i| format!("line {i}\r\n").into_bytes()).collect())); v.push(("small.log".into(), log(&mut d, 25))); v.push(("mid.log".into(), log(&mut d, 5000)));
    let mut big = log(&mut d, 260_000); v.push(("big.log".into(), big.clone())); big.truncate(6 << 20); big.extend_from_slice(b"the end, without one"); v.push(("sub/again.log".into(), big)); // many blocks; and a repeat of them
    for i in 0..12 { let n = d.roll(6000); let few = [b' ', b'\n', b'a', b'z', b'\r', 0xff, b'\t', 1]; v.push((format!("sub/r{i}.txt"), (0..n).map(|_| if i % 2 == 0 { few[d.roll(8) as usize] } else { d.roll(256) as u8 }).collect())) }
    let mut long = vec![b'x'; 5 << 20]; for i in 0..long.len() / 7 { long[i * 7] = b'a' + d.roll(26) as u8 } let mut l = b"first\n".to_vec(); l.extend_from_slice(&long); l.extend_from_slice(b"\nmiddle\n"); l.extend_from_slice(&long[..3 << 20]); v.push(("long.txt".into(), l)); // lines longer than a block
    for (n, b) in &v { t.put(&format!("d/{n}"), b) } v.into_iter().map(|x| x.0).collect()
}

/// Only Linux: against the programs of GNU
#[cfg(target_os = "linux")] #[test] fn like_gnu() {
    let t = Dir::new("gnu"); let names = odd_files(&t); t.ok(&["pack", "d"]); let all: Vec<&str> = names.iter().map(|n| &n[..]).collect();
    let (few, big): (Vec<&str>, Vec<&str>) = all.iter().partition(|n| !matches!(**n, "big.log" | "long.txt" | "sub/again.log" | "mid.log"));
    let ours = |cmd: &str, files: &[&str], opt: &[&str], more: &[&str]| t.bytes(&[&[cmd, "d.glass"], files, opt, more].concat());
    let counts = ["0", "1", "2", "10", "24", "25", "26", "4999", "-1", "-3", "-10000000", "99999999999999999999999"];
    for (k, more) in [&["-j", "1"][..], &["-j", "16"], &["--memory", "130M", "-j", "2"]].iter().enumerate() {
        // all together: many files side by side, each under its name
        for n in counts { same(&ours("head", &all, &["-n", n], more), &t.gnu("head", &[&["-n", if n.len() > 20 { "9999999999" } else { n }], &all[..]].concat()), &format!("head -n {n} {more:?}")) }
        for n in counts.iter().copied().chain(["+0", "+1", "+3", "+26", "+260000"]) { same(&ours("tail", &all, &["-n", n], more), &t.gnu("tail", &[&["-n", if n.len() > 20 { "9999999999" } else { n }], &all[..]].concat()), &format!("tail -n {n} {more:?}")) }
        same(&ours("wc", &all, &[], more), &t.gnu("wc", &all), &format!("wc {more:?}"));
        for f in if k == 0 { &all[..] } else { &big[..] } { // and one by one
            for n in ["1", "7", "-2", "300"] { same(&ours("head", &[f], &["-n", n], more), &t.gnu("head", &["-n", n, f]), &format!("head -n {n} {f}")); same(&ours("tail", &[f], &["-n", n], more), &t.gnu("tail", &["-n", n, f]), &format!("tail -n {n} {f}")) }
            for (a, b) in [(1, 1), (2, 3), (5, 5), (20, 40), (100_000, 100_003), (259_990, 270_000)] { let r = format!("{a}:{b}"); let want = t.gnu("sed", &["-n", &format!("{a},{b}p"), f]); for o in [["slice", "d.glass", f, "-L", &r], ["cat", "d.glass", f, "--lines", &r]] { let o = t.run(&[&o[..], more].concat()); assert_eq!(o.status.code(), Some(want.is_empty() as i32), "{r} {f}"); same(&o.stdout, &want, &format!("lines {r} {f}")) } }
            same(&ours("wc", &[f], &[], more), &t.gnu("wc", &[f]), f); same(&ours("wc", &[f], &["--fast"], more), &t.gnu("wc", &["-l", "-c", f]), f); same(&ours("cat", &[f], &[], more), &fs::read(t.at("d").join(f)).unwrap(), f);
        }
    }
    same(&ours("wc", &all, &["--fast"], &[]), &t.gnu("wc", &[&["-l", "-c"], &all[..]].concat()), "wc --fast"); assert_eq!(ours("head", &["mid.log"], &[], &[]), t.gnu("head", &["mid.log"])); assert_eq!(ours("tail", &["mid.log"], &[], &[]), t.gnu("tail", &["mid.log"]));
    // twice the same, as often as it is named; and several files with a range
    same(&ours("tail", &["two", "two", "empty", "two"], &["-n1"], &[]), &t.gnu("tail", &["-n1", "two", "two", "empty", "two"]), "twice");
    let want: Vec<u8> = few.iter().enumerate().flat_map(|(i, f)| [format!("{}==> {f} <==\n", if i > 0 { "\n" } else { "" }).into_bytes(), t.gnu("sed", &["-n", "2,4p", f])].concat()).collect(); same(&ours("slice", &few, &["-L", "2:4"], &[]), &want, "slice of many");
    let joined: Vec<u8> = few.iter().flat_map(|f| t.gnu("sed", &["-n", "2,4p", f])).collect(); same(&ours("cat", &few, &["--lines", "2:4"], &[]), &joined, "cat --lines of many");
    // a pattern stands for its files in the order of the archive; and without a name `wc` counts every file
    let every = ours("wc", &[], &[], &[]); assert_eq!(text(&every).lines().count(), all.len() + 1); let order: Vec<String> = text(&every).lines().take(all.len()).map(|l| l.split_whitespace().last().unwrap().to_string()).collect(); let order: Vec<&str> = order.iter().map(|x| &x[..]).collect();
    same(&every, &t.gnu("wc", &order), "wc of everything"); same(&ours("head", &["**"], &["-n3"], &[]), &t.gnu("head", &[&["-n3"], &order[..]].concat()), "head '**'"); same(&ours("cat", &["**"], &[], &[]), &t.gnu("cat", &order), "cat '**'");
}
/// Only the blocks that hold the lines are read: with the others damaged, the answer is the same.
#[test] fn only_the_blocks_involved() {
    let t = Dir::new("blocks"); let mut d = Dice(7); let b: String = (0..700_000).map(|i| format!("{i} {}\n", d.roll(1 << 40))).collect(); t.put("d/a.log", &b); t.put("d/b.csv", "x\n1\n"); t.ok(&["pack", "d"]);
    let whole = fs::read(t.at("d.glass")).unwrap(); let (n, lines) = (whole.len(), b.lines().count()); let hurt = |from: usize, to: usize| { let mut w = whole.clone(); for x in &mut w[from..to] { *x ^= 0x55 } fs::write(t.at("d.glass"), w).unwrap() };
    let mid = lines / 2; hurt(n * 7 / 10, n * 7 / 10 + 9); let first = t.ok(&["head", "d.glass", "a.log", "b.csv", "-n", "3"]); assert!(first.contains("\n1 ") && first.ends_with("x\n1\n")); assert_eq!(t.ok(&["head", "d.glass", "a.log", "-n", "1"]), format!("{}\n", b.lines().next().unwrap()));
    assert!(t.ok(&["tail", "d.glass:a.log", "-n", "2"]).starts_with(&format!("{} ", lines - 2))); t.err(&["wc", "d.glass"], "damaged"); assert_eq!(t.ok(&["wc", "d.glass:a.log", "--fast"]), format!("{lines:8} {} a.log\n", b.len()));
    hurt(n / 10, n / 10 + 9); assert!(t.ok(&["slice", "d.glass", "a.log", "-L", &format!("{mid}:{mid}")]).starts_with(&format!("{} ", mid - 1)));
}
#[test] fn json_and_errors_of_the_line_commands() {
    let half = if cfg!(windows) { "12.30.log" } else { "12:30.log" }; let t = Dir::new("lines"); t.put("d/a.log", "a\nb\nc"); t.put("d/b.log", ""); t.put("d/in/c.log", b"\xff 1\n2\n"); t.put("d/x[1].log", "literal\n"); t.put("d/x1.log", "one\n"); t.put(&format!("d/{half}"), "half past\n"); sys::symlink("a.log", t.at("d/l")).unwrap(); t.ok(&["pack", "d"]);
    assert_eq!(t.ok(&["tail", "d.glass", "a.log", "b.log", "in/c.log", "-n", "2", "--json"]), "{\"file\":\"a.log\",\"line\":2,\"text\":\"b\"}\n{\"file\":\"a.log\",\"line\":3,\"text\":\"c\"}\n{\"file\":\"in/c.log\",\"line\":1,\"text\":\"\u{fffd} 1\",\"text_base64\":\"/yAx\"}\n{\"file\":\"in/c.log\",\"line\":2,\"text\":\"2\"}\n");
    assert_eq!(t.ok(&["head", "d.glass", "a.log", "--json", "-n1"]), "{\"file\":\"a.log\",\"line\":1,\"text\":\"a\"}\n"); assert_eq!(t.ok(&["slice", "d.glass", "a.log", "a.log", "--json", "-L", "3"]), "{\"file\":\"a.log\",\"line\":3,\"text\":\"c\"}\n".repeat(2));
    assert_eq!(t.ok(&["wc", "d.glass", "a.log", "in/c.log", "--json"]), "{\"file\":\"a.log\",\"lines\":2,\"words\":3,\"bytes\":5}\n{\"file\":\"in/c.log\",\"lines\":2,\"words\":2,\"bytes\":6}\n{\"files\":2,\"lines\":4,\"words\":5,\"bytes\":11}\n"); assert_eq!(t.ok(&["wc", "d.glass", "a.log", "--json", "--fast"]), "{\"file\":\"a.log\",\"lines\":2,\"bytes\":5}\n");
    // a name wins over a pattern
    assert_eq!(t.ok(&["head", "d.glass", "x[1].log"]), "literal\n"); assert_eq!(t.ok(&["wc", "d.glass", "x[1].log"]), "1 1 8 x[1].log\n"); assert_eq!(t.ok(&["head", "d.glass", "x[12].log"]), "one\n");
    for c in ["head", "tail", "slice", "cat"] { let more = if c == "slice" { &["-L", "1"][..] } else { &[] }; let r = |x: &[&str], code: &str| t.err(&[&[c, "d.glass"], x, more].concat(), code);
        let e = r(&[], "which"); assert!(e.contains("6 files") && e.contains(&format!("{half}, a.log, b.log, ...")) && e.contains(&format!("glass {c} d.glass {half}")), "{e}");
        let all = |x: &str| t.ok(&[&[c, "d.glass", x], more].concat()); assert_eq!(all("in"), all("in/**")); assert!(r(&["l"], "no-file").contains("a link to a.log")); assert!(r(&["b.lgo"], "no-file").contains("did you mean b.log?")); r(&["*.csv"], "no-match"); r(&["a.log", "*.csv"], "no-match"); }
    for a in [&["head", "d.glass", "a.log", "-n", "x"][..], &["head", "d.glass", "a.log", "-n", "++2"], &["tail", "d.glass", "a.log", "-n", ""], &["slice", "d.glass", "a.log"]] { t.err(a, "usage"); } t.err(&["slice", "d.glass", "a.log", "-L", "5:2"], "lines");
    assert!(t.err(&["wc", "-w", "d.glass"], "usage").contains("--fast")); assert!(t.err(&["tail", "-f", "d.glass"], "usage").contains("does not grow"));
    // links and folders only
    fs::create_dir_all(t.at("none/x")).unwrap(); t.ok(&["pack", "none"]); for c in ["cat", "wc"] { t.err(&[c, "none.glass"], "no-file"); }
}

/// `A.glass:FILE`
/// Only Unix: files with a colon in their names; without them, and with `C:`, in `only_windows.rs`
#[cfg(unix)] #[test] fn an_archive_and_a_file_in_one_word() {
    let t = Dir::new("colon"); t.put("d/a.csv", "id,k\n1,x\n2,y\n"); t.put("d/12:30.log", "half past\n"); t.put("d/old.glass:x", "odd\n"); t.ok(&["pack", "d"]); t.ok(&["pack", "d", "-o", "d.glass:a.csv.glass"]); fs::create_dir(t.at("e")).unwrap(); t.ok(&["pack", "d", "-o", "e/09:15.glass"]);
    for (a, want) in [(&["cat", "d.glass:a.csv"][..], "id,k\n1,x\n2,y\n"), (&["cat", "d.glass:12:30.log"], "half past\n"), (&["cat", "d.glass", "12:30.log"], "half past\n"), (&["cat", "e/09:15.glass:12:30.log"], "half past\n"), (&["cat", "d.glass:old.glass:x"], "odd\n"), (&["cat", "d.glass:a.csv", "12:30.log"], "id,k\n1,x\n2,y\nhalf past\n"), (&["cat", "d.glass:*.log"], "half past\n"),
        (&["head", "d.glass:a.csv", "-n1"], "id,k\n"), (&["tail", "d.glass:a.csv", "-n1"], "2,y\n"), (&["slice", "d.glass:a.csv", "-L2"], "1,x\n"), (&["wc", "d.glass:a.csv"], " 3  3 13 a.csv\n"), (&["grep", "y", "d.glass:a.csv"], "a.csv:3:2,y\n"), (&["query", "d.glass:a.csv", "--where", "id = 2"], "id,k\n2,y\n"), (&["ls", "d.glass:a.csv"], "a.csv\n"),
        (&["ls", "d.glass:a.csv.glass"], "12:30.log\na.csv\nold.glass:x\n"), (&["cat", "d.glass:a.csv.glass", "12:30.log"], "half past\n"), (&["cat", "d.glass:a.csv.glass:a.csv", "--lines", "1"], "id,k\n")] { assert_eq!(t.ok(a), want, "{a:?}") }
    assert!(t.ok(&["schema", "d.glass:a.csv"]).contains("id ")); t.ok(&["unpack", "d.glass:a.csv", "-o", "o"]); assert_eq!(fs::read_dir(t.at("o")).unwrap().count(), 1); assert!(t.at("o/a.csv").exists());
    t.err(&["cat", "d.glass:nope"], "no-file"); assert!(t.err(&["cat", "d.glass:"], "name").contains("glass ls d.glass")); assert!(t.err(&["cat", "f.glass:a"], "io").contains("f.glass: No such file")); assert!(t.err(&["cat", "d.glass", "d.glass:a.csv"], "no-file").contains("once")); assert!(t.err(&["d.glass:a.csv"], "usage").contains("the command comes first"));
}

#[test] fn one_file_as_an_archive() {
    let t = Dir::new("file"); t.put("logs/app.log", "one\ntwo"); sys::chmod(t.at("logs/app.log"), 0o640).unwrap(); sys::time(t.at("logs/app.log"), 1_580_702_706, 123_456_789);
    assert!(t.ok(&["pack", "logs/app.log"]).starts_with("logs/app.log.glass: 1 file, 7B")); assert!(cfg!(windows) || fs::metadata(t.at("logs/app.log.glass")).unwrap().mode() & 0o007 == 0, "the archive gives others more than the file did");
    for c in [&["cat"][..], &["head"], &["tail"], &["slice", "-L", ":"]] { assert_eq!(t.ok(&[c, &["logs/app.log.glass"]].concat()), "one\ntwo", "{c:?}") } assert_eq!(t.ok(&["wc", "logs/app.log.glass"]), "1 2 7 app.log\n");
    // and back
    let e = t.err(&["pack", "logs/app.log"], "exists"); assert!(e.contains("glass add logs/app.log.glass logs/app.log"), "{e}"); t.ok(&["pack", "logs/app.log", "--force"]); assert_eq!(t.ok(&["unpack", "logs/app.log.glass", "--json"]), "{\"folder\":\".\",\"file\":\"app.log\",\"files\":1,\"bytes\":7}\n");
    let (a, b) = (fs::metadata(t.at("app.log")).unwrap(), fs::metadata(t.at("logs/app.log")).unwrap()); assert_eq!((a.mode(), a.mtime(), a.mtime_nsec(), a.len()), (b.mode(), b.mtime(), b.mtime_nsec(), b.len())); assert_eq!(t.names(), ["app.log", "logs"]);
    t.put("app.log", "mine"); assert!(t.err(&["unpack", "logs/app.log.glass"], "exists").contains("-o FOLDER")); assert_eq!(fs::read(t.at("app.log")).unwrap(), b"mine"); fs::remove_file(t.at("app.log")).unwrap(); fs::create_dir(t.at("app.log")).unwrap(); t.err(&["unpack", "logs/app.log.glass"], "exists"); fs::remove_dir(t.at("app.log")).unwrap(); sys::symlink("nowhere", t.at("app.log")).unwrap(); t.err(&["unpack", "logs/app.log.glass"], "exists"); assert!(!t.at("nowhere").exists()); fs::remove_file(t.at("app.log")).unwrap();
    // with -o, and under every other name, a folder as before
    t.ok(&["unpack", "logs/app.log.glass", "-o", "o"]); assert_eq!(fs::read(t.at("o/app.log")).unwrap(), b"one\ntwo"); fs::copy(t.at("logs/app.log.glass"), t.at("other.glass")).unwrap(); t.ok(&["unpack", "other.glass"]); assert!(t.at("other/app.log").is_file());
    t.put("two", "2"); t.ok(&["add", "logs/app.log.glass", "two"]); t.ok(&["unpack", "logs/app.log.glass"]); assert!(t.at("app.log/two").is_file() && t.at("app.log/app.log").is_file());
    // what cannot be one
    t.err(&["pack", "nope.log"], "io"); sys::symlink("logs/app.log", t.at("now.log")).unwrap(); let e = t.err(&["pack", "now.log"], "link"); assert!(e.contains("-o now.log.glass"), "{e}"); if cfg!(unix) { assert!(t.err(&["pack", "/dev/null"], "not-a-file").contains("glass pack -")) } assert!(!t.at("now.log.glass").exists());
    if sys::rights() { sys::chmod(t.at("two"), 0).unwrap(); t.err(&["pack", "two"], "io"); assert!(!t.at("two.glass").exists()) }
}
#[test] fn several_inputs() {
    let t = Dir::new("several"); t.put("a/x.log", "ax\n"); t.put("a/in/y", "y\n"); t.put("b/x.log", "bx\n"); t.put("z.csv", "1\n"); sys::symlink("z.csv", t.at("l")).unwrap();
    t.ok(&["pack", "a", "b/x.log", "z.csv", "l", "-o", "m.glass"]); assert_eq!(t.ok(&["ls", "m.glass"]), "a/in/y\na/x.log\nl\nx.log\nz.csv\n"); t.ok(&["unpack", "m.glass"]); assert_eq!(fs::read(t.at("m/a/x.log")).unwrap(), b"ax\n"); assert_eq!(fs::read_link(t.at("m/l")).unwrap(), Path::new("z.csv"));
    t.ok(&["pack", "a/.", "z.csv", "-o", "n.glass"]); assert_eq!(t.ok(&["ls", "n.glass"]), "in/y\nx.log\nz.csv\n");
    // it is the same as adding them
    t.ok(&["pack", "z.csv", "-o", "o.glass"]); t.ok(&["append", "o.glass", "a", "b/x.log", "l"]); assert_eq!(t.ok(&["ls", "o.glass"]), t.ok(&["ls", "m.glass"]));
    let before = t.names(); // from here on nothing may come of it
    for (a, code) in [(&["pack", "a/x.log", "b/x.log", "-o", "q.glass"][..], "repeated"), (&["pack", "a", "a", "-o", "q.glass"], "repeated"), (&["pack", "a/.", "b/.", "-o", "q.glass"], "repeated"), (&["pack", "a", "nope", "-o", "q.glass"], "io"), (&["pack", "a", "z.csv"], "usage"), (&["pack", "z.csv", "a", "-o", "z.csv"], "exists"), (&["pack", "z.csv", "a", "-o", "z.csv", "--force"], "exists"), (&["pack", "m.glass", "a", "-o", "m.glass", "--force"], "exists"), (&["pack", "z.csv", "a", "-o", "a/x.log"], "exists"), (&["pack", "z.csv", "a", "-o", "m.glass"], "exists"), (&["pack", "z.csv", "", "-o", "q.glass"], "usage")] { t.err(a, code); }
    t.put("c/a", "a file\n"); assert_eq!(failed(t.fed(&["pack", "c/a", "-", "--name", "a/new", "-o", "q.glass"], b"x"), &[], "conflict").matches("a is a folder").count(), 1); fs::remove_dir_all(t.at("c")).unwrap(); assert_eq!(t.names(), before); assert_eq!(fs::read(t.at("z.csv")).unwrap(), b"1\n");
    assert!(t.err(&["pack", "a", "new.glass"], "usage").contains("glass pack a -o new.glass")); assert!(t.err(&["pack", "a", "z.csv"], "usage").contains("glass pack a z.csv -o NAME.glass"));
}
#[test] fn replace_with_files() {
    let t = Dir::new("replace"); t.put("a.log", "a\n"); t.put("b.log", "b\n"); t.put("dir/c.log", "c\n"); t.put("keep/d.log", "d\n");
    assert!(t.ok(&["pack", "a.log", "--delete-originals"]).contains("then deleted 1 file")); assert!(!t.at("a.log").exists()); t.ok(&["unpack", "a.log.glass"]); assert_eq!(fs::read(t.at("a.log")).unwrap(), b"a\n");
    t.ok(&["pack", "a.log", "b.log", "dir", "keep/d.log", "-o", "all.glass", "--delete-originals"]); assert_eq!(t.names(), ["a.log.glass", "all.glass", "keep"]); assert_eq!(fs::read_dir(t.at("keep")).unwrap().count(), 0); assert_eq!(t.ok(&["cat", "all.glass", "a.log", "b.log", "d.log", "dir/c.log"]), "a\nb\nd\nc\n");
    t.put("s", "x"); if cfg!(unix) { sys::chmod(t.at("s"), 0o4755).unwrap(); let o = t.run(&["pack", "s", "--delete-originals"]); assert_eq!(o.status.code(), Some(1)); assert!(t.at("s").exists() && text(&o.stderr).contains("special permission")) }
    for a in [&["pack", "-", "-o", "q.glass", "--delete-originals"][..], &["pack", "s", "-", "-o", "q.glass", "--delete-originals"], &["add", "s.glass", "-", "--delete-originals"], &["pack", "s", "--delete-originals", "--force"]] { t.err(a, "usage"); } assert!(t.at("s").exists() && !t.at("q.glass").exists());
}

/// `add` takes the same size and time for "already there". What is written to `glass add ARCHIVE -` has the time of now, and on FAT32, which counts in steps of 2 s, a second one of the same length had the time of the first: it was left out without a word, exit code 0, 10 of 10 times. Here a file with a set time plays that.
#[test] fn what_comes_from_the_standard_input_is_compared() {
    let t = Dir::new("stdin-same"); let give = |a: &[&str], s: &str| { t.put("in.txt", s); sys::long_ago(t.at("in.txt")); let o = t.cmd(a).stdin(File::open(t.at("in.txt")).unwrap()).output().unwrap(); (o.status.code(), text(&o.stdout) + &text(&o.stderr)) };
    t.put("d/a.log", "a\n"); t.ok(&["pack", "d", "-o", "p.glass"]); assert_eq!(give(&["add", "p.glass", "-"], "plain").0, Some(0)); let old = fs::read(t.at("p.glass")).unwrap();
    let (c, said) = give(&["add", "p.glass", "-"], "other"); assert!(c == Some(2) && said.contains("error[exists]"), "{c:?} {said}"); assert!(fs::read(t.at("p.glass")).unwrap() == old);
    let (c, said) = give(&["add", "p.glass", "-", "--force"], "plain"); assert!(c == Some(0) && said.contains("1 already there"), "{c:?} {said}"); assert!(fs::read(t.at("p.glass")).unwrap() == old);
    let (c, said) = give(&["add", "p.glass", "-", "--force"], "other"); assert!(c == Some(0) && said.contains("added 1 file"), "{c:?} {said}"); assert_eq!(t.ok(&["cat", "p.glass", "stdin"]), "other"); t.ok(&["verify", "p.glass"]);
    let (c, said) = give(&["add", "p.glass", "-", "--name", "a.log", "--force"], "b\n"); assert!(c == Some(0), "{said}"); assert_eq!(t.ok(&["cat", "p.glass", "a.log"]), "b\n"); // the first one had another time
}
#[test] fn the_standard_input() {
    let t = Dir::new("stdin"); let mut d = Dice(3); let b: String = (0..200_000).map(|i| format!("{i},{},ok\n", d.roll(100_000))).collect(); t.put("app.csv", &b);
    // the same archive as that of the file, for any number of threads
    t.ok(&["pack", "app.csv"]); let want = fs::read(t.at("app.csv.glass")).unwrap();
    for j in ["1", "3", "16"] { let o = t.cmd(&["pack", "-", "--name", "app.csv", "-o", "s.glass", "--force", "-j", j]).stdin(File::open(t.at("app.csv")).unwrap()).output().unwrap(); assert!(o.status.success(), "{}", text(&o.stderr)); same(&fs::read(t.at("s.glass")).unwrap(), &want, "stdin") }
    let o = t.fed(&["pack", "-", "-o", "p.glass"], b.as_bytes()); assert!(o.status.success()); assert_eq!(t.ok(&["ls", "p.glass"]), "stdin\n"); assert_eq!(t.ok(&["cat", "p.glass"]), b); let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(); t.ok(&["unpack", "p.glass"]); assert!(now - fs::metadata(t.at("p/stdin")).unwrap().mtime() as u64 <= 60);
    assert!(t.fed(&["pack", "-", "-o", "e.glass"], b"").status.success()); assert_eq!(t.ok(&["wc", "e.glass"]), "0 0 0 stdin\n");
    // among others, and into an archive that is there
    assert!(t.fed(&["pack", "app.csv", "-", "--name", "./logs//x.log", "-o", "m.glass"], b"hi\n").status.success()); assert_eq!(t.ok(&["cat", "m.glass:logs/x.log"]), "hi\n"); assert_eq!(t.ok(&["ls", "m.glass"]), "app.csv\nlogs/x.log\n");
    assert!(t.fed(&["add", "m.glass", "-", "--name", "y.log", "--at", "2026/12"], b"yo\n").status.success()); assert_eq!(t.ok(&["cat", "m.glass", "2026/12/y.log"]), "yo\n"); assert!(t.fed(&["add", "m.glass", "-"], b"plain").status.success()); assert_eq!(t.ok(&["cat", "m.glass:stdin"]), "plain");
    let old = fs::read(t.at("m.glass")).unwrap(); let e = failed(t.fed(&["add", "m.glass", "-"], b"other"), &[], "exists"); assert!(e.contains("--force") && e.contains("--name"), "{e}"); assert_eq!(fs::read(t.at("m.glass")).unwrap(), old); assert!(t.fed(&["add", "m.glass", "-", "--force"], b"other").status.success()); assert_eq!(t.ok(&["cat", "m.glass:stdin"]), "other"); t.ok(&["verify", "m.glass"]);
    // a file that is called -
    t.put("-", "dash\n"); t.ok(&["pack", "./-", "app.csv", "-o", "dash.glass"]); assert_eq!(t.ok(&["cat", "dash.glass", "./-"]), "dash\n");
    let before = t.names();
    for n in ["/abs", "../up", "a/../b", "", "a/", ".", &"n".repeat(256)] { failed(t.fed(&["pack", "-", "-o", "q.glass", "--name", n], b"x"), &[n], "name"); }
    for a in [&["pack", "-"][..], &["pack", "-", "-", "-o", "q.glass"], &["pack", "app.csv", "--name", "x", "-o", "q.glass"], &["add", "m.glass", "app.csv", "--name", "x"]] { t.err(a, "usage"); } failed(t.fed(&["add", "no.glass", "-"], b"x"), &[], "io"); failed(t.fed(&["pack", "app.csv", "-", "--name", "app.csv", "-o", "q.glass"], b"x"), &[], "repeated"); failed(t.fed(&["pack", "-", "-o", "no/q.glass"], b"x"), &[], "io"); failed(t.fed(&["pack", "-", "-o", "q.glass", "--memory", "20M"], b"x"), &[], "memory");
    assert_eq!(t.names(), before);
}
/// An input that ends with an error gives no archive, and a full disk neither; what was there stays as it was.
/// Only Unix: a limit on the size of files plays the full disk, and a signal ends who writes for nobody
#[cfg(unix)] #[test] fn an_input_or_a_disk_that_fails() {
    let t = Dir::new("fails"); t.put("f", "f\n"); t.ok(&["pack", "f", "-o", "a.glass"]); let (before, old) = (t.names(), fs::read(t.at("a.glass")).unwrap()); let left = || { assert_eq!(t.names(), before); assert_eq!(fs::read(t.at("a.glass")).unwrap(), old) };
    for a in [&["pack", "-", "-o", "q.glass"][..], &["pack", "f", "-", "-o", "q.glass"], &["pack", "-", "-o", "a.glass", "--force"], &["add", "a.glass", "-"]] {
        for i in [File::open(t.at("home")).unwrap(), File::options().append(true).open(t.at("f")).unwrap()] { assert!(failed(t.cmd(a).stdin(i).output().unwrap(), a, "io").contains("standard input")); left() } // a folder; and one that is only open for writing
        let mut c = t.cmd(a); c.stdin(File::open("/dev/zero").unwrap()); sys::no_longer_than(&mut c, 20 << 20); // endless, and no more than 20 MB may be written
        assert!(failed(c.output().unwrap(), a, "io").contains("nothing was packed")); left();
    }
    // the results of all commands on a full disk, and with nobody at the end of the pipe
    let many: String = (0..100_000).map(|i| format!("{i},{}\n", i * 7)).collect(); t.put("d/a.csv", &many); t.put("d/b.csv", &many[..5000]); t.ok(&["pack", "d"]);
    for a in [&["head", "d.glass:a.csv", "-n", "90000"][..], &["tail", "d.glass", "*", "-n", "90000"], &["slice", "d.glass:a.csv", "-L", "2:"], &["wc", "d.glass"], &["wc", "d.glass", "--json"], &["grep", "1", "d.glass"], &["query", "d.glass"], &["query", "d.glass", "--format", "table"], &["head", "d.glass:a.csv", "--json"]] {
        if cfg!(target_os = "linux") { let o = t.cmd(a).stdout(File::options().write(true).open("/dev/full").unwrap()).output().unwrap(); assert_eq!(o.status.code(), Some(2), "{a:?}"); assert!(text(&o.stderr).contains("No space left"), "{a:?}") }
        let mut c = t.cmd(a).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); drop(c.stdout.take()); let s = c.wait().unwrap(); let mut e = String::new(); c.stderr.take().unwrap().read_to_string(&mut e).unwrap(); assert!(std::os::unix::process::ExitStatusExt::signal(&s) == Some(libc::SIGPIPE) && e.is_empty(), "{a:?} {s} {e}");
    }
}

/// `grep` and `query` print everything, and lines whole, unless less is asked for.
#[test] fn no_limit_unless_asked_for() {
    let t = Dir::new("limit"); let long = "y".repeat(3000); t.put("d/a.csv", format!("id,v\n{}", (0..1500).map(|i| format!("{i},hit {long}\n")).collect::<String>())); t.put("d/b.csv", "id,v\n7,hit\n8,hit\n"); t.ok(&["pack", "d"]);
    let g = t.ok(&["grep", "hit", "d.glass"]); assert_eq!(g.lines().count(), 1502); assert!(g.lines().take(1500).all(|l| l.ends_with(&long))); assert_eq!(t.notes(&["grep", "hit", "d.glass"]), "");
    let q = t.ok(&["query", "d.glass"]); assert_eq!(q.lines().count(), 1503); assert_eq!(t.notes(&["query", "d.glass"]), ""); assert_eq!(t.ok(&["query", "d.glass", "--sort", "id"]).lines().count(), 1503); assert_eq!(t.ok(&["query", "d.glass", "--count-by", "id"]).lines().count(), 1501);
    for (a, all) in [(&["grep", "hit", "d.glass"][..], &g), (&["query", "d.glass"], &q)] { assert_eq!(&t.ok(&[a, &["--all"]].concat()), all); assert_eq!(t.ok(&[a, &["--all", "-m", "3"]].concat()), t.ok(&[a, &["-m", "3"]].concat())); assert!(!t.ok(&["help", a[0]]).contains("--all")); }
    // over the whole search, not for each file
    let o = t.run(&["grep", "hit", "d.glass", "-m", "2", "--skip", "1499"]); assert_eq!(text(&o.stdout).lines().map(|l| l.split(':').next().unwrap()).collect::<Vec<_>>(), ["a.csv", "b.csv"]); assert!(text(&o.stderr).contains("--skip 1501"), "{}", text(&o.stderr)); assert_eq!(t.notes(&["grep", "hit", "d.glass", "-m", "1502"]), "");
    assert_eq!(t.ok(&["grep", "hit", "d.glass", "--skip", "1500"]), "b.csv:2:7,hit\nb.csv:3:8,hit\n"); let o = t.run(&["query", "d.glass", "-m", "2", "--select", "id"]); assert_eq!(o.stdout, b"id\n0\n1\n"); assert!(text(&o.stderr).contains("stopped after 2 rows") && !text(&o.stderr).contains("--all"));
    let o = t.run(&["grep", "hit", "d.glass", "--width", "50", "-m", "9999"]); assert!(text(&o.stdout).lines().all(|l| l.len() < 100)); assert!(text(&o.stderr).contains("1500 long lines were shortened"));
    for c in ["grep", "query"] { let h = t.ok(&["help", c]); let at = |x: &str| h.find(x).unwrap(); assert!(at("-m N") < at("Usage") && at("-m, --limit") < 1600 && h.contains("over all files together (GNU grep counts for each file)"), "{h}") }
}
/// Everything is a lot: with nobody reading for a while, results must not pile up.
#[test] fn a_slow_reader() {
    let t = Dir::new("slow"); let mut d = Dice(11); let b: String = (0..1_500_000).map(|i| format!("{i},{},{}\n", d.roll(1000), "the same words again and again")).collect(); t.put("d/a.csv", format!("a,b,c\n{b}")); t.ok(&["pack", "d"]); drop(b);
    for a in [&["grep", "", "d.glass"][..], &["grep", "-C", "1", "7", "d.glass"], &["query", "d.glass"], &["query", "d.glass", "--json"], &["query", "d.glass", "--format", "table"], &["tail", "d.glass", "-n", "+2"], &["cat", "d.glass"]] {
        let mut c = t.cmd(&[a, &["--memory", "250M", "-j", "8"]].concat()).env("GLASS_STATS", "1").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(); std::thread::sleep(std::time::Duration::from_millis(700)); let mut n = 0; let mut o = c.stdout.take().unwrap(); let mut x = vec![0; 1 << 20]; loop { match o.read(&mut x).unwrap() { 0 => break, k => n += k } }
        let o = c.wait_with_output().unwrap(); let e = text(&o.stderr); assert!(o.status.success(), "{e}"); let kb: usize = e.lines().rev().find_map(|l| l.strip_prefix("peak ")).unwrap().trim_end_matches(" kB").trim().parse().unwrap(); assert!(n > 40 << 20 && kb < 250 << 10, "{a:?}: {kb} kB for {n} bytes");
    }
}

#[test] fn tables() {
    let t = Dir::new("table"); t.put("d/a.csv", "id;name;note\n1;\"a \"\"b\"\"; c\";\n-20.5;Zoë;x\n"); t.put("d/b.jsonl", "{\"id\":1,\"n\":{\"k\":\"v\"}}\n{\"id\":null}\n"); t.put("d/c.log", "took 5 ms on om1\ntook 12 ms on om2\n"); t.put("d/z.csv", "other\n1\n"); t.put("d/n.csv", "1,2\n3,4\n"); t.ok(&["pack", "d"]);
    let q = |a: &[&str]| t.ok(&[&["query", "d.glass"], a, &["--format", "table"]].concat());
    assert_eq!(q(&["a.csv"]), "   id  name      note\n-----  --------  ----\n    1  a \"b\"; c  \n-20.5  Zoë       x\n"); assert_eq!(q(&["a.csv", "--select", "name,_line", "-m", "1"]), "name      _line\n--------  -----\na \"b\"; c      2\n");
    assert_eq!(q(&["a.csv", "z.csv"]), "   id  name      note\n-----  --------  ----\n    1  a \"b\"; c  \n-20.5  Zoë       x\n\nother\n-----\n    1\n"); assert_eq!(q(&["n.csv"]), "c1  c2\n--  --\n 1   2\n 3   4\n");
    assert_eq!(q(&["b.jsonl", "--select", "id,n.k,n"]), "id  n.k  n\n--  ---  ---------\n 1  v    {\"k\":\"v\"}\n         \n"); assert!(t.err(&["query", "d.glass", "b.jsonl", "--format", "table"], "columns").contains("--select"));
    assert_eq!(q(&["c.log", "--parse", "took {ms} ms on {host}"]), "ms  host\n--  ----\n 5  om1\n12  om2\n"); assert_eq!(q(&["c.log", "--parse", "took {ms} ms on {host}", "--sort", "ms desc", "-m", "1", "--select", "host"]), "host\n----\nom2\n"); assert_eq!(q(&["c.log", "--parse", "took {}"]), "_text\n-----------------\ntook 5 ms on om1\ntook 12 ms on om2\n");
    assert_eq!(q(&["c.log", "--parse", "{} {_} ms {on} om", "--count-by", "on"]), "on  count\n--  -----\non      2\n"); assert_eq!(q(&["a.csv", "--sort", "id"]), "   id  name      note\n-----  --------  ----\n-20.5  Zoë       x\n    1  a \"b\"; c  \n"); for f in ["table", "csv"] { t.err(&["query", "d.glass", "a.csv", "--count", "--format", f], "usage"); } assert_eq!(t.none(&["query", "d.glass", "a.csv", "--where", "id > 5", "--select", "id", "--format", "table"]), "id\n--\n");
    // the other two, and what does not go together
    assert_eq!(t.ok(&["query", "d.glass", "a.csv", "--format", "csv"]), "id,name,note\n1,\"a \"\"b\"\"; c\",\n-20.5,Zoë,x\n"); assert!(t.ok(&["query", "d.glass", "a.csv"]).starts_with("id;name;note\n")); for more in [&[][..], &["--select", "id"], &["--count"], &["--count-by", "id"], &["--sort", "id"]] { let x = [&["query", "d.glass", "a.csv"], more].concat(); assert_eq!(t.ok(&[&x[..], &["--format", "jsonl"]].concat()), t.ok(&[&x[..], &["--json"]].concat())); assert_eq!(t.ok(&[&x[..], &["--format", "jsonl", "--json"]].concat()), t.ok(&[&x[..], &["--json"]].concat())) }
    for f in ["table", "csv"] { let o = t.run(&["query", "d.glass", "a.csv", "--json", "--format", f]); assert!(o.status.code() == Some(2) && text(&o.stderr).starts_with("{\"error\":\"usage\"")) } assert!(t.err(&["query", "d.glass", "--format", "xml"], "usage").contains("table, csv, jsonl"));
    // the widths come from the first 1,000 rows; every value is whole, wherever it stands, and one long one does not fill the others with spaces
    let far = "w".repeat(500); t.put("e/a.csv", format!("a,b\n{}{far},1\n{}{far},2\n", "x,1\n".repeat(500), "x,1\n".repeat(700))); t.ok(&["pack", "e"]); let o = t.ok(&["query", "e.glass", "--format", "table"]); assert_eq!(o.lines().count(), 1204); assert!(o.starts_with("a  b\n-  -\nx  1\n") && o.ends_with(&format!("{far}  2\n")) && o.contains(&format!("\n{far}  1\nx  1\n")), "{o:.300}");
}

/// What a tester found.
#[test] fn found_by_the_tester() {
    let t = Dir::new("tester");
    // many archives of one file, unpacked side by side in one folder, where somebody has a folder with the name that glasspack used for itself
    t.put(".glass-partial/precious", "mine"); for i in 0..30 { t.put(&format!("{i}.log"), format!("{i}\n")); t.ok(&["pack", &format!("{i}.log"), "--delete-originals"]); }
    let c: Vec<_> = (0..30).map(|i| t.cmd(&["unpack", &format!("{i}.log.glass")]).stdout(Stdio::null()).spawn().unwrap()).collect(); for mut c in c { assert!(c.wait().unwrap().success()) } for i in 0..30 { assert_eq!(fs::read(t.at(&format!("{i}.log"))).unwrap(), format!("{i}\n").as_bytes()) } assert_eq!(fs::read(t.at(".glass-partial/precious")).unwrap(), b"mine");
    // a line that does not fit into memory: an error as JSON; in `grep` marked with what is missing
    let n = 60 << 20; let mut b = vec![b'x'; n]; b.extend_from_slice(b"tail\nnext x\n"); t.put("h", &b); t.ok(&["pack", "h"]);
    for c in [&["head"][..], &["tail"], &["cat"], &["slice", "-L", "1"]] { for f in [&["h.glass"][..], &["h.glass", "h", "h"]] { let mut c = t.cmd(&[c, f, &["--json", "--memory", "120M"]].concat()); c.env("GLASS_STATS", "1"); let o = c.output().unwrap(); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{e}"); assert!(e.contains("\"error\":\"memory\"") && e.contains("line 1 of h"), "{e}"); let kb: usize = e.lines().find_map(|l| l.strip_prefix("peak ")).unwrap().trim_end_matches(" kB").trim().parse().unwrap(); assert!(kb < 120 << 10, "{kb} kB") } }
    assert_eq!(t.bytes(&["cat", "h.glass", "--memory", "120M"]), b); let o = t.run(&["grep", "x", "h.glass", "--memory", "200M", "--width", "40"]); assert!(text(&o.stdout).contains(&format!(" ... [{} bytes]\n", n + 4 - 40)) && text(&o.stdout).ends_with("h:2:next x\n"), "{}", text(&o.stdout));
    let o = t.run(&["grep", "x", "h.glass", "--memory", "200M"]); let l = text(&o.stdout); let l = l.lines().next().unwrap(); let (a, m) = l.split_once(" ... [").unwrap(); assert_eq!(a.len() - 4 + m.trim_end_matches(" bytes]").parse::<usize>().unwrap(), n + 4); assert!(text(&o.stderr).contains("1 very long line was searched and printed only in its first 25.0M")); assert!(t.ok(&["grep", "x", "h.glass", "--memory", "2G"]).starts_with(&format!("h:1:{}tail\n", "x".repeat(n))));
    // CSV of JSON files, asked for by name, needs columns
    t.put("j/a.jsonl", "{\"a\":1}\n"); t.ok(&["pack", "j"]); t.err(&["query", "j.glass", "--format", "csv"], "columns"); assert_eq!(t.ok(&["query", "j.glass", "--format", "csv", "--select", "a"]), "a\n1\n"); assert_eq!(t.ok(&["query", "j.glass", "--format", "csv", "--count-by", "a"]), "a,count\n1,1\n"); assert_eq!(t.ok(&["query", "j.glass"]), "{\"a\":1}\n"); t.put("l/a.log", "took 5 ms\n"); t.ok(&["pack", "l"]); assert_eq!(t.ok(&["query", "l.glass", "--parse", "took {ms} ms", "--format", "csv"]), "ms\n5\n");
    // links are named
    t.put("real", "r\n"); sys::symlink("real", t.at("latest")).unwrap(); assert!(t.notes(&["pack", "latest", "1.log", "-o", "x.glass"]).contains("latest is a link and went in as a link, without what is in real")); assert!(t.notes(&["add", "1.log.glass", "latest"]).contains("latest is a link"));
    // a file where a folder should come
    t.put("app.log", "a\n"); t.ok(&["pack", "app.log"]); t.ok(&["add", "app.log.glass", "real"]); assert!(t.err(&["unpack", "app.log.glass"], "exists").contains("not a folder"));
    // advice that works when it is pasted
    let fix = |a: &[&str]| { let e = t.err(a, "exists"); let c = e.split("what is new to it: glass ").nth(1).unwrap().split("   to pack").next().unwrap().to_string(); let o = sys::sh(&format!("echo new | '{}' {c}", Path::new(t.cmd(&[]).get_program()).display())).current_dir(&t.0).output().unwrap(); assert!(o.status.success(), "{c}: {}", text(&o.stderr)) };
    t.put("app.log", "a\nb\n"); fix(&["pack", "app.log"]); assert_eq!(t.ok(&["cat", "app.log.glass:app.log"]), "a\nb\n"); assert!(t.fed(&["pack", "-", "-o", "s.glass"], b"hi\n").status.success()); fix(&["pack", "-", "-o", "s.glass"]); assert_eq!(t.ok(&["cat", "s.glass"]), "new\n"); t.put("-dash", "d\n"); t.ok(&["pack", "--", "-dash"]); fix(&["pack", "--", "-dash"]);
    assert!(t.err(&["cat", "s.glass", "s.glass:f"], "no-file").contains("s.glass f")); assert!(t.err(&["grep", "-o", "a", "s.glass"], "usage").contains("| grep -o")); for c in ["slice", "cat"] { t.err(&[c, "s.glass", "--lines", ""], "lines"); } assert_eq!(t.ok(&["head", "s.glass", "-n", "+3"]), "new\n");
    t.put("rp/a", "1"); t.put("rp/b", "2"); let o = t.run(&["pack", "rp", "rp/a", "-o", "rp.glass", "--delete-originals"]); assert!(o.status.success() && !t.at("rp").exists(), "{}", text(&o.stderr)); failed(t.fed(&["pack", "-", "-o", "q.glass", "--name", &format!("{}b", "a/".repeat(3000))], b"x"), &[], "name");
}

/// Every command shows itself in the help; and below, names that are not UTF-8 work.
#[test] fn the_help_of_every_command() {
    let t = Dir::new("help"); let h = t.ok(&["help", "--all"]); for w in ["pack", "add", "append", "head", "tail", "slice", "wc", "--name", "--format", "--fast", "A.glass:FILE", "- for the standard input", "pipefail"] { assert!(h.contains(w), "{w}") } for c in ["head", "tail", "slice", "wc", "append", "pack"] { assert!(t.ok(&["help", c]).contains("Usage"), "{c}") }
}
/// Only Linux: names that are no text. Other disks refuse them.
#[cfg(target_os = "linux")] #[test] fn odd_names() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt}; let t = Dir::new("odd-names");
    let n = std::ffi::OsString::from_vec(b"caf\xe9.log".to_vec()); t.put("d/b", "b\n"); fs::write(t.at("d").join(&n), "x\n").unwrap(); t.ok(&["pack", "d"]); let o = t.cmd(&["wc", "d.glass"]).arg(&n).output().unwrap(); assert_eq!(o.stdout, b"1 1 2 caf\xe9.log\n"); let o = t.cmd(&["head"]).arg(std::ffi::OsString::from_vec([b"d.glass:", n.as_bytes()].concat())).output().unwrap(); assert_eq!(o.stdout, b"x\n");
    assert!(Command::new(t.cmd(&[]).get_program()).arg("pack").arg(&n).current_dir(t.at("d")).status().unwrap().success()); assert!(t.at("d").join(std::ffi::OsString::from_vec(b"caf\xe9.log.glass".to_vec())).exists());
}
