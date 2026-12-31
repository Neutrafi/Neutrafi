use super::*;

const RATE: u32 = 48_000;
const CUSHION: u32 = RATE * CUSHION_MS / 1000;

fn output(gain: f32) -> Destination {
    Destination {
        id: "{0.0.0.00000000}.{b}".to_string(),
        gain,
    }
}

/// Two clocks: the recording gives 480 frames every period, the output takes
/// them at the rate the pacer asks for, `drift_ppm` faster than it says.
/// Returns the lowest and highest fill of the last half, and the dry runs.
fn run(drift_ppm: f64, hours: f64) -> (f64, f64, u32) {
    let mut pacer = Pacer::new(RATE);
    let mut queued = 0.0_f64;
    let periods = (hours * 360_000.0) as u32;
    let (mut lowest, mut highest, mut dry) = (f64::MAX, 0.0_f64, 0);
    for period in 0..periods {
        let feed = pacer.feed(queued as u32, 480);
        queued += f64::from(feed.silence + feed.take);
        if period > periods / 2 {
            lowest = lowest.min(queued);
            highest = highest.max(queued);
        }
        queued -= pacer.rate() * (1.0 + drift_ppm / 1e6) / 100.0;
        if queued <= 0.0 {
            queued = 0.0;
            dry += 1;
        }
    }
    (lowest, highest, dry)
}

#[test]
fn the_delay_stays_bounded_for_hours_of_drift() {
    for drift in [-500.0, -100.0, 0.0, 100.0, 500.0] {
        let (lowest, highest, dry) = run(drift, 4.0);
        assert_eq!(dry, 0, "{drift} ppm ran dry");
        // Within 3 ms of the cushion.
        let cushion = f64::from(CUSHION);
        assert!(
            (lowest - cushion).abs() < 150.0 && (highest - cushion).abs() < 150.0,
            "{drift} ppm held {lowest}..{highest}"
        );
    }
}

#[test]
fn a_new_output_gets_a_cushion_of_silence_first() {
    let mut pacer = Pacer::new(RATE);
    assert_eq!(
        pacer.feed(0, 480),
        Feed {
            silence: CUSHION - 480,
            take: 480
        }
    );
    assert_eq!(
        pacer.feed(CUSHION - 480, 480),
        Feed {
            silence: 0,
            take: 480
        }
    );
}

#[test]
fn an_output_that_ran_dry_gets_a_new_cushion() {
    let mut pacer = Pacer::new(RATE);
    let _ = pacer.feed(0, 480);
    assert_eq!(pacer.feed(0, 0), Feed::default());
    assert_eq!(pacer.feed(0, 480).silence, CUSHION - 480);
}

#[test]
fn a_fill_too_large_for_the_rate_is_cut_back_at_once() {
    let mut pacer = Pacer::new(RATE);
    let _ = pacer.feed(0, 480);
    let feed = pacer.feed(CUSHION * 4, 480);
    assert_eq!(feed, Feed::default());
    // And a burst after a stall does not fill past the cushion.
    let feed = pacer.feed(100, CUSHION * 5);
    assert_eq!(feed.take, CUSHION - 100);
}

#[test]
fn the_rate_is_never_pulled_past_two_cents() {
    let mut pacer = Pacer::new(RATE);
    let _ = pacer.feed(0, 480);
    for _ in 0..60_000 {
        let _ = pacer.feed(CUSHION * 2, 480);
    }
    assert!((pacer.rate() - f64::from(RATE) * 1.001).abs() < 0.01);
    // The integral did not wind up meanwhile, so it comes back within a minute.
    for _ in 0..6_000 {
        let _ = pacer.feed(CUSHION - 960, 480);
    }
    assert!(pacer.rate() < f64::from(RATE));
}

#[test]
fn sound_fades_in_and_out_and_keeps_its_level() {
    let mut level = Level::new();
    let loud = [1.0_f32; 2 * 960];
    let mut played = [0.0_f32; 2 * 960];
    level.aim(0.5, RATE);
    level.apply(&loud, &mut played);
    assert!(
        played[0] < 0.01 && played[1] < 0.01,
        "no click at the start"
    );
    assert!(played.windows(3).all(|w| (w[2] - w[0]).abs() < 0.001));
    level.apply(&loud, &mut played);
    assert!((played[1919] - 0.5).abs() < 1e-6);
    level.aim(0.0, RATE);
    assert!(!level.is_silent());
    level.apply(&loud, &mut played);
    level.apply(&loud, &mut played);
    assert!(level.is_silent());
    assert_eq!(played[1919], 0.0);
}

#[test]
fn a_level_that_is_no_number_is_silence() {
    let mut level = Level::new();
    level.aim(1.0, RATE);
    level.aim(f32::NAN, RATE);
    let mut played = [1.0_f32; 4000];
    level.apply(&[1.0; 4000], &mut played);
    level.apply(&[1.0; 4000], &mut played);
    assert!(played.iter().all(|sample| *sample == 0.0));
}

#[test]
fn an_output_the_default_moved_to_plays_nothing_of_its_own() {
    let destination = output(0.5);
    let other = Some("{0.0.0.00000000}.{a}");
    assert_eq!(level_of(&destination, other, false), 0.5);
    // Windows gives ids in either case.
    let taken = "{0.0.0.00000000}.{B}";
    assert_eq!(level_of(&destination, Some(taken), false), 0.0);
    assert_eq!(level_of(&destination, None, false), 0.5);
}

#[test]
fn a_muted_default_output_mutes_the_group() {
    assert_eq!(level_of(&output(1.0), None, true), 0.0);
}
