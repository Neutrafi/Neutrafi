//! A second volume in series inside a USB device, which the volume in charge
//! does not move. `alsactl restore` sets every volume of a card with no saved
//! state to -20 dB, and the sound server raises only one of them again.
//!
//! The button that undoes this never makes the sound louder, not even for a
//! moment: the volume in charge goes down first, then the others go up by no
//! more than that.

use super::{
    control_of, element, named, number, own_volume, part, shares, AlsaVolumes, Card, Part,
    NO_EFFECT, VOLUME,
};
use crate::linux::alsa_proc::{mixer_controls, playback_interfaces, ProcControl};
use crate::linux::alsa_scale::{bottom_mutes, Scale};
use crate::linux::model::Sink;
use crate::linux::usb::{device, Answer};
use crate::linux::{position, LinuxBackend};
use crate::midi_volume as mv;
use crate::types::{DeviceError, DeviceVolume, FullRange, Transport};
use crate::usb_volume::{self as uv, Family, Topology, UnitKind};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// A smaller shortfall is a rounded step, not a second volume.
const HELD_FROM_DB: f64 = 1.0;
/// How long the volume in charge has to show that it moved.
const MOVE_LIMIT: Duration = Duration::from_secs(1);
const MOVE_WAIT: Duration = Duration::from_millis(20);

const NOTHING: &str = "No second volume holds this output down now.";
const NOT_MOVED: &str = "No volume inside this device followed the change, so Neutrafi put the volume back and changed nothing else.";
const AT_BOTTOM: &str = "Turn the volume up a little, then press the button again. At 0 this device is not silent, so the button would make it louder.";
const PUT_BACK: &str = "This device refused a change, so everything is as it was before.";
const LEFT_LOW: &str = "This device refused a change. Nothing is louder than before, but the output can now play lower: unplug the device, plug it in again and check the volume.";

/// One of the volumes in series, as it was read.
struct Stage {
    part: Part,
    /// Its lowest step is silence, not a level.
    mutes: bool,
    raw: Vec<i64>,
}

impl Stage {
    /// The dB of its loudest channel at `raw`.
    fn level(&self, raw: &[i64]) -> f64 {
        let channels = raw.iter().map(|raw| self.part.scale.position(*raw));
        channels.fold(f64::NEG_INFINITY, f64::max)
    }

    /// How far it is under the highest step that may be written.
    fn room(&self) -> f64 {
        let cap = self.part.scale.position(self.part.scale.cap());
        (cap - self.level(&self.raw)).max(0.0)
    }

    fn at_bottom(&self) -> bool {
        let bottom = self.part.scale.bottom();
        self.raw.iter().all(|raw| *raw <= bottom)
    }

    fn silent(&self) -> bool {
        self.mutes && self.at_bottom()
    }

    /// The numbers `by` dB from those read, rounded down: never louder than
    /// asked, and every channel by the same amount.
    fn moved(&self, by: f64) -> Vec<i64> {
        let scale = self.part.scale;
        let each = self.raw.iter().map(|raw| {
            let to = scale.position(*raw) + by;
            let near = scale.at(to);
            let over = scale.position(near) > to + 1e-6 && near > scale.bottom();
            near - i64::from(over)
        });
        each.collect()
    }
}

struct Series {
    card: Box<dyn Card>,
    stages: Vec<Stage>,
    /// The stage that Neutrafi sets itself. `None` where the sound server
    /// drives the device.
    own: Option<usize>,
    identity: u64,
}

impl Series {
    /// The dB that the stages other than the one in charge hold the output
    /// down, while the volume in charge asks for `asked` dB.
    fn held(&self, asked: f64) -> Option<f64> {
        // What all but `charge` are short of. A silent one is no level to
        // raise from.
        let rest = |charge: usize| -> Option<f64> {
            let others = self.stages.iter().enumerate();
            let others = others.filter(|(at, _)| *at != charge);
            others
                .map(|(_, stage)| (!stage.silent()).then(|| stage.room()))
                .sum()
        };
        // Asked for no more than its bottom, a stage sits there and is the one
        // in charge. At 0 that is the only way to tell.
        let bottomed = self.stages.iter().position(|stage| {
            let scale = stage.part.scale;
            stage.at_bottom() && asked <= scale.position(scale.bottom()) + 1e-6
        });
        let held = if let Some(charge) = self.own.or(bottomed) {
            rest(charge)?
        } else {
            if self.stages.iter().any(Stage::silent) {
                return None;
            }
            let total: f64 = self.stages.iter().map(|s| s.level(&s.raw)).sum();
            let short = asked - total;
            if short <= HELD_FROM_DB {
                return None;
            }
            // The sound server rounds the volume in charge up to its own step,
            // so what the others are short of is a little more than `short`.
            let exact = (0..self.stages.len()).filter_map(|charge| {
                let scale = self.stages[charge].part.scale;
                let step = scale.position(scale.cap()) - scale.position(scale.cap() - 1);
                rest(charge).filter(|rest| (-0.5..=step + 0.5).contains(&(rest - short)))
            });
            exact
                .min_by(|a, b| (a - short).abs().total_cmp(&(b - short).abs()))
                .unwrap_or(short)
        };
        (held > HELD_FROM_DB).then_some(held)
    }

