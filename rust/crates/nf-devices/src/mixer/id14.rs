//! The mixer of the Audient iD14 MkII (2708:0008): requests, and what is known
//! about its state. The facts are those of Jenil09/id14-linux
//! `docs/PROTOCOL.md` and VinneyUK/iDVolume.
//!
//! Some requests hang the unit until it is unplugged, so:
//! - the mixer unit is only written, never read;
//! - the monitor unit is asked on channel 0 only, and only for the selectors
//!   listed here. Selectors 0x10 and 0x19 are never read, and 0x18, which
//!   stores to the unit's memory, is never written;
//! - no unit or channel that the descriptor does not list is asked.

use super::{
    support, Cell, Change, Control, ControlKind, Key, MixBus, MixSource, MixerState, OFF_DB,
};
use crate::types::DeviceError;
use crate::usb_volume::Transport;
use requests::{get, get_db, raw, write};
pub(crate) use requests::{send, Layout, Write};
use std::collections::BTreeMap;

mod requests;

pub(crate) const ID: (u16, u16) = (0x2708, 0x0008);
pub(crate) const UNIT_ID: &str = "2708:0008";
pub(crate) const NAME: &str = "Audient iD14 MkII";

const MIXER: u8 = 0x3c;
const MIX_LEVELS: u8 = 0x0c;
const MONITOR: u8 = 0x36;
const HEADPHONES: u8 = 0x0a;
const INPUTS: u8 = 0x0b;
const ROUTER: u8 = 0x33;

const HEADPHONE_CHANNELS: [u8; 2] = [5, 6];
const HEADPHONE_OUTPUTS: [u8; 2] = [4, 5];
const MIXES: [&str; 3] = ["Speakers mix", "Cue A", "Cue B"];
/// The mixes with a level, and the first channel of each. The speakers mix has
/// none: the unit takes a level for its left side and lowers only the right one
/// (measured, see DEVICE_COMPATIBILITY.md). The cue mixes are not measured.
const MIX_LEVEL_CHANNELS: [(usize, u8); 2] = [(1, 3), (2, 5)];

/// The loudest a source goes into a mix.
const LOUDEST_DB: f32 = 6.0;
/// The unit answers 0 dB for a headphone level that it does not report, so 0
/// is never written.
const LOUDEST_HEADPHONES_DB: f32 = -1.0 / 256.0;

/// Name, first mixer input, whether it is a stereo pair.
const SOURCES: [(&str, u8, bool); 9] = [
    ("Mic 1", 0, false),
    ("Mic 2", 1, false),
    ("Optical 1-2", 2, true),
    ("Optical 3-4", 4, true),
    ("Optical 5-6", 6, true),
    ("Optical 7-8", 8, true),
    ("Computer 1-2", 10, true),
    ("Computer 3-4", 12, true),
    ("Computer 5-6", 14, true),
];

/// Id, name, selector, and the function in the support matrix.
const SWITCHES: [(&str, &str, u8, &str); 6] = [
    ("mute", "Mute", 0x04, "Mute, Dim, Mono and Alt"),
    ("dim", "Dim", 0x05, "Mute, Dim, Mono and Alt"),
    ("mono", "Mono", 0x00, "Mute, Dim, Mono and Alt"),
    ("polarity", "Polarity", 0x03, "Polarity and Talkback"),
    ("alt", "Alt", 0x0c, "Mute, Dim, Mono and Alt"),
    (TALKBACK, "Talkback", 0x07, "Polarity and Talkback"),
];
pub(crate) const TALKBACK: &str = "talkback";
const DIM_LEVEL: &str = "dimLevel";
const HEADPHONES_LEVEL: &str = "headphonesLevel";
const HEADPHONES_MUTE: &str = "headphonesMute";
pub(crate) const HEADPHONES_SOURCE: &str = "headphonesSource";

/// What the headphones can play, and the router's numbers for it.
pub(crate) const HEADPHONE_SOURCES: [(&str, [u8; 2]); 5] = [
    ("Speakers mix", [31, 32]),
    ("Cue A", [20, 21]),
    ("Cue B", [22, 23]),
    ("Computer 3-4", [2, 3]),
    ("Computer 5-6", [4, 5]),
];

