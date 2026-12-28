//! Temporary Emulation stage: control side and Tauri commands.
//!
//! The Emulation tab's listening overrides (mono, solo, a level offset and a
//! playback-device emulation) play in their own stage after EQ and before
//! the limiter (`nf_live::EmulationStage`):
//!
//! ```text
//! emulation_get    -> current override and whether a live session plays it
//! emulation_set    -> validate, compile off the audio thread, publish
//! emulation_clear  -> back to the plain path
//! ```
//!
//! Overrides are never saved. They live only in memory and start empty on
//! every launch. They end when the live session stops
//! (`CorrectionControl::clear_session`), when the main window closes and when
//! the default output changes ([`end`]); the UI also clears them when the
//! Emulation tab or one of its screens closes. Every change emits `emulation://changed`.
//!
//! The hand-off mirrors the EQ stage: the control thread builds a complete
//! `EqEngine` for the emulation and publishes it with the mix matrix and gain
//! as one [`EmulationPacket`] through the lock-free triple buffer. The audio side
//! swaps it in without allocating; the engine it swaps out is dropped here.

use crate::{AppState, CommandError};
use nf_apo::ApoError;
use nf_correction::{triple_buffer, Consumer, Producer};
use nf_eq::{FilterKind, GlobalEq, ParametricBand};
use nf_live::{db_to_gain, emulation_packet, fit_emulation, EmulationParams};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Listener, Manager, State, Window, WindowEvent};

pub use nf_live::EmulationPacket;

/// Tauri event emitted after every Emulation change.
pub const EMULATION_EVENT: &str = "emulation://changed";
/// Tauri event emitted when an override ends outside the Emulation tab, so the
/// tab returns to its overview instead of showing an emulation that no longer plays.
pub const EMULATION_ENDED_EVENT: &str = "emulation://ended";
/// Same name as `device_commands::DEVICE_EVENT`.
const DEVICE_EVENT: &str = "device://changed";

/// Quietest level offset the Emulation stage accepts, in dB.
pub const MIN_EMULATION_OFFSET_DB: f32 = -40.0;
/// Loudest level offset, in dB. Any boost is bounded by the limiter.
pub const MAX_EMULATION_OFFSET_DB: f32 = 6.0;
/// A filter list is a few lines; anything bigger is not one.
const MAX_FILE_BYTES: usize = 64 * 1024;
const FALLBACK_RATE: u32 = 48_000;

/// Channel routing of the Emulation stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EmulationMix {
    #[default]
    Stereo,
    /// (L + R) / 2 on both channels.
    Mono,
    /// Left channel only, right silent.
    Left,
    /// Right channel only, left silent.
    Right,
}

/// The playback system to emulate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EmulationDevice {
    /// One of [`BUILT_IN_DEVICES`], by id.
    BuiltIn { id: String },
    /// Equalizer APO filter text the user chose. Kept only in memory.
    File { name: String, text: String },
}

/// The override the Emulation tab asks for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmulationSettings {
    #[serde(default)]
    pub mix: EmulationMix,
    /// Level offset in dB, [`MIN_EMULATION_OFFSET_DB`]..=[`MAX_EMULATION_OFFSET_DB`].
    #[serde(default)]
    pub offset_db: f32,
    #[serde(default)]
    pub device: Option<EmulationDevice>,
}

impl EmulationSettings {
    /// True when the override changes what is heard.
    pub fn is_active(&self) -> bool {
        self.mix != EmulationMix::Stereo || self.offset_db != 0.0 || self.device.is_some()
    }
}

/// UI view of the Emulation stage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmulationSnapshot {
    pub settings: EmulationSettings,
    pub active: bool,
    /// True while a live session plays the Emulation stage.
    pub live: bool,
    /// Automatic level match applied to the emulation, in dB (0 without one).
    pub match_db: f32,
}

/// A Neutrafi-authored parametric approximation of a playback system. These
/// are generic shapes written for this product, not measurements of any
/// device.
pub struct BuiltInDevice {
    pub id: &'static str,
    /// Stereo width: 1 keeps the image, 0 is mono.
    pub width: f32,
    /// `(kind, frequency Hz, gain dB, Q)`.
    pub bands: &'static [(FilterKind, f32, f32, f32)],
}

use FilterKind::{HighPass as HP, HighShelf as HS, LowPass as LP, LowShelf as LS, Peaking as PK};

