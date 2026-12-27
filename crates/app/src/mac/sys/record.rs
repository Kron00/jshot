//! Screen recording through ScreenCaptureKit.
//!
//! macOS writes the file by itself: the frames go from the window server to the
//! video encoder without ever entering jshot, so a recording costs us next to
//! no memory or time. Like `capture`, this waits, so call it on a worker thread.

use super::Screen;
use super::capture::{Content, Error, TIMEOUT, timed_out};
use block2::RcBlock;
use jshot_core::Size;
use jshot_core::recording::video_size;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_media::CMTime;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_screen_capture_kit::*;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// Smooth enough to follow a pointer, and half the work of 60.
const FRAMES_PER_SECOND: i32 = 30;

/// Needs macOS 15.
pub fn available() -> bool {
    AnyClass::get(c"SCRecordingOutput").is_some()
}

enum Event {
    Started,
    Finished,
    Failed(Error),
}

struct Watch {
    events: Sender<Event>,
    /// Runs when macOS ends the recording by itself.
    ended: Box<dyn Fn() + Send + Sync>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "JshotRecordingWatch"]
    #[ivars = Watch]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl SCStreamDelegate for Watcher {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, _: &NSError) {
            (self.ivars().ended)();
        }
    }

    unsafe impl SCRecordingOutputDelegate for Watcher {
        #[unsafe(method(recordingOutputDidStartRecording:))]
        fn started(&self, _: &SCRecordingOutput) {
            let _ = self.ivars().events.send(Event::Started);
        }

        #[unsafe(method(recordingOutput:didFailWithError:))]
        fn failed(&self, _: &SCRecordingOutput, e: &NSError) {
            let _ = self.ivars().events.send(Event::Failed(Error::new(std::ptr::from_ref(e).cast_mut())));
            (self.ivars().ended)();
        }

        #[unsafe(method(recordingOutputDidFinishRecording:))]
        fn finished(&self, _: &SCRecordingOutput) {
            let _ = self.ivars().events.send(Event::Finished);
        }
    }
);

/// A recording that is running.
pub struct Recording {
    stream: Retained<SCStream>,
    output: Retained<SCRecordingOutput>,
    _watcher: Retained<Watcher>,
    events: Receiver<Event>,
    file: PathBuf,
    pub began: Instant,
}
// Safety: ScreenCaptureKit objects may be used from any thread, and only one
// thread at a time has this.
unsafe impl Send for Recording {}

/// A finished video.
#[derive(Clone, Debug)]
pub struct Video {
    pub file: PathBuf,
    pub seconds: f64,
    pub bytes: u64,
}

/// Records `screen` into `file`. Returns once the first frame is in.
pub fn start(
    screen: &Screen,
    file: &Path,
    voice: bool,
    ended: impl Fn() + Send + Sync + 'static,
) -> Result<Recording, Error> {
    let filter = Content::load()?.display_filter_without_us(screen.id)?;
    let (width, height) = video_size(Size { w: screen.frame.w, h: screen.frame.h }, screen.scale);
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(width);
        config.setHeight(height);
        config.setCaptureResolution(SCCaptureResolutionType::Best);
        config.setMinimumFrameInterval(CMTime::new(1, FRAMES_PER_SECOND));
        config.setShowsCursor(true);
        // A ring around every click: whoever watches sees what was pressed.
        config.setShowMouseClicks(true);
        config.setCaptureMicrophone(voice);
    }
    let (tx, events) = channel();
    let watcher = Watcher::alloc().set_ivars(Watch { events: tx.clone(), ended: Box::new(ended) });
    let watcher: Retained<Watcher> = unsafe { msg_send![super(watcher), init] };
    let settings = unsafe { SCRecordingOutputConfiguration::new() };
    unsafe { settings.setOutputURL(&NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()))) };
    let output = unsafe {
        let delegate = ProtocolObject::from_ref(&*watcher);
        SCRecordingOutput::initWithConfiguration_delegate(SCRecordingOutput::alloc(), &settings, delegate)
    };
    let stream = unsafe {
        let delegate = Some(ProtocolObject::from_ref(&*watcher));
        SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, delegate)
    };
    unsafe { stream.addRecordingOutput_error(&output) }.map_err(|e| Error::new(Retained::as_ptr(&e).cast_mut()))?;
    let done = RcBlock::new(move |e: *mut NSError| {
        if !e.is_null() {
            let _ = tx.send(Event::Failed(Error::new(e)));
        }
    });
    unsafe { stream.startCaptureWithCompletionHandler(Some(&done)) };
    let r = Recording { stream, output, _watcher: watcher, events, file: file.into(), began: Instant::now() };
    match r.events.recv_timeout(TIMEOUT).map_err(timed_out) {
        Ok(Event::Started) => Ok(Recording { began: Instant::now(), ..r }),
        Ok(Event::Finished) => Err(Error::Failed("the recording ended at once".into())),
        Ok(Event::Failed(e)) | Err(e) => {
            r.halt();
            let _ = std::fs::remove_file(file);
            Err(e)
        }
    }
}

impl Recording {
    fn halt(&self) {
        // An error here only says that it had stopped already.
        let done = RcBlock::new(|_: *mut NSError| {});
        unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&done)) };
    }

    /// Stops, and waits until the file is complete.
    pub fn stop(self) -> Result<Video, Error> {
        self.halt();
        loop {
            match self.events.recv_timeout(TIMEOUT).map_err(timed_out)? {
                Event::Started => continue,
                Event::Finished => break,
                Event::Failed(e) => return Err(e),
            }
        }
        let seconds = unsafe { self.output.recordedDuration().seconds() };
        let bytes = std::fs::metadata(&self.file).map_err(|e| Error::Failed(e.to_string()))?.len();
        Ok(Video { file: self.file, seconds, bytes })
    }
}
