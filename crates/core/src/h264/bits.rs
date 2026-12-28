//! Headers: what a player must know before the first picture, and before each one.

#[derive(Default)]
pub struct Bits {
    pub bytes: Vec<u8>,
    free: u32,
}

impl Bits {
    pub fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            *self.bytes.last_mut().unwrap() |= ((value >> i & 1) as u8) << self.free;
        }
    }

    /// Small numbers take few bits.
    pub fn small(&mut self, v: u32) {
        let n = 32 - (v + 1).leading_zeros();
        self.put(0, n - 1);
        self.put(v + 1, n);
    }

    pub fn signed(&mut self, v: i32) {
        self.small(if v > 0 { 2 * v as u32 - 1 } else { 2 * v.unsigned_abs() });
    }

    /// Fills the last byte up with ones.
    pub fn align(&mut self) {
        self.put(u32::MAX, self.free);
    }

    /// Ends a unit: a one, and zeros until the byte is full.
    pub fn close(mut self) -> Vec<u8> {
        self.put(1, 1);
        self.put(0, self.free);
        self.bytes
    }
}

/// A unit as it goes into the file: its length, its kind, and its content, in
/// which nothing may look like the start of another one.
pub fn unit(out: &mut Vec<u8>, kind: u8, content: &[u8]) {
    let start = out.len();
    out.extend([0, 0, 0, 0]);
    out.extend(guarded(kind, content));
    let size = (out.len() - start - 4) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

fn guarded(kind: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + content.len() / 64 + 1);
    out.push(kind);
    let mut zeros = 0;
    for &b in content {
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

pub const COUNTER_BITS: u32 = 8;
/// The coarseness that slices name theirs relative to.
pub const USUAL_QP: i32 = 26;

/// How many frames a player keeps to copy from: the last one, and the one to remember.
pub const KEPT: u32 = 2;

/// How the video chip writes its frames.
#[derive(PartialEq, Eq)]
pub struct Film {
    /// How many frames it copies from, less one.
    pub kept: u32,
    pub colours: [i32; 2],
    /// Whether it says how to hide the edges of blocks.
    pub filter: bool,
    /// Whether its guesses only go by other guesses.
    pub guesses: bool,
    /// Whether it may use large squares.
    pub large: bool,
}

/// The body of the `avcC` box for pictures of this size.
pub fn config((width, height): (usize, usize), film: Option<&Film>) -> Vec<u8> {
    let (across, down) = (width.div_ceil(16), height.div_ceil(16));
    // The most blocks in a picture, and how many of those fit in the player's memory.
    const LEVELS: [(u8, usize, usize); 6] = [
        (31, 3600, 18000),
        (40, 8192, 32768),
        (42, 8704, 34816),
        (50, 22080, 110_400),
        (51, 36864, 184_320),
        (60, 139_264, 696_320),
    ];
    let blocks = across * down;
    let level = LEVELS.iter().find(|l| blocks <= l.1 && blocks * KEPT as usize <= l.2).map_or(62, |l| l.0);
    let mut s = Bits::default();
    s.put(100, 8);
    s.put(0, 8);
    s.put(u32::from(level), 8);
    s.small(0);
    s.small(1); // colours at half the size
    s.small(0);
    s.small(0);
    s.put(0, 2);
    s.small(COUNTER_BITS - 4);
    s.small(2); // pictures show in the order they come
    s.small(KEPT);
    s.put(0, 1);
    s.small(across as u32 - 1);
    s.small(down as u32 - 1);
    s.put(0b11, 2);
    let (right, bottom) = ((across * 16 - width) as u32 / 2, (down * 16 - height) as u32 / 2);
    s.put(1, 1);
    for v in [0, right, 0, bottom] {
        s.small(v);
    }
    // The colours of a screen: BT.709 primaries, the sRGB curve, BT.709 matrix.
    s.put(0b1_0_0_1, 4);
    s.put(5, 3);
    s.put(0b0_1, 2);
    [1, 13, 1].into_iter().for_each(|v| s.put(v, 8));
    s.put(0b0_0_0_0_0, 5);
    // No picture waits for a later one.
    s.put(0b1_1, 2);
    for v in [0, 0, 13, 11, 0, KEPT] {
        s.small(v);
    }
    let sequence = guarded(0x67, &s.close());

    // For busy frames, for quiet ones, and for films.
    let own = Film { kept: KEPT - 1, colours: [0; 2], filter: true, guesses: false, large: false };
    let picture = |(number, f): (u32, &Film)| {
        let quiet = number == 1;
        let mut p = Bits::default();
        p.small(number);
        p.small(0);
        p.put(u32::from(!quiet) << 1, 2);
        [0, f.kept, 0].into_iter().for_each(|v| p.small(v));
        p.put(0, 3);
        [0, 0, f.colours[0]].into_iter().for_each(|v| p.signed(v));
        [f.filter, f.guesses, false].into_iter().for_each(|v| p.put(u32::from(v), 1));
        if f.large || f.colours[0] != f.colours[1] {
            p.put(u32::from(f.large) << 1, 2);
            p.signed(f.colours[1]);
        }
        guarded(0x68, &p.close())
    };

    let mut out = vec![1, 100, 0, level, 0xff, 0xe1];
    out.extend((sequence.len() as u16).to_be_bytes());
    out.extend(sequence);
    let kinds: Vec<_> = (0..).zip([&own, &own].into_iter().chain(film)).collect();
    out.push(kinds.len() as u8);
    for p in kinds.into_iter().map(picture) {
        out.extend((p.len() as u16).to_be_bytes());
        out.extend(p);
    }
    out.extend([0xfd, 0xf8, 0xf8, 0]);
    out
}
