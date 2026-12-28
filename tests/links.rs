//! Columns stored as what is left after other columns: they come back exactly, answer as the text does, never open more than six columns, and
//! made-up links in circles, to text or to nowhere give an error.
use std::{fs, path::{Path, PathBuf}};
mod sys;
use sys::Command;
use glasspack::{backend::Backend, block::Worker, transform::{column::{self, linked}, lines::{Content, Head, Lines}, link::{Terms, MAX_OPEN}, split::SLOT, Class, Input, Scratch, Step, Streams}, util::{vint, Cur}, view::{Columns, View}};

struct Rng(u64);
impl Rng { fn below(&mut self, n: u64) -> u64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (self.0 >> 33) % n } }
fn trim(s: String) -> String { s.trim_end_matches('0').trim_end_matches('.').to_string() }
const NAMES: &str = "start,net,done,ms,cents,price,total,wide,when,neg,trap,name,same,c1,c2,c3,c4,c5,c6,c7,c8,big,big2";
/// Sums, other units, a long chain, a column that turns out to be text where no sample looks, and numbers near the limits.
fn table(n: u64, seed: u64) -> String {
    let mut r = Rng(seed); let mut s = format!("{NAMES}\n"); let mut start = 5_000_000u64;
    for i in 0..n {
        start += r.below(90_000); let net = r.below(60_000); let done = start + 1000 * net + r.below(3); let cents = r.below(900_000);
        let trap = if n > 600 && i == n / 14 { "x".to_string() } else { (done + r.below(2)).to_string() };
        s += &format!("{start},{net},{done},{},{cents},{}.{:02},{},{:012},{:06}.{:06},{},{trap},{},7", trim(format!("{}.{:03}", done / 1000, done % 1000)), cents / 100, cents % 100, cents + net + start, done + 1, done / 1_000_000, done % 1_000_000, start as i64 - done as i64, ["ab", "cd", "ef"][r.below(3) as usize]);
        let mut c = r.below(1 << 40); for _ in 0..8 { c += r.below(200); s += &format!(",{c}") }
        let big = 900_000_000_000_000_000 + r.below(1 << 31) * 40_000_000; s += &format!(",{big},-{}\n", big + r.below(50));
    }
    s
}
/// For each column, how many are opened with it; panics on a circle.
fn opened(st: &dyn Step, v: &[Vec<u8>], n: usize) -> (usize, usize) {
    let mut nums = vec![]; let h = Head::read(&v[0], &mut nums, 4 << 20, st.id() == Content.id()).unwrap(); let (mut links, mut most) = (0, 0);
    for s in &h.sk {
        let terms: Vec<Vec<usize>> = h.cols[s.first_col..s.first_col + s.slots].iter().map(|c| { if !linked(c.codec) { return vec![] }
            let d = c.data.bytes(|i| Ok(&v[i])).unwrap(); let mut t = None; column::Reader::open(c.codec, &mut Cur(d), s.rows, &mut vec![], &mut t).unwrap(); let t: Terms = t.unwrap(); t.iter().map(|t| t.slot as usize).collect() }).collect();
        fn all(i: usize, t: &[Vec<usize>], path: &mut Vec<usize>, seen: &mut Vec<usize>) { assert!(!path.contains(&i), "circle"); if !seen.contains(&i) { seen.push(i) } path.push(i); for &k in &t[i] { all(k, t, path, seen) } path.pop(); }
        for (i, t) in terms.iter().enumerate() { if !t.is_empty() { links += 1; let mut seen = vec![]; all(i, &terms, &mut vec![], &mut seen); most = most.max(seen.len()) } }
    }
    assert!(h.lines >= n); (links, most)
}
fn encode(st: &dyn Step, b: &[u8], s: &mut Scratch) -> Vec<Vec<u8>> { let mut o = Streams::default(); assert!(st.encode(Input { data: b, breaks: &[], starts: &[0], class: Class::Delimited(b','), sample: false }, s, &mut o)); o.iter().map(|x| x.to_vec()).collect() }
fn decode(st: &dyn Step, v: &[Vec<u8>], n: usize, s: &mut Scratch) -> Result<Vec<u8>, String> { let mut out = vec![]; let x: Vec<&[u8]> = v.iter().map(|x| &x[..]).collect(); st.decode(&x, n, s, &mut out).map(|_| out).map_err(|e| e.to_string()) }
/// The streams as a stored block, read line by line through its columns, as a search or query does.
fn by_columns(st: &dyn Step, v: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let mut b = vec![1, st.id(), 0]; vint(&mut b, v.len() as u64); for x in v { vint(&mut b, x.len() as u64); vint(&mut b, x.len() as u64) } for x in v { b.extend_from_slice(x) }
    let mut w = Worker::new(&Backend::parse("store").unwrap()).unwrap(); let p = w.open(&b).map_err(|e| e.to_string())?.unwrap(); let view = View::new(&p).map_err(|e| e.to_string())?;
    // from the last line, so that columns are opened in another order than when unpacking
    let mut cols = Columns::default(); let mut lines = vec![vec![]; view.h.lines]; for i in (0..view.h.lines).rev() { view.line(i, &mut cols, &mut lines[i]).map_err(|e| e.to_string())? }
    let mut out = lines.join(&b'\n'); out.push(b'\n'); Ok(out)
}

