//! Adding, replacing the originals, other backends, the config file. Through the program.
use std::{ffi::OsStr, fs, io::Write, os::{fd::AsRawFd, unix::{ffi::OsStrExt, fs::{symlink, PermissionsExt}}}, path::{Path, PathBuf}, process::{Command, Output}};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("home/glasspack")).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
    fn run(&self, args: &[&OsStr]) -> Output { Command::new(env!("CARGO_BIN_EXE_glass")).args(args).current_dir(&self.0).env("XDG_CONFIG_HOME", self.at("home")).output().unwrap() }
    fn config(&self, s: &str) { fs::write(self.at("home/glasspack/config.toml"), s).unwrap() }
}
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
macro_rules! glass { ($d:expr, $($a:expr),*) => { $d.run(&[$(AsRef::<OsStr>::as_ref(&$a)),*]) } }
fn ok(o: Output) -> String { assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).into_owned() }
fn err(o: Output, code: &str) -> String { let e = String::from_utf8_lossy(&o.stderr).into_owned(); assert_eq!(o.status.code(), Some(2), "{e}"); assert!(e.contains(&format!("error[{code}]")), "{e}"); e }
fn put(p: &Path, b: impl AsRef<[u8]>) { fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }
fn listing(p: &Path) -> String {
    let o = Command::new("bash").args(["-c", "find . -mindepth 1 \\( -type d -printf '%P d %m %T@\\n' -o -printf '%P %y %m %s %T@ %l\\n' \\) | sort"]).current_dir(p).output().unwrap(); String::from_utf8_lossy(&o.stdout).into_owned()
}
fn same(a: &Path, b: &Path) { assert_eq!(listing(a), listing(b)); let o = Command::new("diff").args(["-r", "--no-dereference"]).arg(a).arg(b).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)) }
fn log(from: u64, to: u64) -> String { (from..to).map(|i| format!("2026-12-22T10:{:02}:{:02} [{}] request {i} took {} ms\n", i / 60 % 60, i % 60, ["INFO", "WARN"][(i * 7 % 11 == 0) as usize], i * 7919 % 977)).collect() }
fn csv(seed: u64, n: u64) -> String { let mut s = "id,ms,host\n".to_string(); s.extend((0..n).map(|i| format!("{i},{},h{}\n", (i ^ seed).wrapping_mul(0x9E3779B97F4A7C15) >> 50, i % 5))); s }
fn noise(n: usize) -> Vec<u8> { let mut x = 88172645463325252u64; (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 24) as u8 }).collect() }

