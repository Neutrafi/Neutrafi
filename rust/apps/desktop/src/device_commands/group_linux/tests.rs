use super::*;

struct Pass;

impl StereoProcessor for Pass {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }
}

/// The level of the last block, after enough of them for every fade to end.
fn settled(processor: &mut dyn StereoProcessor) -> f32 {
    let input = [0.25_f32; 1024];
    let mut output = [0.0_f32; 1024];
    for _ in 0..100 {
        processor.process(&input, &mut output, 512);
    }
    output[1023].abs()
}

#[test]
fn a_trim_and_a_mute_lower_their_destination_only() {
    let gain = Gain::unity();
    let mut trimmed = Leveled::new(Pass, gain.stage());
    trimmed.prepare(48_000.0, 512);
    assert!((settled(&mut trimmed) - 0.25).abs() < 1e-4);
    gain.set(-6.0206, false);
    assert!((settled(&mut trimmed) - 0.125).abs() < 1e-3);
    assert!((trimmed.volume() - 0.5).abs() < 1e-3);
    gain.set(0.0, true);
    assert!(settled(&mut trimmed) < 1e-4);
    assert_eq!(trimmed.volume(), 0.0);
}
