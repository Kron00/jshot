//! The video chip. It is good at films, and nothing else makes them this cheaply.

use super::super::capture::Error;
use super::screen::FRAMES_PER_SECOND;
use jshot_core::mp4::TICKS;
use objc2_core_foundation::*;
use objc2_core_media::*;
use objc2_core_video::*;
use objc2_video_toolbox::*;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::Mutex;

/// From 0 to 1. Measured on a page with a film in it: from here on, it is closer to the
/// screen than a video at 2560 pixels and 0.3, both at rest and while it plays.
const QUALITY: f64 = 0.22;

/// A frame as the chip wrote it.
pub struct Made {
    pub bytes: Vec<u8>,
    /// Whether it stands alone.
    pub key: bool,
    /// The body of the `avcC` box.
    pub config: Vec<u8>,
}

/// The latest frame, or what went wrong.
type Slot = Mutex<Option<Result<Made, i32>>>;

pub struct Chip {
    session: CFRetained<VTCompressionSession>,
    /// The session has a pointer to this.
    slot: Box<Slot>,
}

impl Drop for Chip {
    fn drop(&mut self) {
        // No call to `made` comes after this.
        unsafe { self.session.invalidate() };
    }
}

unsafe extern "C-unwind" fn made(
    slot: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // Safety: the session has our slot and is gone before it.
    let slot = unsafe { &*slot.cast::<Slot>() };
    let made = unsafe { sample.as_ref().and_then(|s| read(s)) };
    *slot.lock().unwrap() = Some(made.ok_or(status));
}

unsafe fn read(sample: &CMSampleBuffer) -> Option<Made> {
    unsafe {
        let data = sample.data_buffer()?;
        let mut bytes = vec![0u8; data.data_length()];
        if bytes.is_empty() || data.copy_data_bytes(0, bytes.len(), NonNull::from(&mut bytes[..]).cast()) != 0 {
            return None;
        }
        Some(Made { bytes, key: !depends_on_others(sample), config: config(sample)? })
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

/// What a player needs to know before the first frame.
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

impl Chip {
    /// `key_every` is how many frames there may be between two that stand alone.
    pub fn new(size: (usize, usize), key_every: i32) -> Result<Chip, Error> {
        let slot = Box::new(Slot::default());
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
                Some(made),
                std::ptr::from_ref(&*slot).cast_mut().cast(),
                NonNull::from(&mut session),
            )
        };
        let Some(session) = NonNull::new(session).filter(|_| status == 0) else {
            return Err(Error::Failed(format!("Couldn’t start the video encoder, error {status}.")));
        };
        let chip = Chip { session: unsafe { CFRetained::from_raw(session) }, slot };
        // An older chip may not know all of these. It still makes a good video without.
        let set = |key: &CFString, value: &CFType| {
            let _ = unsafe { VTSessionSetProperty(&chip.session, key, Some(value)) };
        };
        unsafe {
            set(kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel);
            set(kVTCompressionPropertyKey_H264EntropyMode, kVTH264EntropyMode_CABAC);
            set(kVTCompressionPropertyKey_Quality, &CFNumber::new_f64(QUALITY));
            set(kVTCompressionPropertyKey_MaxKeyFrameInterval, &CFNumber::new_i32(key_every));
            // Our own frames have no place for a different order.
            set(kVTCompressionPropertyKey_AllowFrameReordering, CFBoolean::new(false));
            set(kVTCompressionPropertyKey_RealTime, CFBoolean::new(false));
            set(kVTCompressionPropertyKey_ExpectedFrameRate, &CFNumber::new_i32(FRAMES_PER_SECOND));
            set(kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_ITU_R_709_2);
            set(kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_sRGB);
            set(kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2);
        }
        Ok(chip)
    }

    /// Encodes a frame and waits for it. Nothing, if the chip left it out.
    pub fn encode(&self, pixels: &CVImageBuffer, at: i64) -> Result<Option<Made>, Error> {
        let status = unsafe {
            let (at, none) = (CMTime::new(at, TICKS as i32), kCMTimeInvalid);
            match self.session.encode_frame(pixels, at, none, None, null_mut(), null_mut()) {
                0 => self.session.complete_frames(none),
                e => e,
            }
        };
        match self.slot.lock().unwrap().take() {
            Some(Ok(made)) => Ok(Some(made)),
            Some(Err(0)) | None if status == 0 => Ok(None),
            other => {
                let status = other.and_then(Result::err).filter(|e| *e != 0).unwrap_or(status);
                Err(Error::Failed(format!("Video encoding failed, error {status}.")))
            }
        }
    }
}
