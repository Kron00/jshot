//! Turns frames into H.264: screens on our own, films on the video chip.

use super::super::capture::Error;
use super::chip::Chip;
use super::screen::{FRAMES_PER_SECOND, Frame};
use super::{Event, Output, now};
use jshot_core::h264::{self, Change, Films, Graft, Picture};
use jshot_core::mp4::{TICKS, Video};
use objc2_core_video::*;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Frames between two that stand alone. Counted in frames, not in time: what
/// matters is how many a player must decode to get anywhere, and a still screen
/// has hardly any.
const KEY_EVERY: i32 = 300;
/// After this many, a frame that shows a new scene stands alone, as it costs the same.
const KEY_AFTER: i32 = 60;

/// Asks for a fast core. On a slow one, frames take so long that some would be skipped.
fn hurry() {
    // Safety: it only concerns this thread. If it fails, things are just slower.
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0) };
}

/// What the encoder gets to hear.
pub enum Feed {
    Frame(Frame),
    /// A pause is over.
    GoOn,
    Stop,
}

pub struct Encoder {
    /// Has room for one frame that waits. When the encoder is behind, frames are skipped.
    pub feed: SyncSender<Feed>,
    thread: JoinHandle<()>,
}

/// A frame whose pixels can be read. Opening one takes a while, so it stays open.
struct Pixels(Frame);

impl Pixels {
    fn of(frame: Frame) -> Option<Pixels> {
        // Safety: `drop` ends this.
        let status = unsafe { CVPixelBufferLockBaseAddress(&frame.0, CVPixelBufferLockFlags::ReadOnly) };
        (status == 0).then_some(Pixels(frame))
    }

    fn picture(&self) -> Picture<'_> {
        let pixels = &self.0.0;
        let plane = |p| {
            let row = CVPixelBufferGetBytesPerRowOfPlane(pixels, p);
            let start = CVPixelBufferGetBaseAddressOfPlane(pixels, p).cast::<u8>().cast_const();
            // Safety: the pixels stay where they are until `drop`, and nobody writes to them.
            (unsafe { std::slice::from_raw_parts(start, row * CVPixelBufferGetHeightOfPlane(pixels, p)) }, row)
        };
        let ((y, y_row), (c, c_row)) = (plane(0), plane(1));
        Picture { y, y_row, c, c_row }
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        unsafe { CVPixelBufferUnlockBaseAddress(&self.0.0, CVPixelBufferLockFlags::ReadOnly) };
    }
}

struct Maker {
    size: (usize, usize),
    output: Arc<Output>,
    own: h264::Encoder,
    films: Films,
    /// While a film plays.
    chip: Option<Chip>,
    /// How frames of the chip fit in.
    graft: Option<Graft>,
    /// Whether the chip is of no use.
    alone: bool,
    /// Frames since the last one that stands alone.
    since_key: i32,
    /// When it last looked at the screen, when that last changed, and when the last frame
    /// shows.
    looked: i64,
    changed: i64,
    latest: i64,
    /// Which rows it looks at next.
    turn: usize,
}

impl Maker {
    fn write(&mut self, bytes: &[u8], at: i64, key: bool) {
        // Frames come a little late, so one may be older than the last.
        self.latest = at.max(self.latest + 1);
        self.since_key = if key { 0 } else { self.since_key + 1 };
        let (at, (width, height)) = (self.latest, self.size);
        self.output.write(|movie| {
            let first = !movie.has_video();
            if first {
                movie.set_video(Video { width: width as u16, height: height as u16, config: self.own.config() });
            }
            movie.frame(bytes, at, at, key)?;
            if first {
                let _ = self.output.events.send(Event::FirstFrame);
            }
            Ok(())
        });
    }

    /// Encodes a frame if it differs from the one before. Returns whether it did.
    fn frame(&mut self, frame: &Pixels, before: Option<&Pixels>, at: i64) -> bool {
        let now = frame.picture();
        let Some(before) = before.map(Pixels::picture) else {
            let bytes = self.own.key(&now);
            self.write(&bytes, at, true);
            return true;
        };
        let change = Change::between(&now, &before, self.size, self.turn);
        let frames = |ticks: i64| (ticks * i64::from(FRAMES_PER_SECOND) + TICKS / 2) / TICKS;
        let film = self.films.look(change.as_ref(), frames(at - self.looked).clamp(1, 60) as u8);
        self.looked = at;
        self.turn += 1;
        let Some(change) = change else { return false };
        let soon = frames(at - self.changed) <= 2;
        self.changed = at;
        // On a display that is scaled to fit, nothing moves by whole pixels, and the chip is
        // better at that. So it goes on until our own encoder has something to gain.
        let stays = self.chip.is_some() && !change.has_moves() && self.since_key < KEY_EVERY;
        if (film || stays) && !self.alone && self.film(frame, at) {
            return true;
        }
        let back = self.chip.take().is_some();
        let new = self.since_key >= KEY_AFTER && change.is_new_scene();
        let key = back || new || self.since_key >= KEY_EVERY;
        let bytes = if key { self.own.key(&now) } else { self.own.change(&now, &before, &change, soon) };
        self.write(&bytes, at, key);
        true
    }

