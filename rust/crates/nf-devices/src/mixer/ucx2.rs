//! The mixer of the RME Fireface UCX II in class-compliant mode, over MIDI.
//! Registers and encodings are those of michaelforney/oscmix (ISC), which
//! `scripts/licences.py` names with its notice; `oscmix.c` and
//! `device_ffucxii.c`. A real unit takes about 200 register writes every 20 ms
//! and drops the rest, and its phase and mute registers do nothing to the
//! sound while a program controls it (thomas-nelson23/Openface-Mixer,
//! `docs/HARDWARE.md`), so neither is offered.
//!
//! The unit keeps its mix and sends it when asked. What it does not send is
//! unknown, not zero. No other model of the family has a complete register map
//! in oscmix, so only this one is driven.

use super::{
    support, Cell, Change, Control, ControlKind, MixBus, MixSource, MixerState, MixerUnit, OFF_DB,
};
use crate::midi_volume::{ucx2_registers, ucx2_sysex, SysexAssembler, UCX2_REFRESH};
use crate::types::DeviceError;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub(crate) const ID: (u16, u16) = (0x2a39, 0x3fd9);
/// Every unit id of this family starts with it.
pub(crate) const PREFIX: &str = "2a39:3fd9";
pub(crate) const NAME: &str = "RME Fireface UCX II";
/// The unit's second MIDI port takes the registers; the first is its MIDI jack.
pub(crate) const PORT: u32 = 1;
/// How long the unit has to send its registers.
pub(crate) const DUMP_LIMIT: Duration = Duration::from_millis(500);
/// It is asked again this often while its mixer is shown: it tells what was
/// turned on it only when asked.
pub(crate) const ASK_AGAIN: Duration = Duration::from_secs(3);
/// No port to reach it on.
pub(crate) const NO_PORT: &str =
    "The interface cannot be reached over MIDI. Put it in class-compliant mode.";

const INPUTS: [&str; 20] = [
    "Mic/Line 1",
    "Mic/Line 2",
    "Inst/Line 3",
    "Inst/Line 4",
    "Analog 5",
    "Analog 6",
    "Analog 7",
    "Analog 8",
    "SPDIF L",
    "SPDIF R",
    "AES L",
    "AES R",
    "ADAT 1",
    "ADAT 2",
    "ADAT 3",
    "ADAT 4",
    "ADAT 5",
    "ADAT 6",
    "ADAT 7",
    "ADAT 8",
];
/// One mix for each pair of outputs. The 20 playback channels pair alike.
const PAIRS: [&str; 10] = [
    "Analog 1/2",
    "Analog 3/4",
    "Analog 5/6",
    "Phones 7/8",
    "SPDIF",
    "AES",
    "ADAT 1/2",
    "ADAT 3/4",
    "ADAT 5/6",
    "ADAT 7/8",
];
const SOURCES: usize = INPUTS.len() + PAIRS.len();

/// Below this TotalMix is off.
const FLOOR_DB: f32 = -65.0;
const SOURCE_MAX_DB: f32 = 6.0;
const OFF_TENTHS: i16 = -650;

/// Gains, `out << 6 | source`; playback channels are sources from 0x20.
const GAINS: u16 = 0x4000;
const PLAYBACK: u16 = 0x20;
/// What TotalMix shows for an input: one register takes the level and, with
/// bit 15, the pan.
const FADERS: u16 = 0x2000;
const PAN_FLAG: u16 = 0x8000;
/// Output volume of output n is `0x0500 + 0x40 * n`.
const VOLUMES: u16 = 0x0500;
const MONO: u16 = 0x3051;
const DIM_LEVEL: u16 = 0x3054;
const DIM: u16 = 0x3055;
/// 0 is "TotalMix App": the mixer is what is heard.
const CC_MIX: u16 = 0x307b;

const INPUT_GAIN: u16 = 0x08;
/// 48 V on the microphone inputs, the reference level on the others.
const INPUT_48V_OR_LEVEL: u16 = 0x09;
const INPUT_AUTOSET: u16 = 0x0a;
const INPUT_HIZ: u16 = 0x0b;
const REFERENCE_LEVELS: [&str; 2] = ["+13 dBu", "+19 dBu"];

const NOT_ANSWERING: &str = "The interface does not answer over MIDI. Put it in class-compliant mode and close other apps that use its MIDI port.";
const OTHER_CC_MIX: &str = "The interface's CC Mix setting is not TotalMix, so this mixer is not heard. Change it on the front panel.";

