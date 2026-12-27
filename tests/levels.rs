//! `--fast`, the default and `--small`: that they are what they say; and wrong numbers of coders in a block of `small`. Many damaged and made-up blocks: `hostile_small.rs`.
use std::{fs, path::{Path, PathBuf}, process::{Command, Output, Stdio}, time::Instant};
use glasspack::{backend::Backend, block::Worker, format::*, transform::{Class, Input}, util::{vint, Cur}};
mod speed;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("levels-{name}")); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn get(&self, p: &str) -> Vec<u8> { fs::read(self.at(p)).unwrap() }
    fn run(&self, a: &[&str]) -> Output { Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).env("GLASS_STATS", "1").stdin(Stdio::null()).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    fn err(&self, a: &[&str], code: &str) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{a:?} {e}"); e }
    fn size(&self, p: &str) -> u64 { fs::metadata(self.at(p)).unwrap().len() }
}
impl Drop for Dir { fn drop(&mut self) { if !std::thread::panicking() { let _ = fs::remove_dir_all(&self.0); } } }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

struct Rng(u64);
impl Rng { fn below(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0.wrapping_mul(0x9E3779B97F4A7C15) >> 33) as usize % n.max(1) } }
const WORDS: [&str; 24] = ["the ", "a ", "night ", "of ", "king ", "and ", "when ", "he ", "came ", "to ", "river ", "she ", "said ", "nothing ", "but ", "looked ", "at ", "old ", "house ", "with ", "its ", "windows, ", "dark.\n", "again. "];
fn prose(r: &mut Rng, n: usize) -> Vec<u8> { let mut b = vec![]; while b.len() < n { let k = r.below(24) * r.below(24) / 24; b.extend_from_slice(WORDS[k].as_bytes()); if r.below(9) == 0 { b.extend(format!("w{} ", r.below(4000)).bytes()) } } b.truncate(n); b }
fn log(r: &mut Rng, n: usize) -> Vec<u8> { (0..n).flat_map(|i| format!("2026-12-25 {:02}:{:02} host{} took {} ms\n", i / 3600 % 24, i / 60 % 60, r.below(5), r.below(9000)).into_bytes()).collect() }
fn csv(r: &mut Rng, n: usize) -> Vec<u8> { let mut s = b"id,host,ms\n".to_vec(); for i in 0..n { s.extend(format!("{i},h{},{}\n", r.below(4), r.below(500)).bytes()) } s }
fn folder(t: &Dir, r: &mut Rng) { t.put("d/a.log", log(r, 60_000)); t.put("d/b.csv", csv(r, 60_000)); t.put("d/c.txt", prose(r, 900_000)); for i in 0..40 { t.put(&format!("d/s/{i}.txt"), prose(r, 300)) } }

