//! Fits what the video chip makes into the same video as our own frames.
//!
//! A player gets told once how a video is made, and some give up when that changes on
//! the way. So the frames of the chip get new headers, which go by what our own go by.
//! What comes after the header stays as it is.

use super::bits::{self, Bits, COUNTER_BITS, KEPT, USUAL_QP};
use super::{Encoder, bits::Film};

/// Reads what `Bits` writes.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn put(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0, |v, _| {
            let bit = self.bytes.get(self.at / 8)? >> (7 - self.at % 8) & 1;
            self.at += 1;
            Some(v << 1 | u32::from(bit))
        })
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.put(1)? == 1)
    }

    fn small(&mut self) -> Option<u32> {
        let mut n = 0;
        while !self.flag()? {
            n += 1;
        }
        if n > 31 { None } else { Some((1 << n) - 1 + self.put(n)?) }
    }

    fn signed(&mut self) -> Option<i32> {
        let v = self.small()? as i32;
        Some(if v & 1 == 1 { v / 2 + 1 } else { -v / 2 })
    }

    /// Whether anything follows but the end mark.
    fn has_more(&self) -> bool {
        let last = self.bytes.iter().rposition(|b| *b != 0).unwrap_or(0);
        self.at < last * 8 + 7 - self.bytes[last].trailing_zeros() as usize
    }
}

