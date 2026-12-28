//! Tells films from screens. In a film, the same places change all the time, and
//! nothing that moved explains it.

use super::scene::{Change, Size};

pub struct Films {
    /// For each block, how much it looks like part of a film.
    heat: Vec<u8>,
    size: Size,
    /// Whether there is any.
    warm: bool,
    plays: bool,
}

/// Gained with every odd frame, on top of what the time since the last one takes: one with
/// every 30th of a second. When frames take long, there are fewer of them, but it is no
/// less of a film. After a longer break, it is.
const GAIN: u8 = 2;
/// When a large part of the screen changes, which takes our own encoder the longest.
const GAIN_MANY: u8 = 6;
const BREAK: u8 = 5;
const HOTTEST: u8 = 60;
/// A film begins where it is this hot, after two thirds of a second. It ends below the
/// other, after a bit more than one.
const HOT: u8 = 40;
const COLD: u8 = 20;

impl Films {
    pub fn new((width, height): (usize, usize)) -> Films {
        let size = Size::new(width, height);
        Films { heat: vec![0; size.blocks()], size, warm: false, plays: false }
    }

    /// Whether a film plays. `change` is what the latest frame changed, if anything, and
    /// `since` how many 30ths of a second it came after the one before.
    pub fn look(&mut self, change: Option<&Change>, since: u8) -> bool {
        if self.warm {
            self.heat.iter_mut().for_each(|h| *h = h.saturating_sub(since));
        }
        if let Some(c) = change {
            let odd: Vec<usize> = (0..self.heat.len()).filter(|b| c.is_odd(*b, self.size)).collect();
            let gain = if odd.len() > self.heat.len() / 4 { GAIN_MANY } else { GAIN };
            for b in odd {
                self.heat[b] = (self.heat[b] + gain + since.min(BREAK)).min(HOTTEST);
            }
        }
        self.warm = self.heat.iter().any(|h| *h > 0);
        // The video chip starts to pay off at a hundredth of the screen.
        let (least, share) = if self.plays { (COLD, 200) } else { (HOT, 100) };
        self.plays = self.heat.iter().filter(|h| **h > least).count() > self.heat.len() / share;
        self.plays
    }
}