/// The MIDI port of one unit, open for one question or one change.
pub(crate) trait Link {
    /// Sends `question` and returns every SysEx byte that answers it.
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>, String>;
    fn send(&mut self, messages: &[Vec<u8>]) -> Result<(), String>;
}

/// One thing a change writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Write {
    register: u16,
    value: u16,
}

/// What the unit has said, and what was written to it since. A fader register
/// is kept twice, for its level and for its pan.
#[derive(Debug, Default)]
pub(crate) struct Desk {
    registers: BTreeMap<(u16, bool), u16>,
    /// The last balance of each playback pair and mix that had a gain.
    balances: BTreeMap<(usize, usize), f32>,
}

fn is_fader(register: u16) -> bool {
    (FADERS..FADERS + 20 * 0x40).contains(&register)
}

fn key(register: u16, value: u16) -> (u16, bool) {
    (register, is_fader(register) && value & PAN_FLAG != 0)
}

/// The low 15 bits as a signed number.
fn signed15(value: u16) -> i16 {
    ((value << 1) as i16) >> 1
}

/// The number of a gain register: 0x8000 is unity. Larger ones are sent with
/// bit 15 set and three bits fewer.
fn encode_gain(gain: f32) -> u16 {
    let value = (gain * 32768.0).round().clamp(0.0, 65536.0) as i32;
    if value > 0x4000 {
        ((value >> 3) - 0x8000) as u16
    } else {
        value as u16
    }
}

/// A negative gain is the same level with the phase turned.
fn decode_gain(value: u16) -> f32 {
    let magnitude = f32::from(signed15(value & 0x7fff)).abs();
    if value & 0x8000 != 0 {
        magnitude / 4096.0
    } else {
        magnitude / 32768.0
    }
}

fn db_of(gain: f32) -> f32 {
    let db = 20.0 * gain.log10();
    if db <= FLOOR_DB {
        OFF_DB
    } else {
        (db * 10.0).round() / 10.0
    }
}

fn gain_of(db: f32) -> f32 {
    if db <= FLOOR_DB {
        0.0
    } else {
        10_f32.powf(db / 20.0)
    }
}

fn tenths(db: f32) -> i16 {
    if db <= FLOOR_DB {
        OFF_TENTHS
    } else {
        (db * 10.0).round() as i16
    }
}

fn level_of(tenths: i16) -> f32 {
    if tenths <= OFF_TENTHS {
        OFF_DB
    } else {
        f32::from(tenths) / 10.0
    }
}

/// The gain registers of a source in a mix: left, right.
fn gain_registers(source: usize, mix: usize) -> [u16; 2] {
    let left = mix as u16 * 2;
    let [a, b] = match source.checked_sub(INPUTS.len()) {
        // A playback pair goes straight across.
        Some(pair) => {
            let first = PLAYBACK + pair as u16 * 2;
            [first, first + 1]
        }
        None => [source as u16; 2],
    };
    [GAINS | left << 6 | a, GAINS | (left + 1) << 6 | b]
}

/// The display register of an input in a mix; playback has none.
fn fader_register(source: usize, mix: usize) -> Option<u16> {
    (source < INPUTS.len()).then(|| FADERS | (mix as u16 * 2) << 6 | source as u16)
}

fn input_register(input: usize, setting: u16) -> u16 {
    (input as u16) << 6 | setting
}

fn volume_register(output: usize) -> u16 {
    VOLUMES + 0x40 * output as u16
}

