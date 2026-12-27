//! The rules of screen recording: what a press of the shortcut means, how big
//! the video is, and how a recording is described.

use crate::geometry::Size;

/// What a press of the shortcut asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Snip,
    /// The second of two quick presses. Any snip the first one began is off.
    Record,
    Stop,
    Nothing,
}

/// What jshot is doing when the shortcut is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    Idle,
    Snipping,
    Recording,
}

/// A second press this soon after the first starts a recording. As long as a
/// double-click: a snip never waits for it, so there is no need to be strict.
const DOUBLE: f64 = 0.5;
/// After a recording starts or stops, presses this soon are the same hand
/// still tapping.
const SETTLE: f64 = 0.7;

/// Tells one press from two.
#[derive(Debug)]
pub struct Presses {
    last: (Press, f64),
}

impl Presses {
    pub const fn new() -> Presses {
        Presses { last: (Press::Nothing, 0.0) }
    }

    /// `at` is when the key went down, in seconds on any steady clock.
    /// `can_record` is false where macOS is too old for it.
    pub fn press(&mut self, at: f64, now: Now, can_record: bool) -> Press {
        let since = at - self.last.1;
        let press = match (self.last.0, now) {
            (Press::Record | Press::Stop, _) if since < SETTLE => Press::Nothing,
            (_, Now::Recording) => Press::Stop,
            (Press::Snip, _) if can_record && since < DOUBLE => Press::Record,
            (_, Now::Snipping) => Press::Nothing,
            (_, Now::Idle) => Press::Snip,
        };
        if press != Press::Nothing {
            self.last = (press, at);
        }
        press
    }
}

impl Default for Presses {
    fn default() -> Presses {
        Presses::new()
    }
}

/// The longest side of a video. Text stays sharp, and it is as much as today's
/// models look at.
const LONGEST: f64 = 2560.0;
/// H.264 players stop here.
const LIMIT: f64 = 4096.0;

/// The pixels to record for a screen of `points` at `scale` pixels per point.
/// Never less than one pixel per point, or small text would blur.
pub fn video_size(points: Size, scale: f64) -> (usize, usize) {
    let native = points.w.max(points.h) * scale;
    let longest = native.min(LONGEST.max(native / scale)).min(LIMIT);
    let shrink = longest / native * scale;
    // Encoders want even numbers.
    let even = |v: f64| ((v * shrink / 2.0).round() as usize * 2).max(2);
    (even(points.w), even(points.h))
}

/// `0:07`, `12:34`, `1:02:03`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// As Finder says it: `840 KB`, `3.2 MB`, `120 MB`.
pub fn file_size(bytes: u64) -> String {
    let b = bytes as f64;
    match b {
        _ if b < 999_500.0 => format!("{:.0} KB", (b / 1e3).ceil()),
        _ if b < 9_950_000.0 => format!("{:.1} MB", b / 1e6),
        _ if b < 999_500_000.0 => format!("{:.0} MB", b / 1e6),
        _ => format!("{:.1} GB", b / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(w: f64, h: f64) -> Size {
        Size { w, h }
    }

    #[test]
    fn one_press_snips_at_once() {
        assert_eq!(Presses::new().press(100.0, Now::Idle, true), Press::Snip);
    }

    #[test]
    fn two_quick_presses_record_and_the_next_one_stops() {
        let mut p = Presses::new();
        assert_eq!(p.press(10.0, Now::Idle, true), Press::Snip);
        assert_eq!(p.press(10.2, Now::Snipping, true), Press::Record);
        assert_eq!(p.press(15.0, Now::Recording, true), Press::Stop);
        assert_eq!(p.press(20.0, Now::Idle, true), Press::Snip);
    }

    #[test]
    fn a_slow_second_press_leaves_the_snip_alone() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle, true);
        assert_eq!(p.press(10.6, Now::Snipping, true), Press::Nothing);
        assert_eq!(p.press(10.8, Now::Snipping, true), Press::Nothing, "counts from the first press");
        assert_eq!(p.press(12.0, Now::Idle, true), Press::Snip);
    }

    #[test]
    fn extra_taps_neither_stop_nor_restart() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle, true);
        p.press(10.2, Now::Snipping, true);
        assert_eq!(p.press(10.4, Now::Recording, true), Press::Nothing, "three taps still record");
        assert_eq!(p.press(12.0, Now::Recording, true), Press::Stop);
        assert_eq!(p.press(12.2, Now::Idle, true), Press::Nothing, "stopping with two taps takes no snip");
        assert_eq!(p.press(13.0, Now::Idle, true), Press::Snip);
    }

    #[test]
    fn without_recording_a_second_press_is_ignored() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle, false);
        assert_eq!(p.press(10.2, Now::Snipping, false), Press::Nothing);
    }

    #[test]
    fn videos_are_sharp_even_and_playable() {
        // A 14-inch and a 16-inch MacBook Pro: smaller than native, more than one pixel per point.
        assert_eq!(video_size(size(1512.0, 982.0), 2.0), (2560, 1662));
        assert_eq!(video_size(size(1728.0, 1117.0), 2.0), (2560, 1654));
        // Small screens stay as they are.
        assert_eq!(video_size(size(1920.0, 1080.0), 1.0), (1920, 1080));
        assert_eq!(video_size(size(1080.0, 1920.0), 1.0), (1080, 1920));
        // A 6K display keeps one pixel per point. A wider one stops at the limit.
        assert_eq!(video_size(size(3008.0, 1692.0), 2.0), (3008, 1692));
        assert_eq!(video_size(size(5120.0, 1440.0), 1.0), (4096, 1152));
        assert_eq!(video_size(size(1365.0, 767.0), 1.0), (1366, 768));
    }

    #[test]
    fn describes_a_recording() {
        assert_eq!([clock(7.9), clock(754.0), clock(3723.0)], ["0:07", "12:34", "1:02:03"]);
        assert_eq!([file_size(100), file_size(840_000), file_size(3_240_000)], ["1 KB", "840 KB", "3.2 MB"]);
        assert_eq!(
            [file_size(999_900), file_size(120_400_000), file_size(2_500_000_000)],
            ["1.0 MB", "120 MB", "2.5 GB"]
        );
    }
}
