//! The mixer of Focusrite interfaces, through the ALSA controls that the
//! kernel's `mixer_scarlett2.c` and Focusrite's control server make. Controls
//! are found by their names and by what the kernel says of them, so a control
//! that a model or a kernel does not have is simply not there. Every change
//! writes one control. The unit keeps its mix itself.
//!
//! The mixes are mono buses: a mixer input has a gain into each, and no pan,
//! mute or solo. The levels of line outputs 1 and 2 stay with `alsa.rs`.
//!
//! The first generation is not here: the unit cannot be asked what it holds.

use super::alsa_sys::{Card, ElemId, Sound};
use crate::mixer::{
    support, Cell, Change, Control, ControlKind, MixBus, MixSource, MixerState, Support, OFF_DB,
};
use crate::types::DeviceError;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

pub(super) const VENDOR: u16 = 0x1235;
/// Scarlett 2nd and 3rd generation with a mixer, Clarett, Vocaster and the
/// 4th generation.
pub(super) const MODELS: &[u16] = &[
    0x8203, 0x8204, 0x8201, 0x8212, 0x8213, 0x8214, 0x8215, 0x8206, 0x8207, 0x8208, 0x820a, 0x820b,
    0x820c, 0x8216, 0x8217, 0x8218, 0x8219, 0x821a, 0x821b, 0x821c, 0x821d,
];
/// These have their mixer in `fcp-server`, not in the kernel.
const FCP: &[u16] = &[0x821b, 0x821c, 0x821d];
/// How long one wait for an event lasts.
const EVENT_WAIT: Duration = Duration::from_secs(5);

const FCP_NEEDED: &str = "Linux shows no mixer controls for this model by itself. Focusrite's control server, fcp-server, adds them.";
const NO_MIXER: &str = "Linux shows no mixer controls for this interface.";
const GONE: &str = "The interface does not answer. Plug it in again.";
const REFUSED: &str = "Linux does not let Neutrafi use this interface's mixer.";
const BUSY: &str =
    "Another program holds this interface's mixer. Close that program and try again.";

/// The mix function names of `supported-interfaces.json`.
const STRIPS: &str = "Mix faders, pan, mute and solo";
const ROUTING: &str = "Mixer routing";
const INPUTS: &str = "Input settings";
const PHANTOM: &str = "Phantom power";
const MONITOR: &str = "Monitor section";
const OUTPUTS: &str = "Output levels";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Switch,
    Choice,
    Level,
}

#[derive(Debug, PartialEq, Eq)]
enum What {
    /// The gain of mixer input `input` (from 0) into `mix`.
    Gain { mix: String, input: usize },
    /// What feeds mixer input `input`.
    Feed(usize),
    Control {
        name: String,
        group: Option<&'static str>,
        kind: Kind,
        function: &'static str,
    },
}

fn number(text: &str) -> Option<usize> {
    text.parse::<usize>()
        .ok()
        .filter(|number| (1..=128).contains(number))
}

/// The name and the group of a setting of a physical input, from the part of
/// the element's name after `Line In `, such as `1 Pad` or
/// `1-2 Phantom Power`.
fn input_setting(rest: &str, kind: &str) -> Option<What> {
    let (inputs, setting) = rest.split_once(' ')?;
    inputs.split('-').try_for_each(|n| number(n).map(drop))?;
    let (word, function, kind) = match (setting, kind) {
        ("Level", "Enum") => ("level", INPUTS, Kind::Choice),
        ("Pad", "Switch") => ("Pad", INPUTS, Kind::Switch),
        ("Air", "Switch") => ("Air", INPUTS, Kind::Switch),
        ("Air", "Enum") => ("Air", INPUTS, Kind::Choice),
        ("Mute", "Switch") => ("Mute", INPUTS, Kind::Switch),
        ("Safe", "Switch") => ("Safe", INPUTS, Kind::Switch),
        ("Link", "Switch") => ("link", INPUTS, Kind::Switch),
        ("Autogain", "Switch") => ("auto gain", INPUTS, Kind::Switch),
        ("Gain", "Volume") => ("gain", INPUTS, Kind::Level),
        ("Phantom Power", "Switch") => ("48V", PHANTOM, Kind::Switch),
        _ => return None,
    };
    Some(What::Control {
        name: format!("Input {inputs} {word}"),
        group: Some("Inputs"),
        kind,
        function,
    })
}

