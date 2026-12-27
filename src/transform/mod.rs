//! Transforms: reversible steps that make a block easier to compress and to search.
//!
//! A block records its recipe: the numbered steps that built it. Rules for the numbers, for blocks and columns alike:
//! - 1-127 are for use. From the first release on their meaning never changes: a better version gets a new number.
//! - 128-255 are for experiments. Only builds with the `experimental` feature may write or read them.
pub mod clock;
pub mod column;
pub mod float;
pub mod ids;
pub mod letters;
pub mod lines;
pub mod link;
pub mod number;
pub mod share;
pub mod split;

use crate::{crew::{Alone, Crew}, util::*};

/// The usual size of a block. The backend decides (`Backend::block`), and the archive records it for each of its backends.
pub const BLOCK: usize = 4 << 20;
/// No archive has larger blocks.
pub const MAX_BLOCK: usize = 16 << 20;
/// A transform gives up (and the block is stored as it is) rather than grow beyond this.
pub const fn max_encoded(block: usize) -> usize { block + block / 4 }

/// What a file looks like; blocks hold one class only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class { Binary, Text, Json, Delimited(u8) }
pub const CLASSES: usize = 7;
impl Class {
    /// How large a block of this kind gets, of at most `most`. Files that are not text are mostly read one by one, and gain little (1 to 2%) from a longer look back.
    pub fn block(self, most: usize) -> usize { if self == Class::Binary { most / 2 } else { most } }
    pub fn id(self) -> u8 { match self {
        Class::Binary => 0, Class::Text => 1, Class::Json => 2,
        Class::Delimited(b',') => 3, Class::Delimited(b'\t') => 4, Class::Delimited(b';') => 5, Class::Delimited(_) => 6,
    } }
    pub fn from_id(i: u8) -> Result<Class> { Ok(match i {
        0 => Class::Binary, 1 => Class::Text, 2 => Class::Json,
        3 => Class::Delimited(b','), 4 => Class::Delimited(b'\t'), 5 => Class::Delimited(b';'), 6 => Class::Delimited(b'|'),
        _ => return Err(crate::format::newer(&format!("the archive has files of kind {i}"))),
    }) }
    pub fn name(self) -> &'static str { match self {
        Class::Binary => "binary", Class::Text => "text", Class::Json => "json", Class::Delimited(b'\t') => "tsv", Class::Delimited(_) => "csv",
    } }
}

/// A block before packing. `breaks` are positions where one file's piece ends without a line end,
/// so that the next file's first line is not glued to it. `starts` are positions where a delimited file begins. `sample`: this is a small part of a block, on trial; what is
/// rare here may be frequent in the whole.
#[derive(Clone, Copy)]
pub struct Input<'a> { pub data: &'a [u8], pub breaks: &'a [u32], pub starts: &'a [u32], pub class: Class, pub sample: bool }

/// Output of a step: byte streams that are compressed separately, so a query can open only what it needs.
/// `main` is the first stream; `big` holds the others back to back, ending at `ends`. A step that orders its columns by content
/// (`shared`) has two streams more, right after the first: `nums` and `text`, each for many columns, and either may be empty.
#[derive(Default)]
pub struct Streams { /** The number of the step that reads them. */ pub step: u8, /** Are there columns of ids, times or 32-bit numbers? */ pub special: bool, pub main: Vec<u8>, pub shared: bool, pub nums: Vec<u8>, pub text: Vec<u8>, pub big: Vec<u8>, pub ends: Vec<usize> }
impl Streams {
    pub fn clear(&mut self) { self.main.clear(); self.shared = false; self.special = false; self.nums.clear(); self.text.clear(); self.big.clear(); self.ends.clear() }
    pub fn len(&self) -> usize { self.main.len() + self.nums.len() + self.text.len() + self.big.len() }
    pub fn iter(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(&self.main[..]).chain([&self.nums[..], &self.text[..]].into_iter().filter(|_| self.shared)).chain(self.ends.iter().enumerate().map(|(i, &e)| &self.big[if i == 0 { 0 } else { self.ends[i - 1] }..e]))
    }
}

/// What a search needs to know to rule a column out without opening it: the kinds of characters in it (`column::CHARS`), the longest
/// value, and for numbers the range (scaled by `decimals`). Kept beside every column that is a stream of its own.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Summary { pub codec: u8, pub chars: u16, pub longest: u32, pub decimals: u8, pub min: i64, pub max: i64 }

/// One transform. `encode` returns false when the data does not suit it; `decode` appends exactly `raw_len` bytes.
pub trait Step {
    fn id(&self) -> u8;
    fn encode(&self, x: Input, s: &mut Scratch, o: &mut Streams) -> bool { self.encode_with(x, s, o, &Alone) }
    /// The same, and the same bytes, with the help of other threads.
    fn encode_with(&self, x: Input, s: &mut Scratch, o: &mut Streams, crew: &dyn Crew) -> bool;
    fn decode(&self, streams: &[&[u8]], raw_len: usize, s: &mut Scratch, out: &mut Vec<u8>) -> Result<()>;
}

/// The step to try for a class of data. `context`: the backend can use one stream as context for another (`Backend::context`).
pub fn step_for(c: Class, context: bool) -> Option<&'static dyn Step> { if c == Class::Binary { None } else if context { Some(&lines::Shared { content: true, whole: false }) } else { Some(&lines::Shared { content: false, whole: false }) } }
/// The same without columns of ids, times and 32-bit numbers, and without columns of the block.
pub fn ordinary(context: bool) -> &'static dyn Step { if context { &lines::Content } else { &lines::Lines } }
/// The step that keeps all lines whole, and only cuts out values with a look of their own.
pub fn cuts(context: bool) -> &'static dyn Step { if context { &lines::Shared { content: true, whole: true } } else { &lines::Shared { content: false, whole: true } } }

pub fn step(id: u8) -> Result<&'static dyn Step> {
    match id {
        lines::ID => Ok(&lines::Lines),
        lines::CONTENT => Ok(&lines::Content),
        lines::SHARED => Ok(&lines::Shared { content: false, whole: false }),
        lines::SHARED_CONTENT => Ok(&lines::Shared { content: true, whole: false }),
        lines::WHOLE => Ok(&lines::Shared { content: false, whole: true }),
        lines::WHOLE_CONTENT => Ok(&lines::Shared { content: true, whole: true }),
        128.. if !cfg!(feature = "experimental") => Err(Error::new("experimental", format!("the archive uses experimental step {id}"))
            .fix("read it with the experimental build that wrote it")),
        _ => Err(Error::new("newer", format!("the archive uses step {id}, which this glasspack does not know")).fix("update glasspack")),
    }
}

/// Working memory of one thread, reused from block to block. `block`: the archive's block size, from which all limits follow.
/// `stage`: columns that wait for those before them; lent by the caller, who has such a buffer lying idle meanwhile.
pub struct Scratch { pub enc: lines::EncScratch, pub nums: Vec<u64>, pub stage: Vec<u8>, pub block: usize }
impl Scratch { pub fn new(block: usize) -> Self { Scratch { enc: Default::default(), nums: vec![], stage: vec![], block } } }
impl Default for Scratch { fn default() -> Self { Self::new(BLOCK) } }
/// Upper bound on `Scratch` plus the encoded streams. The two shared streams take bytes from the others, but each may leave part of a 2 MiB page empty.
pub const fn scratch_max(block: usize) -> usize { lines::enc_max(block) + lines::max_values(block) * 8 + max_encoded(block) * 2 + (4 << 20) }
