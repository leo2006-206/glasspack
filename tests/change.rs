//! `rm`, `compact`, `merge`: against a model, killed, without room on the disk, side by side, with damaged and made-up archives; and each point of INTERFACE.md, "Learned from the reviews".
//! A longer random run, and one with files of many blocks: CHANGE_SEED=7 CHANGE_STEPS=2000 CHANGE_SIZE=20 cargo test --test change random_0
use std::{collections::BTreeMap, fs::{self, File}, io::Read, path::{Path, PathBuf}, process::{Output, Stdio}, time::{Duration, Instant, SystemTime}};
mod forge;
mod speed;
mod sys;
use sys::Command;
use sys::Meta;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("change-{name}")); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); let d = Dir(p); d.config("[commands]\n\"gzip -1\" = \"gzip -d\"\n"); d }
    fn config(&self, s: &str) { fs::write(self.at("home/glasspack/config.toml"), s).unwrap() }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn get(&self, p: &str) -> Vec<u8> { fs::read(self.at(p)).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ok(&self, a: &[&str]) -> String { let o = self.run(a); assert_eq!(o.status.code(), Some(0), "{a:?} {}", text(&o.stderr)); text(&o.stdout) }
    fn err(&self, a: &[&str], code: &str) -> String { let o = self.run(a); let e = text(&o.stderr); assert_eq!(o.status.code(), Some(2), "{a:?} {}", text(&o.stdout)); assert!(e.contains(&format!("error[{code}]")), "{a:?} {e}"); assert!(o.stdout.is_empty()); e }
    fn names(&self) -> Vec<String> { let mut v: Vec<String> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); v.sort(); v }
    fn ls(&self, a: &str) -> Vec<String> { self.ok(&["ls", a]).lines().map(str::to_string).collect() }
}
impl Drop for Dir { fn drop(&mut self) { if !std::thread::panicking() { let _ = fs::remove_dir_all(&self.0); } } }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
/// Small numbers that look random.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 11) % n }
    fn of<'a, T>(&mut self, v: &'a [T]) -> &'a T { &v[self.roll(v.len() as u64) as usize] }
}
fn log(d: &mut Dice, n: u64) -> Vec<u8> { let from = d.roll(100_000); (0..n).flat_map(|i| format!("2026-12-25 {:06} host{} took {} ms\n", from + i, d.roll(5), d.roll(9000)).into_bytes()).collect() }
fn csv(d: &mut Dice, n: u64) -> Vec<u8> { let mut s = b"id,host,ms\n".to_vec(); let from = d.roll(100_000); for i in 0..n { s.extend_from_slice(format!("{},h{},{}\n", from + i, d.roll(4), d.roll(500)).as_bytes()) } s }
fn noise(d: &mut Dice, n: u64) -> Vec<u8> { (0..n).map(|_| d.roll(256) as u8).collect() }

/// A folder of plain files on which everything is done as well that is done to the archive.
type Model = BTreeMap<String, Vec<u8>>;
fn model(root: &Path) -> Model {
    fn go(root: &Path, at: &Path, m: &mut Model) { for e in fs::read_dir(at).unwrap() { let p = e.unwrap().path(); let t = fs::symlink_metadata(&p).unwrap(); if t.is_dir() { go(root, &p, m) } else { m.insert(sys::name(p.strip_prefix(root).unwrap()), if t.is_symlink() { b"\0link".to_vec() } else { fs::read(&p).unwrap() }); } } }
    let mut m = Model::new(); go(root, root, &mut m); m
}
/// Copies what is in a folder into another, over what is there, with times and permissions. `over`: also files that are there.
fn copy(from: &Path, to: &Path, over: bool) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let p = e.unwrap().path(); let q = to.join(p.file_name().unwrap()); let m = fs::symlink_metadata(&p).unwrap(); if m.is_dir() { copy(&p, &q, over); continue }
        if fs::symlink_metadata(&q).is_ok() { if !over { continue } fs::remove_file(&q).unwrap() }
        if m.is_symlink() { sys::symlink(fs::read_link(&p).unwrap(), &q).unwrap(); continue } fs::copy(&p, &q).unwrap(); File::options().write(true).open(&q).unwrap().set_modified(m.modified().unwrap()).unwrap();
    }
}
/// The archive holds what the model holds, and answers as it does.
fn check(t: &Dir, d: &mut Dice, a: &str, m: &str, full: bool, what: &str) {
    let j = *d.of(&["1", "16"]); let o = t.run(&["verify", a, m, "-j", j]); assert!(o.status.success(), "{what}: {}{}", text(&o.stdout), text(&o.stderr)); assert!(!text(&o.stderr).contains("another time"), "{what}: {}", text(&o.stderr));
    let files = model(&t.at(m)); let want: Vec<String> = files.keys().cloned().collect(); let mut got = t.ls(a); got.sort(); assert_eq!(got, want, "{what}"); if !full { return }
    let real: Vec<(&String, &Vec<u8>)> = files.iter().filter(|f| f.1 != b"\0link").collect(); if real.is_empty() { return }
    let lines = |b: &[u8]| b.iter().filter(|&&c| c == b'\n').count(); let list: Vec<&(&String, &Vec<u8>)> = real.iter().filter(|f| !f.0.ends_with(".bin")).collect(); if list.is_empty() { return }
    let wc = t.ok(&["wc", a, "--json", "-j", j]); for (n, b) in &list { let w = b.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty()).count(); let l = format!("{{\"file\":\"{n}\",\"lines\":{},\"words\":{w},\"bytes\":{}}}\n", lines(b), b.len()); assert!(wc.contains(&l), "{what}: {l}") }
    // lines of text, with their numbers
    let host = format!("host{} took {}", d.roll(5), 1 + d.roll(8)); let end = format!("h{},{}$", d.roll(4), d.roll(500));
    for (p, extra) in [(&host[..], "-F"), (&end[..], "-E"), ("o en", "-F")] {
        let re = regex::bytes::Regex::new(p).unwrap(); let mut want: Vec<String> = vec![];
        for (n, b) in &list { for (i, l) in b.strip_suffix(b"\n").unwrap_or(b).split(|&c| c == b'\n').enumerate() { if re.is_match(l) { want.push(format!("{n}:{}:{}", i + 1, text(l))) } } }
        let o = t.run(&["grep", extra, p, a, "-j", j]); let mut got: Vec<String> = text(&o.stdout).lines().map(str::to_string).collect(); got.sort(); want.sort(); assert!(got == want, "{what}: grep {p}: {} and {} lines; {}", got.len(), want.len(), text(&o.stderr));
    }
    let tables: Vec<_> = list.iter().filter(|f| f.0.ends_with(".csv") && !f.1.is_empty()).collect();
    if !tables.is_empty() {
        let k = d.roll(500); let mut want = vec![]; for (n, b) in &tables { for (i, l) in text(b).lines().enumerate().skip(1) { let f: Vec<&str> = l.split(',').collect(); if f.len() == 3 && f[2].parse::<u64>().unwrap() > k && f[1] == "h1" { want.push(format!("{n},{},{}", i + 1, f[0])) } } }
        let o = t.run(&["query", a, "*.csv", "--where", &format!("ms > {k} and host = 'h1'"), "--select", "_file,_line,id", "-j", j]); assert_eq!(o.status.code(), Some(want.is_empty() as i32), "{what}"); let q = text(&o.stdout); let mut got: Vec<String> = q.lines().filter(|l| !l.starts_with("_file")).map(str::to_string).collect(); got.sort(); want.sort(); assert!(got == want, "{what}: query: {} and {} rows", got.len(), want.len());
    }
    let (n, b) = *d.of(&list[..]).to_owned(); let (x, y) = (1 + d.roll(50) as usize, 60 + d.roll(9000) as usize); let part: Vec<u8> = b.split_inclusive(|&c| c == b'\n').skip(x - 1).take(y + 1 - x).flatten().copied().collect();
    let o = t.run(&["cat", a, n, "--lines", &format!("{x}:{y}"), "-j", j]); assert!(o.stdout == part, "{what}: lines {x} to {y} of {n}");
}

