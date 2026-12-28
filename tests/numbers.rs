//! Number columns in all their forms: query and grep on the columns must answer as they do on the text.
use std::{fs, path::{Path, PathBuf}};
mod sys;
use sys::Command;
struct Dir(PathBuf);
impl Dir { fn new(n: &str) -> Dir { let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&p); fs::create_dir_all(p.join("s")).unwrap(); Dir(p) } }
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn glasspack(d: &Dir, a: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(&d.0).output().unwrap(); let e = String::from_utf8_lossy(&o.stderr);
    assert!(matches!(o.status.code(), Some(0 | 1)) && !e.contains("error["), "{a:?} {e}"); String::from_utf8(o.stdout).unwrap()
}
const NAMES: &str = "id,near,square,step,few,time,when,vary,gaps,pad";
fn row(i: u64, r: &mut dyn FnMut(u64) -> u64) -> String {
    let vary = format!("{}.{:03}", r(90), r(1000)); let vary = vary.trim_end_matches('0').trim_end_matches('.');
    let gap = match i % 40 { 7 => "".into(), 20 => "n/a".into(), 21 => "1.50".into(), _ => format!("-{}.{}", 1 + r(90), r(1000)) };
    format!("{i},{},{},{},{},{:02}.{:06},2026-12-{:02} {:02}:{:02}:{:02},{vary},{gap},{:08}", 1_000_000 + r(200), i * i * 7 + 5, 4096 * r(250), [3, 70000, 12345678, 5][r(4) as usize], r(60), r(1_000_000), 1 + i / 86400, i / 3600 % 24, i / 60 % 60, i % 60, 5000 + r(300))
}
fn table(n: u64, seed: u64) -> String { let mut x = seed; let mut r = move |n: u64| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) % n }; let mut s = format!("{NAMES}\n"); for i in 0..n { s += &row(i, &mut r); s.push('\n') } s }

#[test] fn columns_answer_like_text() {
    let d = Dir::new("numbers");
    for (f, n) in [("tiny.csv", 8), ("small.csv", 900), ("large.csv", 40_000)] { fs::write(d.0.join("s").join(f), table(n, n)).unwrap() } // large: columns with streams and summaries of their own
    glasspack(&d, &["pack", "s"]); glasspack(&d, &["verify", "s.glass", "s"]);
    for f in ["tiny.csv", "small.csv", "large.csv"] {
        for w in ["near > 1000150", "near = 1000007", "near < 5", "square >= 700", "step = 4096", "step != 0 and few = 70000", "few in (3, 5)", "time < 1.5", "time = '05.123456'", "time > 59.9", "when < '2026-12-01 00:05:00'", "when = '2026-12-01 00:00:03'", "when = 'x'",
            "vary = 1.5", "vary > 89.9", "vary = '1.50'", "vary <= 0.01", "gaps = 1.5", "gaps < -90", "gaps = ''", "gaps is null", "gaps = 'n/a'", "not gaps > -5", "pad = 5007", "pad = '00005007'", "pad >= 5299", "vary > 1000", "vary = 'zzz'"] {
            let q = ["query", "s.glass", f, "--where", w, "--select", "id,vary,gaps,time,when,step", "--all"]; let a = glasspack(&d, &q); assert_eq!(a, glasspack(&d, &[&q[..], &["--plain"]].concat()), "{f} {w}");
        }
        for s in ["vary desc", "gaps", "time", "few", "step desc"] { let q = ["query", "s.glass", f, "--sort", s, "--select", "id,vary,gaps", "--limit", "50"]; assert_eq!(glasspack(&d, &q), glasspack(&d, &[&q[..], &["--plain"]].concat()), "{f} {s}") }
        for p in ["1.50", "n/a", ":59:5", "00005007", "2026-12-01 00:0", "70000,", "^7,", "\\.123", "nothing like this", ",-90[.]", "4096,3,"] { let q = ["grep", p, "s.glass", f, "--all"]; assert_eq!(glasspack(&d, &q), glasspack(&d, &[&q[..], &["--plain"]].concat()), "{f} {p}") }
    }
    let text = fs::read_to_string(d.0.join("s/large.csv")).unwrap(); let want = text.lines().skip(1).filter(|l| l.split(',').nth(7).unwrap().parse::<f64>().unwrap() > 89.9).count();
    assert_eq!(glasspack(&d, &["query", "s.glass", "large.csv", "--where", "vary > 89.9", "--count"]).trim(), want.to_string());
}
