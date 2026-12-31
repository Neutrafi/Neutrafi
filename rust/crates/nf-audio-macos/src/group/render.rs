//! Realtime render for group playback: the IOProc body that runs the processor
//! of each destination on the same input and writes it to its channel pair.

use super::layout::Mapping;
use super::{gain_target, AudioBuffer, AudioBufferList, MAX_FRAMES};
use crate::audio_callback::AudioCallbackGuard;
use crate::dropouts;
use crate::StereoProcessor;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// The most frames by which one destination is held back to line up with a
/// processor that adds more delay.
// shortcut: a longer difference is cut here. Raise it when a correction can
// add more than a few hundred frames.
pub(super) const ALIGN_FRAMES: usize = 256;

/// What one destination plays.
struct Sound {
    processor: Box<dyn StereoProcessor>,
    /// Its processor panicked: it gets the tap uncorrected since then.
    faulted: bool,
    /// The trim and mute gain the last block ended with.
    gain: f32,
    block: Vec<f32>,
    /// The frames the last block came out later than it went in.
    latency: usize,
    /// The last blocks, to play this one later.
    line: Vec<f32>,
    position: usize,
}

impl Sound {
    fn new(mut processor: Box<dyn StereoProcessor>, gain: f32, sample_rate: f64) -> Self {
        processor.prepare(sample_rate, MAX_FRAMES);
        Self {
            processor,
            faulted: false,
            gain,
            block: vec![0.0; MAX_FRAMES * 2],
            latency: 0,
            line: vec![0.0; ALIGN_FRAMES * 2],
            position: 0,
        }
    }

    /// Fill `block` from `input`. A panic here makes this destination pass the
    /// input through from then on, at the software volume.
    fn process(&mut self, input: &[f32], frames: usize, panicked: &AtomicBool) {
        let block = &mut self.block[..input.len()];
        if !self.faulted {
            let processor = &mut self.processor;
            let finished = catch_unwind(AssertUnwindSafe(|| {
                block.fill(0.0);
                processor.process(input, block, frames);
                processor.latency()
            }));
            if let Ok(latency) = finished {
                self.latency = latency;
                return;
            }
            dropouts::note_panic();
            panicked.store(true, Ordering::Relaxed);
            self.faulted = true;
        }
        let volume = self.processor.volume();
        for (out, sample) in self.block.iter_mut().zip(input) {
            *out = sample * volume;
        }
        self.latency = 0;
    }

    /// Play `block` later by `by` frames. It runs with no delay too, so the
    /// line holds the right sound when a delay begins.
    fn delay(&mut self, frames: usize, by: usize) {
        let by = by.min(ALIGN_FRAMES - 1);
        for frame in self.block[..frames * 2].as_chunks_mut::<2>().0 {
            let read = (self.position + ALIGN_FRAMES - by) % ALIGN_FRAMES;
            for (side, sample) in frame.iter_mut().enumerate() {
                self.line[self.position * 2 + side] = *sample;
                *sample = self.line[read * 2 + side];
            }
            self.position = (self.position + 1) % ALIGN_FRAMES;
        }
    }
}

/// Realtime state owned by the IOProc. `render` never allocates, locks or
/// makes a system call.
pub(crate) struct GroupRenderer {
    /// One for each destination of the mapping.
    sounds: Vec<Sound>,
    mapping: Mapping,
    gains: Arc<[AtomicU32]>,
    input: Vec<f32>,
    fault: Arc<AtomicBool>,
    /// `render` itself panicked. Output then passes through uncorrected.
    broken: bool,
    /// Set when some destination plays uncorrected after a panic.
    pub(super) panicked: Arc<AtomicBool>,
}

impl GroupRenderer {
    pub(super) fn new(
        mapping: Mapping,
        processors: Vec<Box<dyn StereoProcessor>>,
        gains: Arc<[AtomicU32]>,
        fault: Arc<AtomicBool>,
        panicked: Arc<AtomicBool>,
        sample_rate: f64,
    ) -> Self {
        let sounds = processors
            .into_iter()
            .zip(gains.iter())
            .map(|(processor, gain)| {
                let gain = gain_target(gain.load(Ordering::Relaxed));
                Sound::new(processor, gain, sample_rate)
            })
            .collect();
        Self {
            sounds,
            mapping,
            gains,
            input: vec![0.0; MAX_FRAMES * 2],
            fault,
            broken: false,
            panicked,
        }
    }

    /// Frames in this callback, or `None` when the buffers no longer match
    /// the layout validated at start (a device went away or reconfigured).
    pub(super) fn frames(&self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) -> Option<usize> {
        if outputs.len() != self.mapping.outputs.len() || inputs.len() != self.mapping.inputs {
            return None;
        }
        let tap = &inputs[self.mapping.tap];
        if tap.channels != 2 || tap.data.is_null() {
            return None;
        }
        let frames = tap.bytes as usize / (2 * size_of::<f32>());
        if frames > MAX_FRAMES {
            return None;
        }
        for (buffer, &channels) in outputs.iter().zip(&self.mapping.outputs) {
            if buffer.channels != channels
                || buffer.data.is_null()
                || (buffer.bytes as usize) < frames * channels as usize * size_of::<f32>()
            {
                return None;
            }
        }
        Some(frames)
    }