/// Id, name, mic input, selector.
const INPUT_SWITCHES: [(&str, &str, usize, u8); 4] = [
    ("boost1", "+10 dB", 0, 0x0b),
    ("phase1", "Phase", 0, 0x0d),
    ("boost2", "+10 dB", 1, 0x0b),
    ("phase2", "Phase", 1, 0x0d),
];
/// +10 dB in 1/256 dB, the only boost.
const BOOST: i16 = 10 * 256;

/// The functions of the support matrix that the mixer drives.
#[cfg(test)]
pub(crate) const FUNCTIONS: [&str; 9] = [
    "Mix faders, pan, mute and solo",
    "Mix level",
    "Mute, Dim, Mono and Alt",
    "Polarity and Talkback",
    "Dim level",
    "Headphone mute",
    "Headphone level",
    "Headphones source",
    "Input boost and phase",
];

/// What the mix law of the maker's app does: a mono source is at -6 dB on each
/// side in the centre and at full level on one side when panned hard.
fn pan_db(position: f32) -> f32 {
    let bend = 2.0 - 4.0 * 10_f32.powf(-0.3);
    let gain = (bend * position + 1.0 - bend) * position;
    if gain <= 0.0 {
        OFF_DB
    } else {
        20.0 * gain.log10()
    }
}

/// A stereo pair keeps each side on its own; the balance lowers the other one.
fn balance_db(position: f32) -> f32 {
    let gain = (2.0 * position).min(1.0);
    if gain <= 0.0 {
        OFF_DB
    } else {
        20.0 * gain.log10()
    }
}

type Values = BTreeMap<Key, Change>;

/// What is known about one plugged-in unit.
#[derive(Debug, Default)]
pub(crate) struct Desk {
    /// What the user set since the unit was plugged in.
    set: Values,
    /// What the unit said at the last read, and what was written to it since.
    read: Values,
}

impl Desk {
    fn value(&self, key: &Key) -> Option<&Change> {
        self.read.get(key).or_else(|| self.set.get(key))
    }

    fn level(&self, source: usize, mix: usize) -> Option<f32> {
        match self.set.get(&Key::Level(source, mix))? {
            Change::Level { db, .. } => Some(*db),
            _ => None,
        }
    }

    fn pan(&self, source: usize, mix: usize) -> f32 {
        match self.set.get(&Key::Pan(source, mix)) {
            Some(Change::Pan { pan, .. }) => *pan,
            _ => 0.5,
        }
    }

    fn muted(&self, source: usize, mix: usize) -> bool {
        matches!(
            self.set.get(&Key::Mute(source, mix)),
            Some(Change::Mute { on: true, .. })
        )
    }

    fn soloed(&self, source: usize, mix: usize) -> bool {
        matches!(
            self.set.get(&Key::Solo(source, mix)),
            Some(Change::Solo { on: true, .. })
        )
    }

    fn switch(&self, id: &str) -> Option<bool> {
        match self.value(&Key::Control(id.to_string()))? {
            Change::Switch { on, .. } => Some(*on),
            _ => None,
        }
    }

    fn control_db(&self, id: &str) -> Option<f32> {
        match self.value(&Key::Control(id.to_string()))? {
            Change::ControlLevel { db, .. } => Some(*db),
            _ => None,
        }
    }

    fn choice(&self, id: &str) -> Option<usize> {
        match self.value(&Key::Control(id.to_string()))? {
            Change::Choice { option, .. } => Some(*option),
            _ => None,
        }
    }

    fn heard(&mut self, change: Change) {
        self.read.insert(change.key(), change);
    }

