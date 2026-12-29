//! A stretch of rows of a frame, which can be written and read without the others.

use super::bits::{Bits, COUNTER_BITS, USUAL_QP};
use super::block::*;
use super::cabac::Coder;
use super::guess::SHOWS;
use super::motion::{self, Match, SLACK, spread};
use super::note::*;
use super::past::Past;
use super::plain::Plain;
use super::scene::{Change, Picture, Size};
use super::smooth::{Edge, SMOOTH};
use std::collections::VecDeque;

/// What to do with a frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Make it stand alone.
    Key,
    /// Write what changed.
    Change,
    /// Nothing changed: make what is still rough sharp.
    Sharpen,
}

/// What has not changed for this many frames gets sharp.
pub const SETTLED: u8 = 6;

/// Colours have half the pixels, so half of the moves end up between two of them. From
/// here on, how coarse they are counts how often that happened.
const BLURRED: u8 = 52;
/// After that many times, the colours of a block get corrected, even on the move.
const OFTEN: u8 = 16;

/// How coarse a block counts where something that moves meets something that stands still.
/// What is wrong there would go on with what moves, so it gets another look.
const LOOSE: u8 = 51;

/// How many levels too bright or too dark a block may get on the move.
const FADES: i32 = 3;
/// An error is worth a correction if it weighs as much as this many bits.
const WORTH: f32 = 8.0;
/// How coarse blocks of one single colour may be. Next to each other, even slight errors
/// show there, as patches. Once one is right, those around it are for free.
const EVEN: i32 = 24;

/// How much of an error one bit is worth.
fn weight(qp: i32) -> f32 {
    0.85 * 2f32.powf((qp - 12) as f32 / 3.0)
}

/// How coarse a block is that got a good look.
fn fine(even: bool, qp: i32) -> u8 {
    (if even { qp.min(EVEN) } else { qp }) as u8
}

/// All that the slices of a frame share.
pub struct Frame<'a> {
    pub now: &'a Picture<'a>,
    /// The frame before, and what is different now.
    pub before: Option<&'a Picture<'a>>,
    pub change: Option<&'a Change>,
    pub moves: &'a [(i32, i32)],
    /// For each block, how coarse it was.
    pub was: &'a [[u8; 2]],
    pub past: &'a Past,
    pub how: How,
    /// Whether so little happens that plain codes are shorter: the arithmetic coder
    /// spends a sliver of a bit on every block that stands still.
    pub quiet: bool,
    /// Whether the last frame was written anew just as much as this one.
    pub restless: bool,
    /// Tells the player to keep the last frame in mind.
    pub remember: bool,
    pub sharp: i32,
    pub rough: i32,
    pub photo: i32,
    pub size: Size,
}

