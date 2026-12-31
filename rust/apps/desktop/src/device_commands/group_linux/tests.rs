use super::*;
use nf_eq::GlobalEq;

fn locked(control: &Mutex<CorrectionControl>) -> MutexGuard<'_, CorrectionControl> {
    control.lock().expect("correction")
}

struct Pass;

impl StereoProcessor for Pass {
    fn process(&mut self, input: &[f32], output: &mut [f32], _frames: usize) {
        output.copy_from_slice(input);
    }
}

fn target(route_id: &str, uid: &str, trim_db: f64) -> GroupTarget {
    GroupTarget {
        route_id: route_id.to_string(),
        device_uid: uid.to_string(),
        left_channel: 1,
        right_channel: 2,
        sample_rate: 48_000.0,
        trim_db,
        muted: false,
        route: nf_live::Route::default(),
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

fn preamp(db: f32) -> GlobalEq {
    GlobalEq {
        preamp_db: db,
        ..GlobalEq::default()
    }
}

#[test]
fn a_trim_and_a_mute_lower_their_destination_only() {
    let gain = Gain::unity();
    let mut trimmed = Trimmed::new(Pass, &gain);
    trimmed.prepare(48_000.0, 512);
    assert!((settled(&mut trimmed) - 0.25).abs() < 1e-4);
    gain.set(-6.0206, false);
    assert!((settled(&mut trimmed) - 0.125).abs() < 1e-3);
    assert!((trimmed.volume() - 0.5).abs() < 1e-3);
    gain.set(0.0, true);
    assert!(settled(&mut trimmed) < 1e-4);
    assert_eq!(trimmed.volume(), 0.0);
}

#[test]
fn a_change_of_one_output_reaches_its_destination_only() {
    let control = Arc::new(Mutex::new(CorrectionControl::default()));
    locked(&control).play_on("speakers");
    locked(&control).switch(true).expect("on");
    locked(&control).set_eq_of("headphones", preamp(-6.0206));
    let targets = vec![
        target("main", "speakers", 0.0),
        target("near", "headphones", 0.0),
    ];
    let mut group = Running::new("group", targets, Arc::clone(&control), false);

    let (first, mut destinations) = group.destinations(48_000);
    assert_eq!(first, "speakers");
    assert_eq!(destinations.len(), 1, "the first one is the live session");
    assert_eq!(destinations[0].output, "headphones");
    let processor = destinations[0].processor.as_mut();
    processor.prepare(48_000.0, 512);
    assert!((settled(processor) - 0.125).abs() < 1e-3);

    // The speakers change: nothing is published for the headphones.
    let before = group.chains[0].plays.clone();
    locked(&control).set_eq_of("speakers", preamp(-12.0));
    group.publish();
    assert_eq!(group.chains[0].plays, before);
    assert!((settled(processor) - 0.125).abs() < 1e-3);

    locked(&control).set_eq_of("headphones", preamp(0.0));
    group.publish();
    assert!((settled(processor) - 0.25).abs() < 1e-3);
}