/// What the element called `name` is, when it is one that the mixer shows.
fn what(name: &str) -> Option<What> {
    let control = |name: &str, group, kind, function| {
        Some(What::Control {
            name: name.to_string(),
            group,
            kind,
            function,
        })
    };
    let (rest, kind) = name.rsplit_once(' ')?;
    let (rest, direction) = rest.rsplit_once(' ')?;
    if !matches!(direction, "Capture" | "Playback") {
        return None;
    }
    if let Some(input) = rest.strip_prefix("Mixer Input ") {
        let input = number(input)?.checked_sub(1)?;
        return (kind == "Enum").then_some(What::Feed(input));
    }
    if kind == "Volume" && (rest.starts_with("Mix ") || rest.starts_with("Monitor ")) {
        let (mix, input) = rest.split_once(" Input ")?;
        return Some(What::Gain {
            mix: mix.to_string(),
            input: number(input)?.checked_sub(1)?,
        });
    }
    if let Some(rest) = rest.strip_prefix("Line In ") {
        return input_setting(rest, kind);
    }
    let kind = match kind {
        "Switch" => Kind::Switch,
        "Enum" => Kind::Choice,
        "Volume" => Kind::Level,
        _ => return None,
    };
    let inputs = Some("Inputs");
    let routing = Some("Routing");
    match (rest, kind) {
        ("Phantom Power Persistence", Kind::Switch) => {
            control("Keep 48V after power off", inputs, kind, PHANTOM)
        }
        ("Input Select", Kind::Choice) => control("Input select", inputs, kind, INPUTS),
        ("Mute" | "Dim" | "Speaker Mute", Kind::Switch)
        | ("Headphones Mute" | "Headphones 1 Mute" | "Headphones 2 Mute", Kind::Switch) => {
            control(rest, None, kind, MONITOR)
        }
        ("Direct Monitor", Kind::Switch | Kind::Choice) => control(rest, None, kind, MONITOR),
        ("Speaker Switching" | "Talkback", Kind::Choice) => control(rest, None, kind, MONITOR),
        _ if rest.starts_with("Talkback Mix ") && kind == Kind::Switch => {
            control(rest, Some("Talkback"), kind, MONITOR)
        }
        _ if kind == Kind::Choice
            && (rest.starts_with("PCM ")
                || rest.starts_with("Analogue Output ")
                || rest.starts_with("S/PDIF Output ")
                || rest.starts_with("ADAT Output ")) =>
        {
            control(rest, routing, kind, ROUTING)
        }
        // `Line 03 (Headphones 1 L)`, or `Line 03 Mute`.
        _ => {
            let line = rest.strip_prefix("Line ")?;
            let at = number(line.split(' ').next()?)?;
            let outputs = Some("Outputs");
            match kind {
                Kind::Switch if line.ends_with(" Mute") => control(rest, outputs, kind, OUTPUTS),
                // Outputs 1 and 2 are the output's own volume.
                Kind::Level if at > 2 => control(rest, outputs, kind, OUTPUTS),
                _ => None,
            }
        }
    }
}

/// The dB of the lowest and the highest number of a level.
fn db_range(card: &mut dyn Card, id: &ElemId, min: i64, max: i64) -> Option<(f32, f32)> {
    let tlv = card.tlv(id).ok()??;
    let &[kind, _, first, second] = tlv.as_slice() else {
        return None;
    };
    let bottom = first as i32 as f32 / 100.0;
    let top = match kind {
        // A step for each number.
        1 => bottom + (second & 0xffff) as f32 / 100.0 * (max - min) as f32,
        // The lowest and the highest.
        4 | 5 => second as i32 as f32 / 100.0,
        _ => return None,
    };
    (max > min && top > bottom).then_some((bottom, top))
}