impl Frame<'_> {
    pub fn block(&self, x: usize, y: usize) -> Block {
        let mut b = Block::EMPTY;
        let (w, h) = (self.size.width, self.size.height);
        if x * 16 + 16 <= w && y * 16 + 16 <= h {
            for i in 0..16 {
                b.y[i * 16..][..16].copy_from_slice(&self.now.y[(y * 16 + i) * self.now.y_row + x * 16..][..16]);
            }
            for i in 0..8 {
                let row = &self.now.c[(y * 8 + i) * self.now.c_row + x * 16..][..16];
                for k in 0..8 {
                    (b.c[0][i * 8 + k], b.c[1][i * 8 + k]) = (row[k * 2], row[k * 2 + 1]);
                }
            }
        } else {
            // Past the edge, the last pixels go on.
            for (i, p) in b.y.iter_mut().enumerate() {
                let (u, v) = ((x * 16 + i % 16).min(w - 1), (y * 16 + i / 16).min(h - 1));
                *p = self.now.y[v * self.now.y_row + u];
            }
            for i in 0..64 {
                let (u, v) = ((x * 8 + i % 8).min(w / 2 - 1), (y * 8 + i / 8).min(h / 2 - 1));
                let at = v * self.now.c_row + u * 2;
                (b.c[0][i], b.c[1][i]) = (self.now.c[at], self.now.c[at + 1]);
            }
        }
        b
    }

    /// Whether a block that lies all on screen is of one single colour.
    fn is_even(&self, (x, y): (usize, usize)) -> bool {
        let mut ends = [[255u8, 0u8]; 3];
        // Most blocks that are not show it in their first rows.
        for i in 0..8 {
            let mut see = |k: usize, v: u8| ends[k] = [ends[k][0].min(v), ends[k][1].max(v)];
            for j in 0..2 {
                let row = motion::sixteen(self.now, x * 16, y * 16 + i * 2 + j);
                row.iter().for_each(|v| see(0, *v));
            }
            let row = &self.now.c[(y * 8 + i) * self.now.c_row + x * 16..][..16];
            row.iter().enumerate().for_each(|(k, v)| see(1 + k % 2, *v));
            if ends.iter().any(|[low, high]| high - low > SLACK) {
                return false;
            }
        }
        true
    }

    /// The rows of a block that show just what was at another place before.
    fn rows(&self, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> u16 {
        let Some(before) = self.before else { return 0 };
        let (u, v) = ((x * 16) as i32 + dx, (y * 16) as i32 + dy);
        let (wide, high) = (self.size.width as i32, self.size.height as i32);
        if (x * 16 + 16) as i32 > wide || !(0..=wide - 16).contains(&u) {
            return 0;
        }
        (0..16).fold(0, |rows, i| {
            let (a, b) = (y * 16 + i as usize, v + i);
            // Past the lower edge nobody looks.
            let same = a >= high as usize
                || ((0..high).contains(&b)
                    && motion::same(
                        motion::sixteen(self.now, x * 16, a),
                        motion::sixteen(before, u as usize, b as usize),
                    ));
            rows | u16::from(same) << i
        })
    }

    /// Whether the block shows just what was at another place before.
    fn moved(&self, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> Match {
        let Some(before) = self.before else { return Match::No };
        if self.moves.first() == Some(&(dx, dy)) {
            return self.change.map_or(Match::No, |c| c.follows[y * self.size.across + x]);
        }
        let (u, v) = ((x * 16) as i32 + dx, (y * 16) as i32 + dy);
        let fits = x * 16 + 16 <= self.size.width
            && y * 16 + 16 <= self.size.height
            && (0..=self.size.width as i32 - 16).contains(&u)
            && (0..=self.size.height as i32 - 16).contains(&v);
        if fits { motion::alike(self.now, before, (x * 16, y * 16), (u as usize, v as usize)) } else { Match::No }
    }

    /// Whether the block shows the same as in the frame before.
    fn is_still(&self, b: usize) -> bool {
        self.change.is_none_or(|c| !c.changed[b])
    }

    pub fn key(&self) -> bool {
        self.how == How::Key
    }
}

/// A row of blocks: brightness, and pairs of colours.
pub struct Row {
    pub y: Vec<u8>,
    pub c: Vec<u8>,
}

/// New pixels go right over the old ones. This keeps old ones that are still needed.
pub struct Old {
    /// How many rows of blocks above the one at hand things may come from. If they only
    /// come from below, those are all still there, and none need to be kept.
    pub keep: Option<usize>,
    /// The number of the first row in `behind`.
    pub first: usize,
    pub behind: VecDeque<Row>,
    /// What the next slice is about to write over.
    pub ahead: Vec<Row>,
}

/// A stretch of rows, which can be written and read without the others.
pub struct Slice<'a> {
    pub f: &'a Frame<'a>,
    pub coder: Coder,
    pub plain: Plain,
    row: usize,
    pub y: &'a mut [u8],
    pub c: &'a mut [u8],
    rough: &'a mut [[u8; 2]],
    busy: &'a mut [u8],
    old: Old,
    pub above: Vec<Note>,
    /// Whether nothing happened in the row above.
    calm: bool,
    pub left: Note,
    corner: Note,
    /// Where the block at hand is expected to come from.
    pub guess: (i32, i32),
    /// The first block in this row whose pixels are not there yet, and where it and
    /// those after it come from.
    waiting: (usize, (i32, i32)),
    /// How coarse the block at hand gets, and how that weighs bits against errors.
    pub qp: i32,
    pub weight: f32,
    /// Whether the block at hand is all one colour.
    pub even: bool,
    /// How coarse the last block was that said so, and whether that was news.
    pub last_qp: i32,
    /// This row and the one above, for smoothing.
    pub edges: [Vec<Edge>; 2],
    /// The last rows of brightness and colours above, before they were smoothed.
    pub over: [Vec<u8>; 2],
    pub turned: bool,
    /// Where the block at hand comes from, if all it needs is better colours, and how
    /// coarse its brightness is.
    faded: Option<((i32, i32), u8)>,
    /// Room for a row of pixels on its way.
    line: Vec<u8>,
}

type Memory<'a> = (&'a mut [u8], &'a mut [u8], &'a mut [[u8; 2]], &'a mut [u8]);