    fn read(&mut self, at: usize) -> Result<Vec<i64>, DeviceError> {
        let part = &self.stages[at].part;
        let read = self.card.read(&part.id, part.count);
        read.map_err(|error| DeviceError::Io(super::words(&error).to_string()))
    }

    fn write(&mut self, at: usize, values: &[i64]) -> Result<(), DeviceError> {
        let written = self.card.write(&self.stages[at].part.id, values);
        written.map_err(|error| DeviceError::Io(super::words(&error).to_string()))
    }

    /// The stages that moved, waiting up to [`MOVE_LIMIT`] for the first one.
    fn moved(&mut self) -> Result<Vec<usize>, DeviceError> {
        let start = Instant::now();
        loop {
            let mut moved = Vec::new();
            for at in 0..self.stages.len() {
                if self.read(at)? != self.stages[at].raw {
                    moved.push(at);
                }
            }
            if !moved.is_empty() || start.elapsed() >= MOVE_LIMIT {
                return Ok(moved);
            }
            std::thread::sleep(MOVE_WAIT);
        }
    }

    /// Puts the stages `written` back, last first. False when one stays up.
    fn put_back(&mut self, written: &[usize]) -> bool {
        let mut back = true;
        for &at in written.iter().rev() {
            let was = self.stages[at].raw.clone();
            if !self.read(at).is_ok_and(|now| now == was) {
                let _ = self.write(at, &was);
                back &= self.read(at).is_ok_and(|now| now == was);
            }
        }
        back
    }
}

/// Whether every way from `unit` to an output goes through `other`, which is
/// behind it.
fn always_after(topology: &Topology, unit: u8, other: u8) -> bool {
    let outputs = topology.units.iter().filter(|end| {
        end.kind == UnitKind::Output && end.terminal_type.is_some_and(|t| t >> 8 != 0x01)
    });
    let mut ways = outputs
        .map(|end| super::upstream(topology, end.id))
        .filter(|way| way.contains(&unit));
    ways.all(|way| way.contains(&other))
}

