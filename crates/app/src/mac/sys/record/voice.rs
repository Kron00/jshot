//! The microphone: listens, evens out the voice and packs it as AAC.

use super::{Output, ticks};
use jshot_core::mp4::{self, PACKET, TICKS};
use jshot_core::voice::{RATE, Voice as Leveller};
use objc2_audio_toolbox::*;
use objc2_core_audio_types::*;
use objc2_core_media::CMClock;
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Clear speech. Speech models listen at less than this.
const BITS_PER_SECOND: u32 = 32_000;
/// Samples in one delivery, a twentieth of a second.
const DELIVERY: u32 = RATE / 20;

static LEVEL: AtomicU32 = AtomicU32::new(0);
static SOUND: AtomicBool = AtomicBool::new(false);

/// How loud the voice is right now, from 0 to 1.
pub fn level() -> f32 {
    f32::from_bits(LEVEL.load(Ordering::Relaxed))
}

/// Whether the microphone has given anything but zeros in this recording. Even an
/// empty room is never quite zero: only a microphone that is cut off is.
pub fn sound() -> bool {
    SOUND.load(Ordering::Relaxed)
}

struct State {
    output: Arc<Output>,
    leveller: Leveller,
    converter: AudioConverterRef,
    /// Samples that wait to be packed, and how many of them the converter has.
    samples: Vec<f32>,
    used: usize,
    /// No more samples will come.
    over: bool,
    /// When in the video the first sample was spoken, and how many came since.
    first: Option<i64>,
    heard: i64,
    /// The microphone was just turned on.
    fresh: bool,
}

pub struct Voice {
    /// Null while the microphone is off.
    queue: AudioQueueRef,
    state: *mut State,
}
// Safety: audio queues may be used from any thread, and the state is only
// touched by the queue's own thread until the queue is gone.
unsafe impl Send for Voice {}

fn format(id: u32, flags: u32, packet_bytes: u32, frames: u32, bits: u32) -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: f64::from(RATE),
        mFormatID: id,
        mFormatFlags: flags,
        mBytesPerPacket: packet_bytes,
        mFramesPerPacket: frames,
        mBytesPerFrame: packet_bytes,
        mChannelsPerFrame: 1,
        mBitsPerChannel: bits,
        mReserved: 0,
    }
}

/// What the microphone gives us.
fn pcm() -> AudioStreamBasicDescription {
    format(kAudioFormatLinearPCM, kAudioFormatFlagsNativeFloatPacked, 4, 1, 32)
}

impl Voice {
    /// `None` if the microphone does not work. The recording goes on without it.
    pub fn start(output: Arc<Output>) -> Option<Voice> {
        SOUND.store(false, Ordering::Relaxed);
        let mut pcm = pcm();
        let mut aac = format(kAudioFormatMPEG4AAC, 0, 0, PACKET, 0);
        let mut converter = null_mut();
        unsafe {
            if AudioConverterNew(NonNull::from(&mut pcm), NonNull::from(&mut aac), NonNull::from(&mut converter)) != 0 {
                return None;
            }
            let mut rate = BITS_PER_SECOND;
            AudioConverterSetProperty(converter, kAudioConverterEncodeBitRate, 4, NonNull::from(&mut rate).cast());
            let state = Box::into_raw(Box::new(State {
                output,
                leveller: Leveller::default(),
                converter,
                samples: Vec::with_capacity(DELIVERY as usize * 4),
                used: 0,
                over: false,
                first: None,
                heard: 0,
                fresh: false,
            }));
            let mut voice = Voice { queue: null_mut(), state };
            voice.on().then_some(voice)
        }
    }

    /// Turns the microphone on: the one that is the Mac's choice now. Returns false
    /// if it does not work.
    pub fn on(&mut self) -> bool {
        if !self.queue.is_null() {
            return true;
        }
        let mut pcm = pcm();
        let to = NonNull::from(&mut self.queue);
        unsafe {
            (*self.state).fresh = true;
            if AudioQueueNewInput(NonNull::from(&mut pcm), Some(delivered), self.state.cast(), None, None, 0, to) != 0 {
                return false;
            }
            for _ in 0..4 {
                let mut buffer = null_mut();
                if AudioQueueAllocateBuffer(self.queue, DELIVERY * 4, NonNull::from(&mut buffer)) == 0 {
                    AudioQueueEnqueueBuffer(self.queue, buffer, 0, null());
                }
            }
            AudioQueueStart(self.queue, null()) == 0
        }
    }

    /// Turns the microphone off, so that macOS shows it as off too.
    pub fn off(&mut self) {
        if !self.queue.is_null() {
            unsafe {
                AudioQueueStop(self.queue, true);
                AudioQueueDispose(self.queue, true);
            }
            self.queue = null_mut();
        }
        LEVEL.store(0, Ordering::Relaxed);
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.off();
        unsafe {
            // The queue is gone, so this is the only user of the state.
            let mut state = Box::from_raw(self.state);
            state.over = true;
            if state.first.is_some() {
                state.pack();
            }
            AudioConverterDispose(state.converter);
        }
    }
}

