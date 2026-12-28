//! A video encoder made for screens. It writes plain H.264.
//!
//! The one on the video chip is made for films. On a screen it pays for everything
//! that scrolls by, again in every frame, and with text that is less sharp. A
//! screen is simpler than a film: most of it stands still, and what moves, moves by
//! whole pixels. So this looks for exact copies first, pays for each new piece
//! once, roughly while things keep changing, and makes it sharp when they rest.
//!
//! For films, `film` tells when one plays, and `graft` fits what the video chip
//! makes of it into the same video.

mod bits;
mod block;
mod cabac;
mod dense;
mod film;
mod graft;
mod guess;
mod motion;
mod note;
mod past;
mod plain;
mod scene;
mod slice;
mod smooth;
mod tables;
#[cfg(test)]
mod tests;

pub use film::Films;
pub use graft::Graft;
pub use scene::{Change, Picture, TURNS};

use bits::COUNTER_BITS;
use past::Past;
use scene::Size;
use slice::{Frame, How, Old, Row, SETTLED, Slice};

/// What a player has on screen.
#[derive(Default)]
struct Seen {
    y: Vec<u8>,
    c: Vec<u8>,
    /// For each block, how coarse its brightness and its colours are.
    rough: Vec<[u8; 2]>,
}

impl Seen {
    fn row(&self, row: usize, size: Size) -> Row {
        let n = size.across * 128;
        Row { y: self.y[row * n * 2..][..n * 2].to_vec(), c: self.c[row * n..][..n].to_vec() }
    }
}

pub struct Encoder {
    size: Size,
    seen: Seen,
    past: Past,
    /// For each block, how long ago it was written anew, counted down in frames.
    busy: Vec<u8>,
    /// Whether the screen came to rest with the last frame.
    calm: bool,
    /// How many blocks were written anew in the last frame.
    anew: usize,
    /// Counts the frames since the last one that stands alone.
    counter: u32,
    keys: u32,
    /// How coarse things get that stay, how coarse those that keep changing, and how much
    /// coarser photos are than text.
    pub sharp: i32,
    pub rough: i32,
    pub photo: i32,
    /// Every new thread runs this first.
    pub on_thread: fn(),
}

/// With fewer blocks than this to write, a frame counts as quiet.
const QUIET: usize = 40;

/// Blocks that take at least this many get a thread of their own.
const SHARE: usize = 1200;
const THREADS: usize = 6;

impl Encoder {
    pub fn new((width, height): (usize, usize)) -> Encoder {
        Encoder {
            size: Size::new(width, height),
            seen: Seen::default(),
            past: Past::default(),
            busy: Vec::new(),
            calm: false,
            anew: 0,
            counter: 0,
            keys: 0,
            sharp: 38,
            rough: 46,
            photo: 3,
            on_thread: || (),
        }
    }

    /// The body of the `avcC` box.
    pub fn config(&self) -> Vec<u8> {
        bits::config((self.size.width, self.size.height), None)
    }

    /// Encodes a frame that stands alone. The first one has to.
    pub fn key(&mut self, now: &Picture) -> Vec<u8> {
        (self.counter, self.keys) = (0, self.keys + 1);
        let n = self.size.blocks();
        if self.busy.is_empty() {
            self.seen = Seen { y: vec![0; n * 256], c: vec![0; n * 128], rough: vec![[0; 2]; n] };
        }
        self.busy = vec![0; n];
        self.encode(now, None, How::Key, false)
    }

    /// Frees its memory. The next frame has to stand alone.
    pub fn rest(&mut self) {
        (self.seen, self.past, self.busy) = Default::default();
    }

    /// Encodes what changed since the frame `before`. `soon` says that this frame follows
    /// right after the last one.
    pub fn change(&mut self, now: &Picture, before: &Picture, change: &Change, soon: bool) -> Vec<u8> {
        self.encode(now, Some((before, change)), How::Change, soon)
    }

    /// Nothing changed: makes what is still rough sharp.
    pub fn sharpen(&mut self, now: &Picture) -> Vec<u8> {
        self.encode(now, None, How::Sharpen, false)
    }

