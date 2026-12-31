//! The mixer inside an audio interface, as plain data. A cell is one source in
//! one mix; everything else is a control with a kind and a place. A value that
//! is `None` is unknown: the device does not report it and nothing has set it.
//!
//! Mixer state belongs to the device. No Profile, EQ or output sound holds it.
//!
//! A system can drive several families at once. A unit's id starts with its
//! USB vendor and product, which says whose family it is.

use crate::types::DeviceError;
use serde::{Deserialize, Serialize};

// macOS and Linux drive it; elsewhere the logic is test-only.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) mod id14;
#[cfg_attr(windows, allow(dead_code))]
pub(crate) mod support;

pub use support::Support;

/// Levels at or below this are off.
pub const OFF_DB: f32 = -128.0;

/// Whether `id` is the iD14's. The others start with their own vendor and
/// product and say where the unit is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn is_id14(id: &str) -> bool {
    id == id14::UNIT_ID
}

/// An interface with a mixer that Neutrafi can drive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MixerUnit {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerState {
    pub id: String,
    pub name: String,
    pub mixes: Vec<MixBus>,
    pub sources: Vec<MixSource>,
    pub controls: Vec<Control>,
    /// The sound outputs of this unit. Their volume is the monitor level.
    pub outputs: Vec<MonitorOutput>,
    /// Whether faders, pan, mute and solo are verified on hardware.
    pub strip_support: Support,
    pub mix_level_support: Support,
    /// Why the unit cannot be reached now.
    pub notice: Option<String>,
    /// The loudest a source and a mix go.
    pub source_max_db: f32,
    pub mix_max_db: f32,
    /// The unit keeps its mix itself and reports it, so Neutrafi saves none.
    pub keeps_mix: bool,
    /// What is turned on the unit can show up: see [`InterfaceMixers::wait`].
    pub live: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixBus {
    pub name: String,
    pub level_db: Option<f32>,
    /// False for a mix that has no level of its own.
    pub has_level: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MixSource {
    pub name: String,
    /// A stereo pair: its pan is a balance.
    pub stereo: bool,
    /// Whether the unit has these for a source at all.
    pub pan: bool,
    pub mute: bool,
    pub solo: bool,
    /// One per mix.
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub level_db: Option<f32>,
    /// 0 is left, 1 is right.
    pub pan: Option<f32>,
    pub muted: Option<bool>,
    pub soloed: Option<bool>,
    /// The unit has no such crosspoint. It is not the same as unknown.
    pub absent: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Control {
    pub id: String,
    pub name: String,
    /// The source whose strip it sits on; `None` is the monitor section.
    pub source: Option<usize>,
    #[serde(flatten)]
    pub kind: ControlKind,
    pub support: Support,
    /// Turning it on can harm something, such as 48 V on a microphone: the
    /// user has to ask twice.
    pub confirm: bool,
    /// A set of controls that has a section of its own, outside the strips
    /// and the monitor.
    pub group: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ControlKind {
    Switch {
        on: Option<bool>,
    },
    Level {
        db: Option<f32>,
        min: f32,
        max: f32,
    },
    Choice {
        option: Option<usize>,
        options: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MonitorOutput {
    pub id: String,
    pub support: Support,
}

/// One thing the user set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Change {
    Level { source: usize, mix: usize, db: f32 },
    Pan { source: usize, mix: usize, pan: f32 },
    Mute { source: usize, mix: usize, on: bool },
    Solo { source: usize, mix: usize, on: bool },
    MixLevel { mix: usize, db: f32 },
    Switch { control: String, on: bool },
    ControlLevel { control: String, db: f32 },
    Choice { control: String, option: usize },
}

/// What a change sets. The order is the one a saved mix is replayed in: a pan
/// or a mute needs its level first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Level(usize, usize),
    Pan(usize, usize),
    Mute(usize, usize),
    Solo(usize, usize),
    MixLevel(usize),
    Control(String),
}

impl Change {
    pub(crate) fn key(&self) -> Key {
        match self {
            Self::Level { source, mix, .. } => Key::Level(*source, *mix),
            Self::Pan { source, mix, .. } => Key::Pan(*source, *mix),
            Self::Mute { source, mix, .. } => Key::Mute(*source, *mix),
            Self::Solo { source, mix, .. } => Key::Solo(*source, *mix),
            Self::MixLevel { mix, .. } => Key::MixLevel(*mix),
            Self::Switch { control, .. }
            | Self::ControlLevel { control, .. }
            | Self::Choice { control, .. } => Key::Control(control.clone()),
        }
    }
}

/// Adds `change` to the saved last mix, in place of an older value of the same
/// thing. Talkback and phantom power are not kept: a restore must never open a
/// microphone or put 48 V on one.
pub fn remember(saved: &mut Vec<Change>, change: &Change) {
    if let Key::Control(control) = change.key() {
        let control = control.to_ascii_lowercase();
        if control.contains("talkback") || control.contains("phantom") {
            return;
        }
    }
    saved.retain(|old| old.key() != change.key());
    saved.push(change.clone());
}

/// The mixers of the connected interfaces. Nothing is written except what
/// [`apply`](Self::apply) is given, which the user moved or asked to restore.
pub trait InterfaceMixers: Send + Sync {
    /// Sends nothing.
    fn list(&self) -> Result<Vec<MixerUnit>, DeviceError>;

    /// Reads what the unit reports. Blocking.
    fn state(&self, id: &str) -> Result<MixerState, DeviceError>;

    /// Writes `changes`. Blocking.
    fn apply(&self, id: &str, changes: &[Change]) -> Result<MixerState, DeviceError>;

    /// For a unit whose state is `live`: blocks until it may look different,
    /// at most a few seconds. True says to read it again.
    fn wait(&self, id: &str) -> Result<bool, DeviceError>;
}