struct Level {
    min: i64,
    max: i64,
    bottom: f32,
    top: f32,
    writable: bool,
}

impl Level {
    fn of(card: &mut dyn Card, id: &ElemId) -> Option<Self> {
        let info = card.info(id).ok()?;
        let (bottom, top) = db_range(card, id, info.min, info.max)?;
        Some(Self {
            min: info.min,
            max: info.max,
            bottom,
            top,
            writable: info.writable,
        })
    }

    fn db(&self, raw: i64) -> f32 {
        self.bottom
            + (raw - self.min) as f32 / (self.max - self.min) as f32 * (self.top - self.bottom)
    }

    fn raw(&self, db: f32) -> i64 {
        let share = (db - self.bottom) / (self.top - self.bottom);
        let raw = self.min + (share * (self.max - self.min) as f32).round() as i64;
        raw.clamp(self.min, self.max)
    }
}

/// The controls of a card, by what they are.
struct Found {
    elements: Vec<(What, ElemId)>,
}

impl Found {
    fn scan(card: &mut dyn Card) -> io::Result<Self> {
        let elements = card
            .controls()?
            .into_iter()
            // One element for each name; a second index would be another part.
            .filter(|id| id.index == 0)
            .filter_map(|id| Some((what(&id.name)?, id)))
            .collect();
        Ok(Self { elements })
    }

    /// The mixes, in the order the kernel made them.
    fn mixes(&self) -> Vec<&str> {
        let mut mixes: Vec<&str> = Vec::new();
        for (what, _) in &self.elements {
            if let What::Gain { mix, .. } = what {
                if !mixes.contains(&mix.as_str()) {
                    mixes.push(mix);
                }
            }
        }
        mixes
    }

    fn sources(&self) -> usize {
        self.elements
            .iter()
            .filter_map(|(what, _)| match what {
                What::Gain { input, .. } | What::Feed(input) => Some(input + 1),
                What::Control { .. } => None,
            })
            .max()
            .unwrap_or(0)
    }

    fn gain(&self, source: usize, mix: &str) -> Option<&ElemId> {
        let wanted = What::Gain {
            mix: mix.to_string(),
            input: source,
        };
        self.elements
            .iter()
            .find(|(what, _)| *what == wanted)
            .map(|(_, id)| id)
    }

    /// The element a control of the view stands for, which is one of these.
    fn named(&self, name: &str) -> Option<(&What, &ElemId)> {
        self.elements
            .iter()
            .find(|(what, id)| id.name == name && !matches!(what, What::Gain { .. }))
            .map(|pair| (&pair.0, &pair.1))
    }
}

/// A gain of the mixer. Its lowest number is silence.
fn gain_db(card: &mut dyn Card, id: &ElemId, level: &Level) -> Option<f32> {
    let raw = *card.read(id, 1).ok()?.first()?;
    Some(if raw <= level.min {
        OFF_DB
    } else {
        level.db(raw)
    })
}

fn choice(card: &mut dyn Card, id: &ElemId) -> Option<ControlKind> {
    let options = card.items(id).ok()?;
    let option = card.read_item(id).ok().map(|item| item as usize);
    Some(ControlKind::Choice {
        option: option.filter(|item| *item < options.len()),
        options,
    })
}

fn kind_of(card: &mut dyn Card, id: &ElemId, kind: Kind) -> Option<ControlKind> {
    match kind {
        Kind::Switch => Some(ControlKind::Switch {
            on: card
                .read(id, 1)
                .ok()
                .and_then(|values| values.first().map(|value| *value != 0)),
        }),
        Kind::Choice => choice(card, id),
        Kind::Level => {
            let level = Level::of(card, id)?;
            // A level that a knob holds cannot be set.
            level.writable.then_some(ControlKind::Level {
                db: card
                    .read(id, 1)
                    .ok()
                    .and_then(|values| values.first().map(|raw| level.db(*raw))),
                min: level.bottom,
                max: level.top,
            })
        }
    }
}