/// Id, name, register and what kind of control it is.
struct Setting {
    id: String,
    name: String,
    register: u16,
    kind: Kind,
    function: &'static str,
    confirm: bool,
    group: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum Kind {
    Switch,
    /// Its value is one of [`REFERENCE_LEVELS`].
    Choice,
    /// In tenths of a dB.
    Level(f32, f32),
}

fn settings() -> Vec<Setting> {
    let monitor = |id: &str, name: &str, register, kind, function| Setting {
        id: id.to_string(),
        name: name.to_string(),
        register,
        kind,
        function,
        confirm: false,
        group: None,
    };
    let mut all = vec![
        monitor("dim", "Dim", DIM, Kind::Switch, "Mute, Dim, Mono and Alt"),
        monitor(
            "mono",
            "Mono",
            MONO,
            Kind::Switch,
            "Mute, Dim, Mono and Alt",
        ),
        monitor(
            "dimLevel",
            "Dim level",
            DIM_LEVEL,
            Kind::Level(FLOOR_DB, 0.0),
            "Dim level",
        ),
    ];
    let mut input = |id: &str, name: &str, input: usize, setting, kind| {
        let phantom = id == "phantom";
        all.push(Setting {
            id: format!("{id}{input}"),
            name: format!("{} {name}", INPUTS[input]),
            register: input_register(input, setting),
            kind,
            function: if phantom {
                "Phantom power"
            } else {
                "Input settings"
            },
            confirm: phantom,
            group: Some("Inputs"),
        });
    };
    for channel in 0..2 {
        input("phantom", "48V", channel, INPUT_48V_OR_LEVEL, Kind::Switch);
    }
    for channel in 0..8 {
        let most = if channel < 2 { 75.0 } else { 24.0 };
        input("gain", "gain", channel, INPUT_GAIN, Kind::Level(0.0, most));
    }
    for channel in 2..8 {
        input(
            "reflevel",
            "level",
            channel,
            INPUT_48V_OR_LEVEL,
            Kind::Choice,
        );
    }
    for channel in 0..4 {
        input("autoset", "Autoset", channel, INPUT_AUTOSET, Kind::Switch);
    }
    for channel in 2..4 {
        input("hiz", "Hi-Z", channel, INPUT_HIZ, Kind::Switch);
    }
    all
}

impl Desk {
    fn get(&self, register: u16) -> Option<u16> {
        self.registers.get(&(register, false)).copied()
    }

    fn pan_register(&self, register: u16) -> Option<u16> {
        self.registers.get(&(register, true)).copied()
    }

    /// Keeps the balance of each playback pair that has a gain: two gains of
    /// zero, which is how this unit is muted, hold none.
    fn keep_balances(&mut self) {
        for source in INPUTS.len()..SOURCES {
            for mix in 0..PAIRS.len() {
                let cell = self.cell(source, mix);
                if cell.level_db.is_some_and(|db| db > OFF_DB) {
                    if let Some(pan) = cell.pan {
                        self.balances.insert((source, mix), pan);
                    }
                }
            }
        }
    }

    /// Takes in what the unit sent. Returns whether it held a register.
    fn heard(&mut self, bytes: &[u8]) -> bool {
        let mut any = false;
        SysexAssembler::default().push(bytes, |frame| {
            for (register, value) in ucx2_registers(frame) {
                let value = value as u16;
                self.registers.insert(key(register, value), value);
                any = true;
            }
        });
        any
    }

    fn cell(&self, source: usize, mix: usize) -> Cell {
        let [left, right] = gain_registers(source, mix).map(|at| self.get(at).map(decode_gain));
        let fader = fader_register(source, mix);
        let shown_pan = fader
            .and_then(|at| self.pan_register(at))
            .map(|value| (f32::from(signed15(value)) / 200.0 + 0.5).clamp(0.0, 1.0));
        let (level_db, pan) = match (left, right) {
            (Some(left), Some(right)) if source < INPUTS.len() => {
                let gain = left.hypot(right);
                let pan = if gain > 0.0 {
                    Some(right.atan2(left) / std::f32::consts::FRAC_PI_2)
                } else {
                    shown_pan.or(Some(0.5))
                };
                (Some(db_of(gain)), pan)
            }
            (Some(left), Some(right)) => {
                let gain = left.max(right);
                let pan = if gain <= 0.0 {
                    self.balances.get(&(source, mix)).copied().unwrap_or(0.5)
                } else if left >= right {
                    right / gain / 2.0
                } else {
                    1.0 - left / gain / 2.0
                };
                (Some(db_of(gain)), Some(pan))
            }
            _ => {
                let level = fader.and_then(|at| self.get(at));
                (level.map(|value| level_of(signed15(value))), shown_pan)
            }
        };
        Cell {
            level_db,
            pan,
            ..Cell::default()
        }
    }

    fn control(&self, setting: &Setting, system: &str) -> Control {
        let value = self.get(setting.register);
        let kind = match setting.kind {
            Kind::Switch => ControlKind::Switch {
                on: value.map(|value| value != 0),
            },
            Kind::Choice => ControlKind::Choice {
                option: value
                    .map(|value| usize::from(value & 0xf))
                    .filter(|option| *option < REFERENCE_LEVELS.len()),
                options: REFERENCE_LEVELS.map(str::to_string).to_vec(),
            },
            Kind::Level(min, max) => ControlKind::Level {
                db: value.map(|value| f32::from(value as i16) / 10.0),
                min,
                max,
            },
        };
        Control {
            id: setting.id.clone(),
            name: setting.name.clone(),
            source: None,
            kind,
            support: support::of(ID.0, ID.1, system, setting.function),
            confirm: setting.confirm,
            group: setting.group.map(str::to_string),
        }
    }

