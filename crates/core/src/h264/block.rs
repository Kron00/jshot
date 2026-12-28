//! The arithmetic on small squares of pixels: guess them, transform what the
//! guess missed, round it, and find out what a player will see.

/// One block of 16 by 16 pixels: brightness, and the two colours at half the size.
#[derive(Clone)]
#[repr(align(16))]
pub struct Block {
    pub y: [u8; 256],
    pub c: [[u8; 64]; 2],
}

impl Block {
    pub const EMPTY: Block = Block { y: [0; 256], c: [[0; 64]; 2] };
}

/// The squared difference.
pub fn error(a: &[u8], b: &[u8]) -> u32 {
    a.iter().zip(b).map(|(a, b)| u32::from(u16::from(a.abs_diff(*b)).pow(2))).sum()
}

/// Where the 16 squares of a block are, in the order they are written.
pub const PLACE: [(usize, usize); 16] = {
    let mut p = [(0, 0); 16];
    let mut i = 0;
    while i < 16 {
        p[i] = ((i & 1 | i >> 1 & 2) * 4, (i >> 1 & 1 | i >> 2 & 2) * 4);
        i += 1;
    }
    p
};

/// From slow to fast change.
const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

const DOWN: [Square; 6] = everywhere([
    [13107, 8066, 5243],
    [11916, 7490, 4660],
    [10082, 6554, 4194],
    [9362, 5825, 3647],
    [8192, 5243, 3355],
    [7282, 4559, 2893],
]);
const UP: [Square; 6] =
    everywhere([[10, 13, 16], [11, 14, 18], [13, 16, 20], [14, 18, 23], [16, 20, 25], [18, 23, 29]]);

/// There are three factors, which take turns.
const fn everywhere(factors: [[i32; 3]; 6]) -> [Square; 6] {
    let mut out = [[0; 16]; 6];
    let mut i = 0;
    while i < 96 {
        out[i / 16][i % 16] = factors[i / 16][(i & 1) + (i >> 2 & 1)];
        i += 1;
    }
    out
}

pub type Square = [i32; 16];
/// Rounded coefficients, from slow to fast change.
pub type Levels = [i16; 16];

/// How coarsely to round, and how eagerly to round to zero.
#[derive(Clone, Copy)]
pub struct Rounding {
    pub qp: i32,
    /// Of 64. At 32 it would round to the nearest.
    pub up: i32,
}

/// Swaps rows and columns.
fn turned(d: &Square) -> Square {
    [d[0], d[4], d[8], d[12], d[1], d[5], d[9], d[13], d[2], d[6], d[10], d[14], d[3], d[7], d[11], d[15]]
}

pub fn forward(d: &mut Square) {
    for _ in 0..2 {
        let mut t = turned(d);
        // Written so that the compiler does all four columns at once.
        for i in 0..4 {
            let [a, b, c, e] = [t[i], t[4 + i], t[8 + i], t[12 + i]];
            let (s0, s1, d0, d1) = (a + e, b + c, a - e, b - c);
            (t[i], t[4 + i], t[8 + i], t[12 + i]) = (s0 + s1, 2 * d0 + d1, s0 - s1, d0 - 2 * d1);
        }
        *d = t;
    }
}

pub fn inverse(d: &mut Square) {
    for _ in 0..2 {
        let mut t = turned(d);
        for i in 0..4 {
            let [a, b, c, e] = [t[i], t[4 + i], t[8 + i], t[12 + i]];
            let (s0, s1, s2, s3) = (a + c, a - c, (b >> 1) - e, b + (e >> 1));
            (t[i], t[4 + i], t[8 + i], t[12 + i]) = (s0 + s3, s1 + s2, s1 - s2, s0 - s3);
        }
        *d = t;
    }
    d.iter_mut().for_each(|v| *v = (*v + 32) >> 6);
}

impl Rounding {
    fn down(self, v: i32, factor: i32, extra: i32) -> i16 {
        let bits = 15 + self.qp / 6 + extra;
        let size = (v.abs() * factor + (self.up << (bits - 6))) >> bits;
        (if v < 0 { -size } else { size }).clamp(-2000, 2000) as i16
    }

    /// Rounds a transformed square. `d` becomes what the player will reckon with.
    pub fn round(self, d: &mut Square, first: usize) -> Option<Levels> {
        let (down, up) = (&DOWN[self.qp as usize % 6], &UP[self.qp as usize % 6]);
        let bits = 15 + self.qp / 6;
        let (half, mean) = (self.up << (bits - 6), d[0]);
        let mut l = [0; 16];
        for i in 0..16 {
            let size = ((d[i].abs() * down[i] + half) >> bits).min(2000);
            l[i] = if d[i] < 0 { -size } else { size };
            d[i] = (l[i] * up[i]) << (self.qp / 6);
        }
        if first > 0 {
            (l[0], d[0]) = (0, mean);
        }
        (l != [0; 16]).then(|| ZIGZAG.map(|i| l[i & 15] as i16))
    }

    /// Takes back one coefficient of a rounded square.
    pub fn clear(self, d: &mut Square, n: usize) {
        d[ZIGZAG[n]] = 0;
    }