unsafe extern "C-unwind" fn delivered(
    state: *mut c_void,
    queue: AudioQueueRef,
    buffer: AudioQueueBufferRef,
    at: NonNull<AudioTimeStamp>,
    _: u32,
    _: *const AudioStreamPacketDescription,
) {
    // Safety: `Voice` keeps the state until the queue is gone.
    unsafe {
        let state = &mut *state.cast::<State>();
        let b = &*buffer;
        let samples =
            std::slice::from_raw_parts(b.mAudioData.cast::<f32>().as_ptr(), b.mAudioDataByteSize as usize / 4);
        if !samples.is_empty() {
            state.hear(samples, ticks(CMClock::make_host_time_from_system_units(at.as_ref().mHostTime)));
        }
        AudioQueueEnqueueBuffer(queue, buffer, 0, null());
    }
}

impl State {
    fn hear(&mut self, samples: &[f32], at: i64) {
        let (at, samples) = {
            let film = self.output.film.lock().unwrap();
            let until = at + samples.len() as i64 * TICKS / i64::from(RATE);
            (film.time(at), &samples[film.heard(at, until, samples.len())])
        };
        if samples.is_empty() {
            return;
        }
        let first = *self.first.get_or_insert_with(|| {
            let mut info = AudioConverterPrimeInfo { leadingFrames: 0, trailingFrames: 0 };
            let mut size = size_of_val(&info) as u32;
            let (size, to) = (NonNull::from(&mut size), NonNull::from(&mut info).cast());
            let known = unsafe { AudioConverterGetProperty(self.converter, kAudioConverterPrimeInfo, size, to) } == 0;
            let priming = if known { info.leadingFrames } else { 2112 };
            let voice = mp4::Voice { rate: RATE, bits_per_second: BITS_PER_SECOND, priming };
            self.output.write(|m| {
                m.set_voice(voice, at);
                Ok(())
            });
            at
        });
        if samples.iter().any(|s| *s != 0.0) {
            SOUND.store(true, Ordering::Relaxed);
        }
        // After a gap, such as a change of microphone, silence fills it, so that the
        // words stay with the picture.
        let mut missing = (at - first) * i64::from(RATE) / TICKS - self.heard;
        let fresh = std::mem::take(&mut self.fresh);
        if missing > if fresh { 0 } else { i64::from(RATE / 10) } {
            self.heard += missing;
            // A second at a time: the gap may have been long.
            while missing > 0 {
                let some = missing.min(i64::from(RATE));
                self.samples.resize(self.samples.len() + some as usize, 0.0);
                self.pack();
                missing -= some;
            }
        }
        let from = self.samples.len();
        self.samples.extend_from_slice(samples);
        self.heard += samples.len() as i64;
        LEVEL.store(self.leveller.process(&mut self.samples[from..]).to_bits(), Ordering::Relaxed);
        self.pack();
    }

    /// Packs what there is and adds it to the file.
    fn pack(&mut self) {
        let mut bytes = [0u8; 2048];
        loop {
            let mut count = 1;
            let mut list = AudioBufferList {
                mNumberBuffers: 1,
                mBuffers: [AudioBuffer {
                    mNumberChannels: 1,
                    mDataByteSize: bytes.len() as u32,
                    mData: bytes.as_mut_ptr().cast(),
                }],
            };
            let mut packet =
                AudioStreamPacketDescription { mStartOffset: 0, mVariableFramesInPacket: 0, mDataByteSize: 0 };
            unsafe {
                AudioConverterFillComplexBuffer(
                    self.converter,
                    Some(supply),
                    std::ptr::from_mut(self).cast(),
                    NonNull::from(&mut count),
                    NonNull::from(&mut list),
                    &mut packet,
                )
            };
            if count == 0 || packet.mDataByteSize == 0 {
                break;
            }
            let from = packet.mStartOffset as usize;
            self.output.write(|m| m.packet(&bytes[from..from + packet.mDataByteSize as usize]));
        }
        self.samples.drain(..self.used);
        self.used = 0;
    }
}

/// Hands the waiting samples to the converter.
unsafe extern "C-unwind" fn supply(
    _: AudioConverterRef,
    count: NonNull<u32>,
    list: NonNull<AudioBufferList>,
    _: *mut *mut AudioStreamPacketDescription,
    state: *mut c_void,
) -> i32 {
    // Safety: `pack` waits for this call and does not touch the samples meanwhile.
    unsafe {
        let state = &mut *state.cast::<State>();
        let n = (state.samples.len() - state.used).min(*count.as_ptr() as usize);
        let buffer = &mut (*list.as_ptr()).mBuffers[0];
        buffer.mNumberChannels = 1;
        buffer.mDataByteSize = n as u32 * 4;
        buffer.mData = state.samples.as_mut_ptr().add(state.used).cast();
        *count.as_ptr() = n as u32;
        state.used += n;
        // Zero samples without an error would tell the converter that this was the end.
        if n == 0 && !state.over { i32::MAX } else { 0 }
    }
}
