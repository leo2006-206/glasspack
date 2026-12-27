//! Five things that a user missed: damaged archives give back what is good, a crash of `query`, files that are not text are packed, progress, and statistics.
use std::{collections::{BTreeMap, BTreeSet}, fs, os::unix::fs::PermissionsExt, path::{Path, PathBuf}, process::{Command, Output, Stdio}};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("must-{name}")); clean(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn put(&self, p: &str, b: impl AsRef<[u8]>) { let p = self.at(p); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
    fn cmd(&self, a: &[&str]) -> Command { let mut c = Command::new(std::env::var_os("GLASS_BIN").unwrap_or(env!("CARGO_BIN_EXE_glass").into())); c.args(a).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).stdin(Stdio::null()); c }
    fn run(&self, a: &[&str]) -> Output { self.cmd(a).output().unwrap() }
    fn ends(&self, a: &[&str], code: i32) -> (String, String) { let o = self.run(a); let r = (text(&o.stdout), text(&o.stderr)); assert_eq!(o.status.code(), Some(code), "{a:?} {:.500} {:.2000}", r.0, r.1); r }
    fn ok(&self, a: &[&str]) -> String { self.ends(a, 0).0 }
    fn err(&self, a: &[&str], code: &str) -> String { let (o, e) = self.ends(a, 2); assert!(e.contains(&format!("error[{code}]")) && o.is_empty(), "{a:?} {o} {e}"); e }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
fn clean(p: &Path) { let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(p).output(); let _ = fs::remove_dir_all(p); }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }
/// Small numbers that look random.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 % n }
    fn noise(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.roll(256) as u8).collect() }
}
/// Every file below a folder, with its content.
fn tree(d: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut v = BTreeMap::new(); let mut todo = vec![d.to_path_buf()];
    while let Some(p) = todo.pop() { for e in fs::read_dir(p).unwrap() { let p = e.unwrap().path(); if p.is_symlink() { continue } if p.is_dir() { todo.push(p) } else { v.insert(p.strip_prefix(d).unwrap().to_str().unwrap().into(), fs::read(&p).unwrap()); } } } v
}

// --- Damaged archives ---

/// Many small files, one of several blocks, empty ones, folders, a link: `d` and `d.glass`.
fn project(t: &Dir) {
    let mut d = Dice(40);
    for i in 0..60 { let s: String = (0..2500).map(|k| format!("{k} {:x} took {} ms\n", d.roll(1 << 60), d.roll(900))).collect(); t.put(&format!("d/s{}/f{i:02}.log", i % 7), s) }
    let big: String = (0..300_000).map(|k| format!("{k},{},{:x}\n", d.roll(1 << 40), d.roll(1 << 50))).collect(); t.put("d/big.csv", big);
    t.put("d/empty", ""); t.put("d/sub/empty.csv", ""); fs::create_dir(t.at("d/nothing")).unwrap(); std::os::unix::fs::symlink("big.csv", t.at("d/link")).unwrap(); t.ok(&["pack", "d"]);
}
/// Copies the archive with some bytes changed at this part of its length.
fn hurt(t: &Dir, to: &str, places: &[f64]) { let mut b = fs::read(t.at("d.glass")).unwrap(); for p in places { let k = (b.len() as f64 * p) as usize; for x in &mut b[k..k + 8] { *x ^= 0x55 } } t.put(to, b) }
fn lost(t: &Dir, a: &str) -> BTreeSet<String> { let o = t.ends(&["verify", a], 2).0; o.lines().map(|l| l.strip_prefix("damaged: ").unwrap().split("  ").next().unwrap().to_string()).collect() }

