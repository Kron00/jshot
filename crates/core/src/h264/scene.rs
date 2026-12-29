//! What happens on a screen from one frame to the next.

use super::motion::{self, Match, SLACK};

/// The pixels of a frame: brightness, and pairs of colours at half the size.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub y: &'a [u8],
    pub y_row: usize,
    pub c: &'a [u8],
    pub c_row: usize,
}

#[derive(Clone, Copy)]
pub struct Size {
    pub width: usize,
    pub height: usize,
    /// In blocks.
    pub across: usize,
    pub down: usize,
}

impl Size {
    pub fn new(width: usize, height: usize) -> Size {
        Size { width, height, across: width.div_ceil(16), down: height.div_ceil(16) }
    }

    pub fn blocks(&self) -> usize {
        self.across * self.down
    }
}

/// What is different between two frames, and what only moved.
pub struct Change {
    /// For each block, whether it looks different.
    pub(super) changed: Vec<bool>,
    /// The most common moves first, as the way from a block to where it was.
    pub(super) moves: Vec<(i32, i32)>,
    /// The blocks that did the first of these.
    pub(super) follows: Vec<Match>,
    /// The blocks that changed in a way that nothing explains.
    pub(super) odd: Vec<usize>,
    /// The part of the screen that moves: from and until, across and down.
    pub(super) pane: [usize; 4],
    /// About how many blocks show something that was not there before.
    pub(super) new: usize,
}

impl Change {
    /// Nothing, if both show the same. To find that out fast, this looks at every fourth row.
    /// If nothing changes, ask again with the next `turn`: after four, it has seen them all.
    pub fn between(now: &Picture, before: &Picture, (width, height): (usize, usize), turn: usize) -> Option<Change> {
        let size = Size::new(width, height);
        let same = |a: &[u8], a_row: usize, b: &[u8], b_row: usize, rows: usize| {
            (turn % TURNS..rows).step_by(TURNS).all(|y| a[y * a_row..][..width] == b[y * b_row..][..width])
        };
        if same(now.y, now.y_row, before.y, before.y_row, height)
            && same(now.c, now.c_row, before.c, before.c_row, height / 2)
        {
            return None;
        }
        // When a page scrolls, most blocks turn out to come from elsewhere, and nobody asks
        // whether they changed. So a few rows are enough to see where things went.
        let glance = changes(now, before, size, GLANCE);
        let moves = motion::moves(now, before, size, &glance);
        let mut change = Change { changed: glance, moves, follows: Vec::new(), odd: Vec::new(), pane: [0; 4], new: 0 };
        if let Some(m) = change.moves.first() {
            change.follows = follows(now, before, *m, size);
            change.pane = pane(&change.changed, size);
            for b in 0..size.blocks() {
                let known = change.changed[b] || change.follows[b] != Match::No && change.is_inside(b, size);
                change.changed[b] = known || differs(now, before, size, (b % size.across, b / size.across));
            }
        } else {
            change.changed = changes(now, before, size, 1);
        }
        let count = change.changed.iter().filter(|c| **c).count();
        let [left, right, top, bottom] = change.pane.map(|v| v as i32);
        let came = |m: &(i32, i32)| (m.1.abs() * (right - left) + m.0.abs() * (bottom - top)) as usize / 16;
        change.new = change.moves.first().map_or(count, |m| count.min(came(m)));
        change.odd = (0..size.blocks()).filter(|b| change.is_odd(*b, size)).collect();
        if let Some(m) = change.moves.first() {
            change.odd.retain(|b| !half_known(now, before, *m, (b % size.across * 16, b / size.across * 16)));
        }
        Some(change)
    }

    /// Whether the block is in the part of the screen that moves.
    pub(super) fn is_inside(&self, b: usize, size: Size) -> bool {
        let [left, right, top, bottom] = self.pane;
        (left..right).contains(&(b % size.across)) && (top..bottom).contains(&(b / size.across))
    }

    /// Whether something moved by whole pixels and stayed the same.
    pub fn has_moves(&self) -> bool {
        !self.moves.is_empty()
    }

    /// Whether hardly anything is left of what was there before.
    pub fn is_new_scene(&self) -> bool {
        self.new > self.changed.len() / 2
    }

    /// Whether the block changed and nothing that moved explains it.
    fn is_odd(&self, b: usize, size: Size) -> bool {
        let Some((dx, dy)) = self.moves.first() else { return self.changed[b] };
        if !self.changed[b] || self.follows[b] != Match::No {
            return false;
        }
        // The edges of the pane may cut through a block, and what comes from outside just
        // scrolled into view.
        let [left, right, top, bottom] = self.pane.map(|v| v as i32);
        let inside = |x: i32, y: i32| x > left && x + 1 < right && y > top && y + 1 < bottom;
        let (x, y) = ((b % size.across) as i32, (b / size.across) as i32);
        inside(x, y) && inside((x * 16 + dx).div_euclid(16), (y * 16 + dy + 15).div_euclid(16))
    }
}

/// Notes for each block how much two rows of pixels differ. Many at once: this is what most
/// of the time goes into when a page scrolls.
fn compare(differ: &mut [[u8; 16]], a: &[u8], b: &[u8]) {
    let parts = a.as_chunks::<16>().0.iter().zip(b.as_chunks::<16>().0);
    for (d, (a, b)) in differ.iter_mut().zip(parts) {
        (0..16).for_each(|i| d[i] = d[i].max(a[i].abs_diff(b[i])));
    }
}

