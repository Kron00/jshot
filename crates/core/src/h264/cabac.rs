//! The arithmetic coder of H.264: it turns decisions into bits, and spends less
//! than one on those it saw coming.

use super::tables::{AFTER_UNLIKELY, KEY, NEXT, RANGE};

pub struct Coder {
    pub bytes: Vec<u8>,
    /// How likely the next bit of each kind is: a state from 0 to 62, and in the
    /// lowest bit which one is likely.
    contexts: [u8; 460],
    low: u32,
    range: u32,
    /// Bits of `low` that are still free.
    left: i32,
    /// Bytes that wait to learn whether a carry comes. All but the first are 0xff.
    waiting: u32,
    first: u8,
}

impl Coder {
    /// Goes on after `bytes`, which must be whole.
    pub fn new(bytes: Vec<u8>, key: bool, qp: i32) -> Coder {
        let start = if key { &KEY } else { &NEXT };
        let contexts = std::array::from_fn(|i| {
            let (m, n) = (i32::from(start[i].0), i32::from(start[i].1));
            let s = (((m * qp) >> 4) + n).clamp(1, 126);
            (if s <= 63 { (63 - s) << 1 } else { (s - 64) << 1 | 1 }) as u8
        });
        Coder { bytes, contexts, low: 0, range: 510, left: 23, waiting: 0, first: 0xff }
    }

    pub fn bit(&mut self, context: usize, bit: bool) {
        let c = self.contexts[context];
        let (state, likely) = (usize::from(c >> 1), c & 1 == 1);
        let unlikely = u32::from(RANGE[state][(self.range >> 6 & 3) as usize]);
        self.range -= unlikely;
        let shift = if bit == likely {
            self.contexts[context] = (state.min(61) as u8 + 1) << 1 | c & 1;
            i32::from(self.range < 256)
        } else {
            self.contexts[context] = AFTER_UNLIKELY[state] << 1 | (c & 1 ^ u8::from(state == 0));
            self.low += self.range;
            self.range = unlikely;
            unlikely.leading_zeros() as i32 - 23
        };
        self.shift(shift);
    }

    /// A bit that is as likely 0 as 1.
    pub fn even(&mut self, bit: bool) {
        self.low <<= 1;
        if bit {
            self.low += self.range;
        }
        self.left -= 1;
        self.flush();
    }

    /// The bit that says whether this was the last block.
    pub fn end(&mut self, bit: bool) {
        self.range -= 2;
        if bit {
            self.low += self.range;
            self.range = 2;
            self.shift(7);
        } else {
            self.shift(i32::from(self.range < 256));
        }
    }

    fn shift(&mut self, by: i32) {
        self.low <<= by;
        self.range <<= by;
        self.left -= by;
        self.flush();
    }

    fn flush(&mut self) {
        if self.left >= 12 {
            return;
        }
        let byte = self.low >> (24 - self.left);
        self.left += 8;
        self.low &= u32::MAX >> self.left;
        if byte == 0xff {
            self.waiting += 1;
        } else {
            self.settle(byte >> 8);
            self.first = byte as u8;
            self.waiting = 1;
        }
    }

    /// Writes what waited for a carry.
    fn settle(&mut self, carry: u32) {
        if self.waiting > 0 {
            self.bytes.push((u32::from(self.first) + carry) as u8);
            self.bytes.extend((1..self.waiting).map(|_| (0xff + carry) as u8));
        }
    }

    /// Call after `end(true)`.
    pub fn finish(mut self) -> Vec<u8> {
        let carry = self.low >> (32 - self.left);
        self.settle(carry);
        self.low &= u32::MAX >> self.left;
        // What is left, a one, and zeros until the byte is full.
        let n = 24 - self.left;
        let rest = ((self.low >> 8) << 1 | 1) << (31 - n);
        self.bytes.extend(&rest.to_be_bytes()[..(n as usize + 1).div_ceil(8)]);
        self.bytes
    }
}
