use super::*;
use crate::StereoProcessor;
use std::sync::{Arc, Mutex};

#[cfg(test)]
#[global_allocator]
static ALLOCATOR: nf_test_support::counting_alloc::CountingAlloc =
    nf_test_support::counting_alloc::CountingAlloc;

/// F32LE interleaved stereo: two channels of four bytes each.
const BYTES_PER_FRAME: usize = 2 * SAMPLE_BYTES;

/// Reads little-endian f32 samples from `src` into `dst`. Samples `src` does
/// not cover become zero.
fn read_f32le(src: &[u8], dst: &mut [f32]) {
    for (i, sample) in dst.iter_mut().enumerate() {
        *sample = match src.get(i * 4..i * 4 + 4) {
            Some(bytes) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            None => 0.0,
        };
    }
}

/// Multiplies every sample by a gain and records each block's frame count.
struct Gain {
    gain: f32,
    calls: Arc<Mutex<Vec<usize>>>,
}

impl StereoProcessor for Gain {
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.calls.lock().expect("calls").push(frames);
        for (out, sample) in output.iter_mut().zip(input) {
            *out = sample * self.gain;
        }
    }
}

/// Scales samples without recording anything, so no allocation happens.
struct Scale(f32);

impl StereoProcessor for Scale {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        for (out, sample) in output.iter_mut().zip(input) {
            *out = sample * self.0;
        }
    }
}

struct Panics;

impl StereoProcessor for Panics {
    fn process(&mut self, _input: &[f32], _output: &mut [f32], _frames: usize) {
        panic!("injected processor panic");
    }
}

fn bytes(samples: &[f32]) -> Vec<u8> {
    let mut out = vec![0_u8; samples.len() * 4];
    write_f32le(samples, &mut out);
    out
}

fn gain(gain: f32) -> (Box<Gain>, Arc<Mutex<Vec<usize>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    (
        Box::new(Gain {
            gain,
            calls: calls.clone(),
        }),
        calls,
    )
}

#[test]
fn f32_round_trip_and_zero_fill_for_missing_input() {
    let src = bytes(&[0.25, -0.5, 1.0]);
    let mut dst = [9.0_f32; 4];
    read_f32le(&src, &mut dst);
    assert_eq!(dst, [0.25, -0.5, 1.0, 0.0]);
    let mut back = vec![0_u8; 8];
    write_f32le(&dst[..2], &mut back);
    assert_eq!(&back[..4], &0.25_f32.to_le_bytes());
    assert_eq!(&back[4..], &(-0.5_f32).to_le_bytes());
}

#[test]
fn processed_block_is_written_to_the_output_bytes() {
    let (proc_box, _) = gain(0.5);
    let mut render = Render::new(proc_box, 48_000.0);
    let shared = Shared::new();
    let input = bytes(&[1.0, -1.0, 0.5, 0.25]);
    let mut output = vec![0_u8; 16];
    render.render(&shared, &input, &mut output, 2);
    let mut got = [0.0_f32; 4];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.5, -0.5, 0.25, 0.125]);
    assert!(!shared.faulted.load(Ordering::Relaxed));
}

#[test]
fn missing_input_frames_are_processed_as_silence() {
    let (proc_box, _) = gain(1.0);
    let mut render = Render::new(proc_box, 48_000.0);
    let shared = Shared::new();
    let input = bytes(&[0.5, 0.5]);
    let mut output = vec![0xff_u8; 16];
    render.render(&shared, &input, &mut output, 2);
    let mut got = [0.0_f32; 4];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.5, 0.5, 0.0, 0.0]);
}