/// One Focusrite unit that is plugged in.
pub(super) struct Unit {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) product_id: u16,
    pub(super) card: u32,
}

/// The mixer as the unit reports it, without outputs.
fn read(unit: &Unit, card: &mut dyn Card) -> io::Result<MixerState> {
    let found = Found::scan(card)?;
    let support = |function| support::of(VENDOR, unit.product_id, "linux", function);
    let mixes = found.mixes();
    let mut top = 0.0_f32;
    let sources = (0..found.sources())
        .map(|source| MixSource {
            name: format!("Mixer {}", source + 1),
            stereo: false,
            pan: false,
            mute: false,
            solo: false,
            cells: mixes
                .iter()
                .map(|mix| match found.gain(source, mix) {
                    Some(id) => {
                        let level = Level::of(card, id);
                        if let Some(level) = &level {
                            top = top.max(level.top);
                        }
                        Cell {
                            level_db: level.and_then(|level| gain_db(card, id, &level)),
                            ..Cell::default()
                        }
                    }
                    None => Cell {
                        absent: true,
                        ..Cell::default()
                    },
                })
                .collect(),
        })
        .collect();
    let mut controls = Vec::new();
    for (what, id) in &found.elements {
        let (name, group, source, kind, function) = match what {
            What::Gain { .. } => continue,
            What::Feed(input) => (
                format!("Mixer {} source", input + 1),
                None,
                Some(*input),
                Kind::Choice,
                ROUTING,
            ),
            What::Control {
                name,
                group,
                kind,
                function,
            } => (name.clone(), *group, None, *kind, *function),
        };
        let Some(kind) = kind_of(card, id, kind) else {
            continue;
        };
        controls.push(Control {
            id: id.name.clone(),
            name,
            source,
            kind,
            support: support(function),
            confirm: function == PHANTOM,
            group: group.map(str::to_string),
        });
    }
    let notice = (mixes.is_empty() && controls.is_empty()).then(|| {
        if FCP.contains(&unit.product_id) {
            FCP_NEEDED
        } else {
            NO_MIXER
        }
        .to_string()
    });
    Ok(MixerState {
        id: unit.id.clone(),
        name: unit.name.clone(),
        mixes: mixes
            .iter()
            .map(|name| MixBus {
                name: (*name).to_string(),
                level_db: None,
                has_level: false,
            })
            .collect(),
        sources,
        controls,
        outputs: Vec::new(),
        strip_support: support(STRIPS),
        mix_level_support: Support::NotTested,
        notice,
        source_max_db: top,
        mix_max_db: 0.0,
        keeps_mix: true,
        live: true,
    })
}

/// The one element and number that `change` stands for.
fn write_of(card: &mut dyn Card, change: &Change) -> Result<(ElemId, i64), DeviceError> {
    let found = Found::scan(card).map_err(gone)?;
    let none = || DeviceError::Invalid("the interface has no such control".to_string());
    let finite = |db: f32| {
        db.is_finite()
            .then_some(db)
            .ok_or_else(|| DeviceError::Invalid("a level must be a number".to_string()))
    };
    let level = |card: &mut dyn Card, id: &ElemId| {
        let level = Level::of(card, id).ok_or_else(none)?;
        if !level.writable {
            return Err(DeviceError::Invalid(
                "a knob on the interface holds this level".to_string(),
            ));
        }
        Ok(level)
    };
    let control = |name: &str, wanted: Kind| match found.named(name) {
        Some((What::Control { kind, .. }, id)) if *kind == wanted => Ok(id.clone()),
        Some((What::Feed(_), id)) if wanted == Kind::Choice => Ok(id.clone()),
        _ => Err(none()),
    };
    match change {
        Change::Level { source, mix, db } => {
            let mix = *found.mixes().get(*mix).ok_or_else(none)?;
            let id = found.gain(*source, mix).ok_or_else(none)?.clone();
            let db = finite(*db)?;
            let level = level(card, &id)?;
            Ok((id, level.raw(db)))
        }
        Change::Switch { control: name, on } => Ok((control(name, Kind::Switch)?, i64::from(*on))),
        Change::Choice {
            control: name,
            option,
        } => {
            let id = control(name, Kind::Choice)?;
            let items = card.items(&id).map_err(gone)?.len();
            if *option >= items {
                return Err(none());
            }
            Ok((id, *option as i64))
        }
        Change::ControlLevel { control: name, db } => {
            let id = control(name, Kind::Level)?;
            let db = finite(*db)?;
            let level = level(card, &id)?;
            Ok((id, level.raw(db)))
        }
        _ => Err(none()),
    }
}