    /// Silence every output, process the tap for each destination, line the
    /// destinations up and write each with its gain ramped linearly across the
    /// block. An unexpected layout leaves silence and raises the fault flag.
    pub(crate) fn render(&mut self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        silence(outputs);
        let Some(frames) = self.frames(inputs, outputs) else {
            self.fault.store(true, Ordering::Relaxed);
            return;
        };
        if frames == 0 {
            dropouts::note_underrun();
            return;
        }
        if self.short_of_output(outputs, frames) {
            // The tap delivered fewer frames than the destinations asked for;
            // the tail stays silent.
            dropouts::note_underrun();
        }
        let count = frames * 2;
        // SAFETY: `frames` checked the tap holds `count` interleaved floats.
        let tap = unsafe {
            std::slice::from_raw_parts(inputs[self.mapping.tap].data.cast::<f32>(), count)
        };
        self.input[..count].copy_from_slice(tap);
        let mut latest = 0;
        for sound in &mut self.sounds {
            sound.process(&self.input[..count], frames, &self.panicked);
            latest = latest.max(sound.latency);
        }

        for (index, (sound, slots)) in self
            .sounds
            .iter_mut()
            .zip(&self.mapping.destinations)
            .enumerate()
        {
            sound.delay(frames, latest - sound.latency);
            let target = gain_target(self.gains[index].load(Ordering::Relaxed));
            let start = sound.gain;
            let step = (target - start) / frames as f32;
            for (side, slot) in slots.iter().enumerate() {
                let data = outputs[slot.buffer].data.cast::<f32>();
                for frame in 0..frames {
                    let gain = if frame + 1 == frames {
                        target
                    } else {
                        start + step * (frame + 1) as f32
                    };
                    // SAFETY: `frames` checked this buffer's channel count and
                    // capacity; `slot.channel < slot.stride`.
                    unsafe {
                        *data.add(frame * slot.stride + slot.channel) =
                            sound.block[frame * 2 + side] * gain;
                    }
                }
            }
            sound.gain = target;
        }
    }

    /// True when some destination has room for more frames than the tap
    /// delivered. `frames` was checked against the layout, so capacity is at
    /// least `frames`.
    pub(super) fn short_of_output(&self, outputs: &[AudioBuffer], frames: usize) -> bool {
        outputs
            .iter()
            .zip(&self.mapping.outputs)
            .any(|(buffer, &channels)| {
                let frame_bytes = channels as usize * size_of::<f32>();
                frame_bytes > 0 && buffer.bytes as usize / frame_bytes > frames
            })
    }

    /// `render` behind a panic guard. After a panic outside the processors each
    /// destination gets the tap unprocessed, at the software volume and at its
    /// trim and mute gain.
    pub(super) fn render_guarded(&mut self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        let finished = !self.broken
            && catch_unwind(AssertUnwindSafe(|| {
                let _audio = AudioCallbackGuard::enter();
                #[cfg(test)]
                crate::fail_point::hit();
                self.render(inputs, outputs)
            }))
            .is_ok();
        if !finished {
            if !self.broken {
                dropouts::note_panic();
                self.broken = true;
                self.panicked.store(true, Ordering::Relaxed);
            }
            self.pass_through(inputs, outputs);
        }
    }

    /// Uncorrected pass-through at the software volume. Silence where the
    /// buffers do not match the layout, as in `render`.
    pub(super) fn pass_through(&self, inputs: &[AudioBuffer], outputs: &[AudioBuffer]) {
        silence(outputs);
        let Some(frames) = self.frames(inputs, outputs) else {
            return;
        };
        // SAFETY: `frames` checked the tap holds `frames * 2` interleaved floats.
        let tap = unsafe {
            std::slice::from_raw_parts(inputs[self.mapping.tap].data.cast::<f32>(), frames * 2)
        };
        for (index, (sound, slots)) in self
            .sounds
            .iter()
            .zip(&self.mapping.destinations)
            .enumerate()
        {
            let gain =
                gain_target(self.gains[index].load(Ordering::Relaxed)) * sound.processor.volume();
            for (side, slot) in slots.iter().enumerate() {
                let data = outputs[slot.buffer].data.cast::<f32>();
                for frame in 0..frames {
                    // SAFETY: as in `render`, the channel and capacity were checked.
                    unsafe {
                        *data.add(frame * slot.stride + slot.channel) =
                            tap[frame * 2 + side] * gain;
                    }
                }
            }
        }
    }
}

/// Zero every output buffer. Core Audio owns the writable bytes at `data`.
pub(super) fn silence(outputs: &[AudioBuffer]) {
    for buffer in outputs {
        if !buffer.data.is_null() {
            // SAFETY: Core Audio owns `bytes` writable bytes at `data`.
            unsafe { std::ptr::write_bytes(buffer.data.cast::<u8>(), 0, buffer.bytes as usize) };
        }
    }
}

pub(super) unsafe fn buffer_slice<'a>(list: *const AudioBufferList) -> &'a [AudioBuffer] {
    // SAFETY: `list` is valid for `'a`, per the caller contract.
    unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*list).buffers).cast::<AudioBuffer>(),
            (*list).count as usize,
        )
    }
}

pub(super) unsafe extern "C" fn render_callback(
    ctx: *mut c_void,
    input: *const AudioBufferList,
    output: *mut AudioBufferList,
) {
    if ctx.is_null() || output.is_null() {
        return;
    }
    // SAFETY: the render context and both buffer lists are valid for this
    // callback, as the HAL guarantees.
    unsafe {
        let renderer = &mut *ctx.cast::<GroupRenderer>();
        let inputs = if input.is_null() {
            &[][..]
        } else {
            buffer_slice(input)
        };
        renderer.render_guarded(inputs, buffer_slice(output));
    }
}
