//! Linux live correction: the restore file, the start options, and the volume
//! bridge between the Neutrafi sink and the output device.
//!
//! The device keeps the level. The sink shows it, and a change made on the
//! sink (its own volume control, `pactl`) is written to the device. Device
//! levels use `pactl`'s scale: the sink's linear channel volume is the device
//! level cubed.
//!
//! A device's own control over USB or MIDI differs in two ways. At 0 it need
//! not silence the jack in use, so the sink never shows it as fully silent. And
//! Neutrafi does not listen for its knob, so a write reads the device first.
//!
//! Device reports must not fight a user dragging the sink. While a write is
//! queued or running, or a device read started before the last write finished,
//! the report is dropped. After the last write the sink settles on what the
//! device really took.

use crate::app_state::{LiveEqProcessor, LiveSession};
use crate::correction_commands::CorrectionRuntime;
use crate::{device_commands, volume_control, AppHandle, AppState};
use nf_audio_linux::{LinuxAudioSession, SessionOptions, SinkVolume};
use nf_devices::DeviceVolume;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tauri::{Emitter, Manager};

/// Where the engine keeps the output it replaced, so a crash can undo it.
const RESTORE_FILE: &str = "linux-audio-restore.json";
/// The Neutrafi sink is stereo (`[ FL FR ]`).
const SINK_CHANNELS: usize = 2;
/// The lowest level the sink shows for a device's own control. It still reads
/// as 0 %, and a silent sink would take away a headphone jack with its own level.
const QUIETEST_SHOWN: f32 = 1e-4;

/// Pure state of the two-way volume bridge. Tests drive it without audio.
#[derive(Clone, Debug, Default)]
struct VolumeBridge {
    /// What the device last took or reported.
    device: Option<SinkVolume>,
    /// What the sink currently shows.
    shown: Option<SinkVolume>,
    /// The newest value the user asked for on the sink, waiting for a write.
    requested: Option<SinkVolume>,
    /// The value the writer is currently applying to the device.
    writing: Option<SinkVolume>,
    /// What the sink showed when the queued request was made, if that is not
    /// the device's value: the value of the write that ran then.
    base: Option<SinkVolume>,
    /// True while the device write outcome is being shown on the sink.
    settling: bool,
    /// Bumped on every sink request and write completion, so a device read
    /// that started before a write cannot mirror its stale value back.
    revision: u64,
}

impl VolumeBridge {
    fn new(initial: Option<SinkVolume>) -> Self {
        Self {
            device: initial.clone(),
            shown: initial,
            ..Self::default()
        }
    }

