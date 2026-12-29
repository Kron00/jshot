//! The calm screen that a player keeps in mind: what a pointer or a menu covered can
//! come back from there.

use super::Seen;
use super::block::Block;
use super::scene::{Change, Size};

/// Only blocks that changed since need memory here.
#[derive(Default)]
pub struct Past {
    /// For each block, where it is in the list, counted from one. Zero: unchanged.
    place: Vec<u32>,
    blocks: Vec<(Block, [u8; 2])>,
    /// Whether the last frame is the one to keep in mind.
    pub just_now: bool,
}

impl Past {
    pub fn new(size: Size) -> Past {
        Past { place: vec![0; size.blocks()], ..Past::default() }
    }

    /// What was at this block and how coarse it was, if that is known and different now.
    pub fn get(&self, b: usize) -> Option<&(Block, [u8; 2])> {
        let place = *self.place.get(b)?;
        self.blocks.get((place as usize).checked_sub(1)?)
    }

    /// Notes down what is about to be written over.
    pub fn keep(&mut self, seen: &Seen, change: &Change, sharp: i32, size: Size) {
        if self.place.is_empty() {
            return;
        }
        let mut lost = vec![false; size.blocks()];
        for b in 0..size.blocks() {
            let rough = i32::from(seen.rough[b][0].max(seen.rough[b][1]));
            if change.changed[b] || rough > sharp || change.is_inside(b, size) {
                // Smoothing goes over its edges.
                let (x, y) = (b % size.across, b / size.across);
                lost[b] = true;
                lost[b - usize::from(x > 0)] = true;
                lost[b + usize::from(x + 1 < size.across)] = true;
                lost[if y > 0 { b - size.across } else { b }] = true;
                lost[if y + 1 < size.down { b + size.across } else { b }] = true;
            }
        }
        let lost: Vec<usize> = (0..size.blocks()).filter(|b| lost[*b] && self.place[*b] == 0).collect();
        // Not worth it once everything scrolls, and it should not take much memory.
        let most = if change.moves.is_empty() { 2 } else { 8 };
        if self.blocks.len() + lost.len() > size.blocks() / most {
            *self = Past { just_now: self.just_now, ..Past::default() };
            return;
        }
        self.blocks.reserve_exact(lost.len());
        let wide = size.across * 16;
        for b in lost {
            let (x, y) = (b % size.across * 16, b / size.across * 16);
            let mut block = Block::EMPTY;
            for i in 0..16 {
                block.y[i * 16..][..16].copy_from_slice(&seen.y[(y + i) * wide + x..][..16]);
            }
            for i in 0..64 {
                let at = (y / 2 + i / 8) * wide + x + i % 8 * 2;
                (block.c[0][i], block.c[1][i]) = (seen.c[at], seen.c[at + 1]);
            }
            self.blocks.push((block, seen.rough[b]));
            self.place[b] = self.blocks.len() as u32;
        }
    }
}
