//! The output's own volume on Linux where the sound server drives none: an
//! ALSA mixer control, or MIDI (`midi.rs`). The sound server's volume stays as
//! it is. A device is only written where the control, its scale and the output
//! it belongs to are all clear; in doubt the system volume works, with a
//! reason.

use super::alsa_proc::{mixer_controls, playback_interfaces, ProcControl};
use super::alsa_scale::Scale;
use super::alsa_sys::{Card, ElemId, Sound, SystemSound};
use super::midi;
use super::model::Sink;
use super::pw_format::base_name;
use super::usb::device::{self, Blocked, Found};
use super::usb::{kernel_sets, Answer};
use super::LinuxBackend;
use crate::midi_volume::{self as mv, levels, MidiDevice};
use crate::types::{DeviceError, DeviceVolume, Transport};
use crate::usb_volume::{self as uv, Family, Topology};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The Scarlett Gen 2, Gen 3 and Clarett models whose line outputs have a
/// volume control in the kernel's `mixer_scarlett2.c`.
const FOCUSRITE: u16 = 0x1235;
pub(super) const SCARLETT_LINES: &[u16] = &[
    0x8203, 0x8204, 0x8201, 0x8212, 0x8213, 0x8214, 0x8215, 0x8206, 0x8207, 0x8208, 0x820a, 0x820b,
    0x820c,
];
/// RME Babyface Pro FS in class-compliant mode.
pub(super) const BABYFACE: (u16, u16) = (0x2a39, 0x3fb0);
/// 0 dB of its linear gain, which goes to +6 dB (`mixer_quirks.c`).
const BABYFACE_UNITY: i64 = 32768;
const BABYFACE_MAX: i64 = 65536;
/// Backbone One: its hardware volume has no audible effect (alsa-ucm-conf,
/// `USB-Audio/Backbone/One.conf`).
const NO_EFFECT: [(u16, u16); 2] = [(0x358a, 0x0303), (0x358a, 0x0304)];
/// `UAC_FU_VOLUME`.
const VOLUME: u8 = 2;

pub(super) const DEAD: &str =
    "This device's own volume does not change the sound, so the system volume works in its place.";
pub(super) const SHARED: &str = "Several outputs share this sound card device, so Neutrafi cannot tell which one its own volume belongs to. The system volume works in its place.";
pub(super) const HARDWARE_MODE: &str = "The front knob sets this output now, so the system volume works in Neutrafi. Set \"Line Out 01 Volume Control\" and \"Line Out 02 Volume Control\" to SW in a mixer such as alsamixer to let Neutrafi set it; the knob then stops working.";
pub(super) const NO_CONTROL: &str = "The sound driver offers no volume control for this device's main output, so the system volume works in its place.";
pub(super) const UNCLEAR: &str = "Neutrafi cannot read the scale of this output's own volume, so the system volume works in its place.";
pub(super) const READ_ONLY: &str = "Linux does not let Neutrafi change this output's own volume, so the system volume works in its place.";
pub(super) const IN_USE: &str = "Another program holds this device's mixer, so the system volume works in its place. Close that program and try again.";
const FAILED: &str =
    "This output's own volume does not answer, so the system volume works in its place.";

/// What the output's own control says, and what Details adds to it.
#[derive(Debug)]
pub(super) struct Own {
    pub(super) answer: Answer,
    pub(super) note: Option<String>,
}

impl From<Answer> for Own {
    fn from(answer: Answer) -> Self {
        Self { answer, note: None }
    }
}

#[derive(Debug, Default)]
struct Memory {
    identity: u64,
    written: bool,
    /// The level shown last is not one the device holds.
    unknown: bool,
    /// Per channel of the last write: the number sent and its distance below
    /// the loudest, so that a balance survives the bottom of the range.
    sent: Vec<i64>,
    offsets: Vec<f64>,
    /// Why the last write failed.
    problem: Option<&'static str>,
    /// Why a UR824 cannot be written, as its last answer said.
    held: Option<&'static str>,
}

struct Part {
    id: ElemId,
    count: usize,
    scale: Scale,
}

struct Chosen {
    card: Box<dyn Card>,
    parts: Vec<Part>,
    /// False where the driver only repeats what was written to it.
    readable: bool,
    note: Option<String>,
}

