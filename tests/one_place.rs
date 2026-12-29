//! All that depends on the operating system stands in `src/os/`: whoever writes the part of one system finds everything there, and does not touch the parts of the others.
use std::{fs, path::Path};
mod sys;
#[test] fn system_code_stands_in_one_place() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src"); let mut todo = vec![src.clone()]; let (mut n, mut bad) = (0, vec![]);
    let words = ["libc::", "std::os::", "os::unix", "os::linux", "os::macos", "os::windows", "windows_sys", "/proc", "/dev/", "target_os", "target_family", "cfg(unix", "cfg(windows", "(unix", "(windows"];
    while let Some(d) = todo.pop() { for e in fs::read_dir(d).unwrap() {
        let p = e.unwrap().path(); if p == src.join("os") { continue } if p.is_dir() { todo.push(p); continue } if p.extension().is_none_or(|x| x != "rs") { continue } n += 1;
        for (i, l) in fs::read_to_string(&p).unwrap().lines().enumerate() { for w in words { if l.contains(w) { bad.push(format!("{}:{}: {w}", p.strip_prefix(&src).unwrap().display(), i + 1)) } } }
    } }
    assert!(n > 40, "{n} files"); assert!(bad.is_empty(), "belongs into src/os:\n{}", bad.join("\n"));
}
/// On Windows whoever reads or writes at a place also moves the place where the file stands. A program that counts on where a file stands, for an archive that others read meanwhile, writes to the wrong place: so all of it gives the place, and nothing asks or sets where a file stands.
#[test] fn nobody_counts_on_where_a_file_stands() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src"); let mut todo = vec![src.clone()]; let (mut n, mut bad) = (0, vec![]);
    while let Some(d) = todo.pop() { for e in fs::read_dir(d).unwrap() {
        let p = e.unwrap().path(); if p.is_dir() { todo.push(p); continue } if p.extension().is_none_or(|x| x != "rs") { continue } n += 1;
        for (i, l) in fs::read_to_string(&p).unwrap().lines().enumerate() { for w in [".seek(", "SeekFrom", "stream_position", ".rewind()"] { if l.contains(w) { bad.push(format!("{}:{}: {w}", p.strip_prefix(&src).unwrap().display(), i + 1)) } } }
    } }
    assert!(n > 40, "{n} files"); assert!(bad.is_empty(), "give the place instead, with os::At:\n{}", bad.join("\n"));
}
/// 64. `File::open` waits for good if somebody has put a pipe in the place of the file. So archives are opened by `read::open` alone, and originals by `os::open_itself`; what is opened in another way has to be thought about, and this test changed.
#[test] fn nothing_is_opened_so_that_it_may_wait() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src"); let mut todo = vec![src.clone()]; let (mut n, mut bad) = (0, vec![]);
    while let Some(d) = todo.pop() { for e in fs::read_dir(d).unwrap() {
        let p = e.unwrap().path(); if p == src.join("os") { continue } if p.is_dir() { todo.push(p); continue } if p.extension().is_none_or(|x| x != "rs") { continue } n += 1;
        for (i, l) in fs::read_to_string(&p).unwrap().lines().enumerate() { if (l.contains("File::open(") || l.contains("OpenOptions::") && !(p == src.join("read.rs") && l.contains("file(&fs::metadata(p)"))) && !l.trim_start().starts_with("//") { bad.push(format!("{}:{}", p.strip_prefix(&src).unwrap().display(), i + 1)) } }
    } }
    assert!(n > 40, "{n} files"); assert!(bad.is_empty(), "with os::open_itself, os::open_at_once or read::open instead:\n{}", bad.join("\n"));
}
/// 70. A program that hangs in a test stops the whole job, and nobody learns which one it was: so every program is started by `sys::Command`, which has a limit.
#[test] fn every_program_of_a_test_has_a_limit() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests"); let mut bad = vec![]; let mut n = 0;
    for f in fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).chain(["sys/mod.rs", "forge/mod.rs", "speed/mod.rs"].map(|f| dir.join(f))).filter(|f| f.extension().is_some_and(|x| x == "rs") && !f.ends_with("one_place.rs")) {
        n += 1; let s = fs::read_to_string(&f).unwrap(); let std = regex::Regex::new(r"process::(\{[^{}]*\b)?Command\b").unwrap(); if std.is_match(&s) { bad.push(f.display().to_string()) }
    }
    assert!(n > 30, "{n} files"); assert!(bad.is_empty(), "with sys::Command instead: {}", bad.join(", "));
}
/// And the limit is kept: also for what the program has started, which holds the other end of a pipe here. What is quick is left alone.
#[test] fn a_program_that_hangs_is_ended() {
    let long = |n: u32| if cfg!(windows) { format!("ping -n {} 127.0.0.1", n + 1) } else { format!("sleep {n}") }; let sh = || { let mut c = sys::Command::new(if cfg!(windows) { "cmd" } else { "sh" }); c.arg(if cfg!(windows) { "/c" } else { "-c" }); c }; let start = std::time::Instant::now();
    let o = sh().arg(format!("{} & echo end", long(60)).replace("& echo", if cfg!(windows) { "& echo" } else { "; echo" })).limit(std::time::Duration::from_secs(2)).output().unwrap(); assert!(!o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("end"), "{o:?}"); assert!((2..30).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
    let o = sh().arg(long(3)).output().unwrap(); assert!(o.status.success(), "{o:?}");
}
/// 70, the other way to hang: the program has ended, but something that it started is left, and holds the pipe that the test reads, or (on Windows) the output of the whole test program. Nobody is there then for whom the limit counts.
/// Without `GLASS_HANGS` this starts itself in both ways; with it, it is the test program that leaves something or waits for it.
#[test] fn who_waits_for_a_pipe_that_is_held() {
    let line = if cfg!(windows) { "start /b ping -n 61 127.0.0.1" } else { "sleep 60 & echo end" }; let sh = || { let mut c = sys::Command::new(if cfg!(windows) { "cmd" } else { "sh" }); c.args([if cfg!(windows) { "/c" } else { "-c" }, line]); c };
    match std::env::var("GLASS_HANGS").as_deref() { Ok("waits") => { sh().stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap().wait_with_output().unwrap(); return } Ok(_) => { use std::process::Stdio; assert!(sh().stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success()); return } _ => {} }
    for how in ["waits", "leaves"] {
        let start = std::time::Instant::now(); let o = sys::Command::new(std::env::current_exe().unwrap()).args(["--exact", "who_waits_for_a_pipe_that_is_held", "--nocapture"]).env("GLASS_HANGS", how).env("GLASS_TEST_LIMIT", "3").output().unwrap(); let e = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(start.elapsed().as_secs() < 30, "{how}: {:?} {o:?}", start.elapsed()); assert_eq!((o.status.code(), e.contains("holds a pipe") && e.contains(line)), if how == "waits" { (Some(101), true) } else { (Some(0), false) }, "{how}: {o:?}");
    }
}
/// 73. The limit is over as soon as the program itself has ended, though a child of it still runs and holds the pipe that the test reads: `glass` that was ended while a command as its backend runs is such a one. The test then waits as long as the child does, and nobody says which command it was.
#[test] fn review_a_child_that_outlives_its_program_is_ended_too() {
    let start = std::time::Instant::now(); let mut c = if cfg!(windows) { let mut c = sys::Command::new("cmd"); c.args(["/c", "start /b ping -n 26 127.0.0.1"]); c } else { let mut c = sys::Command::new("sh"); c.args(["-c", "sleep 25 & exit"]); c };
    let o = c.limit(std::time::Duration::from_secs(2)).output().unwrap(); assert!(start.elapsed().as_secs() < 15, "with a limit of 2 s it took {:?}: {:?}", start.elapsed(), o.status);
}
