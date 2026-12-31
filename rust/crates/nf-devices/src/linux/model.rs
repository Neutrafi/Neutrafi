//! `pactl` JSON models and the volume and process arithmetic built on them.

use super::owner::owner;
use super::VOLUME_NORM;
use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceKind, DeviceMute, DeviceVolume, Transport,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

use crate::{LINUX_OUTPUT_NODE_NAME, LINUX_SINK_NODE_NAME};

/// Keys in priority order for one app's identity.
pub(super) const APP_ID_KEYS: [&str; 4] = [
    "pipewire.access.portal.app_id",
    "application.id",
    "application.process.binary",
    "application.name",
];

/// One entry of `pactl -f json list sinks`. Unknown fields are ignored.
#[derive(Debug, Deserialize)]
pub(super) struct Sink {
    #[serde(default)]
    pub(super) index: Option<u32>,
    pub(super) name: String,
    #[serde(default)]
    pub(super) description: String,
    #[serde(default)]
    pub(super) sample_specification: String,
    #[serde(default)]
    pub(super) channel_map: String,
    #[serde(default)]
    pub(super) mute: bool,
    #[serde(default)]
    pub(super) volume: BTreeMap<String, ChannelVolume>,
    /// The volume at which the device's own is at 0 dB.
    #[serde(default)]
    pub(super) base_volume: Option<ChannelVolume>,
    #[serde(default)]
    pub(super) flags: Vec<String>,
    #[serde(default)]
    pub(super) properties: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub(super) ports: Vec<Port>,
    #[serde(default)]
    pub(super) active_port: Option<String>,
}

/// A connector of the sink, such as its headphone jack or its HDMI port.
#[derive(Debug, Deserialize)]
pub(super) struct Port {
    pub(super) name: String,
    #[serde(default)]
    pub(super) availability: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct ChannelVolume {
    pub(super) value: u32,
}

impl Sink {
    /// Raw channel volumes in `channel_map` order, which is the order
    /// `pactl set-sink-volume` expects.
    pub(super) fn channel_volumes(&self) -> Vec<u32> {
        ordered_volumes(&self.channel_map, &self.volume)
    }

    /// The dB that the sound server asks of the device's own volumes: its
    /// cubic scale (`pa_sw_volume_to_dB`), counted from `base_volume`.
    pub(super) fn hardware_db(&self) -> f64 {
        let peak = self.channel_volumes().into_iter().max().unwrap_or(0);
        let base = self
            .base_volume
            .as_ref()
            .map_or(VOLUME_NORM, |base| f64::from(base.value.max(1)));
        60.0 * (f64::from(peak) / base).log10()
    }

    pub(super) fn device_volume(&self) -> Option<DeviceVolume> {
        let peak = self.channel_volumes().into_iter().max()?;
        Some(DeviceVolume {
            level: (f64::from(peak) / VOLUME_NORM).clamp(0.0, 1.0) as f32,
            // PipeWire and PulseAudio always accept a sink volume; without a
            // hardware mixer they scale the stream in software.
            writable: true,
            path: if self.flags.iter().any(|flag| flag == "HW_VOLUME_CTRL") {
                "hardware"
            } else {
                "system"
            }
            .to_string(),
        })
    }

    pub(super) fn device_mute(&self) -> DeviceMute {
        DeviceMute {
            muted: self.mute,
            writable: true,
        }
    }

    /// The measurement backend in nf-audio-linux has the same rules for
    /// inputs: keep them in step.
    pub(super) fn transport(&self) -> Transport {
        let text = |key| self.properties.get(key).and_then(|value| value.as_str());
        // A digital connector of the sound chip or the graphics card is not
        // the computer's speakers. A PCI sound card looks like the chip on the
        // board in every property, so it counts as built in.
        let digital = [
            Some(self.name.as_str()),
            self.active_port.as_deref(),
            text("device.profile.name"),
        ]
        .into_iter()
        .flatten()
        .map(str::to_ascii_lowercase)
        .any(|name| {
            ["hdmi", "iec958", "spdif", "displayport"]
                .iter()
                .any(|kind| name.contains(kind))
        });
        if text("node.virtual") == Some("true") {
            return Transport::Virtual;
        }
        match text("device.bus") {
            Some("usb") => Transport::Usb,
            Some("bluetooth") => Transport::Bluetooth,
            Some("pci") if digital => Transport::Pci,
            Some("pci") => Transport::BuiltIn,
            None if text("device.api") == Some("bluez5") => Transport::Bluetooth,
            // A sound chip that is not on a bus, as in some laptops.
            None if text("device.form_factor") == Some("internal") && !digital => {
                Transport::BuiltIn
            }
            _ => Transport::Unknown,
        }
    }

