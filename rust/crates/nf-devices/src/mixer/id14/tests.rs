//! The iD14 mixer against its real descriptor and a fake unit. No device is
//! opened.

use super::requests::channels;
use super::*;
use crate::usb_volume::ControlRequest;
use std::time::Duration;

/// The full descriptors of an Audient iD14 MkII.
const DESCRIPTORS: &[u8] = include_bytes!("../../linux/tests/fixtures/id14-mkii-descriptors.bin");

fn configuration() -> &'static [u8] {
    // The file starts with the device descriptor; the first configuration
    // follows it.
    let total = usize::from(u16::from_le_bytes([DESCRIPTORS[20], DESCRIPTORS[21]]));
    &DESCRIPTORS[18..18 + total]
}

fn layout() -> Layout {
    Layout::read(configuration(), false).expect("the iD14 has a mixer")
}

/// A unit that holds what is written and answers it. A request that hangs the
/// real unit fails the test.
#[derive(Default)]
struct Unit {
    held: BTreeMap<(u8, u16), Vec<u8>>,
    sent: Vec<(ControlRequest, Vec<u8>)>,
    fails_from: Option<usize>,
}

impl Transport for Unit {
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError> {
        if self.fails_from.is_some_and(|from| self.sent.len() >= from) {
            return Err(DeviceError::Io("no answer".to_string()));
        }
        let unit = (request.w_index >> 8) as u8;
        let [selector, channel] = request.w_value.to_be_bytes();
        let read = request.bm_request_type == 0xA1;
        assert_eq!(request.b_request, 1);
        assert_eq!(usize::from(request.w_length), data.len());
        match unit {
            MIXER => {
                assert!(!read, "the mixer unit is never read");
                assert!(selector == 1 && channel < 96);
            }
            MONITOR => {
                assert_eq!(channel, 0, "monitor channel {channel}");
                assert!(
                    matches!(selector, 0 | 3..=7 | 0x0c),
                    "selector {selector:#x}"
                );
            }
            ROUTER => assert!(selector == 6 && channel < 6),
            MIX_LEVELS => assert!(selector == 2 && (1..=6).contains(&channel)),
            HEADPHONES => assert!(matches!(selector, 1 | 2) && (5..=6).contains(&channel)),
            INPUTS => assert!(matches!(selector, 0x0b | 0x0d) && (1..=2).contains(&channel)),
            _ => panic!("unit {unit:#x}"),
        }
        let key = (unit, request.w_value);
        if read {
            data.fill(0);
            if let Some(held) = self.held.get(&key) {
                data.copy_from_slice(held);
            }
        } else {
            self.held.insert(key, data.to_vec());
        }
        self.sent.push((request, data.to_vec()));
        Ok(data.len())
    }

    fn sleep(&mut self, _: Duration) {}
}

impl Unit {
    fn db(&self, unit: u8, selector: u8, channel: u8) -> f32 {
        let value = (u16::from(selector) << 8) | u16::from(channel);
        let data = &self.held[&(unit, value)];
        f32::from(i16::from_le_bytes([data[0], data[1]])) / 256.0
    }

    /// The crosspoint of mixer input `input` into output `output`.
    fn point(&self, input: u8, output: u8) -> f32 {
        self.db(MIXER, 1, input * 6 + output)
    }

    fn apply(&mut self, desk: &mut Desk, changes: &[Change]) {
        let writes = desk.plan(layout(), changes).expect("allowed changes");
        send(self, &writes).expect("the unit answers");
    }
}

fn level(source: usize, mix: usize, db: f32) -> Change {
    Change::Level { source, mix, db }
}

fn switch(control: &str, on: bool) -> Change {
    Change::Switch {
        control: control.to_string(),
        on,
    }
}

#[test]
fn the_descriptor_decides_which_parts_exist() {
    let whole = layout();
    assert!(whole.mix_levels && whole.monitor && whole.headphones && whole.router && whole.inputs);
    assert!(!whole.headphone_level);
    assert_eq!(channels(configuration(), MIXER), Some(6));
    assert_eq!(channels(configuration(), INPUTS), Some(12));
    assert_eq!(channels(configuration(), ROUTER), Some(6));
    assert_eq!(channels(configuration(), 0x99), None);
    assert_eq!(Layout::read(&configuration()[..100], false), None);
}

#[test]
fn reading_asks_only_what_answers_and_nothing_is_written() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    desk.read(layout(), &mut unit).unwrap();
    assert!(unit
        .sent
        .iter()
        .all(|(request, _)| request.bm_request_type == 0xA1));
    let state = desk.state(layout(), "linux");
    // The crosspoints cannot be read, so they are unknown, not off.
    assert!(state
        .sources
        .iter()
        .flat_map(|source| &source.cells)
        .all(|cell| *cell == Cell::default()));
    assert_eq!(state.mixes[1].level_db, Some(0.0));
}