    /// Asks for everything the unit reports. It stops at the first request that
    /// fails: a unit that does not answer is not asked again.
    pub(crate) fn read(
        &mut self,
        layout: Layout,
        transport: &mut dyn Transport,
    ) -> Result<(), DeviceError> {
        self.read.clear();
        if layout.monitor {
            for (id, _, selector, _) in SWITCHES {
                let [on] = get::<1>(transport, MONITOR, selector, 0)?;
                self.heard(Change::Switch {
                    control: id.to_string(),
                    on: on != 0,
                });
            }
            let db = get_db(transport, MONITOR, 0x06, 0)?;
            self.heard(Change::ControlLevel {
                control: DIM_LEVEL.to_string(),
                db,
            });
        }
        if layout.mix_levels {
            for (mix, channel) in MIX_LEVEL_CHANNELS {
                let db = get_db(transport, MIX_LEVELS, 0x02, channel)?;
                self.heard(Change::MixLevel { mix, db });
            }
        }
        if layout.router {
            let [left, right] = HEADPHONE_OUTPUTS;
            let [left] = get::<1>(transport, ROUTER, 0x06, left)?;
            let [right] = get::<1>(transport, ROUTER, 0x06, right)?;
            let known = HEADPHONE_SOURCES
                .iter()
                .position(|(_, sources)| *sources == [left, right]);
            if let Some(option) = known {
                self.heard(Change::Choice {
                    control: HEADPHONES_SOURCE.to_string(),
                    option,
                });
            }
        }
        if layout.headphones {
            let [on] = get::<1>(transport, HEADPHONES, 0x01, HEADPHONE_CHANNELS[0])?;
            self.heard(Change::Switch {
                control: HEADPHONES_MUTE.to_string(),
                on: on != 0,
            });
        }
        if layout.headphone_level {
            let [left, right] = HEADPHONE_CHANNELS;
            let left = get_db(transport, HEADPHONES, 0x02, left)?;
            let right = get_db(transport, HEADPHONES, 0x02, right)?;
            if left != 0.0 || right != 0.0 {
                self.heard(Change::ControlLevel {
                    control: HEADPHONES_LEVEL.to_string(),
                    db: left.max(right),
                });
            }
        }
        if layout.inputs {
            for (id, _, input, selector) in INPUT_SWITCHES {
                let channel = input as u8 + 1;
                let on = if selector == 0x0b {
                    get_db(transport, INPUTS, selector, channel)? > 0.0
                } else {
                    get::<1>(transport, INPUTS, selector, channel)? != [0]
                };
                self.heard(Change::Switch {
                    control: id.to_string(),
                    on,
                });
            }
        }
        Ok(())
    }

    fn cell(&self, source: usize, mix: usize) -> Cell {
        let level_db = self.level(source, mix);
        Cell {
            level_db,
            pan: level_db.map(|_| self.pan(source, mix)),
            muted: level_db.map(|_| self.muted(source, mix)),
            soloed: level_db.map(|_| self.soloed(source, mix)),
            absent: false,
        }
    }

    /// The mixer as it is known, without outputs and notice.
    pub(crate) fn state(&self, layout: Layout, system: &str) -> MixerState {
        let support = |function| support::of(ID.0, ID.1, system, function);
        let control = |id: &str, name: &str, source, kind, function| Control {
            id: id.to_string(),
            name: name.to_string(),
            source,
            kind,
            support: support(function),
            confirm: false,
            group: None,
        };
        let switch = |id: &str| ControlKind::Switch {
            on: self.switch(id),
        };
        let level = |id: &str, max| ControlKind::Level {
            db: self.control_db(id),
            min: OFF_DB,
            max,
        };
        let mut controls = Vec::new();
        if layout.monitor {
            for (id, name, _, function) in SWITCHES {
                controls.push(control(id, name, None, switch(id), function));
            }
            controls.push(control(
                DIM_LEVEL,
                "Dim level",
                None,
                level(DIM_LEVEL, 0.0),
                "Dim level",
            ));
        }
        if layout.headphone_level {
            controls.push(control(
                HEADPHONES_LEVEL,
                "Headphones",
                None,
                level(HEADPHONES_LEVEL, LOUDEST_HEADPHONES_DB),
                "Headphone level",
            ));
        }
        if layout.headphones {
            controls.push(control(
                HEADPHONES_MUTE,
                "Headphones mute",
                None,
                switch(HEADPHONES_MUTE),
                "Headphone mute",
            ));
        }
        if layout.router {
            let kind = ControlKind::Choice {
                option: self.choice(HEADPHONES_SOURCE),
                options: HEADPHONE_SOURCES
                    .iter()
                    .map(|(name, _)| name.to_string())
                    .collect(),
            };
            controls.push(control(
                HEADPHONES_SOURCE,
                "Headphones play",
                None,
                kind,
                "Headphones source",
            ));
        }
        if layout.inputs {
            for (id, name, input, _) in INPUT_SWITCHES {
                let function = "Input boost and phase";
                controls.push(control(id, name, Some(input), switch(id), function));
            }
        }
        let mixes = MIXES
            .iter()
            .enumerate()
            .map(|(mix, name)| MixBus {
                name: name.to_string(),
                level_db: match self.value(&Key::MixLevel(mix)) {
                    Some(Change::MixLevel { db, .. }) => Some(*db),
                    _ => None,
                },
                has_level: MIX_LEVEL_CHANNELS
                    .iter()
                    .any(|(leveled, _)| *leveled == mix),
            })
            .collect();
        MixerState {
            id: UNIT_ID.to_string(),
            name: NAME.to_string(),
            mixes,
            sources: SOURCES
                .iter()
                .enumerate()
                .map(|(source, (name, _, stereo))| MixSource {
                    name: name.to_string(),
                    stereo: *stereo,
                    pan: true,
                    mute: true,
                    solo: true,
                    cells: (0..MIXES.len()).map(|mix| self.cell(source, mix)).collect(),
                })
                .collect(),
            controls,
            outputs: Vec::new(),
            strip_support: support("Mix faders, pan, mute and solo"),
            mix_level_support: support("Mix level"),
            notice: None,
            source_max_db: LOUDEST_DB,
            mix_max_db: 0.0,
            keeps_mix: false,
            live: false,
        }
    }

