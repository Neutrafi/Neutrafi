//! Realtime half of the engine: the block renderer and the atomics the two
//! PipeWire process callbacks share with the control thread. The contract is
//! REALTIME_AUDIO.md: no allocation, lock, log, print or panic on the data
//! thread, except the panic path that `catch_unwind` already guards.

use crate::dropouts;
use crate::StereoProcessor;
use pipewire::stream::Stream;
use pipewire::sys::pw_stream;
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU8, Ordering};

/// Largest block the processor sees. Bigger graph quanta are split into chunks.
pub const MAX_FRAMES: usize = 8192;

/// Bytes in one F32LE sample.
pub const SAMPLE_BYTES: usize = 4;
/// The most frames that wait for the next block. More than that is not the odd
/// frame of a resampler but a change of the block size.
const CARRY_FRAMES: usize = 8;
/// The frames over which the sound fades at a change of the output: 5 ms at 48 kHz.
/// A shorter block fades out over its own length.
const FADE_FRAMES: usize = 240;

thread_local! {
    static IN_AUDIO_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

/// True while the current thread runs one of this engine's data callbacks.
/// The desktop panic hook reads it to defer slow work off the data thread.
pub fn in_audio_callback() -> bool {
    IN_AUDIO_CALLBACK.with(Cell::get)
}

/// Sets the flag for one callback and restores the previous value on drop,
/// so a panic cannot leave it set.
pub struct CallbackGuard {
    previous: bool,
}

impl CallbackGuard {
    pub fn enter() -> Self {
        let previous = IN_AUDIO_CALLBACK.with(|flag| flag.replace(true));
        Self { previous }
    }
}

impl Drop for CallbackGuard {
    fn drop(&mut self) {
        IN_AUDIO_CALLBACK.with(|flag| flag.set(self.previous));
    }
}

/// State shared by the two callbacks and the control thread. Only atomics
/// cross the boundary; the control thread never locks against the data thread.
pub struct Shared {
    /// Set when the processor panicked. Audio then passes through, at the
    /// software volume.
    pub faulted: AtomicBool,
    /// The same, for the processor of any destination of a group.
    pub group_faulted: AtomicBool,
    /// Frames in the last playback block: the graph quantum once audio flows.
    pub buffer_frames: AtomicU32,
    /// The capture stream. Set before the capture stream connects and cleared
    /// only after it is disconnected, so the playback callback can reach it.
    pub capture: AtomicPtr<pw_stream>,
    /// The playback stream with the sound, while it is connected to a target,
    /// else null. The capture callback triggers it through this pointer.
    pub playback: AtomicPtr<pw_stream>,
    fade: AtomicU8,
}

/// What the next block does with its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Fade {
    Play,
    /// Plays to the end of one block and fades there, then goes to `Silent`.
    Out,
    Silent,
    /// Fades in where the sound starts, then goes to `Play`. The first blocks on
    /// a new output are empty: the apps follow its clock a moment later.
    In,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            faulted: AtomicBool::new(false),
            group_faulted: AtomicBool::new(false),
            buffer_frames: AtomicU32::new(0),
            capture: AtomicPtr::new(ptr::null_mut()),
            playback: AtomicPtr::new(ptr::null_mut()),
            fade: AtomicU8::new(Fade::Play as u8),
        }
    }

    pub fn fade(&self) -> Fade {
        match self.fade.load(Ordering::Acquire) {
            1 => Fade::Out,
            2 => Fade::Silent,
            3 => Fade::In,
            _ => Fade::Play,
        }
    }

    pub fn set_fade(&self, fade: Fade) {
        self.fade.store(fade as u8, Ordering::Release);
    }

    /// The block that had `fade` is made. What the control thread asked for
    /// meanwhile stays.
    fn faded(&self, fade: Fade) {
        let after = match fade {
            Fade::Out => Fade::Silent,
            Fade::In => Fade::Play,
            Fade::Play | Fade::Silent => return,
        };
        let (from, to) = (fade as u8, after as u8);
        let _ = self
            .fade
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Relaxed);
    }
}