enum Target {
    Nothing,
    Blocked(&'static str),
    Controls(Chosen),
    Midi(u32, &'static MidiDevice),
}

#[derive(Debug)]
pub(super) struct AlsaVolumes {
    pub(super) sysfs_root: PathBuf,
    pub(super) proc_root: PathBuf,
    pub(super) sound: Box<dyn Sound>,
    /// Keyed by the sink's base name. The lock is held for a whole operation.
    memory: Mutex<BTreeMap<String, Memory>>,
}

/// Why a call to the card failed, in words.
fn words(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::PermissionDenied => READ_ONLY,
        io::ErrorKind::ResourceBusy => IN_USE,
        _ => FAILED,
    }
}

fn number(sink: &Sink, key: &str) -> Option<u32> {
    sink.properties.get(key)?.as_str()?.parse().ok()
}

/// The unit and everything that feeds it.
fn upstream(topology: &Topology, unit: u8) -> Vec<u8> {
    let mut seen = vec![unit];
    let mut at = 0;
    while let Some(&id) = seen.get(at) {
        for unit in topology.units.iter().filter(|unit| unit.id == id) {
            for source in &unit.sources {
                if !seen.contains(source) {
                    seen.push(*source);
                }
            }
        }
        at += 1;
    }
    seen
}

fn element<'a>(ids: &'a [ElemId], name: &str, index: u32) -> Option<&'a ElemId> {
    ids.iter().find(|id| id.name == name && id.index == index)
}

/// The control `id` as a volume, or why it cannot be written.
fn part(card: &mut dyn Card, id: &ElemId) -> Result<Part, &'static str> {
    let info = card.info(id).map_err(|error| words(&error))?;
    if !info.writable {
        return Err(READ_ONLY);
    }
    let tlv = card.tlv(id).map_err(|error| words(&error))?;
    let scale = Scale::from_tlv(info.min, info.max, tlv.as_deref()).ok_or(UNCLEAR)?;
    Ok(Part {
        id: id.clone(),
        count: info.count,
        scale,
    })
}

/// The fader of outputs 1 and 2 as `hid-topping` adds it. What the control
/// reads is what was last written to it: the device cannot be asked.
fn topping(card: &mut dyn Card) -> Result<Vec<Part>, &'static str> {
    let ids = card.controls().map_err(|error| words(&error))?;
    let id = element(&ids, "Master Playback Volume", 0).ok_or(NO_CONTROL)?;
    let part = part(card, id)?;
    if !matches!(part.scale, Scale::Decibel { .. }) {
        return Err(UNCLEAR);
    }
    Ok(vec![part])
}

/// Lines 1 and 2, only while software sets them.
fn scarlett(card: &mut dyn Card) -> Result<Vec<Part>, &'static str> {
    let ids = card.controls().map_err(|error| words(&error))?;
    let mut parts = Vec::new();
    for line in 1..=2 {
        let mode = format!("Line Out {line:02} Volume Control Playback Enum");
        if let Some(id) = element(&ids, &mode, 0) {
            // Item 0 is SW. The mode is never switched from here.
            if card.read_item(id).map_err(|error| words(&error))? != 0 {
                return Err(HARDWARE_MODE);
            }
        }
        let prefix = format!("Line {line:02} ");
        let id = ids
            .iter()
            .find(|id| id.name.starts_with(&prefix) && id.name.ends_with("Playback Volume"))
            .ok_or(NO_CONTROL)?;
        let part = part(card, id)?;
        if !matches!(part.scale, Scale::Decibel { .. }) {
            return Err(UNCLEAR);
        }
        parts.push(part);
    }
    Ok(parts)
}

/// The main outputs of the Babyface: linear gain, and no TLV to say so.
fn babyface(card: &mut dyn Card) -> Result<Vec<Part>, &'static str> {
    let ids = card.controls().map_err(|error| words(&error))?;
    ["Main-Out AN1", "Main-Out AN2"]
        .iter()
        .map(|name| {
            let id = element(&ids, name, 0).ok_or(NO_CONTROL)?;
            let info = card.info(id).map_err(|error| words(&error))?;
            if !info.writable {
                return Err(READ_ONLY);
            }
            if (info.min, info.max) != (0, BABYFACE_MAX) {
                return Err(UNCLEAR);
            }
            Ok(Part {
                id: id.clone(),
                count: info.count,
                scale: Scale::Amplitude {
                    unity: BABYFACE_UNITY,
                },
            })
        })
        .collect()
}

fn read_all(card: &mut dyn Card, parts: &[Part]) -> Result<Vec<(i64, Scale)>, &'static str> {
    let mut values = Vec::new();
    for part in parts {
        let read = card.read(&part.id, part.count);
        let read = read.map_err(|error| words(&error))?;
        values.extend(read.into_iter().map(|raw| (raw, part.scale)));
    }
    Ok(values)
}

