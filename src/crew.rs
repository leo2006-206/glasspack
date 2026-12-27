//! Threads that help with one block. A block's result never depends on how many there are: the work is cut the same way for any number, and each piece goes to its own place.
use crate::{block::Worker, util::Result};

/// At most this many threads help with the columns of one block, or with its streams. For streams each needs a compressor of its own, which takes memory.
pub const COLUMNS: usize = 3;
pub const STREAMS: usize = 2;

pub trait Crew: Sync {
    /// Is there more than one thread? If not, work need not be cut up.
    fn many(&self) -> bool;
    /// Runs `own` here, and `help` on up to `most` threads that have nothing else to do, each with its own tools. All of them take pieces of the same work until none is left. Comes back when every one has ended.
    fn share(&self, most: usize, help: &(dyn Fn(&mut Worker) + Sync), own: &mut dyn FnMut()) -> Result<()>;
}
/// Nobody helps.
pub struct Alone;
impl Crew for Alone {
    fn many(&self) -> bool { false }
    fn share(&self, _: usize, _: &(dyn Fn(&mut Worker) + Sync), own: &mut dyn FnMut()) -> Result<()> { own(); Ok(()) }
}
