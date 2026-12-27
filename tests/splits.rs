//! How the lines of a table are split, and whether that is tried: logs that look like tables, names that are dates or numbers, tables with long lines.
//! What comes back must be the same in every case; the sizes tell which way was taken.
use glasspack::{backend::Backend, block::Worker, transform::{split::{classify, is_header}, Class, Input}};

struct Rng(u64);
impl Rng { fn below(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0.wrapping_mul(0x9E3779B97F4A7C15) >> 33) as usize % n.max(1) } }

fn packed(level: &str, class: Class, data: &[u8], starts: &[u32]) -> Vec<u8> {
    let b = Backend::parse(level).unwrap(); let mut w = Worker::new(&b).unwrap(); let (mut o, mut back) = (vec![], vec![]);
    w.pack(Input { data, breaks: &[], starts, class, sample: false }, &mut o).unwrap(); w.unpack(&o, data.len(), &mut back).unwrap(); assert!(back == data, "{level}"); o
}
fn size(level: &str, data: &[u8]) -> usize { packed(level, classify(data), data, &[0]).len() }

/// A log with `|` between its parts. `sep`: another sign there.
fn log(n: usize, sep: &str) -> Vec<u8> {
    let mut r = Rng(3); (0..n).flat_map(|i| format!("2017-12-23 22:{:02}:{:02}{sep}Step_{}{sep}3000{}{sep}upload id={} total={} rest={}\n", i / 60 % 60, i % 60, ["LSC", "SPUtils", "Ext"][r.below(3)], r.below(9000), 1000 + i, r.below(50_000), r.below(900)).into_bytes()).collect()
}
/// A log is split as a log also if it looks like a table, but for the levels that are there for speed: about as small as with a sign that no table has. A block of 1.2 MB, and one that is its own sample.
#[test] fn log_like_a_table() {
    for n in [20_000, 5_000] {
        let (bars, slashes) = (log(n, "|"), log(n, "/")); assert_eq!((classify(&bars), classify(&slashes)), (Class::Delimited(b'|'), Class::Text));
        for l in ["zstd:9", "small", "xz:6"] { let (a, b) = (size(l, &bars), size(l, &slashes)); assert!(a * 50 < b * 51, "{l}, {n} lines: {a}, with / {b}") }
        assert!(as_table("zstd:3", &packed("zstd:3", classify(&bars), &bars, &[0]), b'|'), "--fast does not look for it");
    }
}
/// Is it split as a table with these four cells? Else as a log, or not at all.
fn as_table(level: &str, packed: &[u8], sep: u8) -> bool {
    let b = Backend::parse(level).unwrap(); let mut w = Worker::new(&b).unwrap(); let Some(p) = w.open(packed).unwrap() else { return false }; let r = p.get(0).unwrap().windows(7).any(|x| x == [1, sep, 1, sep, 1, sep, 1]); r
}
/// If the lines turn out too different for a log, which the sample did not show, the block is still split as a table.
#[test] fn log_way_fails_in_full() {
    const ALL: usize = 1_500_000; let mut r = Rng(5); let d = log(20_000, "|"); let mut lines = d.split_inclusive(|&c| c == b'\n'); let mut x = vec![];
    // the four places the sample is taken from look like a log; between them every line has a shape of its own
    while x.len() < ALL { if (0..4).any(|i| (x.len() as i64 - (ALL as i64 - 65_536) / 3 * i - 32_768).abs() < 45_000) { x.extend_from_slice(lines.next().unwrap()) } else {
        let mut w = || -> String { (0..6).map(|_| (b'a' + r.below(26) as u8) as char).collect() }; x.extend(format!("{} {}|{}|7|{}\n", w(), w(), w(), w()).bytes()) } }
    for l in ["zstd:9", "small"] { assert!(!as_table(l, &packed(l, classify(&d), &d, &[0]), b'|')); assert!(as_table(l, &packed(l, classify(&x), &x, &[0]), b'|'), "{l}") }
}
/// Real tables stay tables: with words in them, and where the log way is a little smaller.
#[test] fn tables_stay() {
    let mut r = Rng(9); let mut t = b"id,name,city,ms\n".to_vec();
    for i in 0..30_000 { t.extend(format!("{i},{} {},{},{}\n", ["Ann", "Bo", "Cy", "Di"][r.below(4)], ["Ek", "Fu", "Gay"][r.below(3)], ["Rome", "Oslo", "Bern"][r.below(3)], r.below(500)).bytes()) }
    for l in ["zstd:3", "zstd:9", "small"] {
        let (a, o) = (packed(l, Class::Delimited(b','), &t, &[0]), packed(l, Class::Text, &t, &[0])); assert!(a.len() < o.len(), "{l}");
assert!(as_table(l, &a, b','), "{l}");
    }
}