/// In how many turns it sees all rows.
pub const TURNS: usize = 4;

/// Every how many rows a glance looks.
const GLANCE: usize = 8;

/// Which blocks look different, going by every so many rows.
fn changes(now: &Picture, before: &Picture, size: Size, every: usize) -> Vec<bool> {
    let mut changed = vec![false; size.blocks()];
    let mut differ = vec![[0; 16]; size.across];
    let whole = size.width / 16 * 16;
    for (row, out) in changed.chunks_mut(size.across).enumerate() {
        let mut look = |a: &[u8], a_row: usize, b: &[u8], b_row: usize, rows: std::ops::Range<usize>| {
            for y in rows.skip(every / 2).step_by(every) {
                let (a, b) = (&a[y * a_row..][..size.width], &b[y * b_row..][..size.width]);
                compare(&mut differ, a, b);
                // The last block may lie half outside.
                if a[whole..] != b[whole..] {
                    differ[size.across - 1] = [1; 16];
                }
            }
        };
        look(now.y, now.y_row, before.y, before.y_row, row * 16..(row * 16 + 16).min(size.height));
        look(now.c, now.c_row, before.c, before.c_row, row * 8..(row * 8 + 8).min(size.height / 2));
        out.iter_mut().zip(&mut differ).for_each(|(o, d)| *o = std::mem::take(d) != [0; 16]);
    }
    changed
}

/// Whether one block looks different.
fn differs(now: &Picture, before: &Picture, size: Size, (x, y): (usize, usize)) -> bool {
    let n = (size.width - x * 16).min(16);
    let same = |a: &[u8], a_row: usize, b: &[u8], b_row: usize, mut rows: std::ops::Range<usize>| {
        rows.all(|y| {
            let (a, b) = (&a[y * a_row + x * 16..], &b[y * b_row + x * 16..]);
            // Known lengths compare much faster.
            if n == 16 { a[..16] == b[..16] } else { a[..n] == b[..n] }
        })
    };
    !(same(now.y, now.y_row, before.y, before.y_row, y * 16..(y * 16 + 16).min(size.height))
        && same(now.c, now.c_row, before.c, before.c_row, y * 8..(y * 8 + 8).min(size.height / 2)))
}

/// Whether at least half of a block either stood still or moved. That is so where a drawing
/// or a pointer stands over a page that scrolls. In a film, hardly a pixel stays the same.
fn half_known(now: &Picture, before: &Picture, (dx, dy): (i32, i32), (x, y): (usize, usize)) -> bool {
    let known = |i: usize| {
        let old = |x: i32, y: i32| motion::sixteen(before, x as usize, y as usize);
        let (x, y) = (x as i32, (y + i) as i32);
        let (is, stood, moved) = (motion::sixteen(now, x as usize, y as usize), old(x, y), old(x + dx, y + dy));
        (0..16).filter(|i| is[*i].abs_diff(stood[*i]).min(is[*i].abs_diff(moved[*i])) <= SLACK).count()
    };
    (0..16).map(known).sum::<usize>() >= 128
}

/// Which blocks show what was at another place before.
fn follows(now: &Picture, before: &Picture, (dx, dy): (i32, i32), size: Size) -> Vec<Match> {
    let mut out = vec![Match::No; size.across * size.down];
    // The columns whose origin is on screen.
    let from = (-dx).max(0) as usize;
    let until = (size.width as i32 - dx.max(0)) as usize;
    let (first, last) = (from.div_ceil(16), until / 16);
    if first >= last {
        return out;
    }
    let left = (first as i32 * 16 + dx) as usize;
    for (row, out) in out.chunks_mut(size.across).enumerate().take(size.height / 16) {
        let origin = row as i32 * 16 + dy;
        if origin < 0 || origin as usize + 16 > size.height {
            continue;
        }
        let out = &mut out[first..last];
        let mut differ = vec![[0; 16]; out.len()];
        for i in 0..16 {
            let a = &now.y[(row * 16 + i) * now.y_row + first * 16..][..out.len() * 16];
            let b = &before.y[(origin as usize + i) * before.y_row + left..][..out.len() * 16];
            compare(&mut differ, a, b);
        }
        out.iter_mut().zip(differ).for_each(|(o, d)| *o = Match::of(d.iter().fold(0, |most, d| most.max(*d))));
    }
    out
}

/// The blocks around all that changed, but for a few that blink elsewhere.
fn pane(changed: &[bool], size: Size) -> [usize; 4] {
    let (mut across, mut down) = (vec![0; size.across], vec![0; size.down]);
    for (i, _) in changed.iter().enumerate().filter(|c| *c.1) {
        across[i % size.across] += 1;
        down[i / size.across] += 1;
    }
    let ends = |n: &[usize]| {
        let first = n.iter().position(|n| *n > 3).unwrap_or(0);
        (first, n.iter().rposition(|n| *n > 3).map_or(0, |l| l + 1))
    };
    let ((left, right), (top, bottom)) = (ends(&across), ends(&down));
    [left, right, top, bottom]
}