    /// The mixer as it is known, without outputs.
    fn state(&self, id: &str, system: &str) -> MixerState {
        let support = |function| support::of(ID.0, ID.1, system, function);
        let mixes = PAIRS
            .iter()
            .enumerate()
            .map(|(mix, name)| MixBus {
                name: (*name).to_string(),
                level_db: self
                    .get(volume_register(mix * 2))
                    .filter(|_| mix > 0)
                    .map(|value| level_of(value as i16)),
                // Outputs 1 and 2 are the monitor, set by the volume.
                has_level: mix > 0,
            })
            .collect();
        let sources = (0..SOURCES)
            .map(|source| {
                let pair = source.checked_sub(INPUTS.len());
                MixSource {
                    name: match pair {
                        Some(pair) => format!("Playback {}/{}", pair * 2 + 1, pair * 2 + 2),
                        None => INPUTS[source].to_string(),
                    },
                    stereo: pair.is_some(),
                    pan: true,
                    mute: false,
                    solo: false,
                    cells: (0..PAIRS.len()).map(|mix| self.cell(source, mix)).collect(),
                }
            })
            .collect();
        let notice = self
            .get(CC_MIX)
            .is_some_and(|value| value != 0)
            .then(|| OTHER_CC_MIX.to_string());
        MixerState {
            id: id.to_string(),
            name: NAME.to_string(),
            mixes,
            sources,
            controls: settings()
                .iter()
                .map(|setting| self.control(setting, system))
                .collect(),
            outputs: Vec::new(),
            strip_support: support("Mix faders, pan, mute and solo"),
            mix_level_support: support("Mix level"),
            notice,
            source_max_db: SOURCE_MAX_DB,
            mix_max_db: 0.0,
            keeps_mix: true,
            live: true,
        }
    }

    /// The registers of one input or playback pair in one mix.
    fn cell_writes(source: usize, mix: usize, db: f32, pan: f32, out: &mut Vec<Write>) {
        let gain = gain_of(db);
        let [left, right] = if source < INPUTS.len() {
            let angle = pan * std::f32::consts::FRAC_PI_2;
            [gain * angle.cos(), gain * angle.sin()]
        } else {
            // A balance lowers the other side only.
            [
                gain * (2.0 * (1.0 - pan)).min(1.0),
                gain * (2.0 * pan).min(1.0),
            ]
        };
        for (register, gain) in gain_registers(source, mix).into_iter().zip([left, right]) {
            out.push(Write {
                register,
                value: encode_gain(gain),
            });
        }
        if let Some(register) = fader_register(source, mix) {
            let fifteen = |value: i16| value as u16 & 0x7fff;
            let percent = ((pan - 0.5) * 200.0).round() as i16;
            out.push(Write {
                register,
                value: fifteen(tenths(db)),
            });
            out.push(Write {
                register,
                value: fifteen(percent) | PAN_FLAG,
            });
        }
    }