/// The levels are names: the same bytes as the backend; one at a time; and the default is what it was.
#[test] fn names() {
    let t = Dir::new("names"); let mut r = Rng(5); folder(&t, &mut r); let pack = |o: &str, a: &[&str]| t.ok(&[&["pack", "d", "-o", o][..], a].concat());
    for (level, backend) in [(&["--fast"][..], "zstd:3"), (&[], "zstd:9"), (&["--small"], "small")] { pack("l.glass", level); pack("b.glass", &["--backend", backend]); assert!(t.get("l.glass") == t.get("b.glass"), "{backend}"); assert!(t.ok(&["info", "l.glass"]).contains(&format!("backend {backend}"))); t.ok(&["verify", "l.glass", "d"]); fs::rename(t.at("l.glass"), t.at(&format!("{}.glass", backend.replace(':', "")))).unwrap(); fs::remove_file(t.at("b.glass")).unwrap() }
    assert!(t.size("small.glass") * 100 < t.size("zstd9.glass") * 95 && t.size("zstd9.glass") < t.size("zstd3.glass"));
    for v in ["pack", "add"] { for (a, x, y) in [(&["--fast", "--small"][..], "--fast", "--small"), (&["--small", "--backend", "xz:6"], "--small", "--backend"), (&["--backend", "zstd:9", "--fast"], "--fast", "--backend")] { let e = t.err(&[&[v, "zstd9.glass", "d"][..], a].concat(), "usage"); assert!(e.contains(x) && e.contains(y) && e.contains("cannot be used with") && e.contains("leave one of the two out"), "{e}") } }
    for (a, hint) in [(&["pack", "d", "-9"][..], "--small"), (&["pack", "d", "--best"], "--small"), (&["add", "zstd9.glass", "d", "-1"], "--fast"), (&["merge", "zstd9.glass", "small.glass", "-o", "m.glass", "--small"], "copies blocks as they are"), (&["compact", "zstd9.glass", "--small"], "keeps the level"), (&["pack", "d", "--backend", "small:3"], "small has no levels")] { let o = t.run(a); assert_eq!(o.status.code(), Some(2)); assert!(text(&o.stderr).contains(hint), "{a:?} {}", text(&o.stderr)) }
    // settings: `small` can stand there; what is typed comes first
    t.put("home/glasspack/config.toml", "backend = \"small\"\n"); pack("c.glass", &[]); assert!(t.get("c.glass") == t.get("small.glass")); pack("f.glass", &["--fast"]); assert!(t.get("f.glass") == t.get("zstd3.glass")); t.ok(&["add", "f.glass", "d/a.log", "--at", "x"]); assert!(!t.ok(&["info", "f.glass"]).contains("small"), "add goes on with the archive's own");
}
/// The same bytes for any number of threads, with one block and with several; and the same answers at every level and in mixed archives.
#[test] fn threads_and_answers() {
    let t = Dir::new("answers"); let mut r = Rng(6); folder(&t, &mut r); t.put("d/big.log", log(&mut r, 330_000)); let mut first: Option<Vec<u8>> = None;
    for j in ["1", "3", "16"] { t.ok(&["pack", "d", "-o", "s.glass", "--small", "--force", "-j", j]); let b = t.get("s.glass"); assert!(first.get_or_insert(b.clone()) == &b, "-j {j}") }
    t.ok(&["pack", "d"]); t.ok(&["pack", "d", "-o", "f.glass", "--fast"]);
    // half small, half default; and small with a fast addition, put together again
    t.ok(&["pack", "d/a.log", "d/b.csv", "-o", "m.glass"]); t.ok(&["add", "m.glass", "d/.", "--small"]); let i = t.ok(&["info", "m.glass"]); assert!(i.contains("small") && i.contains("zstd:9"), "{i}");
    t.ok(&["pack", "d/big.log", "d/c.txt", "-o", "n1.glass", "--small"]); t.ok(&["pack", "d/s", "d/a.log", "d/b.csv", "-o", "n2.glass", "--fast"]); t.ok(&["merge", "n1.glass", "n2.glass", "-o", "n.glass"]);
    t.put("e/z.log", log(&mut r, 9000)); t.ok(&["add", "n.glass", "e"]); t.ok(&["rm", "n.glass", "e"]); t.ok(&["compact", "n.glass"]); assert!(t.ok(&["info", "n.glass"]).contains("small"));
    for a in [&["grep", "host3 took 7"][..], &["grep", "-c", "river she"], &["grep", "nowhere to be found"], &["query", "*.csv", "--where", "ms > 490 and host = 'h1'", "--select", "_file,_line,id"], &["query", "*.csv", "--count-by", "host"], &["cat", "s/7.txt"], &["cat", "big.log", "--lines", "200000:200005"], &["tail", "c.txt"], &["wc"], &["schema", "*.csv"]] {
        let ask = |arch: &str| { let v: Vec<&str> = match a[0] { "grep" => [a, &[arch]].concat(), _ => [&[a[0], arch], &a[1..]].concat() }; let o = t.run(&v); assert!(matches!(o.status.code(), Some(0 | 1)), "{v:?} {}", text(&o.stderr)); let mut l: Vec<String> = text(&o.stdout).lines().map(str::to_string).collect(); if a[0] != "cat" { l.sort() } l };
        let want = ask("d.glass"); for arch in ["f.glass", "s.glass", "m.glass", "n.glass"] { assert!(ask(arch) == want, "{a:?} in {arch}") }
    }
    for a in ["s.glass", "m.glass", "n.glass"] { t.ok(&["verify", a, "d"]); }
    // `add` goes on with small, `compact` packs the rest of a cut block with it again
    t.ok(&["rm", "s.glass", "a.log"]); t.ok(&["add", "s.glass", "e/z.log"]); t.ok(&["compact", "s.glass"]); let i = t.ok(&["info", "s.glass", "--json"]); assert!(i.contains("\"backend\":\"small\"") && !i.contains("zstd"), "{i}"); assert!(t.run(&["cat", "s.glass", "z.log"]).stdout == t.get("e/z.log") && t.run(&["cat", "s.glass", "c.txt"]).stdout == t.get("d/c.txt"));
}
/// They keep to `--memory`, and an error names a limit that works.
#[test] fn memory() {
    let t = Dir::new("memory"); let mut r = Rng(7); t.put("d/a.log", log(&mut r, 400_000)); t.put("d/b.txt", prose(&mut r, 9_500_000)); t.put("d/c.csv", csv(&mut r, 900_000)); t.put("e/x.txt", prose(&mut r, 5_000_000));
    let peak = |a: &[&str]| { let o = t.run(a); let e = text(&o.stderr); (e.lines().rev().find_map(|l| l.strip_prefix("peak ")).and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.) / 1024., o) };
    t.ok(&["pack", "d", "--small"]); let whole = t.get("d.glass");
    for a in [&["pack", "d", "-o", "o.glass", "--small", "--force"][..], &["add", "d.glass", "e"], &["verify", "d.glass"], &["grep", "river she", "d.glass"], &["query", "d.glass", "*.csv", "--where", "ms > 498"], &["cat", "d.glass", "b.txt"], &["compact", "d.glass"]] { for m in ["60", "400", "1500"] {
        t.put("d.glass", &whole); if a[0] == "compact" { t.ok(&["add", "d.glass", "e", "--fast"]); t.ok(&["rm", "d.glass", "a.log"]); }
        let (mut mb, mut o) = peak(&[a, &["--memory", &format!("{m}M"), "-j", "16"]].concat()); let mut limit: f64 = m.parse().unwrap();
        if o.status.code() == Some(2) { let e = text(&o.stderr); assert!(e.contains("error[memory]"), "{a:?} {e}"); let n = e.split("--memory ").nth(1).unwrap().split('M').next().unwrap().to_string(); limit = n.parse().unwrap(); (mb, o) = peak(&[a, &["--memory", &format!("{n}M"), "-j", "16"]].concat()); }
        assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); println!("{} under {limit}: {mb:.0} MB", a[0]); assert!(mb > 1. && mb < limit, "{a:?}: {mb} MB under {limit}");
    } }
}