    /// The averages of all 16 squares of a block.
    pub fn round_averages(self, d: &mut Square) -> Option<Levels> {
        hadamard(d);
        d.iter_mut().for_each(|v| *v >>= 1);
        let (mut out, mut any) = ([0; 16], 0);
        for (n, &i) in ZIGZAG.iter().enumerate() {
            out[n] = self.down(d[i], DOWN[self.qp as usize % 6][0], 1);
            any |= out[n];
            d[i] = i32::from(out[n]);
        }
        hadamard(d);
        let (up, six) = (UP[self.qp as usize % 6][0], self.qp / 6);
        d.iter_mut()
            .for_each(|v| *v = if six >= 2 { (*v * up) << (six - 2) } else { (*v * up + (2 >> six)) >> (2 - six) });
        (any != 0).then_some(out)
    }

    /// The averages of the four squares of a colour.
    pub fn round_four(self, d: &mut [i32; 4]) -> Option<[i16; 4]> {
        let turn = |d: &[i32; 4]| {
            let [a, b, c, e] = *d;
            [a + b + c + e, a - b + c - e, a + b - c - e, a - b - c + e]
        };
        let out = turn(d).map(|v| self.down(v, DOWN[self.qp as usize % 6][0], 1));
        *d = turn(&out.map(i32::from)).map(|v| ((v * UP[self.qp as usize % 6][0]) << (self.qp / 6)) >> 1);
        out.iter().any(|v| *v != 0).then_some(out)
    }
}

fn hadamard(d: &mut Square) {
    for step in [1, 4] {
        for i in 0..4 {
            let at = |k: usize| i * (5 - step) + k * step;
            let [a, b, c, e] = std::array::from_fn(|k| d[at(k)]);
            let (s0, s1, d0, d1) = (a + b, c + e, a - b, c - e);
            (d[at(0)], d[at(1)], d[at(2)], d[at(3)]) = (s0 + s1, s0 - s1, d0 - d1, d0 + d1);
        }
    }
}

/// How coarse colours are, when brightness is this coarse.
pub fn colour_qp(qp: i32) -> i32 {
    const LATE: [u8; 22] = [29, 30, 31, 32, 32, 33, 34, 34, 35, 35, 36, 36, 37, 37, 37, 38, 38, 38, 39, 39, 39, 39];
    if qp < 30 { qp } else { i32::from(LATE[qp as usize - 30]) }
}

/// The difference of a 4 by 4 square, `at` in two pictures that are `wide`.
pub fn difference(a: &[u8], b: &[u8], at: usize, wide: usize) -> Square {
    let mut d = [0; 16];
    for (y, d) in d.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (a, b) = (&a[at + y * wide..][..4], &b[at + y * wide..][..4]);
        d.iter_mut().zip(a.iter().zip(b)).for_each(|(d, (a, b))| *d = i32::from(*a) - i32::from(*b));
    }
    d
}

pub fn add(a: &mut [u8], at: usize, wide: usize, d: &Square) {
    for (y, d) in d.as_chunks::<4>().0.iter().enumerate() {
        let row = &mut a[at + y * wide..][..4];
        row.iter_mut().zip(d).for_each(|(p, d)| *p = (i32::from(*p) + d).clamp(0, 255) as u8);
    }
}

/// How far apart two squares are, summed up.
pub fn distance_of(a: &[u8], b: &[u8]) -> u32 {
    a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum()
}

/// What lies around a square: the corner, up to eight above, and four on the left.
#[derive(Clone, Copy)]
pub struct Around {
    pub corner: u8,
    pub above: [u8; 8],
    pub left: [u8; 4],
    pub has_above: bool,
    pub has_left: bool,
    pub has_corner: bool,
}

/// Every value that any of the nine ways to guess a square puts anywhere: the line of
/// pixels around it, from the lowest on the left to the last above, then the same
/// line evened out over two pixels, then over three, and the average.
pub struct Guesses {
    /// 41 of them. With 64, the compiler knows that no index goes past the end.
    values: [u8; 64],
    can: [bool; 9],
}

const LINE: i32 = 4; // where the corner is
const TWO: i32 = 13;
const THREE: i32 = 26;
const LAST: i32 = 39;
const MEAN: i32 = 40;

/// Which value goes where, for each way.
const WAYS: [[u8; 16]; 9] = {
    let mut out = [[0; 16]; 9];
    let mut i = 0;
    while i < 16 {
        let (x, y) = (i % 4, i / 4);
        let (down, right, up) = (x - (y >> 1), y - (x >> 1), y + (x >> 1));
        let all = [
            LINE + x + 1,
            LINE - y - 1,
            MEAN,
            THREE + LINE + x + y + 2,
            THREE + LINE + x - y,
            match 2 * x - y {
                0 | 2 | 4 | 6 => TWO + LINE + down,
                1 | 3 | 5 => THREE + LINE + down,
                -1 => THREE + LINE,
                _ => THREE + LINE + x - y + 1,
            },
            match 2 * y - x {
                0 | 2 | 4 | 6 => TWO + LINE - right - 1,
                1 | 3 | 5 => THREE + LINE - right,
                -1 => THREE + LINE,
                _ => THREE + LINE + x - y - 1,
            },
            if y % 2 == 0 { TWO + LINE + x + (y >> 1) + 1 } else { THREE + LINE + x + (y >> 1) + 2 },
            match x + 2 * y {
                0 | 2 | 4 => TWO + LINE - up - 2,
                1 | 3 => THREE + LINE - up - 2,
                5 => LAST,
                _ => LINE - 4,
            },
        ];
        let mut w = 0;
        while w < 9 {
            out[w][i as usize] = all[w] as u8;
            w += 1;
        }
        i += 1;
    }
    out
};