/// Ids match `TRANSLATION_DEVICES` in `ui/src/lib/emulation.ts`.
pub const BUILT_IN_DEVICES: [BuiltInDevice; 7] = [
    BuiltInDevice {
        id: "laptop",
        width: 1.0,
        bands: &[
            (HP, 180.0, 0.0, 0.71),
            (PK, 2_500.0, 3.0, 1.2),
            (HS, 9_000.0, -4.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "phone",
        width: 0.1,
        bands: &[
            (HP, 450.0, 0.0, 0.71),
            (HP, 500.0, 0.0, 1.0),
            (PK, 2_000.0, 4.0, 1.0),
            (LP, 8_000.0, 0.0, 0.71),
            (LP, 7_000.0, 0.0, 1.0),
        ],
    },
    BuiltInDevice {
        id: "earbuds",
        width: 1.0,
        bands: &[
            (LS, 90.0, 4.0, 0.71),
            (PK, 3_200.0, 5.0, 1.2),
            (HS, 10_000.0, -3.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "car",
        width: 1.0,
        bands: &[
            (PK, 80.0, 6.0, 0.9),
            (PK, 250.0, -3.0, 1.2),
            (PK, 3_000.0, 2.0, 1.0),
            (HS, 8_000.0, -4.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "club",
        width: 1.0,
        bands: &[
            (HP, 28.0, 0.0, 0.71),
            (LS, 70.0, 8.0, 0.6),
            (PK, 400.0, -3.0, 0.9),
            (HS, 8_000.0, -4.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "tv",
        width: 0.4,
        bands: &[
            (HP, 120.0, 0.0, 0.71),
            (PK, 400.0, -2.0, 1.0),
            (PK, 3_000.0, 3.0, 1.0),
            (LP, 14_000.0, 0.0, 0.71),
        ],
    },
    BuiltInDevice {
        id: "cube",
        width: 1.0,
        bands: &[
            (HP, 150.0, 0.0, 0.71),
            (HP, 180.0, 0.0, 1.0),
            (PK, 1_200.0, 4.0, 0.8),
            (LP, 6_000.0, 0.0, 0.71),
            (LP, 7_000.0, 0.0, 1.0),
        ],
    },
];

impl BuiltInDevice {
    fn curve(&self) -> GlobalEq {
        let mut eq = GlobalEq::default();
        eq.parametric.bands = self
            .bands
            .iter()
            .map(|&(kind, frequency_hz, gain_db, q)| ParametricBand {
                kind,
                frequency_hz,
                gain_db,
                q,
                ..ParametricBand::default()
            })
            .collect();
        eq
    }
}

/// Everything the audio thread needs, compiled from [`EmulationSettings`].
#[derive(Clone, Debug, PartialEq)]
struct Compiled {
    /// The device curve as defined, before the level match. The live chain
    /// params carry this, so each side fits it at its own rate.
    source: Option<GlobalEq>,
    /// Emulation curve with its headroom preamp, built into an engine per publish.
    curve: Option<GlobalEq>,
    rate: u32,
    matrix: [f32; 4],
    /// The user's level offset, linear.
    gain: f32,
    /// Level match and headroom of the emulation, linear.
    make_up: f32,
    match_db: f32,
}

impl Default for Compiled {
    fn default() -> Self {
        Self {
            source: None,
            curve: None,
            rate: 0,
            matrix: EmulationPacket::IDENTITY,
            gain: 1.0,
            make_up: 1.0,
            match_db: 0.0,
        }
    }
}

fn file_error(error: ApoError) -> CommandError {
    match error {
        ApoError::Line { line, message } => CommandError {
            code: "emulation.file".to_string(),
            message,
            line: Some(line),
        },
        other => CommandError::new("emulation.file", other.to_string()),
    }
}

fn compile(settings: &EmulationSettings, rate: u32) -> Result<Compiled, CommandError> {
    let offset_db = settings.offset_db;
    if !offset_db.is_finite()
        || !(MIN_EMULATION_OFFSET_DB..=MAX_EMULATION_OFFSET_DB).contains(&offset_db)
    {
        return Err(CommandError::new(
            "emulation.offset",
            format!(
                "The level offset must be between {MIN_EMULATION_OFFSET_DB} and +{MAX_EMULATION_OFFSET_DB} dB."
            ),
        ));
    }
    let (curve, width) = match &settings.device {
        None => (None, 1.0),
        Some(EmulationDevice::BuiltIn { id }) => {
            let device = BUILT_IN_DEVICES
                .iter()
                .find(|device| device.id == id)
                .ok_or_else(|| {
                    CommandError::new("emulation.device", format!("Unknown device `{id}`."))
                })?;
            (Some(device.curve()), device.width)
        }
        Some(EmulationDevice::File { text, .. }) => {
            if text.len() > MAX_FILE_BYTES {
                return Err(CommandError::new(
                    "emulation.file",
                    "That file is too large for an Equalizer APO filter list.",
                ));
            }
            (Some(nf_apo::parse(text).map_err(file_error)?), 1.0)
        }
    };
    let matrix = match settings.mix {
        EmulationMix::Stereo => {
            let (same, other) = ((1.0 + width) / 2.0, (1.0 - width) / 2.0);
            [same, other, other, same]
        }
        EmulationMix::Mono => [0.5; 4],
        EmulationMix::Left => [1.0, 0.0, 0.0, 0.0],
        EmulationMix::Right => [0.0, 0.0, 0.0, 1.0],
    };
    let source = curve.clone();
    let mut make_up = 1.0;
    let mut match_db = 0.0;
    let curve = match curve {
        None => None,
        Some(eq) => {
            let fit = fit_emulation(eq, rate)
                .map_err(|error| CommandError::new("emulation.device", error.to_string()))?;
            match_db = fit.match_db;
            make_up = db_to_gain(fit.gain_db);
            Some(fit.curve)
        }
    };
    Ok(Compiled {
        source,
        curve,
        rate,
        matrix,
        gain: db_to_gain(offset_db),
        make_up,
        match_db,
    })
}

/// Control-thread state of the Emulation stage, owned by `CorrectionControl` so
/// it shares the live session's lifetime.
#[derive(Default)]
pub struct EmulationControl {
    settings: EmulationSettings,
    compiled: Compiled,
    seq: u64,
    /// Rate the session was prepared at; the live rate wins once known.
    session_rate: u32,
    live_rate: Option<Arc<AtomicU32>>,
    producer: Option<Producer<EmulationPacket>>,
}

impl EmulationControl {
    pub fn snapshot(&self) -> EmulationSnapshot {
        EmulationSnapshot {
            settings: self.settings.clone(),
            active: self.settings.is_active(),
            live: self.producer.is_some(),
            match_db: self.compiled.match_db,
        }
    }

    /// The override as plain params for the live chain; none while idle.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn live_params(&self) -> Option<EmulationParams> {
        self.settings.is_active().then(|| EmulationParams {
            curve: self.compiled.source.clone(),
            matrix: self.compiled.matrix,
            offset_db: self.settings.offset_db,
        })
    }

    /// Validate, compile and publish a new override. On error nothing changes.
    pub fn set(&mut self, settings: EmulationSettings) -> Result<EmulationSnapshot, CommandError> {
        let compiled = compile(&settings, self.rate())?;
        self.adopt(settings, compiled);
        self.publish();
        Ok(self.snapshot())
    }

    /// Back to the plain path.
    pub fn clear(&mut self) -> EmulationSnapshot {
        self.adopt(EmulationSettings::default(), Compiled::default());
        self.publish();
        self.snapshot()
    }

    /// Clear an active override; `None` when nothing was changed.
    pub fn end(&mut self) -> Option<EmulationSnapshot> {
        self.settings.is_active().then(|| self.clear())
    }

    /// Attach to a new live session and return its audio-thread side. An
    /// override set while stopped is compiled at the session rate.
    // Live sessions call this; the unit tests drive it on every platform.
    pub fn attach(
        &mut self,
        sample_rate: u32,
        live_rate: Arc<AtomicU32>,
    ) -> Consumer<EmulationPacket> {
        self.session_rate = sample_rate;
        self.live_rate = Some(live_rate);
        match compile(&self.settings, sample_rate) {
            Ok(compiled) => self.adopt(self.settings.clone(), compiled),
            Err(_) => self.adopt(EmulationSettings::default(), Compiled::default()),
        }
        let (producer, consumer) = triple_buffer(self.packet());
        self.producer = Some(producer);
        consumer
    }

    /// The session stopped: the override ends with it.
    // Live sessions call this; the unit tests drive it on every platform.
    pub fn detach(&mut self) {
        self.producer = None;
        self.live_rate = None;
        self.adopt(EmulationSettings::default(), Compiled::default());
    }

    fn rate(&self) -> u32 {
        let live = self
            .live_rate
            .as_ref()
            .map_or(0, |rate| rate.load(Ordering::Acquire));
        [live, self.session_rate, FALLBACK_RATE]
            .into_iter()
            .find(|rate| *rate != 0)
            .unwrap_or(FALLBACK_RATE)
    }

    /// Store a compiled override. Only a new emulation bumps `seq`, so an
    /// offset drag never makes the audio thread fade the filters out and in.
    fn adopt(&mut self, settings: EmulationSettings, compiled: Compiled) {
        if compiled.curve != self.compiled.curve || compiled.rate != self.compiled.rate {
            self.seq += 1;
        }
        self.settings = settings;
        self.compiled = compiled;
    }

    fn packet(&self) -> EmulationPacket {
        emulation_packet(
            self.seq,
            self.compiled.curve.as_ref(),
            self.compiled.rate,
            self.compiled.matrix,
            self.compiled.gain,
            self.compiled.make_up,
        )
    }

    /// Hand the current packet to the audio thread. Every packet carries its
    /// engine, so the newest slot is always complete; the value handed back is
    /// an engine the audio thread retired, dropped here.
    fn publish(&mut self) {
        if self.producer.is_none() {
            return;
        }
        let packet = self.packet();
        if let Some(producer) = self.producer.as_mut() {
            drop(producer.write(packet));
        }
    }
}

fn with_emulation<T>(
    state: &State<'_, AppState>,
    action: impl FnOnce(&mut EmulationControl) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    let mut control = state
        .correction
        .lock()
        .map_err(|_| CommandError::internal("correction state lock poisoned"))?;
    let result = action(&mut control.emulation);
    control.publish_live_params();
    result
}

#[tauri::command]
pub fn emulation_get(state: State<'_, AppState>) -> Result<EmulationSnapshot, CommandError> {
    with_emulation(&state, |emulation| Ok(emulation.snapshot()))
}

#[tauri::command]
pub fn emulation_set(
    settings: EmulationSettings,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<EmulationSnapshot, CommandError> {
    let snapshot = with_emulation(&state, |emulation| emulation.set(settings))?;
    let _ = app.emit(EMULATION_EVENT, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub fn emulation_clear(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<EmulationSnapshot, CommandError> {
    let snapshot = with_emulation(&state, |emulation| Ok(emulation.clear()))?;
    let _ = app.emit(EMULATION_EVENT, &snapshot);
    Ok(snapshot)
}

/// End any override from outside the Emulation tab (window closed, output
/// switched), so the user is never left hearing an emulation.
pub fn end(app: &AppHandle) {
    let state = app.state::<AppState>();
    // A poisoned lock still clears: hearing an emulation is the worse outcome.
    let mut control = state
        .correction
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let Some(snapshot) = control.emulation.end() else {
        return;
    };
    control.publish_live_params();
    drop(control);
    let _ = app.emit(EMULATION_EVENT, &snapshot);
    let _ = app.emit(EMULATION_ENDED_EVENT, ());
}

/// Closing the main window (it hides to the tray) ends the override.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == "main" && matches!(event, WindowEvent::CloseRequested { .. }) {
        end(window.app_handle());
    }
}

/// End the override whenever the default output changes, from the app or
/// from the system.
pub fn watch_output(app: &AppHandle) {
    if let Err(error) = crate::device_commands::devices_watch_start(app.clone()) {
        tracing::warn!("Emulation cannot follow output changes: {}", error.message);
    }
    let last = Mutex::new(default_output());
    let handle = app.clone();
    // The output is compared on every device event: the watcher coalesces a
    // burst into its last kind, so a `defaultOutput` can hide behind `devices`.
    app.listen_any(DEVICE_EVENT, move |_| {
        if output_switched(&last, default_output()) {
            end(&handle);
        }
    });
}

/// A read error counts as no output, so it ends the override (the safe side).
fn default_output() -> Option<String> {
    crate::device_commands::service()
        .backend()
        .default_output_uid()
        .ok()
        .flatten()
}

/// Remember `now` and report whether it differs from the last output seen.
fn output_switched(last: &Mutex<Option<String>>, now: Option<String>) -> bool {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    if *last == now {
        return false;
    }
    *last = now;
    true
}

#[cfg(test)]
mod tests;