#[test] fn unpack_gives_back_what_is_good() {
    let t = Dir::new("good"); project(&t); let want = tree(&t.at("d"));
    for (n, places) in [&[0.1][..], &[0.5], &[0.8], &[0.2, 0.9]].iter().enumerate() {
        hurt(&t, "bad.glass", places); let lost = lost(&t, "bad.glass"); assert!(!lost.is_empty() && lost.len() < want.len(), "{places:?} {lost:?}"); let good: BTreeMap<_, _> = want.iter().filter(|x| !lost.contains(x.0)).map(|x| (x.0.clone(), x.1.clone())).collect();
        t.put("in/mine.txt", "mine"); let mut said = BTreeSet::new();
        for (k, j) in ["1", "3", "16"].iter().enumerate() {
            let to = format!("o{n}{k}"); let (o, e) = t.ends(&["unpack", "bad.glass", "-o", &to, "-j", j], 1); assert!(tree(&t.at(&to)) == good, "{places:?} -j {j}");
            assert!(e.contains("error[damaged]") && e.contains(&format!("{} of {} files", lost.len(), want.len())), "{e}"); for f in lost.iter().take(1) { assert!(lost.len() > 3 || e.contains(f), "{e}") } assert!(e.len() < 700, "{e}");
            assert!(o.contains(&format!("{} files", good.len())), "{o}"); assert!(t.at(&to).join("nothing").is_dir() && t.at(&to).join("link").is_symlink()); said.insert(e.replace(&to, "O"));
            assert_eq!(fs::metadata(t.at(&to).join("empty")).unwrap().modified().unwrap(), fs::metadata(t.at("d/empty")).unwrap().modified().unwrap());
        } assert_eq!(said.len(), 1, "{said:?}"); // the same words by any number of threads
        // into a folder that has something in it; and as JSON every name
        let (o, e) = t.ends(&["--json", "unpack", "bad.glass", "-o", "in"], 1); let mut both = good.clone(); both.insert("mine.txt".into(), b"mine".to_vec()); assert!(tree(&t.at("in")) == both); assert!(e.starts_with("{\"error\":\"damaged\""), "{e}");
        let names: BTreeSet<String> = o.lines().filter_map(|l| Some(l.strip_prefix("{\"file\":\"")?.split_once("\",\"ok\":false,")?.0)).map(|s| s.to_string()).collect(); assert_eq!(names, lost); assert!(o.contains(&format!("\"files\":{}", good.len())), "{o}");
        clean(&t.at("in")); assert!(fs::read_dir(&t.0).unwrap().all(|e| !e.unwrap().file_name().to_str().unwrap().contains("partial")));
        // only good files are asked for: nothing is wrong. Only lost ones: nothing is written
        if let Some(f) = good.keys().find(|f| f.ends_with(".log")) { t.ok(&["unpack", "bad.glass", f, "-o", "one"]); assert!(tree(&t.at("one")).len() == 1); clean(&t.at("one")) }
        let f = lost.iter().next().unwrap(); t.err(&["unpack", "bad.glass", f, "-o", "one"], "damaged"); assert!(!t.at("one").exists());
    }
}
/// All other commands still stop at damage, above all the one that deletes.
#[test] fn damage_stops_the_others() {
    let t = Dir::new("strict"); project(&t); hurt(&t, "bad.glass", &[0.5]); let before = tree(&t.at("d")); let bad = fs::read(t.at("bad.glass")).unwrap();
    let (o, e) = t.ends(&["add", "bad.glass", "d/.", "--delete-originals"], 2); assert!(e.contains("error[damaged]") && !o.contains("deleted"), "{o} {e}"); assert!(tree(&t.at("d")) == before);
    t.put("bad.glass", bad); for a in [&["cat", "bad.glass", "*"][..], &["wc", "bad.glass"], &["verify", "bad.glass", "d"]] { let e = t.ends(a, 2).1; assert!(e.contains("error[damaged]"), "{a:?} {e}") }
}
/// `verify` says which lines are lost, and `--partial` writes all others: every line whole and in order, zeros in what is not text, and nothing that is there is touched.
#[test] fn the_good_parts() {
    let t = Dir::new("parts"); let mut d = Dice(45); fs::create_dir(t.at("d")).unwrap();
    // lines of many lengths, some longer than a block; a table; bytes; and a small file that is good
    let mut log = String::new(); for k in 0..60_000 { let n = if k % 20_011 == 7 { 3_000_000 } else { d.roll(180) }; log.push_str(&format!("{k} ")); let mut x = d.roll(1 << 60); for i in 0..n { log.push((b'a' + (x % 26) as u8) as char); x = if i % 12 == 0 { d.roll(1 << 60) } else { x / 26 } } log.push('\n') }
    let csv: String = std::iter::once("id,name\n".to_string()).chain((0..250_000).map(|k| format!("{k},{:x}\n", d.roll(1 << 60)))).collect(); let bin = d.noise(9_000_000);
    t.put("d/app.log", &log); t.put("d/t.csv", &csv); t.put("d/b.bin", &bin); t.put("d/small.txt", "small\n"); t.ok(&["pack", "d"]); let whole = fs::read(t.at("d.glass")).unwrap(); let (mut cut, mut first) = (0, 0);
    let range = |v: &str| -> Vec<(u64, u64)> { v.trim_matches(['[', ']']).split("],[").filter(|x| !x.is_empty()).map(|x| { let (a, b) = x.split_once(',').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) }).collect() };
    for round in 0..12 {
        let mut b = whole.clone(); for _ in 0..1 + round % 4 { let k = 60 + d.roll(b.len() as u64 * 9 / 10) as usize; b[k] ^= 1 << d.roll(8) } t.put("bad.glass", b); let o = format!("o{round}");
        let (out, e) = t.ends(&["unpack", "bad.glass", "-o", &o, "--partial", "--json"], 1); assert!(e.contains("\"error\":\"damaged\""), "{e}"); let said = t.ends(&["verify", "bad.glass", "--json"], 2).0; let mut lost = 0;
        for l in out.lines().filter(|l| l.starts_with("{\"file\"")) {
            let get = |k: &str, end: &str| l.split_once(&format!("\"{k}\":")).map(|x| x.1.split(end).next().unwrap().to_string()); let name = get("file", ",").unwrap(); let name = name.trim_matches('"'); lost += 1; assert!(!t.at(&o).join(name).exists());
            let bare = l.split(",\"partial\"").next().unwrap().trim_end_matches('}'); assert!(said.lines().any(|x| x.trim_end_matches('}') == bare), "{l} {said}"); let good = range(&get("good", "]]").unwrap()); let gone = range(&get("lost", "]]").unwrap()); let all: u64 = good.iter().chain(&gone).map(|x| x.1 - x.0 + 1).sum();
            let was = fs::read(t.at("d").join(name)).unwrap(); let to = t.at(&o).join(format!("{name}.partial")); if good.is_empty() { assert!(!to.exists() && !l.contains("partial")); continue } let got = fs::read(&to).unwrap(); cut += 1;
            if name == "b.bin" { assert_eq!(all, was.len() as u64); let mut want = was.clone(); for (a, b) in &gone { want[*a as usize..=*b as usize].fill(0) } assert!(got == want) }
            else { let lines: Vec<&[u8]> = was.split_inclusive(|c| *c == b'\n').collect(); assert_eq!(all, lines.len() as u64); let want: Vec<u8> = good.iter().flat_map(|x| lines[x.0 as usize - 1..x.1 as usize].concat()).collect(); assert!(got == want, "{l}");
                let (a, b) = good[0]; assert!(t.ok(&["slice", "bad.glass", name, "-L", &format!("{a}:{b}")]).into_bytes() == lines[a as usize - 1..b as usize].concat());
                if name == "t.csv" && gone[0].0 == 1 { first += 1; assert!(t.ends(&["verify", "bad.glass"], 2).0.contains("where the names of the columns stand")) } }
        }
        assert_eq!(said.lines().count(), lost); assert_eq!(t.at(&o).join("small.txt").exists(), !said.contains("small.txt"));
    }
    assert!(cut >= 12 && first > 0, "{cut} {first}");
    // one file: a name that is taken gives the next one, and without --partial nothing is written
    t.put("n/one.log", &log); let one = |a: &[&str]| { let o = t.cmd(a).current_dir(t.at("n")).output().unwrap(); (o.status.code(), text(&o.stderr)) }; assert_eq!(one(&["pack", "one.log"]).0, Some(0)); fs::remove_file(t.at("n/one.log")).unwrap();
    let p = t.at("n/one.log.glass"); let mut b = fs::read(&p).unwrap(); let k = b.len() / 2; b[k] ^= 4; fs::write(&p, b).unwrap(); let (c, e) = one(&["unpack", "one.log.glass"]); assert!(c == Some(2) && e.contains("--partial writes the good parts"), "{e}"); assert_eq!(fs::read_dir(t.at("n")).unwrap().count(), 1);
    fs::write(t.at("n/one.log.partial"), "mine").unwrap(); let (c, e) = one(&["unpack", "one.log.glass", "--partial"]); assert!(c == Some(1) && e.contains("one.log.partial-2"), "{e}"); assert_eq!(fs::read(t.at("n/one.log.partial")).unwrap(), b"mine"); assert!(fs::metadata(t.at("n/one.log.partial-2")).unwrap().len() > 1000);
}
/// A name that is taken, or a disk that cannot be written: nothing is left behind, also when files are damaged.
#[test] fn a_folder_that_cannot_be_written_undoes_all() {
    let t = Dir::new("undo"); project(&t); hurt(&t, "bad.glass", &[0.5]); t.put("in/s1", "in the way"); let was = tree(&t.at("in")); t.err(&["unpack", "bad.glass", "-o", "in"], "exists"); assert!(tree(&t.at("in")) == was);
    fs::create_dir(t.at("ro")).unwrap(); fs::set_permissions(t.at("ro"), fs::Permissions::from_mode(0o555)).unwrap(); if fs::write(t.at("ro/x"), "").is_err() { t.err(&["unpack", "bad.glass", "-o", "ro/x"], "io"); }
    // a full disk is no damage: nothing stays
    let sh = |c: &str| { let mut x = t.cmd(&[]); let bin = x.get_program().to_owned(); x = Command::new("unshare"); x.args(["-rm", "sh", "-c", c]).current_dir(&t.0).env("XDG_CONFIG_HOME", t.at("home")).env("T", bin); x.output().unwrap() };
    fs::create_dir(t.at("m")).unwrap(); if !sh("mount -t tmpfs none m").status.success() { eprintln!("no user namespaces here: a full disk was not tested"); return }
    for (size, code) in [("3m", 2), ("100m", 1)] { let o = sh(&format!("mount -t tmpfs -o size={size} none m && \"$T\" unpack bad.glass -o m/o; e=$?; ls -A m; exit $e")); let (o, e, c) = (text(&o.stdout), text(&o.stderr), o.status.code()); assert_eq!(c, Some(code), "{o} {e}"); if code == 2 { assert!(e.contains("No space") && o.is_empty(), "{o} {e}") } else { assert!(o.ends_with("\no\n") && e.contains("damaged"), "{o} {e}") } }
}
/// A file whose own checksum is wrong, though its blocks are right.
#[test] fn a_wrong_checksum_of_a_file() {
    use glasspack::{plan::{Held, Limits}, read::Archive}; let t = Dir::new("sum"); project(&t); let l = Limits { threads: 4, memory: 1 << 30, free: false, held: Held::Bytes(0) };
    let mut a = Archive::open(&t.at("d.glass"), 1 << 30).unwrap(); let mut want = tree(&t.at("d")); for f in ["big.csv", "empty", "s1/f01.log"] { let i = a.index.entries.iter().position(|e| a.index.path(e) == f.as_bytes()).unwrap(); a.index.entries[i].crc ^= 1; want.remove(f); }
    let r = a.unpack(&t.at("o"), &|_| true, false, false, &l).unwrap(); assert_eq!((r.files, r.lost.len()), (want.len(), 3)); assert!(tree(&t.at("o")) == want);
    assert_eq!(a.each(&l, &|_| true, &|| Box::new(|_, _, _| Ok(())), &|_| Ok(())).unwrap_err().code, "damaged");
}