impl Guesses {
    pub fn new(a: &Around) -> Guesses {
        let mut v = [0u8; 64];
        v[..4].copy_from_slice(&a.left);
        v[..4].reverse();
        v[4] = a.corner;
        v[5..13].copy_from_slice(&a.above);
        for i in 0..12 {
            let next = u16::from(v[i + 1]);
            v[TWO as usize + i] = ((u16::from(v[i]) + next + 1) >> 1) as u8;
            // Past the last pixel, it goes on.
            let third = u16::from(v[(i + 2).min(12)]);
            v[THREE as usize + i + 1] = ((u16::from(v[i]) + 2 * next + third + 2) >> 2) as u8;
        }
        v[LAST as usize] = ((u16::from(v[1]) + 3 * u16::from(v[0]) + 2) >> 2) as u8;
        let sum = |v: &[u8]| v.iter().map(|v| u16::from(*v)).sum::<u16>();
        v[MEAN as usize] = match (a.has_above, a.has_left) {
            (true, true) => (sum(&a.above[..4]) + sum(&a.left) + 4) >> 3,
            (true, false) => (sum(&a.above[..4]) + 2) >> 2,
            (false, true) => (sum(&a.left) + 2) >> 2,
            _ => 128,
        } as u8;
        let (up, left, all) = (a.has_above, a.has_left, a.has_above && a.has_left && a.has_corner);
        Guesses { values: v, can: [up, left, true, up, all, all, all, up, left] }
    }

    /// The square, guessed in one of nine ways, if there is enough around it for that.
    pub fn get(&self, way: u8) -> Option<[u8; 16]> {
        self.can[usize::from(way)].then(|| WAYS[usize::from(way)].map(|i| self.values[usize::from(i & 63)]))
    }
}

/// Guesses a whole square of `N` by `N` from the row above and the column on the left.
/// The ways are: down, right, average, slope. `corner` is needed for the slope.
pub fn guess_whole<const N: usize, const A: usize>(
    way: u8,
    above: Option<&[u8; N]>,
    left: Option<&[u8; N]>,
    corner: Option<u8>,
) -> Option<[u8; A]> {
    let sum = |v: &[u8]| v.iter().map(|v| u32::from(*v)).sum::<u32>();
    let n = N as u32;
    Some(match way {
        0 => {
            let a = above?;
            std::array::from_fn(|i| a[i % N])
        }
        1 => {
            let l = left?;
            std::array::from_fn(|i| l[i / N])
        }
        2 if N == 16 => {
            let mean = match (above, left) {
                (Some(a), Some(l)) => (sum(a) + sum(l) + n) / (2 * n),
                (Some(v), None) | (None, Some(v)) => (sum(v) + n / 2) / n,
                _ => 128,
            };
            [mean as u8; A]
        }
        2 => {
            // Colours have an average for each quarter.
            let quarter: [u8; 4] = std::array::from_fn(|q| {
                let (x, y) = (q % 2 * 4, q / 2 * 4);
                let a = above.map(|a| sum(&a[x..x + 4]));
                let l = left.map(|l| sum(&l[y..y + 4]));
                let (first, second) = if q == 2 { (l, a) } else { (a, l) };
                (match (first, second) {
                    (Some(a), Some(b)) if q == 0 || q == 3 => (a + b + 4) >> 3,
                    (Some(v), _) | (None, Some(v)) => (v + 2) >> 2,
                    _ => 128,
                }) as u8
            });
            std::array::from_fn(|i| quarter[i % N / 4 + i / N / 4 * 2])
        }
        _ => {
            let (a, l, corner) = (above?, left?, corner?);
            let half = N / 2;
            let slope = |v: &[u8; N]| {
                (1..=half)
                    .map(|i| {
                        let before = if i == half { corner } else { v[half - 1 - i] };
                        i as i32 * (i32::from(v[half - 1 + i]) - i32::from(before))
                    })
                    .sum::<i32>()
            };
            let scale = |v: i32| if N == 16 { (5 * v + 32) >> 6 } else { (34 * v + 32) >> 6 };
            let (b, c) = (scale(slope(a)), scale(slope(l)));
            let base = 16 * (i32::from(a[N - 1]) + i32::from(l[N - 1])) + 16;
            let mid = half as i32 - 1;
            std::array::from_fn(|i| {
                let (x, y) = ((i % N) as i32 - mid, (i / N) as i32 - mid);
                ((base + b * x + c * y) >> 5).clamp(0, 255) as u8
            })
        }
    })
}