fn loudest(values: &[(i64, Scale)]) -> f32 {
    values
        .iter()
        .map(|(raw, scale)| scale.level(*raw))
        .fold(0.0, f32::max)
}

/// What each channel gets for the slider `level`: the loudest one gets it, and
/// the others keep their distance below it.
fn balanced(values: &[(i64, Scale)], level: f32, readable: bool, memory: &mut Memory) -> Vec<i64> {
    let untouched = values.iter().map(|(raw, _)| raw).eq(memory.sent.iter());
    let offsets = if untouched {
        memory.offsets.clone()
    } else {
        let positions = values.iter().map(|(raw, scale)| scale.position(*raw));
        let top = positions.clone().fold(f64::NEG_INFINITY, f64::max);
        let silent = values.iter().all(|(raw, scale)| *raw <= scale.bottom());
        // What the driver only repeats says nothing before the first write.
        if silent || !(readable || memory.written) {
            vec![0.0; values.len()]
        } else {
            positions.map(|position| position - top).collect()
        }
    };
    let new: Vec<i64> = values
        .iter()
        .zip(&offsets)
        .map(|((_, scale), offset)| {
            let target = scale.raw(level);
            if level <= 0.0 || *offset == 0.0 {
                target
            } else {
                scale.at(scale.position(target) + offset)
            }
        })
        .collect();
    memory.sent = new.clone();
    memory.offsets = offsets;
    new
}

impl AlsaVolumes {
    pub(super) fn new(sysfs_root: PathBuf, proc_root: PathBuf, sound: Box<dyn Sound>) -> Self {
        Self {
            sysfs_root,
            proc_root,
            sound,
            memory: Mutex::default(),
        }
    }

    /// The one of this process: every backend shares what was written.
    pub(super) fn system() -> Arc<Self> {
        static SYSTEM: OnceLock<Arc<AlsaVolumes>> = OnceLock::new();
        Arc::clone(SYSTEM.get_or_init(|| {
            Arc::new(Self::new(
                PathBuf::from("/sys"),
                PathBuf::from("/proc/asound"),
                Box::new(SystemSound),
            ))
        }))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Memory>> {
        self.memory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn entry<'a>(
        memory: &'a mut BTreeMap<String, Memory>,
        sink: &Sink,
        identity: u64,
    ) -> &'a mut Memory {
        let entry = memory.entry(base_name(&sink.name).to_string()).or_default();
        if entry.identity != identity {
            *entry = Memory {
                identity,
                ..Memory::default()
            };
        }
        entry
    }

    /// What `sink` is set through, and which plug of the device that is.
    fn target(&self, sinks: &[Sink], sink: &Sink) -> (u64, Target) {
        let nothing = (0, Target::Nothing);
        // What the sound server drives in the device stays with it.
        let hardware = sink.flags.iter().any(|flag| flag == "HW_VOLUME_CTRL");
        if hardware || sink.transport() != Transport::Usb {
            return nothing;
        }
        let path = sink.properties.get("sysfs.path").and_then(|p| p.as_str());
        let Some(found) = path.and_then(|path| device::find(&self.sysfs_root, path)) else {
            return nothing;
        };
        let target = self.target_of(&found, sinks, sink);
        (found.identity(), target)
    }

    fn target_of(&self, found: &Found, sinks: &[Sink], sink: &Sink) -> Target {
        let id = (found.vendor_id, found.product_id);
        // Never open the card of an Audient iD: a wrong read hangs the unit.
        // `usb.rs` sets the ones it can.
        if uv::in_families(id.0, id.1, &[Family::AudientId { confirmed: true }]) {
            return Target::Nothing;
        }
        if NO_EFFECT.contains(&id) {
            return Target::Blocked(DEAD);
        }
        // Their controls are in no source that says what the numbers mean.
        if uv::in_families(id.0, id.1, &[Family::PreSonus, Family::Tascam]) {
            return Target::Blocked(Blocked::Model.reason());
        }
        let Some(card) = number(sink, "alsa.card") else {
            return Target::Nothing;
        };
        let pcm = number(sink, "alsa.device").unwrap_or(0);
        let shares = sinks.iter().any(|other| {
            other.name != sink.name
                && number(other, "alsa.card") == Some(card)
                && number(other, "alsa.device").unwrap_or(0) == pcm
        });
        let midi = mv::lookup(id.0, id.1);
        // Without its driver `usb.rs` sets the E2x2 over HID.
        let e2x2 = kernel_sets(found);
        let named = id.0 == FOCUSRITE && SCARLETT_LINES.contains(&id.1) || id == BABYFACE || e2x2;
        if shares && (midi.is_some() || named) {
            return Target::Blocked(SHARED);
        }
        if let Some(model) = midi {
            return Target::Midi(card, model);
        }
        if named {
            let readable = id != BABYFACE && !e2x2;
            let chosen = self.sound.card(card).map_err(|error| words(&error));
            let chosen = chosen.and_then(|mut card| {
                let parts = if e2x2 {
                    topping(&mut *card)?
                } else if readable {
                    scarlett(&mut *card)?
                } else {
                    babyface(&mut *card)?
                };
                Ok(Chosen {
                    card,
                    parts,
                    readable,
                    note: None,
                })
            });
            return chosen.map_or_else(Target::Blocked, Target::Controls);
        }
        self.feature_unit(found, card, pcm, shares)
    }

