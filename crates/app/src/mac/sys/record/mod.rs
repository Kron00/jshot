//! jshot's own screen recorder.
//!
//! Frames that did not change are never encoded, the encoder is told how screens
//! differ from films, and `jshot_core::mp4` writes the file as the recording
//! goes. So a recording takes little memory and little disk, however long it is.
//!
//! macOS supplies the two things no app can bring along: the pixels on screen
//! and the video chip. Like `capture`, this waits, so call it on a worker thread.

mod chip;
mod encoder;
mod screen;
mod voice;

use super::Screen;
use super::capture::{Error, TIMEOUT, timed_out};
use jshot_core::Size;
use jshot_core::mp4::{TICKS, Writer};
use jshot_core::recording::{Film, video_size};
use objc2_core_media::{CMClock, CMTime, CMTimeRoundingMethod};
use std::cell::Cell;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex};

pub use screen::Camera;
pub use voice::{level, sound};

type Movie = Writer<BufWriter<File>>;

/// The file, shared by the picture and the voice.
struct Output {
    /// Gone once the file is finished.
    movie: Mutex<Option<Movie>>,
    /// Its clock.
    film: Mutex<Film>,
    events: Sender<Event>,
    /// Runs when the recording cannot go on.
    ended: Box<dyn Fn() + Send + Sync>,
}

enum Event {
    FirstFrame,
    Failed(Error),
}

impl Output {
    fn write(&self, f: impl FnOnce(&mut Movie) -> std::io::Result<()>) {
        let mut movie = self.movie.lock().unwrap();
        if let Some(m) = movie.as_mut()
            && let Err(e) = f(m)
        {
            // Whatever is on disk so far may still be whole. `stop` finds out.
            drop(movie);
            self.fail(Error::Failed(e.to_string()));
        }
    }

    fn fail(&self, e: Error) {
        let _ = self.events.send(Event::Failed(e));
        (self.ended)();
    }
}

/// Ticks on the clock that macOS stamps frames and sound with.
fn ticks(t: CMTime) -> i64 {
    unsafe { t.convert_scale(TICKS as i32, CMTimeRoundingMethod::RoundHalfAwayFromZero) }.value
}

fn now() -> i64 {
    ticks(unsafe { CMClock::host_time_clock().time() })
}

/// A recording that is running.
pub struct Recording {
    camera: Arc<Camera>,
    encoder: encoder::Encoder,
    switch: Switch,
    events: Receiver<Event>,
    file: PathBuf,
    began: i64,
    /// The time in the video when it was last paused or went on.
    toggled: Cell<Option<i64>>,
    /// Where it ends, if that is not now.
    end: Cell<Option<i64>>,
}

/// Pauses a recording and goes on with it.
#[derive(Clone)]
pub struct Switch {
    output: Arc<Output>,
    voice: Arc<Mutex<Option<voice::Voice>>>,
    encoder: SyncSender<encoder::Feed>,
    /// What the user wants. The film only goes on once the microphone listens.
    paused: Arc<AtomicBool>,
}

impl Switch {
    /// Brings the microphone in line with what the user wants, which takes a moment,
    /// and then goes on, if that is what they want. Returns whether the microphone works.
    pub fn settle(&self) -> bool {
        // One at a time. The last one finds the latest wish, whichever that is.
        let mut voice = self.voice.lock().unwrap();
        let paused = || self.paused.load(Ordering::SeqCst);
        if paused() {
            voice.iter_mut().for_each(voice::Voice::off);
        } else {
            // Without one the picture goes on.
            voice.take_if(|v| !v.on());
            let mut film = self.output.film.lock().unwrap();
            if !paused() {
                film.go_on(now());
                let _ = self.encoder.try_send(encoder::Feed::GoOn);
            }
        }
        voice.is_some()
    }
}

/// A finished video.
#[derive(Clone, Debug)]
pub struct Video {
    pub file: PathBuf,
    pub seconds: f64,
    pub bytes: u64,
    /// The microphone was on, but gave no sound at all.
    pub silent: bool,
}

