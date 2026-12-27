//! Turns frames into H.264 on the video chip, set up for screens: long still
//! stretches, sharp text, and now and then a lot of movement.

use super::super::capture::Error;
use super::screen::{FRAMES_PER_SECOND, Frame};
use super::{Event, Output, now, ticks};
use jshot_core::mp4::{TICKS, Video};
use objc2_core_foundation::*;
use objc2_core_media::*;
use objc2_core_video::*;
use objc2_video_toolbox::*;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// From 0 to 1. Measured with text recognition on scrolling code: below 0.3 it
/// starts to misread, above it only the file grows.
const QUALITY: f64 = 0.3;
/// Frames between two that stand alone. Counted in frames, not in time: what
/// matters is how many a player must decode to get anywhere, and a still screen
/// has hardly any.
const KEY_EVERY: i32 = 300;

/// Frames the video chip may have at once. Each holds on to a whole picture. When
/// other apps keep the chip busy, frames are skipped instead of piling up.
const AT_ONCE: usize = 2;

struct Sink {
    output: Arc<Output>,
    /// Frames that the chip has right now.
    inside: AtomicUsize,
    size: (usize, usize),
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

struct Session {
    session: CFRetained<VTCompressionSession>,
    /// The encoder has a pointer to this.
    sink: Box<Sink>,
}
// Safety: only one thread at a time has it, and the sink may be shared.
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        // No call to `encoded` comes after this.
        unsafe { self.session.invalidate() };
    }
}

unsafe extern "C-unwind" fn encoded(
    sink: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // Safety: the session has our sink and is gone before it.
    let sink = unsafe { &*sink.cast::<Sink>() };
    sink.inside.fetch_sub(1, Ordering::Release);
    let Some(sample) = (unsafe { sample.as_ref() }) else {
        if status != 0 {
            sink.output.fail(Error::Failed(format!("Video encoding failed, error {status}.")));
        }
        return;
    };
    unsafe {
        let Some(data) = sample.data_buffer() else { return };
        let mut bytes = vec![0u8; data.data_length()];
        if bytes.is_empty() || data.copy_data_bytes(0, bytes.len(), NonNull::from(&mut bytes[..]).cast()) != 0 {
            return;
        }
        let show = sample.presentation_time_stamp();
        let decode = sample.decode_time_stamp();
        let decode = if decode.flags.contains(CMTimeFlags::Valid) { decode } else { show };
        let key = !depends_on_others(sample);
        sink.output.write(|movie| {
            let first = !movie.has_video();
            if first {
                let config = config(sample).ok_or(std::io::Error::other("Missing video configuration."))?;
                let (width, height) = (sink.size.0 as u16, sink.size.1 as u16);
                movie.set_video(Video { width, height, config });
            }
            movie.frame(&bytes, ticks(decode), ticks(show), key)?;
            if first {
                let _ = sink.output.events.send(Event::FirstFrame);
            }
            Ok(())
        });
    }
}

unsafe fn depends_on_others(sample: &CMSampleBuffer) -> bool {
    unsafe {
        let Some(all) = sample.sample_attachments_array(false) else { return false };
        if all.count() == 0 {
            return false;
        }
        let first = all.value_at_index(0).cast::<CFDictionary>();
        let value = (*first).value(std::ptr::from_ref(kCMSampleAttachmentKey_NotSync).cast());
        value.cast::<CFBoolean>().as_ref().is_some_and(CFBoolean::value)
    }
}

/// What a player needs to know before the first frame, as the encoder wrote it.
unsafe fn config(sample: &CMSampleBuffer) -> Option<Vec<u8>> {
    unsafe {
        let format = sample.format_description()?;
        let atoms = format.extension(kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms)?;
        let atoms = atoms.downcast_ref::<CFDictionary>()?;
        let name = CFString::from_static_str("avcC");
        let data = atoms.value(std::ptr::from_ref(&*name).cast()).cast::<CFData>().as_ref()?;
        Some(data.to_vec())
    }
}

impl Session {
    fn new(size: (usize, usize), output: Arc<Output>) -> Result<Session, Error> {
        let sink = Box::new(Sink { output, inside: AtomicUsize::new(0), size });
        let mut session = null_mut();
        let status = unsafe {
            VTCompressionSession::create(
                None,
                size.0 as i32,
                size.1 as i32,
                kCMVideoCodecType_H264,
                None,
                None,
                None,
                Some(encoded),
                std::ptr::from_ref(&*sink).cast_mut().cast(),
                NonNull::from(&mut session),
            )
        };
        let Some(session) = NonNull::new(session).filter(|_| status == 0) else {
            return Err(Error::Failed(format!("Couldn’t start the video encoder, error {status}.")));
        };
        let s = Session { session: unsafe { CFRetained::from_raw(session) }, sink };
        // An older chip may not know all of these. It still makes a good video without.
        let set = |key: &CFString, value: &CFType| {
            let _ = unsafe { VTSessionSetProperty(&s.session, key, Some(value)) };
        };
        unsafe {
            set(kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel);
            set(kVTCompressionPropertyKey_H264EntropyMode, kVTH264EntropyMode_CABAC);
            set(kVTCompressionPropertyKey_Quality, &CFNumber::new_f64(QUALITY));
            set(kVTCompressionPropertyKey_MaxKeyFrameInterval, &CFNumber::new_i32(KEY_EVERY));
            // For films this saves space. For screens it costs space, and memory too.
            set(kVTCompressionPropertyKey_AllowFrameReordering, CFBoolean::new(false));
            set(kVTCompressionPropertyKey_RealTime, CFBoolean::new(false));
            set(kVTCompressionPropertyKey_ExpectedFrameRate, &CFNumber::new_i32(FRAMES_PER_SECOND));
            set(kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_ITU_R_709_2);
            set(kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_sRGB);
            set(kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2);
        }
        Ok(s)
    }