    /// A change made on the sink. Returns whether the writer must be woken.
    fn sink_changed(&mut self, volume: SinkVolume) -> bool {
        if self.writing.is_none()
            && self.requested.is_none()
            && self
                .device
                .as_ref()
                .is_some_and(|device| device.same(&volume))
        {
            self.shown = Some(volume);
            return false;
        }
        self.requested = Some(volume.clone());
        self.shown = Some(volume);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// The next value to write to the device, if the writer is free.
    fn take_write(&mut self) -> Option<SinkVolume> {
        if self.writing.is_some() {
            return None;
        }
        let next = self.requested.take()?;
        self.writing = Some(next.clone());
        self.revision = self.revision.wrapping_add(1);
        Some(next)
    }

    /// The device level that a change on the sink is relative to.
    fn known_level(&self) -> Option<f32> {
        self.base
            .as_ref()
            .or(self.device.as_ref())
            .map(loudest_device_level)
    }

    /// A finished device write. `Ok(taken)` is what the device really took;
    /// `Err(())` means the device kept its previous value. Returns a value to
    /// show on the sink when the last write needs settling.
    fn write_finished(&mut self, result: Result<SinkVolume, ()>) -> Option<SinkVolume> {
        let asked = self.writing.take();
        self.base = asked.filter(|_| result.is_ok() && self.requested.is_some());
        self.settling = false;
        self.revision = self.revision.wrapping_add(1);
        match result {
            Ok(taken) => {
                self.device = Some(taken.clone());
                if self.requested.is_some() {
                    // A newer drag value is already queued; show neither the
                    // intermediate result nor an old device level.
                    return None;
                }
                self.shown = Some(taken.clone());
                self.settling = true;
                Some(taken)
            }
            Err(()) => {
                if self.requested.is_some() {
                    return None;
                }
                let device = self.device.clone()?;
                self.shown = Some(device.clone());
                self.settling = true;
                Some(device)
            }
        }
    }

    /// True while the settled value is still what the sink should show. A new
    /// drag during the settle keeps its own value on the sink.
    fn settle_still_wanted(&self, settled: &SinkVolume) -> bool {
        self.requested.is_none() && self.shown.as_ref().is_some_and(|shown| shown.same(settled))
    }

    /// The writer showed the settled value on the sink (or skipped it because
    /// a newer drag won). Device reports count again from here.
    fn settle_finished(&mut self) {
        self.settling = false;
    }

    /// Starts a device read when the bridge is idle. The returned ticket must
    /// be passed to [`Self::device_reported`] after the read.
    fn report_begin(&mut self) -> Option<u64> {
        if self.writing.is_some() || self.requested.is_some() || self.settling {
            return None;
        }
        Some(self.revision)
    }

    /// A device value read for `ticket`. Returns the value to mirror onto the
    /// sink, or `None` when it is stale, unchanged or from the wrong moment.
    fn device_reported(&mut self, volume: SinkVolume, ticket: u64) -> Option<SinkVolume> {
        if ticket != self.revision
            || self.writing.is_some()
            || self.requested.is_some()
            || self.settling
        {
            return None;
        }
        if self.shown.as_ref().is_some_and(|shown| shown.same(&volume)) {
            self.device = Some(volume);
            return None;
        }
        self.device = Some(volume.clone());
        self.shown = Some(volume.clone());
        Some(volume)
    }
}

/// Shared bridge state. Reads and writes only happen under this lock.
static BRIDGE: Mutex<VolumeBridge> = Mutex::new(VolumeBridge {
    device: None,
    shown: None,
    requested: None,
    writing: None,
    base: None,
    settling: false,
    revision: 0,
});

fn bridge() -> MutexGuard<'static, VolumeBridge> {
    BRIDGE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The device level (`pactl`'s 0..=1 scale) for a sink channel volume.
pub(crate) fn device_level(sink_channel: f32) -> f32 {
    sink_channel.clamp(0.0, 1.0).cbrt()
}

/// The sink's linear channel volume for a device level.
pub(crate) fn sink_channel(device_level: f32) -> f32 {
    device_level.clamp(0.0, 1.0).powi(3)
}

/// The sink volume that shows a device at `level`, muted or not.
pub(crate) fn sink_volume_for(level: f32, muted: bool) -> SinkVolume {
    SinkVolume {
        volumes: vec![sink_channel(level); SINK_CHANNELS],
        mute: muted,
    }
}

/// The loudest channel's device level: the one level the device takes.
fn loudest_device_level(volume: &SinkVolume) -> f32 {
    device_level(volume.volumes.iter().copied().fold(0.0_f32, f32::max))
}

/// The level the sink shows for the device's `volume`.
fn shown_level(volume: &DeviceVolume) -> f32 {
    match volume.path.as_str() {
        "usb" | "midi" => volume.level.max(QUIETEST_SHOWN),
        _ => volume.level,
    }
}

/// The level to write when the sink asks for `asked`. `known` is what the sink
/// showed before and `read` what the device says now. When the two differ, the
/// level was changed on the device, and only the user's change counts. A drag
/// to silence stays silence.
fn level_to_write(asked: f32, known: Option<f32>, read: Option<f32>) -> f32 {
    match (known, read) {
        (Some(known), Some(read)) if asked > 0.0 && (read - known).abs() > 0.01 => {
            (read + asked - known).clamp(0.0, 1.0)
        }
        _ => asked,
    }
}

/// The restore file in the app data folder.
pub(crate) fn restore_file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join(RESTORE_FILE))
        .map_err(|error| error.to_string())
}

