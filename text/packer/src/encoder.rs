//! Writes yes/no answers: the other side of `text_reader::Decoder`.
use text_reader::model::Bits;

pub struct Encoder<'a> {
    out: &'a mut Vec<u8>,
    low: u64,
    range: u64,
}
impl<'a> Encoder<'a> {
    pub fn new(out: &'a mut Vec<u8>) -> Encoder<'a> {
        Encoder { out, low: 0, range: u64::MAX }
    }
    #[inline(always)]
    fn shift(&mut self) {
        self.out.extend_from_slice(&((self.low >> 32) as u32).to_be_bytes());
        self.low <<= 32;
    }
    /// Adds one to the number written so far. It never reaches the bytes before this coder's own: the sum of all
    /// parts stays below the first range.
    #[cold]
    fn carry(&mut self) {
        for b in self.out.iter_mut().rev() {
            *b = b.wrapping_add(1);
            if *b != 0 {
                break;
            }
        }
    }
    pub fn finish(mut self) {
        self.shift();
        self.shift();
    }
}
impl Bits for Encoder<'_> {
    #[inline(always)]
    fn bit(&mut self, p: u32, want: u32) -> u32 {
        if self.range < 1 << 32 {
            self.range <<= 32;
            self.shift();
        }
        let one = (self.range >> 16) * p as u64;
        if want != 0 {
            self.range = one;
        } else {
            let (low, over) = self.low.overflowing_add(one);
            self.low = low;
            self.range -= one;
            if over {
                self.carry();
            }
        }
        want
    }
}
