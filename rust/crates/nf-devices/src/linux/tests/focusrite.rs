//! The Focusrite and UCX II mixers through the Linux backend, on a made card.
//! No device node is opened.

use super::alsa_tests::Rig;
use super::fake_card::{control, Control};
use crate::mixer::{remember, Change, ControlKind, InterfaceMixers, MixerState, OFF_DB};
use std::time::Duration;

/// A Scarlett 18i20 of the third generation, on the port `1-2`.
const ID: &str = "1235:8215@1-2";
const PHANTOM: &str = "Line In 1-2 Phantom Power Capture Switch";
const PAD: &str = "Line In 1 Pad Capture Switch";
const LEVEL: &str = "Line In 1 Level Capture Enum";
const GAIN: &str = "Line In 1 Gain Capture Volume";

/// A mixer gain: -80..+12 dB in half steps.
fn gain(name: &'static str, raw: i64) -> Control {
    control(name, &[raw], 184, (-8000, 1200))
}

fn switch(name: &'static str) -> Control {
    Control {
        tlv: None,
        ..control(name, &[0], 1, (0, 0))
    }
}

fn choice(name: &'static str, items: &[&'static str], item: u32) -> Control {
    Control {
        item,
        items: items.to_vec(),
        tlv: None,
        ..control(name, &[0], 0, (0, 0))
    }
}

fn elements() -> Vec<Control> {
    // The kernel's other kind of dB range: the bottom, then one step.
    let line = |name| Control {
        tlv: Some(vec![1, 8, -12700_i32 as u32, 100]),
        ..control(name, &[117], 127, (0, 0))
    };
    vec![
        gain("Mix A Input 01 Playback Volume", 160),
        gain("Mix A Input 02 Playback Volume", 0),
        gain("Mix B Input 01 Playback Volume", 148),
        choice(
            "Mixer Input 01 Capture Enum",
            &["Off", "Analogue 1", "PCM 1"],
            1,
        ),
        choice(
            "Analogue Output 01 Playback Enum",
            &["Off", "PCM 1", "Mix A"],
            2,
        ),
        switch(PAD),
        choice(LEVEL, &["Line", "Inst"], 0),
        control(GAIN, &[10], 70, (0, 7000)),
        switch(PHANTOM),
        choice("Talkback Playback Enum", &["Disabled", "Off", "On"], 1),
        switch("Talkback Mix A Playback Switch"),
        switch("Dim Playback Switch"),
        line("Line 01 (Monitor L) Playback Volume"),
        line("Line 03 (Headphones L) Playback Volume"),
        switch("Line 03 Mute Playback Switch"),
        // The front knob holds this one.
        Control {
            writable: false,
            ..line("Line 04 (Headphones R) Playback Volume")
        },
        control("Level Meter", &[0], 4095, (0, 0)),
    ]
}

fn rig() -> Rig {
    let rig = Rig::new(0x1235, 0x8215, elements());
    std::fs::write(rig.device_folder().join("product"), "Scarlett 18i20 USB\n").unwrap();
    rig
}

fn state(rig: &Rig) -> MixerState {
    InterfaceMixers::state(&rig.backend, ID).unwrap()
}

fn apply(rig: &Rig, change: Change) -> MixerState {
    InterfaceMixers::apply(&rig.backend, ID, &[change]).unwrap()
}

fn kind<'a>(state: &'a MixerState, id: &str) -> Option<&'a ControlKind> {
    let found = state.controls.iter().find(|control| control.id == id);
    found.map(|control| &control.kind)
}

fn set_switch(control: &str) -> Change {
    Change::Switch {
        control: control.to_string(),
        on: true,
    }
}

