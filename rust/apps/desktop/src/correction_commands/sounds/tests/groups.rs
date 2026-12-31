//! The sound of the outputs of a group.

use super::*;

#[test]
fn a_destination_plays_its_output_on_its_own_route_and_one_bypass() {
    let mut rig = Rig::new("destination");
    let control = &mut rig.control;
    control.set_eq_of(SPEAKERS, eq(-6.0));
    control.set_eq_of(HEADPHONES, eq(2.0));
    control.set_enabled(true).expect("on");
    let route = nf_live::Route {
        channels: [2, 3],
        ..nf_live::Route::default()
    };

    let other = control.destination_params(HEADPHONES, route);
    assert_eq!((other.route, other.bypassed), (route, false));
    // A flat output goes through its chain too, to be as late as the others.
    let plain = nf_live::Route::default();
    assert!(control.destination_params("never-used", plain).process);
    assert_eq!(other.eq, eq(2.0));
    control.set_bypass(true);
    assert!(control.destination_params(HEADPHONES, route).bypassed);
    // The same output as the first one, on other channels.
    let same = control.destination_params(SPEAKERS, route);
    assert_eq!((same.route, same.eq), (route, eq(-6.0)));
}

#[test]
fn the_sound_an_earlier_version_saved_for_a_group_is_kept_and_not_listed() {
    let mut rig = Rig::new("group-sound");
    let control = &mut rig.control;
    control.set_eq_of("group-desk", eq(-6.0));
    control.set_eq_of(HEADPHONES, eq(2.0));
    assert!(
        control.sounds().contains_key("group-desk"),
        "saved as it was"
    );
    let listed: Vec<String> = control.listed_sounds().into_keys().collect();
    assert!(!listed.contains(&"group-desk".to_string()), "{listed:?}");
    assert!(listed.contains(&HEADPHONES.to_string()), "{listed:?}");
    assert!(!crate::device_commands::is_group_id("groupon-dac"));
}

#[test]
fn night_of_another_output_follows_the_one_volume_of_a_group_on_macos() {
    let mut rig = Rig::new("group-night");
    let control = &mut rig.control;
    let night = night_room_profile(1.0);
    rig.profiles.save(&night).expect("save profile");
    control.set_correction(HEADPHONES, &night).expect("night");
    let bands = |control: &CorrectionControl| {
        control
            .destination_params(HEADPHONES, nf_live::Route::default())
            .night
    };
    let loud = bands(control);
    control.set_night_volume(0.1);
    // On Linux each further output has a volume of its own.
    assert_eq!(bands(control) != loud, cfg!(target_os = "macos"));
}

#[test]
fn deleting_a_profile_leaves_the_unused_sound_of_a_group_alone() {
    let mut rig = Rig::new("group-forget");
    let control = &mut rig.control;
    for output in ["group-desk", HEADPHONES] {
        control.set_correction(output, &room("den")).expect("den");
    }
    assert_eq!(control.forget_profile("den"), [HEADPHONES]);
    let kept = control.sound_of("group-desk").correction;
    assert_eq!(kept.as_deref(), Some("den"));
}
