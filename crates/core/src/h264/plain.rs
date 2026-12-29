//! Plain codes, for frames in which hardly anything happens: "nothing changed in the
//! next 20,000 blocks" takes four bytes.

use super::bits::Bits;
use super::block::PLACE;
use super::note::*;
use super::tables::{COUNT, PARTS, RUN, ZEROS, ZEROS_COLOUR};

pub struct Plain {
    bits: Bits,
    /// Blocks since the last that had something to say.
    skipped: u32,
}

impl Plain {
    pub fn new(bits: Bits) -> Plain {
        Plain { bits, skipped: 0 }
    }

    /// Nothing to say about this many blocks.
    pub fn skip(&mut self, n: usize) {
        self.skipped += n as u32;
    }

    /// Returns whether the coarseness was said.
    pub fn block(
        &mut self,
        n: &mut Note,
        c: Option<&Choice>,
        left: Option<&Note>,
        up: Option<&Note>,
        two: bool,
        turn: i32,
    ) -> bool {
        if n.kind == Kind::Skip {
            self.skipped += 1;
            return false;
        }
        let b = &mut self.bits;
        b.small(std::mem::take(&mut self.skipped));
        let whole = n.kind == Kind::Whole;
        match n.kind {
            Kind::Copy => b.small(0),
            Kind::Split => b.small(1),
            Kind::Small => b.small(5),
            _ => {
                let way = c.map_or(0, |c| u32::from(c.way));
                b.small(6 + way + 4 * u32::from(n.colour) + if n.quarters > 0 { 12 } else { 0 });
            }
        }
        if n.copied() {
            let halves = if n.kind == Kind::Split { 2 } else { 1 };
            if two {
                (0..halves).for_each(|_| b.put(u32::from(!n.past), 1));
            }
            for off in &n.off[..halves] {
                b.signed(off.0);
                b.signed(off.1);
            }
        } else {
            if n.kind == Kind::Small {
                for (sx, sy) in PLACE {
                    let square = sy + sx / 4;
                    let (way, usual) = (n.ways[square], n.usual_way(square, left, up));
                    b.put(u32::from(way == usual), 1);
                    if way != usual {
                        b.put(u32::from(way - u8::from(way > usual)), 3);
                    }
                }
            }
            b.small(u32::from(n.colour_way));
        }
        if !whole {
            let parts = n.quarters | n.colour << 4;
            let at = PARTS.iter().position(|p| if n.copied() { p.1 } else { p.0 } == parts);
            b.small(at.expect("a known mix") as u32);
            if parts == 0 {
                return false;
            }
        }
        b.signed(turn);
        let Some(c) = c else { return true };

        // The more levels there are on the left and above, the more to expect.
        let expect = |a: Option<u8>, b: Option<u8>| match (a, b) {
            (Some(a), Some(b)) => (a + b).div_ceil(2),
            (a, b) => a.or(b).unwrap_or(0),
        };
        if whole {
            let near = expect(left.map(|l| l.counts[3]), up.map(|u| u.counts[12]));
            levels(b, &c.average, Some(near));
        }
        for (i, (sx, sy)) in PLACE.into_iter().enumerate().filter(|(i, _)| n.quarters >> (i / 4) & 1 == 1) {
            let s = sy + sx / 4;
            let beside = if sx > 0 { Some(n.counts[s - 1]) } else { left.map(|l| l.counts[s + 3]) };
            let over = if sy > 0 { Some(n.counts[s - 4]) } else { up.map(|u| u.counts[s + 12]) };
            n.counts[s] = levels(b, &c.squares[i][usize::from(whole)..], Some(expect(beside, over)));
        }
        if n.colour > 0 {
            for l in &c.colour_average {
                levels(b, l, None);
            }
        }
        if n.colour > 1 {
            for k in 0..2 {
                for s in 0..4 {
                    let own = &n.colour_counts[k];
                    let beside = if s & 1 == 1 { Some(own[s - 1]) } else { left.map(|l| l.colour_counts[k][s + 1]) };
                    let over = if s & 2 == 2 { Some(own[s - 2]) } else { up.map(|u| u.colour_counts[k][s + 2]) };
                    n.colour_counts[k][s] = levels(b, &c.colours[k][s][1..], Some(expect(beside, over)));
                }
            }
        }
        true
    }

    pub fn finish(mut self) -> Vec<u8> {
        if self.skipped > 0 {
            self.bits.small(self.skipped);
        }
        self.bits.close()
    }
}

/// Writes rounded coefficients and returns how many there are. `near` is how many to
/// expect, which only the averages of a colour do not know.
fn levels(b: &mut Bits, levels: &[i16], near: Option<u8>) -> u8 {
    let there: Vec<(usize, i16)> = levels.iter().copied().enumerate().filter(|(_, l)| *l != 0).rev().collect();
    let n = there.len();
    let ones = there.iter().take(3).take_while(|(_, l)| l.abs() == 1).count();
    let table = match near {
        Some(0..2) => 0,
        Some(2..4) => 1,
        Some(4..8) => 2,
        Some(_) => 3,
        None => 4,
    };
    let mut put = |(value, bits): (u8, u8)| b.put(u32::from(value), u32::from(bits));
    put(COUNT[table * 17 + n][ones]);
    if n == 0 {
        return 0;
    }
    there[..ones].iter().for_each(|(_, l)| put((u8::from(*l < 0), 1)));
    let mut wide = u32::from(n > 10 && ones < 3);
    for (i, (_, l)) in there.iter().enumerate().skip(ones) {
        let size = u32::from(l.unsigned_abs());
        let mut code = 2 * size - 2 + u32::from(*l < 0);
        if i == ones && ones < 3 {
            code -= 2; // it cannot be a one
        }
        let (before, rest, bits) = match wide {
            0 if code < 14 => (code, 0, 0),
            0 if code < 30 => (14, code - 14, 4),
            0 => (15, code - 30, 12),
            w if code < 15 << w => (code >> w, code & ((1 << w) - 1), w),
            w => (15, code - (15 << w), 12),
        };
        b.put(1, before + 1);
        b.put(rest, bits);
        wide = wide.max(1);
        if size > 3 << (wide - 1) && wide < 6 {
            wide += 1;
        }
    }
    let mut put = |(value, bits): (u8, u8)| b.put(u32::from(value), u32::from(bits));
    let mut zeros = there[0].0 + 1 - n;
    if n < levels.len() {
        put(if near.is_none() { ZEROS_COLOUR[n][zeros] } else { ZEROS[n][zeros] });
    }
    for pair in there.windows(2) {
        if zeros == 0 {
            break;
        }
        let run = pair[0].0 - pair[1].0 - 1;
        put(RUN[zeros.min(7)][run]);
        zeros -= run;
    }
    n as u8
}
