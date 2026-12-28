//! The rules of screen recording: what a press of the shortcut means, how big
//! the video is, and how a recording is described.

use crate::geometry::{Rect, Size, rect};
use std::ops::Range;
use std::time::{Duration, Instant};

/// What a press of the shortcut asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Snip,
    /// The second of two quick presses. Any snip the first one began is off.
    Record,
    /// Pause the recording, or go on with it.
    Pause,
    /// The second of two quick presses. The video ends at the first one.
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

/// A second press this soon after the first starts a recording, or stops one. As
/// long as a double-click: nothing waits for it, so there is no need to be strict.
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
    pub fn press(&mut self, at: f64, now: Now) -> Press {
        let since = at - self.last.1;
        let press = match (self.last.0, now) {
            (Press::Record | Press::Stop, _) if since < SETTLE => Press::Nothing,
            (Press::Pause, Now::Recording) if since < DOUBLE => Press::Stop,
            (_, Now::Recording) => Press::Pause,
            (Press::Snip, Now::Snipping) if since < DOUBLE => Press::Record,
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

/// The clock of a video: that of the Mac, except that it stands still in a pause.
#[derive(Debug, Default)]
pub struct Film {
    /// The pauses that are over: from and until.
    pauses: Vec<(i64, i64)>,
    /// When the current one began.
    paused: Option<i64>,
}

impl Film {
    pub fn pause(&mut self, at: i64) {
        self.paused.get_or_insert(at);
    }

    pub fn go_on(&mut self, at: i64) {
        if let Some(from) = self.paused.take() {
            self.pauses.push((from, at.max(from)));
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    fn pauses(&self) -> impl Iterator<Item = (i64, i64)> {
        self.pauses.iter().copied().chain(self.paused.map(|from| (from, i64::MAX)))
    }

    /// The time in the video. All of a pause is the moment it began.
    pub fn time(&self, at: i64) -> i64 {
        at - self.pauses().map(|(from, until)| (at.min(until) - from).max(0)).sum::<i64>()
    }

    /// Which of `n` samples of sound, spoken from `from` until `until`, belong in
    /// the video. They come in short pieces, so a pause takes the end of one or
    /// the start of another.
    pub fn heard(&self, from: i64, until: i64, n: usize) -> Range<usize> {
        let kept = (self.time(until) - self.time(from)) as usize * n / (until - from).max(1) as usize;
        if self.pauses().any(|(p, end)| (p..end).contains(&from)) { n - kept..n } else { 0..kept }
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

/// Where a screen of `points` goes in a video that began on another one: in the
/// middle and as large as fits, in pixels.
pub fn placed(points: Size, (width, height): (usize, usize)) -> Rect {
    let (width, height) = (width as f64, height as f64);
    let k = (width / points.w).min(height / points.h);
    // Colour has half the pixels of brightness, so edges go on even ones.
    let even = |v: f64| (v / 2.0).round() * 2.0;
    let (w, h) = (even(points.w * k).min(width), even(points.h * k).min(height));
    rect(even((width - w) / 2.0), even((height - h) / 2.0), w, h)
}

/// The pointer has to stay on another screen this long before the video goes
/// there. Shooting past an edge does not count.
const STAY: Duration = Duration::from_millis(150);

/// Tells when the video should follow the pointer to another screen.
#[derive(Debug)]
pub struct Follow {
    on: u32,
    since: Instant,
}

impl Follow {
    pub fn new(screen: u32, at: Instant) -> Follow {
        Follow { on: screen, since: at }
    }

    /// The pointer is on `screen`. Returns whether it has been for a while.
    pub fn stays(&mut self, screen: u32, at: Instant) -> bool {
        if self.on != screen {
            *self = Follow::new(screen, at);
        }
        at.duration_since(self.since) >= STAY
    }
}

/// How long videos stay before they go to the Trash. Long enough to paste one again.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The name of a video that starts at this year, month, day, hour, minute and
/// second. `n` tells those of the same second apart.
pub fn video_name([y, mo, d, h, mi, s]: [i32; 6], n: u32) -> String {
    let again = if n < 2 { String::new() } else { format!("-{n}") };
    format!("jshot-{y:04}-{mo:02}-{d:02}-{h:02}.{mi:02}.{s:02}{again}.mp4")
}

/// Whether a file may go to the Trash. Only a video with the very name jshot gave
/// it: whoever renames one wants to keep it.
pub fn is_outdated(name: &str, age: Duration) -> bool {
    let Some(time) = name.strip_prefix("jshot-").and_then(|n| n.strip_suffix(".mp4")) else { return false };
    let shape: String = time.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    let again = shape.strip_prefix("0000-00-00-00.00.00");
    let ours = again.is_some_and(|a| {
        a.is_empty() || a.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b == b'0'))
    });
    ours && age > KEPT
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
        assert_eq!(Presses::new().press(100.0, Now::Idle), Press::Snip);
    }

    #[test]
    fn two_quick_presses_record_and_two_more_stop() {
        let mut p = Presses::new();
        assert_eq!(p.press(10.0, Now::Idle), Press::Snip);
        assert_eq!(p.press(10.2, Now::Snipping), Press::Record);
        assert_eq!(p.press(15.0, Now::Recording), Press::Pause, "does not wait for the second one");
        assert_eq!(p.press(15.2, Now::Recording), Press::Stop);
        assert_eq!(p.press(20.0, Now::Idle), Press::Snip);
    }

    #[test]
    fn one_press_pauses_and_the_next_one_goes_on() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle);
        p.press(10.2, Now::Snipping);
        for at in [15.0, 16.0, 30.0, 30.6] {
            assert_eq!(p.press(at, Now::Recording), Press::Pause);
        }
        assert_eq!(p.press(30.8, Now::Recording), Press::Stop, "from a pause too");
    }

    #[test]
    fn a_slow_second_press_leaves_the_snip_alone() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle);
        assert_eq!(p.press(10.6, Now::Snipping), Press::Nothing);
        assert_eq!(p.press(10.8, Now::Snipping), Press::Nothing, "counts from the first press");
        assert_eq!(p.press(12.0, Now::Idle), Press::Snip);
    }

    #[test]
    fn a_snip_that_is_done_is_not_half_a_double_press() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle);
        assert_eq!(p.press(10.4, Now::Idle), Press::Snip, "somebody is just very quick");
    }

    #[test]
    fn only_old_videos_of_ours_go() {
        let day = Duration::from_secs(24 * 60 * 60);
        let name = video_name([2026, 1, 2, 3, 4, 5], 1);
        assert_eq!(name, "jshot-2026-01-02-03.04.05.mp4");
        assert!(is_outdated(&name, day * 8));
        assert!(is_outdated(&video_name([2026, 1, 2, 3, 4, 5], 12), day * 8));
        assert!(!is_outdated(&name, day * 6));
        for kept in [
            "jshot-2026-01-02-03.04.05 login bug.mp4",
            "login bug.mp4",
            "jshot-2026-01-02-03.04.05.mov",
            "jshot-2026-01-02-03.04.05-.mp4",
            "jshot-2026-01-02-03.04.05-final.mp4",
            "jshot-2026-01-02-03.04.05 2.mp4",
            "my jshot-2026-01-02-03.04.05.mp4",
            "jshot-.mp4",
            "",
        ] {
            assert!(!is_outdated(kept, day * 1000), "{kept}");
        }
    }

    #[test]
    fn extra_taps_neither_stop_nor_restart() {
        let mut p = Presses::new();
        p.press(10.0, Now::Idle);
        p.press(10.2, Now::Snipping);
        assert_eq!(p.press(10.4, Now::Recording), Press::Nothing, "three taps still record");
        p.press(12.0, Now::Recording);
        assert_eq!(p.press(12.2, Now::Recording), Press::Stop);
        assert_eq!(p.press(12.4, Now::Idle), Press::Nothing, "stopping with three taps takes no snip");
        assert_eq!(p.press(13.0, Now::Idle), Press::Snip);
    }

    #[test]
    fn a_pause_takes_no_time_in_the_video() {
        let mut f = Film::default();
        assert_eq!(f.time(100), 100);
        f.pause(200);
        f.pause(250); // already paused
        assert!(f.is_paused());
        assert_eq!([f.time(150), f.time(200), f.time(900)], [150, 200, 200]);
        f.go_on(1000);
        f.go_on(1100); // already going
        assert!(!f.is_paused());
        assert_eq!([f.time(150), f.time(700), f.time(1000), f.time(1010)], [150, 200, 200, 210]);
        f.pause(1100);
        f.go_on(2000);
        assert_eq!([f.time(1100), f.time(1500), f.time(2001)], [300, 300, 301]);
    }

    #[test]
    fn nothing_said_in_a_pause_is_heard() {
        let mut f = Film::default();
        assert_eq!(f.heard(0, 100, 50), 0..50);
        f.pause(1000);
        assert_eq!(f.heard(960, 1060, 50), 0..20, "until the pause");
        assert_eq!(f.heard(1000, 1100, 50), 50..50, "none of it");
        assert_eq!(f.heard(900, 1000, 50), 0..50, "all of it, though it came late");
        f.go_on(2000);
        assert_eq!(f.heard(1940, 2040, 50), 30..50, "from the end of the pause");
        assert_eq!(f.heard(1500, 1600, 50), 50..50);
        assert_eq!(f.heard(2000, 2100, 50), 0..50);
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
    fn another_screen_fits_into_the_video() {
        // From a MacBook to a wide display, and the other way round.
        assert_eq!(placed(size(1920.0, 1080.0), (2560, 1600)), rect(0.0, 80.0, 2560.0, 1440.0));
        assert_eq!(placed(size(1440.0, 900.0), (1920, 1080)), rect(96.0, 0.0, 1728.0, 1080.0));
        // An upright one.
        assert_eq!(placed(size(1080.0, 1920.0), (1920, 1080)), rect(656.0, 0.0, 608.0, 1080.0));
        // The one it began on fills it, though its size was rounded.
        assert_eq!(placed(size(1512.0, 982.0), (2560, 1662)), rect(0.0, 0.0, 2560.0, 1662.0));
        assert_eq!(placed(size(1365.0, 767.0), (1366, 768)), rect(0.0, 0.0, 1366.0, 768.0));
    }

    #[test]
    fn the_video_follows_a_pointer_that_stays() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut f = Follow::new(1, start);
        assert!(!f.stays(2, at(1000)), "just arrived");
        assert!(!f.stays(2, at(1100)));
        assert!(!f.stays(1, at(1200)), "went back");
        assert!(!f.stays(2, at(1300)), "counts from the start again");
        assert!(f.stays(2, at(1500)));
        assert!(!f.stays(3, at(1600)));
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