// --- The crash ---

/// The only table is an empty file.
#[test] fn query_of_empty_files() {
    let t = Dir::new("empty"); t.put("d/none.csv", ""); t.ok(&["pack", "d"]); t.put("e/none.csv", ""); t.put("e/a.csv", "x,y\n1,2\n"); t.put("e/zero.jsonl", ""); t.ok(&["pack", "e"]);
    for f in ["csv", "table", "jsonl"] { for more in [&[][..], &["--sort", "_line"], &["--count-by", "_file"], &["--select", "_text"], &["--where", "_line > 0"], &["-m", "3"]] {
        for (a, name, code) in [("d.glass", "*", 1), ("d.glass", "none.csv", 1), ("e.glass", "*.csv", 0), ("e.glass", "none.csv", 1)] {
            let o = t.run(&[&["query", a, name, "--format", f], more].concat()); let e = text(&o.stderr); assert!(!e.contains("panicked") && !e.contains("error[bug]"), "{f} {more:?} {a} {name}: {e}"); assert_eq!(o.status.code(), Some(code), "{f} {more:?} {a} {name}: {e}");
        } } }
    assert_eq!(t.ends(&["query", "d.glass", "--format", "csv"], 1).0, ""); assert_eq!(t.ok(&["query", "e.glass", "*.csv", "--format", "csv"]), "x,y\n1,2\n");
}

