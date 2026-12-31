//! Linux backend: PipeWire or PulseAudio outputs through `pactl`.
//!
//! `pactl` talks to PulseAudio and to PipeWire's `pipewire-pulse` server, so
//! one command covers the mainstream desktops without linking a C audio
//! library. Every call runs with `LC_ALL=C` because `pactl` localises its
//! text output and older versions format JSON numbers with the locale.
//! Parsing is pure so the host tests cover it with fixture JSON.
//!
//! An output with its own USB control that Neutrafi drives (`usb.rs`) takes
//! its level from that control, not from the sound server. Mute stays with
//! `pactl`.

use crate::duck::{DuckMixer, Ducker};
use crate::service::{AppMixer, DeviceBackend, DeviceMonitor};
mod ducking;
mod format_config;
mod format_env;
mod format_write;
mod model;
mod owner;
mod pw_format;
mod report;
mod usb;

use usb::{Answer, UsbVolumes};

pub use model::app_identifier;
#[cfg_attr(any(target_os = "macos", windows), allow(unused_imports))]
pub(crate) use report::report_facts;

use format_env::{output_within, FormatEnv, ANSWER_LIMIT};
use model::{
    parse_sink_inputs, parse_sinks, resolve_default_output, scaled_volumes, scaled_volumes_to,
    without_neutrafi, Sink, SinkInput,
};

use crate::types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceMute, DeviceVolume, OutputFormat,
    Platform, ProcessAudioCapability,
};
use std::fmt;
use std::io::{self, BufRead, BufReader};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

/// `PA_VOLUME_NORM`: 100 % on PulseAudio's raw volume scale.
pub(super) const VOLUME_NORM: f64 = 65536.0;

const APP_MAX_PERCENT: u32 = 150;
const MIXER_DETAIL: &str = "Levels and mute use PipeWire's or PulseAudio's own volume mixer.";

/// The device events one line of `pactl subscribe` (with `LC_ALL=C`) implies,
/// for example `Event 'change' on sink #56`. A sink change may carry both the
/// list and the level; the caller sends both in order.
fn parse_events(line: &str) -> [Option<DeviceEvent>; 2] {
    let Some(rest) = line.strip_prefix("Event '") else {
        return [None, None];
    };
    let Some((kind, rest)) = rest.split_once("' on ") else {
        return [None, None];
    };
    let Some(facility) = rest.split_whitespace().next() else {
        return [None, None];
    };
    match (facility, kind) {
        ("sink", "new" | "remove") => [Some(DeviceEvent::Devices), None],
        // `change` covers volume, mute and port changes made elsewhere.
        ("sink", "change") => [Some(DeviceEvent::Devices), Some(DeviceEvent::Volume)],
        // The server object changes when the default sink or source moves.
        ("server", "change") => [Some(DeviceEvent::DefaultOutput), None],
        _ => [None, None],
    }
}

/// Whether a line of `pactl subscribe` says that an app started, stopped or
/// changed its level.
fn is_app_event(line: &str) -> bool {
    line.starts_with("Event '") && line.contains("' on sink-input #")
}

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
        spawn_subscribe()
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

fn spawn_subscribe() -> io::Result<Child> {
    let mut command = pactl_command();
    command
        .arg("subscribe")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    end_with_this_thread(&mut command).spawn()
}

/// Linux ends the program when the thread that starts it ends, so also when the
/// app quits, restarts or crashes. `pactl subscribe` does not end when its pipe
/// closes, and an AppImage stays mounted for as long as it runs.
fn end_with_this_thread(command: &mut Command) -> &mut Command {
    // The host tests also compile this module on macOS.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: between `fork` and `exec` the closure makes one `prctl` call. It
        // is async-signal-safe, takes no pointer and changes only the new process.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong);
                Ok(())
            });
        }
    }
    command
}

/// Starts the first `pactl subscribe`, puts it in `slot` and returns its lines.
fn first_subscriber(
    pactl: &dyn PactlRunner,
    slot: &Mutex<Option<Child>>,
) -> Result<BufReader<ChildStdout>, DeviceError> {
    let mut child = pactl.subscribe().map_err(spawn_error)?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(DeviceError::Io(
            "could not start the `pactl subscribe` reader".to_string(),
        ));
    };
    *lock_child(slot) = Some(child);
    Ok(BufReader::new(stdout))
}