    /// False when nothing is plugged into the sink. WirePlumber never plays
    /// there. The port in use decides; "availability unknown" counts as plugged in.
    fn plugged_in(&self) -> bool {
        let plugged_in = |port: &Port| port.availability != "not available";
        match self
            .ports
            .iter()
            .find(|port| self.active_port.as_ref() == Some(&port.name))
        {
            Some(active) => plugged_in(active),
            None => self.ports.is_empty() || self.ports.iter().any(plugged_in),
        }
    }

    /// The name the user sees.
    pub(super) fn display_name(&self) -> &str {
        if self.description.is_empty() {
            super::pw_format::base_name(&self.name)
        } else {
            &self.description
        }
    }

    pub(super) fn into_device(self, default: Option<&str>) -> AudioDevice {
        let (channels, rate) = parse_sample_spec(&self.sample_specification);
        AudioDevice {
            uid: super::pw_format::base_name(&self.name).to_string(),
            name: self.display_name().to_string(),
            kind: DeviceKind::Output,
            transport: self.transport(),
            // A sink always plays something; an unreadable spec still counts as an output.
            output_channels: channels.max(1),
            input_channels: 0,
            nominal_sample_rate: rate,
            available_sample_rates: Vec::new(),
            sample_rate_reason: None,
            volume_reason: None,
            volume_held_db: None,
            is_default_output: default
                .is_some_and(|uid| uid == super::pw_format::base_name(&self.name)),
            is_default_input: false,
            alive: self.plugged_in(),
            volume: self.device_volume(),
            mute: Some(self.device_mute()),
        }
    }
}

pub(super) fn ordered_volumes(
    channel_map: &str,
    volume: &BTreeMap<String, ChannelVolume>,
) -> Vec<u32> {
    let ordered: Vec<u32> = channel_map
        .split(',')
        .filter_map(|channel| volume.get(channel.trim()).map(|volume| volume.value))
        .collect();
    if ordered.len() == volume.len() {
        ordered
    } else {
        volume.values().map(|volume| volume.value).collect()
    }
}

/// One entry of `pactl -f json list sink-inputs`. Unknown fields are ignored.
#[derive(Debug, Deserialize)]
pub(super) struct SinkInput {
    pub(super) index: u32,
    /// Index of the sink the stream plays to.
    #[serde(default)]
    pub(super) sink: Option<u32>,
    #[serde(default)]
    pub(super) corked: bool,
    #[serde(default)]
    pub(super) mute: bool,
    #[serde(default)]
    pub(super) channel_map: String,
    #[serde(default)]
    pub(super) volume: BTreeMap<String, ChannelVolume>,
    #[serde(default)]
    pub(super) properties: BTreeMap<String, serde_json::Value>,
}

impl SinkInput {
    pub(super) fn text(&self, key: &str) -> Option<&str> {
        self.properties
            .get(key)
            .and_then(|value| value.as_str())
            // Linux marks a running program whose file was updated.
            .map(|value| value.trim().trim_end_matches(" (deleted)"))
            .filter(|value| !value.is_empty())
    }

    pub(super) fn channel_volumes(&self) -> Vec<u32> {
        ordered_volumes(&self.channel_map, &self.volume)
    }

    fn pid(&self) -> Option<u32> {
        self.text("application.process.id")?.parse().ok()
    }

