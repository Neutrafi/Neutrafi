//! The iD14 MkII as two outputs: their names, the headphone route and the
//! headphones' own level.

use super::*;

const PROFILE_PRO: &str = "alsa_output.usb-Audient_Audient_iD14-00.pro-output-0";

fn db(value: i16) -> [u8; 2] {
    (value * 256).to_le_bytes()
}

impl Rig {
    fn bus<R>(&self, f: impl FnOnce(&mut Bus) -> R) -> R {
        f(&mut self.usb.0.lock().unwrap())
    }

    fn sources(&self) -> [u8; 2] {
        self.bus(|bus| bus.sources)
    }

    /// The raw values of the headphones' channels.
    fn phones(&self) -> [i16; 2] {
        self.bus(|bus| bus.phones.map(i16::from_le_bytes))
    }

    /// The writes that reached `entity`.
    fn sets(&self, entity: u16) -> usize {
        self.bus(|bus| {
            bus.requests
                .iter()
                .filter(|request| request.bm_request_type == 0x21 && request.w_index >> 8 == entity)
                .count()
        })
    }

    fn device_of(&self, uid: &str) -> AudioDevice {
        self.pactl.replace("get-default-sink", SPEAKERS);
        let devices = self.backend.list_devices().unwrap();
        devices
            .into_iter()
            .find(|device| device.uid == uid)
            .unwrap()
    }

    fn only_the_sink(&self, uid: &str) {
        let one = sink(
            3,
            uid,
            "Audient iD14 Pro",
            false,
            stereo(65536, 65536),
            json!({"device.bus": "usb", "sysfs.path": CARD}),
        );
        self.pactl.replace(SINKS, json!([one]).to_string());
    }
}

#[test]
fn the_two_outputs_are_named_after_what_they_play_on() {
    let rig = Rig::new();
    assert_eq!(rig.device_of(SPEAKERS).name, "Audient iD14 (Speakers)");
    assert_eq!(rig.device_of(PHONES).name, "Audient iD14 (Headphones)");

    write(&rig.device(), "idProduct", "000d");
    assert_eq!(
        rig.device_of(SPEAKERS).name,
        "iD14",
        "the iD24 keeps its names"
    );
    assert_eq!(rig.device_of(PHONES).name, "iD14");
}

#[test]
fn another_profile_keeps_its_name_and_the_sound_server_volume() {
    let rig = Rig::new();
    rig.only_the_sink(PROFILE_PRO);
    let device = rig.device_of(PROFILE_PRO);
    assert_eq!(device.name, "Audient iD14 Pro");
    assert_eq!(device.volume.unwrap().path, "hardware");
    assert!(device
        .volume_reason
        .unwrap()
        .contains("Choose the HiFi profile"));
    rig.backend.output_starts(PROFILE_PRO).unwrap();
    assert_eq!(rig.opens(), 0);
}

#[test]
fn starting_on_the_headphones_gives_them_channels_3_and_4_and_release_restores() {
    let rig = Rig::new();
    rig.bus(|bus| bus.sources = [27, 28]);
    rig.backend.output_starts(PHONES).unwrap();
    assert_eq!(rig.sources(), [2, 3]);
    // Starting again must not take our own route for the one to restore.
    rig.backend.output_starts(PHONES).unwrap();
    rig.backend.release_outputs().unwrap();
    assert_eq!(rig.sources(), [27, 28]);
    let sent = rig.transfers();
    rig.backend.release_outputs().unwrap();
    assert_eq!(rig.transfers(), sent, "nothing left to put back");
}

#[test]
fn a_route_that_is_not_a_mix_is_restored_as_the_makers() {
    // Our own route, left by a crash; playback channels; a source past the mixes.
    for had in [[2, 3], [0, 1], [31, 33]] {
        let rig = Rig::new();
        rig.bus(|bus| bus.sources = had);
        rig.backend.output_starts(PHONES).unwrap();
        rig.backend.release_outputs().unwrap();
        assert_eq!(rig.sources(), [31, 32], "{had:?}");
    }
}

#[test]
fn nothing_is_written_until_the_headphones_play() {
    let rig = Rig::new();
    rig.device_of(PHONES);
    rig.backend.output_starts(SPEAKERS).unwrap();
    rig.backend.output_starts("a-group").unwrap();
    rig.backend.release_outputs().unwrap();
    rig.bus(|bus| {
        let route = |request: &ControlRequest| request.w_index >> 8 == 0x33;
        assert!(!bus.requests.iter().any(route));
        assert!(!bus
            .requests
            .iter()
            .any(|request| request.bm_request_type == 0x21));
    });
}

#[test]
fn a_replugged_unit_is_routed_afresh_and_owes_nothing() {
    let rig = Rig::new();
    rig.bus(|bus| bus.sources = [27, 28]);
    rig.backend.output_starts(PHONES).unwrap();
    // Unplugged and back: the unit forgot the route.
    write(&rig.device(), "devnum", "9\n");
    rig.bus(|bus| bus.sources = [31, 32]);
    let sent = rig.transfers();
    rig.backend.release_outputs().unwrap();
    assert_eq!(rig.transfers(), sent);

    rig.backend.output_starts(PHONES).unwrap();
    assert_eq!(rig.sources(), [2, 3]);
    std::fs::remove_dir_all(rig.device()).unwrap();
    let sent = rig.transfers();
    rig.backend.release_outputs().unwrap();
    assert_eq!(rig.transfers(), sent, "an unplugged unit is not asked");
}

