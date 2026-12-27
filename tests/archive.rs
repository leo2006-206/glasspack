//! Whole archives through the program: exact restore of awkward folders, the same bytes for any thread count, reading, damage.
use std::{ffi::OsStr, fs, os::unix::{ffi::OsStrExt, fs::{symlink, PermissionsExt}}, path::{Path, PathBuf}, process::{Command, Output}};
use xxhash_rust::xxh3::xxh3_64;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name); clean(&p); fs::create_dir_all(&p).unwrap(); Dir(p) }
    fn at(&self, s: &str) -> PathBuf { self.0.join(s) }
}
impl Drop for Dir { fn drop(&mut self) { clean(&self.0) } }
fn clean(p: &Path) { let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(p).output(); let _ = fs::remove_dir_all(p); }
fn glasspack(args: &[&OsStr]) -> Output { Command::new(env!("CARGO_BIN_EXE_glass")).args(args).output().unwrap() }
macro_rules! glass { ($($a:expr),*) => { glasspack(&[$(AsRef::<OsStr>::as_ref(&$a)),*]) } }
fn ok(o: Output) -> Vec<u8> { assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); o.stdout }
fn fails(o: Output, code: &str) { let e = String::from_utf8_lossy(&o.stderr).into_owned(); assert_eq!(o.status.code(), Some(2), "{e}"); assert!(e.contains(&format!("error[{code}]")), "{e}") }
fn listing(p: &Path) -> Vec<u8> {
    let o = Command::new("bash").args(["-c", "find . -mindepth 1 \\( -type d -printf '%P d %m %T@\\0' -o -printf '%P %y %m %s %T@ %l\\0' \\) | sort -z"]).current_dir(p).output().unwrap(); o.stdout
}
fn same(a: &Path, b: &Path) {
    assert_eq!(String::from_utf8_lossy(&listing(a)), String::from_utf8_lossy(&listing(b)));
    let o = Command::new("diff").args(["-r", "--no-dereference"]).arg(a).arg(b).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
}
fn put(p: &Path, b: impl AsRef<[u8]>) { fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, b).unwrap() }

fn awkward(d: &Path) {
    fs::create_dir_all(d.join("empty/dir")).unwrap();
    for (n, b) in [("empty.txt", &b""[..]), ("one", b"x"), ("newline", b"\n"), ("no-end.log", b"a 1\nb 2"), ("crlf.csv", b"a,b\r\n1,2\r\n3,4\r\n"), ("nul.log", b"a\0b\n1\n"), ("marks.log", b"\x01\x01 1\n\x01 2\n"),
        (" space ", b"s"), ("-dash", b"d"), ("new\nline", b"n"), ("dots...", b"."), (".hidden", b"h"), ("a.tar.gz", b"\x1f\x8b\x08\x00abc"), ("*glob?[x]", b"g")] { put(&d.join("odd").join(n), b) }
    put(&d.join("odd").join(OsStr::from_bytes(b"bad\xff\xfeutf8")), "u");
    put(&d.join(["deep"; 60].join("/")).join("file"), "deep 1\n");
    let rows: String = (0..60_000u64).map(|i| format!("{i},{},{:.3},host{}\n", i * i % 977, i as f64 / 7., i % 5)).collect();
    put(&d.join("data/rows.csv"), &rows); put(&d.join("copy/rows.csv"), &rows); put(&d.join("copy/shifted.csv"), format!("id,x,y,z\n{rows}"));
    put(&d.join("data/no-end.csv"), &rows[..rows.len() - 1]);
    put(&d.join("data/long-line.json"), format!("{{\"a\":\"{}\"}}", "long 1 ".repeat(1_300_000)));
    put(&d.join("data/newlines"), "\n".repeat(5_000_000));
    put(&d.join("data/noise.bin"), (0..3_000_000u64).map(|i| (i.wrapping_mul(0x9E3779B97F4A7C15) >> 56) as u8).collect::<Vec<_>>());
    let log: String = (0..150_000u64).map(|i| format!("2026-12-{:02}T{:02}:{:02}:00.{:06}Z [{}] request {} took {} ms\n", i / 86400 + 1, i / 3600 % 24, i / 60 % 60, i * 7919 % 1_000_000, ["INFO", "WARN"][i as usize % 7 / 6], i, i * 31 % 400)).collect();
    put(&d.join("data/big.log"), &log);
    for i in 0..3000 { put(&d.join(format!("many/{}/{i}.json", i % 40)), format!("{{\"id\": {i}, \"ok\": true}}")) } // no line ends: files must not run together
    symlink("rows.csv", d.join("data/link")).unwrap(); symlink("/nowhere/at all", d.join("data/dangling")).unwrap(); symlink("..", d.join("data/up")).unwrap();
    fs::set_permissions(d.join("odd/one"), fs::Permissions::from_mode(0o755)).unwrap(); fs::set_permissions(d.join("odd/newline"), fs::Permissions::from_mode(0o400)).unwrap();
    fs::set_permissions(d.join("empty"), fs::Permissions::from_mode(0o555)).unwrap();
    assert!(Command::new("touch").args(["-d", "1965-03-04 05:06:07.123456789"]).arg(d.join("odd/crlf.csv")).status().unwrap().success());
}

