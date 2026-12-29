//! Raw frames of one display at a time. macOS sends one only when something changed.

use super::super::capture::{Content, Error, TIMEOUT, timed_out};
use super::super::{Screen, cg_rect};
use super::encoder::Feed;
use super::{Output, ticks};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use jshot_core::Size;
use jshot_core::recording::placed;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGColor, kCGColorBlack, kCGColorSpaceSRGB, kCGDisplayStreamYCbCrMatrix_ITU_R_709_2};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{CVImageBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Smooth enough to follow a pointer, and half the work of 60.
pub const FRAMES_PER_SECOND: i32 = 30;

/// How often to look for the window to leave out. Each look takes some 10 ms.
const LOOKS: usize = 10;

/// The pixels of a frame, which stay with the window server, and its time.
pub struct Frame(pub CFRetained<CVImageBuffer>, pub i64);
// Safety: nobody writes to a frame once it has been handed out.
unsafe impl Send for Frame {}

/// Films one screen, and can turn to another.
pub struct Camera {
    /// Of the video, in pixels. It stays the same on every screen.
    size: (usize, usize),
    /// The window to leave out. Kept, because macOS does not list it while it is hidden.
    without: Option<Retained<SCWindow>>,
    encoder: SyncSender<Feed>,
    output: Arc<Output>,
    /// One for all streams, so that their frames come one after the other.
    queue: DispatchRetained<DispatchQueue>,
    /// The number of the stream in the video. Older ones do not count any more.
    newest: AtomicU32,
    /// None once the recording is over.
    stream: Mutex<Option<Stream>>,
}
// Safety: ScreenCaptureKit objects may be used from any thread.
unsafe impl Send for Camera {}
unsafe impl Sync for Camera {}

struct Watch {
    camera: Arc<Camera>,
    number: u32,
    /// Hears of the first frame, or why there is none.
    began: SyncSender<Result<(), Error>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "JshotScreenWatch"]
    #[ivars = Watch]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl SCStreamDelegate for Watcher {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, _: &NSError) {
            let Watch { camera, number, .. } = self.ivars();
            if camera.newest.load(Ordering::SeqCst) == *number {
                (camera.output.ended)();
            }
        }
    }

    unsafe impl SCStreamOutput for Watcher {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn frame(&self, _: &SCStream, sample: &CMSampleBuffer, _: SCStreamOutputType) {
            // No pixels: macOS only says that nothing changed.
            let Some(pixels) = (unsafe { sample.image_buffer() }) else { return };
            let Watch { camera, number, began } = self.ivars();
            let before = camera.newest.fetch_max(*number, Ordering::SeqCst);
            if before > *number {
                return;
            }
            let frame = Feed::Frame(Frame(pixels, ticks(unsafe { sample.presentation_time_stamp() })));
            if before < *number {
                // The other screen may be still, and this its only frame. It must not be skipped.
                let _ = camera.encoder.send(frame);
            } else {
                let _ = camera.encoder.try_send(frame);
            }
            let _ = began.try_send(Ok(()));
        }
    }
);

struct Stream(Retained<SCStream>, #[allow(dead_code)] Retained<Watcher>);
// Safety: ScreenCaptureKit objects may be used from any thread.
unsafe impl Send for Stream {}

impl Camera {
    /// Returns once the first frame is in. Leaves the window `without` out, unless it is 0.
    pub(super) fn start(
        (screen, without): (&Screen, u32),
        size: (usize, usize),
        encoder: SyncSender<Feed>,
        output: Arc<Output>,
    ) -> Result<Arc<Camera>, Error> {
        let mut content = Content::load()?;
        let mut window = content.window(without);
        // The window just opened, and macOS may take a moment to list it. Without this, it
        // would be in the video now and then.
        for _ in 0..LOOKS {
            if window.is_some() || without == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            content = Content::load()?;
            window = content.window(without);
        }
        let camera = Arc::new(Camera {
            size,
            without: window,
            encoder,
            output,
            queue: DispatchQueue::new("jshot.frames", None),
            newest: AtomicU32::new(0),
            stream: Mutex::new(None),
        });
        let stream = Stream::start(&camera, &content, screen, 0)?;
        *camera.stream.lock().unwrap() = Some(stream);
        Ok(camera)
    }

    /// Films another screen from now on. The old one stays in the video until the
    /// first frame of the new one is there. Not twice at the same time.
    pub fn turn_to(self: &Arc<Camera>, screen: &Screen) -> Result<(), Error> {
        let number = self.newest.load(Ordering::SeqCst) + 1;
        let new = Stream::start(self, &Content::load()?, screen, number)?;
        let mut stream = self.stream.lock().unwrap();
        // If the recording ended in the meantime, the new one is not needed.
        let unneeded = if stream.is_some() { stream.replace(new) } else { Some(new) };
        drop(stream);
        unneeded.into_iter().for_each(Stream::stop);
        Ok(())
    }

    pub fn stop(&self) {
        let stream = self.stream.lock().unwrap().take();
        stream.into_iter().for_each(Stream::stop);
    }
}

impl Stream {
    fn start(camera: &Arc<Camera>, content: &Content, screen: &Screen, number: u32) -> Result<Stream, Error> {
        let filter = content.display_filter_without(screen.id, camera.without.as_deref())?;
        let (width, height) = camera.size;
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(width);
            config.setHeight(height);
            config.setScalesToFit(true);
            config.setDestinationRect(cg_rect(&placed(Size { w: screen.frame.w, h: screen.frame.h }, camera.size)));
            config.setBackgroundColor(&CGColor::constant_color(Some(kCGColorBlack)).unwrap());
            config.setCaptureResolution(SCCaptureResolutionType::Best);
            config.setMinimumFrameInterval(CMTime::new(1, FRAMES_PER_SECOND));
            // What H.264 is made of, at a third of the memory of RGB.
            config.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
            config.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
            config.setColorSpaceName(kCGColorSpaceSRGB);
            // One to fill, one with the encoder, one kept for when the screen is still.
            config.setQueueDepth(3);
            config.setShowsCursor(true);
        }
        let (began, first) = sync_channel(1);
        let watcher = Watcher::alloc().set_ivars(Watch { camera: camera.clone(), number, began: began.clone() });
        let watcher: Retained<Watcher> = unsafe { msg_send![super(watcher), init] };
        let stream = unsafe {
            let delegate = Some(ProtocolObject::from_ref(&*watcher));
            SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, delegate)
        };
        unsafe {
            let to = ProtocolObject::from_ref(&*watcher);
            stream.addStreamOutput_type_sampleHandlerQueue_error(to, SCStreamOutputType::Screen, Some(&camera.queue))
        }
        .map_err(|e| Error::new(Retained::as_ptr(&e).cast_mut()))?;
        let done = RcBlock::new(move |e: *mut NSError| {
            if !e.is_null() {
                let _ = began.try_send(Err(Error::new(e)));
            }
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&done)) };
        let stream = Stream(stream, watcher);
        match first.recv_timeout(TIMEOUT).map_err(timed_out).and_then(|r| r) {
            Ok(()) => Ok(stream),
            Err(e) => {
                stream.stop();
                Err(e)
            }
        }
    }

    fn stop(self) {
        let (tx, rx) = sync_channel(1);
        // An error here only says that it had stopped already.
        let done = RcBlock::new(move |_: *mut NSError| {
            let _ = tx.try_send(());
        });
        unsafe { self.0.stopCaptureWithCompletionHandler(Some(&done)) };
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
}