const BOTH: [&dyn Step; 2] = [&Lines, &Content];
#[test] fn exact_and_few() { for st in BOTH {
    let mut s = Scratch::default(); let mut deepest = 0;
    for (n, seed) in [(10, 1), (31, 2), (32, 3), (200, 4), (511, 5), (512, 6), (513, 7), (3000, 8), (12_000, 9)] {
        let t = table(n, seed); let v = encode(st, t.as_bytes(), &mut s); let (links, most) = opened(st, &v, n as usize); deepest = deepest.max(most);
        assert!(links >= if n < 200 { 0 } else if n < 500 { 3 } else { 10 }, "{n} rows, {links} links"); assert!(most <= MAX_OPEN, "{most}");
        assert!(decode(st, &v, t.len(), &mut s).unwrap() == t.as_bytes(), "{n}"); if n <= 3000 { assert!(by_columns(st, &v).unwrap() == t.as_bytes(), "{n}") }
    }
    assert!(deepest >= 4, "the chain was not used: {deepest}");
} }
/// Every kind of number at the limits, in columns that differ by little or by a factor.
#[test] fn hostile_numbers() { for st in BOTH {
    let (mut s, mut r) = (Scratch::default(), Rng(99)); let mut links = 0;
    for round in 0..300 {
        let n = 32 + r.below(700); let kinds: Vec<u64> = (0..2 + r.below(9)).map(|_| r.below(12)).collect(); let mut t = String::new(); let odd = r.below(n * 3);
        for i in 0..n {
            let x = match round % 3 { 0 => r.below(1 << 31) as i64 * r.below(1 << 28) as i64, 1 => 999_999_999_999_999_999 - r.below(1 << 31) as i64, _ => r.below(1 << 30) as i64 } * if r.below(2) == 0 { 1 } else { -1 }; let u = x.unsigned_abs();
            for (k, &kind) in kinds.iter().enumerate() { if k > 0 { t.push(',') } if i == odd && k % 2 == 1 { t += ["", "x", "-0", "1e5", "9999999999999999999", "007"][r.below(6) as usize]; continue }
                t += &match kind { 0 => format!("{x}"), 1 => format!("{}", x / 1000), 2 => format!("{}", -(x / 7)), 3 => format!("{}.{:03}", u / 1000, u % 1000), 4 => trim(format!("{}.{:03}", u / 1000, u % 1000)), 5 => format!("{u:018}"), 6 => format!("0.{u:018}"),
                    7 => format!("{:06}.{:06}", u / 1_000_000 % 1_000_000, u % 1_000_000), 8 => format!("{}", (x as i128 * 1000).clamp(-999_999_999_999_999_999, 999_999_999_999_999_999)), 9 => format!("{}", r.below(1000)), 10 => trim(format!("{}.{:06}", u / 1_000_000, u % 1_000_000)), _ => "5".into() } }
            t.push('\n');
        }
        let mut o = Streams::default(); if !st.encode(Input { data: t.as_bytes(), breaks: &[], starts: &[], class: Class::Delimited(b','), sample: false }, &mut s, &mut o) { continue }
        let v: Vec<Vec<u8>> = o.iter().map(|x| x.to_vec()).collect(); let (l, most) = opened(st, &v, n as usize); links += l; assert!(most <= MAX_OPEN);
        assert!(decode(st, &v, t.len(), &mut s).unwrap() == t.as_bytes(), "{round} {kinds:?}"); assert!(by_columns(st, &v).unwrap() == t.as_bytes(), "{round} {kinds:?}");
    }
    assert!(links > 200, "{links}");
} }