#[test]
fn a_fader_writes_the_crosspoints_of_its_source_and_mix_only() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    // Mic 2, centred into Cue A: -6 dB on both sides.
    unit.apply(&mut desk, &[level(1, 1, 0.0)]);
    assert_eq!(unit.sent.len(), 2);
    assert!((unit.point(1, 2) + 6.0).abs() < 0.01);
    assert!((unit.point(1, 3) + 6.0).abs() < 0.01);

    // Computer 1-2 into the speakers: left to left, right to right.
    unit.apply(&mut desk, &[level(6, 0, -10.0)]);
    assert_eq!(
        [unit.point(10, 0), unit.point(10, 1)],
        [-10.0, OFF_DB],
        "left"
    );
    assert_eq!(
        [unit.point(11, 0), unit.point(11, 1)],
        [OFF_DB, -10.0],
        "right"
    );
}

#[test]
fn pan_and_balance_move_one_side_and_never_add_level() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    let pan = |source, pan| Change::Pan {
        source,
        mix: 0,
        pan,
    };
    unit.apply(&mut desk, &[level(0, 0, 6.0), pan(0, 1.0)]);
    assert_eq!([unit.point(0, 0), unit.point(0, 1)], [OFF_DB, 6.0]);

    unit.apply(&mut desk, &[level(2, 0, 0.0), pan(2, 0.75)]);
    assert!(
        (unit.point(2, 0) + 6.02).abs() < 0.01,
        "the left side drops"
    );
    assert_eq!(unit.point(3, 1), 0.0, "the right side stays");
}

#[test]
fn mute_and_solo_silence_and_bring_the_level_back() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    let mute = |on| Change::Mute {
        source: 0,
        mix: 0,
        on,
    };
    let solo = |on| Change::Solo {
        source: 1,
        mix: 0,
        on,
    };
    unit.apply(&mut desk, &[level(0, 0, -3.0)]);
    unit.apply(&mut desk, &[mute(true)]);
    assert_eq!(unit.point(0, 0), OFF_DB);
    unit.apply(&mut desk, &[mute(false)]);
    assert!((unit.point(0, 0) + 9.0).abs() < 0.01);

    // Solo would overwrite levels that nobody knows.
    unit.apply(&mut desk, &[level(1, 0, 0.0)]);
    assert!(desk.plan(layout(), &[solo(true)]).is_err());
    let all: Vec<Change> = (2..SOURCES.len())
        .map(|source| level(source, 0, -20.0))
        .collect();
    unit.apply(&mut desk, &all);
    unit.apply(&mut desk, &[solo(true)]);
    assert_eq!(unit.point(0, 0), OFF_DB);
    assert_eq!(unit.point(10, 0), OFF_DB);
    assert!((unit.point(1, 0) + 6.0).abs() < 0.01);
    unit.apply(&mut desk, &[solo(false)]);
    assert!((unit.point(0, 0) + 9.0).abs() < 0.01);
    assert_eq!(unit.point(10, 0), -20.0);
}

#[test]
fn nothing_moves_from_an_unknown_level() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    for change in [
        Change::Pan {
            source: 0,
            mix: 0,
            pan: 1.0,
        },
        Change::Mute {
            source: 0,
            mix: 0,
            on: true,
        },
    ] {
        assert!(desk.plan(layout(), &[change]).is_err());
    }
    unit.apply(&mut desk, &[]);
    assert!(unit.sent.is_empty());
}

#[test]
fn levels_stay_inside_the_makers_limits() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    unit.apply(
        &mut desk,
        &[level(0, 0, 40.0), Change::MixLevel { mix: 2, db: 12.0 }],
    );
    assert!(unit.point(0, 0) <= LOUDEST_DB);
    assert_eq!(unit.db(MIX_LEVELS, 2, 5), 0.0);
    assert_eq!(unit.db(MIX_LEVELS, 2, 6), 0.0);
    let mixes = desk.state(layout(), "linux").mixes;
    assert!(mixes
        .iter()
        .map(|mix| mix.has_level)
        .eq([false, true, true]));
    assert_eq!(
        desk.state(layout(), "linux").sources[0].cells[0].level_db,
        Some(6.0)
    );
    for change in [
        level(0, 0, f32::NAN),
        level(9, 0, 0.0),
        level(0, 3, 0.0),
        // The unit would lower only the right side of the speakers.
        Change::MixLevel { mix: 0, db: -20.0 },
        Change::MixLevel { mix: 3, db: -20.0 },
        switch("phantom", true),
        Change::Choice {
            control: HEADPHONES_SOURCE.to_string(),
            option: 9,
        },
    ] {
        assert!(
            desk.plan(layout(), std::slice::from_ref(&change)).is_err(),
            "{change:?}"
        );
    }
}

