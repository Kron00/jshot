//! The filter that players run over the edges of blocks. At full strength it blurs text.
//! This has it look only at small steps: those are never letters, but blocks in a photo.

use super::block::colour_qp;
use super::note::{Kind, Note};
use super::slice::Slice;

/// How much weaker than usual it is. An even number.
pub const SMOOTH: i32 = -2;

/// What the filter wants to know about a block.
#[derive(Clone, Copy)]
pub struct Edge {
    alone: bool,
    past: bool,
    squares: u16,
    from: [(i32, i32); 2],
    qp: i32,
}

impl Edge {
    pub fn new(n: &Note, qp: i32) -> Edge {
        Edge { alone: matches!(n.kind, Kind::Small | Kind::Whole), past: n.past, squares: n.squares, from: n.from, qp }
    }

    /// A block that stands still.
    pub fn still(qp: i32) -> Edge {
        Edge { alone: false, past: false, squares: 0, from: [(0, 0); 2], qp }
    }

    /// Whether there is nothing to smooth inside.
    fn is_even(&self) -> bool {
        !self.alone && self.squares == 0 && self.from[0] == self.from[1]
    }

    /// Whether there is nothing to smooth between these two either.
    fn goes_with(&self, other: &Edge) -> bool {
        self.is_even() && other.is_even() && self.from == other.from && self.past == other.past
    }
}

/// How much to smooth between two squares.
fn strength(p: &Edge, a: usize, q: &Edge, b: usize, outer: bool) -> usize {
    if p.alone || q.alone {
        return if outer { 4 } else { 3 };
    }
    if p.squares >> a & 1 == 1 || q.squares >> b & 1 == 1 {
        return 2;
    }
    usize::from(p.past != q.past || p.from[a / 8] != q.from[b / 8])
}

const STEP: [i32; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 5, 6, 7, 8, 9, 10, 12, 13, 15, 17, 20, 22, 25, 28, 32, 36,
    40, 45, 50, 56, 63, 71, 80, 90, 101, 113, 127, 144, 162, 182, 203, 226, 255, 255,
];
const SLOPE: [i32; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11,
    11, 12, 12, 13, 13, 14, 14, 15, 15, 16, 16, 17, 17, 18, 18,
];
/// The most that a pixel may change, for the strengths from one to three.
const MOST: [[i32; 52]; 3] = [
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2,
        3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3,
        3, 4, 4, 5, 5, 6, 7, 8, 8, 10, 11, 12, 13, 15, 17,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4,
        5, 6, 6, 7, 8, 9, 10, 11, 13, 14, 16, 18, 20, 23, 25,
    ],
];

/// Four lines of pixels across an edge: three or four on each side of it, in the middle.
type Lines = [[i16; 4]; 8];

