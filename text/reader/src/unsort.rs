//! Block sorting (Burrows-Wheeler) backwards, at up to 32 places of the text at once.

/// The most places. More of them hide the wait for memory better.
pub const LANES: usize = 32;
const PIECE: usize = 64;

/// `sorted`: the last column without the end mark, at most 2^24 - 2 bytes. `from[k]`: the row (1 to n) of the text
/// that begins at `k * step`; `from[0]` is also where the end mark was taken out.
pub fn unsort(sorted: &[u8], from: &[u32], step: usize) -> Vec<u8> {
    let n = sorted.len();
    let mut place = [0u32; 256];
    for &c in sorted {
        place[c as usize] += 1;
    }
    let mut sum = 1; // row 0 is the end mark
    for p in &mut place {
        sum += std::mem::replace(p, sum);
    }
    // For every row its first letter, and above it the row of the text that begins one letter later.
    let mut next = vec![0u32; n + 1];
    let gap = (from[0] as usize).min(n);
    let mut fill = |part: &[u8], mut row: u32| {
        for &c in part {
            let p = &mut place[c as usize];
            if let Some(x) = next.get_mut(*p as usize) {
                *x = (row << 8) | c as u32;
            }
            *p += 1;
            row += 1;
        }
    };
    fill(&sorted[..gap], 0);
    fill(&sorted[gap..], gap as u32 + 1);

    let mut out = vec![0u8; n];
    let mut at = [0u32; LANES];
    at[..from.len()].copy_from_slice(from);
    let lanes = from.len();
    let last = n - (lanes - 1) * step; // length of the last piece, 1 to step
    let mut buf = [[0u8; PIECE]; LANES];
    let mut done = 0;
    while done < step {
        // The last lane is shorter: when it is finished, go on without it.
        let live = if done < last { lanes } else { lanes - 1 };
        let mut len = PIECE.min(step - done);
        if done < last {
            len = len.min(last - done);
        }
        if live == 0 {
            break;
        }
        for i in 0..len {
            for (a, b) in at[..live].iter_mut().zip(&mut buf) {
                let x = next[*a as usize];
                b[i & (PIECE - 1)] = x as u8;
                *a = x >> 8;
            }
        }
        for (k, b) in buf[..live].iter().enumerate() {
            let o = k * step + done;
            out[o..o + len].copy_from_slice(&b[..len]);
        }
        done += len;
    }
    out
}