fn gone(error: io::Error) -> DeviceError {
    tracing::warn!("the interface mixer: {error}");
    // As `alsa.rs` tells them apart, in the mixer's own words.
    let why = match error.kind() {
        io::ErrorKind::PermissionDenied => REFUSED,
        io::ErrorKind::ResourceBusy => BUSY,
        _ => GONE,
    };
    DeviceError::Io(why.to_string())
}

/// The cards that are listened to, by unit id.
#[derive(Default)]
pub(super) struct Watchers(Mutex<BTreeMap<String, Box<dyn Card>>>);

impl std::fmt::Debug for Watchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watchers")
    }
}

impl Watchers {
    fn take(&self, id: &str) -> Option<Box<dyn Card>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id)
    }

    fn keep(&self, id: &str, card: Box<dyn Card>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_string(), card);
    }

    fn open(&self, sound: &dyn Sound, unit: &Unit) -> io::Result<Box<dyn Card>> {
        let mut card = sound.card(unit.card)?;
        // Listening starts before the unit is read, so no change falls between.
        card.changed(Duration::ZERO)?;
        Ok(card)
    }

    /// Writes nothing. A kept card can be that of a unit that was unplugged
    /// since, so only the failure of a fresh one counts.
    pub(super) fn state(&self, sound: &dyn Sound, unit: &Unit) -> Result<MixerState, DeviceError> {
        if let Some(mut card) = self.take(&unit.id) {
            if let Ok(state) = read(unit, &mut *card) {
                self.keep(&unit.id, card);
                return Ok(state);
            }
        }
        let mut card = self.open(sound, unit).map_err(gone)?;
        let state = read(unit, &mut *card).map_err(gone)?;
        self.keep(&unit.id, card);
        Ok(state)
    }

    pub(super) fn apply(
        &self,
        sound: &dyn Sound,
        unit: &Unit,
        changes: &[Change],
    ) -> Result<MixerState, DeviceError> {
        // Not the listening card: that one may be waiting.
        let mut card = sound.card(unit.card).map_err(gone)?;
        for change in changes {
            let (id, value) = write_of(&mut *card, change)?;
            card.write(&id, &[value]).map_err(gone)?;
        }
        read(unit, &mut *card).map_err(gone)
    }

    /// Whether a control of the unit changed within a few seconds.
    pub(super) fn wait(&self, sound: &dyn Sound, unit: &Unit) -> Result<bool, DeviceError> {
        let kept = self.take(&unit.id);
        let was_kept = kept.is_some();
        if let Some(mut card) = kept {
            if let Ok(changed) = card.changed(EVENT_WAIT) {
                self.keep(&unit.id, card);
                return Ok(changed);
            }
        }
        let mut card = self.open(sound, unit).map_err(gone)?;
        // A card that had to be opened anew is read again at once.
        let changed = was_kept || card.changed(EVENT_WAIT).map_err(gone)?;
        self.keep(&unit.id, card);
        Ok(changed)
    }
}