/// Smooths four lines at once. `most` is how much a pixel may change, if there is a limit.
/// Returns whether there was anything to do.
fn smooth(l: &mut Lines, most: Option<i32>, qp: i32, luma: bool) -> bool {
    let i = qp.clamp(0, 51) as usize;
    let (step, slope) = (STEP[i] as i16, SLOPE[i] as i16);
    let far = |a: i16, b: i16| (a - b).abs();
    let mut on = [false; 4];
    for k in 0..4 {
        let [p1, p0, q0, q1] = [l[2][k], l[3][k], l[4][k], l[5][k]];
        on[k] = far(p0, q0) < step && far(p1, p0) < slope && far(q1, q0) < slope;
    }
    if on == [false; 4] {
        return false;
    }
    // No branches from here on, so that the compiler does all four at once.
    let less = most.unwrap_or(0) as i16;
    let limited = most.is_some();
    let mut out = *l;
    for k in 0..4 {
        let [p3, p2, p1, p0, q0, q1, q2, q3] = [l[0][k], l[1][k], l[2][k], l[3][k], l[4][k], l[5][k], l[6][k], l[7][k]];
        let (flat_p, flat_q) = (luma & (far(p2, p0) < slope), luma & (far(q2, q0) < slope));
        let new = if limited {
            let most = less + if luma { i16::from(flat_p) + i16::from(flat_q) } else { 1 };
            let d = ((((q0 - p0) << 2) + p1 - q1 + 4) >> 3).max(-most).min(most);
            let mean = (p0 + q0 + 1) >> 1;
            let (dp, dq) = ((p2 + mean - (p1 << 1)) >> 1, (q2 + mean - (q1 << 1)) >> 1);
            [
                p2,
                p1 + if flat_p { dp.max(-less).min(less) } else { 0 },
                (p0 + d).clamp(0, 255),
                (q0 - d).clamp(0, 255),
                q1 + if flat_q { dq.max(-less).min(less) } else { 0 },
                q2,
            ]
        } else {
            let small = far(p0, q0) < (step >> 2) + 2;
            let (p, q) = (small & flat_p, small & flat_q);
            [
                if p { (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3 } else { p2 },
                if p { (p2 + p1 + p0 + q0 + 2) >> 2 } else { p1 },
                if p { (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3 } else { (2 * p1 + p0 + q1 + 2) >> 2 },
                if q { (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3 } else { (2 * q1 + q0 + p1 + 2) >> 2 },
                if q { (p0 + q0 + q1 + q2 + 2) >> 2 } else { q1 },
                if q { (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3 } else { q2 },
            ]
        };
        for (n, v) in new.into_iter().enumerate() {
            out[n + 1][k] = if on[k] { v } else { l[n + 1][k] };
        }
    }
    *l = out;
    true
}

/// Smooths a piece of an edge in a picture that is `wide`. `at` is the first pixel after it.
/// Colours come in pairs.
fn piece(pixels: &mut [u8], at: usize, wide: usize, down: bool, luma: bool, strength: usize, qp: i32) {
    let i = qp.clamp(0, 51) as usize;
    if STEP[i] == 0 {
        return;
    }
    let most = (strength < 4).then(|| MOST[strength - 1][i]);
    let mut l: Lines = [[0; 4]; 8];
    // Up to four pixels on each side for brightness, two for colours.
    let reach = if luma { 4 } else { 2 };
    let step = if down {
        wide
    } else if luma {
        1
    } else {
        2
    };
    let first = at - reach * step;
    let lines = 4 - reach..4 + reach;
    if down {
        for (n, l) in l[lines.clone()].iter_mut().enumerate() {
            let row: &[u8; 4] = pixels[first + n * wide..][..4].try_into().unwrap();
            *l = row.map(i16::from);
        }
        if smooth(&mut l, most, qp, luma) {
            for (n, l) in l[lines].iter().enumerate() {
                pixels[first + n * wide..][..4].copy_from_slice(&l.map(|v| v as u8));
            }
        }
    } else if luma {
        for k in 0..4 {
            let row: &[u8; 8] = pixels[first + k * wide..][..8].try_into().unwrap();
            (0..8).for_each(|n| l[n][k] = i16::from(row[n]));
        }
        if smooth(&mut l, most, qp, luma) {
            for k in 0..4 {
                let row: [u8; 8] = std::array::from_fn(|n| l[n][k] as u8);
                pixels[first + k * wide..][..8].copy_from_slice(&row);
            }
        }
    } else {
        for k in 0..2 {
            let row: &[u8; 8] = pixels[first + k * wide..][..8].try_into().unwrap();
            (0..8).for_each(|n| l[2 + n / 2][k * 2 + n % 2] = i16::from(row[n]));
        }
        if smooth(&mut l, most, qp, luma) {
            for k in 0..2 {
                let row: [u8; 8] = std::array::from_fn(|n| l[2 + n / 2][k * 2 + n % 2] as u8);
                pixels[first + k * wide..][..8].copy_from_slice(&row);
            }
        }
    }
}

impl Slice<'_> {
    /// Smooths a row of blocks, once all of them are written. What later rows are guessed
    /// from are the pixels before this.
    pub fn smooth_row(&mut self, y: usize) {
        let across = self.f.size.across;
        let wide = across * 16;
        for x in 0..across {
            let q = self.edges[0][x];
            let left = (x > 0).then(|| self.edges[0][x - 1]);
            let up = (y > 0).then(|| self.edges[1][x]);
            if q.is_even() && left.is_none_or(|p| p.goes_with(&q)) && up.is_none_or(|p| p.goes_with(&q)) {
                continue;
            }
            let (luma, colour) = (y * 16 * wide + x * 16, y * 8 * wide + x * 16);
            for (down, before) in [(false, left), (true, up)] {
                for k in 0..4 {
                    let p = if k > 0 {
                        q
                    } else if let Some(b) = before {
                        b
                    } else {
                        continue;
                    };
                    if k > 0 && q.is_even() {
                        break;
                    }
                    let qp = ((p.qp + q.qp + 1) >> 1) + SMOOTH;
                    let tint = ((colour_qp(p.qp) + colour_qp(q.qp) + 1) >> 1) + SMOOTH;
                    for i in 0..4 {
                        let (b, a) =
                            if down { (k * 4 + i, (k + 3) % 4 * 4 + i) } else { (i * 4 + k, i * 4 + (k + 3) % 4) };
                        let s = strength(&p, a, &q, b, k == 0);
                        if s == 0 {
                            continue;
                        }
                        let (u, v) = if down { (i * 4, k * 4) } else { (k * 4, i * 4) };
                        piece(self.y, luma + v * wide + u, wide, down, true, s, qp);
                        if k % 2 == 0 {
                            piece(self.c, colour + v / 2 * wide + u, wide, down, false, s, tint);
                        }
                    }
                }
            }
            self.touched(x, y);
        }
    }
}
