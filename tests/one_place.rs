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