fn lock_child(slot: &Mutex<Option<Child>>) -> std::sync::MutexGuard<'_, Option<Child>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next_backoff(delay: Duration) -> Duration {
    (delay * 2).min(Duration::from_secs(30))
}

fn stop_requested(stop: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    *stop
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn wait_for_stop(stop: &Arc<(Mutex<bool>, Condvar)>, delay: Duration) -> bool {
    let (flag, changed) = &**stop;
    let stopped = flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *stopped {
        return true;
    }
    let (stopped, _) = changed
        .wait_timeout(stopped, delay)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *stopped
}

/// The last real default output seen, while Neutrafi's stream may not be
/// linked yet. Shared across backend instances, including the measurement one.
static LAST_OUTPUT: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Debug)]
pub struct LinuxBackend {
    mixer_seen: OnceLock<()>,
    format: FormatEnv,
    pactl: Arc<dyn PactlRunner>,
    ducker: Arc<Mutex<Ducker>>,
    usb: Arc<UsbVolumes>,
}

impl Default for LinuxBackend {
    fn default() -> Self {
        Self {
            mixer_seen: OnceLock::new(),
            format: FormatEnv::default(),
            pactl: Arc::new(SystemPactl),
            ducker: Arc::default(),
            usb: UsbVolumes::system(),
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
        self.sinks()?
            .into_iter()
            .find(|sink| sink.name == uid || pw_format::base_name(&sink.name) == uid)
            .ok_or_else(|| DeviceError::NotFound(uid.to_string()))
    }

    fn sink_inputs(&self) -> Result<Vec<SinkInput>, DeviceError> {
        parse_sink_inputs(&self.pactl.run(&["-f", "json", "list", "sink-inputs"])?)
    }

    fn app_inputs(&self, app: &str) -> Result<Vec<SinkInput>, DeviceError> {
        let inputs: Vec<SinkInput> = self
            .sink_inputs()?
            .into_iter()
            .filter(|input| {
                !input.is_self()
                    && !input.is_engine_output()
                    && input
                        .identifier()
                        .is_some_and(|identifier| identifier.eq_ignore_ascii_case(app))
            })
            .collect();
        if inputs.is_empty() {
            return Err(DeviceError::AppNotFound(app.to_string()));
        }
        Ok(inputs)
    }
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

impl DeviceBackend for LinuxBackend {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, DeviceError> {
        let sinks = self.sinks()?;
        let default = self.default_output_uid()?;
        // The rates an output offers come from `pw-dump`; the list still loads without it.
        let formats = self.pw_sinks().unwrap_or_default();
        Ok(sinks
            .into_iter()
            .map(|sink| {
                // A device that does not answer keeps the sound server's view.
                let own = self.usb.read(&sink);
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
        let sink = self.sink(uid)?;
        Ok(match self.usb.read(&sink)? {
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
        volume.path != "usb" || self.usb.knows_level(uid)
    }

    fn set_volume(&self, uid: &str, level: f32) -> Result<DeviceVolume, DeviceError> {
        if !level.is_finite() {
            return Err(DeviceError::Invalid(format!(
                "volume {level} is not a number"
            )));
        }
        let sink = self.sink(uid)?;
        // The sink's own volume stays as it is: the device would scale twice.
        if let Answer::Level(volume) = self.usb.write(&sink, level)? {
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
        ProcessAudioCapability {
            // The live engine pins an excluded app past Neutrafi.
            exclusions: true,
            ducking: true,
            ..ProcessAudioCapability::system_mixer(APP_MAX_PERCENT, MIXER_DETAIL)
        }
    }

    fn app_mixer(&self) -> Option<&dyn AppMixer> {
        self.process_capability()
            .system_mixer
            .then_some(self as &dyn AppMixer)
    }

    fn monitor(&self) -> Result<DeviceMonitor, DeviceError> {
        let pactl = Arc::clone(&self.pactl);
        let (started, first) = mpsc::channel();
        let (sender, receiver) = mpsc::channel();
        let (apps, apps_changed) = mpsc::channel();
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let thread_stop = Arc::clone(&stop);
        let thread_slot = Arc::clone(&child_slot);
        let reader = thread::Builder::new()
            .name("nf-devices-pactl".to_string())
            .spawn(move || {
                // Here and not in the caller: `pactl` ends with the thread that starts it.
                let mut lines = match first_subscriber(&*pactl, &thread_slot) {
                    Ok(lines) => Some(lines),
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let _ = started.send(Ok(()));
                let mut delay = Duration::from_secs(1);
                let mut disconnected = false;
                loop {
                    if let Some(reader) = lines.take() {
                        for line in reader.lines().map_while(Result::ok) {
                            if is_app_event(&line) {
                                let _ = apps.send(());
                            }
                            for event in parse_events(&line).into_iter().flatten() {
                                if sender.send(event).is_err() {
                                    disconnected = true;
                                    break;
                                }
                            }
                            if disconnected {
                                break;
                            }
                        }
                    }
                    if let Some(mut child) = lock_child(&thread_slot).take() {
                        let _ = child.wait();
                    }
                    if disconnected || stop_requested(&thread_stop) {
                        break;
                    }
                    if wait_for_stop(&thread_stop, delay) {
                        break;
                    }
                    match pactl.subscribe() {
                        Ok(mut child) => {
                            let stdout = child.stdout.take();
                            let mut alive = stdout.is_some();
                            if alive {
                                // A running server keeps `pactl subscribe` alive; one that
                                // refuses the connection exits at once.
                                thread::sleep(Duration::from_millis(100));
                                alive = matches!(child.try_wait(), Ok(None));
                            }
                            // Check and store under the slot lock: a stop that lands
                            // after the check still finds this child and kills it.
                            let mut slot = lock_child(&thread_slot);
                            if alive && !stop_requested(&thread_stop) {
                                *slot = Some(child);
                                drop(slot);
                                lines = stdout.map(BufReader::new);
                                let _ = apps.send(());
                                if sender.send(DeviceEvent::Devices).is_err() {
                                    break;
                                }
                                delay = Duration::from_secs(1);
                            } else {
                                drop(slot);
                                let _ = child.kill();
                                let _ = child.wait();
                                delay = next_backoff(delay);
                                // Check the stop flag before waiting again.
                                if stop_requested(&thread_stop) {
                                    break;
                                }
                            }
                        }
                        Err(_) => {
                            delay = next_backoff(delay);
                        }
                    }
                }
            })
            .map_err(|error| {
                DeviceError::Io(format!(
                    "could not start the `pactl subscribe` reader: {error}"
                ))
            })?;
        first.recv().unwrap_or_else(|_| {
            Err(DeviceError::Io(
                "the `pactl subscribe` reader ended at its start".to_string(),
            ))
        })?;
        Ok(DeviceMonitor::new(receiver, move || {
            {
                let (flag, changed) = &*stop;
                *flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
                changed.notify_all();
            }
            if let Some(mut child) = lock_child(&child_slot).take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = reader.join();
        })
        .with_apps(apps_changed))
    }
}

impl AppMixer for LinuxBackend {
    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError> {
        // A lowered app keeps playing lowered; the level comes back after.
        if self.set_lowered_level(app, percent.min(APP_MAX_PERCENT))? {
            return Ok(());
        }
        let inputs = self.app_inputs(app)?;
        let target = f64::from(percent.min(APP_MAX_PERCENT)) * VOLUME_NORM / 100.0;
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let values: Vec<String> = scaled_volumes_to(&input.channel_volumes(), target)
                .iter()
                .map(u32::to_string)
                .collect();
            let mut args = vec!["set-sink-input-volume".to_string(), input.index.to_string()];
            args.extend(values);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match self.pactl.run(&args) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }

    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError> {
        let inputs = self.app_inputs(app)?;
        let value = if muted { "1" } else { "0" };
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let index = input.index.to_string();
            match self.pactl.run(&["set-sink-input-mute", &index, value]) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }

    fn ducking(&self) -> Option<(&Mutex<Ducker>, &dyn DuckMixer)> {
        Some((&self.ducker, self))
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
#[path = "linux/tests/neutrafi.rs"]
mod neutrafi;

#[cfg(test)]
#[path = "linux/tests/process.rs"]
mod process;