    /// The crosspoints of one source in one mix, from its level, pan, mute and
    /// the solos of the mix.
    fn crosspoints(&self, source: usize, mix: usize, out: &mut Vec<Write>) {
        let Some(level) = self.level(source, mix) else {
            return;
        };
        let soloing = (0..SOURCES.len()).any(|other| self.soloed(other, mix));
        let silent =
            level <= OFF_DB || self.muted(source, mix) || (soloing && !self.soloed(source, mix));
        let pan = self.pan(source, mix);
        let (_, input, stereo) = SOURCES[source];
        let bus = mix as u8 * 2;
        let mut point = |input: u8, output: u8, shift: f32| {
            // A side that is panned away is off, whatever the fader says.
            let db = if silent || shift <= OFF_DB {
                OFF_DB
            } else {
                (level + shift).clamp(OFF_DB, LOUDEST_DB)
            };
            out.push(write(MIXER, 0x01, input * 6 + output, &raw(db)));
        };
        if stereo {
            point(input, bus, balance_db(1.0 - pan));
            point(input, bus + 1, OFF_DB);
            point(input + 1, bus, OFF_DB);
            point(input + 1, bus + 1, balance_db(pan));
        } else {
            point(input, bus, pan_db(1.0 - pan));
            point(input, bus + 1, pan_db(pan));
        }
    }

    /// Records `changes` and returns what to write for them. Nothing is
    /// recorded when one of them is not allowed.
    pub(crate) fn plan(
        &mut self,
        layout: Layout,
        changes: &[Change],
    ) -> Result<Vec<Write>, DeviceError> {
        let before = (self.set.clone(), self.read.clone());
        self.try_plan(layout, changes).inspect_err(|_| {
            (self.set, self.read) = before;
        })
    }

    fn try_plan(&mut self, layout: Layout, changes: &[Change]) -> Result<Vec<Write>, DeviceError> {
        let mut changes = changes.to_vec();
        changes.sort_by_key(Change::key);
        let mut cells = std::collections::BTreeSet::new();
        let mut writes = Vec::new();
        for change in &changes {
            let change = self.checked(layout, change)?;
            self.set.insert(change.key(), change.clone());
            match &change {
                Change::Level { source, mix, .. }
                | Change::Pan { source, mix, .. }
                | Change::Mute { source, mix, .. } => {
                    cells.insert((*source, *mix));
                }
                Change::Solo { mix, .. } => {
                    cells.extend((0..SOURCES.len()).map(|source| (source, *mix)));
                }
                Change::MixLevel { mix, db } => {
                    let first = *mix as u8 * 2 + 1;
                    for channel in [first, first + 1] {
                        writes.push(write(MIX_LEVELS, 0x02, channel, &raw(*db)));
                    }
                    self.heard(change);
                }
                Change::Switch { control, .. }
                | Change::ControlLevel { control, .. }
                | Change::Choice { control, .. } => {
                    control_writes(control, &change, &mut writes);
                    self.heard(change);
                }
            }
        }
        // Each cell once, after all changes: a mute that is restored with its
        // level must never be heard in between.
        for (source, mix) in cells {
            self.crosspoints(source, mix, &mut writes);
        }
        Ok(writes)
    }