/// Turns a stream pointer from [`Shared`] into a reference.
///
/// # Safety
/// `raw` must be null or a pointer to a `pw_stream` that stays alive for the
/// returned lifetime. [`Shared`] stores a pointer only while its stream lives,
/// and the control thread disconnects the streams before it destroys them.
pub unsafe fn stream_ref<'a>(raw: *mut pw_stream) -> Option<&'a Stream> {
    // SAFETY: `Stream` wraps one `pw_stream` with `repr(transparent)`, so the
    // pointer has the layout `Stream` expects; the caller keeps it alive.
    unsafe { raw.cast::<Stream>().as_ref() }
}

/// The playback block renderer. The control thread builds it, calls
/// `prepare` and hands it to the playback stream; the data thread owns it.
pub struct Render {
    processor: Box<dyn StereoProcessor>,
    /// The device channels of the last block, which a fault keeps.
    pair: [u16; 2],
    input: Box<[f32]>,
    output: Box<[f32]>,
    /// The first `carried` frames are input the last block had no room for.
    carry: [[f32; 2]; CARRY_FRAMES],
    carried: usize,
    /// How far a fade in is at the start of the next block. Below 0 until its
    /// sound has come through the processor, `None` until some went in. What the
    /// processor still held from before is not played.
    faded_in: Option<isize>,
}

impl Render {
    pub fn new(mut processor: Box<dyn StereoProcessor>, sample_rate: f64) -> Self {
        processor.prepare(sample_rate, MAX_FRAMES);
        Self {
            processor,
            pair: [0, 1],
            input: vec![0.0; MAX_FRAMES * 2].into_boxed_slice(),
            output: vec![0.0; MAX_FRAMES * 2].into_boxed_slice(),
            carry: [[0.0; 2]; CARRY_FRAMES],
            carried: 0,
            faded_in: None,
        }
    }

    /// Fills `output` (F32LE frames of `channels` device channels) from `input`
    /// (F32LE stereo frames, possibly fewer or more). The sound plays on the
    /// processor's two channels. Input the block lacks reads as silence.
    /// A few frames too many wait for the next block: when the graph runs at
    /// another rate, PipeWire resamples each stream on its own, so one block can
    /// bring a frame more than the output takes and a later one a frame less.
    /// Blocks longer than `MAX_FRAMES` run in chunks. After a processor panic,
    /// or when `faulted` is already set, the input passes through with only the
    /// software volume. Both follow the fade of `shared`.
    pub fn render(&mut self, shared: &Shared, input: &[u8], output: &mut [u8], channels: usize) {
        let faulted = &shared.faulted;
        let fade = shared.fade();
        let stride = channels * SAMPLE_BYTES;
        let frames = output.len() / stride;
        let input = input.as_chunks::<SAMPLE_BYTES>().0.as_chunks::<2>().0;
        let sounds = |frame: &[[u8; SAMPLE_BYTES]; 2]| *frame != [[0; SAMPLE_BYTES]; 2];
        let onset = input.iter().position(sounds);
        if self.carried + input.len() < frames {
            dropouts::note_underrun();
        }
        let carry = self.carry;
        let mut source = carry[..self.carried]
            .iter()
            .copied()
            .chain(input.iter().map(|frame| frame.map(f32::from_le_bytes)));
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(MAX_FRAMES);
            let samples = n * 2;
            for frame in self.input[..samples].as_chunks_mut::<2>().0 {
                *frame = source.next().unwrap_or_default();
            }
            let dst = &mut output[start * stride..(start + n) * stride];
            if !faulted.load(Ordering::Relaxed) {
                let Render {
                    processor,
                    pair,
                    input: scratch_in,
                    output: scratch_out,
                    ..
                } = self;
                let run = catch_unwind(AssertUnwindSafe(|| {
                    processor.process(&scratch_in[..samples], &mut scratch_out[..samples], n);
                    *pair = processor.channels();
                }));
                if run.is_err() {
                    faulted.store(true, Ordering::Relaxed);
                    dropouts::note_panic();
                }
            }
            let passes = faulted.load(Ordering::Relaxed);
            if fade == Fade::In && self.faded_in.is_none() {
                let latency = if passes { 0 } else { self.processor.latency() };
                self.faded_in = onset.map(|onset| -((onset + latency) as isize));
            }
            let (pair, faded_in) = (self.pair, self.faded_in);
            let block = if passes {
                self.pass_through(samples)
            } else {
                &mut self.output[..samples]
            };
            apply_fade(block, fade, start, frames, faded_in);
            write_channels(block, pair, channels, dst);
            start += n;
        }
        let faded_in = self.faded_in.map(|at| at + frames as isize);
        let ends = faded_in.is_some_and(|at| at >= FADE_FRAMES as isize);
        if fade != Fade::In || ends {
            shared.faded(fade);
            self.faded_in = None;
        } else {
            self.faded_in = faded_in;
        }
        self.carried = 0;
        if source.size_hint().0 <= CARRY_FRAMES {
            for (slot, frame) in self.carry.iter_mut().zip(source) {
                *slot = frame;
                self.carried += 1;
            }
        }
    }

    /// The block uncorrected, at the software volume.
    fn pass_through(&mut self, samples: usize) -> &mut [f32] {
        let volume = self.processor.volume();
        let block = &mut self.input[..samples];
        for sample in block.iter_mut() {
            *sample *= volume;
        }
        block
    }
}