impl AlsaVolumes {
    /// The volumes in series on the path of `sink`, read now. `None` where
    /// there is one only, or the device is one that this never touches.
    fn series(&self, sinks: &[Sink], sink: &Sink) -> Option<Series> {
        if sink.transport() != Transport::Usb {
            return None;
        }
        let path = sink.properties.get("sysfs.path")?.as_str()?;
        let found = device::find(&self.sysfs_root, path)?;
        let (vendor, product) = (found.vendor_id, found.product_id);
        // What `target_of` leaves alone. Never open the card of an Audient iD:
        // a wrong read hangs the unit.
        let families = [
            Family::AudientId { confirmed: true },
            Family::PreSonus,
            Family::Tascam,
        ];
        if uv::in_families(vendor, product, &families)
            || NO_EFFECT.contains(&(vendor, product))
            || mv::lookup(vendor, product).is_some()
            || named(&found)
        {
            return None;
        }
        let card = number(sink, "alsa.card")?;
        let pcm = number(sink, "alsa.device").unwrap_or(0);
        if shares(sinks, sink, card, pcm) {
            return None;
        }
        let folder = self.proc_root.join(format!("card{card}"));
        let text = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        let topology = uv::parse_topology(&found.configuration().ok()?);
        let units = topology.volume_units(&playback_interfaces(&text(&format!("stream{pcm}"))));
        let listed = mixer_controls(&text("usbmixer"));
        let interface = topology.audio_control_interface;
        // The unit and control that `feature_unit` sets.
        let (base, chosen) = units.iter().find_map(|(unit, channels)| {
            Some((*unit, control_of(&listed, interface, *unit, channels)?))
        })?;
        let before = super::upstream(&topology, base);
        let in_series = |unit: u8| {
            units.iter().any(|(id, _)| *id == unit)
                && (before.contains(&unit)
                    || super::upstream(&topology, unit).contains(&base)
                        && always_after(&topology, base, unit))
        };
        let controls: Vec<&ProcControl> = listed
            .iter()
            .filter(|c| c.interface == interface && c.selector == VOLUME && in_series(c.unit))
            .collect();
        // The card is opened only where two volumes can be in series.
        if controls.len() < 2 {
            return None;
        }
        let hardware = sink.flags.iter().any(|flag| flag == "HW_VOLUME_CTRL");
        let own = (!hardware)
            .then(|| controls.iter().position(|control| *control == chosen))
            .flatten();
        let mut card = self.sound.card(card).ok()?;
        let ids = card.controls().ok()?;
        let stages = controls.iter().map(|control| {
            let id = element(&ids, &control.name, control.index)?;
            let part = part(&mut *card, id).ok()?;
            // Without a dB scale nothing can be said about the sum.
            if matches!(part.scale, Scale::Linear { .. }) {
                return None;
            }
            let raw = card.read(&part.id, part.count).ok()?;
            let tlv = card.tlv(&part.id).ok()?;
            Some(Stage {
                mutes: tlv.is_some_and(|tlv| bottom_mutes(&tlv)),
                part,
                raw,
            })
        });
        let stages = stages.collect::<Option<Vec<_>>>()?;
        Some(Series {
            card,
            stages,
            own,
            identity: found.identity(),
        })
    }

    /// The button. `set_server` sets the channel volumes of the sound server.
    /// Returns the level of Neutrafi's own control, where that is in charge,
    /// and the dB gained.
    fn raise(
        &self,
        sinks: &[Sink],
        sink: &Sink,
        set_server: &dyn Fn(&[u32]) -> Result<(), DeviceError>,
    ) -> Result<(Option<DeviceVolume>, u32), DeviceError> {
        let nothing = || DeviceError::Unsupported(NOTHING.to_string());
        let mut memory = self.lock();
        let mut series = self.series(sinks, sink).ok_or_else(nothing)?;
        let held = series.held(sink.hardware_db()).ok_or_else(nothing)?;
        let own = series.own;
        let server_was = sink.channel_volumes();
        // Silence stays silence whatever the others do: nothing to lower first.
        let silent = match own {
            Some(own) => series.stages[own].silent(),
            None => server_was.iter().all(|value| *value == 0),
        };
        let lower = |series: &mut Series| match own {
            Some(at) => {
                let stage = &series.stages[at];
                let mut to = stage.moved(-held);
                if stage.mutes {
                    // Not down into silence, which would not be as loud.
                    for value in &mut to {
                        *value = (*value).max(stage.part.scale.bottom() + 1);
                    }
                }
                series.write(at, &to)
            }
            None => {
                // The server's scale is cubic.
                let factor = 10f64.powf(-held / 60.0);
                let to = server_was.iter();
                let to: Vec<u32> = to.map(|v| (f64::from(*v) * factor) as u32).collect();
                set_server(&to)
            }
        };
        let restore = |series: &mut Series| match own {
            Some(at) => {
                let was = series.stages[at].raw.clone();
                series.write(at, &was)
            }
            None => set_server(&server_was),
        };
        let mut budget = held;
        let charged = if silent {
            let stages = series.stages.iter().enumerate();
            match own {
                Some(own) => vec![own],
                None => stages
                    .filter_map(|(at, stage)| stage.at_bottom().then_some(at))
                    .collect(),
            }
        } else {
            if own.is_some_and(|own| series.stages[own].at_bottom()) {
                return Err(DeviceError::Unsupported(AT_BOTTOM.to_string()));
            }
            lower(&mut series)?;
            let moved = series.moved();
            let followed =
                |moved: &Vec<usize>| own.map_or(!moved.is_empty(), |at| moved.contains(&at));
            match moved {
                Ok(moved) if followed(&moved) => {
                    if let Some(at) = own {
                        // Only as far as it really went down.
                        let now = series.read(at)?;
                        let stage = &series.stages[at];
                        budget = stage.level(&stage.raw) - stage.level(&now);
                    }
                    moved
                }
                other => {
                    restore(&mut series)?;
                    other?;
                    return Err(DeviceError::Unsupported(NOT_MOVED.to_string()));
                }
            }
        };
        let mut left = budget;
        let mut written = Vec::new();
        let mut gained = 0.0;
        for at in 0..series.stages.len() {
            let stage = &series.stages[at];
            let by = left.min(stage.room());
            if charged.contains(&at) || by <= 0.0 {
                continue;
            }
            let to = stage.moved(by);
            if to == stage.raw {
                continue;
            }
            let gain = stage.level(&to) - stage.level(&stage.raw);
            written.push(at);
            if let Err(error) = series.write(at, &to) {
                tracing::warn!("Cannot raise a volume inside an output: {error}");
                // The volume in charge goes up again only when the others are
                // down again.
                let back = series.put_back(&written) && (silent || restore(&mut series).is_ok());
                let said = if back { PUT_BACK } else { LEFT_LOW };
                return Err(DeviceError::Io(said.to_string()));
            }
            left -= gain;
            gained += gain;
        }
        if written.is_empty() {
            if !silent {
                restore(&mut series)?;
            }
            return Err(nothing());
        }
        let volume = match own {
            Some(at) => {
                let now = series.read(at)?;
                let scale = series.stages[at].part.scale;
                let level = now.iter().map(|raw| scale.level(*raw)).fold(0.0, f32::max);
                let memory = Self::entry(&mut memory, sink, series.identity);
                (memory.written, memory.unknown) = (true, false);
                Some(own_volume(level))
            }
            None => None,
        };
        Ok((volume, gained.round() as u32))
    }
}