// --- Files that are not text ---

/// A made-up program: machine code repeats, with numbers in it.
fn program(d: &mut Dice, n: usize) -> Vec<u8> { let mut v = b"\x7fELF\x02\x01\x01\0".to_vec(); let ops: Vec<Vec<u8>> = (0..200).map(|_| { let n = 3 + d.roll(9) as usize; d.noise(n) }).collect(); while v.len() < n { let o = d.roll(200) as usize; v.extend_from_slice(&ops[o]); v.push(d.roll(256) as u8) } v }
#[test] fn files_that_are_not_text_are_packed() {
    let t = Dir::new("binary"); let mut d = Dice(7); let big = program(&mut d, 9_500_000); let small: Vec<Vec<u8>> = (0..40).map(|i| program(&mut d, 900 * i)).collect(); let noise = d.noise(5_000_000);
    for (i, s) in small.iter().enumerate() { t.put(&format!("d/s{i}.so"), s) } t.put("d/big.so", &big); t.put("d/noise.gz", [&b"\x1f\x8b"[..], &noise].concat()); t.put("d/half.pdf", [&b"%PDF-1.5\n"[..], &noise[..4_500_000], &big].concat()); t.put("d/none", b"\0"); t.put("d/a.log", "text\n".repeat(900));
    let want = tree(&t.at("d")); let rest = noise.len() as u64; // `half` repeats the others
    for (level, threads) in [("zstd:9", "1"), ("zstd:9", "8"), ("zstd:3", "8"), ("lz4", "8"), ("xz:1", "8"), ("small", "8"), ("store", "8")] {
        let a = format!("{}{threads}.glass", level.replace(':', "")); t.ok(&["pack", "d", "-o", &a, "--backend", level, "-j", threads]); let n = fs::metadata(t.at(&a)).unwrap().len();
        if level == "store" { assert!(n > rest + 9_000_000) } else { assert!(n > rest && n < rest + 6_000_000, "{level}: {n}") } t.ok(&["verify", &a, "d"]); t.ok(&["unpack", &a, "-o", "o"]); assert!(tree(&t.at("o")) == want, "{level}"); clean(&t.at("o"));
        assert!(t.run(&["cat", &a, "s7.so"]).stdout == small[7]);
    }
    assert!(fs::read(t.at("zstd91.glass")).unwrap() == fs::read(t.at("zstd98.glass")).unwrap());
    // the blocks are smaller than those of text, and `compact` leaves them so
    { let a = glasspack::read::Archive::open(&t.at("zstd98.glass"), 1 << 30).unwrap(); assert!(a.index.blocks.iter().all(|b| b.raw <= 2 << 20) && a.index.blocks.len() > 7); } assert!(t.ok(&["compact", "zstd98.glass"]).contains("nothing to gain"));
    // `rm` and `compact` pack what is left of a block again
    t.ok(&["rm", "zstd98.glass", "s1*", "half.pdf"]); t.ok(&["compact", "zstd98.glass"]); t.ok(&["unpack", "zstd98.glass", "-o", "o"]); let left: BTreeMap<_, _> = want.into_iter().filter(|x| !x.0.starts_with("s1") && x.0 != "half.pdf").collect(); assert!(tree(&t.at("o")) == left);
}