#[test]
fn opening_the_mixer_shows_what_the_card_has_and_writes_nothing() {
    let rig = rig();
    let units = InterfaceMixers::list(&rig.backend).unwrap();
    assert_eq!(units.len(), 1);
    assert_eq!(
        (units[0].id.as_str(), units[0].name.as_str()),
        (ID, "Focusrite Scarlett 18i20 USB")
    );
    let state = state(&rig);
    assert!(state.keeps_mix && state.live);
    assert_eq!(state.notice, None);
    let mixes: Vec<_> = state
        .mixes
        .iter()
        .map(|mix| (mix.name.as_str(), mix.has_level))
        .collect();
    assert_eq!(mixes, [("Mix A", false), ("Mix B", false)]);
    assert_eq!(state.source_max_db, 12.0);
    let cells: Vec<Vec<_>> = state
        .sources
        .iter()
        .map(|source| {
            assert!(!source.pan && !source.mute && !source.solo);
            let cells = source.cells.iter();
            cells.map(|cell| (cell.level_db, cell.absent)).collect()
        })
        .collect();
    assert_eq!(
        cells,
        [
            [(Some(0.0), false), (Some(-6.0), false)],
            // Raw 0 is silence, and Mix B has no gain for this input.
            [(Some(OFF_DB), false), (None, true)],
        ]
    );
    assert_eq!(
        kind(&state, "Line 03 (Headphones L) Playback Volume"),
        Some(&ControlKind::Level {
            db: Some(-10.0),
            min: -127.0,
            max: 0.0
        })
    );
    // Outputs 1 and 2 are the output's volume, and a knob holds line 4.
    assert_eq!(kind(&state, "Line 01 (Monitor L) Playback Volume"), None);
    assert_eq!(kind(&state, "Line 04 (Headphones R) Playback Volume"), None);
    assert_eq!(state.outputs.len(), 1);
    let asks_twice: Vec<_> = state
        .controls
        .iter()
        .filter(|control| control.confirm)
        .map(|control| (control.id.as_str(), control.name.as_str()))
        .collect();
    assert_eq!(asks_twice, [(PHANTOM, "Input 1-2 48V")]);
    assert_eq!(rig.writes(), []);
    assert_eq!(rig.fake.0.lock().unwrap().midi, []);
}

#[test]
fn one_move_writes_one_element() {
    let rig = rig();
    let level = |db| Change::Level {
        source: 0,
        mix: 1,
        db,
    };
    apply(&rig, level(-12.0));
    apply(&rig, level(OFF_DB));
    apply(&rig, set_switch(PAD));
    apply(
        &rig,
        Change::Choice {
            control: LEVEL.to_string(),
            option: 1,
        },
    );
    let state = apply(
        &rig,
        Change::ControlLevel {
            control: GAIN.to_string(),
            db: 30.0,
        },
    );
    assert_eq!(
        rig.writes(),
        [
            ("Mix B Input 01 Playback Volume".into(), vec![136]),
            ("Mix B Input 01 Playback Volume".into(), vec![0]),
            (PAD.into(), vec![1]),
            (LEVEL.into(), vec![1]),
            (GAIN.into(), vec![30]),
        ]
    );
    assert_eq!(
        kind(&state, LEVEL),
        Some(&ControlKind::Choice {
            option: Some(1),
            options: vec!["Line".into(), "Inst".into()]
        })
    );
}

#[test]
fn what_the_card_does_not_have_is_refused_and_nothing_is_written() {
    let rig = rig();
    let refused = [
        Change::Level {
            source: 1,
            mix: 1,
            db: 0.0,
        },
        Change::Level {
            source: 0,
            mix: 0,
            db: f32::NAN,
        },
        Change::Pan {
            source: 0,
            mix: 0,
            pan: 0.5,
        },
        Change::MixLevel { mix: 0, db: 0.0 },
        set_switch("Line In 2 Pad Capture Switch"),
        set_switch("Mix A Input 01 Playback Volume"),
        Change::Choice {
            control: LEVEL.to_string(),
            option: 2,
        },
        Change::ControlLevel {
            control: "Line 04 (Headphones R) Playback Volume".to_string(),
            db: 0.0,
        },
        Change::ControlLevel {
            control: "Line 01 (Monitor L) Playback Volume".to_string(),
            db: 0.0,
        },
    ];
    for change in refused {
        let error = InterfaceMixers::apply(&rig.backend, ID, std::slice::from_ref(&change));
        assert!(error.is_err(), "{change:?}");
    }
    assert_eq!(rig.writes(), []);
}

#[test]
fn phantom_power_and_talkback_are_never_saved() {
    let mut saved = Vec::new();
    remember(&mut saved, &set_switch(PHANTOM));
    remember(&mut saved, &set_switch("Talkback Mix A Playback Switch"));
    let talkback = Change::Choice {
        control: "Talkback Playback Enum".to_string(),
        option: 2,
    };
    remember(&mut saved, &talkback);
    assert_eq!(saved, []);
    remember(&mut saved, &set_switch(PAD));
    assert_eq!(saved.len(), 1);
}

