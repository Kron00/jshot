//! How each block came about.

use super::block::*;

/// How the pixels of a block came about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Copied from where the blocks around it came from.
    Skip,
    /// Copied from elsewhere, perhaps with corrections.
    Copy,
    /// Copied from two places: the upper half from one, the lower half from the other.
    Split,
    /// Guessed in 16 small steps.
    Small,
    /// Guessed at once.
    Whole,
}

/// What later blocks want to know about one.
#[derive(Clone, Copy)]
pub struct Note {
    pub kind: Kind,
    /// For each of the 16 squares, and the four of each colour, whether it was corrected.
    pub squares: u16,
    pub colours: [u8; 2],
    pub averages: bool,
    pub colour_averages: [bool; 2],
    pub quarters: u8,
    pub colour: u8,
    pub ways: [u8; 16],
    pub colour_way: u8,
    /// Whether it comes from the screen to remember, not from the last frame.
    pub past: bool,
    /// How many levels each square has. Only counted for quiet frames.
    pub counts: [u8; 16],
    pub colour_counts: [[u8; 4]; 2],
    /// Where the upper and the lower half come from.
    pub from: [(i32, i32); 2],
    /// How far that is from the guess.
    pub off: [(i32, i32); 2],
}

impl Note {
    /// The way that squares on the left and above suggest.
    pub fn usual_way(&self, square: usize, left: Option<&Note>, up: Option<&Note>) -> u8 {
        let of = |n: &Note, s: usize| if n.kind == Kind::Small { n.ways[s] } else { 2 };
        // Without a neighbour, all there is to go by is the average.
        let a = if !square.is_multiple_of(4) { Some(self.ways[square - 1]) } else { left.map(|l| of(l, square + 3)) };
        let b = if square >= 4 { Some(self.ways[square - 4]) } else { up.map(|u| of(u, square + 12)) };
        if let (Some(a), Some(b)) = (a, b) { a.min(b) } else { 2 }
    }

    /// The same as an assignment, but most blocks are skipped, and there is little to those.
    pub fn follow(&mut self, other: &Note) {
        if self.kind == Kind::Skip && other.kind == Kind::Skip {
            self.from = other.from;
        } else {
            *self = *other;
        }
    }

    pub fn copied(&self) -> bool {
        matches!(self.kind, Kind::Skip | Kind::Copy | Kind::Split)
    }
}

pub const NOTHING: Note = Note {
    kind: Kind::Skip,
    squares: 0,
    colours: [0; 2],
    averages: false,
    colour_averages: [false; 2],
    quarters: 0,
    colour: 0,
    ways: [2; 16],
    colour_way: 0,
    past: false,
    counts: [0; 16],
    colour_counts: [[0; 4]; 2],
    from: [(0, 0); 2],
    off: [(0, 0); 2],
};

/// One way to write a block.
#[derive(Clone)]
pub struct Choice {
    pub note: Note,
    pub pixels: Block,
    pub way: u8,
    pub average: Levels,
    pub squares: [Levels; 16],
    pub colour_average: [[i16; 4]; 2],
    pub colours: [[Levels; 4]; 2],
    pub cost: f32,
}

impl Choice {
    pub fn new(kind: Kind) -> Choice {
        Choice {
            note: Note { kind, ..NOTHING },
            pixels: Block::EMPTY,
            way: 0,
            average: [0; 16],
            squares: [[0; 16]; 16],
            colour_average: [[0; 4]; 2],
            colours: [[[0; 16]; 4]; 2],
            cost: f32::INFINITY,
        }
    }
}

/// About how many bits these levels take.
pub fn price(levels: &[i16]) -> f32 {
    let Some(last) = levels.iter().rposition(|l| *l != 0) else { return 0.5 };
    let sizes = levels[..=last].iter().filter(|l| **l != 0).map(|l| match l.unsigned_abs() {
        1 => 2.0,
        n @ 2..=14 => 2.5 + f32::from(n - 1) * 0.6,
        n => 11.0 + 2.0 * f32::from(n - 13).log2(),
    });
    1.0 + last as f32 * 0.8 + sizes.sum::<f32>()
}