const ROWS: usize = 40;
/// A block made by hand: one skeleton of `cols.len()` columns.
fn made(cols: &[(u8, Vec<u8>)]) -> Vec<Vec<u8>> {
    let mut m = vec![]; vint(&mut m, ROWS as u64); vint(&mut m, 1); let sk = vec![vec![SLOT]; cols.len()].join(&b','); vint(&mut m, sk.len() as u64); vint(&mut m, ROWS as u64); m.extend_from_slice(&sk);
    column::planes(&mut m, &[1; ROWS]); vint(&mut m, 0); vint(&mut m, 0); for (c, d) in cols { vint(&mut m, (*c as u64) << 1); m.extend_from_slice(d) } vec![m]
}
/// A column of whole numbers 0 to 39 with these terms: (slot, the byte with power and sign). 36 is "times 1".
fn left(terms: &[(u64, u8)]) -> (u8, Vec<u8>) {
    let mut d = vec![0]; let step = if terms.is_empty() { column::NUMBER } else { d.push(terms.len() as u8); for t in terms { vint(&mut d, t.0); d.push(t.1) } column::NUMBER + 5 };
    d.push(0); column::planes(&mut d, &(0..ROWS as u64).map(|x| x * 2).collect::<Vec<_>>()); (step, d)
}
const ONE: u8 = 36;
#[test] fn made_up_links() { let st: &dyn Step = &Lines;
    let mut s = Scratch::default(); let mut text = vec![]; for _ in 0..ROWS { text.extend(b"7\n") } let mut one = vec![]; vint(&mut one, 1); one.push(b'7');
    let good = |s: &mut Scratch, c: &[(u8, Vec<u8>)], f: &dyn Fn(i64) -> String| { let t: String = (0..ROWS as i64).map(|i| f(i) + "\n").collect(); assert_eq!(decode(st, &made(c), t.len(), s).unwrap(), t.as_bytes()); assert_eq!(by_columns(st, &made(c)).unwrap(), t.as_bytes()) };
    good(&mut s, &[left(&[(1, ONE)]), left(&[])], &|i| format!("{},{i}", 2 * i));
    good(&mut s, &[left(&[]), left(&[(0, ONE | 1)])], &|i| format!("{i},0"));
    good(&mut s, &[left(&[]), left(&[(0, ONE + 6), (0, ONE - 2)])], &|i| format!("{i},{}", i + 1000 * i + i / 10));
    good(&mut s, &(0..6).map(|i| if i == 5 { left(&[]) } else { left(&[(i + 1, ONE)]) }).collect::<Vec<_>>(), &|i| (1..=6).rev().map(|k| (k * i).to_string()).collect::<Vec<_>>().join(","));
    let mut wrong = |what: &str, c: &[(u8, Vec<u8>)]| for v in [decode(st, &made(c), 200, &mut s), by_columns(st, &made(c))] { let e = v.expect_err(what); assert!(!e.contains("block length"), "{what}: {e}") };
    wrong("itself", &[left(&[(0, ONE)]), left(&[])]);
    wrong("two in a circle", &[left(&[(1, ONE)]), left(&[(0, ONE)])]);
    wrong("three in a circle", &[left(&[(1, ONE)]), left(&[(2, ONE)]), left(&[(0, ONE), (1, ONE)])]);
    wrong("a circle behind others", &[left(&[(1, ONE)]), left(&[(2, ONE)]), left(&[(3, ONE)]), left(&[(2, ONE)])]);
    wrong("a chain of seven", &(0..7).map(|i| if i == 6 { left(&[]) } else { left(&[(i + 1, ONE)]) }).collect::<Vec<_>>());
    wrong("text", &[left(&[(1, ONE)]), (column::TEXT, text)]);
    wrong("one value", &[left(&[(1, ONE)]), (column::CONST, one)]);
    for slot in [2, 3, 1000, u32::MAX as u64, u64::MAX] { wrong("nowhere", &[left(&[(slot, ONE)]), left(&[])]) }
    for b in [74, 75, 128, 255] { wrong("a power that does not exist", &[left(&[(1, b)]), left(&[])]) }
    wrong("no terms", &[(column::NUMBER + 5, vec![0, 0, 0, 1]), left(&[])]); wrong("four terms", &[left(&[(1, ONE); 4]), left(&[])]);
    // every power, numbers that overflow: any text, but no crash
    for b in 0..74 { let mut c = left(&[(1, b)]); let n = c.1.len(); c.1[n - 1] = 255; let mut d = vec![0, 0]; column::planes(&mut d, &(0..ROWS as u64).map(|x| u64::MAX - x * 3).collect::<Vec<_>>()); let v = made(&[c, (column::NUMBER, d)]); let _ = decode(st, &v, 1000, &mut s); let _ = by_columns(st, &v); }
}
/// Damage inside the streams: both ways of reading give an error, or both the same text.
#[test] fn damaged() { for st in BOTH {
    let mut s = Scratch::default(); let mut r = Rng(5); let (mut fine, mut failed) = (0, 0);
    for (n, rounds) in [(300, 1500), (1500, 300)] {
        let t = table(n, n); let v = encode(st, t.as_bytes(), &mut s); assert!(opened(st, &v, n as usize).0 > 2);
        for _ in 0..rounds {
            let mut q = v.clone(); for _ in 0..1 + r.below(3) { let k = r.below(q.len() as u64) as usize; let l = q[k].len() as u64; if l == 0 { continue } let i = if r.below(3) == 0 { r.below(l.min(24)) } else { r.below(l) } as usize; q[k][i] = if r.below(2) == 0 { [0, 1, 36, 127, 255][r.below(5) as usize] } else { r.below(256) as u8 } }
            match (decode(st, &q, t.len(), &mut s), by_columns(st, &q)) { (Ok(a), Ok(b)) => { fine += 1; assert!(a == b) } (Ok(_), Err(e)) => panic!("only by columns: {e}"), _ => failed += 1 }
        }
    }
    assert!(fine > 100 && failed > 100, "{fine} {failed}");
} }

