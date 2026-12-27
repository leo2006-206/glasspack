//! CRC-32 as in zip and gzip, 16 bytes at a time.
const fn tables() -> [[u32; 256]; 16] {
    let mut t = [[0u32; 256]; 16];
    let mut i = 0;
    while i < 256 {
        let mut x = i as u32;
        let mut k = 0;
        while k < 8 {
            x = if x & 1 != 0 { (x >> 1) ^ 0xEDB8_8320 } else { x >> 1 };
            k += 1;
        }
        t[0][i] = x;
        i += 1;
    }
    let mut j = 1;
    while j < 16 {
        i = 0;
        while i < 256 {
            let x = t[j - 1][i];
            t[j][i] = (x >> 8) ^ t[0][(x & 255) as usize];
            i += 1;
        }
        j += 1;
    }
    t
}
static T: [[u32; 256]; 16] = tables();

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    let mut parts = data.chunks_exact(16);
    for p in &mut parts {
        let mut x = 0;
        let first = c.to_le_bytes();
        for (i, &b) in p.iter().enumerate() {
            let b = if i < 4 { b ^ first[i] } else { b };
            x ^= T[15 - i][b as usize];
        }
        c = x;
    }
    for &b in parts.remainder() {
        c = (c >> 8) ^ T[0][((c ^ b as u32) & 255) as usize];
    }
    !c
}