fn random(seed: u64, steps: u64) {
    let t = Dir::new(&format!("random-{seed}")); let mut d = Dice(seed * 7919 + 17); let mut n = 0u64; let mut pool: Vec<Vec<u8>> = vec![]; let mut history = String::new(); let large = std::env::var("CHANGE_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut live: Vec<String> = vec![]; // archives; the model of X.glass is the folder X
    // some new files in the folder `in`: of every kind, some with stretches of older ones, some with the names of those that are there
    let fresh = |t: &Dir, d: &mut Dice, pool: &mut Vec<Vec<u8>>, n: &mut u64| {
        let _ = fs::remove_dir_all(t.at("in")); fs::create_dir(t.at("in")).unwrap();
        for _ in 0..1 + d.roll(9) {
            *n += 1; let size = match d.roll(12) { 0 => 60_000, 1..=3 => 5000, 4..=8 => 300, _ => 6 }; let size = 1 + d.roll(size * large);
            let (mut b, end) = match d.roll(9) { 0 => (csv(d, size), "csv"), 1 => (csv(d, size), "csv"), 2 => (noise(d, size * 10), "bin"), 3 => (vec![], "txt"), 4 => (b"no end".to_vec(), "txt"), 5 => ((0..size).flat_map(|i| format!("{{\"a\":{i},\"b\":{{\"host\":\"host{} took {}\"}}}}\n", i % 5, i % 9).into_bytes()).collect(), "jsonl"), _ => (log(d, size), "log") };
            if end == "bin" { b.resize(b.len().max(100), 0); let k = b.len(); b[k / 2..k / 2 + 40].fill(0) } // binary beyond doubt
            if end == "log" && !pool.is_empty() { for _ in 0..d.roll(4) { let p = d.of(pool); if p.is_empty() { continue } let x = d.roll(p.len() as u64) as usize; let y = (x + d.roll(200_000) as usize).min(p.len()); b.extend_from_slice(&p[x..y]) } } // also from the middle of a line to the middle of another
            if end != "csv" && end != "bin" && d.roll(3) == 0 && !b.is_empty() { b.truncate(b.len() - (d.roll(20) as usize).min(b.len())) } // no line end
            let copy = end == "log" && d.roll(6) == 0 && !pool.is_empty(); if copy { b = d.of(pool).clone() } else if end == "log" { pool.push(b.clone()); if pool.len() > 12 { pool.remove(0); } }
            let folder = *d.of(&["", "", "web/", "web/deep/", "da ta/", "x[1]/"]); let name = format!("{folder}{}{}.{end}", d.of(&["f", "g[1]", "h", "ü-", "-m"]), if d.roll(4) == 0 { d.roll(6) } else { *n }); let name = if folder.is_empty() { name.trim_start_matches('-').to_string() } else { name };
            t.put(&format!("in/{name}"), &b); let f = File::options().write(true).open(t.at("in").join(&name)).unwrap(); f.set_modified(SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000 + *n, 5)).unwrap(); sys::chmod(t.at("in").join(&name), *d.of(&[0o644, 0o600, 0o755])).unwrap();
        }
        if d.roll(4) == 0 { *n += 1; sys::symlink(format!("to-{n}"), t.at("in").join(format!("link{n}"))).unwrap() } if d.roll(5) == 0 { *n += 1; fs::create_dir(t.at("in").join(format!("empty{n}"))).unwrap() }
    };
    let backends = ["zstd:9", "zstd:1", "xz:1", "lz4", "store", "cmd:gzip -1", "zstd:17", "xz:6", "small"];
    // a run that may have too little memory: then nothing has changed, and it is done again with more
    let run = |t: &Dir, d: &mut Dice, a: &[&str], whole: &str, history: &mut String| -> Output {
        let j = *d.of(&["1", "2", "16"]); let b = [a, &["-j", j]].concat(); history.push_str(&format!("{}\n", b.join(" "))); if d.roll(3) > 0 { return t.run(&b) }
        let was = fs::read(t.at(whole)).ok(); let o = t.run(&[&b[..], &["--memory", d.of(&["120M", "260M"])]].concat()); if !text(&o.stderr).contains("error[memory]") { return o } assert!(fs::read(t.at(whole)).ok() == was, "changed without enough memory: {a:?}\n{history}"); t.run(&b)
    };
    for step in 0..steps {
        let full = step % 3 == 0; let what = if live.is_empty() { 0 } else { d.roll(12) };
        let a = if live.is_empty() { String::new() } else { d.of(&live).clone() }; let arch = format!("{a}.glass"); let good = |o: &Output, h: &str| assert_eq!(o.status.code(), Some(0), "seed {seed} step {step}: {}\n{h}", text(&o.stderr));
        let mut now = a.clone();
        match what {
            0 | 1 => { // pack
                if live.len() > 3 { let old = live.remove(0); fs::remove_file(t.at(&format!("{old}.glass"))).unwrap(); fs::remove_dir_all(t.at(&old)).unwrap() }
                fresh(&t, &mut d, &mut pool, &mut n); now = format!("a{step}"); let with = *d.of(&backends); let o = run(&t, &mut d, &["pack", "in", "-o", &format!("{now}.glass"), "--backend", with], &format!("{now}.glass"), &mut history); good(&o, &history); fs::rename(t.at("in"), t.at(&now)).unwrap(); live.push(now.clone());
            }
            2..=5 => { // add, with and without --force, now and then with another backend
                fresh(&t, &mut d, &mut pool, &mut n); let at = *d.of(&["", "", "more/of"]); let mut v = vec!["add", &arch, "in/.", "--force"]; if !at.is_empty() { v.extend(["--at", at]) } if d.roll(4) == 0 { v.extend(["--backend", *d.of(&backends)]) }
                let o = run(&t, &mut d, &v, &arch, &mut history); good(&o, &history); copy(&t.at("in"), &t.at(&a).join(at), true);
            }
            6..=8 => { // rm: names, folders, patterns
                let m = model(&t.at(&a)); let mut v: Vec<String> = vec![]; let all: Vec<&String> = m.keys().collect();
                if all.is_empty() || d.roll(4) == 0 { let g = *d.of(&["*.csv", "web", "x[1]", "da ta/**", "g*", "*.log", "/f*"]); let known = t.run(&["rm", &arch, g, "--dry-run"]); if !known.status.success() { assert!(text(&known.stderr).contains("no-match")); continue } v.push(g.into()) } else { for _ in 0..1 + d.roll(4) { v.push((*d.of(&all)).clone()) } }
                let would: Vec<String> = text(&t.run(&[&["rm", &arch, "--dry-run", "--"][..], &v.iter().map(|s| &s[..]).collect::<Vec<_>>()].concat()).stdout).lines().map(str::to_string).collect();
                let j = *d.of(&["1", "16"]); let b = [&["rm", &arch, "-j", j, "--"][..], &v.iter().map(|s| &s[..]).collect::<Vec<_>>()].concat(); history.push_str(&format!("{b:?}\n")); let o = t.run(&b); good(&o, &history);
                for x in &v { let pattern = !m.contains_key(x) && !t.at(&a).join(x).is_dir(); if !pattern { let p = t.at(&a).join(x); if p.is_dir() { let _ = fs::remove_dir_all(p); } else { let _ = fs::remove_file(p); } } else {
                    let set = globset::GlobBuilder::new(&match x.strip_prefix('/') { Some(y) => y.to_string(), None if x.contains('/') => x.clone(), None => format!("**/{x}") }).literal_separator(true).build().unwrap().compile_matcher();
                    let mut go = vec![PathBuf::new()]; while let Some(p) = go.pop() { let q = t.at(&a).join(&p); if !p.as_os_str().is_empty() && set.is_match(&p) { if fs::symlink_metadata(&q).unwrap().is_dir() { fs::remove_dir_all(q).unwrap() } else { fs::remove_file(q).unwrap() } } else if fs::symlink_metadata(&q).unwrap().is_dir() { for e in fs::read_dir(q).unwrap() { go.push(p.join(e.unwrap().file_name())) } } } } }
                let left = model(&t.at(&a)); for f in m.keys() { assert_eq!(would.contains(f), !left.contains_key(f), "--dry-run: {f}\n{history}") }
            }
            9 | 10 => { // compact, in place or to another file
                let before = fs::metadata(t.at(&arch)).unwrap().len(); let o = if d.roll(4) == 0 { let _ = fs::remove_file(t.at("c.glass")); let o = run(&t, &mut d, &["compact", &arch, "-o", "c.glass"], "c.glass", &mut history); good(&o, &history); fs::rename(t.at("c.glass"), t.at(&arch)).unwrap(); o } else { run(&t, &mut d, &["compact", &arch], &arch, &mut history) }; good(&o, &history);
                let after = fs::metadata(t.at(&arch)).unwrap().len(); assert!(after <= before + 8, "{before} {after}\n{history}"); assert!(t.ok(&["compact", &arch]).contains("nothing to gain"), "twice\n{history}"); let i = t.ok(&["info", &arch, "--json"]); let spare = i.split("\"spare\":").nth(1).unwrap().split(',').next().unwrap().parse::<u64>().unwrap(); /* without a compressor a block with less in it can take more room: then the old one stays */ let most = if i.contains("\"store\"") { 4 } else { 10 }; assert!(spare * most < after + 5000, "{i}\n{history}");
            }
            _ => { // merge
                let mut v = vec![a.clone()]; for _ in 0..1 + d.roll(2) { v.push(d.of(&live).clone()) } let policy = *d.of(&["error", "keep-first", "keep-last"]); let prefix: Vec<&str> = if d.roll(3) == 0 { v.iter().map(|_| *d.of(&["", "p1", "p2/q"])).collect() } else { vec![] };
                let files: Vec<String> = v.iter().map(|x| format!("{x}.glass")).collect(); let mut b: Vec<&str> = vec!["merge"]; b.extend(files.iter().map(|s| &s[..])); b.extend(["-o", "m.glass"]); for p in &prefix { b.extend(["--prefix", p]) }
                // what is in several with different content: an error, and nothing is written
                let place = |i: usize| prefix.get(i).copied().unwrap_or(""); let mut seen: BTreeMap<String, Vec<u8>> = BTreeMap::new(); let mut differ = false;
                for (i, x) in v.iter().enumerate() { for (p, c) in model(&t.at(x)) { let c = if c == b"\0link" { format!("\0{:?}", fs::read_link(t.at(x).join(&p)).unwrap()).into_bytes() } else { c }; let p = if place(i).is_empty() { p } else { format!("{}/{p}", place(i)) }; if let Some(o) = seen.insert(p, c.clone()) { differ |= o != c } } }
                let mut last = false; if policy != "error" { b.extend(["--on-conflict", policy]); last = policy == "keep-last" } let mut o = run(&t, &mut d, &b, "m.glass", &mut history);
                if policy == "error" && differ { assert!(text(&o.stderr).contains("error[conflict]"), "{}\n{history}", text(&o.stderr)); assert!(!t.at("m.glass").exists()); b.extend(["--on-conflict", "keep-last"]); last = true; o = run(&t, &mut d, &b, "m.glass", &mut history) }
                else if policy == "error" && text(&o.stderr).contains("could not be compared") { b.extend(["--on-conflict", "keep-first"]); o = run(&t, &mut d, &b, "m.glass", &mut history) }
                good(&o, &history); if live.len() > 3 { let old = live.remove(0); fs::remove_file(t.at(&format!("{old}.glass"))).unwrap(); if !v.contains(&old) { fs::remove_dir_all(t.at(&old)).unwrap() } }
                now = format!("m{step}"); for (i, x) in v.iter().enumerate() { copy(&t.at(x), &t.at(&now).join(place(i)), last) } for x in &v { if !live.contains(x) { let _ = fs::remove_dir_all(t.at(x)); } } fs::rename(t.at("m.glass"), t.at(&format!("{now}.glass"))).unwrap(); live.push(now.clone());
            }
        }
        check(&t, &mut d, &format!("{now}.glass"), &now, full, &format!("seed {seed} step {step}\n{history}"));
        let left: Vec<String> = t.names().into_iter().filter(|n| n.contains("partial")).collect(); assert!(left.is_empty(), "{left:?}");
    }
}
fn steps() -> u64 { std::env::var("CHANGE_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(40) }
fn seed(n: u64) -> u64 { std::env::var("CHANGE_SEED").ok().and_then(|s| s.parse::<u64>().ok()).map_or(n + 1, |s| s * 100 + n + 1) }
#[test] fn random_0() { random(seed(0), steps()) }
#[test] fn random_1() { random(seed(1), steps()) }
#[test] fn random_2() { random(seed(2), steps()) }
#[test] fn random_3() { random(seed(3), steps()) }
#[test] fn random_4() { random(seed(4), steps()) }
#[test] fn random_5() { random(seed(5), steps()) }

/// Names win over patterns (I-3), folders go whole, a name that fits nothing removes nothing, and what others refer to stays.
const STAR: &str = if cfg!(windows) { "z-star" } else { "z*" }; // no file of Windows can be called so, but one in an archive can
#[test] fn rm_takes_what_is_named() {
    let t = Dir::new("rm"); let mut d = Dice(5); let long = log(&mut d, 3000); for (n, b) in [("x[1].txt", &b"one\n"[..]), ("x1.txt", b"two\n"), ("web/a.log", &long), ("web/deep/b.log", b"b\n"), ("web2.log", &long), ("-dash", b"d\n"), (STAR, b"star\n"), ("zz", b"zz\n")] { t.put(&format!("d/{n}"), b) }
    fs::create_dir(t.at("d/x[2].d")).unwrap(); t.put("d/x[2].d/in", "in\n"); t.put("d/x2.d/in", "in2\n");
    t.ok(&["pack", "d"]); if STAR != "z*" { t.put("d.glass", forge::renamed(&t.get("d.glass"), &[(STAR, b"z*")])) } let first = t.get("d.glass"); let again = || fs::write(t.at("d.glass"), &first).unwrap(); let all = t.ls("d.glass"); let without = |v: &[&str]| all.iter().filter(|n| !v.contains(&&n[..])).cloned().collect::<Vec<_>>();
    let was = fs::metadata(t.at("d.glass")).unwrap().modified().unwrap(); assert_eq!(t.ok(&["rm", "d.glass", "x[1].txt", "--dry-run"]), "x[1].txt\n"); assert!(t.get("d.glass") == first && fs::metadata(t.at("d.glass")).unwrap().modified().unwrap() == was);
    for (a, gone) in [(&["x[1].txt"][..], &["x[1].txt"][..]), (&["x[2].d"], &["x[2].d/in"]), (&["x[12].txt"], &["x1.txt"]), (&["web"], &["web/a.log", "web/deep/b.log"]), (&["web/"], &["web/a.log", "web/deep/b.log"]), (&["./web/deep", "/zz"], &["web/deep/b.log", "zz"]), (&["*.log"], &["web/a.log", "web/deep/b.log", "web2.log"]), (&["/*.log"], &["web2.log"]), (&["web/**"], &["web/a.log", "web/deep/b.log"]), (&["z*"], &["z*"]), (&["--", "-dash"], &["-dash"]), (&["zz", "zz", "z?"], &["zz", "z*"])] {
        let o = t.ok(&[&["rm", "d.glass"], a].concat()); assert!(o.contains(&format!("removed {} file", gone.len())) && o.contains("glass compact d.glass"), "{o}"); assert_eq!(t.ls("d.glass"), without(gone), "{a:?}"); t.ok(&["verify", "d.glass"]); assert!(t.get("d.glass").starts_with(&first)); again();
    }
    t.ok(&["rm", "d.glass:web/a.log"]); assert_eq!(t.ls("d.glass"), without(&["web/a.log"])); assert!(t.run(&["cat", "d.glass", "web2.log"]).stdout == long); // the bytes were first stored with the one that is gone
    let i = t.ok(&["compact", "d.glass"]); assert!(i.contains(" -> ")); assert!(t.run(&["cat", "d.glass", "web2.log"]).stdout == long); again();
    for (a, code) in [(&["x1.txt", "nope"][..], "no-match"), (&["x1.txt", "*.nope"], "no-match"), (&["a.log"], "no-match"), (&["zz/"], "no-match"), (&["/"], "no-match"), (&[""], "no-match"), (&[], "usage")] { let e = t.err(&[&["rm", "d.glass"], a].concat(), code); if a == ["a.log"] { assert!(e.contains("did you mean web/a.log?"), "{e}") } assert!(t.get("d.glass") == first, "{a:?}") }
    t.put("one", "1\n"); t.ok(&["pack", "one"]); t.err(&["rm", "one.glass"], "usage"); let j = t.ok(&["rm", "one.glass", "one", "--json"]); assert!(j.contains("\"files\":1,\"folders\":0,\"links\":0,\"bytes\":2,"), "{j}"); assert!(t.ls("one.glass").is_empty()); // the last one can go too
    t.ok(&["compact", "one.glass"]); t.ok(&["verify", "one.glass"]); assert!(t.ok(&["info", "one.glass"]).contains("backend zstd:9")); t.ok(&["add", "one.glass", "one"]); assert_eq!(t.ls("one.glass"), ["one"]);
}
/// What was left of an interrupted add is cut off by `rm` as by `add`; `compact` and `merge` refuse it, for it may be a copy that was cut short.
#[test] fn unfinished_and_damaged() {
    let t = Dir::new("damaged"); let mut d = Dice(9); t.put("d/a.log", log(&mut d, 9000)); t.put("d/b.csv", csv(&mut d, 9000)); t.put("e/c.log", log(&mut d, 50)); t.ok(&["pack", "d"]); t.ok(&["pack", "e"]); let good = t.get("d.glass"); t.ok(&["rm", "d.glass", "b.csv"]); let removed = t.get("d.glass");
    for n in [good.len() + 1, removed.len() - 1, removed.len() - 57] { t.put("d.glass", &removed[..n]); for a in [&["compact", "d.glass"][..], &["compact", "d.glass", "-o", "o.glass"], &["merge", "e.glass", "d.glass", "-o", "o.glass"]] { t.err(a, "unfinished"); } assert!(t.get("d.glass") == removed[..n] && !t.at("o.glass").exists());
        t.err(&["rm", "d.glass", "a.log"], "unfinished"); assert!(t.get("d.glass") == removed[..n]); let o = t.run(&["rm", "d.glass", "a.log", "--drop-unfinished"]); assert!(o.status.success() && text(&o.stderr).contains("not complete")); assert_eq!(t.ls("d.glass"), ["b.csv"]); t.ok(&["verify", "d.glass"]) ; }
    // a byte of a block that is used: noticed, whichever way the block would go; of one that nobody uses: gone with it
    t.put("d.glass", &good); t.put("n.txt", "n\n"); t.ok(&["add", "d.glass", "n.txt"]); let whole = t.get("d.glass"); let mut hurt = 0;
    for at in (8..good.len()).step_by(good.len() / 40) { let mut b = whole.clone(); b[at] ^= 4; t.put("d.glass", &b); let bad = !t.run(&["verify", "d.glass"]).status.success(); hurt += bad as u32;
        for a in [&["compact", "d.glass"][..], &["merge", "e.glass", "d.glass", "-o", "o.glass"]] { let o = t.run(a); assert_eq!(o.status.success(), !bad, "{at} {a:?} {}", text(&o.stderr)); if bad { assert!(text(&o.stderr).contains("error[damaged]")); assert!(t.get("d.glass") == b && !t.at("o.glass").exists()) } } let _ = fs::remove_file(t.at("o.glass")); }
    assert!(hurt > 30, "{hurt}"); t.put("d.glass", &whole); t.ok(&["rm", "d.glass", "a.log", "b.csv"]); let mut b = t.get("d.glass"); for at in 8..200 { b[at] ^= 1 } t.put("d.glass", &b); t.ok(&["compact", "d.glass"]); assert_eq!(t.ls("d.glass"), ["n.txt"]); t.ok(&["verify", "d.glass"]);
    t.put("old.glass", [&b"\x89tfs\r\n\x02\n"[..], &good[8..good.len() - 9]].concat()); for a in [&["ls", "old.glass"][..], &["rm", "old.glass", "a"], &["compact", "old.glass"], &["merge", "old.glass", "e.glass", "-o", "o.glass"], &["add", "old.glass", "n.txt"]] { assert!(t.err(a, "format").contains("format 2")) } // another version of the format
}
/// `compact` keeps permissions, follows a link, refuses what is write-protected (I-7); keeps attributes; and does nothing if there is nothing to gain.
/// Only Unix: permissions and owner; what Windows keeps stands in `only_windows.rs`
#[cfg(unix)] #[test] fn compact_keeps_what_the_file_is() {
    let t = Dir::new("file"); let mut d = Dice(3); t.put("d/a.log", log(&mut d, 5000)); t.put("d/b.log", log(&mut d, 5000)); t.ok(&["pack", "d", "-o", "real/d.glass"].map(|x| { if x == "pack" { fs::create_dir_all(t.at("real")).unwrap() } x })); sys::symlink("real/d.glass", t.at("l.glass")).unwrap();
    let mode = |m| sys::chmod(t.at("real/d.glass"), m).unwrap(); let is = || fs::metadata(t.at("real/d.glass")).unwrap();
    let inode = sys::ino(t.at("real/d.glass")); let was = is().modified().unwrap(); assert!(t.ok(&["compact", "l.glass"]).contains("nothing to gain")); assert!(sys::ino(t.at("real/d.glass")) == inode && is().modified().unwrap() == was);
    let attr = Command::new("setfattr").args(["-n", "user.note", "-v", "mine"]).arg(t.at("real/d.glass")).status().is_ok_and(|s| s.success());
    for (m, gone) in [(0o600, "a.log"), (0o640, "b.log"), (0o664, "x")] { if gone == "x" { t.put("x", "x\n"); t.put("y", "y\n"); t.ok(&["add", "l.glass", "x", "y"]); } mode(m); t.ok(&["rm", "l.glass", gone]); let i = sys::ino(t.at("real/d.glass")); t.ok(&["compact", "l.glass"]); assert_eq!(is().mode() & 0o7777, m); assert_ne!(sys::ino(t.at("real/d.glass")), i); assert!(fs::symlink_metadata(t.at("l.glass")).unwrap().is_symlink()); t.ok(&["verify", "l.glass"]); assert!(is().uid() == fs::metadata(t.at("x")).map_or(is().uid(), |m| m.uid())) }
    if attr { assert!(text(&Command::new("getfattr").args(["-d"]).arg(t.at("real/d.glass")).output().unwrap().stdout).contains("user.note=\"mine\"")) }
    t.ok(&["add", "l.glass", "x"]); mode(0o444); if File::options().write(true).open(t.at("real/d.glass")).is_err() { t.err(&["compact", "l.glass"], "io"); t.err(&["rm", "l.glass", "x"], "io"); t.ok(&["compact", "l.glass", "-o", "c.glass"]); assert_eq!(fs::metadata(t.at("c.glass")).unwrap().mode() & 0o7777, 0o644 & 0o600 | 0o044) } mode(0o644);
    t.ok(&["rm", "l.glass", "x"]); fs::hard_link(t.at("real/d.glass"), t.at("hard.glass")).unwrap(); let old = t.get("hard.glass"); let o = t.run(&["compact", "l.glass"]); assert!(o.status.success() && text(&o.stderr).contains("other names")); assert!(t.get("hard.glass") == old);
    let e = t.err(&["compact", "hard.glass", "-o", "l.glass"], "exists"); assert!(e.contains("fix: choose another name with -o") && !e.contains("--force"), "{e}"); t.err(&["compact", "nope.glass"], "io"); t.err(&["compact", "x"], "not-glass"); assert_eq!(t.names().iter().filter(|n| n.contains("partial")).count(), 0);
}
/// The same bytes for any number of threads; small blocks are joined, large ones copied; and every backend can be packed again.
#[test] fn compact_joins_and_cuts() {
    let t = Dir::new("joins"); let mut d = Dice(11); fs::create_dir(t.at("all")).unwrap(); t.put("all/f0.log", log(&mut d, 40)); t.ok(&["pack", "all", "-o", "a.glass"]);
    for i in 1..60 { let f = format!("f{i}.{}", if i % 3 == 0 { "csv" } else { "log" }); let b = if i % 3 == 0 { csv(&mut d, 400) } else { log(&mut d, 400) }; t.put(&format!("all/{f}"), b); t.ok(&["add", "a.glass", &format!("all/{f}")]); }
    t.ok(&["pack", "all", "-o", "fresh.glass"]); let size = |f: &str| fs::metadata(t.at(f)).unwrap().len(); let old = t.get("a.glass"); let mut first: Option<Vec<u8>> = None;
    for j in ["1", "3", "16", "32"] { t.put("a.glass", &old); t.ok(&["compact", "a.glass", "-j", j]); let b = t.get("a.glass"); assert!(first.get_or_insert(b.clone()) == &b, "-j {j}"); }
    assert!(size("a.glass") < size("fresh.glass") * 21 / 20, "{} after many adds, {} packed at once", size("a.glass"), size("fresh.glass")); t.ok(&["verify", "a.glass", "all"]); assert!(t.ok(&["info", "a.glass", "--json"]).contains("\"blocks\":2,"));
    for b in ["xz:6", "lz4", "store", "cmd:gzip -1", "zstd:19", "small"] {
        t.put("a.log", log(&mut d, 150_000)); t.put("b.log", log(&mut d, 150_000)); t.put("c.csv", csv(&mut d, 9000)); t.ok(&["pack", "a.log", "b.log", "c.csv", "-o", "b.glass", "--force", "--backend", b]); t.ok(&["rm", "b.glass", "a.log"]); let full = size("b.glass"); t.ok(&["compact", "b.glass"]); assert!(size("b.glass") < full * 6 / 10, "{b}"); assert!(t.ok(&["info", "b.glass"]).contains(&format!("backend {b}")));
        assert!(t.run(&["cat", "b.glass", "b.log"]).stdout == t.get("b.log") && t.run(&["cat", "b.glass", "c.csv"]).stdout == t.get("c.csv"), "{b}");
    }
}
/// `o`, which ends with the last of these blocks, with an index behind them.
fn finished(o: Vec<u8>, w: glasspack::format::IndexWriter, format: u8, blocks: &[glasspack::format::Block], b: &glasspack::backend::Backend) -> Vec<u8> {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed}; use glasspack::os::At; static N: AtomicU32 = AtomicU32::new(0); let p = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("finished-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
    std::fs::write(&p, &o).unwrap(); let f = std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap(); f.write_all_at(&[format], 6).unwrap();
    let (at, foot) = w.close(&f, glasspack::format::Close { format, blocks, backends: &[glasspack::format::Named::of(b)], by: b, at: o.len() as u64, old: None }).unwrap(); f.write_all_at(&foot, at).unwrap(); drop(f); let v = std::fs::read(&p).unwrap(); std::fs::remove_file(&p).unwrap(); v
}
/// An archive that names the same block many times: `compact` and `merge` made of 100 KB a file of 20 MB (I-9). And one whose pieces do not fit its lines.
#[test] fn made_up_archives() {
    use glasspack::{backend::Backend, block::Worker, format::*, transform::{Class, Input}}; let t = Dir::new("made-up"); let mut d = Dice(21); let data = noise(&mut d, 100_000); let z = Backend::parse("zstd:1").unwrap(); let mut b = vec![]; Worker::new(&z).unwrap().pack(Input { data: &data, breaks: &[], starts: &[], class: Class::Binary, sample: false }, &mut b).unwrap();
    let meta = Meta { mode: 0o644, mtime: 1, nanos: 0 }; let k = |off| Block { off, len: b.len() as u32, raw: data.len() as u32, class: Class::Binary, backend: 0, hash: xxhash_rust::xxh3::xxh3_64(&b) };
    for (name, blocks, format) in [("same.glass", vec![k(8); 200]), ("shifted.glass", vec![k(8), Block { off: 9, len: 5, hash: 0, ..k(8) }])].into_iter().flat_map(|(n, b)| [(n, b.clone(), 3), (n, b, FORMAT)]) {
        let mut o = HEADER.to_vec(); o.extend_from_slice(&b); let mut w = IndexWriter::over(&blocks, None);
        for i in 0..blocks.len() as u32 { w.piece(Class::Binary, Piece { block: i, off: 0, len: blocks[i as usize].raw, lines: 0, row: 0, mid: false, open: true, repeat: false }); w.file(format!("f{i:03}").as_bytes(), Class::Binary, meta, data.len() as u64, crc32fast::hash(&data)) }
        let o = finished(o, w, format, &blocks, &z); t.put(name, &o);
        for a in [&["compact", name][..], &["compact", name, "-o", "o.glass"], &["merge", name, "-o", "o.glass"]] { assert!(t.err(a, "damaged").contains("one over another")); assert!(!t.at("o.glass").exists() && t.get(name) == o) }
    }
}
/// Copies blocks between backends, compares what has the same name, and never asks a command to run.
#[test] fn merge_of_backends_and_conflicts() {
    let t = Dir::new("merge"); let mut d = Dice(31); let big = log(&mut d, 60_000); t.put("a/same.log", &big); t.put("a/only-a.csv", csv(&mut d, 900)); t.put("b/same.log", &big); t.put("b/only-b.txt", "b\n"); t.put("b/other.log", &big); t.put("c/same.log", b"other\n"); t.put("c/deep/x", "x\n"); t.put("e/deep", "a file\n");
    for (n, b) in [("a", "zstd:9"), ("b", "xz:1"), ("c", "cmd:gzip -1"), ("e", "store")] { t.ok(&["pack", n, "--backend", b]); } let inputs: Vec<Vec<u8>> = ["a", "b", "c", "e"].iter().map(|n| t.get(&format!("{n}.glass"))).collect();
    t.config(""); let o = t.ok(&["merge", "a.glass", "b.glass", "-o", "ab.glass"]); assert!(o.contains("1 in more than one archive with the same content") && o.contains("1 with the content of another"), "{o}"); assert_eq!(t.ls("ab.glass"), ["only-a.csv", "only-b.txt", "other.log", "same.log"]);
    assert!(t.run(&["cat", "ab.glass", "other.log"]).stdout == big); let i = t.ok(&["info", "ab.glass"]); assert!(i.contains("backends xz:1 50%, zstd:9 50%"), "{i}"); t.ok(&["compact", "ab.glass"]); t.ok(&["verify", "ab.glass"]);
    let e = t.err(&["merge", "ab.glass", "c.glass", "-o", "o.glass"], "conflict"); assert!(e.contains("same.log") && e.contains("keep-first") && e.contains("--prefix"), "{e}"); assert!(!t.at("o.glass").exists());
    // the command of c.glass is not allowed now: its blocks go along, and only reading them needs it
    t.ok(&["merge", "ab.glass", "c.glass", "-o", "first.glass", "--on-conflict", "keep-first"]); assert!(t.run(&["cat", "first.glass", "same.log"]).stdout == big); assert!(t.err(&["cat", "first.glass", "deep/x"], "command-not-allowed").contains("gzip -1")); t.err(&["verify", "first.glass"], "command-not-allowed");
    t.ok(&["merge", "ab.glass", "c.glass", "-o", "last.glass", "--on-conflict", "keep-last"]); t.config("[commands]\n\"gzip -1\" = \"gzip -d\"\n"); assert_eq!(t.ok(&["cat", "last.glass", "same.log"]), "other\n"); t.ok(&["verify", "last.glass"]); t.ok(&["verify", "first.glass"]);
    // the same content behind a command, packed apart: it cannot be compared, and that is said
    t.put("c2/deep/x", "x\n"); t.put("c2/z", "more\n"); t.ok(&["pack", "c2", "--backend", "cmd:gzip -1"]); assert!(t.err(&["merge", "c.glass", "c2.glass", "-o", "o.glass"], "conflict").contains("could not be compared")); t.ok(&["merge", "c.glass", "c.glass", "-o", "cc.glass"]); assert_eq!(t.ls("cc.glass"), t.ls("c.glass")); // equal blocks are equal without it
    // a folder on one side and a file on the other (I-6), also through a prefix
    for p in ["error", "keep-first", "keep-last"] { t.err(&["merge", "c.glass", "e.glass", "-o", "o.glass", "--on-conflict", p], "conflict"); t.err(&["merge", "e.glass", "a.glass", "-o", "o.glass", "--on-conflict", p, "--prefix", "", "--prefix", "deep/er"], "conflict"); }
    t.ok(&["merge", "c.glass", "e.glass", "-o", "ce.glass", "--prefix", "one", "--prefix", "two/2/"]); assert_eq!(t.ls("ce.glass"), ["one/deep/x", "one/same.log", "two/2/deep"]); t.ok(&["unpack", "ce.glass"]); assert_eq!(fs::read(t.at("ce/two/2/deep")).unwrap(), b"a file\n");
    for a in [&["--prefix", "x"][..], &["--prefix", "x", "--prefix", "y", "--prefix", "z"]] { assert!(t.err(&[&["merge", "c.glass", "e.glass", "-o", "o.glass"], a].concat(), "usage").contains("once for each archive")) } for p in ["/x", "../x"] { t.err(&["merge", "c.glass", "-o", "o.glass", "--prefix", p], "name"); }
    // the rules of `pack -o`
    assert!(t.err(&["merge", "a.glass", "b.glass", "-o", "ab.glass"], "exists").contains("--force")); t.err(&["merge", "a.glass", "b.glass", "-o", "a.glass", "--force"], "exists"); sys::symlink("a.glass", t.at("la.glass")).unwrap(); fs::hard_link(t.at("a.glass"), t.at("ha.glass")).unwrap(); for o in ["la.glass", "ha.glass"] { t.err(&["merge", "a.glass", "b.glass", "-o", o, "--force"], "exists"); }
    t.put("text", "no archive\n"); t.err(&["merge", "a.glass", "b.glass", "-o", "text", "--force"], "exists"); t.err(&["merge", "a.glass", "text", "-o", "o.glass"], "not-glass"); t.err(&["merge", "a.glass", "b.glass"], "usage"); t.ok(&["merge", "a.glass", "b.glass", "-o", "ab.glass", "--force"]); let one = t.get("ab.glass");
    for j in ["1", "3", "16", "32"] { t.ok(&["merge", "a.glass", "b.glass", "-o", "j.glass", "--force", "-j", j]); assert!(t.get("j.glass") == one, "-j {j}") } for (n, b) in ["a", "b", "c", "e"].iter().zip(inputs) { assert!(t.get(&format!("{n}.glass")) == b, "{n}.glass was touched") }
    // nobody may read more than of each input; and a folder that was private stays so
    if cfg!(unix) { sys::chmod(t.at("a"), 0o700).unwrap(); t.ok(&["pack", "a", "--force"]); t.ok(&["merge", "e.glass", "a.glass", "-o", "p.glass"]); assert_eq!(fs::metadata(t.at("p.glass")).unwrap().mode() & 0o077, 0); t.ok(&["unpack", "p.glass"]); assert_eq!(fs::metadata(t.at("p")).unwrap().mode() & 0o777, 0o700) }
    // files of one size and one CRC-32 with different content are not the same
    let (x, y) = twins(); assert!(crc32fast::hash(&x) == crc32fast::hash(&y) && x != y && x.len() == y.len()); t.put("t1/f", &x); t.put("t2/f", &y); t.put("t2/g", &x); t.ok(&["pack", "t1"]); t.ok(&["pack", "t2"]); t.err(&["merge", "t1.glass", "t2.glass", "-o", "o.glass"], "conflict"); t.ok(&["rm", "t2.glass", "g"]); t.ok(&["merge", "t1.glass", "t2.glass", "-o", "t.glass", "--prefix", "1", "--prefix", "2"]); assert!(t.run(&["cat", "t.glass", "1/f"]).stdout == x && t.run(&["cat", "t.glass", "2/f"]).stdout == y);
}
/// Two texts of 400 bytes with the same CRC-32.
fn twins() -> (Vec<u8>, Vec<u8>) {
    let x: Vec<u8> = (0..400).map(|i| b"abcdefgh"[i % 8]).collect(); let mut y = x.clone(); y[0] = b'X'; let want = crc32fast::hash(&x);
    // the last four bytes that give the checksum we want: by trying, a byte at a time from tables would be shorter to run but not to read; CRC is linear, so 32 equations do
    let base = { y[396..].fill(0); crc32fast::hash(&y) }; let col: Vec<u32> = (0..32).map(|b| { let mut z = y.clone(); z[396 + b / 8] = 1 << (b % 8); crc32fast::hash(&z) ^ base }).collect();
    let mut rows: Vec<(u32, u32)> = col.iter().enumerate().map(|(i, &c)| (c, 1u32 << i)).collect(); let (mut need, mut bits) = (want ^ base, 0u32);
    for bit in 0..32 { let i = (0..rows.len()).find(|&i| rows[i].0 >> bit & 1 == 1).unwrap(); let r = rows.swap_remove(i); for q in &mut rows { if q.0 >> bit & 1 == 1 { q.0 ^= r.0; q.1 ^= r.1 } } if need >> bit & 1 == 1 { need ^= r.0; bits ^= r.1 } } y[396..].copy_from_slice(&bits.to_le_bytes()); (x, y)
}
/// `add` goes on with the backend of most of the archive, or with the one that is typed.
#[test] fn add_and_backends() {
    let t = Dir::new("add"); let mut d = Dice(41); t.put("a.log", log(&mut d, 20_000)); t.put("b.log", log(&mut d, 900)); t.put("c.log", log(&mut d, 90)); t.ok(&["pack", "a.log", "-o", "a.glass", "--backend", "xz:1"]); t.ok(&["add", "a.glass", "b.log", "--backend", "zstd:3"]); t.ok(&["add", "a.glass", "c.log"]);
    let i = t.ok(&["info", "a.glass", "--json"]); assert!(i.contains("\"backend\":\"xz:1\"") && i.contains("{\"backend\":\"xz:1\",\"blocks\":2,") && i.contains("{\"backend\":\"zstd:3\",\"blocks\":1,"), "{i}"); for f in ["a.log", "b.log", "c.log"] { assert!(t.run(&["cat", "a.glass", f]).stdout == t.get(f)) }
    // a repeat is found whatever backend holds it, and also if the file it came with is gone
    t.ok(&["add", "a.glass", "a.log", "--at", "copy", "--backend", "zstd:19"]); t.ok(&["rm", "a.glass", "a.log"]); let n = fs::metadata(t.at("a.glass")).unwrap().len(); t.ok(&["compact", "a.glass"]); t.ok(&["add", "a.glass", "a.log"]); assert!(fs::metadata(t.at("a.glass")).unwrap().len() < n + 2000); assert!(t.run(&["cat", "a.glass", "a.log"]).stdout == t.get("a.log"));
    t.err(&["add", "a.glass", "b.log", "--at", "x", "--backend", "zstd:99"], "backend"); t.ok(&["pack", "b.log", "-o", "c.glass", "--backend", "cmd:gzip -1"]); t.config(""); t.err(&["add", "c.glass", "c.log"], "command-not-allowed"); t.ok(&["add", "c.glass", "c.log", "--backend", "lz4"]); assert_eq!(t.ls("c.glass"), ["b.log", "c.log"]); t.ok(&["cat", "c.glass", "c.log"]); // what needs the command stays as it is
}
fn peak(t: &Dir, a: &[&str]) -> (f64, Output) { let o = t.cmd(a).env("GLASS_STATS", "1").output().unwrap(); let e = text(&o.stderr); let kb = e.lines().rev().find_map(|l| l.strip_prefix("peak ")).and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.); (kb / 1024., o) }
/// They keep to --memory (I-12), and an error names a limit that works.
#[test] fn memory() {
    let t = Dir::new("memory"); let mut d = Dice(51); for i in 0..6 { t.put(&format!("d/{i}.log"), log(&mut d, 250_000)); t.put(&format!("e/{i}.log"), t.get(&format!("d/{i}.log"))) } for i in 0..20_000 { t.put(&format!("d/many/a-rather-long-name-for-a-small-file-{i}"), i.to_string()) } t.put("e/9.csv", csv(&mut d, 200_000)); t.ok(&["pack", "d"]); t.ok(&["pack", "e", "--backend", "zstd:1"]); let old = t.get("d.glass");
    for (a, low) in [(&["rm", "d.glass", "1.log", "many/*7"][..], "70M"), (&["compact", "d.glass"], "150M"), (&["merge", "d.glass", "e.glass", "-o", "o.glass", "--force"], "200M")] { for m in [low, "400M"] {
        let before = t.get("d.glass"); let (mb, o) = peak(&t, &[a, &["--memory", m]].concat()); let mut limit = m.trim_end_matches('M').parse::<f64>().unwrap();
        if !o.status.success() { let e = text(&o.stderr); let n = e.split("--memory ").nth(1).unwrap_or_else(|| panic!("{a:?} {e}")).split('M').next().unwrap().to_string(); assert!(e.contains("error[memory]")); limit = n.parse().unwrap(); let (mb, o) = peak(&t, &[a, &["--memory", &format!("{n}M")]].concat()); assert!(o.status.success(), "{a:?} {n} {}", text(&o.stderr)); assert!(mb > 1. && mb < limit, "{a:?}: {mb} MB under {limit}") } else { assert!(mb > 1. && mb < limit, "{a:?}: {mb} MB under {limit}") }
        if a[0] == "compact" && m == low { t.put("d.glass", &before) } if a[0] == "rm" && m == low { t.put("d.glass", &old) }
    } } assert!(t.run(&["cat", "o.glass", "2.log"]).stdout == t.get("d/2.log")); t.ok(&["verify", "o.glass"]);
    for a in [&["rm", "d.glass", "2.log"][..], &["compact", "d.glass"], &["merge", "d.glass", "e.glass", "-o", "p.glass"]] { let was = t.get("d.glass"); t.err(&[a, &["--memory", "5M"]].concat(), "memory"); assert!(t.get("d.glass") == was && !t.at("p.glass").exists()) }
}
/// Without room on the disk (here: a limit on the size of files) everything stays as it was.
/// Only Unix: a limit on the size of files plays the full disk
#[cfg(unix)] #[test] fn full_disk() {
    let t = Dir::new("full"); let mut d = Dice(61); t.put("d/a.bin", noise(&mut d, 3_000_000)); t.put("d/b.bin", noise(&mut d, 3_000_000)); t.put("e/c.bin", noise(&mut d, 3_000_000)); t.ok(&["pack", "d"]); t.ok(&["pack", "e"]); t.ok(&["rm", "d.glass", "a.bin"]); let (was, names) = (t.get("d.glass"), t.names());
    for a in [&["compact", "d.glass"][..], &["compact", "d.glass", "-o", "o.glass"], &["merge", "d.glass", "e.glass", "-o", "o.glass"], &["rm", "d.glass", "b.bin"], &["add", "d.glass", "e"]] { for n in [1 << 20, 2_999_999, 3_000_050, was.len() as u64 + 9] {
        if a[0] != "rm" && a[0] != "add" && n as usize > 3_000_200 || a[0] == "merge" && n > 1 << 22 { continue }
        let mut c = t.cmd(a); sys::no_longer_than(&mut c, n); let o = c.output().unwrap(); assert_eq!(o.status.code(), Some(2), "{a:?} {n} {}", text(&o.stderr)); assert!(text(&o.stderr).contains("error[io]"), "{}", text(&o.stderr)); assert!(t.get("d.glass") == was, "{a:?} {n}"); assert_eq!(t.names(), names);
    } } t.ok(&["compact", "d.glass"]); assert!(t.run(&["cat", "d.glass", "b.bin"]).stdout == t.get("d/b.bin"));
}
/// Killed at any moment, the archive is the old one or the new one, and the same command finishes the work.
#[test] fn killed() {
    let t = Dir::new("killed"); let mut d = Dice(71); for i in 0..4 { t.put(&format!("d/{i}.log"), log(&mut d, 60_000)); t.put(&format!("e/{i}.csv"), csv(&mut d, 30_000)) } for i in 0..3000 { t.put(&format!("d/s/{i}"), format!("{i}\n")) } t.ok(&["pack", "d"]); t.ok(&["pack", "e"]); t.ok(&["rm", "d.glass", "s/*3", "1.log"]); let old = t.get("d.glass"); let list = t.ls("d.glass"); t.ok(&["merge", "e.glass", "-o", "m.glass"]); let small = t.get("m.glass");
    for a in [&["compact", "d.glass"][..], &["rm", "d.glass", "2.log", "s"], &["add", "d.glass", "e"], &["merge", "d.glass", "e.glass", "-o", "m.glass", "--force"]] {
        t.put("d.glass", &old); let s = Instant::now(); t.ok(a); let mut whole = s.elapsed().as_micros() as u64; let (new, list_new, target) = if a[0] == "merge" { (t.get("m.glass"), t.ls("m.glass"), "m.glass") } else { (t.get("d.glass"), t.ls("d.glass"), "d.glass") }; let (was, before) = if a[0] == "merge" { (&small, t.at("e.glass").exists().then(|| t.ls("e.glass")).unwrap()) } else { (&old, list.clone()) }; let (mut n, mut done, mut round) = (0, 0, 0);
        while round < 40 || round < 120 && (n <= 5 || done == 0) { round += 1; if round > 40 && done == 0 { whole += whole / 10 } // on until some were killed and one was done before: moments on one side only check nothing
            t.put("d.glass", &old); t.put("m.glass", &small); let mut c = t.cmd(a).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::thread::sleep(Duration::from_micros(d.roll(whole * 11 / 10))); c.kill().unwrap(); n += !c.wait().unwrap().success() as u32; if a[0] == "compact" && cfg!(target_os = "linux") { let s = Instant::now(); let left = || t.names().iter().any(|n| n.contains(".partial-")); while left() && s.elapsed() < Duration::from_secs(2) * speed::slack() { std::thread::sleep(Duration::from_millis(1)) } assert!(!left(), "{:?}", t.names()) } // the last step of compact is a process of its own; other systems have no nameless files, and a killed run may leave one with a name
            let b = t.get(target); let ls = t.ls(target); if a[0] == "compact" || a[0] == "merge" { assert!(&b == was || b == new, "{a:?}: neither the old one nor the new one") } else { assert!(b.starts_with(&old)) } if ls == list_new && &b != was { done += 1 } else { assert_eq!(ls, before, "{a:?}") }
            for f in ["0.log", "3.log"] { if target == "d.glass" { assert!(t.run(&["cat", "d.glass", f]).stdout == t.get(&format!("d/{f}"))) } } if a[0] == "add" && ls != list_new { if b.len() > old.len() { t.err(a, "unfinished"); assert!(t.get(target) == b) } t.ok(&[a, &["--drop-unfinished"]].concat()); assert_eq!(t.ls("d.glass"), list_new); t.ok(&["verify", "d.glass"]); }
            for x in t.names() { if x.contains(".partial-") { fs::remove_file(t.at(&x)).unwrap() } } // a name for the moment before the last step, where the archive is replaced
        } assert!(n > 0 && done > 0 && (n > 5 || !speed::strict()), "{a:?}: killed {n}, done {done}");
    }
}
/// `add`, `rm` and `compact` on one archive at the same time (I-2): what a command said that it did is done, and readers are not disturbed.
#[test] fn side_by_side() {
    let t = Dir::new("side"); let mut d = Dice(81); for i in 0..30 { t.put(&format!("d/old{i}.log"), log(&mut d, 1500)) } for i in 0..60 { t.put(&format!("n/new{i}.log"), log(&mut d, 700)) } t.put("d/keep.csv", csv(&mut d, 60_000)); t.ok(&["pack", "d"]); let t = &t; let end = std::sync::atomic::AtomicBool::new(false); let end = &end;
    // again and again while somebody else is at it
    let must = |a: &[&str]| loop { let o = t.run(a); if o.status.success() { return } let e = text(&o.stderr); assert!(e.contains("error[busy]"), "{a:?} {e}"); std::thread::sleep(Duration::from_millis(1)) };
    std::thread::scope(|s| {
        let mut work = vec![]; for k in 0..3 { let must = &must; work.push(s.spawn(move || for i in (k..60).step_by(3) { must(&["add", "d.glass", &format!("n/new{i}.log")]) })) } work.push(s.spawn(|| for i in 0..30 { must(&["rm", "d.glass", &format!("old{i}.log")]) }));
        s.spawn(|| while !end.load(std::sync::atomic::Ordering::Relaxed) { must(&["compact", "d.glass"]) }); s.spawn(|| while !end.load(std::sync::atomic::Ordering::Relaxed) { assert!(t.run(&["cat", "d.glass", "keep.csv"]).stdout == t.get("d/keep.csv")); t.ok(&["grep", "-c", "took", "d.glass", "--memory", "300M"]); });
        for w in work { w.join().unwrap() } end.store(true, std::sync::atomic::Ordering::Relaxed)
    });
    let mut want: Vec<String> = (0..60).map(|i| format!("new{i}.log")).chain(["keep.csv".to_string()]).collect(); want.sort(); assert_eq!(t.ls("d.glass"), want); for i in 0..60 { assert!(t.run(&["cat", "d.glass", &format!("new{i}.log")]).stdout == t.get(&format!("n/new{i}.log"))) } t.ok(&["compact", "d.glass"]); t.ok(&["verify", "d.glass"]);
}
/// Who opened the archive before `compact` put another in its place reads the old one to its end. And while a merge reads an archive, nobody changes it.
#[test] fn readers_and_locks() {
    let t = Dir::new("readers"); let mut d = Dice(91); for i in 0..4 { t.put(&format!("d/{i}.log"), log(&mut d, 200_000)) } t.put("x", "x\n"); t.ok(&["pack", "d"]); t.ok(&["rm", "d.glass", "0.log"]);
    let all: Vec<u8> = (1..4).flat_map(|i| t.get(&format!("d/{i}.log"))).collect(); let mut readers: Vec<_> = (0..2).map(|_| t.cmd(&["cat", "d.glass", "*.log"]).stdout(Stdio::piped()).spawn().unwrap()).collect(); let mut first = vec![vec![0u8; 1000]; 2]; for (r, b) in readers.iter_mut().zip(&mut first) { r.stdout.as_mut().unwrap().read_exact(b).unwrap() }
    t.ok(&["compact", "d.glass"]); t.ok(&["rm", "d.glass", "2.log"]); t.ok(&["compact", "d.glass"]); for (mut r, mut b) in readers.into_iter().zip(first) { r.stdout.take().unwrap().read_to_end(&mut b).unwrap(); assert!(r.wait().unwrap().success() && b == all) }
    let f = File::open(t.at("d.glass")).unwrap(); let was = t.get("d.glass");
    sys::lock(&f); for a in [&["add", "d.glass", "x"][..], &["rm", "d.glass", "1.log"], &["compact", "d.glass"], &["merge", "d.glass", "-o", "o.glass"], &["pack", "d", "--force"]] { assert!(t.err(a, "busy").contains("wait until it is done")); assert!(t.get("d.glass") == was) } t.ok(&["ls", "d.glass"]);
    sys::lock_shared(&f); for a in [&["add", "d.glass", "x"][..], &["rm", "d.glass", "1.log"], &["compact", "d.glass"]] { t.err(a, "busy"); } t.ok(&["merge", "d.glass", "-o", "o.glass"]); t.ok(&["compact", "d.glass", "-o", "p.glass"]); assert_eq!(t.ls("p.glass"), t.ls("d.glass")); // others may read it too
    drop(f); // the archive is replaced while a command waits for the lock: it must take the one that has the name then
    for (a, gone, there) in [(&["add", "d.glass", "x"][..], "", "x"), (&["rm", "d.glass", "1.log"], "1.log", "3.log")] { let f = File::open(t.at("d.glass")).unwrap(); t.put("next.glass", &was); sys::lock(&f); let c = t.cmd(a).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap(); std::thread::sleep(Duration::from_millis(60)); fs::rename(t.at("next.glass"), t.at("d.glass")).unwrap(); sys::unlock(&f); let o = c.wait_with_output().unwrap(); assert!(o.status.success(), "{}", text(&o.stderr)); let l = t.ls("d.glass"); assert!(l.contains(&there.to_string()) && !l.contains(&gone.to_string()), "{l:?}"); t.ok(&["verify", "d.glass"]); }
}
/// `--json`, and advice that can be pasted.
#[test] fn words() {
    let t = Dir::new("words"); t.put("d/a b.log", "a\n"); t.put("d/c.log", "c\n"); t.ok(&["pack", "d", "-o", "my d.glass"]); assert!(t.ok(&["rm", "my d.glass", "c.log"]).contains(&sys::typed("until: glass compact 'my d.glass'"))); assert_eq!(t.ok(&["rm", "my d.glass", "*", "--dry-run", "--json"]), "{\"file\":\"a b.log\"}\n");
    let j = t.ok(&["compact", "my d.glass", "--json"]); assert!(j.starts_with("{\"archive\":\"my d.glass\",\"before\":") && j.ends_with("\"changed\":true}\n"), "{j}"); assert!(t.ok(&["compact", "my d.glass", "--json"]).ends_with("\"changed\":false}\n")); assert!(t.ok(&["merge", "my d.glass", "-o", "m.glass", "--json"]).starts_with("{\"archive\":\"m.glass\",\"inputs\":1,\"files\":1,\"bytes\":2,\"packed\":"));
    for (a, says) in [(&["rm", "-r", "m.glass", "x"][..], "always takes everything"), (&["join", "a", "b"], "glass merge"), (&["gc", "a"], "glass compact"), (&["delete", "a"], "glass rm"), (&["compact", "m.glass", "--force"], "without -o")] { let e = t.err(a, "usage"); assert!(e.contains(says), "{a:?} {e}") } t.ok(&["remove", "m.glass", "a b.log"]); for c in ["rm", "compact", "merge"] { assert!(t.ok(&["help", c]).contains("glass ")) }
}
/// The content of a file, stored as it is, can hold what looks like the end of an archive, made for the place where `add` will put it. If that add was interrupted, everything before was gone.
/// Where the index of an archive begins, and the middle of the blocks that stand between it and its copy.
fn at_index(b: &[u8]) -> usize { u64::from_le_bytes(b[b.len() - 56..b.len() - 48].try_into().unwrap()) as usize }
#[allow(dead_code)] fn in_block(b: &[u8]) -> usize { (u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize + at_index(b)) / 2 }
#[test] fn an_end_inside_a_file() {
    let t = Dir::new("inside"); let mut d = Dice(101); t.put("d/precious.txt", "precious\n"); fs::create_dir(t.at("empty")).unwrap(); t.ok(&["pack", "d"]); t.ok(&["pack", "empty"]); let old = t.get("d.glass"); let e = t.get("empty.glass");
    let at = at_index(&e); let list = &e[at..e.len() - 56]; let total = &e[e.len() - 40..e.len() - 32]; // the list of files of an archive without any
    let fake = |at: u64| { let mut b = list.to_vec(); for x in [at, list.len() as u64] { b.extend(x.to_le_bytes()) } b.extend(total); let copy = if at == 8 { 0 } else { at - 8 }; b.extend(copy.to_le_bytes()); b.extend([0, 0, 0, 0, 4, 0, 0, 0]); let h = xxhash_rust::xxh3::xxh3_64(&b); b.extend(h.to_le_bytes()); b.extend(b"tfs-end\n"); b };
    let own = |b: Vec<u8>| (b.len(), b[..list.len() + 24].to_vec()); assert!(own(fake(at as u64)) == own(e[at..].to_vec()), "the test makes an end as glasspack does"); let mark = |b: &[u8]| (0..b.len() - 7).filter(|&i| &b[i..i + 8] == b"tfs-end\n").map(|i| i + 8).collect::<Vec<_>>();
    // one for each length that the start of the block may have, or that may be put before it
    let mut evil = noise(&mut d, 4000); for k in 0..40 { evil.extend(fake(old.len() as u64 + k + evil.len() as u64)) } evil.extend(noise(&mut d, 3000)); t.put("evil.bin", &evil); let mut most = 0;
    for with in ["zstd:9", "store", "lz4", "xz:1"] { for j in ["1", "16"] {
        t.put("d.glass", &old); t.ok(&["add", "d.glass", "evil.bin", "--backend", with, "-j", j]); let new = t.get("d.glass"); t.ok(&["verify", "d.glass"]); assert!(t.run(&["cat", "d.glass", "evil.bin"]).stdout == evil); let ends = mark(&new); most = most.max(ends.len());
        for n in ends.into_iter().filter(|&n| n > old.len() && n < new.len()) { t.put("cut.glass", &new[..n + 1]); assert_eq!(t.ls("cut.glass"), ["precious.txt"], "{with}: cut at {n}"); t.put("x", "x\n"); t.ok(&["add", "cut.glass", "x", "--drop-unfinished"]); assert_eq!(t.ls("cut.glass"), ["precious.txt", "x"]) }
        t.ok(&["compact", "d.glass"]); assert!(t.run(&["cat", "d.glass", "evil.bin"]).stdout == evil);
    } } assert!(most > 40, "none of them was stored as it is");
}
/// Also found by a tester who did not know how it was made.
#[test] fn found_by_the_tester() {
    let t = Dir::new("tester"); let mut d = Dice(111);
    // a pattern with a slash at the end means folders
    t.put("w/web/f", "1\n"); t.put("w/web.txt", "2\n"); t.put("w/in/web/g", "3\n"); t.ok(&["pack", "w"]); t.err(&["rm", "w.glass", "*.txt/"], "no-match"); t.err(&["rm", "w.glass", "web.txt/"], "no-match"); t.ok(&["rm", "w.glass", "we*/"]); assert_eq!(t.ls("w.glass"), ["web.txt"]);
    // the folder of --prefix has the name of a file, and nothing in it
    t.put("a", "x\n"); fs::create_dir(t.at("e")).unwrap(); t.ok(&["pack", "a", "-o", "fa.glass"]); t.ok(&["pack", "e"]); for p in ["a/b", "a", "a/b/c"] { t.err(&["merge", "fa.glass", "e.glass", "-o", "bad.glass", "--prefix", "", "--prefix", p], "conflict"); t.err(&["merge", "e.glass", "fa.glass", "-o", "bad.glass", "--prefix", p, "--prefix", ""], "conflict"); } assert!(!t.at("bad.glass").exists());
    // files are counted, not how often they are met
    t.ok(&["pack", "a", "-o", "x.glass"]); t.ok(&["pack", "a", "-o", "cx.glass", "--backend", "cmd:gzip -1"]); t.put("a", "y\n"); t.ok(&["pack", "a", "-o", "y.glass"]);
    assert!(t.ok(&["merge", "x.glass", "x.glass", "x.glass", "-o", "1.glass"]).contains("1 file, 2B, 1 in more than one archive with the same content"));
    for (p, c) in [("keep-last", "x\n"), ("keep-first", "x\n")] { let j = t.ok(&["merge", "x.glass", "y.glass", "x.glass", "-o", "2.glass", "--force", "--on-conflict", p, "--json"]); assert!(j.contains("\"files\":1,") && j.contains("\"same\":0,\"chosen\":1,"), "{j}"); assert_eq!(t.ok(&["cat", "2.glass"]), c) }
    let e = t.err(&["merge", "x.glass", "cx.glass", "cx.glass", "-o", "3.glass"], "conflict"); assert!(e.contains("1 name is in more than one of the archives, perhaps with different content: a (they could not be compared"), "{e}");
    let e = t.err(&["merge", "x.glass", "cx.glass", "y.glass", "-o", "3.glass"], "conflict"); assert!(e.contains("1 name is in more than one of the archives with different content: a; nothing"), "{e}");
    // the advice on memory is right the first time
    for i in 0..4 { t.put(&format!("m/{i}.log"), log(&mut d, 60_000)) } let b = ["zstd:9", "xz:6", "zstd:19"]; for (i, b) in b.iter().enumerate() { t.ok(&["pack", "m", "-o", &format!("m{i}.glass"), "--backend", b]); }
    let merge = |m: &str| t.run(&["merge", "m0.glass", "m1.glass", "m2.glass", "-o", "m.glass", "--force", "--memory", m]); let o = merge("200M"); assert_eq!(o.status.code(), Some(2)); let e = text(&o.stderr); let m = e.split("--memory ").nth(1).unwrap().split(' ').next().unwrap(); let o = merge(m); assert!(o.status.success(), "{e} then {}", text(&o.stderr));
    // a link that has only another time
    let when = |s: i64| sys::time(t.at("l/k"), s, 0); fs::create_dir(t.at("l")).unwrap(); sys::symlink("nowhere", t.at("l/k")).unwrap(); when(978_307_200); /* 2001 */ t.ok(&["pack", "l"]);
    when(1_293_840_000); /* 2011 */ t.err(&["add", "l.glass", "l/."], "exists"); t.ok(&["add", "l.glass", "l/.", "--force"]); t.ok(&["unpack", "l.glass", "-o", "out"]); let time = |p: &str| fs::symlink_metadata(t.at(p)).unwrap().mtime(); assert_eq!(time("out/k"), time("l/k"));
}
/// What a `compact` killed in its last moment left is deleted by the next one only if a mark proves that it is ours; everything else of such a name stays.
#[test] fn left_overs() {
    let t = Dir::new("left"); let mut d = Dice(101); for i in 0..3 { t.put(&format!("d/{i}.log"), log(&mut d, 20_000)) } t.ok(&["pack", "d"]); let old = t.get("d.glass");
    let mark = |f: &str, name: &str, add: u64| { let f = File::options().read(true).write(true).open(t.at(f)).unwrap(); let m = f.metadata().unwrap(); let v = format!("inode {}, {} bytes, time {}.{:09}, named {name}", sys::ino_of(&f), m.len() + add, m.mtime(), m.mtime_nsec()); sys::mark(&f, v.as_bytes()) };
    for x in ["d.glass.partial-7", "d.glass.partial-8", "d.glass.partial-9", "d.glass.partial-10-1", "d.glass.partial-11", "d.glass.partial-mine", "d.glass.partial", "e.glass.partial-7"] { t.put(x, &old) } fs::create_dir(t.at("d.glass.partial-12")).unwrap(); sys::symlink("d.glass.partial-9", t.at("d.glass.partial-13")).unwrap();
    if !mark("d.glass.partial-7", "d.glass.partial-7", 0) { return eprintln!("no attributes here: not tested") }
    mark("d.glass.partial-8", "d.glass.partial-7", 0); mark("d.glass.partial-9", "d.glass.partial-9", 1); mark("d.glass.partial-10-1", "d.glass.partial-10-1", 0); mark("e.glass.partial-7", "e.glass.partial-7", 0); mark("d.glass", "d.glass", 0); let names = t.names();
    let o = t.run(&["compact", "d.glass", "-o", "o.glass"]); assert!(o.status.success() && text(&o.stderr).matches("one without -o deletes it").count() == 2, "{}", text(&o.stderr)); fs::remove_file(t.at("o.glass")).unwrap(); assert_eq!(t.names(), names);
    for step in 0..2 { // with nothing to gain, and with something
        if step == 1 { mark("d.glass.partial-11", "d.glass.partial-11", 0); t.ok(&["rm", "d.glass", "1.log"]); } let o = t.run(&["compact", "d.glass"]); let e = text(&o.stderr); assert!(o.status.success()); let gone: &[&str] = if step == 0 { &["d.glass.partial-7", "d.glass.partial-10-1"] } else { &["d.glass.partial-7", "d.glass.partial-10-1", "d.glass.partial-11"] };
        assert_eq!((e.matches("was deleted").count(), e.matches("and stays").count()), ([2, 1][step], [3, 2][step]), "{e}"); assert_eq!(t.names(), names.iter().filter(|n| !gone.contains(&&n[..])).cloned().collect::<Vec<_>>());
    }
    // and the archive itself does not keep a mark
    let f = File::open(t.at("d.glass")).unwrap(); assert!(!sys::marked(&f)); assert_eq!(t.ls("d.glass"), ["0.log", "2.log"]); t.ok(&["verify", "d.glass"]);
}