/// Fades `block`, stereo frames that begin at frame `start` of the `frames` that
/// one callback makes. `faded_in` is how far a fade in is at the first of them.
fn apply_fade(block: &mut [f32], fade: Fade, start: usize, frames: usize, faded_in: Option<isize>) {
    let length = match fade {
        Fade::Play => return,
        Fade::Out => FADE_FRAMES.min(frames),
        Fade::Silent | Fade::In => FADE_FRAMES,
    };
    for (index, frame) in block.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let at = start + index;
        let level = match fade {
            Fade::Play => length,
            Fade::Out => (frames - 1 - at).min(length),
            Fade::Silent => 0,
            Fade::In => faded_in.map_or(0, |from| {
                usize::try_from(from + at as isize).map_or(0, |level| level.min(length))
            }),
        };
        let gain = level as f32 / length as f32;
        *frame = frame.map(|sample| sample * gain);
    }
}

/// Puts stereo `src` on the channels `pair` of a device with `channels`
/// channels, and silence on the others. A mono device gets the mean of both
/// sides. When the device lacks one of the pair, the first two play instead of
/// nothing. `dst` must hold as many device frames as `src` holds stereo frames.
fn write_channels(src: &[f32], pair: [u16; 2], channels: usize, dst: &mut [u8]) {
    let lost = pair.iter().any(|channel| usize::from(*channel) >= channels);
    let pair = if lost { [0, 1] } else { pair };
    if channels == 2 && pair == [0, 1] {
        return write_f32le(src, dst);
    }
    dst.fill(0);
    let frames = dst.chunks_exact_mut(channels * SAMPLE_BYTES);
    for (stereo, frame) in src.as_chunks::<2>().0.iter().zip(frames) {
        if channels == 1 {
            write_f32le(&[0.5 * (stereo[0] + stereo[1])], frame);
            continue;
        }
        for (channel, sample) in pair.iter().zip(stereo) {
            let at = usize::from(*channel) * SAMPLE_BYTES;
            write_f32le(&[*sample], &mut frame[at..at + SAMPLE_BYTES]);
        }
    }
}

/// Writes `src` as little-endian f32 bytes. `dst` must hold `src.len() * 4` bytes.
pub fn write_f32le(src: &[f32], dst: &mut [u8]) {
    let (words, _) = dst.as_chunks_mut::<4>();
    for (sample, bytes) in src.iter().zip(words.iter_mut()) {
        *bytes = sample.to_le_bytes();
    }
}

#[cfg(test)]
mod tests;