#[test]
fn a_route_that_fails_is_said_in_details_until_it_works() {
    let rig = Rig::new();
    rig.bus(|bus| bus.stalls = Some((0x21, 0x33)));
    assert!(rig.backend.output_starts(PHONES).is_err());
    let reason = rig.device_of(PHONES).volume_reason.unwrap();
    assert!(
        reason.starts_with("The headphones may stay silent"),
        "{reason}"
    );
    assert_eq!(rig.device_of(SPEAKERS).volume_reason, None);

    rig.bus(|bus| bus.stalls = None);
    rig.later();
    rig.backend.output_starts(PHONES).unwrap();
    assert_eq!(rig.device_of(PHONES).volume_reason, None);

    let rig = Rig::new();
    rig.bus(|bus| bus.open_error = Some(13));
    assert!(rig.backend.output_starts(PHONES).is_err());
    let reason = rig.device_of(PHONES).volume_reason.unwrap();
    assert!(
        reason.starts_with("The headphones may stay silent"),
        "{reason}"
    );
    assert!(reason.contains("Install the udev rule"), "{reason}");
}

#[test]
fn a_route_waits_out_a_change_of_sample_rate() {
    let rig = Rig::new();
    rig.volume(PHONES);
    rig.rates(48_000, 96_000);
    rig.backend.output_starts(PHONES).unwrap();
    assert_eq!(rig.clock.sleeps(), [Duration::from_secs(2)]);
}

#[test]
fn the_headphones_have_their_own_level() {
    let rig = Rig::new();
    let speakers = rig.volume(SPEAKERS);
    let phones = rig.volume(PHONES);
    assert_eq!(phones.path, "usb");
    assert_ne!(phones.level, speakers.level);
    assert!(rig.backend.volume_known(PHONES, &phones));

    let taken = rig.backend.set_volume(PHONES, 0.25).unwrap();
    assert!((taken.level - 0.25).abs() < 0.01, "{}", taken.level);
    let [left, right] = rig.phones();
    assert_eq!(left, right);
    assert_eq!((rig.sets(0x0a), rig.sets(0x36)), (2, 0));
    assert_eq!(rig.volume(SPEAKERS), speakers);
}

#[test]
fn both_headphone_channels_move_by_the_same_step() {
    let rig = Rig::new();
    rig.bus(|bus| bus.phones = [db(-30), db(-20)]);
    rig.backend.set_volume(PHONES, 0.5).unwrap();
    let [left, right] = rig.phones();
    assert_eq!(right - left, 10 * 256);
}

#[test]
fn a_full_headphone_level_still_reads_as_a_level() {
    let rig = Rig::new();
    let taken = rig.backend.set_volume(PHONES, 1.0).unwrap();
    assert_eq!(taken.path, "usb");
    assert_eq!(rig.phones(), [-1, -1]);
    rig.later();
    assert_eq!(rig.volume(PHONES).path, "usb");
}

#[test]
fn an_unreported_headphone_level_is_never_written() {
    for stall in [None, Some((0xA1, 0x0a))] {
        let rig = Rig::new();
        rig.bus(|bus| {
            bus.stalls = stall;
            if stall.is_none() {
                bus.phones = [[0; 2]; 2];
            }
        });
        let device = rig.device_of(PHONES);
        assert_eq!(device.volume.unwrap().path, "hardware");
        let reason = device.volume_reason.unwrap();
        assert!(reason.contains("does not report the level"), "{reason}");
        rig.later();
        rig.pactl
            .ok(&format!("set-sink-volume {PHONES} 32768 32768"), "");
        let taken = rig.backend.set_volume(PHONES, 0.5).unwrap();
        assert_eq!(taken.path, "hardware");
        assert_eq!(rig.sets(0x0a), 0, "{stall:?}");
    }
}

#[test]
fn one_silent_channel_at_full_is_still_a_level() {
    let rig = Rig::new();
    rig.bus(|bus| bus.phones = [[0; 2], db(-6)]);
    assert_eq!(rig.volume(PHONES).path, "usb");
}

#[test]
fn headphone_reads_that_time_out_silence_the_whole_unit() {
    let rig = Rig::new();
    rig.bus(|bus| bus.takes = Duration::from_secs(60));
    let reason = rig.device_of(PHONES).volume_reason.unwrap();
    assert!(reason.contains("does not answer"), "{reason}");
    let sent = rig.transfers();
    rig.later();
    rig.volume(SPEAKERS);
    assert!(rig.backend.output_starts(PHONES).is_err());
    assert_eq!(rig.transfers(), sent);
}

#[test]
fn a_unit_that_does_not_list_the_router_is_never_asked_for_it() {
    let rig = Rig::new();
    let mut without = DESCRIPTORS.to_vec();
    for at in 0..without.len() - 4 {
        if without[at..at + 4] == [0x14, 0x24, 0x09, 0x33] {
            without[at + 3] ^= 0x40;
        }
    }
    write(&rig.device(), "descriptors", without);
    assert!(rig.backend.output_starts(PHONES).is_err());
    assert_eq!(rig.opens(), 0);
}

#[test]
fn the_probe_report_shows_both_levels_and_the_route() {
    let rig = Rig::new();
    let report = rig.backend.usb.report(&rig.backend.sinks().unwrap());
    assert!(report.contains("control Uac"), "{report}");
    assert!(
        report.contains("headphones channels 5/6 level="),
        "{report}"
    );
    assert!(report.contains("sources=[31, 32]"), "{report}");
    assert_eq!(
        report.matches("headphones channels").count(),
        1,
        "once a unit"
    );

    rig.bus(|bus| bus.phones = [[0; 2]; 2]);
    let report = rig.backend.usb.report(&rig.backend.sinks().unwrap());
    assert!(report.contains("channels 5/6 not reported"), "{report}");
    rig.bus(|bus| {
        assert!(bus
            .requests
            .iter()
            .all(|request| request.bm_request_type == 0xA1));
    });
}
