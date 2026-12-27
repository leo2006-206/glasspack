//! A transformed block seen as columns: lines, their skeletons, and values that are only unpacked when asked for.
use crate::{block::Parts, transform::{column::{self, Reader}, ids::Table, letters, link, lines::{ColHead, Data, Head}, share, MAX_BLOCK}, util::*};
use std::{borrow::Cow, cell::OnceCell};

/// `skel[i]`: skeleton number of line `i`, 0 = kept whole. `row[i]`: which of that skeleton's lines it is.
/// `letters`: columns, fixed texts and whole lines have letters instead of codes, and these have capitals or not. `line` and `value` give what was packed.
pub struct View<'p> { pub letters: Option<bool>, stream: Box<dyn Fn(usize) -> Result<&'p [u8]> + 'p>, pub h: Head<'p>, pub skel: Vec<u32>, pub row: Vec<u32>, whole_at: OnceCell<Vec<u32>>, table: OnceCell<Table<'p>>, places: OnceCell<Places> }
/// Where values stand in the columns of the block. `rows[at[c]..]`: for each row of column `c`, if its values are there. `marks[whole[n]..whole[n + 1]]`: for the marks of the
/// `n`th line that was kept whole; `owner`: for each mark, that line.
struct Places { at: Vec<u32>, rows: Vec<u32>, whole: Vec<u32>, marks: Vec<u32>, owner: Vec<u32> }