// --- Progress ---

/// A backend that sleeps, so that a run takes some seconds: 40 files of 1 MB that are not alike.
fn slowly(t: &Dir) -> [&'static str; 4] {
    t.put("slow.sh", "sleep 0.07; exec gzip -1"); t.put("back.sh", "sleep 0.15; exec gzip -d"); t.put("home/glasspack/config.toml", "[commands]\n\"sh slow.sh\" = \"sh back.sh\"\n"); let mut d = Dice(3);
    for i in 0..40 { t.put(&format!("d/f{i:02}.txt"), (0..30_000).map(|_| format!("{:x} {:x}\n", d.roll(1 << 62), d.roll(1 << 50))).collect::<String>()) } ["--backend", "cmd:sh slow.sh", "-j", "1"]
}
/// Is it `packed 40%, 2.1 of 5.2 MB, about 8 s left`? Gives the percent.
fn percent(l: &str, what: &str) -> u64 { let r = l.strip_prefix(what).unwrap_or_else(|| panic!("{l:?}")); let (p, r) = r.trim_start().split_once("%, ").unwrap(); assert!(r.contains(" of ") && r.contains(" MB") && (r.contains(" left") || r.contains("finishing") || p == "0"), "{l:?}"); p.parse().unwrap() }
#[test] fn progress_in_lines() {
    let t = Dir::new("lines"); let how = slowly(&t); let went = |a: &[&str], what: &str| { let s = std::time::Instant::now(); let (o, e) = t.ends(a, 0); let secs = s.elapsed().as_secs_f64(); assert!(secs > 3.2, "{a:?}: too quick for this test, {secs}"); let v: Vec<u64> = e.lines().map(|l| percent(l, what)).collect(); assert!(!v.is_empty() && v.len() as f64 <= secs / 5. + 1. && v.is_sorted() && v[0] < 100, "{a:?} {secs} {e}"); o };
    std::thread::scope(|s| {
        s.spawn(|| { let o = went(&[&["pack", "d"], &how[..]].concat(), "packed"); assert!(o.starts_with("d.glass: 40 files"), "{o}"); went(&["unpack", "d.glass", "-o", "o", "-j", "1", "--progress", "lines"], "unpacked"); assert!(tree(&t.at("o")) == tree(&t.at("d"))) });
        // off; and with --json only if it is asked for, as records
        s.spawn(|| assert_eq!(t.ends(&[&["pack", "d", "-o", "off.glass", "--progress", "off"], &how[..]].concat(), 0).1, ""));
        s.spawn(|| assert_eq!(t.ends(&[&["--json", "pack", "d", "-o", "json.glass"], &how[..]].concat(), 0).1, ""));
        s.spawn(|| { let e = t.ends(&[&["--json", "pack", "d", "-o", "j2.glass", "--progress", "lines"], &how[..]].concat(), 0).1; assert!(!e.is_empty()); for l in e.lines() { let r = l.strip_prefix("{\"progress\":\"").unwrap(); percent(&r[..r.find('"').unwrap()], "packed"); assert!(r.contains("\"done\":") && r.ends_with('}')) } });
        // an add; and nobody reads the lines any more: the work is still done
        s.spawn(|| { t.put("e/x", "x\n"); t.ok(&["pack", "e"]); went(&[&["add", "e.glass", "d"], &how[..]].concat(), "packed"); });
        s.spawn(|| { let mut c = t.cmd(&[&["pack", "d", "-o", "gone.glass"], &how[..]].concat()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap(); drop(c.stderr.take()); assert_eq!(c.wait().unwrap().code(), Some(0)); assert!(fs::read(t.at("gone.glass")).unwrap() == fs::read(t.at("off.glass")).unwrap_or_default() || !t.at("off.glass").exists()) });
        // Ctrl-C in the middle leaves nothing
        s.spawn(|| { let mut c = t.cmd(&[&["pack", "d", "-o", "int.glass"], &how[..]].concat()).stderr(Stdio::null()).stdout(Stdio::null()).spawn().unwrap(); std::thread::sleep(std::time::Duration::from_millis(3600)); unsafe { libc::kill(c.id() as i32, libc::SIGINT) }; assert!(!c.wait().unwrap().success()); assert!(!t.at("int.glass").exists()) });
    });
    assert!(t.ends(&["--json", "pack", "d", "-o", "x.glass", "--progress", "bar"], 2).1.contains("ask for different things")); t.ends(&["pack", "d", "-o", "x.glass", "--progress", "loud"], 2); assert!(!t.at("x.glass").exists());
    let s = std::time::Instant::now(); let (_, e) = t.ends(&["pack", "d", "-o", "quick.glass"], 0); assert!(e.is_empty() || s.elapsed().as_secs_f64() > 2.5, "{e}"); // under three seconds: nothing
}
#[test] fn progress_as_a_bar() {
    use std::{io::Read, os::fd::FromRawFd}; let t = Dir::new("bar"); let how = slowly(&t); t.put("d/link-to", ""); std::os::unix::fs::symlink("/dev/null", t.at("d/null")).unwrap(); let _ = std::os::unix::net::UnixListener::bind(t.at("d/sock")).unwrap(); // gives a note
    let (mut a, mut b) = (0, 0); let size = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 }; assert_eq!(unsafe { libc::openpty(&mut a, &mut b, std::ptr::null_mut(), std::ptr::null(), &size) }, 0);
    let (mut master, slave) = unsafe { (fs::File::from_raw_fd(a), Stdio::from_raw_fd(b)) }; let mut c = t.cmd(&[&["pack", "d"], &how[..]].concat()).env("TERM", "xterm").stderr(slave).stdout(Stdio::null()).spawn().unwrap();
    let mut s = vec![]; let _ = master.read_to_end(&mut s); assert_eq!(c.wait().unwrap().code(), Some(1)); let s = text(&s); // ends with an error when the other side is closed
    let (bars, rest) = s.rsplit_once("\r\x1b[K").unwrap(); let v: Vec<&str> = bars.split('\r').filter(|x| !x.is_empty()).collect(); assert!(v.len() > 3, "{s:?}"); for x in &v { let x = x.strip_suffix("\x1b[K").unwrap(); assert!(x.starts_with('[') && x.len() < 80 && x.contains("] packed "), "{x:?}") }
    assert!(rest.starts_with("skipped sock") && !rest.contains('['), "{rest:?}"); // the notes come after it is gone
}

