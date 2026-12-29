//! Lines that end with CR LF, as Windows writes them (number 17 of its special cases): the same bytes come back, and every system answers the same. The answers are those of Linux.
use std::{fs, path::{Path, PathBuf}, process::Stdio};
mod sys;
use sys::Command;
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ends-{name}")); sys::clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.0.join(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn run(&self, a: &[&str]) -> (i32, Vec<u8>) { let o = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())).args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.0.join("home")).stdin(Stdio::null()).output().unwrap(); assert!(matches!(o.status.code(), Some(0 | 1)), "{a:?} {}", String::from_utf8_lossy(&o.stderr)); (o.status.code().unwrap(), o.stdout) }
}
impl Drop for Dir { fn drop(&mut self) { sys::clean(&self.0) } }
/// HELP: `$` is the place before the `\n`, as for GNU grep, so 'ms$' finds nothing in a file from Windows; and what HELP offers in its place finds the lines of both kinds.
#[test] fn the_end_of_a_line() {
    let help = include_str!("../HELP.md"); assert!(help.contains("**`glass grep 'ms$'` finds nothing in a file from Windows.**") && help.contains("Write `'ms\\r?$'`: it fits both kinds of lines.")); let t = Dir::new("dollar"); t.put("d/win.log", "a 5 ms\r\nb 6 s\r\nc 7 ms\r\n"); t.put("d/unix.log", "a 5 ms\nb 6 s\nc 7 ms\n"); t.run(&["pack", "d"]);
    for (what, n, want) in [("ms$", "win.log", None), ("ms$", "unix.log", Some("")), ("ms\\r?$", "win.log", Some("\r")), ("ms\\r?$", "unix.log", Some(""))] { let (c, o) = t.run(&["grep", what, "d.glass", n]); assert_eq!((c, String::from_utf8(o).unwrap()), want.map_or((1, String::new()), |e| (0, format!("{n}:1:a 5 ms{e}\n{n}:3:c 7 ms{e}\n"))), "{what} {n}") }
}
#[test] fn windows_lines() {
    let t = Dir::new("crlf"); let csv = "id,name,ms\r\n1,ann,5\r\n2,\"b\r\nc\",70\r\n3,,9\r\n"; let log = "GET /a took 5 ms\r\nGET /b took 70 ms\r\n\r\nlast one"; let old = "a\rb\rc\r"; let mixed = "x 1\r\nx 2\nx 3\r\r\nx 4\x1a\r\n"; let json = "{\"a\":1}\r\n{\"a\":2}\r\n";
    for (n, b) in [("t.csv", csv), ("a.log", log), ("old.txt", old), ("mixed.log", mixed), ("j.jsonl", json)] { t.put(&format!("d/{n}"), b) } let big: String = (0..200_000).map(|i| format!("{i},n{},{}\r\n", i % 7, i * 7919 % 1000)).collect(); t.put("d/big.csv", format!("id,name,ms\r\n{big}"));
    for level in ["--fast", "--small", "--backend=zstd:9"] {
        t.run(&["pack", "d", "--force", level]); let get = |a: &[&str]| t.run(a); let _ = fs::remove_dir_all(t.0.join("o")); t.run(&["unpack", "d.glass", "-o", "o"]); sys::same(&t.0.join("d"), &t.0.join("o"));
        for (n, b) in [("t.csv", csv), ("a.log", log), ("old.txt", old), ("mixed.log", mixed), ("j.jsonl", json)] { assert_eq!(get(&["cat", "d.glass", n]).1, b.as_bytes(), "{n}") }
        let text = |a: &[&str]| { let (c, o) = get(a); (c, String::from_utf8(o).unwrap()) };
        for (a, c, want) in [(&["query", "d.glass", "t.csv"][..], 0, csv), (&["query", "d.glass", "t.csv", "--where", "ms = 9"], 0, "id,name,ms\r\n3,,9\r\n"), (&["query", "d.glass", "t.csv", "--json"], 0, "{\"id\":1,\"name\":\"ann\",\"ms\":5}\n{\"id\":2,\"name\":\"b\\r\\nc\",\"ms\":70}\n{\"id\":3,\"name\":null,\"ms\":9}\n"),
            (&["query", "d.glass", "a.log", "--parse", "GET {path} took {ms} ms"], 0, "path,ms\n/a,5\n/b,70\n"), (&["query", "d.glass", "j.jsonl"], 0, json), (&["query", "d.glass", "big.csv", "--where", "ms = 999", "--count"], 0, "200\n"),
            (&["grep", "ms$", "d.glass", "a.log"], 1, ""), (&["grep", "ms.$", "d.glass", "a.log"], 0, "a.log:1:GET /a took 5 ms\r\na.log:2:GET /b took 70 ms\r\n"), (&["grep", "^$", "d.glass", "a.log"], 1, ""), (&["grep", "x", "d.glass", "mixed.log"], 0, "mixed.log:1:x 1\r\nmixed.log:2:x 2\nmixed.log:3:x 3\r\r\nmixed.log:4:x 4\u{1a}\r\n"),
            (&["wc", "d.glass", "a.log", "mixed.log", "old.txt"], 0, " 3 12 47 a.log\n 4  8 21 mixed.log\n 0  3  6 old.txt\n 7 23 74 total\n"), (&["head", "d.glass", "a.log", "-n", "1"], 0, "GET /a took 5 ms\r\n"), (&["tail", "d.glass", "mixed.log", "-n", "2"], 0, "x 3\r\r\nx 4\u{1a}\r\n"), (&["cat", "d.glass", "a.log", "-L", "2"], 0, "GET /b took 70 ms\r\n")] { assert_eq!(text(a), (c, want.to_string()), "{level} {a:?}") }
        let s = text(&["schema", "d.glass", "t.csv"]).1; assert!(s.contains("  ms      integer          100%  5 | 70 | 9\n") && !s.contains('\r'), "{s:?}");
    }
}