    /// What to write for one change, which must be a thing this unit has.
    fn writes(&self, change: &Change) -> Result<Vec<Write>, DeviceError> {
        let invalid = |why: &str| DeviceError::Invalid(why.to_string());
        let none = || invalid("the interface has no such control");
        let number = |value: f32| {
            value
                .is_finite()
                .then_some(value)
                .ok_or_else(|| invalid("a level must be a number"))
        };
        let exists = |source: usize, mix: usize| {
            (source < SOURCES && mix < PAIRS.len())
                .then_some(())
                .ok_or_else(none)
        };
        let setting = |id: &str| {
            settings()
                .into_iter()
                .find(|setting| setting.id == id)
                .ok_or_else(none)
        };
        let one = |register, value| Ok(vec![Write { register, value }]);
        let mut writes = Vec::new();
        match change {
            Change::Level { source, mix, db } => {
                exists(*source, *mix)?;
                let db = number(*db)?.clamp(OFF_DB, SOURCE_MAX_DB);
                let pan = self.cell(*source, *mix).pan.unwrap_or(0.5);
                Self::cell_writes(*source, *mix, db, pan, &mut writes);
            }
            Change::Pan { source, mix, pan } => {
                exists(*source, *mix)?;
                let pan = number(*pan)?.clamp(0.0, 1.0);
                let db = self
                    .cell(*source, *mix)
                    .level_db
                    .ok_or_else(|| invalid("set the level of this source first"))?;
                Self::cell_writes(*source, *mix, db, pan, &mut writes);
            }
            Change::MixLevel { mix, db } => {
                if *mix == 0 || *mix >= PAIRS.len() {
                    return Err(none());
                }
                let value = tenths(number(*db)?.min(0.0)) as u16;
                for output in [mix * 2, mix * 2 + 1] {
                    writes.push(Write {
                        register: volume_register(output),
                        value,
                    });
                }
            }
            Change::Switch { control, on } => {
                let setting = setting(control)?;
                if !matches!(setting.kind, Kind::Switch) {
                    return Err(none());
                }
                return one(setting.register, u16::from(*on));
            }
            Change::ControlLevel { control, db } => {
                let setting = setting(control)?;
                let Kind::Level(min, max) = setting.kind else {
                    return Err(none());
                };
                let value = (number(*db)?.clamp(min, max) * 10.0).round() as i16;
                return one(setting.register, value as u16);
            }
            Change::Choice { control, option } => {
                let setting = setting(control)?;
                if !matches!(setting.kind, Kind::Choice) || *option >= REFERENCE_LEVELS.len() {
                    return Err(none());
                }
                return one(setting.register, *option as u16);
            }
            Change::Mute { .. } | Change::Solo { .. } => return Err(none()),
        }
        Ok(writes)
    }
}

/// The desks of the units, by id, with the plug-in each belongs to. One lock
/// for all of them, so that questions and changes never meet on a port.
#[derive(Debug, Default)]
pub(crate) struct Desks(Mutex<BTreeMap<String, (u64, Desk)>>);

fn desk<'a>(
    desks: &'a mut MutexGuard<'_, BTreeMap<String, (u64, Desk)>>,
    id: &str,
    plug: u64,
) -> &'a mut Desk {
    let entry = desks.entry(id.to_string()).or_default();
    if entry.0 != plug {
        *entry = (plug, Desk::default());
    }
    &mut entry.1
}

impl Desks {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, (u64, Desk)>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Asks the unit for its registers, which changes nothing, and returns the
    /// mixer. `plug` differs after a replug.
    pub(crate) fn state(
        &self,
        id: &str,
        plug: u64,
        link: &mut dyn Link,
        system: &str,
    ) -> MixerState {
        let (register, value) = UCX2_REFRESH;
        let mut desks = self.lock();
        let answer = link.ask(&ucx2_sysex(register, value));
        let desk = desk(&mut desks, id, plug);
        let problem = match answer {
            Ok(bytes) => {
                let heard = desk.heard(&bytes);
                desk.keep_balances();
                (!heard).then(|| NOT_ANSWERING.to_string())
            }
            Err(reason) => Some(reason),
        };
        let mut state = desk.state(id, system);
        state.notice = problem.or(state.notice);
        state
    }

    /// Writes `changes`, each only its own registers.
    pub(crate) fn apply(
        &self,
        id: &str,
        plug: u64,
        link: &mut dyn Link,
        changes: &[Change],
        system: &str,
    ) -> Result<MixerState, DeviceError> {
        let mut desks = self.lock();
        let desk = desk(&mut desks, id, plug);
        for change in changes {
            let writes = desk.writes(change)?;
            let messages: Vec<Vec<u8>> = writes
                .iter()
                .map(|write| ucx2_sysex(write.register, write.value).to_vec())
                .collect();
            link.send(&messages).map_err(DeviceError::Io)?;
            for write in writes {
                desk.registers
                    .insert(key(write.register, write.value), write.value);
            }
            // A balance set while the pair is off is in no register.
            if let Change::Pan { source, mix, pan } = change {
                if *source >= INPUTS.len() {
                    desk.balances.insert((*source, *mix), pan.clamp(0.0, 1.0));
                }
            }
            desk.keep_balances();
        }
        Ok(desk.state(id, system))
    }
}

/// The unit's entry in the list.
pub(crate) fn unit(at: &str) -> MixerUnit {
    MixerUnit {
        id: format!("{PREFIX}@{at}"),
        name: NAME.to_string(),
    }
}

#[cfg(test)]
mod tests;