/// A folder that grows in rounds. After every add the archive must equal the folder, in every way of reading.
fn grows(name: &str, backend: &str) {
    let t = Dir::new(name); t.config("[commands]\n\"gzip -5\" = \"gzip -d\"\n"); let s = t.at("src");
    put(&s.join("app.log"), log(0, 90_000)); put(&s.join("a/one.csv"), csv(1, 60_000)); put(&s.join("a/no-end"), "x 1\nx 2"); put(&s.join("bin"), noise(300_000)); symlink("app.log", s.join("now")).unwrap(); put(&s.join("empty"), "");
    ok(glass!(t, "pack", "src", "--backend", backend)); let first = fs::read(t.at("src.glass")).unwrap();
    for round in 1..5u64 {
        put(&s.join("app.log"), log(0, 90_000 + round * 20_000)); // grew
        put(&s.join(format!("a/new{round}.csv")), csv(round + 1, 20_000)); put(&s.join(format!("b{round}/copy.csv")), csv(1, 60_000)); put(&s.join(format!("b{round}/no-end")), format!("y {round}\ny"));
        if round == 2 { fs::remove_file(s.join("now")).unwrap(); symlink("empty", s.join("now")).unwrap(); put(&s.join("a/one.csv"), csv(9, 1000)); put(&s.join("bin"), noise(200_000)) }
        err(glass!(t, "add", "src.glass", "src/."), "exists");
        let before = fs::metadata(t.at("src.glass")).unwrap().len(); fs::copy(t.at("src.glass"), t.at("j1.glass")).unwrap();
        ok(glass!(t, "add", "src.glass", "src/.", "--force")); ok(glass!(t, "add", "j1.glass", "src/.", "--force", "-j", "1"));
        assert!(fs::read(t.at("src.glass")).unwrap() == fs::read(t.at("j1.glass")).unwrap(), "the number of threads changed the archive");
        if backend == "zstd:9" { let grew = fs::metadata(t.at("src.glass")).unwrap().len() - before; assert!(grew < first.len() as u64 / 2, "round {round}: known content was stored again, {grew} bytes") }
        ok(glass!(t, "verify", "src.glass")); let _ = fs::remove_dir_all(t.at("out")); ok(glass!(t, "unpack", "src.glass", "-o", "out")); same(&s, &t.at("out"));
        // searching uses the lines the index gives, so compare with grep on the files
        for p in ["took 97 ms", "WARN", "^y", "h3$", "x 2"] {
            let mut a: Vec<String> = ok(glass!(t, "grep", p, "src.glass", "--all")).lines().map(str::to_string).collect();
            let o = Command::new("grep").args(["-rnE", "--exclude=bin", "--exclude=now", p, "."]).current_dir(&s).output().unwrap(); let mut b: Vec<String> = String::from_utf8_lossy(&o.stdout).lines().map(|l| l[2..].to_string()).collect();
            a.sort(); b.sort(); assert!(a == b, "{p}: {} and {} lines", a.len(), b.len());
        }
        assert_eq!(ok(glass!(t, "cat", "src.glass", "app.log", "--lines", "90001:90002")), log(90_000, 90_002)); assert_eq!(ok(glass!(t, "query", "src.glass", "b*/copy.csv", "--where", "id = 7", "--count")).trim(), round.to_string());
        assert!(ok(glass!(t, "add", "src.glass", "src/.")).contains("added 0 files")); // nothing new
    }
    assert!(fs::read(t.at("src.glass")).unwrap().starts_with(&first), "something was changed in place");
    let i = ok(glass!(t, "info", "src.glass")); assert!(i.contains(&format!("backend {backend}")) && i.contains("replaced since"), "{i}");
}
#[test] fn grows_zstd() { grows("grows-zstd", "zstd:9") }
#[test] fn grows_xz() { grows("grows-xz", "xz:1") }
#[test] fn grows_lz4() { grows("grows-lz4", "lz4") }
#[test] fn grows_store() { grows("grows-store", "store") }
#[test] fn grows_command() { grows("grows-command", "cmd:gzip -5") }

#[test] fn names_and_refusals() {
    let t = Dir::new("names"); put(&t.at("src/a.log"), log(0, 50)); put(&t.at("src/d/b.log"), log(5, 60)); ok(glass!(t, "pack", "src"));
    put(&t.at("x/new.log"), "n 1\n"); put(&t.at("x/dir/in.log"), "i 1\n"); put(&t.at("y/new.log"), "other\n");
    ok(glass!(t, "add", "src.glass", "x/new.log", "x/dir/")); ok(glass!(t, "add", "src.glass", "y/new.log", "--at", "./p/q/")); ok(glass!(t, "add", "src.glass", "x/.", "--at", "all"));
    assert_eq!(ok(glass!(t, "ls", "src.glass")), "a.log\nall/dir/in.log\nall/new.log\nd/b.log\ndir/in.log\nnew.log\np/q/new.log\n");
    ok(glass!(t, "unpack", "src.glass", "-o", "out")); assert_eq!(fs::metadata(t.at("out/p/q")).unwrap().permissions().mode() & 0o777, 0o755);
    let all = fs::read(t.at("src.glass")).unwrap();
    assert!(err(glass!(t, "add", "src.glass", "src"), "which").contains("src/.")); err(glass!(t, "add", "src.glass", "y/new.log"), "exists"); err(glass!(t, "add", "src.glass", "x/new.log", "y/new.log", "--at", "z"), "repeated");
    err(glass!(t, "add", "src.glass", "nope"), "io"); err(glass!(t, "add", "src.glass", "x/new.log", "--at", "../up"), "name"); err(glass!(t, "add", "src.glass", "x/new.log", "--at", "a.log"), "conflict"); err(glass!(t, "add", "src.glass", "x/new.log", "--at", "a.log", "--force"), "conflict");
    put(&t.at("z/d"), "a file\n"); err(glass!(t, "add", "src.glass", "z/d", "--force"), "conflict"); put(&t.at("z/p"), "a file\n"); err(glass!(t, "add", "src.glass", "z/p", "--force"), "conflict");
    err(glass!(t, "add", "src.glass", "x/new.log", "--at", "m", "--memory", "20M"), "memory");
    let f = fs::File::open(t.at("src.glass")).unwrap(); unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) }; err(glass!(t, "add", "src.glass", "y/new.log", "--at", "w"), "busy"); drop(f);
    if unsafe { libc::geteuid() } != 0 { // a new version that cannot be read must not push out the old one
        put(&t.at("src/a.log"), log(0, 90)); put(&t.at("src/more.log"), log(0, 99)); fs::set_permissions(t.at("src/a.log"), fs::Permissions::from_mode(0)).unwrap();
        err(glass!(t, "add", "src.glass", "src/.", "--force"), "unreadable"); assert_eq!(ok(glass!(t, "cat", "src.glass", "a.log")), log(0, 50));
    }
    assert!(fs::read(t.at("src.glass")).unwrap() == all, "a refused add changed the archive");
}

