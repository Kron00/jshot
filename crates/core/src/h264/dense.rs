//! The arithmetic coder's way to write blocks, for all but quiet frames.

use super::block::*;
use super::cabac::Coder;
use super::note::*;
use super::slice::Slice;

impl Slice<'_> {
    pub fn put(&mut self, x: usize, y: usize, n: &mut Note, c: Option<&Choice>) {
        let left = (x > 0).then_some(self.left);
        let up = (y > 0).then_some(self.above[x]);
        if n.kind == Kind::Whole && !n.averages && n.squares == 0 && n.colour == 0 {
            // It is just the guess, so nothing depends on how coarse it is.
            self.qp = self.last_qp;
        }
        if self.f.quiet {
            let turn = self.qp - self.last_qp;
            if self.plain.block(n, c, left.as_ref(), up.as_ref(), !self.f.past.just_now, turn) {
                self.last_qp = self.qp;
            }
            return;
        }
        let n = &*n;
        // Most things are likely if they went that way on the left and above.
        let both = |f: &dyn Fn(&Note) -> bool| {
            usize::from(left.as_ref().is_some_and(f)) + usize::from(up.as_ref().is_some_and(f))
        };
        let each = |f: &dyn Fn(&Note) -> bool| {
            usize::from(left.as_ref().is_some_and(f)) + 2 * usize::from(up.as_ref().is_some_and(f))
        };
        let turned = std::mem::replace(&mut self.turned, false);
        let w = &mut self.coder;
        if !self.f.key() {
            w.bit(11 + both(&|n| n.kind != Kind::Skip), n.kind == Kind::Skip);
            if n.kind == Kind::Skip {
                return;
            }
            w.bit(14, !n.copied());
        }
        if n.copied() {
            let split = n.kind == Kind::Split;
            w.bit(15, split);
            w.bit(16 + usize::from(split), split);
            if !self.f.past.just_now {
                w.bit(54 + each(&|n| n.past), n.past);
                if n.past {
                    w.bit(58, false);
                }
                if split {
                    w.bit(54 + usize::from(left.is_some_and(|l| l.past)), false);
                }
            }
            for half in 0..1 + usize::from(split) {
                let beside = left.map_or((0, 0), |l| l.off[half]);
                let over = if half == 1 { n.off[0] } else { up.map_or((0, 0), |u| u.off[1]) };
                let size = |a: i32, b: i32| (a.unsigned_abs() + b.unsigned_abs()) as usize;
                distance(w, 40, size(beside.0, over.0), n.off[half].0);
                distance(w, 47, size(beside.1, over.1), n.off[half].1);
            }
        } else {
            let whole = n.kind == Kind::Whole;
            w.bit(if self.f.key() { 3 + both(&|n| n.kind != Kind::Small) } else { 17 }, whole);
            if whole {
                w.end(false);
                let [luma, colour, more, way, way2] =
                    if self.f.key() { [6, 7, 8, 9, 10] } else { [18, 19, 19, 20, 20] };
                w.bit(luma, n.quarters != 0);
                w.bit(colour, n.colour != 0);
                if n.colour != 0 {
                    w.bit(more, n.colour == 2);
                }
                let c = c.expect("a whole block");
                w.bit(way, c.way & 2 != 0);
                w.bit(way2, c.way & 1 != 0);
            } else {
                for (sx, sy) in PLACE {
                    let square = sy + sx / 4;
                    let (way, usual) = (n.ways[square], n.usual_way(square, left.as_ref(), up.as_ref()));
                    w.bit(68, way == usual);
                    if way != usual {
                        let rest = way - u8::from(way > usual);
                        (0..3).for_each(|i| w.bit(69, rest >> i & 1 == 1));
                    }
                }
            }
            w.bit(64 + both(&|n| n.colour_way != 0), n.colour_way != 0);
            if n.colour_way != 0 {
                w.bit(67, n.colour_way > 1);
                if n.colour_way > 1 {
                    w.bit(67, n.colour_way > 2);
                }
            }
        }
        if n.kind != Kind::Whole {
            for q in 0..4 {
                let none = |n: &Note, q: usize| n.quarters >> q & 1 == 0;
                let a = if q & 1 == 1 { none(n, q - 1) } else { left.is_some_and(|l| none(&l, q + 1)) };
                let b = if q & 2 == 2 { none(n, q - 2) } else { up.is_some_and(|u| none(&u, q + 2)) };
                w.bit(73 + usize::from(a) + 2 * usize::from(b), !none(n, q));
            }
            w.bit(77 + each(&|n| n.colour != 0), n.colour != 0);
            if n.colour != 0 {
                w.bit(81 + each(&|n| n.colour == 2), n.colour == 2);
            }
            if n.quarters == 0 && n.colour == 0 {
                return;
            }
        }
        let c = c.expect("corrections");
        let turn = self.qp - self.last_qp;
        let steps = if turn > 0 { 2 * turn - 1 } else { -2 * turn };
        w.bit(60 + usize::from(turned), steps > 0);
        for i in 1..=steps {
            w.bit(if i == 1 { 62 } else { 63 }, i < steps);
        }
        (self.last_qp, self.turned) = (self.qp, turn != 0);

        let alone = matches!(n.kind, Kind::Small | Kind::Whole);
        // At the edge of the picture, blocks without a copy count on corrections.
        let near =
            |a: Option<bool>, b: Option<bool>| usize::from(a.unwrap_or(alone)) + 2 * usize::from(b.unwrap_or(alone));
        if n.kind == Kind::Whole {
            levels(w, 0, near(left.map(|l| l.averages), up.map(|u| u.averages)), &c.average);
        }
        for (i, (sx, sy)) in PLACE.into_iter().enumerate() {
            if n.quarters >> (i / 4) & 1 == 1 {
                let s = sy + sx / 4;
                let has = |n: &Note, s: usize| n.squares >> s & 1 == 1;
                let a = if sx > 0 { Some(has(n, s - 1)) } else { left.map(|l| has(&l, s + 3)) };
                let b = if sy > 0 { Some(has(n, s - 4)) } else { up.map(|u| has(&u, s + 12)) };
                let first = usize::from(n.kind == Kind::Whole);
                levels(w, 2 - first, near(a, b), &c.squares[i][first..]);
            }
        }
        if n.colour > 0 {
            for k in 0..2 {
                let near = near(left.map(|l| l.colour_averages[k]), up.map(|u| u.colour_averages[k]));
                levels(w, 3, near, &c.colour_average[k]);
            }
        }
        if n.colour > 1 {
            for k in 0..2 {
                for (s, levels_of) in c.colours[k].iter().enumerate() {
                    let has = |n: &Note, s: usize| n.colours[k] >> s & 1 == 1;
                    let a = if s & 1 == 1 { Some(has(n, s - 1)) } else { left.map(|l| has(&l, s + 1)) };
                    let b = if s & 2 == 2 { Some(has(n, s - 2)) } else { up.map(|u| has(&u, s + 2)) };
                    levels(w, 4, near(a, b), &levels_of[1..]);
                }
            }
        }
    }
}