#[test] fn awkward_folder_comes_back_exactly() {
    let t = Dir::new("awkward"); let src = t.at("src"); awkward(&src);
    ok(glass!("pack", src)); let a = t.at("src.glass"); let first = fs::read(&a).unwrap();
    ok(glass!("verify", a)); ok(glass!("unpack", a, "-o", t.at("out"))); same(&src, &t.at("out"));
    for j in ["1", "2", "7", "16", "40"] { ok(glass!("pack", src, "-o", t.at("b.glass"), "--force", "-j", j)); assert!(fs::read(t.at("b.glass")).unwrap() == first, "{j} threads gave another archive") }
    ok(glass!("unpack", a, "-o", t.at("one"), "-j", "1")); same(&src, &t.at("one"));
    // reading
    for f in ["data/rows.csv", "copy/shifted.csv", "odd/no-end.log", "odd/new\nline", "data/long-line.json", "data/big.log", "odd/empty.txt"] { assert!(ok(glass!("cat", a, f)) == fs::read(src.join(f)).unwrap(), "{f}") }
    assert_eq!(ok(glass!("cat", a, OsStr::from_bytes(b"odd/bad\xff\xfeutf8"))), b"u");
    for f in ["data/big.log", "copy/shifted.csv", "odd/no-end.log", "data/no-end.csv"] {
        let b = fs::read(src.join(f)).unwrap(); let l: Vec<&[u8]> = b.split_inclusive(|&c| c == b'\n').collect(); let n = l.len();
        for (r, x, y) in [("1:1", 0, 1), ("2", 1, 2), ("40000:40010", 39_999, 40_010), ("59999:", 59_998, n), (":3", 0, 3), ("-2:", n - 2, n), ("-1", n - 1, n), ("9999999:", n, n)] {
            let want = l[x.min(n)..y.clamp(x.min(n), n)].concat(); let o = glass!("cat", a, f, "--lines", r); // no line of the range is there: 1
            assert!(o.status.code() == Some((want.is_empty() && !r.starts_with(['-', ':'])) as i32) && o.stdout == want, "{f} {r} {}", String::from_utf8_lossy(&o.stderr));
        }
    }
    let ls = ok(glass!("ls", a, "*.csv")); assert_eq!(String::from_utf8(ls).unwrap(), "copy/rows.csv\ncopy/shifted.csv\ndata/no-end.csv\ndata/rows.csv\nodd/crlf.csv\n");
    ok(glass!("unpack", a, "copy", "odd/one", "-o", t.at("part"))); assert_eq!(fs::read_dir(t.at("part")).unwrap().count(), 2); assert_eq!(fs::read_dir(t.at("part/copy")).unwrap().count(), 2);
    // refusals
    fails(glass!("pack", src), "exists"); fails(glass!("unpack", a, "-o", t.at("out")), "exists"); fails(glass!("cat", a, "nope"), "no-file"); fails(glass!("ls", a, "*.nope"), "no-match");
    fails(glass!("pack", src, "-o", t.at("c.glass"), "--memory", "20M"), "memory"); assert!(!t.at("c.glass").exists());
    let mut old = first.clone(); old[6] = 1; assert_eq!(ok(glass!("ls", { put(&t.at("old.glass"), &old); t.at("old.glass") })), ok(glass!("ls", a))); old.truncate(old.len() - 9); put(&t.at("old.glass"), &old); fails(glass!("ls", t.at("old.glass")), "format"); // the footer says which format it is
    fails(glass!("ls", src.join("data/rows.csv")), "not-glass"); 
}