/// The list of a large archive must not use up the memory meant for the repeats in new files.
#[test] fn repeats_after_many_files() {
    let t = Dir::new("many"); let mut x = noise(2_000_000).into_iter().map(|b| (b'a' + b % 26) as char);
    for i in 0..9000 { let name: String = x.by_ref().take(200).collect(); put(&t.at(&format!("src/{}/{name}", i % 90)), format!("{{\"id\": {i}}}")) } // long names: a list of about 2 MB
    for i in 0..200 { put(&t.at(&format!("src/csv/{i}.csv")), csv(i * 7919, 900)); put(&t.at(&format!("x/{i}.csv")), csv(i * 7919, 900)) }
    ok(glass!(t, "pack", "src")); let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(["add", "src.glass", "x"]).current_dir(&t.0).env("GLASS_STATS", "1").env("XDG_CONFIG_HOME", t.at("home")).output().unwrap();
    let e = String::from_utf8_lossy(&o.stderr).into_owned(); let of = |k: &str| e.split(k).nth(1).unwrap().split_whitespace().next().unwrap().parse::<u64>().unwrap();
    let all: u64 = (0..200).map(|i| csv(i * 7919, 900).len() as u64).sum(); assert!(of("repeated ") > all * 9 / 10, "{} of {all} bytes found again", of("repeated ")); ok(glass!(t, "verify", "src.glass"));
}

/// Whatever part of an add reached the disk, the archive as it was before must be found, and the next add must work.
/// Where the index of an archive begins, and the middle of the blocks that stand between it and its copy.
fn at_index(b: &[u8]) -> usize { u64::from_le_bytes(b[b.len() - 56..b.len() - 48].try_into().unwrap()) as usize }
#[allow(dead_code)] fn in_block(b: &[u8]) -> usize { (u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize + at_index(b)) / 2 }
#[test] fn interrupted_add() {
    let t = Dir::new("torn"); put(&t.at("src/a.log"), log(0, 30_000)); ok(glass!(t, "pack", "src")); let old = fs::read(t.at("src.glass")).unwrap();
    put(&t.at("inner.glass"), &old); put(&t.at("src/b.csv"), csv(3, 30_000)); // a whole archive inside: its end marks must not be taken for ours
    ok(glass!(t, "add", "src.glass", "src/.", "inner.glass")); let new = fs::read(t.at("src.glass")).unwrap(); let grew = new.len() - old.len();
    for i in 0..40 {
        let cut = old.len() + if i < 8 { i + 1 } else if i < 20 { grew - (i - 7) } else { grew * (i - 20) / 20 + 1 };
        fs::write(t.at("src.glass"), &new[..cut]).unwrap();
        let o = glass!(t, "ls", "src.glass"); assert_eq!(o.stdout, b"a.log\n", "cut at {cut}"); assert!(String::from_utf8_lossy(&o.stderr).contains("not complete"));
        err(glass!(t, "verify", "src.glass"), "unfinished");
        if i % 5 == 0 { assert_eq!(ok(glass!(t, "cat", "src.glass", "a.log")), log(0, 30_000)); err(glass!(t, "add", "src.glass", "src/.", "inner.glass"), "unfinished"); assert!(fs::read(t.at("src.glass")).unwrap() == new[..cut]); ok(glass!(t, "add", "src.glass", "src/.", "inner.glass", "--drop-unfinished")); assert!(fs::read(t.at("src.glass")).unwrap() == new, "the second try gave another archive") }
    }
    let f = fs::File::open(t.at("src.glass")).unwrap(); unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
    fs::OpenOptions::new().append(true).open(t.at("src.glass")).unwrap().write_all(b"more").unwrap(); let o = glass!(t, "verify", "src.glass"); assert_eq!(o.status.code(), Some(0)); assert!(String::from_utf8_lossy(&o.stderr).contains("another glasspack is changing"));
}