/// The content of a unit, without the bytes that keep it from looking like the start of
/// another one.
fn bare(unit: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &b in unit {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// What the headers of the chip's frames depend on.
pub struct Graft {
    counter_bits: u32,
    /// How many bits say when a frame shows, if any do.
    order_bits: Option<u32>,
    film: Film,
    usual_qp: i32,
    /// The counter of its last frame.
    last: u32,
}

impl Graft {
    /// Whether the frames of both can be in one video.
    pub fn goes_with(&self, other: &Graft) -> bool {
        self.film == other.film
    }

    /// `config` is the body of the `avcC` box that the chip wrote for a video of this size.
    /// Nothing, if its frames do not fit: then our own encoder has to do.
    pub fn new(config: &[u8], (width, height): (usize, usize)) -> Option<Graft> {
        let unit = |at: usize| {
            let n = usize::from(u16::from_be_bytes(config.get(at..at + 2)?.try_into().ok()?));
            Some((bare(config.get(at + 3..at + 2 + n)?), at + 2 + n))
        };
        if config.get(5)? & 31 != 1 {
            return None;
        }
        let (sequence, next) = unit(6)?;
        if *config.get(next)? != 1 {
            return None;
        }
        let (picture, _) = unit(next + 1)?;
        let (counter_bits, order_bits, blocks) = Graft::sequence(&sequence)?;
        // The chip makes small pictures wider than they are.
        if blocks != (width.div_ceil(16), height.div_ceil(16)) {
            return None;
        }
        let (film, usual_qp) = Graft::picture(&picture)?;
        Some(Graft { counter_bits, order_bits, film, usual_qp, last: 0 })
    }

    /// How many bits the counters have, and how many blocks there are across and down.
    fn sequence(bytes: &[u8]) -> Option<(u32, Option<u32>, (usize, usize))> {
        let mut r = Reader { bytes, at: 0 };
        let profile = r.put(8)?;
        r.put(16)?;
        r.small()?;
        if profile >= 100 {
            // Colours at half the size, 8 bits, and no special tables.
            let usual = (r.small()?, r.small()?, r.small()?, r.put(2)?) == (1, 0, 0, 0);
            if !usual {
                return None;
            }
        }
        let counter_bits = r.small()? + 4;
        let order_bits = match r.small()? {
            0 => Some(r.small()? + 4),
            2 => None,
            _ => return None,
        };
        let kept = r.small()?;
        r.flag()?;
        let blocks = (r.small()? as usize + 1, r.small()? as usize + 1);
        // Whole frames, not every other row.
        (kept <= KEPT && r.flag()?).then_some((counter_bits, order_bits, blocks))
    }

    fn picture(bytes: &[u8]) -> Option<(Film, i32)> {
        let mut r = Reader { bytes, at: 0 };
        r.small()?;
        r.small()?;
        // The arithmetic coder, no fields, no groups.
        if r.put(2)? != 0b10 || r.small()? != 0 {
            return None;
        }
        let kept = r.small()?;
        r.small()?;
        // No weights.
        if r.put(3)? != 0 {
            return None;
        }
        let usual_qp = 26 + r.signed()?;
        r.signed()?;
        let colour = r.signed()?;
        let (filter, guesses) = (r.flag()?, r.flag()?);
        if r.flag()? {
            return None;
        }
        let (mut large, mut other) = (false, colour);
        if r.has_more() {
            large = r.flag()?;
            if r.flag()? {
                return None;
            }
            other = r.signed()?;
        }
        Some((Film { kept, colours: [colour, other], filter, guesses, large }, usual_qp))
    }
}

impl Encoder {
    /// The body of the `avcC` box for a video with frames of the chip in it.
    pub fn config_with(&self, graft: &Graft) -> Vec<u8> {
        bits::config((self.size.width, self.size.height), Some(&graft.film))
    }

    /// Turns a frame of the chip into one that goes after our last one. The first one has
    /// to stand alone, and so does ours that comes after the last.
    pub fn graft(&mut self, graft: &mut Graft, frame: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(frame.len() + 16);
        let mut at = 0;
        let mut counter = None;
        while let Some(n) = frame.get(at..at + 4) {
            let n = u32::from_be_bytes(n.try_into().unwrap()) as usize;
            let unit = frame.get(at + 4..at + 4 + n)?;
            at += 4 + n;
            // Nothing else is needed: only notes to players.
            if let (kind @ (1 | 5), Some(first)) = (unit.first()? & 31, unit.first()) {
                let key = kind == 5;
                let (theirs, content) = self.slice(graft, key, first >> 5, &bare(&unit[1..]), counter)?;
                counter = Some(theirs);
                bits::unit(&mut out, *first, &content);
            }
        }
        graft.last = counter?;
        Some(out)
    }

    fn slice(
        &mut self,
        graft: &Graft,
        key: bool,
        rank: u8,
        bytes: &[u8],
        known: Option<u32>,
    ) -> Option<(u32, Vec<u8>)> {
        let mut r = Reader { bytes, at: 0 };
        let mut h = Bits::default();
        h.small(r.small()?);
        let kind = r.small()?;
        // Only frames that go by earlier ones, or by none.
        if ![0, 2].contains(&(kind % 5)) {
            return None;
        }
        h.small(kind);
        r.small()?;
        h.small(2);
        let theirs = r.put(graft.counter_bits)?;
        if known.is_none() {
            if key {
                (self.counter, self.keys) = (0, self.keys + 1);
            } else {
                let step = theirs.wrapping_sub(graft.last) % (1 << graft.counter_bits);
                self.counter = (self.counter + step) % (1 << COUNTER_BITS);
            }
        }
        h.put(self.counter, COUNTER_BITS);
        if key {
            r.small()?;
            h.small(self.keys % 2);
        }
        if let Some(n) = graft.order_bits {
            r.put(n)?;
        }
        if kind % 5 == 0 {
            let other = r.flag()?;
            h.put(u32::from(other), 1);
            if other {
                h.small(r.small()?);
            }
            // The usual order of the frames to copy from.
            if r.flag()? {
                return None;
            }
            h.put(0, 1);
        }
        if rank != 0 {
            if key {
                r.put(2)?;
                h.put(0, 2);
            } else if r.flag()? {
                return None;
            } else {
                h.put(0, 1);
            }
        }
        if kind % 5 == 0 {
            h.small(r.small()?);
        }
        h.signed(graft.usual_qp + r.signed()? - USUAL_QP);
        if graft.film.filter {
            let off = r.small()?;
            h.small(off);
            if off != 1 {
                h.signed(r.signed()?);
                h.signed(r.signed()?);
            }
        }
        h.align();
        h.bytes.extend(bytes.get(r.at.div_ceil(8)..)?);
        Some((theirs, h.bytes))
    }
}