    /// The control of the standard Feature Unit on the path of this output.
    fn feature_unit(&self, found: &Found, card: u32, pcm: u32, shares: bool) -> Target {
        let folder = self.proc_root.join(format!("card{card}"));
        let text = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        let Ok(descriptor) = found.configuration() else {
            return Target::Nothing;
        };
        // shortcut: only the first audio function, which holds the playback of
        // every device seen; search the others when one has it elsewhere.
        let topology = uv::parse_topology(&descriptor);
        let streams = playback_interfaces(&text(&format!("stream{pcm}")));
        let units = topology.volume_units(&streams);
        let listed = mixer_controls(&text("usbmixer"));
        let find = |unit: u8, channels: &[u8]| -> Option<&ProcControl> {
            let mask = channels
                .iter()
                .filter(|channel| **channel > 0)
                .fold(0_u64, |mask, channel| mask | 1 << (channel - 1).min(63));
            listed.iter().find(|control| {
                control.interface == topology.audio_control_interface
                    && control.unit == unit
                    && control.selector == VOLUME
                    && control.channels == mask
            })
        };
        let Some((unit, control)) = units
            .iter()
            .find_map(|(unit, channels)| Some((*unit, find(*unit, channels)?)))
        else {
            return Target::Nothing;
        };
        if shares {
            return Target::Blocked(SHARED);
        }
        let mut card = match self.sound.card(card) {
            Ok(card) => card,
            Err(error) => return Target::Blocked(words(&error)),
        };
        let ids = match card.controls() {
            Ok(ids) => ids,
            Err(error) => return Target::Blocked(words(&error)),
        };
        let Some(id) = element(&ids, &control.name, control.index) else {
            return Target::Nothing;
        };
        let chosen = match part(&mut *card, id) {
            Ok(chosen) => chosen,
            Err(reason) => return Target::Blocked(reason),
        };
        // Other volumes in series with this one that are turned down.
        let low: Vec<String> = units
            .iter()
            .filter(|(other, _)| *other != unit)
            .filter(|(other, _)| {
                upstream(&topology, unit).contains(other)
                    || upstream(&topology, *other).contains(&unit)
            })
            .filter_map(|(other, channels)| {
                let control = find(*other, channels)?;
                let id = element(&ids, &control.name, control.index)?;
                let part = part(&mut *card, id).ok()?;
                let values = read_all(&mut *card, std::slice::from_ref(&part)).ok()?;
                let below = values.iter().all(|(raw, scale)| *raw < scale.cap());
                let name = control.name.trim_end_matches(" Playback Volume");
                below.then(|| format!("\"{name}\""))
            })
            .collect();
        let note = (!low.is_empty()).then(|| {
            format!(
                "The control {} also turns this output down. Raise it in the system's sound \
                 mixer for the full range.",
                low.join(" and ")
            )
        });
        Target::Controls(Chosen {
            card,
            parts: vec![chosen],
            readable: true,
            note,
        })
    }