#[test] fn replace_deletes_only_what_is_safe() {
    let t = Dir::new("replace"); let s = t.at("src"); let fill = || { put(&s.join("a.log"), log(0, 5000)); put(&s.join("d/e/b.csv"), csv(1, 500)); fs::hard_link(s.join("a.log"), s.join("d/hard.log")).unwrap(); symlink("a.log", s.join("l")).unwrap(); put(&s.join("d/empty"), "") };
    fill(); let want = listing(&s); let o = ok(glass!(t, "pack", "src", "--delete-originals")); assert!(o.contains("deleted 4 files"), "{o}"); assert!(!s.exists() && !t.at("src.glass-deleting").exists());
    ok(glass!(t, "unpack", "src.glass")); assert_eq!(listing(&s), want);
    assert_eq!(glass!(t, "pack", "src", "--delete-originals", "--force").status.code(), Some(2)); err(glass!(t, "pack", "src", "--delete-originals"), "exists"); assert_eq!(listing(&s), want);
    // something that could not be packed: nothing goes
    assert!(Command::new("mkfifo").arg(s.join("pipe")).status().unwrap().success()); let o = glass!(t, "pack", "src", "-o", "2.glass", "--delete-originals"); assert_eq!(o.status.code(), Some(1)); assert!(s.join("d/e/b.csv").exists()); fs::remove_file(s.join("pipe")).unwrap();
    // a link to the folder; and what an interrupted run leaves
    symlink("src", t.at("ln")).unwrap(); err(glass!(t, "pack", "ln", "--delete-originals"), "link"); fs::rename(&s, t.at("src.glass-deleting")).unwrap(); assert!(err(glass!(t, "pack", "src"), "io").contains("mv src.glass-deleting src")); fs::rename(t.at("src.glass-deleting"), &s).unwrap();
    // add: new and unchanged files go, the folder itself stays
    put(&s.join("new.log"), log(7, 700)); ok(glass!(t, "add", "src.glass", "src/.", "--force", "--delete-originals")); assert_eq!(fs::read_dir(&s).unwrap().count(), 0);
    ok(glass!(t, "unpack", "src.glass", "-o", "again")); assert_eq!(fs::read_to_string(t.at("again/new.log")).unwrap(), log(7, 700)); assert_eq!(fs::read_to_string(t.at("again/d/hard.log")).unwrap(), log(0, 5000));
    // same size and time as in the archive, other content: add takes it for unchanged, but it must not be deleted
    put(&s.join("a.log"), log(0, 5000).replace("INFO", "OOPS")); assert!(Command::new("touch").arg("-r").arg(t.at("again/a.log")).arg(s.join("a.log")).status().unwrap().success());
    put(&s.join("z.log"), "z\n"); err(glass!(t, "add", "src.glass", "src/.", "--delete-originals"), "changed"); assert!(s.join("a.log").exists() && s.join("z.log").exists());
    // a folder nobody may delete from: everything is still there
    if unsafe { libc::geteuid() } != 0 { fs::remove_file(s.join("a.log")).unwrap(); put(&t.at("ro/f.log"), "f\n"); fs::set_permissions(t.at("ro"), fs::Permissions::from_mode(0o555)).unwrap(); let o = glass!(t, "pack", "ro", "--delete-originals"); assert_eq!(o.status.code(), Some(1)); assert!(t.at("ro/f.log").exists()); fs::set_permissions(t.at("ro"), fs::Permissions::from_mode(0o755)).unwrap() }
}

