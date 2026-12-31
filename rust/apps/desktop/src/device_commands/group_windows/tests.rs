use super::*;
use nf_eq::GlobalEq;

const SPEAKERS: &str = "{0.0.0.00000000}.{a}";
const HEADPHONES: &str = "{0.0.0.00000000}.{b}";

fn target(uid: &str, trim_db: f64, muted: bool) -> GroupTarget {
    GroupTarget {
        route_id: uid.to_string(),
        device_uid: uid.to_string(),
        left_channel: 1,
        right_channel: 2,
        sample_rate: 48_000.0,
        trim_db,
        muted,
        route: nf_live::Route {
            trim_db: -1.0,
            ..nf_live::Route::default()
        },
    }
}

fn preamp(db: f32) -> GlobalEq {
    GlobalEq {
        preamp_db: db,
        ..GlobalEq::default()
    }
}

#[test]
fn the_engine_plays_the_further_outputs_at_their_trim() {
    let destinations = further(&[
        target(SPEAKERS, -6.0, false),
        target(HEADPHONES, -6.0206, false),
        target("third", 0.0, true),
    ]);
    let ids: Vec<&str> = destinations.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, [HEADPHONES, "third"], "the first one gets no stream");
    assert!((destinations[0].gain - 0.5).abs() < 1e-4);
    assert_eq!(destinations[1].gain, 0.0);
}

#[test]
fn each_effect_plays_its_output_and_the_first_one_its_trim_and_mute() {
    let mut control = CorrectionControl::default();
    control.play_on(SPEAKERS);
    control.set_eq_of(SPEAKERS, preamp(-3.0));
    control.set_eq_of(HEADPHONES, preamp(-9.0));
    let targets = [target(SPEAKERS, -6.0, true), target(HEADPHONES, -6.0, true)];

    // Windows gives ids in either case.
    let first = params_for(&control, &targets, &SPEAKERS.to_uppercase()).expect("in the group");
    assert_eq!((first.route.trim_db, first.route.muted), (-7.0, true));
    assert_eq!(first.eq, preamp(-3.0));

    // The engine trims the further ones, so their effect must not again.
    let further = params_for(&control, &targets, HEADPHONES).expect("in the group");
    assert_eq!((further.route.trim_db, further.route.muted), (-1.0, false));
    assert_eq!(further.eq, preamp(-9.0));

    assert!(params_for(&control, &targets, "elsewhere").is_none());
}

#[test]
fn the_card_says_which_output_cannot_play_or_has_no_effect() {
    let targets = [target(SPEAKERS, 0.0, false), target(HEADPHONES, 0.0, false)];
    let name = |uid: &str| if uid == SPEAKERS { "A" } else { "B" }.to_string();
    let both = [SPEAKERS.to_uppercase(), HEADPHONES.to_string()];
    let fine = [DestinationStatus {
        id: HEADPHONES.to_string(),
        problem: None,
    }];
    assert!(notices(&targets, name, &both, Some(SPEAKERS), &fine).is_empty());

    let held = [DestinationStatus {
        id: HEADPHONES.to_string(),
        problem: Some("Another app uses this output in exclusive mode.".to_string()),
    }];
    assert_eq!(
        notices(&targets, name, &[], Some("elsewhere"), &held),
        [
            "A has no Neutrafi effect, so it plays without correction, \
             and its trim and mute do nothing.",
            "A is not the default output of Windows, so it does not play with the group.",
            "B: Another app uses this output in exclusive mode.",
            "B has no Neutrafi effect, so it plays without correction.",
        ]
    );
}