    /// Encodes the last frame again, once nothing changes any more. That is when it
    /// gets sharp.
    fn again(&mut self, frame: &Pixels, at: i64) {
        if self.chip.is_some() {
            self.film(frame, at);
        } else {
            let bytes = self.own.sharpen(&frame.picture());
            self.write(&bytes, at, false);
        }
    }

    /// Lets the video chip encode a frame. Returns whether that worked.
    fn film(&mut self, frame: &Pixels, at: i64) -> bool {
        if self.chip.is_none() {
            self.chip = Chip::new(self.size, KEY_EVERY).ok();
        }
        let Some(Ok(made)) = self.chip.as_ref().map(|c| c.encode(&frame.0.0, at.max(self.latest + 1))) else {
            self.alone = true;
            return false;
        };
        let Some(made) = made else { return true };
        if made.key {
            let graft =
                Graft::new(&made.config, self.size).filter(|g| self.graft.as_ref().is_none_or(|old| old.goes_with(g)));
            let Some(graft) = graft else {
                self.alone = true;
                return false;
            };
            let config = self.own.config_with(&graft);
            self.output.write(|movie| {
                movie.set_video(Video { width: self.size.0 as u16, height: self.size.1 as u16, config });
                Ok(())
            });
            self.graft = Some(graft);
            self.own.rest();
        }
        let Some(bytes) = self.graft.as_mut().and_then(|g| self.own.graft(g, &made.bytes)) else {
            self.alone = true;
            return false;
        };
        self.write(&bytes, at, made.key);
        true
    }
}

/// Once the screen has been still this long, its last frame goes in again. The
/// encoder spends the calm on making it sharp.
const CALM: Duration = Duration::from_millis(150);
/// After that it goes in once in a while, at the price of a few bytes, so that
/// players always find a frame nearby.
const STILL: Duration = Duration::from_secs(1);

impl Encoder {
    pub fn start(size: (usize, usize), output: Arc<Output>) -> Result<Encoder, Error> {
        let (feed, fed) = sync_channel(1);
        let run = move || {
            hurry();
            let mut own = h264::Encoder::new(size);
            own.on_thread = hurry;
            let mut maker = Maker {
                size,
                output: output.clone(),
                own,
                films: Films::new(size),
                chip: None,
                graft: None,
                alone: false,
                since_key: 0,
                looked: 0,
                changed: 0,
                latest: i64::MIN,
                turn: 0,
            };
            let mut last: Option<Pixels> = None;
            // The latest one from a pause, for its end.
            let mut next: Option<Frame> = None;
            // When the last frame goes in again, if nothing changes until then.
            let mut again = Instant::now();
            let mut paused = false;
            loop {
                let wait = match last {
                    _ if paused => Duration::MAX,
                    Some(_) => again.saturating_duration_since(Instant::now()),
                    None => STILL,
                };
                let fed = fed.recv_timeout(wait);
                let film = output.film.lock().unwrap();
                paused = film.is_paused();
                let (frame, at) = match fed {
                    Ok(Feed::Frame(f)) if paused => {
                        next = Some(f);
                        continue;
                    }
                    Ok(Feed::Frame(f)) => {
                        let at = film.time(f.1);
                        (Some(f), at)
                    }
                    // The picture may have changed in the pause.
                    Ok(Feed::GoOn) => (next.take(), film.time(now())),
                    Err(RecvTimeoutError::Timeout) => (None, film.time(now())),
                    Ok(Feed::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                };
                drop(film);
                if paused {
                    continue;
                }
                objc2::rc::autoreleasepool(|_| match (frame.and_then(Pixels::of), &mut last) {
                    (Some(f), last) => {
                        // If they look the same, the old one stays, for a second look.
                        if maker.frame(&f, last.as_ref(), at) {
                            again = Instant::now() + CALM;
                            *last = Some(f);
                        }
                    }
                    (None, Some(last)) => {
                        maker.again(last, at);
                        again = Instant::now() + STILL;
                    }
                    (None, None) => {}
                });
            }
        };
        let thread = std::thread::Builder::new().name("jshot.encoder".into()).spawn(run);
        Ok(Encoder { feed, thread: thread.map_err(|e| Error::Failed(e.to_string()))? })
    }

    /// Call after the frames have stopped. Every frame is in the file when this returns.
    pub fn finish(self) {
        let _ = self.feed.send(Feed::Stop);
        let _ = self.thread.join();
    }
}
