//! grep and query on awkward folders: against a plain search of the original files, and columns against text. FUZZ=n for new data.
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, process::Output};
mod sys;
use sys::Command;
use glasspack::{backend::Backend, block::Worker, grep::Pattern, transform::{split::classify, Class, Input}, view::{Columns, View}};
use xxhash_rust::xxh3::xxh3_64;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x9E3779B97F4A7C15) }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 33) as usize % n }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str { v[self.below(v.len())] }
}
fn seed(n: u64) -> Rng { Rng(n + 1_000_003 * std::env::var("FUZZ").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)) }
struct Dir(PathBuf);
impl Dir { fn new(n: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("src")).unwrap(); Dir(p) } }
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn glasspack(dir: &Dir, args: &[&str]) -> Output {
    let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(args).current_dir(&dir.0).output().unwrap();
    let e = String::from_utf8_lossy(&o.stderr); assert!(!e.contains("panicked") && !e.contains("error[bug]") && matches!(o.status.code(), Some(0..=2)), "{args:?}: {:?} {e}", o.status); o
}
fn text(o: &Output) -> String { String::from_utf8_lossy(&o.stdout).into_owned() }

fn csv_row(r: &mut Rng, quotes: bool) -> String {
    let host = if quotes && r.below(40) == 0 { r.pick(&["\"om,2\"", "\"o\"\"m\"", "\"a\nb\"", "\"\"", "x\"y"]) } else { r.pick(&["om1", "om2", "rs1", "", "error"]) };
    format!("{},{host},{}.{:02},{}", r.below(1000), r.below(90), r.below(100), r.pick(&["200", "404", "500", "", "n/a"]))
}
fn json_row(r: &mut Rng) -> String {
    let (n, h) = (r.below(1000), r.pick(&["om1", "om2", "a\\\"b", "\\u00e9rr", "error 42"]));
    match r.below(12) { 0 => format!("{{\"id\": {n}, \"host\": null}}"), 1 => format!("{{\"id\": \"{n}\", \"in\": {{\"ms\": {}, \"l\": [1, {{\"x\": {n}}}]}}}}", r.below(50)), 2 => format!("{{\"host\": \"{h}\", \"id\": -{n}.5, \"ok\": true}}"), 3 => format!("[{n}, \"{h}\"]"), _ => format!("{{\"id\": {n}, \"host\": \"{h}\", \"ms\": {}.{}, \"ok\": {}}}", r.below(99), r.below(10), r.pick(&["true", "false"])) }
}
fn log_row(r: &mut Rng) -> String {
    match r.below(9) { 0 => "plain words only".into(), 1 => format!("ERROR code={} at 0x{:x}", r.below(99), r.next()), 2 => String::new(), 3 => "tab\there \u{e9}\u{3b1} warning".into(), 4 => format!("took{}ms", r.below(300)), 5 => format!("user{} \u{1} odd", r.below(9)), _ => format!("2026-12-{:02}T0{}:00 took {} ms on om{}", r.below(28) + 1, r.below(9), r.below(400), r.below(3)) }
}
/// Files of all sorts; stretches of them are used again, so that pieces start and end anywhere.
fn folder(d: &Dir, r: &mut Rng) -> BTreeMap<String, Vec<u8>> {
    // the tests ask for many rows of each kind, and whether chance makes so many is no question of the program: with FUZZ=360905 `searches_1` had no 101 rows of one. So a kind that has too few after 60 files gets one more file. Of CSV only that counts which has the names of its columns and is in `d1`, where one question looks for `id`
    let mut files = BTreeMap::new(); let mut old: Vec<Vec<u8>> = vec![]; let mut made = [0; 4]; const ENOUGH: usize = 900;
    for i in 0.. {
        let more = i >= 60; let mut counts = true; let (kind, n) = if !more { (r.below(6), [1, 5, 60, 900, 7000][r.below(5)]) } else { let Some(k) = made.iter().position(|&n| n < ENOUGH) else { break }; ([0, 2, 3, 4][k], ENOUGH) }; let mut b = String::new(); let end = if r.below(4) == 0 { "\r\n" } else { "\n" };
        let quotes = r.below(2) == 0; let name = match kind {
            0 | 1 => { let head = r.below(5) > 0 || more; if head { b.push_str("id,host,ms,status"); b.push_str(end) } let k = if more { 1 } else { i % 3 }; if !head || k != 1 { counts = false } for _ in 0..n { b.push_str(&csv_row(r, quotes)); b.push_str(end) } format!("d{k}/t{i}.csv") }
            2 => { for _ in 0..n { b.push_str(&json_row(r)); b.push_str(end); if r.below(3000) == 0 { b.push_str(r.pick(&["{\"id\": 5,\n", "not json\n", "\n", "{\"id\":\n 7}\n"])) } } format!("d{}/e{i}.jsonl", i % 3) }
            3 => { let v: Vec<String> = (0..n.min(900)).map(|_| json_row(r).replace(", ", ",\n  ")).collect(); b = if r.below(2) == 0 { format!("[\n{}\n]\n", v.join(",\n")) } else { v.join("\n") }; format!("p{i}.json") }
            _ => { for _ in 0..n { b.push_str(&log_row(r)); b.push_str(end) } format!("logs/l{i}.log") }
        };
        let mut b = b.into_bytes();
        if kind != 3 { for _ in 0..r.below(3) { if let Some(o) = (!old.is_empty()).then(|| &old[r.below(old.len())]) { let a = r.below(o.len() + 1); let e = a + r.below(o.len() - a + 1); if name.ends_with(".log") { b.extend_from_slice(&o[a..e]) } } } }
        if r.below(3) == 0 { b.pop(); } if r.below(8) == 0 && !old.is_empty() && name.ends_with(".log") && !more { b = old[r.below(old.len())].clone(); counts = false }
        if b.contains(&0) { continue } if counts { made[[0, 0, 1, 2, 3, 3][kind]] += if kind == 3 { n.min(900) } else { n } } old.push(b.clone()); files.insert(name, b);
    }
    // one line longer than a block, with matches on both sides of the block's end
    let mut long = "start error 1 ".repeat(200); long.push_str(&(0..900_000u64).map(|i| format!("{} ", i * 7919 % 100_003)).collect::<String>()); long.push_str("took 77 ms on om2\nlast took 5 ms on om1"); files.insert("logs/long.log".into(), long.into_bytes());
    for (n, b) in &files { let p = d.0.join("src").join(n); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    files
}
fn lines(b: &[u8]) -> Vec<&[u8]> { let mut v: Vec<&[u8]> = b.split(|&c| c == b'\n').collect(); if v.last() == Some(&&b""[..]) { v.pop(); } v }

fn searches(n: u64) { searches_with(n, seed(n)) }
fn searches_with(n: u64, mut r: Rng) {
    let d = Dir::new(&format!("search{n}")); let files = folder(&d, &mut r); let o = glasspack(&d, &["pack", "src", "-o", "a.glass"]); assert!(o.status.success(), "{:?}", o);
    let packed: Vec<&String> = { let l = text(&glasspack(&d, &["ls", "a.glass"])); files.keys().filter(|k| l.lines().any(|x| x == k.as_str())).collect() }; assert_eq!(packed.len(), files.len());
    let mut hits = 0;
    for (p, opt) in [("error", ""), ("ERROR", "-i"), ("took [0-9]+ ms", ""), ("[0-9]{3}", ""), ("om2", "-w"), ("^$", ""), ("\\s+$", ""), ("ms on", "-F"), ("\"id\": 7", ""), (",om", "-F"), ("a\\b|b$", ""), ("é", "-i"), ("5", "-v"), ("[^x]\\s[0-9]", ""), ("0,error", ""), ("zz9zz", ""), ("(warn|plain) ?[a-z]+", ""), ("77 ms", ""), ("\\Atook", ""), ("(?i)TOOK 1", "")] {
        let re = regex::bytes::RegexBuilder::new(&match opt { "-F" => regex::escape(p), "-w" => format!(r"\b{{start-half}}(?:{p})\b{{end-half}}"), _ => p.into() }).case_insensitive(opt == "-i").build().unwrap();
        let mut want: Vec<String> = vec![]; let mut counts = vec![];
        for (n, b) in &files { let mut c = 0; for (i, l) in lines(b).iter().enumerate() { if re.is_match(l) != (opt == "-v") { want.push(format!("{n}:{}:{}", i + 1, String::from_utf8_lossy(l))); c += 1 } } if c > 0 { counts.push(format!("{n}:{c}")) } }
        let mut a = vec!["grep", p, "a.glass", "--all"]; if !opt.is_empty() { a.push(opt) }
        let first = glasspack(&d, &a); a.push("--plain"); assert!(first.stdout == glasspack(&d, &a).stdout, "{p} {opt}: columns and text disagree"); a.pop(); a.extend(["-j", "1"]); assert!(first.stdout == glasspack(&d, &a).stdout, "{p}: one thread");
        let out = text(&first); let mut got: Vec<&str> = out.split('\n').collect(); got.pop(); got.sort_unstable(); let mut w: Vec<&str> = want.iter().map(|s| s.as_str()).collect(); w.sort_unstable();
        assert_eq!(got.len(), w.len(), "{p} {opt}"); for (g, w) in got.iter().zip(&w) { assert!(g == w, "{p} {opt}:\n{:.200}\n{:.200}", g, w) } hits += w.len();
        assert_eq!(first.status.code(), Some(w.is_empty() as i32));
        a.push("-c"); let c = text(&glasspack(&d, &a)); let mut c: Vec<&str> = c.lines().collect(); c.sort_unstable(); counts.sort_unstable(); assert_eq!(c, counts, "{p} -c");
        a.pop(); a.push("-l"); assert_eq!(text(&glasspack(&d, &a)).lines().count(), counts.len(), "{p} -l");
        // a page after another gives the same lines
        let all: Vec<&str> = out.lines().collect(); let mut paged = vec![]; for s in 0..3 { let s = (s * 7).to_string(); let mut b = vec!["grep", p, "a.glass", "--limit", "7", "--skip", &s, "--width", "9000000"]; if !opt.is_empty() { b.push(opt) } paged.push(text(&glasspack(&d, &b))) }
        assert_eq!(paged.concat().lines().collect::<Vec<_>>(), all[..all.len().min(21)], "{p}: pages");
        // context: every line within reach of a match, once, in order
        if want.len() < 3000 && opt != "-v" { let mut b = vec!["grep", p, "a.glass", "--all", "-C", "2"]; if !opt.is_empty() { b.push(opt) } let o = text(&glasspack(&d, &b)); let mut n = 0;
            for (_, b) in &files { let l = lines(b); n += (0..l.len()).filter(|&i| (i.saturating_sub(2)..(i + 3).min(l.len())).any(|j| re.is_match(l[j]))).count() } assert_eq!(o.split('\n').filter(|l| *l != "--").count() - 1, n, "{p} -C 2") }
    }
    assert!(hits > 1000, "{hits}");
    let mut rows = 0;
    for (glob, w) in [("*.csv", "id > 500"), ("*.csv", "host = om2 and ms < 40.5"), ("*.csv", "status != 200"), ("*.csv", "not (status >= 404)"), ("*.csv", "host is null or status = 'n/a'"), ("*.csv", "host ~ '[,\"y]'"), ("*.csv", "_line < 4 and id >= 0"), ("*.csv", "ms = 5"),
        ("*.jsonl", "id > 900"), ("*.jsonl", "host = 'a\"b' or host contains err"), ("*.jsonl", "in.ms < 20 and in.l[1].x > 5"), ("*.jsonl", "ok = true and ms >= 50"), ("*.jsonl", "not ok = true"), ("*.jsonl", "host is null"), ("*.json", "id != 5"), ("*.json", "ms <= 9.5"), ("d1/*", "id in (1, 2, 3, 400, 401)")] {
        for sel in ["_file,_line,id,host", "id", ""] { for js in [false, true] {
            let mut a = vec!["query", "a.glass", glob, "--where", w, "--all"]; if !sel.is_empty() { a.extend(["--select", sel]) } if js { a.push("--json") }
            // files without a header have the columns c1...
            let x = glasspack(&d, &a); a.push("--plain"); let y = glasspack(&d, &a); assert!(x.stdout == y.stdout && x.stderr == y.stderr, "{glob} {w} {sel}: {}\n{}", text(&x).lines().zip(text(&y).lines()).find(|(a, b)| a != b).map_or("lengths".into(), |(a, b)| format!("{a:.300}\n{b:.300}")), String::from_utf8_lossy(&y.stderr));
            a.pop(); a.extend(["-j", "1"]); assert!(x.stdout == glasspack(&d, &a).stdout);
            if sel == "id" && js { let n = text(&x).lines().count(); rows += n; let c = glasspack(&d, &["query", "a.glass", glob, "--where", w, "--count"]); assert_eq!(text(&c).trim(), n.to_string(), "{w}") }
        } }
    }
    assert!(rows > 1000, "{rows}");
    // sorted and counted, against the same done here with the rows as they come
    for (glob, col) in [("*.csv", "id"), ("*.csv", "host"), ("*.csv", "ms"), ("*.csv", "status"), ("*.jsonl", "id"), ("*.jsonl", "host"), ("*.jsonl", "in.ms"), ("*.jsonl", "ok"), ("*.json", "host")] {
        let run = |more: &[&str]| { let mut a = vec!["query", "a.glass", glob, "--json"]; a.extend(more); let o = glasspack(&d, &a); assert!(o.status.success(), "{a:?} {}", String::from_utf8_lossy(&o.stderr)); text(&o) };
        let sel = format!("{col},_file,_line"); let plain = run(&["--select", &sel, "--all"]); let skip = col.len() + 4;
        let value = |l: &str| { let v = l[skip..l.rfind(",\"_file\"").unwrap()].to_string(); if v == "\"\"" { "null".into() } else { v } };
        let key = |v: &str| { let t = v.trim_matches('"'); match t.trim().parse::<f64>() { Ok(x) => (0, x, String::new()), _ if v == "null" => (2, 0., String::new()), _ => (1, 0., t.to_string()) } };
        let cmp = |a: &str, b: &str, down: bool| { let (a, b) = (key(a), key(b)); let o = a.1.total_cmp(&b.1).then_with(|| a.2.cmp(&b.2)); a.0.cmp(&b.0).then(if down { o.reverse() } else { o }) };
        for down in [false, true] {
            let mut want: Vec<(String, &str)> = plain.lines().map(|l| (value(l), l)).collect(); assert!(want.len() > 100); want.sort_by(|a, b| cmp(&a.0, &b.0, down)); let want: Vec<&str> = want.into_iter().map(|x| x.1).collect();
            let s = format!("{col} {}", if down { "desc" } else { "asc" }); let got = run(&["--select", &sel, "--sort", &s, "--all"]);
            if let Some((g, w)) = got.lines().zip(&want).find(|(g, w)| g != *w) { panic!("{glob} {s}:\n{g}\n{w}") } assert_eq!(got.lines().count(), want.len());
            for more in [&["--plain"][..], &["-j", "1"]] { assert!(got == run(&[&["--select", &sel, "--sort", &s, "--all"], more].concat()), "{glob} {s} {more:?}") }
            assert_eq!(run(&["--select", &sel, "--sort", &s, "--skip", "5", "-m", "40"]).lines().collect::<Vec<_>>(), want[5..45], "{glob} {s}: a page");
        }
        let mut n: BTreeMap<String, usize> = BTreeMap::new(); for l in plain.lines() { *n.entry(value(l)).or_default() += 1 }
        let mut want: Vec<(String, usize)> = n.into_iter().collect(); want.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| cmp(&a.0, &b.0, false))); let want: Vec<String> = want.into_iter().map(|(v, n)| format!("{{\"{col}\":{v},\"count\":{n}}}")).collect();
        let got = run(&["--count-by", col, "--all"]); assert_eq!(got.lines().collect::<Vec<_>>(), want, "{glob} {col}"); assert!(got == run(&["--count-by", col, "--all", "--plain"]) && got == run(&["--count-by", col, "--all", "-j", "1"]));
    }
    for a in [vec!["query", "a.glass", "*.log", "--parse", "took {ms} ms on {host}", "--where", "ms > 100 and host != om1", "--all"], vec!["query", "a.glass", "*.log", "--parse", "code=(?P<c>[0-9]+)", "--select", "_line,c", "--all", "--json"], vec!["query", "a.glass", "*.log", "--parse", "took {ms} ms", "--count"]] {
        let x = glasspack(&d, &a); assert!(x.status.success() && x.stdout.len() > 2); let mut b = a.clone(); b.push("--plain"); assert!(x.stdout == glasspack(&d, &b).stdout, "{a:?}");
    }
    for a in [vec!["schema", "a.glass", "--all"], vec!["schema", "a.glass", "--json", "*.csv"], vec!["info", "a.glass"], vec!["info", "a.glass", "--json"], vec!["ls", "a.glass", "--json"], vec!["cat", "a.glass", "*.csv", "--json"], vec!["help", "--all"]] { let o = glasspack(&d, &a); assert!(o.status.success() && !o.stdout.is_empty(), "{a:?} {o:?}") }
    // cat with a pattern: the files one after another, ready for a pipe
    let o = glasspack(&d, &["cat", "a.glass", "logs/*"]); assert_eq!(o.stdout.len(), files.iter().filter(|f| f.0.starts_with("logs/")).map(|f| f.1.len()).sum::<usize>());
}
#[test] fn searches_1() { searches(1) }
#[test] fn searches_2() { searches(22) }
#[test] fn searches_3() { searches(333) }
/// `searches_1` with FUZZ=360905, found on a real Windows 11: the made folder had too few rows of one kind, and that was all that was wrong.
#[test] fn searches_with_few_rows() { searches_with(4, Rng(1 + 1_000_003 * 360_905)) }