struct Dir(PathBuf);
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn run(d: &Dir, a: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_glass")).args(a).current_dir(&d.0).output().unwrap(); let e = String::from_utf8_lossy(&o.stderr);
    assert!(matches!(o.status.code(), Some(0 | 1)) && !e.contains("error["), "{a:?} {e}"); String::from_utf8(o.stdout).unwrap()
}
#[test] fn answers_like_text() {
    let d = Dir(Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("links-{}", std::process::id()))); let _ = fs::remove_dir_all(&d.0); fs::create_dir_all(d.0.join("s")).unwrap();
    for (f, n) in [("small.csv", 700), ("large.csv", 20_000)] { fs::write(d.0.join("s").join(f), table(n, n)).unwrap() }
    run(&d, &["pack", "s"]); run(&d, &["verify", "s.glass", "s"]); let mut found = 0;
    for f in ["small.csv", "large.csv"] {
        let text = fs::read_to_string(d.0.join("s").join(f)).unwrap(); let rows: Vec<Vec<&str>> = text.lines().skip(1).map(|l| l.split(',').collect()).collect(); let names: Vec<&str> = NAMES.split(',').collect();
        for (i, c) in names.iter().enumerate() {
            let x = rows[rows.len() / 3][i]; let next = names[(i + 5) % names.len()];
            for w in [format!("{c} > {x}"), format!("{c} = {x}"), format!("{c} <= '{x}' and {next} is not null")] {
                let q = ["query", "s.glass", f, "--where", &w, "--select", &format!("{next},{c}"), "--all"]; let a = run(&d, &q); found += a.lines().count(); assert!(a == run(&d, &[&q[..], &["--plain"]].concat()), "{f} {w}");
            }
            let x = x.trim_start_matches('-'); let q = ["grep", x, "s.glass", f, "--all"]; assert!(run(&d, &q) == run(&d, &[&q[..], &["--plain"]].concat()), "{f} {x}");
        }
        assert_eq!(run(&d, &["cat", "s.glass", f]), text);
    }
    assert!(found > 50_000, "{found}");
}
