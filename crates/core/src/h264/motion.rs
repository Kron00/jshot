//! Finds out where things on screen moved. A screen is not a film: what scrolls
//! moves by whole pixels and stays the same.

use super::scene::{Picture, Size};

/// How far players let a block come from.
const UP_DOWN: i32 = 511;
const LEFT_RIGHT: i32 = 2000;
/// Around its old place, a window may have been dragged in both directions.
const DRAG: (i32, i32) = (96, 64);
/// How many blocks get asked where they came from.
const WITNESSES: usize = 24;
/// If this many know nothing, nothing moved. A film changes everywhere, all the time, and
/// asking about it takes long.
const CLUELESS: usize = 6;

/// How far off a pixel may be and still count as the same. macOS mixes neighbouring
/// shades to show those in between, and the mix depends on the place on screen.
pub const SLACK: u8 = 1;
/// From here on, it is no such mix.
const CLEAR: u8 = 3;

/// The up to three most common moves, as the way from a block to where it was.
pub fn moves(now: &Picture, before: &Picture, size: Size, changed: &[bool]) -> Vec<(i32, i32)> {
    let total = changed.iter().filter(|c| **c).count();
    let mut votes: Vec<((i32, i32), u32)> = Vec::new();
    let mut asked = 0;
    // Spread over all that changed, with spares for blocks that say nothing.
    let every = (total / (WITNESSES * 4)).max(1);
    let all: Vec<usize> =
        changed.iter().enumerate().filter(|(_, c)| **c).map(|(b, _)| b).skip(every / 2).step_by(every).collect();
    // From here and there, so that the first few already come from all over.
    const STEP: usize = 7;
    for b in (0..STEP).flat_map(|i| all.iter().skip(i * 3 % STEP).step_by(STEP)) {
        let (x, y) = (b % size.across * 16, b / size.across * 16);
        // Enough of them agree.
        if asked == WITNESSES
            || (asked == CLUELESS && votes.is_empty())
            || (asked >= WITNESSES / 2 && votes.iter().any(|v| v.1 as usize * 4 >= asked * 3))
        {
            break;
        }
        if x + 16 > size.width || y + 16 > size.height || !telling(now, x, y) {
            continue;
        }
        asked += 1;
        // What moved mostly moved together, so this spares a long search.
        if let Some(v) = votes.iter_mut().find(|v| is_from(now, before, size, (x, y), v.0)) {
            v.1 += 1;
            continue;
        }
        // A pointer or a letter is not worth a long search.
        for m in origins(now, before, size, (x, y), total >= 64 && votes.is_empty()) {
            match votes.iter_mut().find(|v| v.0 == m) {
                Some(v) => v.1 += 1,
                None => votes.push((m, 1)),
            }
        }
    }
    votes.sort_by_key(|v| (std::cmp::Reverse(v.1), v.0.0.abs() + v.0.1.abs()));
    votes.iter().take(3).filter(|v| v.1 > 1 || total < 64).map(|v| v.0).collect()
}

/// The brightness of 16 pixels in a row.
pub fn sixteen<'a>(p: &Picture<'a>, x: usize, y: usize) -> &'a [u8; 16] {
    p.y[y * p.y_row + x..][..16].try_into().unwrap()
}

/// How far apart two rows of pixels are where they differ most.
fn apart(a: &[u8; 16], b: &[u8; 16]) -> u8 {
    a.iter().zip(b).fold(0, |most, (a, b)| most.max(a.abs_diff(*b)))
}

/// Whether two rows of pixels look the same.
pub fn same(a: &[u8; 16], b: &[u8; 16]) -> bool {
    apart(a, b) <= SLACK
}

/// How far apart the pixels of a row are.
pub fn spread(row: &[u8]) -> u8 {
    let low = row.iter().fold(255, |l: u8, v| l.min(*v));
    let high = row.iter().fold(0, |h: u8, v| h.max(*v));
    high.saturating_sub(low)
}

/// Whether a block has enough in it to be recognised.
fn telling(p: &Picture, x: usize, y: usize) -> bool {
    let rows: [&[u8; 16]; 16] = std::array::from_fn(|i| sixteen(p, x, y + i));
    rows.windows(2).filter(|w| apart(w[0], w[1]) > CLEAR).count() >= 5
        && rows.iter().filter(|r| spread(&r[..]) > CLEAR).count() >= 5
}

/// How well a block matches what was at another place before.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Match {
    No,
    /// But for the shades that macOS mixes.
    Close,
    Exact,
}

impl Match {
    pub fn of(apart: u8) -> Match {
        match apart {
            0 => Match::Exact,
            1..=SLACK => Match::Close,
            _ => Match::No,
        }
    }
}

pub fn alike(now: &Picture, before: &Picture, (x, y): (usize, usize), (u, v): (usize, usize)) -> Match {
    let mut most = 0;
    for i in 0..16 {
        most = most.max(apart(sixteen(now, x, y + i), sixteen(before, u, v + i)));
        if most > SLACK {
            break;
        }
    }
    Match::of(most)
}

/// Whether a block shows just what was there before.
fn is_from(now: &Picture, before: &Picture, size: Size, (x, y): (usize, usize), (dx, dy): (i32, i32)) -> bool {
    let (u, v) = (x as i32 + dx, y as i32 + dy);
    (0..=size.width as i32 - 16).contains(&u)
        && (0..=size.height as i32 - 16).contains(&v)
        && alike(now, before, (x, y), (u as usize, v as usize)) != Match::No
}

fn origins(now: &Picture, before: &Picture, size: Size, (x, y): (usize, usize), drag: bool) -> Vec<(i32, i32)> {
    // The row that differs most from the ones around it finds the place fastest.
    let line = (1..15).find(|i| apart(sixteen(now, x, y + i), sixteen(now, x, y + i - 1)) > CLEAR).unwrap_or(8);
    let key = sixteen(now, x, y + line);
    // Most places can be ruled out by the pixel that stands out.
    let clear = (1..16).max_by_key(|i| key[*i].abs_diff(key[0])).unwrap_or(0);
    let (right, low) = ((size.width - 16) as i32, (size.height - 16) as i32);
    let (x0, y0) = (x as i32, y as i32);
    let fits = |dx: i32, dy: i32| {
        let (u, v) = (x0 + dx, y0 + dy);
        (dx, dy) != (0, 0) && (0..=right).contains(&u) && (0..=low).contains(&v)
    };
    let was = |dx: i32, dy: i32| {
        let (u, v) = ((x0 + dx) as usize, (y0 + dy) as usize);
        before.y[(v + line) * before.y_row + u + clear].abs_diff(key[clear]) <= SLACK
            && same(sixteen(before, u, v + line), key)
            && alike(now, before, (x, y), (u, v)) != Match::No
    };
    let mut found = Vec::new();
    let mut look = |dx: i32, dy: i32| {
        if found.len() < 6 && fits(dx, dy) && was(dx, dy) {
            found.push((dx, dy));
        }
    };
    (1..=UP_DOWN).for_each(|d| [d, -d].into_iter().for_each(|d| look(0, d)));
    (1..=LEFT_RIGHT).for_each(|d| [d, -d].into_iter().for_each(|d| look(d, 0)));
    if found.is_empty() && drag {
        let mut look = |dx: i32, dy: i32| {
            if found.len() < 6 && fits(dx, dy) && was(dx, dy) {
                found.push((dx, dy));
            }
        };
        for dy in -DRAG.1..=DRAG.1 {
            (-DRAG.0..=DRAG.0).for_each(|dx| look(dx, dy));
        }
    }
    found
}