    /// `change` with its values inside the maker's limits, or why not.
    fn checked(&self, layout: Layout, change: &Change) -> Result<Change, DeviceError> {
        let invalid = || DeviceError::Invalid("the interface has no such control".to_string());
        let db = |db: f32, max: f32| {
            db.is_finite()
                .then(|| db.clamp(OFF_DB, max))
                .ok_or_else(|| DeviceError::Invalid("a level must be a number".to_string()))
        };
        let cell = |source: usize, mix: usize| {
            (source < SOURCES.len() && mix < MIXES.len())
                .then_some(())
                .ok_or_else(invalid)
        };
        let known = |source, mix| {
            self.level(source, mix)
                .map(|_| ())
                .ok_or_else(|| DeviceError::Invalid("set the level of this source first".into()))
        };
        let mut change = change.clone();
        match &mut change {
            Change::Level {
                source,
                mix,
                db: value,
            } => {
                cell(*source, *mix)?;
                *value = db(*value, LOUDEST_DB)?;
            }
            Change::Pan { source, mix, pan } => {
                cell(*source, *mix)?;
                known(*source, *mix)?;
                if !pan.is_finite() {
                    return Err(invalid());
                }
                *pan = pan.clamp(0.0, 1.0);
            }
            Change::Mute { source, mix, .. } => {
                cell(*source, *mix)?;
                known(*source, *mix)?;
            }
            Change::Solo { source, mix, on } => {
                cell(*source, *mix)?;
                if *on && (0..SOURCES.len()).any(|other| self.level(other, *mix).is_none()) {
                    return Err(DeviceError::Invalid(
                        "solo needs the level of every source of the mix".to_string(),
                    ));
                }
                known(*source, *mix)?;
            }
            Change::MixLevel { mix, db: value } => {
                let leveled = MIX_LEVEL_CHANNELS.iter().any(|(leveled, _)| leveled == mix);
                if !leveled || !layout.mix_levels {
                    return Err(invalid());
                }
                *value = db(*value, 0.0)?;
            }
            Change::Switch { control, .. } => {
                let exists = (layout.monitor && SWITCHES.iter().any(|(id, ..)| id == control))
                    || (layout.headphones && control == HEADPHONES_MUTE)
                    || (layout.inputs && INPUT_SWITCHES.iter().any(|(id, ..)| id == control));
                exists.then_some(()).ok_or_else(invalid)?;
            }
            Change::ControlLevel { control, db: value } => {
                let max = match control.as_str() {
                    DIM_LEVEL if layout.monitor => 0.0,
                    HEADPHONES_LEVEL if layout.headphone_level => LOUDEST_HEADPHONES_DB,
                    _ => return Err(invalid()),
                };
                *value = db(*value, max)?;
            }
            Change::Choice { control, option } => {
                if control != HEADPHONES_SOURCE
                    || !layout.router
                    || *option >= HEADPHONE_SOURCES.len()
                {
                    return Err(invalid());
                }
            }
        }
        Ok(change)
    }

    /// The writes of `changes` failed, so what they set is not known.
    pub(crate) fn forget(&mut self, changes: &[Change]) {
        for change in changes {
            self.set.remove(&change.key());
            self.read.remove(&change.key());
        }
    }
}

/// The writes of one checked control change.
fn control_writes(control: &str, change: &Change, out: &mut Vec<Write>) {
    match change {
        Change::Switch { on, .. } => {
            let flag = [u8::from(*on)];
            if let Some((_, _, selector, _)) = SWITCHES.iter().find(|(id, ..)| *id == control) {
                out.push(write(MONITOR, *selector, 0, &flag));
            } else if control == HEADPHONES_MUTE {
                for channel in HEADPHONE_CHANNELS {
                    out.push(write(HEADPHONES, 0x01, channel, &flag));
                }
            } else if let Some((_, _, input, selector)) =
                INPUT_SWITCHES.iter().find(|(id, ..)| *id == control)
            {
                let channel = *input as u8 + 1;
                let boost = if *on { BOOST } else { 0 }.to_le_bytes();
                let data: &[u8] = if *selector == 0x0b { &boost } else { &flag };
                out.push(write(INPUTS, *selector, channel, data));
            }
        }
        Change::ControlLevel { db, .. } if control == DIM_LEVEL => {
            out.push(write(MONITOR, 0x06, 0, &raw(*db)));
        }
        Change::ControlLevel { db, .. } => {
            for channel in HEADPHONE_CHANNELS {
                out.push(write(HEADPHONES, 0x02, channel, &raw(*db)));
            }
        }
        Change::Choice { option, .. } => {
            let (_, sources) = HEADPHONE_SOURCES[*option];
            for (output, source) in HEADPHONE_OUTPUTS.into_iter().zip(sources) {
                out.push(write(ROUTER, 0x06, output, &[source]));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