#[test]
fn what_is_turned_on_the_unit_is_read_again() {
    let rig = rig();
    let pad = |state: &MixerState| kind(state, PAD).cloned();
    assert_eq!(
        pad(&state(&rig)),
        Some(ControlKind::Switch { on: Some(false) })
    );
    assert!(!InterfaceMixers::wait(&rig.backend, ID).unwrap());

    {
        let mut bus = rig.fake.0.lock().unwrap();
        let control = bus.controls.iter_mut().find(|c| c.name == PAD).unwrap();
        control.values = vec![1];
        bus.changed = true;
    }
    assert!(InterfaceMixers::wait(&rig.backend, ID).unwrap());
    assert_eq!(
        pad(&state(&rig)),
        Some(ControlKind::Switch { on: Some(true) })
    );
    assert_eq!(rig.writes(), []);
}

#[test]
fn a_unit_unplugged_in_the_middle_is_an_answer() {
    let rig = rig();
    state(&rig);
    rig.fake.0.lock().unwrap().unplugged = true;
    for error in [
        // First: it still holds the card that was opened before the unplug.
        InterfaceMixers::wait(&rig.backend, ID).map(drop),
        InterfaceMixers::state(&rig.backend, ID).map(drop),
        InterfaceMixers::apply(&rig.backend, ID, &[set_switch(PAD)]).map(drop),
    ] {
        let error = error.unwrap_err().to_string();
        assert!(error.contains("does not answer"), "{error}");
    }
    // The sound server has seen it too.
    rig.pactl.replace(super::fake_pactl::SINKS, "[]");
    assert!(InterfaceMixers::state(&rig.backend, ID).is_err());
    assert_eq!(rig.writes(), []);
}

#[test]
fn a_unit_plugged_in_again_is_read_through_a_new_card() {
    let rig = rig();
    state(&rig);
    let replug = || rig.fake.0.lock().unwrap().plug += 1;
    replug();
    assert_eq!(state(&rig).sources.len(), 2);
    replug();
    // What is shown is that of the old plug, so it is read again.
    assert!(InterfaceMixers::wait(&rig.backend, ID).unwrap());
    assert!(!InterfaceMixers::wait(&rig.backend, ID).unwrap());
}

#[test]
fn a_refused_or_busy_card_is_not_said_to_be_unplugged() {
    let rig = rig();
    // EACCES and EBUSY.
    for (code, words) in [(13, "does not let"), (16, "Another program")] {
        rig.fake.0.lock().unwrap().write_error = Some(code);
        let error = InterfaceMixers::apply(&rig.backend, ID, &[set_switch(PAD)]).unwrap_err();
        assert!(error.to_string().contains(words), "{error}");
    }
}

#[test]
fn a_model_the_kernel_shows_nothing_of_says_why() {
    let rig = Rig::new(0x1235, 0x821d, Vec::new());
    let state = InterfaceMixers::state(&rig.backend, "1235:821d@1-2").unwrap();
    assert!(state.sources.is_empty());
    assert!(state.notice.unwrap().contains("fcp-server"));
}

#[test]
fn a_ucx_ii_is_asked_and_written_through_its_midi_port() {
    let (vendor, product) = crate::mixer::ucx2::ID;
    let mut rig = Rig::new(vendor, product, Vec::new());
    let id = format!("{vendor:04x}:{product:04x}@1-2");
    let units = InterfaceMixers::list(&rig.backend).unwrap();
    assert_eq!(units[0].id, id);
    let state = InterfaceMixers::state(&rig.backend, &id).unwrap();
    // The made unit says nothing: everything is unknown.
    assert!(state.notice.is_some());
    assert_eq!(state.sources[0].cells[1].level_db, None);
    assert_eq!(state.outputs.len(), 1);
    {
        let bus = rig.fake.0.lock().unwrap();
        assert_eq!(bus.asked.len(), 1);
        assert_eq!((bus.asked[0].0, bus.asked[0].1), (1, 1), "card 1, port 2");
        assert_eq!(bus.midi, []);
    }

    let dim = Change::Switch {
        control: "dim".to_string(),
        on: true,
    };
    InterfaceMixers::apply(&rig.backend, &id, &[dim]).unwrap();
    let sent = rig.fake.0.lock().unwrap().midi.clone();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].0, sent[0].1, sent[0].2.len()), (1, 1, 1));

    let mixers = std::sync::Arc::get_mut(&mut rig.backend.mixers).unwrap();
    mixers.ask_again = Some(Duration::ZERO);
    assert!(InterfaceMixers::wait(&rig.backend, &id).unwrap());
    assert_eq!(rig.writes(), [], "no ALSA control of the card is written");
}
