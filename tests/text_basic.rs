use glasspack::text::{pack::pack, read::unpack};
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *seed >> 33
}
fn both(x: &[u8]) {
    let p = pack(x).unwrap();
    assert!(p.len() <= x.len() + 10);
    assert_eq!(unpack(&p, x.len()).map(|y| y == x), Ok(true), "length {}", x.len());
}
/// Lengths one under, at and over every limit: starting points, windows, pieces, the largest block of the level.
#[test]
fn lengths() {
    let s = &mut 1;
    let words: Vec<String> = (0..2000).map(|i| format!("w{}{} ", i, random(s) % 100)).collect();
    let mut text = String::new();
    while text.len() < (1 << 20) + 2 {
        text += &words[(random(s) % 2000 * (random(s) % 2000) / 2000) as usize];
    }
    let text = text.as_bytes();
    let limits = [16, 32, 63, 64, 127, 128, 256, 1024, 2048, 3072, 31 * 1024, 1 << 15, 1 << 16, 1 << 17, 1 << 20];
    for l in (0..70).chain(limits.into_iter().flat_map(|l| [l - 1, l, l + 1])) {
        both(&text[..l]);
        both(&vec![b'a'; l]);
        both(&(0..l).map(|i| (i % 7) as u8).collect::<Vec<_>>());
        both(&(0..l).map(|_| random(s) as u8).collect::<Vec<_>>());
    }
}
#[test]
fn kinds() {
    let s = &mut 2;
    let n = (8 << 20) + 1;
    both(&vec![b'x'; n]);
    both(&(0..n).map(|_| if random(s) & 1 == 0 { b'a' } else { b'b' }).collect::<Vec<_>>());
    for period in [2, 3, 5, 31, 33, 64, 255, 1000, 100_003] {
        let one: Vec<u8> = (0..period).map(|_| random(s) as u8).collect();
        both(&one.iter().cycle().take(n / 8).copied().collect::<Vec<_>>());
    }
    both(&(0..n).map(|_| random(s) as u8).collect::<Vec<_>>());
    both(&(0..n).map(|i| (i >> 3) as u8).collect::<Vec<_>>());
    let words: String = (0..1_000_000u64).map(|i| format!("{:x} ", i.wrapping_mul(0x9E3779B97F4A7C15) % 0xFFFFFFFB)).collect();
    both(words.as_bytes());
    let runs: Vec<u8> = (0..3000).flat_map(|_| vec![random(s) as u8; (random(s) % 5000) as usize]).collect();
    both(&runs);
}
#[test]
fn largest() {
    assert!(pack(&vec![0; glasspack::text::read::MAX_BLOCK + 1]).is_none());
    let s = &mut 3;
    both(&(0..glasspack::text::read::MAX_BLOCK).map(|_| b"etaoin shrdlu\n"[(random(s) % 14) as usize]).collect::<Vec<_>>());
}