#[test]
fn switches_and_the_route_are_written_and_read_back() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    unit.apply(
        &mut desk,
        &[
            switch("dim", true),
            switch("boost2", true),
            switch("phase1", true),
            switch(HEADPHONES_MUTE, true),
            Change::Choice {
                control: HEADPHONES_SOURCE.to_string(),
                option: 1,
            },
        ],
    );
    // Boost is +10 dB as `00 0a`.
    assert_eq!(unit.held[&(INPUTS, 0x0b02)], [0x00, 0x0a]);
    assert_eq!(unit.held[&(ROUTER, 0x0604)], [20]);
    assert_eq!(unit.held[&(ROUTER, 0x0605)], [21]);

    let mut fresh = Desk::default();
    fresh.read(layout(), &mut unit).unwrap();
    let state = fresh.state(layout(), "linux");
    let control = |id: &str| {
        let found = state.controls.iter().find(|control| control.id == id);
        found.unwrap().kind.clone()
    };
    for id in ["dim", "boost2", "phase1", HEADPHONES_MUTE] {
        assert_eq!(control(id), ControlKind::Switch { on: Some(true) }, "{id}");
    }
    assert_eq!(control("mute"), ControlKind::Switch { on: Some(false) });
    assert!(matches!(
        control(HEADPHONES_SOURCE),
        ControlKind::Choice {
            option: Some(1),
            ..
        }
    ));
}

#[test]
fn a_restored_mix_is_written_once_and_a_mute_is_never_heard() {
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    let saved = [
        Change::Mute {
            source: 0,
            mix: 0,
            on: true,
        },
        level(0, 0, 0.0),
    ];
    unit.apply(&mut desk, &saved);
    assert_eq!(unit.sent.len(), 2);
    assert_eq!([unit.point(0, 0), unit.point(0, 1)], [OFF_DB, OFF_DB]);
}

#[test]
fn a_failed_read_stops_at_once() {
    let mut unit = Unit {
        fails_from: Some(2),
        ..Unit::default()
    };
    let mut desk = Desk::default();
    assert!(desk.read(layout(), &mut unit).is_err());
    assert_eq!(unit.sent.len(), 2);
}

#[test]
fn what_a_failed_write_set_is_unknown_again() {
    let mut desk = Desk::default();
    let changes = [level(0, 0, 0.0), switch("dim", true)];
    desk.plan(layout(), &changes).unwrap();
    desk.forget(&changes);
    let state = desk.state(layout(), "linux");
    assert_eq!(state.sources[0].cells[0], Cell::default());
    assert_eq!(state.controls[1].kind, ControlKind::Switch { on: None });
}

#[test]
fn the_headphone_level_is_a_control_only_without_an_output_for_it() {
    let layout = Layout::read(configuration(), true).unwrap();
    let (mut unit, mut desk) = (Unit::default(), Desk::default());
    let headphones = |desk: &Desk| {
        let state = desk.state(layout, "macos");
        let found = state.controls.iter().find(|c| c.id == HEADPHONES_LEVEL);
        found.map(|control| control.kind.clone()).unwrap()
    };
    desk.read(layout, &mut unit).unwrap();
    // 0 dB on both channels means that the unit reports no level.
    assert!(matches!(
        headphones(&desk),
        ControlKind::Level { db: None, .. }
    ));
    let change = Change::ControlLevel {
        control: HEADPHONES_LEVEL.to_string(),
        db: 0.0,
    };
    send(&mut unit, &desk.plan(layout, &[change]).unwrap()).unwrap();
    assert_eq!(unit.db(HEADPHONES, 2, 5), LOUDEST_HEADPHONES_DB);
    assert_eq!(unit.db(HEADPHONES, 2, 6), LOUDEST_HEADPHONES_DB);
}

#[test]
fn every_control_takes_its_word_from_the_matrix() {
    for system in ["linux", "macos"] {
        for function in FUNCTIONS {
            assert!(
                support::lists(ID.0, ID.1, system, function),
                "{system}: {function} is not in supported-interfaces.json"
            );
        }
    }
    // Measured on Linux, written from code only on macOS.
    for (system, word) in [
        ("linux", support::Support::Tested),
        ("macos", support::Support::NotTested),
    ] {
        let state = Desk::default().state(layout(), system);
        assert_eq!(state.strip_support, word, "{system}");
    }
}

#[test]
fn the_saved_mix_keeps_the_latest_value_and_no_talkback() {
    let mut saved = Vec::new();
    for change in [
        level(0, 0, -10.0),
        switch(TALKBACK, true),
        level(0, 0, -4.0),
    ] {
        super::super::remember(&mut saved, &change);
    }
    assert_eq!(saved, [level(0, 0, -4.0)]);
}