// --- Statistics ---

#[test] fn statistics() {
    let t = Dir::new("stats"); t.put("d/a.csv", "host,ms,size\nb,10,1.5\na,20,\nb,40,x\na,n/a,3\nb,30,2\n"); t.put("d/b.csv", "host,ms\na,50\n"); t.put("d/x.jsonl", "{\"ms\":1,\"o\":{\"n\":2}}\n{\"ms\":\"4\",\"o\":{\"n\":\"z\"}}\n{\"ms\":null}\n"); t.put("d/l.log", "took 5 ms on om1\ntook 7 ms on om2\ntook 9 ms on om1\nother\n"); t.put("d/none.csv", "ms\n"); t.ok(&["pack", "d"]);
    let q = |a: &[&str], code: i32| t.ends(&[&["query", "d.glass"], a].concat(), code); let out = |a: &[&str]| q(a, 0).0;
    assert_eq!(out(&["*a.csv", "b.csv", "--avg", "ms", "--std", "ms", "--percentile", "ms P50 P99 P99.9"]), "avg_ms,std_ms,P50_ms,P99_ms,P99.9_ms\n30,15.811388300841896,30,49.6,49.96000000000001\n"); // as pandas and NumPy
    assert_eq!(out(&["a.csv", "--percentile", "ms p0 P100 P0 P25.50", "--where", "host = 'b'"]), "P0_ms,P100_ms,P25.5_ms\n10,40,20.2\n"); assert_eq!(out(&["a.csv", "--std", "ms", "--where", "ms = 10"]), "std_ms\n\"\"\n"); // of one value there is none
    let e = q(&["a.csv", "--avg", "ms,size"], 0); assert_eq!(e.0, "avg_ms,avg_size\n25,2.1666666666666665\n"); assert!(e.1.contains("1 row was left out, for it has no number in 'ms': text there, such as 'n/a'") && e.1.contains("2 rows were left out, for they have no number in 'size': no value in 1, and text in 1, such as 'x'"), "{}", e.1);
    // groups, in the order of the count or of what --sort names
    assert_eq!(out(&["a.csv", "b.csv", "--count-by", "host", "--avg", "ms", "--percentile", "ms P50"]), "host,count,avg_ms,P50_ms\na,3,35,35\nb,3,26.666666666666668,30\n"); assert_eq!(out(&["a.csv", "b.csv", "--count-by", "host", "--avg", "ms", "--sort", "avg_ms"]), "host,count,avg_ms\nb,3,26.666666666666668\na,3,35\n");
    assert_eq!(out(&["a.csv", "--count-by", "host", "--avg", "size", "--sort", "avg_size desc", "-m", "1", "--json"]), "{\"host\":\"a\",\"count\":2,\"avg_size\":3}\n"); assert_eq!(out(&["a.csv", "--count-by", "host,ms", "--avg", "size", "--sort", "avg_size", "-m", "3", "--skip", "1"]), "host,ms,count,avg_size\nb,30,1,2\na,n/a,1,3\na,20,1,\n");
    assert_eq!(out(&["a.csv", "--avg", "ms", "--format", "table"]), "avg_ms\n------\n    25\n"); assert_eq!(out(&["a.csv", "--avg", "ms", "--json"]), "{\"avg_ms\":25}\n"); assert_eq!(out(&["a.csv", "--avg", "ms", "--format", "csv", "--count-by", "host"]), "host,count,avg_ms\nb,3,26.666666666666668\na,2,20\n");
    // JSON, text, empty
    assert_eq!(out(&["x.jsonl", "--avg", "ms,o.n"]), "avg_ms,avg_o.n\n2.5,2\n"); assert_eq!(out(&["*.log", "--parse", "took {ms} ms on {host}", "--avg", "ms", "--count-by", "host"]), "host,count,avg_ms\nom1,2,7\nom2,1,7\n"); assert_eq!(out(&["*.log", "--parse", "took {ms} ms on {host}", "--percentile", "ms P50"]), "P50_ms\n7\n");
    for (f, w) in [("none.csv", "ms > 0"), ("a.csv", "ms > 99")] { assert_eq!(q(&[f, "--avg", "ms", "--where", w, "--json"], 1).0, "{\"avg_ms\":null}\n"); assert_eq!(q(&[f, "--avg", "ms", "--where", w], 1).0, "avg_ms\n\"\"\n"); assert_eq!(q(&[f, "--avg", "ms", "--where", w, "--count-by", "ms"], 1).0, "ms,count,avg_ms\n") }
    // what does not fit says how it does
    for (a, code, say) in [(&["--percentile", "ms P101"][..], "percentile", "'ms P50 P99 P99.9'"), (&["--percentile", "ms P50.123"], "percentile", "'ms P50 P99 P99.9'"), (&["--percentile", "ms"], "percentile", "no percentile is named"), (&["--avg", "mss"], "no-column", "columns: host, ms, size"), (&["--avg", "_line"], "column", "no column of numbers"), (&["--avg", "ms", "--sort", "ms"], "usage", "--sort has no effect"), (&["--avg", "ms", "-m", "3"], "usage", "-m has no effect"),
        (&["--avg", "ms", "--count-by", "host", "--sort", "size"], "column", "count, avg_ms"), (&["--avg", "ms", "--select", "ms"], "usage", ""), (&["--avg", "ms", "--count"], "usage", ""), (&["--sum", "ms"], "usage", "--avg"), (&["--max", "ms"], "usage", "P100")] { let e = t.err(&[&["query", "d.glass", "a.csv"], a].concat(), code); assert!(e.contains(say), "{a:?} {e}") }
    t.put("e/a.csv", "avg_ms,ms\n1,2\n"); t.ok(&["pack", "e"]); assert!(t.err(&["query", "e.glass", "--avg", "ms", "--count-by", "avg_ms"], "column").contains("two columns"));
}
/// Many rows, many groups: the same with any number of threads, and within `--memory`.
#[test] fn many_numbers() {
    let t = Dir::new("many"); let mut d = Dice(11); let n = 1_200_000; let s: String = std::iter::once("k,ms\n".to_string()).chain((0..n).map(|_| format!("{},{}\n", d.roll(200_000), d.roll(1_000_000)))).collect(); t.put("d/t.csv", s); t.ok(&["pack", "d"]);
    for a in [&["--percentile", "ms P1 P50 P99.99", "--std", "ms"][..], &["--count-by", "k", "--percentile", "ms P50", "--sort", "P50_ms desc", "-m", "500"]] { let run = |more: &[&str]| t.ok(&[&["query", "d.glass"], a, more].concat()); let one = run(&["-j", "1"]); assert!(run(&["-j", "16"]) == one && run(&["--memory", "600M"]) == one) }
    let e = t.err(&["query", "d.glass", "--percentile", "ms P50", "--memory", "100M", "-j", "1"], "memory"); assert!(e.contains("--memory"), "{e}"); // 9.6 MB of numbers, and for a moment that and half as much again: more than a quarter of it
}