impl<'p> View<'p> {
    pub fn new<'a: 'p>(parts: &'p Parts<'a>) -> Result<View<'p>> {
        let mut nums = vec![]; let h = Head::read_as(parts.get(0)?, &mut nums, parts.block, parts.content, parts.shared)?;
        let mut seen = vec![0u32; h.sk.len() + 1];
        let row = nums.iter().map(|&k| { let s = &mut seen[k as usize]; *s += 1; *s - 1 }).collect();
        let skel = nums.iter().map(|&k| k as u32).collect();
        if memchr::memchr_iter(b'\n', h.whole).count() != seen[0] as usize { return Err(corrupt("whole lines")) }
        Ok(View { letters: parts.letters, stream: Box::new(|i| parts.get(i)), h, skel, row, whole_at: OnceCell::new(), table: OnceCell::new(), places: OnceCell::new() })
    }
    /// The fixed text around the slots of skeleton `k` (from 1).
    pub fn fixed(&self, k: usize) -> &[&'p [u8]] { let s = &self.h.sk[k - 1]; &self.h.parts[s.first_part..=s.first_part + s.slots] }
    pub fn rows(&self, k: usize) -> usize { self.h.sk[k - 1].rows }
    /// Column number of a slot of skeleton `k`.
    pub fn col(&self, k: usize, slot: usize) -> usize { self.h.sk[k - 1].first_col + slot }
    pub fn head(&self, c: usize) -> &ColHead<'p> { &self.h.cols[c] }
    /// The stored bytes of a column.
    pub fn bytes(&self, h: &ColHead<'p>) -> Result<&'p [u8]> { h.data.bytes(&*self.stream) }
    /// Opens the column of a slot. The columns it is linked to are opened too, and stay in `cols`.
    pub fn column(&self, k: usize, slot: usize, cols: &mut Columns<'p>) -> Result<Column<'p>> { self.open(k, slot, cols, 1) }
    /// `depth`: this column and those that wait for it. A circle would make it grow without end.
    fn open(&self, k: usize, slot: usize, cols: &mut Columns<'p>, depth: usize) -> Result<Column<'p>> {
        if depth > link::MAX_OPEN { return Err(link::too_deep()) }
        let h = self.head(self.col(k, slot)); let rows = self.rows(k); let mut terms = None; let data = self.bytes(h)?;
        if h.codec == column::SHARED {
            let g = self.group(self.col(k, slot))?; let p = self.places()?; let c = cols.group(self, g)?; let (r, from) = c.r.regroup().ok_or_else(|| corrupt("a column of the block cannot be shared"))?;
            let a = p.at[self.col(k, slot)] as usize; return Ok(Column { data, r, nums: p.rows[a..a + rows].iter().map(|&i| c.nums[from + i as usize]).collect(), at: 0, last: data })
        }
        let mut nums = vec![]; let r = Reader::open_with(h.codec, &mut Cur(data), rows, &mut nums, &mut terms, self.table()?)?;
        for t in terms.iter().flat_map(|t| t.iter()) {
            if t.slot as usize >= self.h.sk[k - 1].slots { return Err(link::no_number()) }
            let c = cols.load(self, k, t.slot as usize, depth + 1)?; if c.r.numbers().is_none() { return Err(link::no_number()) } link::put_back(&mut nums, &c.nums, t);
        }
        Ok(Column { data, r, nums, at: 0, last: data })
    }
    /// The block's table of ids.
    fn table(&self) -> Result<&Table<'p>> { if self.table.get().is_none() { let _ = self.table.set(self.h.table(&*self.stream)?); } Ok(self.table.get().unwrap()) }
    /// The column of the block in which the values of column `c` stand.
    fn group(&self, c: usize) -> Result<usize> { match self.h.cols[c].data { Data::Here(d) => Cur(d).below(self.h.shared.len().wrapping_sub(1).min(share::MOST)), _ => Err(corrupt("bad column")) } }
    /// What a search needs to know of column `c`: its own head, or that of the column of the block.
    pub fn values(&self, c: usize) -> Result<&ColHead<'p>> { let h = &self.h.cols[c]; if h.codec == column::SHARED { self.h.shared.get(self.group(c)?).map(|s| &s.1).ok_or_else(|| corrupt("no such column")) } else { Ok(h) } }
    fn places(&self) -> Result<&Places> {
        if let Some(p) = self.places.get() { return Ok(p) }
        let (mut at, mut n) = (vec![0; self.h.cols.len()], 0); let (mut first, mut of) = (vec![0u32; 2], vec![]); let mut seen = vec![0u32; self.h.shared.len()];
        for s in &self.h.sk { for c in s.first_col..s.first_col + s.slots { if self.h.cols[c].codec == column::SHARED { let g = self.group(c)?; if g >= seen.len() { return Err(corrupt("no such column")) } of.push((n, g)); at[c] = n as u32; n += s.rows } } first.push(of.len() as u32) } // of[first[k]..first[k + 1]]: where the rows of skeleton k begin in `rows`, and which column
        let mut p = Places { at, rows: vec![0; n], whole: vec![0], marks: vec![], owner: vec![] };
        for (i, &k) in self.skel.iter().enumerate() {
            if k > 0 { for &(at, g) in &of[first[k as usize] as usize..first[k as usize + 1] as usize] { p.rows[at + self.row[i] as usize] = seen[g]; seen[g] += 1 } continue }
            let mut t = self.whole(self.row[i] as usize); while let Some(m) = share::mark(t) { let (i, g) = m?; let s = seen.get_mut(g).ok_or_else(|| corrupt("no such column"))?; p.marks.push(*s); *s += 1; p.owner.push(p.whole.len() as u32 - 1); t = &t[i + 2..] } p.whole.push(p.marks.len() as u32);
        }
        if seen.iter().zip(&self.h.shared).any(|(&n, s)| n as usize != s.0) { return Err(corrupt("rows of a column of the block")) }
        Ok(self.places.get_or_init(|| p))
    }
    /// Mark `n` of all: which of the lines kept whole has it.
    pub fn owner(&self, n: usize) -> Result<u32> { self.places()?.owner.get(n).copied().ok_or_else(|| corrupt("bad mark in a line")) }
    /// Text of the `n`th line that was kept whole.
    pub fn whole(&self, n: usize) -> &'p [u8] {
        let at = self.whole_at.get_or_init(|| std::iter::once(0).chain(memchr::memchr_iter(b'\n', self.h.whole).map(|p| p as u32 + 1)).collect());
        &self.h.whole[at[n] as usize..at[n + 1] as usize - 1]
    }
    /// Lines that were kept whole and hold a value of the columns of the block for which `f` says yes: it gets the column's number, and whether its values `fit`. Which of them these are, counted among such lines.
    pub fn whole_with(&self, cols: &mut Columns<'p>, fit: &dyn Fn(&ColHead) -> bool, f: &mut dyn FnMut(&[u8]) -> bool) -> Result<Vec<u32>> {
        let mut o = vec![]; let p = self.places()?; if p.marks.is_empty() { return Ok(o) }
        let fits: Vec<bool> = self.h.shared.iter().map(|s| fit(&s.1)).collect(); if !fits.contains(&true) { return Ok(o) } let (mut n, mut b, mut t) = (0, vec![], self.h.whole);
        while let Some(m) = share::mark(t) { let (i, g) = m?; if fits[g] && o.last() != Some(&p.owner[n]) { b.clear(); cols.group(self, g)?.text(p.marks[n] as usize, &mut b)?; if f(&b) { o.push(p.owner[n]) } } n += 1; t = &t[i + 2..] }
        Ok(o)
    }
    /// A text of this block as it was packed.
    pub fn show<'t>(&self, t: &'t [u8]) -> Cow<'t, [u8]> { match self.letters { Some(upper) => { let mut o = t.to_vec(); letters::print_from(&mut o, 0, upper); o.into() } None => t.into() } }
    /// Appends line `i`, without its line end.
    pub fn line(&self, i: usize, cols: &mut Columns<'p>, o: &mut Vec<u8>) -> Result<()> { let at = o.len(); self.stored(i, cols, o)?; if let Some(upper) = self.letters { letters::print_from(o, at, upper) } Ok(()) }
    fn stored(&self, i: usize, cols: &mut Columns<'p>, o: &mut Vec<u8>) -> Result<()> {
        let k = self.skel[i] as usize; let row = self.row[i] as usize;
        if k == 0 {
            let mut t = self.whole(row); if self.h.shared.is_empty() { o.extend_from_slice(t); return Ok(()) } let mut n = 0;
            while let Some(m) = share::mark(t) { let (i, g) = m?; let p = self.places()?; o.extend_from_slice(&t[..i]); cols.group(self, g)?.text(p.marks[p.whole[row] as usize + n] as usize, o)?; n += 1; t = &t[i + 2..] }
            o.extend_from_slice(t); return Ok(())
        }
        let f = self.fixed(k); o.extend_from_slice(f[0]);
        for (s, f) in f[1..].iter().enumerate() {
            let c = self.col(k, s);
            if self.h.cols[c].codec == column::SHARED { let p = self.places()?; cols.group(self, self.group(c)?)?.text(p.rows[p.at[c] as usize + row] as usize, o)? } else { cols.get(self, k, s)?.text(row, o)? } o.extend_from_slice(f)
        }
        Ok(())
    }
}

/// Columns opened so far.
#[derive(Default)]
pub struct Columns<'p>(Vec<Option<Column<'p>>>, /** The columns of the block. */ Vec<Option<Column<'p>>>);
impl<'p> Columns<'p> {
    pub fn get(&mut self, v: &View<'p>, k: usize, slot: usize) -> Result<&mut Column<'p>> { self.load(v, k, slot, 1) }
    /// Appends the value in this row as it was packed.
    pub fn value(&mut self, v: &View<'p>, k: usize, slot: usize, row: usize, o: &mut Vec<u8>) -> Result<()> { let at = o.len(); self.get(v, k, slot)?.text(row, o)?; if let Some(upper) = v.letters { letters::print_from(o, at, upper) } Ok(()) }
    /// Column `g` of the block.
    pub fn group(&mut self, v: &View<'p>, g: usize) -> Result<&mut Column<'p>> {
        if self.1.is_empty() { self.1.resize_with(v.h.shared.len(), || None) } let (rows, h) = v.h.shared.get(g).ok_or_else(|| corrupt("no such column"))?;
        if self.1[g].is_none() { let data = v.bytes(h)?; let (mut nums, mut terms) = (vec![], None); let r = Reader::open_with(h.codec, &mut Cur(data), *rows, &mut nums, &mut terms, v.table()?)?; if terms.is_some() || r.regroup().is_none() { return Err(corrupt("a column of the block cannot be shared")) } self.1[g] = Some(Column { data, r, nums, at: 0, last: data }) }
        Ok(self.1[g].as_mut().unwrap())
    }
    fn load(&mut self, v: &View<'p>, k: usize, slot: usize, depth: usize) -> Result<&mut Column<'p>> {
        if self.0.is_empty() { self.0.resize_with(v.h.cols.len(), || None) }
        let c = v.col(k, slot); if self.0[c].is_none() { let x = v.open(k, slot, self, depth)?; self.0[c] = Some(x) }
        Ok(self.0[c].as_mut().unwrap())
    }
}

/// One open column. Values are cheapest to read in rising order.
/// `last`: text from the value that was read last on, since the same row is often asked for twice: to print it and to sort by it.
pub struct Column<'p> { data: &'p [u8], pub r: Reader<'p>, pub nums: Vec<u64>, at: usize, last: &'p [u8] }
impl Column<'_> {
    /// Appends the value in row `i`.
    pub fn text(&mut self, i: usize, o: &mut Vec<u8>) -> Result<()> {
        if let Reader::Text(t) = &mut self.r {
            if i + 1 == self.at { *t = self.last; self.at = i } else if i < self.at { *t = self.data; self.at = 0 }
            while self.at < i { let k = memchr::memchr(b'\n', t).ok_or_else(|| corrupt("text column"))?; *t = &t[k + 1..]; self.at += 1 }
            self.last = t; self.at += 1;
        }
        let cap = o.len() + MAX_BLOCK; self.r.next(i, &self.nums, cap, o)
    }
    pub fn len(&self) -> usize { match self.r { Reader::Const(_) => 1, Reader::Text(_) => column::count(self.data), _ => self.nums.len() } }
}
