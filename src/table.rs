//! Where each chunk was first stored. Fixed size: when a bucket is full, its oldest entry goes.
//! What it keeps depends only on the data and the table size, never on the number of threads.
const WAYS: usize = 4;
type Entry = [u64; 3]; // 120 bits of the hash, then 22 bits of block, 24 of offset, 24 of row
/// Where a chunk starts: `row` = lines of the block before it, `mid` = not at the start of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place { pub block: u32, pub off: u32, pub row: u32, pub mid: bool }
const LOW: u64 = 0xff; // of the second half: bit 0 marks an entry in use, bit 1 is `mid`, bits 2-7 are the block's highest bits
pub const ENTRY: usize = std::mem::size_of::<Entry>();

pub struct Table { e: Vec<Entry>, buckets: u64 }
impl Table {
    /// Bytes for a table that keeps nearly all of `chunks`.
    pub fn bytes_for(chunks: u64) -> usize { ((chunks + chunks / 2) as usize).max(1024) * ENTRY }
    pub fn new(bytes: usize) -> Self {
        let b = (bytes / ENTRY / WAYS).max(1);
        Table { e: vec![[0; 3]; b * WAYS], buckets: b as u64 }
    }
    fn slot(&mut self, h: u128) -> (&mut [Entry], [u64; 2]) {
        let (a, b) = (h as u64, (h >> 64) as u64 & !LOW);
        let i = ((a as u128 * self.buckets as u128) >> 64) as usize * WAYS;
        (&mut self.e[i..i + WAYS], [a, b])
    }
    pub fn get(&mut self, h: u128) -> Option<Place> {
        let (s, k) = self.slot(h);
        s.iter().find(|e| e[0] == k[0] && e[1] & !LOW == k[1] && e[1] & 1 == 1)
            .map(|e| Place { block: ((e[1] & LOW) >> 2 << 16 | e[2] >> 48) as u32, off: (e[2] >> 24) as u32 & 0xff_ffff, row: e[2] as u32 & 0xff_ffff, mid: e[1] & 2 != 0 })
    }
    pub fn put(&mut self, h: u128, p: Place) {
        if p.block >> 22 != 0 { return } // beyond 16 TiB: no longer remembered
        let (s, k) = self.slot(h);
        let v = [k[0], k[1] | (p.block as u64 >> 16) << 2 | (p.mid as u64) << 1 | 1, (p.block as u64 & 0xffff) << 48 | (p.off as u64) << 24 | p.row as u64];
        let i = s.iter().position(|e| (e[0] == k[0] && e[1] & !LOW == k[1]) || e[1] & 1 == 0)
            .unwrap_or_else(|| (0..WAYS).min_by_key(|&i| ((s[i][1] & LOW) >> 2, s[i][2])).unwrap());
        s[i] = v;
    }
}