/// What a person would expect, written out.
#[test] fn answers() {
    let d = Dir::new("answers"); let put = |n: &str, t: &str| fs::write(d.0.join("src").join(n), t).unwrap();
    put("a.csv", "id,name,ms\n1,\"x, y\",10\n2,,5.5\n3,\"two\nlines\",\n4,\"q\"\"q\",007\n"); put("b.csv", "7,8\n9,10\n"); put("list.json", "[{\"a\": 1, \"b\": {\"c\": \"\\u0041\"}},\n {\"a\": 2}]");
    put("doc.json", "{\n \"a\": 3,\n \"b\": {\"c\": [1, 2]}\n}\n"); put("bad.jsonl", "{\"a\": 4}\n{\"a\": \n{\"a\": 5}\n"); put("t.log", "took 5 ms on om1\nnothing\ntook 50 ms on om2\n"); put("empty.csv", ""); put("bin.dat", "a\0b error\n");
    assert!(glasspack(&d, &["pack", "src", "-o", "a.glass"]).status.success());
    let q = |a: &[&str]| { let mut v = vec!["query", "a.glass"]; v.extend(a); let o = glasspack(&d, &v); (text(&o), String::from_utf8_lossy(&o.stderr).into_owned()) };
    assert_eq!(q(&["a.csv", "--select", "_line,name,ms"]).0, "_line,name,ms\n2,\"x, y\",10\n3,,5.5\n4,\"two\nlines\",\n6,\"q\"\"q\",007\n");
    assert_eq!(q(&["a.csv", "--where", "ms <= 7"]).0, "id,name,ms\n2,,5.5\n4,\"q\"\"q\",007\n");
    assert_eq!(q(&["a.csv", "--where", "name is null or ms is null", "--json"]).0, "{\"id\":2,\"name\":null,\"ms\":5.5}\n{\"id\":3,\"name\":\"two\\nlines\",\"ms\":null}\n");
    assert_eq!(q(&["b.csv", "--where", "c2 > 8"]).0, "9,10\n"); assert_eq!(q(&["b.csv", "--header", "yes", "--select", "7"]).0, "7\n9\n");
    assert_eq!(q(&["list.json", "doc.json", "--select", "_file,_line,a,b.c", "--json"]).0, "{\"_file\":\"doc.json\",\"_line\":1,\"a\":3,\"b.c\":[1, 2]}\n{\"_file\":\"list.json\",\"_line\":1,\"a\":1,\"b.c\":\"A\"}\n{\"_file\":\"list.json\",\"_line\":2,\"a\":2,\"b.c\":null}\n");
    let (o, e) = q(&["bad.jsonl", "--select", "a"]); assert_eq!(o, "a\n4\n5\n"); assert!(e.contains("1 line or record could not be read as JSON") && e.contains("bad.jsonl:2"), "{e}");
    assert_eq!(q(&["t.log", "--parse", "took {ms} ms on {host}", "--where", "ms > 9", "--select", "host,ms,_line"]).0, "host,ms,_line\nom2,50,3\n");
    assert!(q(&["a.csv", "--where", "nme = 1"]).1.contains("columns: id, ms, name")); assert!(q(&["t.log"]).1.contains("error[no-columns]")); assert!(q(&["a.csv", "--where", "ms >"]).1.contains("error[where]"));
    let (o, e) = q(&["a.csv", "--limit", "2", "--select", "id"]); assert_eq!(o, "id\n1\n2\n"); assert!(e.contains("--skip 2"), "{e}"); assert_eq!(q(&["a.csv", "--skip", "3", "--select", "id"]).0, "id\n4\n");
    assert_eq!(q(&["empty.csv", "a.csv", "--count"]).0, "4\n");
    let g = |a: &[&str]| { let mut v = vec!["grep"]; v.extend(a); text(&glasspack(&d, &v)) };
    assert_eq!(g(&["om[12]", "a.glass", "--json", "--limit", "1"]), "{\"file\":\"t.log\",\"line\":1,\"text\":\"took 5 ms on om1\"}\n"); assert_eq!(g(&["error", "a.glass"]), ""); assert_eq!(g(&["nothing", "a.glass", "-C", "1"]), "t.log-1-took 5 ms on om1\nt.log:2:nothing\nt.log-3-took 50 ms on om2\n");
    assert_eq!(g(&["on", "a.glass", "t.log", "-c"]), "t.log:2\n"); assert!(String::from_utf8_lossy(&glasspack(&d, &["grep", "(", "a.glass"]).stderr).contains("error[pattern]"));
}