/// Whether a second volume can hold this output down: the sound server drives
/// the device, or Neutrafi sets a control of it.
fn can_be_held(sink: &Sink, own: &Result<Answer, DeviceError>, alsa: bool) -> bool {
    let hardware = sink.flags.iter().any(|flag| flag == "HW_VOLUME_CTRL");
    match own {
        Ok(Answer::None) => alsa && hardware,
        Ok(Answer::Level(volume)) => alsa && !hardware && volume.path == "usb",
        _ => false,
    }
}

impl LinuxBackend {
    /// Whole dB that a second volume inside the device holds `sink` down.
    /// Writes nothing.
    pub(in crate::linux) fn held_down(
        &self,
        sinks: &[Sink],
        sink: &Sink,
        own: &Result<Answer, DeviceError>,
        alsa: bool,
    ) -> Option<u32> {
        if !can_be_held(sink, own, alsa) {
            return None;
        }
        let series = self.alsa.series(sinks, sink)?;
        series.held(sink.hardware_db()).map(|db| db.round() as u32)
    }

    pub(in crate::linux) fn raise_held(&self, uid: &str) -> Result<FullRange, DeviceError> {
        let sinks = self.sinks()?;
        let sink = &sinks[position(&sinks, uid)?];
        let (own, alsa) = self.own_level(&sinks, sink);
        if !can_be_held(sink, &own, alsa) {
            return Err(DeviceError::Unsupported(NOTHING.to_string()));
        }
        let set_server = |values: &[u32]| {
            let values: Vec<String> = values.iter().map(u32::to_string).collect();
            let mut args = vec!["set-sink-volume", sink.name.as_str()];
            args.extend(values.iter().map(String::as_str));
            self.pactl.run(&args).map(|_| ())
        };
        let (volume, gained_db) = self.alsa.raise(&sinks, sink, &set_server)?;
        let volume = match volume {
            Some(volume) => volume,
            None => self
                .sink(uid)?
                .device_volume()
                .ok_or_else(|| DeviceError::no_volume(sink.display_name()))?,
        };
        Ok(FullRange { volume, gained_db })
    }

    /// The levels of the volumes in series, for the device report.
    pub(in crate::linux) fn series_levels(&self, uid: &str) -> Option<String> {
        let sinks = self.sinks().ok()?;
        let sink = &sinks[position(&sinks, uid).ok()?];
        let (own, alsa) = self.own_level(&sinks, sink);
        if !can_be_held(sink, &own, alsa) {
            return None;
        }
        let series = self.alsa.series(&sinks, sink)?;
        let mut out = String::new();
        for stage in &series.stages {
            let (name, index) = (&stage.part.id.name, stage.part.id.index);
            let level = stage.level(&stage.raw);
            let top = stage.part.scale.position(stage.part.scale.cap());
            let _ = writeln!(out, "\"{name}\",{index}: {level:.2} dB of {top:.2} dB");
        }
        Some(out)
    }
}