impl<'a> Slice<'a> {
    pub fn new(
        f: &'a Frame<'a>,
        row: usize,
        (y, c, rough, busy): Memory<'a>,
        old: Old,
        (counter, keys): (u32, u32),
    ) -> Slice<'a> {
        let mut h = Bits::default();
        h.small((row * f.size.across) as u32);
        h.small(if f.key() { 7 } else { 5 });
        h.small(u32::from(f.quiet));
        h.put(counter, COUNTER_BITS);
        if f.key() {
            h.small(keys % 2);
            // Pictures that stand alone are the first to remember.
            h.put(0b0_1, 2);
        } else {
            let two = !f.past.just_now;
            h.put(1, 1);
            h.small(u32::from(two));
            h.put(0, 1);
            h.put(u32::from(f.remember), 1);
            if f.remember {
                // Keep the last frame, in the only place there is.
                [3, 0, 0, 0].into_iter().for_each(|v| h.small(v));
            }
            if !f.quiet {
                h.small(0);
            }
        }
        h.signed(f.sharp - USUAL_QP);
        // Smooth the edges of blocks, but not between slices.
        h.small(2);
        h.signed(SMOOTH / 2);
        h.signed(SMOOTH / 2);
        if !f.quiet {
            h.align();
        }
        Slice {
            f,
            coder: Coder::new(if f.quiet { Vec::new() } else { h.bytes.clone() }, f.key(), f.sharp),
            plain: Plain::new(h),
            row,
            y,
            c,
            rough,
            busy,
            old,
            above: vec![NOTHING; f.size.across],
            calm: true,
            left: NOTHING,
            corner: NOTHING,
            guess: (0, 0),
            waiting: (0, (0, 0)),
            qp: f.sharp,
            weight: 0.0,
            even: false,
            last_qp: f.sharp,
            edges: [vec![Edge::still(0); f.size.across], vec![Edge::still(0); f.size.across]],
            over: [vec![0; f.size.across * 16], vec![0; f.size.across * 16]],
            turned: false,
            faded: None,
            line: vec![0; f.size.across * 32],
        }
    }

    pub fn write(mut self) -> Vec<u8> {
        let (across, down) = (self.f.size.across, self.rough.len() / self.f.size.across);
        for y in 0..down {
            (self.left, self.corner) = (NOTHING, NOTHING);
            self.keep_row(y);
            let calm = self.is_calm(y);
            if calm {
                self.skip_row(y + 1 == down);
            }
            // Most rows are calm, and so is the one above. Then there is nothing to do.
            if calm && self.calm {
                continue;
            }
            self.edges.swap(0, 1);
            if self.calm && y > 0 {
                self.edges[1].fill(Edge::still(self.last_qp));
                self.keep_edge(y - 1);
            }
            self.calm = calm;
            if calm {
                self.edges[0].fill(Edge::still(self.last_qp));
                self.smooth_row(y);
                continue;
            }
            for x in 0..across {
                self.guess = self.guess(x, y, false);
                let last = y + 1 == down && x + 1 == across;
                let note = match self.quick(x, y) {
                    Some(mut note) => {
                        self.put(x, y, &mut note, None);
                        note
                    }
                    None => {
                        self.catch_up(x, y);
                        let c = self.choose(x, y);
                        let mut note = c.note;
                        self.waiting.0 = x + 1;
                        self.put(x, y, &mut note, Some(&c));
                        note
                    }
                };
                if !self.f.quiet {
                    self.coder.end(last);
                }
                self.edges[0][x] = Edge::new(&note, self.last_qp);
                self.corner.follow(&self.above[x]);
                self.above[x].follow(&note);
                self.left.follow(&note);
            }
            self.catch_up(across, y);
            self.keep_edge(y);
            self.smooth_row(y);
        }
        if self.f.quiet { self.plain.finish() } else { self.coder.finish() }
    }

    /// Keeps the lowest pixels of a row of blocks from before they get smoothed.
    fn keep_edge(&mut self, y: usize) {
        let wide = self.f.size.across * 16;
        self.over[0].copy_from_slice(&self.y[(y * 16 + 15) * wide..][..wide]);
        self.over[1].copy_from_slice(&self.c[(y * 8 + 7) * wide..][..wide]);
    }

    /// Smoothing may have changed a block that stands still, or the one before.
    pub fn touched(&mut self, x: usize, y: usize) {
        let across = self.f.size.across;
        for b in [Some(y * across + x), (x > 0).then(|| y * across + x - 1), (y > 0).then(|| (y - 1) * across + x)] {
            if let Some(b) = b
                && self.f.is_still(self.row * across + b)
                && self.f.how == How::Change
            {
                let least = self.f.sharp as u8 + 2;
                self.rough[b] = self.rough[b].map(|r| r.max(least));
            }
        }
    }

    /// Whether nothing at all happens in this row.
    fn is_calm(&self, y: usize) -> bool {
        let (f, across) = (self.f, self.f.size.across);
        let Some(c) = f.change else {
            return f.how == How::Sharpen
                && self.rough[y * across..][..across].iter().all(|r| i32::from(r[0].max(r[1])) <= f.sharp);
        };
        let row = self.row + y;
        !(c.pane[2]..c.pane[3]).contains(&row)
            && !c.changed[row * across..][..across].contains(&true)
            && self.busy[y * across..][..across].iter().all(|b| *b == 0)
            && self.rough[y * across..][..across].iter().all(|r| i32::from(r[0].max(r[1])) <= f.sharp)
    }

    fn skip_row(&mut self, last: bool) {
        let across = self.f.size.across;
        if self.f.quiet {
            self.plain.skip(across);
        } else {
            for x in 0..across {
                self.coder.bit(11 + usize::from(self.above[x].kind != Kind::Skip), true);
                self.coder.end(last && x + 1 == across);
            }
        }
        if !self.calm {
            self.above.fill(NOTHING);
        }
    }

    /// Settles what a block is if it stood still or moved, which most of them did. Their
    /// pixels get copied later, many at once.
    fn quick(&mut self, x: usize, y: usize) -> Option<Note> {
        let f = self.f;
        let at = (x, self.row + y);
        let b = at.1 * f.size.across + x;
        let here = y * f.size.across + x;
        if f.key() {
            return None;
        }
        let skip = self.skip(x, y, self.guess);
        let still = f.is_still(b);
        let rough = f.was[b];
        let mut from = None;
        let moved = |m| Some((m, f.moved(at, m))).filter(|(_, how)| *how != Match::No);
        let inside = f.change.is_some_and(|c| c.is_inside(b, f.size));
        if !still || inside {
            // Empty space may as well move along with what is around it. It takes bits
            // to say that something stands still while all around it moves.
            let main = f.moves.first().copied().unwrap_or(skip);
            from = [main, skip, self.left.from[0], self.above[x].from[1]]
                .into_iter()
                .take(if still { 2 } else { 4 })
                .filter(|m| *m != (0, 0))
                .find_map(moved);
            if from.is_none() && !still {
                from = f.moves.iter().skip(1).copied().find_map(moved);
            }
        }
        let from = match from {
            Some((m, how)) => {
                if how == Match::Close && self.is_off(at, m) {
                    return None;
                }
                let mut rough = self.roughest(at, m);
                // Once is enough on the move. At rest, it gets another look.
                let seen = f.sharp as u8 + 1;
                let even = i32::from(rough[0]) > EVEN && rough[0] != seen && f.is_even(at);
                if even || rough[0] == LOOSE {
                    if self.is_stained(at, m, even) {
                        return None;
                    }
                    rough = [seen, if rough[1] == LOOSE { seen } else { rough[1] }];
                } else if i32::from(rough[0]) <= EVEN && how == Match::Close {
                    rough[0] = seen;
                }
                if rough[1] > BLURRED + OFTEN {
                    if self.faded(at, m) as f32 > weight(f.sharp) * WORTH {
                        self.faded = Some((m, rough[0]));
                        return None;
                    }
                    rough[1] = BLURRED;
                }
                (self.rough[here], self.busy[here]) = (rough, 0);
                m
            }
            None if still
                && (i32::from(rough[0].max(rough[1])) <= f.sharp
                    || (f.how == How::Change && (self.busy[here] > 0 || !f.moves.is_empty()))) =>
            {
                self.busy[here] = self.busy[here].saturating_sub(1);
                // It is there already.
                self.catch_up(x, y);
                self.waiting.0 = x + 1;
                return Some(self.aim((0, 0), skip));
            }
            None => return None,
        };
        if self.waiting.1 != from {
            self.catch_up(x, y);
            self.waiting.1 = from;
        }
        Some(self.aim(from, skip))
    }

    /// Keeps old pixels that rows further down may still ask for.
    fn keep_row(&mut self, y: usize) {
        let Some(keep) = self.old.keep else { return };
        let n = self.f.size.across * 128;
        let mut row = Row { y: Vec::new(), c: Vec::new() };
        while self.old.behind.len() > keep {
            row = self.old.behind.pop_front().unwrap_or(row);
            self.old.first += 1;
        }
        row.y.clear();
        row.c.clear();
        row.y.extend_from_slice(&self.y[y * n * 2..][..n * 2]);
        row.c.extend_from_slice(&self.c[y * n..][..n]);
        self.old.behind.push_back(row);
    }

    /// A row of brightness as it was before this frame.
    fn old_y(&self, y: usize) -> &[u8] {
        let wide = self.f.size.across * 16;
        match self.old_row(y / 16) {
            Some(row) => &row.y[y % 16 * wide..][..wide],
            None => &self.y[(y - self.row * 16) * wide..][..wide],
        }
    }

    /// The same for colours.
    fn old_c(&self, y: usize) -> &[u8] {
        let wide = self.f.size.across * 16;
        match self.old_row(y / 8) {
            Some(row) => &row.c[y % 8 * wide..][..wide],
            None => &self.c[(y - self.row * 8) * wide..][..wide],
        }
    }

    fn old_row(&self, row: usize) -> Option<&Row> {
        let end = self.row + self.rough.len() / self.f.size.across;
        if row >= end { self.old.ahead.get(row - end) } else { self.old.behind.get(row.checked_sub(self.old.first)?) }
    }

    /// Copies the pixels of all blocks in this row that wait, up to this one.
    fn catch_up(&mut self, x: usize, y: usize) {
        let (first, (dx, dy)) = self.waiting;
        self.waiting.0 = x % self.f.size.across;
        if first >= x {
            return;
        }
        let wide = self.f.size.across * 16;
        let (from, n) = (first * 16, (x - first) * 16);
        let top = ((self.row + y) * 16) as i32 + dy;
        let (u, v) = ((from as i32 + dx) as usize, top as usize);
        let mut line = std::mem::take(&mut self.line);
        for i in 0..16 {
            let to = (y * 16 + i) * wide + from;
            if self.old_row((v + i) / 16).is_none() {
                let from = (v + i - self.row * 16) * wide + u;
                self.y.copy_within(from..from + n, to);
            } else {
                line[..n].copy_from_slice(&self.old_y(v + i)[u..][..n]);
                self.y[to..][..n].copy_from_slice(&line[..n]);
            }
        }
        for i in 0..8 {
            self.colour_row(&mut line[..n], (u, v), i);
            self.c[(y * 8 + i) * wide + from..][..n].copy_from_slice(&line[..n]);
        }
        self.line = line;
    }

    /// Row `i` of the colours that the player has at another place, which is on screen.
    fn colour_row(&self, to: &mut [u8], (u, v): (usize, usize), i: usize) {
        let last = self.f.size.down * 8 - 1;
        let (left, wide) = (u / 2 * 2, self.f.size.across * 16);
        let (a, b) = (self.old_c((v / 2 + i).min(last)), self.old_c((v / 2 + i + v % 2).min(last)));
        // Colours have half the pixels, so half of the moves end up between two.
        match (u & 1, v & 1) {
            (0, 0) => to.copy_from_slice(&a[left..][..to.len()]),
            (0, _) => {
                let pairs = a[left..][..to.len()].iter().zip(&b[left..][..to.len()]);
                to.iter_mut().zip(pairs).for_each(|(t, (a, b))| *t = ((u16::from(*a) + u16::from(*b) + 1) >> 1) as u8);
            }
            _ => {
                for (k, t) in to.iter_mut().enumerate() {
                    let (l, r) = (left + k, (left + k + 2).min(wide - 2 + k % 2));
                    *t = ((u16::from(a[l]) + u16::from(a[r]) + u16::from(b[l]) + u16::from(b[r]) + 2) >> 2) as u8;
                }
            }
        }
    }

    /// How wrong the colours of a block became on the way.
    fn faded(&self, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> u32 {
        let from = ((x as i32 * 16 + dx) as usize, (y as i32 * 16 + dy) as usize);
        let mut row = [0; 16];
        let wrong = (0..8).map(|i| {
            self.colour_row(&mut row, from, i);
            error(&row, &self.f.now.c[(y * 8 + i) * self.f.now.c_row + x * 16..][..16])
        });
        wrong.sum::<u32>() * SHOWS
    }

    /// What the player has at another place. Past the edge, the last pixels go on.
    fn copy(&self, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> Block {
        let (wide, high) = ((self.f.size.across * 16) as i32, (self.f.size.down * 16) as i32);
        let (u, v) = ((x * 16) as i32 + dx, (y * 16) as i32 + dy);
        let inside = u >= 0 && v >= 0 && u + 18 <= wide && v + 18 <= high;
        let mut b = Block::EMPTY;
        if inside {
            let from = (u as usize, v as usize);
            let mut row = [0; 16];
            for i in 0..16 {
                b.y[i * 16..][..16].copy_from_slice(&self.old_y(from.1 + i)[from.0..][..16]);
            }
            for i in 0..8 {
                self.colour_row(&mut row, from, i);
                for k in 0..8 {
                    (b.c[0][i * 8 + k], b.c[1][i * 8 + k]) = (row[k * 2], row[k * 2 + 1]);
                }
            }
            return b;
        }
        for i in 0..16 {
            let from = self.old_y((v + i as i32).clamp(0, high - 1) as usize);
            (0..16).for_each(|k| b.y[i * 16 + k] = from[(u + k as i32).clamp(0, wide - 1) as usize]);
        }
        let (cu, cv, across, down) = (u >> 1, v >> 1, (u & 1) as u32, (v & 1) as u32);
        let (w, h) = (wide / 2, high / 2);
        // The square and one more on the right and below, both colours side by side.
        let mut near = [[0u8; 18]; 9];
        for (i, to) in near.iter_mut().enumerate() {
            let from = self.old_c((cv + (i as i32).min(7 + down as i32)).clamp(0, h - 1) as usize);
            for k in 0..9 {
                let at = (cu + k as i32).clamp(0, w - 1) as usize * 2;
                (to[k * 2], to[k * 2 + 1]) = (from[at], from[at + 1]);
            }
        }
        for (k, c) in b.c.iter_mut().enumerate() {
            for (i, p) in c.iter_mut().enumerate() {
                let (x, y) = (i % 8 * 2 + k, i / 8);
                let [a, right, below, both] =
                    [(x, y), (x + 2, y), (x, y + 1), (x + 2, y + 1)].map(|(x, y)| u32::from(near[y][x]));
                *p = ((a * (2 - across) * (2 - down)
                    + right * across * (2 - down)
                    + below * (2 - across) * down
                    + both * across * down
                    + 2)
                    >> 2) as u8;
            }
        }
        b
    }

    fn choose(&mut self, x: usize, y: usize) -> Choice {
        let (f, at) = (self.f, (x, self.row + y));
        let b = at.1 * f.size.across + x;
        if f.key() {
            let now = f.block(at.0, at.1);
            self.set_qp(&now, f.sharp);
            let c = self.fresh(x, y, &now);
            self.store(x, y, &c.pixels, [fine(self.even, f.sharp); 2]);
            self.busy[y * f.size.across + x] = 0;
            return c;
        }
        let skip = self.skip(x, y, self.guess);
        if let Some((from, luma)) = self.faded.take() {
            let now = f.block(at.0, at.1);
            self.set_qp(&now, f.sharp);
            let mut c = Choice::new(Kind::Copy);
            (c.note, c.pixels) = (self.aim(from, skip), self.copy(at, from));
            if self.faded(at, from) as f32 > self.weight * WORTH {
                c = self.corrected(&c, &now, false);
            }
            self.store(x, y, &c.pixels, [luma, f.sharp as u8]);
            self.busy[y * f.size.across + x] = 0;
            return c;
        }
        let still = f.is_still(b);
        let rough = f.was[b];
        if !still && let Some(c) = self.edge(x, y, skip) {
            return c;
        }
        let now = f.block(at.0, at.1);
        // What scrolls into view stays. What changes again and again, in the same place, does not.
        self.busy[y * f.size.across + x] = 0;
        let busy = f.restless && !still && f.moves.is_empty();
        let qp = if busy { f.rough } else { f.sharp };
        self.set_qp(&now, qp);
        let seen = (f.size.height - at.1 * 16).min(16);
        // Gives up at `most`.
        let whole = |b: &Block, most: f32| {
            let (y, c) = (seen * 16, seen / 2 * 8);
            let mut sum = 0;
            for (a, b) in b.y[..y].chunks(64).zip(now.y[..y].chunks(64)) {
                sum += error(a, b);
                if sum as f32 >= most {
                    return f32::INFINITY;
                }
            }
            (sum + (error(&b.c[0][..c], &now.c[0][..c]) + error(&b.c[1][..c], &now.c[1][..c])) * SHOWS) as f32
        };
        // What is there already, or was somewhere else, costs next to nothing. Brightness
        // tells which is the closest. The first is the cheapest to say.
        let first = if still { (0, 0) } else { skip };
        let mut near = (first, self.far(at, first, &now, u32::MAX));
        let around = [(0, 0), self.left.from[0], self.above[x].from[1]];
        for m in around.iter().chain(f.moves).filter(|_| !still) {
            if *m != near.0 {
                let far = self.far(at, *m, &now, near.1);
                if far < near.1 {
                    near = (*m, far);
                }
            }
        }
        let mut best = Choice::new(Kind::Copy);
        (best.note, best.pixels) = (self.aim(near.0, skip), self.copy(at, near.0));
        best.cost = whole(&best.pixels, f32::INFINITY) + self.weight * self.fare(&best.note);
        let good = [fine(self.even, qp); 2];
        let mut kept = good;
        // Right after a frame that stands alone, that is the last frame, and players know.
        if let Some((pixels, rough)) = f.past.get(b).filter(|_| !still && !f.past.just_now) {
            let guess = self.guess(x, y, true);
            let mut c = Choice::new(Kind::Copy);
            c.note = Note { kind: Kind::Copy, past: true, off: [(-guess.0 * 4, -guess.1 * 4); 2], ..NOTHING };
            c.cost = whole(pixels, best.cost) + self.weight * (3.0 + self.fare(&c.note));
            if c.cost < best.cost {
                c.pixels = pixels.clone();
                best = c;
                kept = *rough;
            }
        }
        if best.cost > self.weight * WORTH {
            let mut goal = now.clone();
            goal.y[seen * 16..].copy_from_slice(&best.pixels.y[seen * 16..]);
            (0..2).for_each(|k| goal.c[k][seen / 2 * 8..].copy_from_slice(&best.pixels.c[k][seen / 2 * 8..]));
            // Sometimes only the colours suffered on the way.
            let sharp = still && i32::from(rough[0]) <= f.sharp;
            let better = self.corrected(&best, &goal, !sharp);
            let fresh = (!sharp).then(|| self.fresh(x, y, &now));
            let mut anew = false;
            for c in std::iter::once(better).chain(fresh) {
                if c.cost < best.cost {
                    (best, anew) = (c, true);
                }
            }
            if anew {
                kept = good;
                self.busy[y * f.size.across + x] = if still { 0 } else { SETTLED };
            }
        }
        if busy && !best.note.past {
            self.busy[y * f.size.across + x] = SETTLED;
        }
        self.store(x, y, &best.pixels, kept);
        best
    }

    /// Whether a copy from there is too bright or too dark. What moves and slowly fades at the
    /// same time looks the same from frame to frame, but the differences add up.
    fn is_off(&self, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> bool {
        let (u, v) = ((x as i32 * 16 + dx) as usize, (y as i32 * 16 + dy) as usize);
        let bright = |row: &[u8]| row.iter().map(|v| i32::from(*v)).sum::<i32>();
        let off =
            |i: usize| bright(motion::sixteen(self.f.now, x * 16, y * 16 + i)) - bright(&self.old_y(v + i)[u..][..16]);
        (2..16).step_by(4).map(off).sum::<i32>().abs() > 64 * FADES
    }

    /// Whether something is left on a copy from there that does not belong to it. It shows
    /// the most where all is of one colour.
    fn is_stained(&self, (x, y): (usize, usize), (dx, dy): (i32, i32), even: bool) -> bool {
        let (u, v) = ((x as i32 * 16 + dx) as usize, (y as i32 * 16 + dy) as usize);
        let wrong = |i| error(&self.old_y(v + i)[u..][..16], motion::sixteen(self.f.now, x * 16, y * 16 + i));
        let wrong = (0..16).map(wrong).sum::<u32>() + self.faded((x, y), (dx, dy));
        wrong as f32 > weight(i32::from(fine(even, self.f.sharp))) * WORTH
    }

    /// How wrong the brightness of a copy from there is. Gives up at `most`.
    fn far(&self, (x, y): (usize, usize), (dx, dy): (i32, i32), now: &Block, most: u32) -> u32 {
        let (u, v) = ((x * 16) as i32 + dx, (y * 16) as i32 + dy);
        let (wide, high) = ((self.f.size.across * 16) as i32, (self.f.size.down * 16) as i32);
        if u < 0 || v < 0 || u + 16 > wide || v + 16 > high {
            return u32::MAX;
        }
        let mut sum = 0;
        for i in 0..(self.f.size.height - y * 16).min(16) {
            sum += error(&self.old_y(v as usize + i)[u as usize..][..16], &now.y[i * 16..][..16]);
            if sum >= most {
                return u32::MAX;
            }
        }
        sum
    }

    /// Where a pane that scrolls meets something that stands still, one half of the block
    /// may move without the other. If that edge is not in the middle, a few rows next to it
    /// are wrong. They would move along with the pane, so they get corrected, if they show.
    fn edge(&mut self, x: usize, y: usize, skip: (i32, i32)) -> Option<Choice> {
        let at = (x, self.row + y);
        let main = *self.f.moves.first()?;
        let (stay, go) = (self.f.rows(at, (0, 0)), self.f.rows(at, main));
        // All of it moved, or there is more to it.
        if go == u16::MAX || stay | go != u16::MAX {
            return None;
        }
        // The first row is the lowest bit.
        let wrong = |upper: u16, lower: u16| ((!upper & 0xff) | (!lower & 0xff00)).count_ones();
        let ways =
            [(go, go, main, main), (stay, go, (0, 0), main), (go, stay, main, (0, 0)), (stay, stay, (0, 0), (0, 0))];
        let (_, _, upper, lower) = ways.into_iter().filter(|w| wrong(w.0, w.1) <= 4).min_by_key(|w| wrong(w.0, w.1))?;
        let mut c = Choice::new(Kind::Split);
        if upper == lower {
            c.note = self.aim(upper, skip);
        } else {
            // The upper half goes by the block above, the lower half by the one on the left.
            let first =
                if y > 0 && self.above[x].copied() && !self.above[x].past { self.above[x].from[1] } else { self.guess };
            let second = if x > 0 && self.left.copied() && !self.left.past { self.left.from[1] } else { upper };
            c.note.from = [upper, lower];
            c.note.off = [(upper, first), (lower, second)].map(|(a, b)| ((a.0 - b.0) * 4, (a.1 - b.1) * 4));
        }
        c.pixels = self.copy(at, upper);
        let half = self.copy(at, lower);
        c.pixels.y[128..].copy_from_slice(&half.y[128..]);
        (0..2).for_each(|k| c.pixels.c[k][32..].copy_from_slice(&half.c[k][32..]));
        let now = self.f.block(at.0, at.1);
        self.set_qp(&now, self.f.sharp);
        if self.cost(&c, &now, 0.0) > self.weight * WORTH {
            c = self.corrected(&c, &now, true);
        }
        self.store(x, y, &c.pixels, [LOOSE; 2]);
        Some(c)
    }

    /// Text shows every error, a photo hides them.
    fn set_qp(&mut self, b: &Block, qp: i32) {
        // Text stands on one plain colour, which one of these pixels shows. In a photo,
        // hardly two pixels are the same.
        let plain = [0, 15, 240, 255, 119, 72, 188, 56, 203]
            .into_iter()
            .any(|i: usize| b.y.iter().map(|v| u16::from(*v == b.y[i])).sum::<u16>() >= 90);
        self.even = spread(&b.y) <= SLACK && b.c.iter().all(|c| spread(c) <= SLACK);
        self.qp = if self.even { qp.min(EVEN) } else { (qp + if plain { 0 } else { self.f.photo }).min(51) };
        self.weight = weight(self.qp);
    }

    /// How coarse the pixels are that come from there.
    fn roughest(&self, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> [u8; 2] {
        let (u, v) = ((x as i32 * 16 + dx) as usize, (y as i32 * 16 + dy) as usize);
        let r = |u: usize, v: usize| self.f.was[v / 16 * self.f.size.across + u / 16];
        let four = [r(u, v), r(u + 15, v), r(u, v + 15), r(u + 15, v + 15)];
        let [luma, colour] = [0, 1].map(|i| four.iter().map(|r| r[i]).max().unwrap());
        // Colours in between two pixels got blurred, a little more each time.
        [luma, if (dx | dy) & 1 == 1 { colour.max(BLURRED) + 1 } else { colour }]
    }

    fn store(&mut self, x: usize, y: usize, b: &Block, rough: [u8; 2]) {
        let across = self.f.size.across;
        let wide = across * 16;
        for i in 0..16 {
            self.y[(y * 16 + i) * wide + x * 16..][..16].copy_from_slice(&b.y[i * 16..][..16]);
        }
        for i in 0..8 {
            let row = &mut self.c[(y * 8 + i) * wide + x * 16..][..16];
            for k in 0..8 {
                (row[k * 2], row[k * 2 + 1]) = (b.c[0][i * 8 + k], b.c[1][i * 8 + k]);
            }
        }
        self.rough[y * across + x] = rough;
    }

    /// Where a player expects a block to come from, going by those around it.
    fn guess(&self, x: usize, y: usize, past: bool) -> (i32, i32) {
        let a = (x > 0).then_some(&self.left);
        let b = (y > 0).then_some(&self.above[x]);
        let c = if y > 0 && x + 1 < self.f.size.across {
            Some(&self.above[x + 1])
        } else {
            (y > 0 && x > 0).then_some(&self.corner)
        };
        let copies = |n: Option<&Note>| n.is_some_and(|n| n.copied() && n.past == past);
        // The half that is next to this block.
        let from = |n: Option<&Note>, half: usize| n.filter(|n| n.copied()).map_or((0, 0), |n| n.from[half]);
        if b.is_none() && c.is_none() && a.is_some() {
            return from(a, 0);
        }
        match (copies(a), copies(b), copies(c)) {
            (true, false, false) => from(a, 0),
            (false, true, false) => from(b, 1),
            (false, false, true) => from(c, 1),
            _ => {
                let mid = |a: i32, b: i32, c: i32| a.max(b).min(a.min(b).max(c));
                let (a, b, c) = (from(a, 0), from(b, 1), from(c, 1));
                (mid(a.0, b.0, c.0), mid(a.1, b.1, c.1))
            }
        }
    }

    /// Where it comes from if nothing is said about it at all.
    fn skip(&self, x: usize, y: usize, guess: (i32, i32)) -> (i32, i32) {
        let stands = |n: &Note, half: usize| n.copied() && !n.past && n.from[half] == (0, 0);
        if x == 0 || y == 0 || stands(&self.left, 0) || stands(&self.above[x], 1) { (0, 0) } else { guess }
    }

    /// A copy from there, without corrections.
    fn aim(&self, from: (i32, i32), skip: (i32, i32)) -> Note {
        if from == skip {
            return Note { from: [from; 2], ..NOTHING };
        }
        let off = ((from.0 - self.guess.0) * 4, (from.1 - self.guess.1) * 4);
        Note { kind: Kind::Copy, from: [from; 2], off: [off; 2], ..NOTHING }
    }

    /// About how many bits it takes to say where a block comes from.
    pub fn fare(&self, n: &Note) -> f32 {
        let far = |v: i32| if v == 0 { 0.5 } else { 3.0 + 2.0 * (v.unsigned_abs() as f32).log2() };
        if n.kind == Kind::Skip { 0.2 } else { 2.0 + far(n.off[0].0) + far(n.off[0].1) }
    }
}