/// Writes how far a block's origin is from the guess, across or down.
fn distance(w: &mut Coder, base: usize, near: usize, v: i32) {
    let size = v.unsigned_abs();
    let first = match near {
        0..3 => 0,
        3..=32 => 1,
        _ => 2,
    };
    for i in 0..9 {
        w.bit(base + if i == 0 { first } else { (i + 2).min(6) as usize }, i < size);
        if i >= size {
            break;
        }
    }
    if size >= 9 {
        far(w, size - 9, 3);
    }
    if size > 0 {
        w.even(v < 0);
    }
}

/// Writes a number that may be large. The first `n` bits come cheap.
fn far(w: &mut Coder, mut v: u32, mut n: u32) {
    while v >= 1 << n {
        w.even(true);
        v -= 1 << n;
        n += 1;
    }
    w.even(false);
    (0..n).rev().for_each(|i| w.even(v >> i & 1 == 1));
}

/// Writes rounded coefficients of one of five kinds.
fn levels(w: &mut Coder, kind: usize, near: usize, levels: &[i16]) {
    let last = levels.iter().rposition(|l| *l != 0);
    w.bit(85 + kind * 4 + near, last.is_some());
    let Some(last) = last else { return };
    let place = [0, 15, 29, 44, 47][kind];
    for (i, l) in levels[..levels.len() - 1].iter().enumerate() {
        let at = place + if kind == 3 { i.min(2) } else { i };
        w.bit(105 + at, *l != 0);
        if *l != 0 {
            w.bit(166 + at, i == last);
            if i == last {
                break;
            }
        }
    }
    let base = [227, 237, 247, 257, 266][kind];
    let (mut ones, mut larger) = (0, 0);
    for l in levels[..=last].iter().rev().filter(|l| **l != 0) {
        let more = u32::from(l.unsigned_abs()) - 1;
        w.bit(base + if larger > 0 { 0 } else { (1 + ones).min(4) }, more > 0);
        if more > 0 {
            let c = base + 5 + larger.min(4 - usize::from(kind == 3));
            (1..more.min(14)).for_each(|_| w.bit(c, true));
            if more < 14 {
                w.bit(c, false);
            } else {
                far(w, more - 14, 0);
            }
            larger += 1;
        } else {
            ones += 1;
        }
        w.even(*l < 0);
    }
}
