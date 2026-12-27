//! Finds long repeats and takes them out, so that sorting and coding do not see them.

/// Shortest repeat taken out. Shorter ones cost more in the list than they save.
const MIN: usize = 1024;
/// Letters compared at first.
const WINDOW: usize = 32;
/// Every 32nd place is remembered, every 31st looked up. The two have no common factor, so within 31 * 32 = 992 places
/// of a repeat, whatever its distance, one lookup meets a remembered place.
const REMEMBER: usize = 32;
const LOOK: usize = 31;

fn varint(out: &mut Vec<u8>, mut x: usize) {
    while x > 127 {
        out.push(x as u8 | 128);
        x >>= 7;
    }
    out.push(x as u8);
}

fn hash(p: &[u8], bits: u32) -> usize {
    let mut h = 0u64;
    for w in p[..WINDOW].chunks_exact(8) {
        h = (h.rotate_left(29) ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    (h >> (64 - bits)) as usize
}

/// The text without its long repeats, and the list of them; `None` if there are none.
pub fn take_out(src: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let n = src.len();
    if n < 2 * MIN {
        return None;
    }
    let bits = (n / REMEMBER).ilog2() + 1;
    let mut seen = vec![0u32; 1 << bits]; // place + 1
    let (mut text, mut list) = (Vec::new(), Vec::new());
    let mut done = 0; // everything before is written
    let mut mark = 0; // next place to remember
    let mut i = 0;
    while i + WINDOW <= n {
        while mark < i {
            seen[hash(&src[mark..], bits)] = mark as u32 + 1;
            mark += REMEMBER;
        }
        let old = seen[hash(&src[i..], bits)] as usize;
        if old != 0 && src[old - 1..old - 1 + WINDOW] == src[i..i + WINDOW] {
            let p = old - 1;
            let before = src[done..i].iter().rev().zip(src[..p].iter().rev()).take_while(|(a, b)| a == b).count();
            let after = WINDOW + same(&src[p + WINDOW..], &src[i + WINDOW..]);
            if before + after >= MIN {
                let start = i - before;
                text.extend_from_slice(&src[done..start]);
                varint(&mut list, start - done);
                varint(&mut list, before + after);
                varint(&mut list, i - p);
                done = i + after;
                i = done.next_multiple_of(LOOK);
                continue;
            }
        }
        i += LOOK;
    }
    if done == 0 {
        return None;
    }
    text.extend_from_slice(&src[done..]);
    Some((text, list))
}

/// How many bytes agree from the start.
fn same(a: &[u8], b: &[u8]) -> usize {
    let mut n = 0;
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        let d = u64::from_le_bytes(x.try_into().unwrap()) ^ u64::from_le_bytes(y.try_into().unwrap());
        if d != 0 {
            return n + d.trailing_zeros() as usize / 8;
        }
        n += 8;
    }
    n + a[n..].iter().zip(&b[n..]).take_while(|(x, y)| x == y).count()
}