fn header(line: &str, rest: &str) -> bool { is_header(Class::Delimited(b','), line.as_bytes(), rest.as_bytes()) }
#[test] fn names_of_columns() {
    // as before: words
    assert!(header("id,name", "1,x\n") && header("id,name", "") && header("\"id\",\"a b\"\r", "x,y\r\n") && header("a,b", "c,d\n"));
    // dates, numbers, missing names
    assert!(header("Province,1/22/20,1/23/20", "x,0,1\ny,2,3\nz,4,5\n")); assert!(header(",open,close", "0,1.5,x\n1,2.5,y\n")); assert!(header("2020-01-01,2020-01-02", "1,2\n")); assert!(header(",0,1,2\r", "0,5,6,7\r\n1,5,6,7\r\n"));
    assert!(header("Country,1960,1961", "Chad,1.5,2.25\nPeru,3.5,1.5\n"), "years above decimals");
    // lines with quoted commas have more cells, and are left out of it
    assert!(header("key,1/22/20,1/23/20", "\"a, b\",1,2\nx,3,4\n\"c, d\",5,6\ny,7,8\n"));
    // rows of numbers, of words that begin with a digit, a single line, and lines with another number of cells
    assert!(!header("1,2,3", "4,5,6\n7,8,9\n")); assert!(!header("1.5,2", "3.5,4\n5,6\n")); assert!(!header("3d,x", "4d,y\n")); assert!(!header("1,2", "")); assert!(!header("1/1/20,x", "4,5,6\n")); assert!(!header("2020-01-01,5", "2020-01-02,6\n2020-01-03,7\n"));
    // one odd value further down does not hide the names; one missing in the first row makes it no more than a line kept whole
    assert!(!header("1/22/20,x", "3,x\nn/a,y\n4,z\n")); assert!(header(",7", "3,8\n4,9\n"));
}
/// A table whose names are dates takes hardly more room than with words for names; before, each number column had a value that is none.
#[test] fn names_that_are_dates() {
    let mut r = Rng(11); let mut rows = vec![]; for i in 0..3_000 { rows.extend(format!("place{i}").bytes()); let mut n = 0; for _ in 0..120 { n += r.below(7); rows.extend(format!(",{n}").bytes()) } rows.push(b'\n') }
    let with = |f: &dyn Fn(usize) -> String| { let mut t = b"place".to_vec(); for i in 0..120 { t.extend(f(i).bytes()) } t.push(b'\n'); t.extend_from_slice(&rows); t };
    for l in ["zstd:3", "zstd:9", "small"] { let (words, dates) = (size(l, &with(&|i| format!(",d{i}"))), size(l, &with(&|i| format!(",{}/{}/20", i / 28 + 1, i % 28 + 1)))); assert!(dates < words + 600, "{l}: {dates}, with words {words}") }
}
/// Names of one file say nothing about the next one in the block: a file with one line, and then numbers.
#[test] fn many_files_in_a_block() {
    let (mut d, mut starts) = (vec![], vec![]); for i in 0..400 { starts.push(d.len() as u32); d.extend(if i % 3 == 0 { "1/2/20,x\n".to_string() } else { format!("a,1/{i}/20\r\nq,{i}\r\nr,{}\r\ns,7\r\n", i * 7) }.bytes()) }
    for l in ["zstd:3", "zstd:9", "small", "xz:6"] { packed(l, Class::Delimited(b','), &d, &starts); }
}

/// A total for each of 300 days in 1,500 rows: a sample of 256 KB has a row in six, too few for the columns to show what they save.
#[test] fn long_lines() {
    let mut r = Rng(13); let mut t: Vec<u8> = (0..=300).map(|i| format!("day{i}")).collect::<Vec<_>>().join(",").into_bytes(); t.push(b'\n');
    for i in 0..1_500 { t.extend(format!("place{i}").bytes()); let mut n = 0; for _ in 0..300 { n += r.below(2 + i % 5); t.extend(format!(",{n}").bytes()) } t.push(b'\n') }
    for l in ["zstd:9", "zstd:5"] { let mut o = vec![]; Backend::parse(l).unwrap().codec().unwrap().compress(&t, &mut o).unwrap(); let n = size(l, &t); assert!(n * 10 < o.len() * 9, "{l}: {n}, plain {}", o.len()) }
}
/// Long lines that columns do not make at least 2% smaller stay as they are, for that reads faster.
#[test] fn long_lines_of_noise() {
    let mut r = Rng(17); let mut t = vec![]; for _ in 0..2_000 { for i in 0..40 { if i > 0 { t.push(b';') } t.extend(format!("{:08x}{:08x}", r.below(1 << 31), r.below(1 << 31)).bytes()) } t.push(b'\n') }
    let n = size("zstd:9", &t); let mut o = vec![]; Backend::parse("zstd:9").unwrap().codec().unwrap().compress(&t, &mut o).unwrap(); assert!(n <= o.len() + 16 || n * 100 < o.len() * 98);
}