#[test] fn small_cases() {
    let t = Dir::new("small"); let src = t.at("src"); fs::create_dir(&src).unwrap();
    ok(glass!("pack", src)); ok(glass!("verify", t.at("src.glass"))); ok(glass!("unpack", t.at("src.glass"), "-o", t.at("o1"))); same(&src, &t.at("o1"));
    // the archive inside the folder it packs, twice
    put(&src.join("a.txt"), "hello 1\n"); let a = src.join("self.glass"); ok(glass!("pack", src, "-o", a)); ok(glass!("pack", src, "-o", a, "--force"));
    assert_eq!(ok(glass!("ls", a)), b"a.txt\n"); fs::remove_file(&a).unwrap();
    // things that cannot be packed are reported, the rest is there
    assert!(Command::new("mkfifo").arg(src.join("pipe")).status().unwrap().success()); put(&src.join("secret"), "x"); fs::set_permissions(src.join("secret"), fs::Permissions::from_mode(0)).unwrap();
    let o = glass!("pack", src, "-o", t.at("s.glass")); let e = String::from_utf8_lossy(&o.stderr).into_owned();
    if unsafe { libc::geteuid() } != 0 { assert_eq!(o.status.code(), Some(1)); assert!(e.contains("skipped pipe") && e.contains("skipped secret"), "{e}"); assert_eq!(ok(glass!("ls", t.at("s.glass"))), b"a.txt\n") }
    // left-overs of a killed unpack do not get in the way
    left(&t.at("again.glass-partial"), "old", "x"); ok(glass!("unpack", t.at("s.glass"), "-o", t.at("again"))); assert!(!t.at("again/old").exists() && !t.at("again.glass-partial").exists());
}

/// What a killed `unpack` leaves: a folder with the mark of glasspack in it (tests/partial.rs has real ones).
fn left(p: &Path, name: &str, b: &str) { put(&p.join("files").join(name), b); fs::write(p.join("glass-unpack.txt"), format!("working folder of glass unpack, inode {}\n", std::os::unix::fs::MetadataExt::ino(&fs::metadata(p).unwrap()))).unwrap() }
/// Any damage must be reported, or do no harm. The second half repairs the checksums, so the parser itself is tested.
/// Where the index of an archive begins, and the middle of the blocks that stand between it and its copy.
fn at_index(b: &[u8]) -> usize { u64::from_le_bytes(b[b.len() - 56..b.len() - 48].try_into().unwrap()) as usize }
#[allow(dead_code)] fn in_block(b: &[u8]) -> usize { (u64::from_le_bytes(b[b.len() - 32..b.len() - 24].try_into().unwrap()) as usize + at_index(b)) / 2 }
#[test] fn damaged_archives() {
    let t = Dir::new("damage"); let src = t.at("src"); fs::create_dir(&src).unwrap();
    for i in 0..30 { put(&src.join(format!("d{}/f{i}.log", i % 4)), (0..200).map(|j| format!("line {j} of file {i} took {} ms\n", i * j % 97)).collect::<String>()) }
    put(&src.join("x.csv"), "a,b\n".repeat(3000)); symlink("x.csv", src.join("l")).unwrap();
    ok(glass!("pack", src)); let good = fs::read(t.at("src.glass")).unwrap(); let n = good.len(); let p = t.at("bad.glass");
    let mut x = 88172645463325252u64; let mut r = |m: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 20) as usize % m };
    let at = at_index(&good); let mut refused = 0;
    for round in 0..300 {
        let mut b = good.clone();
        if round < 60 { let i = r(n); b[i] ^= 1 << r(8) } else if round < 80 { b.truncate(r(n)) }
        else {
            for _ in 0..1 + r(3) { let i = at + r(n - 56 - at); b[i] = r(256) as u8 }
            let h = xxh3_64(&b[at..n - 16]); b[n - 16..n - 8].copy_from_slice(&h.to_le_bytes());
        }
        fs::write(&p, &b).unwrap(); let _ = fs::remove_dir_all(t.at("o"));
        for o in [glass!("verify", p, "-j", "2"), glass!("unpack", p, "-o", t.at("o"), "-j", "2")] {
            let e = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(matches!(o.status.code(), Some(0..=2)) && !e.contains("panicked"), "round {round}: {:?} {e}", o.status); // 1: unpack left the damaged files out
            refused += (o.status.code() != Some(0)) as usize;
            // one flipped bit outside the blocks costs nothing, and `verify` tells it; in a block it costs files, or, behind the last footer cut off, everything
            if round < 80 && o.status.code() == Some(0) { assert!(round < 60 && !e.contains("checked in"), "round {round}: damage not noticed"); let l = |p: &Path| { let mut v = vec![]; for i in 0..30 { v.push(fs::read(p.join(format!("d{}/f{i}.log", i % 4))).unwrap()) } v }; assert!(l(&t.at("o")) == l(&src)) }
        }
        assert!(!t.at("o.glass-partial").exists());
        // what was unpacked is as it was
        if round < 80 { for i in 0..30 { let f = format!("d{}/f{i}.log", i % 4); if let Ok(b) = fs::read(t.at("o").join(&f)) { assert!(b == fs::read(src.join(&f)).unwrap(), "round {round}: {f}") } } }
    }
    assert!(refused > 300, "{refused}");
    assert_eq!(fs::read_dir(&t.0).unwrap().filter(|e| !["src", "src.glass", "bad.glass", "o"].contains(&e.as_ref().unwrap().file_name().to_str().unwrap())).count(), 0, "something was written outside");
}

