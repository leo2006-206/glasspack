//! Four faults that a review found on 2026-12-27.
use std::{fs, path::{Path, PathBuf}, time::{Duration, Instant}};
mod sys;
use sys::Command;
mod speed;

/// Packs `text` as `name` and gives the archive's folder.
fn packed(test: &str, name: &str, text: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("review-037-{test}")); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); fs::write(d.join(name), text).unwrap(); run(&d, &["pack", name, "-o", "a.glass"]); d
}
fn run(d: &Path, a: &[&str]) -> String { let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(d).output().unwrap(); String::from_utf8_lossy(&o.stdout).into_owned() }

/// A match that begins in one value cut out of a line and ends in the next one: `21 to 202` lies in two times.
#[test] fn from_one_value_into_the_next() {
    let mut l = vec![]; for i in 0..24 { l.push(format!("2026-12-01 10:00:{i:02} request {} done", i * 7919 % 997)); if i % 3 == 0 { l.push(format!("{} from 2026-12-01 10:00:{i:02} to 2026-12-02 11:00:{i:02} ok", vec!["x"; 1 + i / 3].join(" "))) } }
    let d = packed("values", "a.log", &(l.join("\n") + "\n"));
    for p in ["21 to 202", "10:00:21 to 2026-12-02", "00:21 to 2026"] { assert_eq!(run(&d, &["grep", "-c", p, "a.glass"]).trim(), "a.log:1", "{p}") }
}

/// Raw letters get a byte more in a block with letters for codes, so a literal of 63 bytes becomes longer than the 64 bits of `Lit::meets`.
#[test] fn many_raw_letters() {
    let words = ["привет", "мир", "город", "улица", "дом", "река", "снег", "зима"]; let code = |s: &str| s.encode_utf16().map(|u| format!("\\u{u:04x}")).collect::<String>(); let mut o = String::new();
    for i in 0..4000usize { o += &if i == 1234 { format!("{{\"id\": {i}, \"text\": \"{}\", \"city\": \"東京\"}}\n", "日本語".repeat(6)) } else { let w = |k: usize| code(words[(i * 7919 + k * k * 31 + i / 7) % 8]); format!("{{\"id\": {i}, \"text\": \"{} {} {} {}\", \"city\": \"{}\"}}\n", w(1), w(2), w(3), w(4), w(5)) } }
    let d = packed("letters", "a.jsonl", &o); let p = format!("{}\", \"c", "日本語".repeat(6)); assert_eq!(run(&d, &["grep", "-c", "-F", &p, "a.glass"]).trim(), "a.jsonl:1");
}

/// A CSV whose rows have different numbers of cells is split like a log. There `10:00:07,819` is taken for one time with thousandths, but the comma ends the cell.
#[test] fn a_time_and_the_next_cell() {
    let mut o = "time,ms,name\n".to_string(); for i in 0..2000 { o += &format!("2026-12-01 {:02}:{:02}:{:02},{}{}\n", i / 3600, i / 60 % 60, i % 60, 100 + i * 7919 % 900, if i % 2 == 0 { format!(",a{}b7", i * 31 % 977) } else { String::new() }) }
    let d = packed("cells", "a.csv", &o); assert_eq!(run(&d, &["query", "a.glass", "--select", "ms,name", "-m", "3"]), "ms,name\n100,a0b7\n819,\n638,a62b7\n");
    let want = (0..2000).filter(|i| 100 + i * 7919 % 900 > 500).count(); assert_eq!(run(&d, &["query", "a.glass", "--where", "ms > 500", "-c"]).trim(), format!("a.csv:{want}").trim_start_matches("a.csv:"));
}

/// 32 long texts, any of which may be there: 7 to 18 seconds instead of some milliseconds, whatever the size of the file.
#[test] fn many_long_alternatives() {
    let mut r = 7u64; let mut hex = |n: usize| (0..n).map(|_| { r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); char::from_digit((r >> 40) as u32 % 16, 16).unwrap() }).collect::<String>(); let mut id = || format!("{}-{}-{}-{}-{}", hex(8), hex(4), hex(4), hex(4), hex(12));
    let mut o = String::new(); for i in 0..6000 { o += &if i % 3 > 0 { format!("2026-12-01 10:{:02}:{:02} request {} done\n", i / 60 % 60, i % 60, i * 7919 % 997) } else { format!("{} at 2026-12-01 10:{:02}:{:02} {} {}\n", "ab cd ".repeat(i % 37), i / 60 % 60, i % 60, id(), "ef ".repeat(i % 41)) } }
    let d = packed("alternatives", "a.log", &o); let p = (0..32).map(|_| format!("{} {}", id(), &id()[..26])).collect::<Vec<_>>().join("|"); let t = Instant::now(); assert_eq!(run(&d, &["grep", "-c", &p, "a.glass"]), ""); assert!(t.elapsed() < Duration::from_secs(2) * speed::slack(), "{:?}", t.elapsed());
}
