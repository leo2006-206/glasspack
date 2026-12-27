//! Step 2, streams by content: used with zstd only, text has the first stream as context, and made-up or damaged blocks give an error or the same text both ways.
use glasspack::{backend::Backend, block::{Parts, Worker}, transform::{column, lines::{Content, KNOWN}, split::SLOT, Class, Input, Scratch, Step}, util::vint, view::{Columns, View}};

struct Rng(u64);
impl Rng { fn below(&mut self, n: usize) -> usize { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (self.0 >> 33) as usize % n } }
/// Text that repeats the lines kept whole, small and large numbers, a list of names.
fn log(n: usize, seed: u64) -> Vec<u8> {
    let mut r = Rng(seed); let mut s = String::new(); let words = ["reading", "the", "table", "of", "prices", "again", "from", "disk", "slowly", "because"];
    for i in 0..n {
        let say: Vec<&str> = (0..3 + r.below(9)).map(|_| words[r.below(10)]).collect();
        s += &match i % 7 { 0 => format!("{} {}\n", say.join(" "), "~".repeat(r.below(40))), 1 | 2 => format!("job {} took {} ms: \"{}\"\n", r.below(1 << 30), r.below(900), say.join("_")), _ => format!("at {} user {} did {}\n", 1_700_000_000 + i * 3 + r.below(3), ["ann", "bob", "eve"][r.below(3)], r.below(1 << 20)) };
    }
    s.into_bytes()
}
fn worker(b: &str) -> Worker { Worker::new(&Backend::parse(b).unwrap()).unwrap() }
fn packed(w: &mut Worker, b: &[u8]) -> Vec<u8> { let mut p = vec![]; w.pack(Input { data: b, breaks: &[], starts: &[], class: Class::Text, sample: false }, &mut p).unwrap(); p }
fn lines(p: &Parts) -> Result<Vec<u8>, String> {
    let v = View::new(p).map_err(|e| e.to_string())?; let mut cols = Columns::default(); let mut o = vec![];
    let ends: Vec<usize> = v.h.no_end.iter().map(|&x| x as usize).collect(); for i in 0..v.h.lines { v.line(i, &mut cols, &mut o).map_err(|e| e.to_string())?; if !ends.contains(&i) { o.push(b'\n') } } Ok(o)
}

#[test] fn only_with_a_context() {
    let t = log(20_000, 1);
    for (b, step) in [("zstd:1", 2), ("zstd:9", 2), ("zstd:19", 2), ("lz4", 1), ("xz:0", 1), ("store", 1)] {
        let mut w = worker(b); let p = packed(&mut w, &t); assert!(p[0] == 1 && [step, step + 2].contains(&p[1]), "{b}: {:?}", &p[..2]); let mut o = vec![]; w.unpack(&p, t.len(), &mut o).unwrap(); assert!(o == t);
        assert!(lines(&w.open(&p).unwrap().unwrap()).unwrap() == t, "{b}");
    }
}
/// A worker's earlier blocks must not change the next one, whatever they were.
#[test] fn same_bytes_after_other_blocks() {
    let (a, b) = (log(20_000, 2), log(3000, 3)); let mut w = worker("zstd:9"); let first = packed(&mut w, &a);
    packed(&mut w, &b); let noise: Vec<u8> = { let mut r = Rng(9); (0..300_000).map(|_| r.below(256) as u8).collect() }; packed(&mut w, &noise); let _ = w.unpack(&first[..first.len() - 9], a.len(), &mut vec![]);
    assert!(packed(&mut w, &a) == first); assert!(packed(&mut worker("zstd:9"), &b) == packed(&mut w, &b));
}
/// Damage in the packed bytes, so also in the context of the text: an error, or the same text both ways.
#[test] fn damaged_blocks() {
    let t = log(4000, 4); let mut w = worker("zstd:9"); let p = packed(&mut w, &t); assert!([2, 4].contains(&p[1])); let mut r = Rng(5); let (mut fine, mut failed) = (0, 0);
    for _ in 0..3000 {
        let mut q = p.clone(); for _ in 0..1 + r.below(3) { let i = if r.below(3) == 0 { r.below(60) } else { r.below(q.len()) }; q[i] = r.below(256) as u8 } if r.below(9) == 0 { q.truncate(r.below(p.len())) }
        let mut o = vec![]; let a = w.unpack(&q, t.len(), &mut o).map(|_| o); let b = match w.open(&q) { Ok(Some(x)) => lines(&x), Ok(None) => continue, Err(e) => Err(e.to_string()) };
        match (a, b) { (Ok(a), Ok(b)) => { fine += 1; assert!(a == b) } (Ok(_), Err(e)) => panic!("only by columns: {e}"), _ => failed += 1 }
    }
    assert!(failed > 1000, "{fine} {failed}");
}

