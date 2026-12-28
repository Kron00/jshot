//! Blocks that were nowhere on screen before, and corrections of those that were.

use super::block::*;
use super::note::*;
use super::slice::Slice;

/// How much of a step, in 64ths, it takes to round up. More for guesses, whose errors
/// stay.
const GUESSED: i32 = 20;
const COPIED: i32 = 11;
/// The same for colours.
const COLOURED: i32 = 24;
/// A wrong colour shows more than a wrong brightness: it runs along with text.
pub const SHOWS: u32 = 2;

impl Slice<'_> {
    /// A copy, and what is wrong with it.
    pub fn corrected(&self, copy: &Choice, now: &Block, luma: bool) -> Choice {
        let mut c = copy.clone();
        if c.note.kind != Kind::Split {
            c.note.kind = Kind::Copy;
        }
        if !c.note.past && c.note.kind == Kind::Copy {
            c.note.off = [((c.note.from[0].0 - self.guess.0) * 4, (c.note.from[0].1 - self.guess.1) * 4); 2];
        }
        let how = Rounding { qp: self.qp, up: COPIED };
        let mut bits = 4.0 + self.fare(&c.note);
        for (n, (sx, sy)) in PLACE.into_iter().enumerate().filter(|_| luma) {
            let mut d = difference(&now.y, &c.pixels.y, sy * 16 + sx, 16);
            forward(&mut d);
            if let Some(l) = how.round(&mut d, 0) {
                bits += price(&l);
                c.squares[n] = l;
                c.note.squares |= 1 << (sy + sx / 4);
                c.note.quarters |= 1 << (n / 4);
                inverse(&mut d);
                add(&mut c.pixels.y, sy * 16 + sx, 16, &d);
            } else {
                bits += 0.3;
            }
        }
        bits += self.colours(&mut c, now);
        c.cost = self.cost(&c, now, bits);
        c
    }

    pub fn cost(&self, c: &Choice, now: &Block, bits: f32) -> f32 {
        let wrong =
            error(&c.pixels.y, &now.y) + (error(&c.pixels.c[0], &now.c[0]) + error(&c.pixels.c[1], &now.c[1])) * SHOWS;
        wrong as f32 + self.weight * bits
    }

    /// Corrects the colours of a guess. Returns about how many bits that takes.
    fn colours(&self, c: &mut Choice, now: &Block) -> f32 {
        let how = Rounding { qp: colour_qp(self.qp), up: COLOURED };
        let mut bits = 0.0;
        for k in 0..2 {
            let goals: [Square; 4] =
                std::array::from_fn(|n| difference(&now.c[k], &c.pixels.c[k], n % 2 * 4 + n / 2 * 32, 8));
            let mut parts = goals;
            parts.iter_mut().for_each(forward);
            let mut means = parts.map(|p| p[0]);
            if let Some(l) = how.round_four(&mut means) {
                bits += price(&l);
                c.colour_average[k] = l;
                c.note.colour_averages[k] = true;
                c.note.colour = c.note.colour.max(1);
            }
            for (n, mut d) in parts.into_iter().enumerate() {
                let mut even = [0; 16];
                even[0] = means[n];
                inverse(&mut even);
                if let Some(l) = how.round(&mut d, 1) {
                    d[0] = means[n];
                    inverse(&mut d);
                    let wrong = |d: &Square| d.iter().zip(&goals[n]).map(|(a, b)| (a - b).pow(2)).sum::<i32>();
                    // Whether it shows enough to be worth writing.
                    let gain = (wrong(&even) - wrong(&d)) as f32 * SHOWS as f32;
                    if gain > self.weight * (price(&l) + 1.0) {
                        bits += price(&l);
                        c.colours[k][n] = l;
                        c.note.colours[k] |= 1 << n;
                        c.note.colour = 2;
                        even = d;
                    }
                }
                add(&mut c.pixels.c[k], n % 2 * 4 + n / 2 * 32, 8, &even);
            }
        }
        bits + 1.0
    }

    /// Writes a block without any copy, guessed from the pixels right around it.
    pub fn fresh(&self, x: usize, y: usize, now: &Block) -> Choice {
        let wide = self.f.size.across * 16;
        let (left, up) = (x > 0, y > 0);
        let (px, py) = (x * 16, y * 16);
        // The row above, from the corner to four past the block, and the column on the left.
        let mut top = [0u8; 21];
        let mut side = [0u8; 16];
        if up {
            let over = &self.over[0];
            top[1..17].copy_from_slice(&over[px..px + 16]);
            if x + 1 < self.f.size.across {
                top[17..].copy_from_slice(&over[px + 16..px + 20]);
            } else {
                let last = top[16];
                top[17..].fill(last);
            }
            if left {
                top[0] = over[px - 1];
            }
        }
        if left {
            side = std::array::from_fn(|i| self.y[(py + i) * wide + px - 1]);
        }
        let mut colour = (Block::EMPTY.c, 0, f32::INFINITY);
        for way in 0..4 {
            let mut guess = Block::EMPTY.c;
            let ok = (0..2).all(|k| {
                let above = up.then(|| std::array::from_fn(|i| self.over[1][px + i * 2 + k]));
                let beside = left.then(|| std::array::from_fn(|i| self.c[(py / 2 + i) * wide + px - 2 + k]));
                let corner = (up && left).then(|| self.over[1][px - 2 + k]);
                guess_whole::<8, 64>(way, above.as_ref(), beside.as_ref(), corner).map(|g| guess[k] = g).is_some()
            });
            if ok {
                let wrong = (0..2).map(|k| error(&now.c[k], &guess[k])).sum::<u32>() as f32;
                if wrong < colour.2 {
                    colour = (guess, [2, 1, 0, 3][way as usize], wrong);
                }
            }
        }

        let sway = self.weight.sqrt();
        let mut whole = Choice::new(Kind::Whole);
        let mut least = f32::INFINITY;
        for way in 0..4 {
            let g = guess_whole::<16, 256>(
                way,
                up.then(|| top[1..17].try_into().unwrap()).as_ref(),
                left.then_some(&side),
                (up && left).then_some(top[0]),
            );
            if let Some(g) = g {
                let wrong = distance_of(&now.y, &g);
                if (wrong as f32) < least {
                    (least, whole.way, whole.pixels.y) = (wrong as f32, way, g);
                }
            }
        }
        whole.pixels.c = colour.0;
        whole.note.colour_way = colour.1;
        let guess = whole.pixels.clone();
        let how = Rounding { qp: self.qp, up: GUESSED };
        let mut bits = 5.0;
        let mut parts = PLACE.map(|(sx, sy)| difference(&now.y, &whole.pixels.y, sy * 16 + sx, 16));
        parts.iter_mut().for_each(forward);
        let mut means = [0; 16];
        PLACE.iter().zip(&parts).for_each(|((sx, sy), p)| means[sy + sx / 4] = p[0]);
        if let Some(l) = how.round_averages(&mut means) {
            bits += price(&l);
            whole.average = l;
            whole.note.averages = true;
        }
        for (n, ((sx, sy), mut d)) in PLACE.into_iter().zip(parts).enumerate() {
            if let Some(l) = how.round(&mut d, 1) {
                bits += price(&l);
                whole.squares[n] = l;
                whole.note.squares |= 1 << (sy + sx / 4);
                whole.note.quarters = 15;
            }
            d[0] = means[sy + sx / 4];
            inverse(&mut d);
            add(&mut whole.pixels.y, sy * 16 + sx, 16, &d);
        }
        let colour_bits = self.colours(&mut whole, now);
        whole.cost = self.cost(&whole, now, bits + colour_bits);
        if self.even || whole.cost < self.weight * 14.0 {
            return whole;
        }

        let mut small = Choice::new(Kind::Small);
        small.pixels.c = guess.c;
        small.note.colour_way = colour.1;
        let mut bits = 1.0;
        for (n, (sx, sy)) in PLACE.into_iter().enumerate() {
            let p = &small.pixels.y;
            let square = sy + sx / 4;
            let mut around = Around {
                corner: 0,
                above: [0; 8],
                left: std::array::from_fn(|i| if sx == 0 { side[sy + i] } else { p[(sy + i) * 16 + sx - 1] }),
                has_above: up || sy > 0,
                has_left: left || sx > 0,
                has_corner: (up || sy > 0) && (left || sx > 0),
            };
            around.corner = match (sx, sy) {
                (_, 0) => top[sx],
                (0, _) => side[sy - 1],
                _ => p[(sy - 1) * 16 + sx - 1],
            };
            let beyond = match n {
                3 | 7 | 11 | 13 | 15 => false,
                5 => x + 1 < self.f.size.across,
                _ => true,
            };
            for i in 0..if beyond { 8 } else { 4 } {
                around.above[i] = if sy == 0 { top[1 + sx + i] } else { p[(sy - 1) * 16 + sx + i] };
            }
            if !beyond {
                let last = around.above[3];
                around.above[4..].fill(last);
            }
            let usual = small.note.usual_way(square, left.then_some(&self.left), up.then(|| &self.above[x]));
            let mut goal16 = [0u8; 16];
            (0..4).for_each(|i| goal16[i * 4..][..4].copy_from_slice(&now.y[(sy + i) * 16 + sx..][..4]));
            let mut looks = (f32::INFINITY, 0, [0; 16], 0.0);
            let guesses = Guesses::new(&around);
            for way in 0..9 {
                let Some(g) = guesses.get(way) else { continue };
                let say = if way == usual { 0.5 } else { 3.7 };
                let cost = distance_of(&goal16, &g) as f32 + sway * say;
                if cost < looks.0 {
                    looks = (cost, way, g, say);
                }
            }
            // Trying more of them in full takes long and saves nothing.
            let (_, way, g, say) = looks;
            let goal = difference(&goal16, &g, 0, 4);
            let mut d = goal;
            forward(&mut d);
            let l = how.round(&mut d, 0);
            let l = self.trim(l, &mut d, &goal, how);
            bits += say + l.as_ref().map_or(0.4, |l| price(l));
            if l.is_some() {
                inverse(&mut d);
            }
            small.note.ways[square] = way;
            if let Some(l) = l {
                small.squares[n] = l;
                small.note.squares |= 1 << square;
                small.note.quarters |= 1 << (n / 4);
            }
            for i in 0..4 {
                let row = &mut small.pixels.y[(sy + i) * 16 + sx..][..4];
                (0..4).for_each(|k| row[k] = (i32::from(g[i * 4 + k]) + d[i * 4 + k]).clamp(0, 255) as u8);
            }
        }
        // The colours are the same as before.
        small.pixels.c = whole.pixels.c;
        (small.colour_average, small.colours) = (whole.colour_average, whole.colours);
        small.note.colour = whole.note.colour;
        (small.note.colours, small.note.colour_averages) = (whole.note.colours, whole.note.colour_averages);
        small.cost = self.cost(&small, now, bits + colour_bits);
        if small.cost < whole.cost { small } else { whole }
    }

    /// Leaves out the last small steps if they cost more than they show.
    fn trim(&self, l: Option<Levels>, d: &mut Square, goal: &Square, how: Rounding) -> Option<Levels> {
        let mut l = l?;
        let wrong = |d: &Square| {
            let mut p = *d;
            inverse(&mut p);
            p.iter().zip(goal).map(|(a, b)| (a - b).pow(2)).sum::<i32>() as f32
        };
        let mut cost = wrong(d) + self.weight * price(&l);
        loop {
            let last = l.iter().rposition(|v| *v != 0)?;
            if l[last].abs() > 1 {
                return Some(l);
            }
            let (mut fewer, mut e) = (l, *d);
            fewer[last] = 0;
            how.clear(&mut e, last);
            let less = wrong(&e) + self.weight * price(&fewer);
            if less >= cost {
                return Some(l);
            }
            (l, *d, cost) = (fewer, e, less);
            if l.iter().all(|v| *v == 0) {
                *d = [0; 16];
                return None;
            }
        }
    }
}