    /// The level of the output's own control.
    pub(super) fn read(&self, sinks: &[Sink], sink: &Sink) -> Own {
        let mut memory = self.lock();
        let (identity, target) = self.target(sinks, sink);
        let midi = match &target {
            Target::Midi(card, model) => Some((*card, *model)),
            _ => None,
        };
        let mut chosen = match target {
            Target::Nothing => return Answer::None.into(),
            Target::Blocked(reason) => return Answer::Blocked(reason).into(),
            Target::Controls(chosen) => Some(chosen),
            Target::Midi(..) => None,
        };
        let memory = Self::entry(&mut memory, sink, identity);
        if let Some(problem) = memory.problem {
            return Answer::Blocked(problem).into();
        }
        let Some(chosen) = chosen.as_mut() else {
            let key = midi_key(sink, identity);
            if let Some((card, model)) = midi {
                if let Some(answer) = midi::ask(&*self.sound, card, model, &key, true) {
                    memory.held = answer.err();
                }
                if let Some(reason) = memory.held {
                    return Answer::Blocked(reason).into();
                }
            }
            memory.unknown = !levels::knows_level(&key);
            return Answer::Level(levels::reported(&key)).into();
        };
        let values = match read_all(&mut *chosen.card, &chosen.parts) {
            Ok(values) => values,
            Err(reason) => return Answer::Blocked(reason).into(),
        };
        memory.unknown = !(chosen.readable || memory.written);
        let level = if memory.unknown {
            0.0
        } else {
            loudest(&values)
        };
        Own {
            answer: Answer::Level(own_volume(level)),
            note: chosen.note.take(),
        }
    }

    /// Writes a level.
    pub(super) fn write(&self, sinks: &[Sink], sink: &Sink, level: f32) -> Answer {
        let mut memory = self.lock();
        let (identity, target) = self.target(sinks, sink);
        let result = match target {
            Target::Nothing => return Answer::None,
            Target::Blocked(reason) => return Answer::Blocked(reason),
            Target::Midi(card, model) => {
                let key = midi_key(sink, identity);
                // Read before the first write.
                let answer = midi::ask(&*self.sound, card, model, &key, false);
                let entry = Self::entry(&mut memory, sink, identity);
                if let Some(answer) = answer {
                    entry.held = answer.err();
                }
                if let Some(reason) = entry.held {
                    return Answer::Blocked(reason);
                }
                midi::write(&*self.sound, card, model, level).map(|()| {
                    levels::store(&key, level.clamp(0.0, 1.0));
                    levels::reported(&key)
                })
            }
            Target::Controls(mut chosen) => {
                let memory = Self::entry(&mut memory, sink, identity);
                write_controls(&mut chosen, level, memory)
            }
        };
        let memory = Self::entry(&mut memory, sink, identity);
        match result {
            Ok(volume) => {
                memory.written = true;
                memory.unknown = false;
                memory.problem = None;
                Answer::Level(volume)
            }
            Err(reason) => {
                memory.problem = Some(reason);
                tracing::warn!("Cannot use the own volume of an output: {reason}");
                Answer::Blocked(reason)
            }
        }
    }

    /// Whether the level of the output `uid` is one the device holds.
    pub(super) fn knows_level(&self, uid: &str) -> bool {
        self.lock().get(uid).is_none_or(|memory| !memory.unknown)
    }
}

/// A replugged device holds another level, so it gets another key.
fn midi_key(sink: &Sink, identity: u64) -> String {
    format!("{}#{identity}", base_name(&sink.name))
}

fn own_volume(level: f32) -> DeviceVolume {
    DeviceVolume {
        level,
        writable: true,
        path: "usb".to_string(),
    }
}

fn write_controls(
    chosen: &mut Chosen,
    level: f32,
    memory: &mut Memory,
) -> Result<DeviceVolume, &'static str> {
    let level = level.clamp(0.0, 1.0);
    let values = read_all(&mut *chosen.card, &chosen.parts)?;
    let new = balanced(&values, level, chosen.readable, memory);
    let mut rest = new.as_slice();
    for part in &chosen.parts {
        let (own, after) = rest.split_at(part.count.min(rest.len()));
        rest = after;
        let written = chosen.card.write(&part.id, own);
        written.map_err(|error| words(&error))?;
    }
    let held = chosen.parts.first().map(|part| part.scale);
    Ok(own_volume(
        held.map_or(level, |scale| scale.level(scale.raw(level))),
    ))
}

impl LinuxBackend {
    /// The level of the output's own control, over usbfs, ALSA or MIDI, and
    /// what Details adds to it.
    pub(super) fn own_level(
        &self,
        sinks: &[Sink],
        sink: &Sink,
    ) -> (Result<Answer, DeviceError>, Option<String>) {
        match self.usb.read(sink) {
            Ok(Answer::None) => {
                let own = self.alsa.read(sinks, sink);
                (Ok(own.answer), own.note)
            }
            other => (other, None),
        }
    }

    pub(super) fn set_own_level(
        &self,
        sinks: &[Sink],
        sink: &Sink,
        level: f32,
    ) -> Result<Answer, DeviceError> {
        Ok(match self.usb.write(sink, level)? {
            Answer::None => self.alsa.write(sinks, sink, level),
            other => other,
        })
    }
}