/// Puts the default output back when a crash left the takeover behind. Runs
/// first at start, before anything else touches audio.
pub(crate) fn recover_after_crash(app: &AppHandle) {
    let path = match restore_file(app) {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!("Could not find the audio restore file: {error}");
            return;
        }
    };
    match nf_audio_linux::restore_after_crash(&path) {
        Ok(true) => tracing::info!("Restored the output that a crash had left Neutrafi on."),
        Ok(false) => {}
        Err(error) => tracing::warn!("Could not restore the output after a crash: {error:?}"),
    }
}

/// The device's volume and mute as the sink shows them, or `None` when no
/// output is in use.
fn device_sink_volume() -> Option<SinkVolume> {
    let backend = device_commands::service().backend();
    let uid = backend.default_output_uid().ok()??;
    let volume = backend.get_volume(&uid).ok()??;
    let muted = backend
        .get_mute(&uid)
        .ok()
        .flatten()
        .is_some_and(|mute| mute.muted);
    Some(sink_volume_for(shown_level(&volume), muted))
}

/// Starts the live session with the restore file, the device's volume and the
/// callback that carries the sink's own changes to the device.
pub(crate) fn start_session(
    app: &AppHandle,
    runtime: CorrectionRuntime,
) -> Result<LiveSession, String> {
    let initial = device_sink_volume();
    *bridge() = VolumeBridge::new(initial.clone());
    let callback_app = app.clone();
    let output_app = app.clone();
    let destination_app = app.clone();
    // Those of a group that plays, such as after a sound server restart.
    let destinations = device_commands::group_destinations(runtime.stage.sample_rate());
    let options = SessionOptions {
        restore_file: restore_file(app)?,
        initial_volume: initial,
        on_sink_volume: Some(Box::new(move |volume| {
            from_sink(&callback_app, volume);
        })),
        // Called between two outputs, while nothing plays.
        on_output: Some(Box::new(move |output| {
            crate::correction_commands::output_starts(&output_app, output);
            prepare_output(&output_app, output.to_string());
        })),
        excluded_apps: excluded_apps(app),
        destinations,
        on_destination: Some(Box::new(move |output| {
            prepare_output(&destination_app, output.to_string());
        })),
    };
    let processor = device_commands::first_destination(LiveEqProcessor::new(runtime));
    match LinuxAudioSession::start(Box::new(processor), options) {
        Ok(session) => {
            // One that changed while the session started.
            nf_audio_linux::set_excluded_apps(excluded_apps(app));
            Ok(session)
        }
        Err(error) => {
            session_ended();
            release_outputs();
            tracing::warn!("Could not start the audio: {error:?}");
            Err(error.to_string())
        }
    }
}

/// The apps that keep their original sound.
fn excluded_apps(app: &AppHandle) -> Vec<String> {
    device_commands::excluded_identifiers(&crate::config::manager(app).config().apps)
}

/// Lets the device give the output what it needs of its own, such as the iD14's
/// headphones their own signal. On another thread: the caller is the engine.
fn prepare_output(app: &AppHandle, output: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(error) = device_commands::service().backend().output_starts(&output) {
            tracing::warn!("Could not prepare the output: {error}");
            // Details says why.
            if let Err(error) = app.emit(device_commands::DEVICE_EVENT, ()) {
                tracing::warn!("device event emit failed: {error}");
            }
        }
    });
}

/// Puts back what [`prepare_output`] changed, when Neutrafi stops or quits. Not
/// for a restart or a measurement, which play on the same output again.
pub(crate) fn release_outputs() {
    if let Err(error) = device_commands::service().backend().release_outputs() {
        tracing::warn!("Could not put the output back as it was: {error}");
    }
}

/// Forgets the bridge when the session ends, so the next start begins from
/// what the device says.
pub(crate) fn session_ended() {
    *bridge() = VolumeBridge::default();
}