    fn encode(&self, pixels: &CVImageBuffer, at: i64) {
        for _ in 0..200 {
            if self.sink.inside.load(Ordering::Acquire) < AT_ONCE {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let none = unsafe { kCMTimeInvalid };
        let at = unsafe { CMTime::new(at, TICKS as i32) };
        self.sink.inside.fetch_add(1, Ordering::Relaxed);
        let status = unsafe { self.session.encode_frame(pixels, at, none, None, null_mut(), null_mut()) };
        if status != 0 {
            self.sink.inside.fetch_sub(1, Ordering::Relaxed);
            // Better to stop and save than to go on without a picture.
            self.sink.output.fail(Error::Failed(format!("Video encoding failed, error {status}.")));
        }
    }

    fn finish(&self) {
        unsafe { self.session.complete_frames(kCMTimeInvalid) };
    }
}

/// Whether two frames show the same. While a window is left out of the video, macOS
/// sends 30 frames a second even if nothing changes, and its list of what changed
/// is not complete. So this looks for itself. Every other row is enough: what
/// hides between them comes along when the last frame goes in again.
fn same(a: &CVImageBuffer, b: &CVImageBuffer) -> bool {
    let read = CVPixelBufferLockFlags::ReadOnly;
    // Safety: both stay locked while their pixels are read, and nobody writes to them.
    unsafe {
        if CVPixelBufferLockBaseAddress(a, read) != 0 {
            return false;
        }
        let same = CVPixelBufferLockBaseAddress(b, read) == 0 && {
            let same = (0..CVPixelBufferGetPlaneCount(a)).all(|p| {
                let plane = |i| {
                    let start = CVPixelBufferGetBaseAddressOfPlane(i, p).cast::<u8>().cast_const();
                    (start, CVPixelBufferGetBytesPerRowOfPlane(i, p))
                };
                let ((a_start, a_row), (b_start, b_row)) = (plane(a), plane(b));
                // Brightness has one byte for each pixel, colour has two for every other one.
                let width = CVPixelBufferGetWidthOfPlane(a, p) * if p == 0 { 1 } else { 2 };
                (0..CVPixelBufferGetHeightOfPlane(a, p)).step_by(2).all(|y| {
                    let a = std::slice::from_raw_parts(a_start.add(y * a_row), width);
                    let b = std::slice::from_raw_parts(b_start.add(y * b_row), width);
                    a == b
                })
            });
            CVPixelBufferUnlockBaseAddress(b, read);
            same
        };
        CVPixelBufferUnlockBaseAddress(a, read);
        same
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
        let session = Session::new(size, output.clone())?;
        let (feed, fed) = sync_channel(1);
        let run = move || {
            let mut last: Option<Frame> = None;
            // When the last frame goes in again, if nothing changes until then.
            let mut again = Instant::now();
            let mut paused = false;
            let mut latest = i64::MIN;
            loop {
                let wait = match last {
                    _ if paused => Duration::MAX,
                    Some(_) => again.saturating_duration_since(Instant::now()),
                    None => STILL,
                };
                // What to do with the last frame, and as of when.
                let (at, calm) = match (fed.recv_timeout(wait), &mut last) {
                    // Only kept, for the end of the pause.
                    (Ok(Feed::Frame(f)), l) if paused && output.film.lock().unwrap().is_paused() => {
                        *l = Some(f);
                        continue;
                    }
                    (Ok(Feed::Frame(f)), Some(l)) if !paused && same(&f.0, &l.0) => {
                        // The newer one, for what `same` may have overlooked.
                        *l = f;
                        continue;
                    }
                    (Ok(Feed::Frame(f)), l) => (l.insert(f).1, CALM),
                    // The picture may have changed in the pause.
                    (Ok(Feed::GoOn), _) => (now(), CALM),
                    (Err(RecvTimeoutError::Timeout), _) => (now(), STILL),
                    (Ok(Feed::Stop) | Err(RecvTimeoutError::Disconnected), _) => break,
                };
                let film = output.film.lock().unwrap();
                paused = film.is_paused();
                let at = film.time(at);
                drop(film);
                if let Some(Frame(pixels, _)) = &last
                    && !paused
                {
                    again = Instant::now() + calm;
                    // Frames come a little late, so one may be older than the last.
                    latest = at.max(latest + 1);
                    objc2::rc::autoreleasepool(|_| session.encode(pixels, latest));
                }
            }
            session.finish();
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