    fn encode(&mut self, now: &Picture, change: Option<(&Picture, &Change)>, how: How, soon: bool) -> Vec<u8> {
        let (size, key) = (self.size, how == How::Key);
        let (before, change) = change.unzip();
        let moves = change.map_or(&[][..], |c| &c.moves);
        // What moved costs next to nothing, so it does not count.
        let work = match how {
            How::Key => size.blocks(),
            How::Change => change.map_or(0, |c| c.new),
            How::Sharpen => self.seen.rough.iter().filter(|r| i32::from(r[0].max(r[1])) > self.sharp).count(),
        };
        let quiet = !key && work < QUIET;
        let many = |n: usize| n > size.blocks() / 20;
        let restless = soon && self.anew > 0 && (!many(work) || many(self.anew));

        // The first change after a rest: from now on, that rest is the one to remember.
        let remember = how == How::Change && self.calm && !self.past.just_now;
        let mut next = (key || remember).then(|| Past::new(size));
        if let Some(c) = change {
            next.as_mut().unwrap_or(&mut self.past).keep(&self.seen, c, self.sharp, size);
        }

        // A new part cannot tell where the one above it came from, so there are only as
        // many as the new pixels are worth.
        let slices = (work / SHARE).clamp(1, THREADS);
        let rows = size.down.div_ceil(slices);
        let up = moves.iter().map(|m| -m.1).max().unwrap_or(0).max(0) as usize;
        let down = moves.iter().map(|m| m.1).max().unwrap_or(0).max(0) as usize;
        let behind = moves.iter().any(|m| m.0 != 0 || m.1 < 0).then(|| up.div_ceil(16));
        let olds: Vec<Old> = (0..size.down)
            .step_by(rows)
            .map(|first| {
                let last = (first + rows).min(size.down);
                let copy = |r: std::ops::Range<usize>| r.map(|r| self.seen.row(r, size));
                let above = first - behind.unwrap_or(0).min(first);
                // Colours in between two pixels need one more row.
                let below = if moves.is_empty() { last } else { (last + (down + 17) / 16).min(size.down) };
                Old {
                    keep: behind,
                    first: above,
                    behind: copy(above..first).collect(),
                    ahead: copy(last..below).collect(),
                }
            })
            .collect();
        let was = self.seen.rough.clone();
        let (sharp, rough, photo) = (self.sharp, self.rough, self.photo);
        let past = &self.past;
        let frame = Frame {
            now,
            before,
            change,
            moves,
            was: &was,
            past,
            how,
            quiet,
            restless,
            remember,
            sharp,
            rough,
            photo,
            size,
        };

        let (counter, keys) = (self.counter, self.keys);
        let parts = self
            .seen
            .y
            .chunks_mut(rows * size.across * 256)
            .zip(self.seen.c.chunks_mut(rows * size.across * 128))
            .zip(self.seen.rough.chunks_mut(rows * size.across))
            .zip(self.busy.chunks_mut(rows * size.across))
            .zip(olds)
            .enumerate()
            .map(|(i, ((((y, c), rough), busy), old))| {
                Slice::new(&frame, i * rows, (y, c, rough, busy), old, (counter, keys))
            });
        let on_thread = self.on_thread;
        let done: Vec<Vec<u8>> = if slices == 1 {
            parts.map(Slice::write).collect()
        } else {
            std::thread::scope(|s| {
                let all: Vec<_> = parts
                    .map(|p| {
                        s.spawn(move || {
                            on_thread();
                            p.write()
                        })
                    })
                    .collect();
                all.into_iter().map(|t| t.join().expect("a part of the frame")).collect()
            })
        };
        let mut bytes = Vec::with_capacity(done.iter().map(|d| d.len() + 32).sum());
        done.iter().for_each(|d| bits::unit(&mut bytes, if key { 0x65 } else { 0x61 }, d));

        if let Some(next) = next {
            self.past = next;
        }
        self.past.just_now = key;
        self.anew = self.busy.iter().filter(|b| **b == SETTLED).count();
        self.calm = how != How::Change;
        self.counter = (self.counter + 1) % (1 << COUNTER_BITS);
        bytes
    }

    /// What a player shows after the last frame: brightness, and pairs of colours,
    /// with rows of this length.
    pub fn shown(&self) -> (&[u8], &[u8], usize) {
        (&self.seen.y, &self.seen.c, self.size.across * 16)
    }
}
