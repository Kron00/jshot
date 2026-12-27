//! Raw frames of one display. macOS sends one only when something changed.

use super::super::capture::{Content, Error};
use super::encoder::Feed;
use super::{Event, Output, ticks};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{kCGColorSpaceSRGB, kCGDisplayStreamYCbCrMatrix_ITU_R_709_2};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{CVImageBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::*;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

/// Smooth enough to follow a pointer, and half the work of 60.
pub const FRAMES_PER_SECOND: i32 = 30;

/// The pixels of a frame, which stay with the window server, and its time.
pub struct Frame(pub CFRetained<CVImageBuffer>, pub i64);
// Safety: nobody writes to a frame once it has been handed out.
unsafe impl Send for Frame {}

struct Watch {
    encoder: SyncSender<Feed>,
    output: Arc<Output>,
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
            (self.ivars().output.ended)();
        }
    }

    unsafe impl SCStreamOutput for Watcher {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn frame(&self, _: &SCStream, sample: &CMSampleBuffer, _: SCStreamOutputType) {
            // No pixels: macOS only says that nothing changed.
            if let Some(pixels) = unsafe { sample.image_buffer() } {
                let at = ticks(unsafe { sample.presentation_time_stamp() });
                let _ = self.ivars().encoder.try_send(Feed::Frame(Frame(pixels, at)));
            }
        }
    }
);

pub struct Stream(Retained<SCStream>, #[allow(dead_code)] Retained<Watcher>);
// Safety: ScreenCaptureKit objects may be used from any thread.
unsafe impl Send for Stream {}

impl Stream {
    pub fn start(
        (display, without): (u32, u32),
        (width, height): (usize, usize),
        encoder: SyncSender<Feed>,
        output: Arc<Output>,
    ) -> Result<Stream, Error> {
        let filter = Content::load()?.display_filter_without(display, without)?;
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(width);
            config.setHeight(height);
            config.setCaptureResolution(SCCaptureResolutionType::Best);
            config.setMinimumFrameInterval(CMTime::new(1, FRAMES_PER_SECOND));
            // The format the video chip wants, at a third of the memory of RGB.
            config.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
            config.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
            config.setColorSpaceName(kCGColorSpaceSRGB);
            // One to fill, one with the encoder, one kept for when the screen is still.
            config.setQueueDepth(3);
            config.setShowsCursor(true);
        }
        let watcher = Watcher::alloc().set_ivars(Watch { encoder, output: output.clone() });
        let watcher: Retained<Watcher> = unsafe { msg_send![super(watcher), init] };
        let stream = unsafe {
            let delegate = Some(ProtocolObject::from_ref(&*watcher));
            SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, delegate)
        };
        let queue = DispatchQueue::new("jshot.frames", None);
        unsafe {
            let to = ProtocolObject::from_ref(&*watcher);
            stream.addStreamOutput_type_sampleHandlerQueue_error(to, SCStreamOutputType::Screen, Some(&queue))
        }
        .map_err(|e| Error::new(Retained::as_ptr(&e).cast_mut()))?;
        let done = RcBlock::new(move |e: *mut NSError| {
            if !e.is_null() {
                let _ = output.events.send(Event::Failed(Error::new(e)));
            }
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&done)) };
        Ok(Stream(stream, watcher))
    }

    pub fn stop(self) {
        let (tx, rx) = sync_channel(1);
        // An error here only says that it had stopped already.
        let done = RcBlock::new(move |_: *mut NSError| {
            let _ = tx.try_send(());
        });
        unsafe { self.0.stopCaptureWithCompletionHandler(Some(&done)) };
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
}