/// What a render without processing makes of blocks of a ramp, given as the
/// frames that arrive and the frames the output takes.
fn ramp_through(blocks: &[(usize, usize)]) -> Vec<f32> {
    let mut render = Render::new(Box::new(Scale(1.0)), 48_000.0);
    let shared = Shared::new();
    let (mut played, mut next) = (Vec::new(), 1_usize);
    for (arrive, take) in blocks {
        let frames = next..next + arrive;
        next = frames.end;
        let input = bytes(&frames.flat_map(|at| [at as f32; 2]).collect::<Vec<_>>());
        let mut output = vec![0_u8; take * BYTES_PER_FRAME];
        nf_test_support::counting_alloc::assert_no_alloc(|| {
            render.render(&shared, &input, &mut output, 2);
        });
        let mut got = vec![0.0_f32; take * 2];
        read_f32le(&output, &mut got);
        played.extend(got.iter().step_by(2));
    }
    played
}

#[test]
fn an_odd_frame_waits_for_the_block_that_lacks_one() {
    let ramp = |to: usize| (1..=to).map(|at| at as f32).collect::<Vec<_>>();
    assert_eq!(ramp_through(&[(5, 4), (3, 4), (4, 4), (4, 4)]), ramp(16));
    // The first block that lacks a frame plays one of silence, no later one does.
    let mut late = ramp(16);
    late.insert(3, 0.0);
    late.pop();
    assert_eq!(ramp_through(&[(3, 4), (5, 4), (3, 4), (5, 4)]), late);
    // More frames than the output has room for, twice over.
    assert_eq!(ramp_through(&[(8, 2), (0, 2), (0, 4)]), ramp(8));
}

#[test]
fn a_block_far_too_long_is_cut_and_adds_no_delay() {
    let wanted = [1.0, 2.0, 12.0, 13.0];
    assert_eq!(ramp_through(&[(11, 2), (2, 2)]), wanted);
}

#[test]
fn long_blocks_run_in_chunks_of_max_frames() {
    let (proc_box, calls) = gain(1.0);
    let mut render = Render::new(proc_box, 48_000.0);
    let shared = Shared::new();
    let frames = MAX_FRAMES * 2 + 5;
    let input = vec![0_u8; frames * BYTES_PER_FRAME];
    let mut output = vec![0_u8; frames * BYTES_PER_FRAME];
    render.render(&shared, &input, &mut output, 2);
    assert_eq!(
        *calls.lock().expect("calls"),
        vec![MAX_FRAMES, MAX_FRAMES, 5]
    );
}

#[test]
fn panic_sets_faulted_and_passes_input_through() {
    let mut render = Render::new(Box::new(Panics), 48_000.0);
    let shared = Shared::new();
    let input = bytes(&[0.1, 0.2, 0.3, 0.4]);
    let mut output = vec![0_u8; 16];
    render.render(&shared, &input, &mut output, 2);
    assert!(shared.faulted.load(Ordering::Relaxed));
    let mut got = [0.0_f32; 4];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.1, 0.2, 0.3, 0.4]);
}

#[test]
fn faulted_engine_never_calls_the_processor_again() {
    let (proc_box, calls) = gain(0.0);
    let mut render = Render::new(proc_box, 48_000.0);
    let shared = Shared::new();
    shared.faulted.store(true, Ordering::Relaxed);
    let input = bytes(&[0.7, 0.7]);
    let mut output = vec![0_u8; 8];
    render.render(&shared, &input, &mut output, 2);
    let mut got = [0.0_f32; 2];
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.7, 0.7]);
    assert!(calls.lock().expect("calls").is_empty());
}

/// Fails in its first block and has a software volume that can move.
struct Quiet(Arc<AtomicU32>);

