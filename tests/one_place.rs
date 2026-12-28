//! All that depends on the operating system stands in `src/os/`: whoever writes the part of one system finds everything there, and does not touch the parts of the others.
use std::{fs, path::Path};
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
