//! The UCX II mixer against a fake MIDI port that holds registers.

use super::*;
use crate::mixer::remember;

const ID_A: &str = "2a39:3fd9@test";

/// A port that answers the question with what it holds and keeps what is sent.
#[derive(Default)]
struct Unit {
    holds: Vec<(u16, u16)>,
    asked: usize,
    sent: Vec<(u16, u16)>,
    gone: bool,
}

impl Link for Unit {
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>, String> {
        assert_eq!(question, ucx2_sysex(0x3e04, 0x67cd), "only the question");
        if self.gone {
            return Err("the interface is gone".to_string());
        }
        self.asked += 1;
        Ok(self
            .holds
            .iter()
            .flat_map(|(register, value)| ucx2_sysex(*register, *value))
            .collect())
    }

    fn send(&mut self, messages: &[Vec<u8>]) -> Result<(), String> {
        if self.gone {
            return Err("the interface is gone".to_string());
        }
        for message in messages {
            for (register, value) in ucx2_registers(message) {
                self.sent.push((register, value as u16));
            }
        }
        Ok(())
    }
}

fn state(desks: &Desks, unit: &mut Unit) -> MixerState {
    desks.state(ID_A, 1, unit, "linux")
}

fn apply(desks: &Desks, unit: &mut Unit, change: Change) -> Result<MixerState, DeviceError> {
    desks.apply(ID_A, 1, unit, &[change], "linux")
}

fn control<'a>(state: &'a MixerState, id: &str) -> &'a Control {
    state.controls.iter().find(|c| c.id == id).expect(id)
}

fn switch(id: &str, on: bool) -> Change {
    Change::Switch {
        control: id.to_string(),
        on,
    }
}

#[test]
fn opening_only_asks_and_what_is_not_reported_stays_unknown() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    // Analog 1/2 mix: input 1 at 0 dB in the middle, and dim is on.
    unit.holds = vec![(0x2000, 0), (0x2000, 0x8000), (DIM, 1)];
    let state = state(&desks, &mut unit);

    assert_eq!((unit.asked, unit.sent.len()), (1, 0));
    assert_eq!(state.notice, None);
    assert_eq!(state.sources[0].cells[0].level_db, Some(0.0));
    assert_eq!(state.sources[0].cells[0].pan, Some(0.5));
    assert_eq!(state.sources[1].cells[0].level_db, None);
    assert_eq!(state.sources[0].cells[1].level_db, None);
    assert_eq!(state.sources[20].cells[0].level_db, None);
    assert_eq!(state.mixes[1].level_db, None);
    assert_eq!(
        control(&state, "dim").kind,
        ControlKind::Switch { on: Some(true) }
    );
    assert_eq!(
        control(&state, "phantom0").kind,
        ControlKind::Switch { on: None }
    );
    assert!(state.keeps_mix && state.live);
}

#[test]
fn the_unit_is_shown_as_it_reports_itself() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    // Playback 1/2 at unity straight across the second mix (outputs 3 and 4).
    unit.holds = vec![
        (0x40a0, 0x9000),
        (0x40e1, 0x9000),
        (0x0580, -200_i16 as u16),
        (0x05c0, -200_i16 as u16),
        (0x0008, 300),
        (0x0089, 1),
        (0x0049, 1),
    ];
    let state = state(&desks, &mut unit);
    assert_eq!(state.sources[20].name, "Playback 1/2");
    assert_eq!(state.sources[20].cells[1].level_db, Some(0.0));
    assert_eq!(state.sources[20].cells[1].pan, Some(0.5));
    assert_eq!(state.mixes[1].level_db, Some(-20.0));
    assert!(!state.mixes[0].has_level, "outputs 1/2 are the monitor");
    assert_eq!(
        control(&state, "phantom1").kind,
        ControlKind::Switch { on: Some(true) }
    );
    assert_eq!(
        control(&state, "phantom0").kind,
        ControlKind::Switch { on: None }
    );
    assert_eq!(
        control(&state, "gain0").kind,
        ControlKind::Level {
            db: Some(30.0),
            min: 0.0,
            max: 75.0
        }
    );
    assert_eq!(
        control(&state, "reflevel2").kind,
        ControlKind::Choice {
            option: Some(1),
            options: vec!["+13 dBu".to_string(), "+19 dBu".to_string()]
        }
    );

    // A knob was turned on the unit: the next answer shows it.
    unit.holds.push((0x0008, 400));
    let again = desks.state(ID_A, 1, &mut unit, "linux");
    assert!(matches!(
        control(&again, "gain0").kind,
        ControlKind::Level { db: Some(db), .. } if db == 40.0
    ));
}

#[test]
fn one_move_writes_only_the_registers_of_what_was_moved() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    state(&desks, &mut unit);

    // A mono input in a stereo mix: a gain to each side, level and pan shown.
    let level = |source, mix| Change::Level {
        source,
        mix,
        db: 0.0,
    };
    apply(&desks, &mut unit, level(2, 1)).unwrap();
    let centre = encode_gain(std::f32::consts::FRAC_PI_4.cos());
    assert_eq!(
        unit.sent,
        [
            (0x4082, centre),
            (0x40c2, centre),
            (0x2082, 0),
            (0x2082, 0x8000),
        ]
    );

    unit.sent.clear();
    apply(&desks, &mut unit, level(21, 0)).unwrap();
    assert_eq!(unit.sent, [(0x4022, 0x9000), (0x4063, 0x9000)]);

    unit.sent.clear();
    apply(&desks, &mut unit, switch("phantom1", true)).unwrap();
    assert_eq!(unit.sent, [(0x0049, 1)]);

    unit.sent.clear();
    let mix = Change::MixLevel { mix: 2, db: 6.0 };
    let state = apply(&desks, &mut unit, mix).unwrap();
    assert_eq!(unit.sent, [(0x0600, 0), (0x0640, 0)], "never above 0 dB");
    assert_eq!(state.mixes[2].level_db, Some(0.0));
}