/// Damaged columns and indexes must give an error or some answer, never a crash.
#[test] fn damage() { damaged(7) }
#[test] fn damage_sizes() { damaged(1_000_010) } // an index whose blocks are larger than the file made `info` crash
fn damaged(n: u64) {
    let mut r = seed(n); let mut w = Worker::new(&Backend::parse("zstd:1").unwrap()).unwrap(); let mut opened = 0;
    let pats: Vec<Pattern> = ["om2", "took 5", "err", "0x[0-9a-f]+ x", "12"].iter().map(|p| Pattern::new(p, Default::default()).unwrap()).collect();
    for i in 0..60 {
        let t: String = (0..1500).map(|_| (match i % 3 { 0 => log_row(&mut r), 1 => csv_row(&mut r, true), _ => json_row(&mut r) }) + "\n").collect(); let b = t.as_bytes(); let class = classify(b); assert!(class != Class::Binary);
        let mut p = vec![]; w.pack(Input { data: b, breaks: &[], starts: &[], class, sample: false }, &mut p).unwrap();
        for round in 0..60 {
            let mut q = p.clone(); if round > 0 { for _ in 0..1 + r.below(3) { let i = if r.below(2) == 0 { r.below(q.len().min(400)) } else { r.below(q.len()) }; q[i] = r.next() as u8 } }
            let Ok(Some(parts)) = w.open(&q) else { continue }; let Ok(v) = View::new(&parts) else { continue }; opened += 1;
            for p in &pats { let _ = p.candidates(&v); }
            let (mut c, mut o) = (Columns::default(), vec![]); let mut ok = true; for i in 0..v.h.lines { if v.line(i, &mut c, &mut o).is_err() { ok = false; break } o.push(b'\n') }
            if round == 0 { assert!(ok && o == b) }
        }
    }
    assert!(opened > 500, "{opened}");

    let d = Dir::new(&format!("damage{n}")); for i in 0..12 { let t: String = (0..300).map(|_| (if i % 2 == 0 { csv_row(&mut r, true) } else { json_row(&mut r) }) + "\n").collect(); fs::write(d.0.join(format!("src/f{i}.{}", ["csv", "jsonl"][i % 2])), if i > 8 { &t[..t.len() / 2] } else { &t }).unwrap() }
    fs::copy(d.0.join("src/f0.csv"), d.0.join("src/g.csv")).unwrap(); assert!(glasspack(&d, &["pack", "src", "-o", "a.glass"]).status.success());
    let good = fs::read(d.0.join("a.glass")).unwrap(); let n = good.len(); let at = u64::from_le_bytes(good[n - 56..n - 48].try_into().unwrap()) as usize;
    for _ in 0..150 {
        let mut b = good.clone(); for _ in 0..1 + r.below(3) { let i = at + r.below(n - 56 - at); b[i] = r.next() as u8 } let h = xxh3_64(&b[at..n - 16]); b[n - 16..n - 8].copy_from_slice(&h.to_le_bytes()); fs::write(d.0.join("b.glass"), &b).unwrap();
        for a in [vec!["grep", "om2", "b.glass", "--all"], vec!["grep", "e", "b.glass", "-c"], vec!["query", "b.glass", "--where", "id > 5"], vec!["schema", "b.glass"], vec!["info", "b.glass"]] { glasspack(&d, &a); }
    }
}