#[test] fn commands_and_config() {
    let t = Dir::new("config"); put(&t.at("src/a.log"), log(0, 3000));
    assert!(err(glass!(t, "pack", "src", "--backend", "cmd:gzip -9"), "command-not-allowed").contains("config.toml")); assert!(!t.at("src.glass").exists());
    t.config("backend = \"cmd:gzip -9\"\nthreads = 2\n[commands]\n\"gzip -9\" = \"gzip -d\"\n"); ok(glass!(t, "pack", "src")); assert!(ok(glass!(t, "info", "src.glass")).contains("backend cmd:gzip -9")); assert_eq!(ok(glass!(t, "cat", "src.glass", "a.log")), log(0, 3000));
    // without permission: listing works, nothing runs. A longer command that begins with an allowed one is not allowed
    for c in ["", "[commands]\n\"gzip\" = \"gzip -d\"\n"] { t.config(c); assert_eq!(ok(glass!(t, "ls", "src.glass")), "a.log\n"); err(glass!(t, "cat", "src.glass", "a.log"), "command-not-allowed"); err(glass!(t, "verify", "src.glass"), "command-not-allowed"); }
    // commands that fail, say nothing, change the data, or do not exist
    put(&t.at("src/b.txt"), noise(3_000_000).iter().map(|b| b'a' + b % 26).collect::<Vec<_>>());
    for (c, d) in [("false", "cat"), ("true", "cat"), ("gzip -1", "true"), ("head -c 10", "cat"), ("gzip -1", "tr a-y b-z"), ("no-such-program", "cat"), ("gzip -1", "yes"), ("gzip -1", "cat")] {
        t.config(&format!("[commands]\n\"{c}\" = \"{d}\"\n")); let o = glass!(t, "pack", "src", "-o", "bad.glass", "--backend", format!("cmd:{c}")); assert_eq!(o.status.code(), Some(2), "{c}: {}", String::from_utf8_lossy(&o.stderr)); assert!(!t.at("bad.glass").exists());
    }
    t.config("speed = 9\n"); let o = glass!(t, "ls", "src.glass"); assert!(String::from_utf8_lossy(&o.stderr).contains("'speed' is a setting that this glasspack does not know")); ok(o); t.config("threads = \"x\"\n"); assert!(err(glass!(t, "ls", "src.glass"), "config").contains("threads")); t.config("");
    for b in ["zstd:0", "zstd:23", "xz:10", "xz:9", "zstd:20", "lz4:3", "lzma", "cmd:", "xz:"] { let o = glass!(t, "pack", "src", "-o", "bad.glass", "--backend", b); assert_eq!(o.status.code(), Some(2), "{b}") }
}

/// The index of an archive that was added to, with its checksum repaired after damage: never a crash.
#[test] fn damaged_after_add() {
    let t = Dir::new("damaged-add"); for i in 0..20 { put(&t.at(&format!("src/f{i}.log")), log(i, 300 + i)) } ok(glass!(t, "pack", "src"));
    for r in 0..3 { put(&t.at(&format!("src/f{r}.log")), log(r, 900)); put(&t.at(&format!("src/n{r}.csv")), csv(r, 200)); ok(glass!(t, "add", "src.glass", "src/.", "--force")); }
    let good = fs::read(t.at("src.glass")).unwrap(); let n = good.len(); let at = at_index(&good); let rnd = noise(8000); let mut k = 0; let mut r = |m: usize| { k += 3; (rnd[k] as usize * 65536 + rnd[k + 1] as usize * 256 + rnd[k + 2] as usize) % m };
    for round in 0..250 {
        let mut b = good.clone(); for _ in 0..1 + r(3) { let i = at + r(n - 56 - at); b[i] = r(256) as u8 }
        let h = xxhash_rust::xxh3::xxh3_64(&b[at..n - 16]); b[n - 16..n - 8].copy_from_slice(&h.to_le_bytes()); fs::write(t.at("bad.glass"), &b).unwrap();
        for o in [glass!(t, "verify", "bad.glass", "-j", "2"), glass!(t, "grep", "took 9", "bad.glass", "-c", "-j", "2"), glass!(t, "add", "bad.glass", "src/f5.log", "--at", "x", "-j", "2")] { let e = String::from_utf8_lossy(&o.stderr).into_owned(); assert!(matches!(o.status.code(), Some(0..=2)) && !e.contains("panicked"), "round {round}: {:?} {e}", o.status) }
    }
    let _ = OsStr::from_bytes(b"");
}