    /// The app that a shared program, like Electron, runs here.
    fn owner(&self) -> Option<String> {
        let binary = self.text("application.process.binary")?;
        owner(Path::new("/proc"), self.pid()?, binary)
    }

    pub(super) fn identifier(&self) -> Option<String> {
        // Every Wine program runs in the same loader; Wine names the stream
        // after the program.
        if self
            .text("application.process.binary")
            .is_some_and(|binary| binary.starts_with("wine"))
        {
            if let Some(name) = self
                .text("application.name")
                .filter(|name| !name.starts_with("ALSA plug-in"))
            {
                return Some(name.to_string());
            }
        }
        // The first two keys name an app, the others only a program.
        let (app, program) = APP_ID_KEYS.split_at(2);
        let first = |keys: &[&str]| keys.iter().find_map(|key| self.text(key));
        first(app)
            .map(str::to_string)
            .or_else(|| self.owner())
            .or_else(|| first(program).map(str::to_string))
    }

    /// The engine's output stream: it plays Neutrafi's output to the device,
    /// so it is not an app.
    pub(super) fn is_engine_output(&self) -> bool {
        self.text("node.name") == Some(LINUX_OUTPUT_NODE_NAME)
    }

    pub(super) fn is_self(&self) -> bool {
        if self
            .text("application.process.binary")
            .is_some_and(|binary| binary.eq_ignore_ascii_case("neutrafi"))
        {
            return true;
        }
        self.pid() == Some(std::process::id()) || self.owner().as_deref() == Some("neutrafi")
    }

    pub(super) fn name(&self, identifier: &str) -> String {
        if let Some(owner) = self.owner() {
            return owner;
        }
        let app_name = self.text("application.name").unwrap_or("");
        let binary = self.text("application.process.binary").unwrap_or("");
        let generic = app_name.is_empty()
            || app_name.eq_ignore_ascii_case("chromium")
            || app_name.starts_with("ALSA plug-in");
        if generic && !binary.is_empty() {
            binary.to_string()
        } else if !app_name.is_empty() {
            app_name.to_string()
        } else if !binary.is_empty() {
            binary.to_string()
        } else {
            identifier.to_string()
        }
    }

    pub(super) fn level_percent(&self) -> u32 {
        let peak = self.channel_volumes().into_iter().max().unwrap_or(0);
        (f64::from(peak) * 100.0 / VOLUME_NORM).round() as u32
    }

    /// A short notification or alert sound is not an app that plays.
    pub(super) fn is_event(&self) -> bool {
        matches!(self.text("media.role"), Some("event" | "Notification"))
    }

    pub(super) fn into_process(self) -> Option<AudioProcess> {
        if self.is_event() || self.is_self() || self.is_engine_output() {
            return None;
        }
        let identifier = self.identifier()?;
        let pid = self.pid().and_then(|pid| pid.try_into().ok()).unwrap_or(0);
        let name = self.name(&identifier);
        let level = self.level_percent();
        let mute = self.mute;
        let running_output = !self.corked;
        // Exclusions resolve to the streams they reach; 0 would mean none.
        let object_id = self.index.saturating_add(1);
        Some(AudioProcess {
            pid,
            bundle_id: identifier,
            name,
            running_output,
            running_input: false,
            object_id,
            level: Some(level),
            muted: Some(mute),
        })
    }
}

/// The app of a playback stream, from the properties of its node, which are
/// those that `pactl` shows: the identity in the Apps list.
pub fn app_identifier<'a>(
    properties: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let properties = properties
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.into()))
        .collect();
    SinkInput {
        index: 0,
        sink: None,
        corked: false,
        mute: false,
        channel_map: String::new(),
        volume: BTreeMap::new(),
        properties,
    }
    .identifier()
}

/// Drops Neutrafi's own sink: it is the system default while the engine runs,
/// not an output the user can pick.
pub(super) fn without_neutrafi(mut sinks: Vec<Sink>) -> Vec<Sink> {
    sinks.retain(|sink| super::pw_format::base_name(&sink.name) != LINUX_SINK_NODE_NAME);
    sinks
}