/// `cat` of many files: the same as one after another, with any number of threads and little memory; before damage everything that is right, then the first error.
#[test] fn cat_many() {
    let t = Dir::new("cat-many"); let d = t.at("d"); let mut all = vec![];
    for i in 0..100u32 { // kinds by turns, some files empty, some without a last line end, some far larger than a block
        let rows = if i % 48 == 5 { 250_000 } else { i % 7 }; let mut b: String = (0..rows).map(|k| { let x = k.wrapping_mul(2_654_435_761) ^ i; if i % 2 == 0 { format!("{i},{x},{k}\n") } else { format!("took {x} ms\n") } }).collect(); if i % 5 == 0 { b.pop(); }
        let n = format!("{i:03}"); put(&d.join(&n), &b); all.push((n, b));
    }
    let a = t.at("d.glass"); ok(glass!("pack", d, "-o", a)); let want: String = all.iter().map(|x| &x.1[..]).collect(); let args = [&["-j", "1"][..], &["-j", "3"], &["-j", "16"], &["--memory", "80M"], &["-j", "16"]];
    let json = |n: &str, from: usize, b: &str| -> String { b.lines().enumerate().skip(from).map(|(i, l)| format!("{{\"file\":\"{n}\",\"line\":{},\"text\":\"{l}\"}}\n", i + 1)).collect() };
    for x in args {
        assert!(ok(glass!("cat", a, "*", x[0], x[1])) == want.as_bytes(), "{x:?}"); assert!(ok(glass!("--json", "cat", a, "*", x[0], x[1])) == all.iter().map(|(n, b)| json(n, 0, b)).collect::<String>().as_bytes(), "{x:?}");
        assert!(ok(glass!("--json", "cat", a, "*", "--lines", "3:", x[0], x[1])) == all.iter().map(|(n, b)| json(n, 2, b)).collect::<String>().as_bytes(), "{x:?}");
        assert!(ok(glass!("cat", a, "003", "*", "003", x[0], x[1])) == [&all[3].1, &want[..], &all[3].1].concat().as_bytes(), "{x:?}");
    }
    let good = fs::read(&a).unwrap(); let bad = t.at("bad.glass");
    for at in [good.len() / 2, good.len() * 3 / 4] {
        let mut b = good.clone(); b[at] ^= 1; b[at + good.len() / 8] ^= 1; fs::write(&bad, b).unwrap(); let one = glass!("cat", bad, "*", "-j", "1"); fails(glass!("cat", bad, "*"), "damaged");
        assert!(!one.stdout.is_empty() && want.as_bytes().starts_with(&one.stdout)); for x in args { let o = glass!("cat", bad, "*", x[0], x[1]); assert!(o.stdout == one.stdout && o.stderr == one.stderr, "{x:?}") }
    }
}
