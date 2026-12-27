//! jshot's own screen recorder.
//!
//! Frames that did not change are never encoded, the encoder is told how screens
//! differ from films, and `jshot_core::mp4` writes the file as the recording
//! goes. So a recording takes little memory and little disk, however long it is.
//!
//! macOS supplies the two things no app can bring along: the pixels on screen
//! and the video chip. Like `capture`, this waits, so call it on a worker thread.

mod encoder;
mod screen;
mod voice;

use super::Screen;
use super::capture::{Error, TIMEOUT, timed_out};
use jshot_core::Size;
use jshot_core::mp4::{TICKS, Writer};
use jshot_core::recording::video_size;
use objc2_core_media::{CMClock, CMTime, CMTimeRoundingMethod};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub use voice::{level, sound};

type Movie = Writer<BufWriter<File>>;

/// The file, shared by the picture and the voice.
struct Output {
    /// Gone once the file is finished.
    movie: Mutex<Option<Movie>>,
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
    stream: screen::Stream,
    encoder: encoder::Encoder,
    voice: Option<voice::Voice>,
    output: Arc<Output>,
    events: Receiver<Event>,
    file: PathBuf,
    pub began: Instant,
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

/// Records `screen` into `file`, without any window of ours but `keep`. Returns once the first frame is in and, if
/// wanted, the microphone listens.
pub fn start(
    (screen, keep): (&Screen, u32),
    file: &Path,
    voice: bool,
    ended: impl Fn() + Send + Sync + 'static,
) -> Result<Recording, Error> {
    let failed = |e: std::io::Error| Error::Failed(e.to_string());
    let size = video_size(Size { w: screen.frame.w, h: screen.frame.h }, screen.scale);
    let (tx, events) = channel();
    let movie =
        Writer::new(BufWriter::with_capacity(1 << 18, File::create_new(file).map_err(failed)?)).map_err(failed)?;
    let output = Arc::new(Output { movie: Mutex::new(Some(movie)), events: tx, ended: Box::new(ended) });
    let out = output.clone();
    let microphone = voice.then(|| std::thread::spawn(move || voice::Voice::start(out)));
    let run = || {
        // Room for one waiting frame. When the encoder is behind, frames are skipped.
        let (frames, waiting) = sync_channel(1);
        let encoder = encoder::Encoder::start(size, waiting, output.clone())?;
        let stream = screen::Stream::start((screen.id, keep), size, frames, output.clone())?;
        let why = match events.recv_timeout(TIMEOUT) {
            Ok(Event::FirstFrame) => return Ok((stream, encoder)),
            Ok(Event::Failed(e)) => e,
            Err(e) => timed_out(e),
        };
        stream.stop();
        Err(why)
    };
    let running = run();
    let voice = microphone.and_then(|m| m.join().ok()?);
    match running {
        Ok((stream, encoder)) => {
            Ok(Recording { stream, encoder, voice, output, events, file: file.into(), began: Instant::now() })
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
        self.voice.is_some()
    }

    /// Stops, and waits until the file is complete.
    pub fn stop(self) -> Result<Video, Error> {
        let end = now();
        let silent = self.has_voice() && !sound();
        self.stream.stop();
        drop(self.voice);
        self.encoder.finish();
        let movie = self.output.movie.lock().unwrap().take();
        let done = movie.ok_or(Error::Failed("the file is gone".into()))?.finish(end);
        let failed = self.events.try_iter().find_map(|e| if let Event::Failed(e) = e { Some(e) } else { None });
        match (done, failed) {
            (Ok((seconds, bytes)), _) => Ok(Video { file: self.file, seconds, bytes, silent }),
            (_, Some(e)) => Err(e),
            (Err(e), None) => Err(Error::Failed(e.to_string())),
        }
    }
}