const SMALL: usize = 8 << 20;
fn small() -> (Backend, Worker) { let b = Backend::parse("small").unwrap(); assert_eq!(b.block, SMALL); let w = Worker::new(&b).unwrap(); (b, w) }
fn packed(w: &mut Worker, d: &[u8], class: Class) -> Vec<u8> { let (mut p, mut o) = (vec![], vec![]); w.pack(Input { data: d, breaks: &[], starts: &[], class, sample: false }, &mut p).unwrap(); w.unpack(&p, d.len(), &mut o).unwrap(); assert!(o == d); p }
/// What stands before the streams, and the streams: raw length, bytes.
fn cut(p: &[u8]) -> (Vec<u8>, Vec<(usize, Vec<u8>)>) {
    let mut c = Cur(p); for _ in 0..c.vint().unwrap() { c.u8().unwrap(); let n = c.vint().unwrap() as usize; c.take(n).unwrap(); } let head = p[..p.len() - c.0.len()].to_vec();
    let n = c.vint().unwrap(); let sizes: Vec<(usize, usize)> = (0..n).map(|_| (c.vint().unwrap() as usize, c.vint().unwrap() as usize)).collect(); (head, sizes.into_iter().map(|(p, r)| (r, c.take(p).unwrap().to_vec())).collect())
}
fn join(head: &[u8], s: &[(usize, Vec<u8>)]) -> Vec<u8> { let mut o = head.to_vec(); vint(&mut o, s.len() as u64); for (r, b) in s { vint(&mut o, b.len() as u64); vint(&mut o, *r as u64) } for (_, b) in s { o.extend_from_slice(b) } o }
/// The coders of the packed streams.
fn coders(p: &[u8]) -> Vec<u8> { cut(p).1.iter().filter(|s| s.0 != s.1.len()).map(|s| s.1[0]).collect() }

