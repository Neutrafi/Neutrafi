//! The mixer of the iD14 MkII through the Linux backend: the spare interface,
//! the back-off and who owns the headphones' route.

use super::*;
use crate::mixer::{Change, ControlKind, InterfaceMixers, MixerState, Support};

const ID: &str = "2708:0008";

/// The router's channels 4 and 5 are the headphones.
fn headphones(option: usize) -> Change {
    Change::Choice {
        control: "headphonesSource".to_string(),
        option,
    }
}

fn fader(db: f32) -> Change {
    Change::Level {
        source: 0,
        mix: 0,
        db,
    }
}

impl Rig {
    fn state(&self) -> MixerState {
        self.later();
        InterfaceMixers::state(&self.backend, ID).unwrap()
    }
}

#[test]
fn a_connected_unit_has_a_mixer_and_listing_it_sends_nothing() {
    let rig = Rig::new();
    let mixers = InterfaceMixers::list(&rig.backend).unwrap();
    assert_eq!(mixers[0].id, ID);
    assert_eq!(rig.opens(), 0);

    write(&rig.device(), "idProduct", "000d");
    assert!(InterfaceMixers::list(&rig.backend).unwrap().is_empty());
}

#[test]
fn the_mixer_is_read_over_the_spare_interface_and_never_written_by_a_read() {
    let rig = Rig::new();
    let state = rig.state();
    assert_eq!(state.notice, None);
    let outputs: Vec<_> = state.outputs.iter().map(|o| (&*o.id, o.support)).collect();
    assert_eq!(
        outputs,
        [(SPEAKERS, Support::Tested), (PHONES, Support::Reported)]
    );
    let bus = rig.usb.0.lock().unwrap();
    assert_eq!(bus.claimed, [4]);
    assert!(bus
        .requests
        .iter()
        .all(|request| request.bm_request_type == 0xA1 && request.w_index & 0xff == 4));
}

#[test]
fn a_value_stays_until_the_device_is_unplugged() {
    let rig = Rig::new();
    let applied = InterfaceMixers::apply(&rig.backend, ID, &[fader(-4.0)]).unwrap();
    assert_eq!(applied.sources[0].cells[0].level_db, Some(-4.0));
    assert_eq!(rig.state().sources[0].cells[0].level_db, Some(-4.0));
    assert_eq!(
        rig.transfers(),
        2 + 16,
        "two writes, then one read of all it reports"
    );

    write(&rig.device(), "devnum", "8\n");
    assert_eq!(rig.state().sources[0].cells[0].level_db, None);
}

#[test]
fn a_silent_unit_is_left_alone_and_what_was_set_stays_unknown() {
    let rig = Rig::new();
    rig.usb.0.lock().unwrap().fails = Some(io::ErrorKind::TimedOut);
    let error = InterfaceMixers::apply(&rig.backend, ID, &[fader(0.0)]).unwrap_err();
    assert!(error.to_string().contains("does not answer"), "{error}");
    let asked = rig.transfers();

    rig.usb.0.lock().unwrap().fails = None;
    let state = rig.state();
    assert!(state.notice.is_some());
    assert_eq!(state.sources[0].cells[0].level_db, None);
    assert!(InterfaceMixers::apply(&rig.backend, ID, &[fader(0.0)]).is_err());
    assert_eq!(rig.transfers(), asked, "nothing is sent while it is silent");
    assert_eq!(
        rig.volume(SPEAKERS).path,
        "hardware",
        "one back-off for both"
    );
}

#[test]
fn a_source_the_user_picks_owns_the_headphones_route() {
    let rig = Rig::new();
    InterfaceMixers::apply(&rig.backend, ID, &[headphones(1)]).unwrap();
    assert_eq!(rig.usb.0.lock().unwrap().sources, [20, 21]);

    // Neutrafi starts and stops on the headphones output: the choice stays.
    rig.backend.output_starts(PHONES).unwrap();
    assert_eq!(rig.usb.0.lock().unwrap().sources, [20, 21]);
    rig.backend.release_outputs().unwrap();
    assert_eq!(rig.usb.0.lock().unwrap().sources, [20, 21]);
    rig.pactl.replace("get-default-sink", SPEAKERS);
    let phones = rig.backend.list_devices().unwrap().remove(1);
    let reason = phones.volume_reason.unwrap();
    assert!(reason.contains("Cue A"), "{reason}");
}

#[test]
fn a_pick_after_neutrafi_routed_the_headphones_is_not_undone() {
    let rig = Rig::new();
    rig.backend.output_starts(PHONES).unwrap();
    let state = rig.state();
    let route = state.controls.iter().find(|c| c.id == "headphonesSource");
    assert!(matches!(
        route.unwrap().kind,
        ControlKind::Choice {
            option: Some(3),
            ..
        }
    ));
    InterfaceMixers::apply(&rig.backend, ID, &[headphones(0)]).unwrap();
    rig.backend.release_outputs().unwrap();
    assert_eq!(rig.usb.0.lock().unwrap().sources, [31, 32]);
}
