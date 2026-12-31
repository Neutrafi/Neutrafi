//! Linux backend: PipeWire or PulseAudio outputs through `pactl`.
//!
//! `pactl` talks to PulseAudio and to PipeWire's `pipewire-pulse` server, so
//! one command covers the mainstream desktops without linking a C audio
//! library. Every call runs with `LC_ALL=C` because `pactl` localises its
//! text output and older versions format JSON numbers with the locale.
//! Parsing is pure so the host tests cover it with fixture JSON.
//!
//! An output with its own control that Neutrafi drives, over usbfs
//! (`usb.rs`), an ALSA control (`alsa.rs`) or MIDI (`midi.rs`), takes its
//! level from that control, not from the sound server. Mute stays with `pactl`.

use crate::duck::Ducker;
use crate::mixer::InterfaceMixers;
use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
mod alsa;
mod alsa_proc;
mod alsa_scale;
mod alsa_sys;
mod apps;
mod ducking;
mod focusrite;
mod format_config;
mod format_env;
mod format_write;
mod midi;
mod mixers;
mod model;
mod owner;
mod pw_format;
mod report;
mod usb;
mod watch;

use alsa::AlsaVolumes;
use usb::{Answer, UsbVolumes};

pub use model::app_identifier;
#[cfg_attr(any(target_os = "macos", windows), allow(unused_imports))]
pub(crate) use report::report_facts;

use format_env::{output_within, FormatEnv, ANSWER_LIMIT};
use model::{
    parse_sink_inputs, parse_sinks, resolve_default_output, scaled_volumes, without_neutrafi, Sink,
    SinkInput,
};

use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceMute, DeviceVolume, FullRange, OutputFormat,
    Platform, ProcessAudioCapability,
};
use std::fmt;
use std::io;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

/// `PA_VOLUME_NORM`: 100 % on PulseAudio's raw volume scale.
pub(super) const VOLUME_NORM: f64 = 65536.0;

const APP_MAX_PERCENT: u32 = 150;
const MIXER_DETAIL: &str = "Levels and mute use PipeWire's or PulseAudio's own volume mixer.";

fn spawn_error(error: io::Error) -> DeviceError {
    if error.kind() == io::ErrorKind::NotFound {
        DeviceError::platform_unsupported(
            "`pactl` was not found. Install `pulseaudio-utils` (Debian, Ubuntu, Fedora) or `libpulse` (Arch) so Neutrafi can control PipeWire or PulseAudio outputs.".to_string(),
        )
    } else if error.kind() == io::ErrorKind::TimedOut {
        DeviceError::NoServer
    } else {
        DeviceError::Io(format!("could not run `pactl`: {error}"))
    }
}

fn command_error(stderr: &str) -> DeviceError {
    if stderr.contains("option") {
        DeviceError::platform_unsupported(format!(
            "this `pactl` cannot print JSON ({stderr}). Neutrafi needs `pactl` from PulseAudio 16 or newer."
        ))
    } else if stderr.contains("Connection") {
        DeviceError::NoServer
    } else if stderr.is_empty() {
        DeviceError::Io("`pactl` failed without a message".to_string())
    } else {
        DeviceError::Io(format!("`pactl`: {stderr}"))
    }
}

fn pactl_command() -> Command {
    let mut command = Command::new("pactl");
    command.env("LC_ALL", "C").stdin(Stdio::null());
    command
}

/// Runs one `pactl` command with `LC_ALL=C`. Tests replace it.
pub(super) trait PactlRunner: fmt::Debug + Send + Sync {
    fn run(&self, args: &[&str]) -> Result<String, DeviceError>;

    /// Starts `pactl subscribe` with piped stdout. Tests replace it.
    fn subscribe(&self) -> io::Result<Child> {
        watch::spawn_subscribe()
    }
}

#[derive(Debug)]
pub(super) struct SystemPactl;