/// Every coder is used where it should be, and blocks that repeat almost everything do not go to the text coder.
#[test] fn choice() {
    let (_, mut w) = small(); let mut r = Rng(8); let d = prose(&mut r, 2_000_000); assert_eq!(coders(&packed(&mut w, &d, Class::Text)), [3]);
    // one page again and again with small changes, the weak spot of the text coder
    let page = prose(&mut r, 30_000); let mut d = vec![]; while d.len() < 6_000_000 { let at = d.len(); d.extend_from_slice(&page); for _ in 0..60 { let i = at + r.below(page.len()); d[i] = b'a' + r.below(26) as u8 } }
    let p = packed(&mut w, &d, Class::Text); let mut alone = vec![]; glasspack::text::pack(&d, &mut alone).unwrap(); println!("repeats: {} of {}, the text coder alone {}, coders {:?}", p.len(), d.len(), alone.len(), coders(&p)); assert!(p.len() < alone.len() && coders(&p).contains(&2));
    // bytes without a pattern: noticed early, in a fraction of the time that xz and the text coder need to find nothing
    let d: Vec<u8> = (0..4_000_000).map(|_| r.below(256) as u8).collect(); let time = |name: &str| { let mut o = vec![]; let now = Instant::now(); Backend::parse(name).unwrap().codec().unwrap().compress(&d, &mut o).unwrap(); (now.elapsed().as_secs_f64(), o.len()) };
    let (small, xz) = (time("small"), time("xz:6")); println!("noise: small {small:?}, xz:6 {xz:?}"); assert!(small.1 > d.len() && (small.0 < xz.0 / 3. || !speed::strict()));
    for d in [&b""[..], b"x", b"\n", b"ab\n"] { packed(&mut w, d, Class::Text); }
}
/// `o`, which ends with the last of these blocks, with an index behind them.
fn finished(o: Vec<u8>, w: glasspack::format::IndexWriter, format: u8, blocks: &[glasspack::format::Block], b: &glasspack::backend::Backend) -> Vec<u8> {
    use std::{io::Read, os::unix::fs::FileExt, sync::atomic::{AtomicU32, Ordering::Relaxed}}; static N: AtomicU32 = AtomicU32::new(0); let p = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("finished-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
    std::fs::write(&p, &o).unwrap(); let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap(); let _ = std::fs::remove_file(&p); f.write_all_at(&[format], 6).unwrap();
    let (at, foot) = w.close(&f, glasspack::format::Close { format, blocks, backends: &[glasspack::format::Named::of(b)], by: b, at: o.len() as u64, old: None }).unwrap(); f.write_all_at(&foot, at).unwrap(); let mut v = vec![]; f.read_to_end(&mut v).unwrap(); v
}
/// An archive with one file in one block, and a right checksum for whatever is in it.
fn made(block: &[u8], raw: &[u8], class: Class) -> Vec<u8> {
    let b = Backend::parse("small").unwrap(); let k = Block { off: 8, len: block.len() as u32, raw: raw.len() as u32, class, backend: 0, hash: xxhash_rust::xxh3::xxh3_64(block) }; let mut o = HEADER.to_vec(); o.extend_from_slice(block); let mut w = IndexWriter::over(&[k], None);
    w.piece(class, Piece { block: 0, off: 0, len: k.raw, lines: raw.iter().filter(|&&c| c == b'\n').count() as u32, row: 0, mid: false, open: raw.last() != Some(&b'\n'), repeat: false }); w.file(b"f.csv", class, Meta { mode: 0o644, mtime: 1, nanos: 0 }, raw.len() as u64, crc32fast::hash(raw));
    finished(o, w, FORMAT, &[k], &b)
}
/// A coder that this glasspack does not know is no damage: every command says to update. A stream under the number of another coder is damage.
#[test] fn coder_numbers() {
    let t = Dir::new("numbers"); let (_, mut w) = small(); let mut r = Rng(9);
    let mut table = b"id,name,ms\n".to_vec(); for i in 0..90_000 { table.extend(format!("{i},{}x{},{}\n", WORDS[r.below(24)].trim_end_matches([' ', '\n', ',']), r.below(9000), r.below(500)).bytes()) }
    for (d, class) in [(prose(&mut r, 300_000), Class::Text), (table.clone(), Class::Delimited(b','))] {
        let p = packed(&mut w, &d, class); let (head, s) = cut(&p); assert!(join(&head, &s) == p); t.put("ok.glass", made(&p, &d, class)); assert!(t.run(&["cat", "ok.glass"]).stdout == d);
        for i in 0..s.len() { let was = s[i].1.first().copied().unwrap_or(0); if s[i].0 == s[i].1.len() { continue } for id in [0, 1, 2, 3, 4, 77, 255] { if id == was { continue }
            let mut v = s.clone(); v[i].1[0] = id; let q = join(&head, &v); let mut o = vec![]; let e = w.unpack(&q, d.len(), &mut o).unwrap_err(); assert_eq!(e.code, if (1..=3).contains(&id) { "damaged" } else { "newer" }, "stream {i}: {was} as {id}: {e}");
            if id == 4 || id == 1 && i < 3 { t.put("q.glass", made(&q, &d, class)); let code = if id == 4 { "newer" } else { "damaged" };
                for a in [&["cat", "q.glass"][..], &["unpack", "q.glass", "-o", "out"], &["grep", "[a-z]x8999", "q.glass"]] { let e = t.err(a, code); assert!(id != 4 || e.contains("update glasspack"), "{e}"); assert!(!t.at("out").exists()) } assert_eq!(t.run(&["verify", "q.glass"]).status.code(), Some(2)) }
        } }
    }
}