/// A change the user made on the Neutrafi sink: write it to the device once.
/// Runs on the engine's thread, so it only queues the write.
fn from_sink(app: &AppHandle, volume: SinkVolume) {
    if !bridge().sink_changed(volume) {
        return;
    }
    let Some(sender) = writer() else {
        // A plain `let`, so the bridge lock is free again: settling takes it.
        let settled = bridge().write_finished(Err(()));
        if let Some(settled) = settled {
            settle_on_sink(app, settled);
        }
        return;
    };
    sender.send(app.clone()).ok();
}

/// The device volume follows the sink through one writer thread. It keeps only
/// the newest value, so a drag of the sink slider does not queue up `pactl`.
fn writer() -> Option<&'static Sender<AppHandle>> {
    static WRITER: OnceLock<Option<Sender<AppHandle>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<AppHandle>();
            let spawned = std::thread::Builder::new()
                .name("neutrafi-sink-volume".into())
                .spawn(move || {
                    while let Ok(mut app) = receiver.recv() {
                        while let Ok(newer) = receiver.try_recv() {
                            app = newer;
                        }
                        loop {
                            let Some(volume) = bridge().take_write() else {
                                break;
                            };
                            let outcome = write_device(&app, &volume);
                            let settled = bridge().write_finished(outcome);
                            if let Some(volume) = settled {
                                settle_on_sink(&app, volume);
                            }
                        }
                    }
                });
            match spawned {
                Ok(_) => Some(sender),
                Err(error) => {
                    tracing::warn!("Could not start the sink volume writer: {error}");
                    None
                }
            }
        })
        .as_ref()
}

/// Sets the device's level and mute from the sink's, then shows the result.
fn write_device(app: &AppHandle, volume: &SinkVolume) -> Result<SinkVolume, ()> {
    let backend = device_commands::service().backend();
    let Ok(Some(uid)) = backend.default_output_uid() else {
        return Err(());
    };
    let known = bridge().known_level();
    let read = backend.get_volume(&uid).ok().flatten();
    let level = level_to_write(
        loudest_device_level(volume),
        known,
        read.map(|volume| volume.level),
    );
    let level = match backend.set_volume(&uid, level) {
        Ok(taken) => shown_level(&taken),
        Err(error) => {
            tracing::warn!("Could not set the output volume: {error}");
            return Err(());
        }
    };
    let muted = match backend.set_mute(&uid, volume.mute) {
        Ok(taken) => taken.muted,
        Err(error) => {
            tracing::warn!("Could not set the output mute: {error}");
            backend
                .get_mute(&uid)
                .ok()
                .flatten()
                .map_or(volume.mute, |mute| mute.muted)
        }
    };
    volume_control::emit_current(app, None);
    Ok(sink_volume_for(level, muted))
}

/// Shows the settled device value on the sink unless a newer drag replaced it.
fn settle_on_sink(app: &AppHandle, volume: SinkVolume) {
    let wanted = bridge().settle_still_wanted(&volume);
    if wanted {
        show_on_sink(app, volume);
    }
    bridge().settle_finished();
}

/// Shows a volume on the Neutrafi sink if a live session is running.
fn show_on_sink(app: &AppHandle, volume: SinkVolume) {
    let state = app.state::<AppState>();
    let Ok(live) = state.live.lock() else {
        return;
    };
    if let Some(session) = live.as_ref() {
        session.set_sink_volume(volume);
    }
}

/// Shows the device's volume on the Neutrafi sink when it changed. Called on
/// every device event; a change the sink made itself is dropped while its
/// write runs or when the device read raced a write.
pub(crate) fn mirror_device(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.live.lock().is_ok_and(|live| live.is_some()) {
        return;
    }
    let Some(ticket) = bridge().report_begin() else {
        return;
    };
    let Some(volume) = device_sink_volume() else {
        return;
    };
    let Ok(live) = state.live.lock() else {
        return;
    };
    let Some(session) = live.as_ref() else {
        return;
    };
    if let Some(volume) = bridge().device_reported(volume, ticket) {
        session.set_sink_volume(volume);
    }
}

#[cfg(test)]
mod tests;