impl PactlRunner for SystemPactl {
    fn run(&self, args: &[&str]) -> Result<String, DeviceError> {
        let output =
            output_within(pactl_command().args(args), ANSWER_LIMIT).map_err(spawn_error)?;
        if !output.status.success() {
            return Err(command_error(
                String::from_utf8_lossy(&output.stderr).trim(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

/// The last real default output seen, while Neutrafi's stream may not be
/// linked yet. Shared across backend instances, including the measurement one.
static LAST_OUTPUT: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Debug)]
pub struct LinuxBackend {
    mixer_seen: OnceLock<()>,
    mixers: Arc<mixers::Mixers>,
    format: FormatEnv,
    pactl: Arc<dyn PactlRunner>,
    ducker: Arc<Mutex<Ducker>>,
    usb: Arc<UsbVolumes>,
    alsa: Arc<AlsaVolumes>,
    own_changes: watch::OwnChanges,
}

impl Default for LinuxBackend {
    fn default() -> Self {
        Self {
            mixer_seen: OnceLock::new(),
            mixers: Arc::default(),
            format: FormatEnv::default(),
            pactl: Arc::new(SystemPactl),
            ducker: Arc::default(),
            usb: UsbVolumes::system(),
            alsa: AlsaVolumes::system(),
            own_changes: watch::OwnChanges::default(),
        }
    }
}

impl LinuxBackend {
    /// Every output except Neutrafi's own sink, which is never a device.
    fn sinks(&self) -> Result<Vec<Sink>, DeviceError> {
        Ok(without_neutrafi(parse_sinks(
            &self.pactl.run(&["-f", "json", "list", "sinks"])?,
        )?))
    }

    /// The sink with this uid (its base name) or its full `node.name`, as
    /// `pactl` names it now. A suffix such as `.99` can change across restarts.
    fn sink(&self, uid: &str) -> Result<Sink, DeviceError> {
        let mut sinks = self.sinks()?;
        let at = position(&sinks, uid)?;
        Ok(sinks.swap_remove(at))
    }

    fn sink_inputs(&self) -> Result<Vec<SinkInput>, DeviceError> {
        parse_sink_inputs(&self.pactl.run(&["-f", "json", "list", "sink-inputs"])?)
    }
}

fn position(sinks: &[Sink], uid: &str) -> Result<usize, DeviceError> {
    sinks
        .iter()
        .position(|sink| sink.name == uid || pw_format::base_name(&sink.name) == uid)
        .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
}

/// The sound server's volume lowers the sound too, and Neutrafi moves only the
/// device's own. It is not raised here: headphones could get loud at once.
fn also_turned_down(server: Option<&DeviceVolume>) -> Option<String> {
    let percent = (server?.level * 100.0).round();
    (percent < 100.0).then(|| {
        format!(
            "The sound server also turns this output down, to {percent} %. For the full range, \
             raise it in the system's sound settings."
        )
    })
}

/// Says that a second volume inside the device holds the output down.
fn say_held(device: &mut AudioDevice, db: u32) {
    // True where the sound server drives the device and where Neutrafi does.
    let held = format!(
        "A second volume inside this device holds the sound {db} dB down. The volume slider does \
         not move it."
    );
    device.volume_reason = Some(match device.volume_reason.take() {
        Some(reason) => format!("{held} {reason}"),
        None => held,
    });
    device.volume_held_db = Some(db);
}

/// Per-app control with a running sound server.
pub(crate) fn full_process_capability() -> ProcessAudioCapability {
    ProcessAudioCapability {
        // The live engine pins an excluded app past Neutrafi.
        exclusions: true,
        ducking: true,
        ..ProcessAudioCapability::system_mixer(APP_MAX_PERCENT, MIXER_DETAIL)
    }
}

impl DeviceBackend for LinuxBackend {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        let sinks = self.sinks()?;
        let default = self.default_output_uid()?;
        // The rates an output offers come from `pw-dump`; the list still loads without it.
        let formats = self.pw_sinks().unwrap_or_default();
        // A device that does not answer keeps the sound server's view.
        let owns: Vec<_> = sinks
            .iter()
            .map(|sink| {
                let (own, alsa) = self.own_level(&sinks, sink);
                let held = self.held_down(&sinks, sink, &own, alsa);
                (own, held)
            })
            .collect();
        Ok(sinks
            .into_iter()
            .zip(owns)
            .map(|(sink, (own, held))| {
                let name = self.usb.shown_name(&sink);
                let route_problem = self.usb.route_problem(&sink);
                let format = formats.get(pw_format::base_name(&sink.name));
                let rates = format
                    .map(|format| format.rates.clone())
                    .unwrap_or_default();
                let mut device = sink.into_device(default.as_deref());
                device.available_sample_rates = rates;
                device.sample_rate_reason = format_write::rate_reason(format);
                match own {
                    Ok(Answer::Level(volume)) => {
                        device.volume_reason = also_turned_down(device.volume.as_ref());
                        device.volume = Some(volume);
                    }
                    Ok(Answer::Blocked(reason)) => device.volume_reason = Some(reason.to_string()),
                    Ok(Answer::None) | Err(_) => {}
                }
                if let Some(db) = held {
                    say_held(&mut device, db);
                }
                if let Some(name) = name {
                    device.name = name.to_string();
                }
                if let Some(problem) = route_problem {
                    device.volume_reason = Some(match device.volume_reason.take() {
                        Some(reason) => format!("{problem} {reason}"),
                        None => problem,
                    });
                }
                device
            })
            .collect())
    }

    fn default_output_uid(&self) -> Result<Option<String>, DeviceError> {
        let name = self.pactl.run(&["get-default-sink"])?;
        let name = name.trim();
        if name.is_empty() {
            return Ok(None);
        }
        // Only a Neutrafi default needs the stream lookup; a real sink is direct.
        let (sinks, inputs) = if pw_format::base_name(name) == crate::LINUX_SINK_NODE_NAME {
            (self.sinks()?, self.sink_inputs()?)
        } else {
            (Vec::new(), Vec::new())
        };
        let last = LAST_OUTPUT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let resolved = resolve_default_output(name, &sinks, &inputs, last.as_deref());
        if let Some(uid) = &resolved {
            *LAST_OUTPUT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(uid.clone());
        }
        Ok(resolved)
    }

    fn set_default_output(&self, uid: &str) -> Result<(), DeviceError> {
        let sink = self.sink(uid)?;
        self.pactl
            .run(&["set-default-sink", &sink.name])
            .map(|_| ())
    }

    fn get_volume(&self, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
        let sinks = self.sinks()?;
        let sink = &sinks[position(&sinks, uid)?];
        Ok(match self.own_level(&sinks, sink).0? {
            Answer::Level(volume) => Some(volume),
            Answer::None | Answer::Blocked(_) => sink.device_volume(),
        })
    }

    fn output_starts(&self, uid: &str) -> Result<(), DeviceError> {
        // A group and Neutrafi's own sink are not outputs of a USB device.
        match self
            .sinks()?
            .iter()
            .find(|sink| pw_format::base_name(&sink.name) == uid)
        {
            Some(sink) => self
                .usb
                .output_starts(sink)
                .map_err(|reason| DeviceError::Io(reason.to_string())),
            None => Ok(()),
        }
    }

    fn release_outputs(&self) -> Result<(), DeviceError> {
        self.usb
            .release()
            .map_err(|reason| DeviceError::Io(reason.to_string()))
    }

    fn volume_known(&self, uid: &str, volume: &DeviceVolume) -> bool {
        !matches!(volume.path.as_str(), "usb" | "midi")
            || self.usb.knows_level(uid) && self.alsa.knows_level(uid)
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !level.is_finite() {
            return Err(DeviceError::Invalid(format!(
                "volume {level} is not a number"
            )));
        }
        let sinks = self.sinks()?;
        let sink = &sinks[position(&sinks, uid)?];
        // The sink's own volume stays as it is: the device would scale twice.
        if let Answer::Level(volume) = self.set_own_level(&sinks, sink, level)? {
            self.own_changes.volume();
            return Ok(volume);
        }
        let values: Vec<String> = scaled_volumes(&sink.channel_volumes(), level)
            .iter()
            .map(u32::to_string)
            .collect();
        let mut args = vec!["set-sink-volume", sink.name.as_str()];
        args.extend(values.iter().map(String::as_str));
        self.pactl.run(&args)?;
        self.sink(uid)?
            .device_volume()
            .ok_or_else(|| DeviceError::no_volume(sink.display_name()))
    }

    fn use_full_range(&self, uid: &str) -> Result<FullRange, DeviceError> {
        let used = self.raise_held(uid)?;
        self.own_changes.volume();
        Ok(used)
    }

    fn get_mute(&self, uid: &str) -> Result<Option<DeviceMute>, DeviceError> {
        Ok(Some(self.sink(uid)?.device_mute()))
    }

    fn set_mute(&self, uid: &str, muted: bool) -> Result<DeviceMute, DeviceError> {
        let sink = self.sink(uid)?;
        self.pactl
            .run(&["set-sink-mute", &sink.name, if muted { "1" } else { "0" }])?;
        Ok(self.sink(uid)?.device_mute())
    }

    fn set_sample_rate(&self, uid: &str, rate: f64) -> Result<AudioDevice, DeviceError> {
        self.set_rate(uid, rate)
    }

    fn output_format(&self, uid: &str) -> Result<OutputFormat, DeviceError> {
        self.read_format(uid)
    }

    fn set_buffer_frames(&self, uid: &str, frames: u32) -> Result<OutputFormat, DeviceError> {
        self.set_period(uid, frames)
    }

    fn set_bit_depth(&self, uid: &str, bits: u32) -> Result<OutputFormat, DeviceError> {
        self.set_depth(uid, bits)
    }

    fn list_audio_processes(&self) -> Result<Vec<AudioProcess>, DeviceError> {
        let mut processes: Vec<AudioProcess> = self
            .sink_inputs()?
            .into_iter()
            .filter_map(SinkInput::into_process)
            .collect();
        self.show_own_levels(&mut processes);
        Ok(processes)
    }

    fn process_capability(&self) -> ProcessAudioCapability {
        // Only success is remembered: at login the sound server may start later.
        if self.mixer_seen.get().is_none() {
            match self.sink_inputs() {
                Ok(_) => _ = self.mixer_seen.set(()),
                Err(DeviceError::Unsupported(detail)) => {
                    return ProcessAudioCapability::unsupported(detail)
                }
                Err(error) => {
                    return ProcessAudioCapability::unsupported(format!(
                        "Per-app levels and mute need a running PipeWire or PulseAudio server ({error})."
                    ))
                }
            }
        }
        full_process_capability()
    }

    fn mixers(&self) -> Option<&dyn InterfaceMixers> {
        Some(self)
    }

    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        self.process_capability()
            .system_mixer
            .then_some(self as &dyn AppMixer)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        watch::start(Arc::clone(&self.pactl), &self.own_changes)
    }
}

/// Diagnostic: the USB outputs, the device behind each one and its control.
/// Reads levels only.
#[cfg(target_os = "linux")]
pub fn usb_probe_report() -> Result<String, DeviceError> {
    let backend = LinuxBackend::default();
    Ok(backend.usb.report(&backend.sinks()?))
}

#[cfg(test)]
#[path = "linux/tests/fake_pactl.rs"]
mod fake_pactl;

#[cfg(test)]
#[path = "linux/tests/fake_pactl_calls.rs"]
mod fake_pactl_calls;

// These tests start `sh` and `sleep`, which a Windows PC does not have.
#[cfg(test)]
#[cfg(unix)]
#[path = "linux/tests/fake_pactl_monitor.rs"]
mod fake_pactl_monitor;

#[cfg(test)]
mod tests;

// These tests make sysfs folders whose names hold `:`, which Windows refuses.
#[cfg(test)]
#[cfg(unix)]
#[path = "linux/tests/usb.rs"]
mod usb_tests;

#[cfg(test)]
#[cfg(unix)]
#[path = "linux/tests/fake_card.rs"]
mod fake_card;

#[cfg(test)]
#[cfg(unix)]
#[path = "linux/tests/alsa.rs"]
mod alsa_tests;

#[cfg(test)]
#[cfg(unix)]
#[path = "linux/tests/focusrite.rs"]
mod focusrite_tests;

#[cfg(test)]
#[path = "linux/tests/neutrafi.rs"]
mod neutrafi;

#[cfg(test)]
#[path = "linux/tests/process.rs"]
mod process;