const ROWS: usize = 40;
/// Four streams made by hand: one skeleton with these columns (codec, place, length as written), then the streams of numbers and text.
fn made(cols: &[(u8, u64, usize)], extra: &[u8], nums: &[u8], text: &[u8]) -> Vec<Vec<u8>> {
    let mut m = vec![]; vint(&mut m, ROWS as u64); vint(&mut m, 1); let sk = vec![vec![SLOT]; cols.len()].join(&b','); vint(&mut m, sk.len() as u64); vint(&mut m, ROWS as u64); m.extend_from_slice(&sk);
    column::planes(&mut m, &[1; ROWS]); vint(&mut m, 0); vint(&mut m, 0); for &(c, place, len) in cols { vint(&mut m, (c as u64) << 2 | place); if place == 1 || place == 2 { vint(&mut m, len as u64) } m.extend_from_slice(extra) }
    vec![m, nums.to_vec(), text.to_vec()]
}
#[test] fn made_up_places() {
    let mut s = Scratch::default(); let text = b"7\n".repeat(ROWS); let long = b"12345678\n".repeat(ROWS); assert!(long.len() >= KNOWN); let n = text.len();
    let mut read = |v: &[Vec<u8>], len: usize| -> Vec<Result<Vec<u8>, String>> {
        let x: Vec<&[u8]> = v.iter().map(|x| &x[..]).collect(); let mut o = vec![]; let a = Content.decode(&x, len, &mut s, &mut o).map(|_| o).map_err(|e| e.to_string());
        let mut b = vec![1, 2, 0]; vint(&mut b, v.len() as u64); for x in v { vint(&mut b, x.len() as u64); vint(&mut b, x.len() as u64) } for x in v { b.extend_from_slice(x) }
        let mut w = worker("store"); let p = w.open(&b).unwrap().unwrap(); vec![a, lines(&p)]
    };
    let t = column::TEXT; let two = b"7,7\n".repeat(ROWS); for r in read(&made(&[(t, 2, n), (t, 2, n)], &[], &[], &[&text[..], &text].concat()), two.len()) { assert!(r.unwrap() == two) }
    for r in read(&made(&[(t, 1, n)], &[], &text, &[]), n) { assert!(r.unwrap() == text) } // a kind in the other stream is odd, not wrong
    for (what, v) in [("longer than the stream", made(&[(t, 2, n + 1)], &[], &[], &text)), ("the second one is outside", made(&[(t, 2, n), (t, 2, n)], &[], &[], &text)), ("no such length", made(&[(t, 2, 1 << 40)], &[], &[], &text)),
        ("no summary", made(&[(t, 2, long.len())], &[], &[], &long)), ("no stream of its own", made(&[(t, 3, 0)], &[0, 0, 1], &[], &[])), ("no streams", made(&[(t, 2, n)], &[], &[], &text)[..1].to_vec())] {
        for r in read(&v, 400) { assert!(r.is_err(), "{what}") }
    }
}