impl StereoProcessor for Quiet {
    fn process(&mut self, _input: &[f32], _output: &mut [f32], _frames: usize) {
        panic!("injected processor panic");
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

#[test]
fn a_faulted_engine_keeps_the_software_volume_and_the_mute() {
    let volume = Arc::new(AtomicU32::new(0.25_f32.to_bits()));
    let mut render = Render::new(Box::new(Quiet(volume.clone())), 48_000.0);
    let shared = Shared::new();
    let input = bytes(&[0.5, -0.5]);
    let mut output = vec![0_u8; 8];
    let mut got = [0.0_f32; 2];
    render.render(&shared, &input, &mut output, 2);
    read_f32le(&output, &mut got);
    assert_eq!(got, [0.125, -0.125], "the block that failed");
    for (level, wanted) in [(0.5_f32, [0.25, -0.25]), (0.0, [0.0, 0.0])] {
        volume.store(level.to_bits(), Ordering::Relaxed);
        nf_test_support::counting_alloc::assert_no_alloc(|| {
            render.render(&shared, &input, &mut output, 2);
        });
        read_f32le(&output, &mut got);
        assert_eq!(got, wanted, "a later block at {level}");
    }
}

#[test]
fn normal_block_does_not_allocate() {
    let mut render = Render::new(Box::new(Scale(0.5)), 48_000.0);
    let shared = Shared::new();
    let input = vec![0_u8; 256 * BYTES_PER_FRAME];
    let mut output = vec![0_u8; 256 * BYTES_PER_FRAME];
    nf_test_support::counting_alloc::assert_no_alloc(|| {
        render.render(&shared, &input, &mut output, 2);
    });
}

#[test]
fn short_or_empty_input_counts_underruns_and_a_panic_counts() {
    let mut render = Render::new(Box::new(Scale(1.0)), 48_000.0);
    let shared = Shared::new();
    let full = vec![0_u8; 16];
    let mut output = vec![0_u8; 16];
    let before = crate::dropout_snapshot();
    render.render(&shared, &full, &mut output, 2);
    render.render(&shared, &[], &mut output, 2);
    let after = crate::dropout_snapshot();
    assert!(after.underruns > before.underruns);

    let mut panicking = Render::new(Box::new(Panics), 48_000.0);
    panicking.render(&shared, &full, &mut output, 2);
    let after_panic = crate::dropout_snapshot();
    assert!(after_panic.panics > after.panics);
}

#[test]
fn callback_flag_follows_the_guard_and_restores_on_drop() {
    std::thread::spawn(|| {
        assert!(!in_audio_callback());
        let outer = CallbackGuard::enter();
        assert!(in_audio_callback());
        {
            let _inner = CallbackGuard::enter();
            assert!(in_audio_callback());
        }
        assert!(in_audio_callback());
        drop(outer);
        assert!(!in_audio_callback());
    })
    .join()
    .expect("thread");
}

/// Renders one block of two frames for a device with `channels` channels.
fn on_device(processor: Box<dyn StereoProcessor>, faulted: bool, channels: usize) -> Vec<f32> {
    let mut render = Render::new(processor, 48_000.0);
    render.pair = [2, 5];
    let shared = Shared::new();
    shared.faulted.store(faulted, Ordering::Relaxed);
    let input = bytes(&[0.1, 0.2, 0.3, 0.4]);
    let mut output = vec![0xff_u8; 2 * channels * SAMPLE_BYTES];
    nf_test_support::counting_alloc::assert_no_alloc(|| {
        render.render(&shared, &input, &mut output, channels);
    });
    let mut got = vec![0.0_f32; 2 * channels];
    read_f32le(&output, &mut got);
    got
}

/// Passes the sound on to one pair of device channels.
struct On([u16; 2]);

impl StereoProcessor for On {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }

    fn channels(&self) -> [u16; 2] {
        self.0
    }
}

#[test]
fn the_pair_plays_on_its_channels_and_the_others_stay_silent() {
    for channels in [2, 6, 8] {
        for left in 0..channels {
            for right in (0..channels).filter(|right| *right != left) {
                let mut wanted = vec![0.0_f32; 2 * channels];
                wanted[left] = 0.1;
                wanted[right] = 0.2;
                wanted[channels + left] = 0.3;
                wanted[channels + right] = 0.4;
                let pair = On([left as u16, right as u16]);
                assert_eq!(on_device(Box::new(pair), false, channels), wanted);
            }
        }
    }
}

#[test]
fn a_mono_device_gets_the_mean_and_a_lost_pair_the_first_two() {
    let mono = on_device(Box::new(On([2, 3])), false, 1);
    assert!((mono[0] - 0.15).abs() < 1e-6 && (mono[1] - 0.35).abs() < 1e-6);
    let lost = on_device(Box::new(On([2, 3])), false, 2);
    assert_eq!(lost, [0.1, 0.2, 0.3, 0.4]);
}

#[test]
fn a_faulted_engine_keeps_the_last_pair() {
    let got = on_device(Box::new(Scale(0.0)), true, 6);
    let wanted = [0.0, 0.0, 0.1, 0.0, 0.0, 0.2, 0.0, 0.0, 0.3, 0.0, 0.0, 0.4];
    assert_eq!(got, wanted);
}

/// Gives every frame back `N` frames later.
struct Late<const N: usize>([[f32; 2]; N]);

impl<const N: usize> StereoProcessor for Late<N> {
    fn process(&mut self, input: &[f32], output: &mut [f32], _: usize) {
        let output = output.as_chunks_mut::<2>().0.iter_mut();
        for (frame, out) in input.as_chunks::<2>().0.iter().zip(output) {
            *out = self.0[0];
            self.0.rotate_left(1);
            self.0[N - 1] = *frame;
        }
    }
    fn latency(&self) -> usize {
        N
    }
}

fn late_render() -> Render {
    Render::new(Box::new(Late([[0.0; 2]; 77])), 48_000.0)
}

/// The left samples of one block of `input`.
fn next_block(render: &mut Render, shared: &Shared, input: &[f32]) -> Vec<f32> {
    let stereo: Vec<f32> = input.iter().flat_map(|sample| [*sample; 2]).collect();
    let mut output = vec![0xff_u8; input.len() * BYTES_PER_FRAME];
    render.render(shared, &bytes(&stereo), &mut output, 2);
    let mut got = vec![0.0_f32; stereo.len()];
    read_f32le(&output, &mut got);
    got.into_iter().step_by(2).collect()
}

fn steps_softly(samples: &[f32], fade: usize) -> bool {
    let step = 1.01 / fade as f32;
    samples.windows(2).all(|at| (at[0] - at[1]).abs() < step)
}

#[test]
fn the_sound_fades_out_at_the_end_of_a_block_and_stays_silent() {
    for frames in [1024, 64] {
        let (mut render, shared) = (late_render(), Shared::new());
        let mut out = next_block(&mut render, &shared, &[1.0; 512])[500..].to_vec();
        shared.set_fade(Fade::Out);
        out.extend(next_block(&mut render, &shared, &vec![1.0; frames]));
        assert!(steps_softly(&out, FADE_FRAMES.min(frames)), "{frames}");
        assert_eq!(out.last(), Some(&0.0));
        assert_eq!(shared.fade(), Fade::Silent);
        let silent = next_block(&mut render, &shared, &[1.0; 64]);
        assert!(silent.iter().all(|sample| *sample == 0.0));
        assert_eq!(shared.fade(), Fade::Silent);
    }
}

/// The processor still has the end of the sound from before, which must not be
/// heard, and gives the new one back late.
#[test]
fn a_fade_in_begins_where_the_sound_comes_out() {
    for frames in [1024, 64] {
        for silence in [1500, 0] {
            let (mut render, shared) = (late_render(), Shared::new());
            next_block(&mut render, &shared, &[1.0; 512]);
            shared.set_fade(Fade::In);
            let mut input = [1.0; 4096];
            input[..silence].fill(0.0);
            let mut out = Vec::new();
            for block in input.chunks_exact(frames) {
                out.extend(next_block(&mut render, &shared, block));
                assert!(out.len() > silence + 77 || shared.fade() == Fade::In);
            }
            assert!(steps_softly(&out, FADE_FRAMES), "{frames}");
            let (quiet, sound) = out.split_at(silence + 77);
            assert!(quiet.iter().all(|sample| *sample == 0.0));
            assert!(sound[FADE_FRAMES..].iter().all(|sample| *sample == 1.0));
            assert_eq!(shared.fade(), Fade::Play);
        }
    }
}

#[test]
fn a_fade_asked_for_while_a_block_is_made_is_kept() {
    let shared = Shared::new();
    shared.set_fade(Fade::In);
    shared.faded(Fade::Out);
    assert_eq!(shared.fade(), Fade::In);
}