/// Records `screen` into `file`, but not the window `without`. Returns once the first frame is in and, if
/// wanted, the microphone listens.
pub fn start(
    (screen, without): (&Screen, u32),
    file: &Path,
    voice: bool,
    ended: impl Fn() + Send + Sync + 'static,
) -> Result<Recording, Error> {
    let failed = |e: std::io::Error| Error::Failed(e.to_string());
    let size = video_size(Size { w: screen.frame.w, h: screen.frame.h }, screen.scale);
    let (tx, events) = channel();
    let movie =
        Writer::new(BufWriter::with_capacity(1 << 18, File::create_new(file).map_err(failed)?)).map_err(failed)?;
    let (movie, film) = (Mutex::new(Some(movie)), Mutex::default());
    let output = Arc::new(Output { movie, film, events: tx, ended: Box::new(ended) });
    let out = output.clone();
    let microphone = voice.then(|| std::thread::spawn(move || voice::Voice::start(out)));
    let run = || {
        let encoder = encoder::Encoder::start(size, output.clone())?;
        let camera = Camera::start((screen, without), size, encoder.feed.clone(), output.clone())?;
        let why = match events.recv_timeout(TIMEOUT) {
            Ok(Event::FirstFrame) => return Ok((camera, encoder)),
            Ok(Event::Failed(e)) => e,
            Err(e) => timed_out(e),
        };
        camera.stop();
        Err(why)
    };
    let running = run();
    let voice = microphone.and_then(|m| m.join().ok()?);
    match running {
        Ok((camera, encoder)) => {
            let (voice, encoder_feed) = (Arc::new(Mutex::new(voice)), encoder.feed.clone());
            let switch = Switch { output, voice, encoder: encoder_feed, paused: Arc::default() };
            Ok(Recording {
                camera,
                encoder,
                switch,
                events,
                file: file.into(),
                began: now(),
                toggled: Cell::new(None),
                end: Cell::new(None),
            })
        }
        Err(e) => {
            let _ = std::fs::remove_file(file);
            Err(e)
        }
    }
}

impl Recording {
    /// Whether the microphone is on.
    pub fn has_voice(&self) -> bool {
        self.switch.voice.lock().unwrap().is_some()
    }

    /// To turn to another screen, on a worker thread.
    pub fn camera(&self) -> Arc<Camera> {
        self.camera.clone()
    }

    /// The length of the video so far, in seconds.
    pub fn elapsed(&self) -> f64 {
        (self.switch.output.film.lock().unwrap().time(now()) - self.began) as f64 / TICKS as f64
    }

    pub fn is_paused(&self) -> bool {
        self.switch.output.film.lock().unwrap().is_paused()
    }

    /// Pauses at once, or gets ready to go on. For the rest, `settle` the switch on
    /// a worker thread.
    pub fn toggle(&self) -> Switch {
        let mut film = self.switch.output.film.lock().unwrap();
        let now = now();
        if !self.switch.paused.fetch_xor(true, Ordering::SeqCst) {
            film.pause(now);
        }
        self.toggled.set(Some(film.time(now)));
        self.switch.clone()
    }

    /// Makes the video end where it was last paused or went on.
    pub fn end_at_toggle(&self) {
        self.end.set(self.toggled.get());
    }

    /// Stops, and waits until the file is complete.
    pub fn stop(self) -> Result<Video, Error> {
        // From here on nothing goes on.
        self.switch.paused.store(true, Ordering::SeqCst);
        let end = self.end.get().unwrap_or_else(|| self.switch.output.film.lock().unwrap().time(now()));
        self.camera.stop();
        let voice = self.switch.voice.lock().unwrap().take();
        let silent = voice.is_some() && !sound();
        drop(voice);
        self.encoder.finish();
        let movie = self.switch.output.movie.lock().unwrap().take();
        let done = movie.ok_or(Error::Failed("The recording file is missing.".into()))?.finish(end);
        let failed = self.events.try_iter().find_map(|e| if let Event::Failed(e) = e { Some(e) } else { None });
        match (done, failed) {
            (Ok((seconds, bytes)), _) => Ok(Video { file: self.file, seconds, bytes, silent }),
            (_, Some(e)) => Err(e),
            (Err(e), None) => Err(Error::Failed(e.to_string())),
        }
    }
}