/// The device the live engine plays to: the sink its output stream is
/// connected to, else the sink its `target.object` names while it is being
/// relinked. `None` while no output stream exists. For a moment of a switch
/// there are two streams: the newer one is on the output the sound moves to.
pub(super) fn live_output_uid(sinks: &[Sink], inputs: &[SinkInput]) -> Option<String> {
    let engine = inputs.iter().filter(|input| input.is_engine_output());
    let output = engine.max_by_key(|input| input.index)?;
    if let Some(index) = output.sink {
        if let Some(sink) = sinks.iter().find(|sink| sink.index == Some(index)) {
            return Some(super::pw_format::base_name(&sink.name).to_string());
        }
    }
    let target = output.text("target.object")?;
    let target = target.trim();
    if target.is_empty() || target == "-1" || target == LINUX_SINK_NODE_NAME {
        return None;
    }
    let target_base = super::pw_format::base_name(target);
    sinks
        .iter()
        .find(|sink| {
            sink.name == target
                || super::pw_format::base_name(&sink.name) == target_base
                || sink.index.is_some_and(|index| index.to_string() == target)
                || sink
                    .properties
                    .get("object.serial")
                    .and_then(serde_json::Value::as_str)
                    == Some(target)
        })
        .map(|sink| super::pw_format::base_name(&sink.name).to_string())
}

/// The Linux default output. While Neutrafi is the default, report the real
/// device its output stream plays to; during a start, relink or device switch
/// that stream can be missing, so fall back to its `target.object` and then to
/// the last known device while that device is still connected.
pub(super) fn resolve_default_output(
    default_name: &str,
    sinks: &[Sink],
    inputs: &[SinkInput],
    last_known: Option<&str>,
) -> Option<String> {
    let name = super::pw_format::base_name(default_name.trim());
    if name.is_empty() {
        return None;
    }
    if name != LINUX_SINK_NODE_NAME {
        return Some(name.to_string());
    }
    live_output_uid(sinks, inputs).or_else(|| {
        last_known
            .filter(|uid| {
                sinks
                    .iter()
                    .any(|sink| super::pw_format::base_name(&sink.name) == *uid)
            })
            .map(str::to_string)
    })
}

pub(super) fn parse_sinks(json: &str) -> Result<Vec<Sink>, DeviceError> {
    serde_json::from_str(json)
        .map_err(|error| DeviceError::Io(format!("could not read `pactl` sink list: {error}")))
}

pub(super) fn parse_sink_inputs(json: &str) -> Result<Vec<SinkInput>, DeviceError> {
    serde_json::from_str(json).map_err(|error| {
        DeviceError::Io(format!("could not read `pactl` sink input list: {error}"))
    })
}

/// `s32le 2ch 48000Hz` -> (2, 48000.0). Missing parts read as zero.
pub(super) fn parse_sample_spec(spec: &str) -> (u32, f64) {
    let mut channels = 0;
    let mut rate = 0.0;
    for token in spec.split_whitespace() {
        if let Some(value) = token.strip_suffix("ch") {
            channels = value.parse().unwrap_or(0);
        } else if let Some(value) = token.strip_suffix("Hz") {
            rate = value.parse().unwrap_or(0.0);
        }
    }
    (channels, rate)
}

/// New raw channel volumes whose loudest channel sits at `target`, keeping the
/// balance between channels.
pub(super) fn scaled_volumes_to(current: &[u32], target: f64) -> Vec<u32> {
    let target = target.max(0.0).round() as u32;
    let peak = current.iter().copied().max().unwrap_or(0);
    if peak == 0 {
        return vec![target; current.len().max(1)];
    }
    current
        .iter()
        .map(|&value| (f64::from(value) * f64::from(target) / f64::from(peak)).round() as u32)
        .collect()
}

/// New raw channel volumes whose loudest channel sits at `level`, keeping the
/// user's balance between channels.
pub(super) fn scaled_volumes(current: &[u32], level: f32) -> Vec<u32> {
    scaled_volumes_to(current, f64::from(level.clamp(0.0, 1.0)) * VOLUME_NORM)
}