#[test]
fn a_hard_pan_sends_one_side_only_and_reads_back() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    let change = |pan| Change::Pan {
        source: 0,
        mix: 0,
        pan,
    };
    let level = Change::Level {
        source: 0,
        mix: 0,
        db: -6.0,
    };
    assert!(
        apply(&desks, &mut unit, change(1.0)).is_err(),
        "no level yet"
    );
    apply(&desks, &mut unit, level).unwrap();
    unit.sent.clear();
    let state = apply(&desks, &mut unit, change(1.0)).unwrap();
    assert_eq!(unit.sent[0], (0x4000, 0));
    assert_eq!(unit.sent[1], (0x4040, encode_gain(gain_of(-6.0))));
    assert_eq!(unit.sent[3], (0x2000, 100 | 0x8000));
    assert_eq!(state.sources[0].cells[0].pan, Some(1.0));
    assert_eq!(state.sources[0].cells[0].level_db, Some(-6.0));
}

#[test]
fn a_playback_balance_is_kept_while_the_pair_is_off() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    // Playback 1/2 into the first mix: left at unity, right at a quarter.
    let shown = |left, right| vec![(0x4000 | 0x20, left), (0x4040 | 0x21, right)];
    let pan = |state: &MixerState| state.sources[20].cells[0].pan;
    let level = |db| Change::Level {
        source: 20,
        mix: 0,
        db,
    };
    unit.holds = shown(0x9000, 0x2000);
    assert_eq!(pan(&state(&desks, &mut unit)), Some(0.125));

    // Turned off on the unit, and then from here.
    unit.holds = shown(0, 0);
    assert_eq!(pan(&state(&desks, &mut unit)), Some(0.125));
    apply(&desks, &mut unit, level(OFF_DB)).unwrap();
    unit.sent.clear();
    apply(&desks, &mut unit, level(0.0)).unwrap();
    assert_eq!(
        unit.sent,
        [(0x4000 | 0x20, 0x9000), (0x4040 | 0x21, 0x2000)]
    );

    // A balance that is set while the pair is off is kept too.
    apply(&desks, &mut unit, level(OFF_DB)).unwrap();
    let change = Change::Pan {
        source: 20,
        mix: 0,
        pan: 0.875,
    };
    let after = apply(&desks, &mut unit, change).unwrap();
    assert_eq!(pan(&after), Some(0.875));
}

#[test]
fn what_the_unit_does_not_have_is_refused_and_nothing_is_sent() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    for change in [
        Change::Mute {
            source: 0,
            mix: 0,
            on: true,
        },
        Change::MixLevel { mix: 0, db: 0.0 },
        Change::Level {
            source: 30,
            mix: 0,
            db: 0.0,
        },
        switch("phantom7", true),
        switch("gain0", true),
        Change::Choice {
            control: "reflevel2".to_string(),
            option: 2,
        },
    ] {
        let result = apply(&desks, &mut unit, change.clone());
        assert!(result.is_err(), "{change:?}");
    }
    assert!(unit.sent.is_empty());
}

#[test]
fn phantom_power_asks_twice_and_is_never_saved() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    let state = state(&desks, &mut unit);
    let asks: Vec<&str> = state
        .controls
        .iter()
        .filter(|c| c.confirm)
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(asks, ["phantom0", "phantom1"]);

    let mut saved = Vec::new();
    remember(&mut saved, &switch("phantom0", true));
    assert!(saved.is_empty());
}

#[test]
fn an_unplugged_unit_is_an_answer() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    unit.holds = vec![(DIM, 1)];
    state(&desks, &mut unit);
    unit.gone = true;
    let gone = state(&desks, &mut unit);
    assert_eq!(gone.notice.as_deref(), Some("the interface is gone"));
    assert!(apply(&desks, &mut unit, switch("dim", false)).is_err());
    // What could not be written is not shown as written.
    let after = state(&desks, &mut unit);
    assert_eq!(
        control(&after, "dim").kind,
        ControlKind::Switch { on: Some(true) }
    );
    // Plugged in again, nothing of the old unit is left.
    unit.gone = false;
    unit.holds.clear();
    let new = desks.state(ID_A, 2, &mut unit, "linux");
    assert_eq!(control(&new, "dim").kind, ControlKind::Switch { on: None });
    assert_eq!(new.notice.as_deref(), Some(NOT_ANSWERING));
}

#[test]
fn another_cc_mix_setting_is_said() {
    let (desks, mut unit) = (Desks::default(), Unit::default());
    unit.holds = vec![(CC_MIX, 1)];
    let state = state(&desks, &mut unit);
    assert_eq!(state.notice.as_deref(), Some(OTHER_CC_MIX));
}

#[test]
fn gain_registers_hold_the_numbers_of_oscmix() {
    assert_eq!(encode_gain(0.0), 0);
    assert_eq!(encode_gain(0.25), 0x2000);
    assert_eq!(encode_gain(1.0), 0x9000);
    assert_eq!(decode_gain(0x9000), 1.0);
    assert_eq!(decode_gain(0x2000), 0.25);
    // Phase turned: 0xf000 is unity, negative.
    assert_eq!(decode_gain(0xf000), 1.0);
    let six = gain_of(6.0);
    assert_eq!(db_of(decode_gain(encode_gain(six))), 6.0);
}
