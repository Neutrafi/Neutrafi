//! Auto-ducking through the system mixer: while a call app talks, the other
//! apps are turned down, and turned back to the level the user gave them.
//!
//! Pure but for one restore file: a clock and the peaks come in, volumes go out
//! through [`DuckMixer`]. macOS ducks in its own mix with the same constants.
//!
//! The mixer remembers an app's volume, also a lowered one. So the user's own
//! level is written to the file before the first change, and kept there until
//! it is back on a stream of the app, also over a crash and a restart.

use crate::types::{DeviceError, Heard};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

/// Peak above which a call app counts as speaking (about -34 dBFS).
pub const TALK_THRESHOLD: f32 = 0.02;
pub const DUCK_ATTACK_SECONDS: f32 = 0.040;
pub const DUCK_RELEASE_SECONDS: f32 = 0.400;
/// Keeps the duck engaged across the short gaps between words.
pub const DUCK_HOLD_SECONDS: f32 = 0.300;

/// The longest step of the fade, also after a long quiet time.
const MAX_STEP: f32 = 0.050;
/// A volume is written again when it moved this far on a slider's scale, so a
/// fade does not flood the mixer.
const WRITE_STEP: f32 = 0.03;
/// A new stream can reach the meter before the mixer lists it: look again.
const RELIST: Duration = Duration::from_millis(250);

/// One stream as the mixer has it.
#[derive(Clone, Debug, PartialEq)]
pub struct DuckStream {
    pub id: String,
    pub app: String,
    /// Linear amplitude of each channel.
    pub volume: Vec<f32>,
}

/// The system mixer, as far as ducking needs it. Event sounds are not listed.
pub trait DuckMixer {
    fn streams(&self) -> Result<Vec<DuckStream>, DeviceError>;
    fn set_volume(&self, id: &str, volume: &[f32]) -> Result<(), DeviceError>;
}

/// What the user chose. Names of apps in any case.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DuckSettings {
    pub enabled: bool,
    /// The gain of the other apps while a call app talks, 0 to 1.
    pub level: f32,
    pub call_apps: Vec<String>,
    /// Apps that keep their original sound: never ducked.
    pub excluded: Vec<String>,
}

#[derive(Debug)]
struct Held {
    app: String,
    /// The user's volume.
    own: Vec<f32>,
    /// The volume that the mixer has from the last tick.
    written: Vec<f32>,
}

#[derive(Debug)]
pub struct Ducker {
    settings: DuckSettings,
    call_apps: BTreeSet<String>,
    excluded: BTreeSet<String>,
    gain: f32,
    /// The fade goes up now.
    rising: bool,
    hold_until: Duration,
    last_tick: Duration,
    /// Streams that are lowered, by their id.
    held: BTreeMap<String, Held>,
    /// Apps without a stream whose remembered volume may be a lowered one.
    pending: BTreeMap<String, Vec<f32>>,
    file: Option<PathBuf>,
    heard: BTreeSet<String>,
    relist_at: Option<Duration>,
    look: bool,
}

impl Default for Ducker {
    fn default() -> Self {
        Self {
            settings: DuckSettings::default(),
            call_apps: BTreeSet::new(),
            excluded: BTreeSet::new(),
            gain: 1.0,
            rising: false,
            hold_until: Duration::ZERO,
            last_tick: Duration::ZERO,
            held: BTreeMap::new(),
            pending: BTreeMap::new(),
            file: None,
            heard: BTreeSet::new(),
            relist_at: None,
            look: false,
        }
    }
}

fn lower(names: &[String]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_lowercase()).collect()
}

fn loudest(volume: &[f32]) -> f32 {
    volume.iter().copied().fold(0.0, f32::max)
}

/// The largest move of a channel on a slider's scale, which is cubic.
fn distance(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 1.0;
    }
    a.iter()
        .zip(b)
        .map(|(a, b)| (a.max(0.0).cbrt() - b.max(0.0).cbrt()).abs())
        .fold(0.0, f32::max)
}

fn same(a: &[f32], b: &[f32]) -> bool {
    distance(a, b) < 0.002
}

impl Ducker {
    /// Uses `file` to restore levels, and takes over what a run that ended
    /// without restoring them left in it.
    pub fn open(&mut self, file: PathBuf) {
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        self.pending = saved.unwrap_or_default();
        self.file = Some(file);
        self.look = true;
    }

    pub fn configure(&mut self, settings: DuckSettings) {
        if settings == self.settings {
            return;
        }
        self.call_apps = lower(&settings.call_apps);
        self.excluded = lower(&settings.excluded);
        self.settings = settings;
        self.look = true;
    }

    /// Whether there is anything to do: ducking is on and has a call app, or a
    /// level still has to come back.
    pub fn active(&self) -> bool {
        self.wanted() || !self.held.is_empty() || !self.pending.is_empty()
    }

    /// Whether some app plays at a lowered level now.
    pub fn lowered(&self) -> bool {
        !self.held.is_empty()
    }

    fn wanted(&self) -> bool {
        self.settings.enabled && !self.call_apps.is_empty()
    }

    /// The level the user gave `app`, while the mixer may have a lowered one.
    pub fn own_level(&self, app: &str) -> Option<f32> {
        let app = app.to_lowercase();
        let held = self.held.values().filter(|held| held.app == app);
        held.map(|held| loudest(&held.own))
            .reduce(f32::max)
            .or_else(|| self.pending.get(&app).map(|own| loudest(own)))
    }

    /// The user set the level of a lowered app: that is the one that comes
    /// back, and it plays lowered until then. False when `app` is not lowered,
    /// for the caller to write the level itself.
    pub fn set_level(
        &mut self,
        mixer: &dyn DuckMixer,
        app: &str,
        level: f32,
    ) -> Result<bool, DeviceError> {
        let app = app.to_lowercase();
        let had_pending = self.pending.remove(&app).is_some();
        let gain = self.gain;
        let mut lowered = false;
        for held in self.held.values_mut().filter(|held| held.app == app) {
            let peak = loudest(&held.own);
            for own in &mut held.own {
                // The balance of the channels stays.
                *own = if peak > 0.0 {
                    *own * level / peak
                } else {
                    level
                };
            }
            lowered = true;
        }
        if lowered || had_pending {
            self.save()?;
        }
        for (id, held) in self.held.iter_mut().filter(|(_, held)| held.app == app) {
            let want: Vec<f32> = held.own.iter().map(|own| own * gain).collect();
            mixer.set_volume(id, &want)?;
            held.written = want;
        }
        Ok(lowered)
    }

    /// Follows the peaks for one step of the fade. `now` counts from any fixed
    /// moment.
    pub fn tick(&mut self, mixer: &dyn DuckMixer, heard: &[Heard], now: Duration) {
        let before = self.gain;
        self.fade(heard, now);
        let ids: BTreeSet<String> = heard.iter().map(|heard| heard.id.clone()).collect();
        let changed = ids != self.heard;
        if changed {
            self.heard = ids;
            self.relist_at = Some(now + RELIST);
        }
        let again = self.relist_at.is_some_and(|at| now >= at);
        if again {
            self.relist_at = None;
        }
        // The way up starts from what the mixer has: the user may have set a
        // level there while the apps were low.
        let turns = self.gain > before && !self.rising;
        self.rising = self.gain > before;
        let ducked = self.gain < 1.0;
        let news = changed || again || self.look;
        let list = (ducked && (news || turns || before >= 1.0))
            || (!self.pending.is_empty() && news)
            || (!ducked && !self.held.is_empty());
        if list {
            self.follow(mixer);
        } else if ducked {
            self.write(mixer);
        }
    }

    /// Puts every level back at once, for a quit. A level of an app without a
    /// stream stays in the file.
    pub fn release(&mut self, mixer: &dyn DuckMixer) {
        self.settings.enabled = false;
        self.gain = 1.0;
        self.hold_until = Duration::ZERO;
        if self.active() {
            self.follow(mixer);
        }
    }

    fn fade(&mut self, heard: &[Heard], now: Duration) {
        let step = now.saturating_sub(self.last_tick).as_secs_f32();
        self.last_tick = now;
        let talking = heard.iter().any(|heard| {
            heard.peak > TALK_THRESHOLD && self.call_apps.contains(&heard.app.to_lowercase())
        });
        if talking && self.wanted() {
            self.hold_until = now + Duration::from_secs_f32(DUCK_HOLD_SECONDS);
        }
        let target = if self.wanted() && now < self.hold_until {
            self.settings.level.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let tau = if target < self.gain {
            DUCK_ATTACK_SECONDS
        } else {
            DUCK_RELEASE_SECONDS
        };
        self.gain += (target - self.gain) * (1.0 - (-step.min(MAX_STEP) / tau).exp());
        if (target - self.gain).abs() < 0.01 {
            self.gain = target;
        }
    }

    fn duckable(&self, app: &str) -> bool {
        !self.call_apps.contains(app) && !self.excluded.contains(app)
    }

    /// Reads the mixer and matches what is held to it.
    fn follow(&mut self, mixer: &dyn DuckMixer) {
        let streams = match mixer.streams() {
            Ok(streams) => streams,
            Err(error) => {
                tracing::debug!("ducking: {error}");
                return;
            }
        };
        self.look = false;
        let ids: BTreeSet<&str> = streams.iter().map(|stream| stream.id.as_str()).collect();
        // A stream that ended takes its volume into the mixer's memory.
        let mut ended = Vec::new();
        self.held.retain(|id, held| {
            let there = ids.contains(id.as_str());
            if !there && !same(&held.own, &held.written) {
                ended.push((held.app.clone(), held.own.clone()));
            }
            there
        });
        self.pending.extend(ended);
        for stream in &streams {
            if stream.volume.is_empty() {
                continue;
            }
            let app = stream.app.to_lowercase();
            if let Some(held) = self.held.get_mut(&stream.id).filter(|held| held.app == app) {
                // Another mixer changed it: that is the user's level now.
                if !same(&stream.volume, &held.written) {
                    held.own.clone_from(&stream.volume);
                    held.written.clone_from(&stream.volume);
                }
                continue;
            }
            // A new stream of an app may start with a remembered, lowered
            // volume: the user's level is what we know of the app.
            let known = self.held.values().find(|held| held.app == app);
            let own = known
                .map(|held| held.own.clone())
                .or_else(|| self.pending.get(&app).cloned())
                .or_else(|| {
                    (self.gain < 1.0 && self.duckable(&app)).then(|| stream.volume.clone())
                });
            let Some(mut own) = own else { continue };
            if own.len() != stream.volume.len() {
                own = vec![loudest(&own); stream.volume.len()];
            }
            let written = stream.volume.clone();
            self.held
                .insert(stream.id.clone(), Held { app, own, written });
        }
        let held = &self.held;
        self.pending
            .retain(|app, _| !held.values().any(|held| held.app == *app));
        self.write(mixer);
    }

    /// Writes the step that the fade is at. The file comes first: without it no
    /// level is lowered, and what is low already comes back.
    fn write(&mut self, mixer: &dyn DuckMixer) {
        let saved = self.save();
        if let Err(error) = &saved {
            tracing::warn!("ducking: {error}");
        }
        let gain = self.gain;
        let level = self.settings.level.clamp(0.0, 1.0);
        let mut done = Vec::new();
        for (id, held) in &mut self.held {
            let duck = saved.is_ok()
                && gain < 1.0
                && !self.call_apps.contains(&held.app)
                && !self.excluded.contains(&held.app);
            let factor = if duck { gain } else { 1.0 };
            let want: Vec<f32> = held.own.iter().map(|own| own * factor).collect();
            let arrived = !duck || gain == level;
            if !same(&want, &held.written)
                && (arrived || distance(&want, &held.written) >= WRITE_STEP)
            {
                match mixer.set_volume(id, &want) {
                    Ok(()) => held.written.clone_from(&want),
                    Err(error) => tracing::debug!("ducking: {error}"),
                }
            }
            if !duck && same(&held.written, &held.own) {
                done.push(id.clone());
            }
        }
        if !done.is_empty() {
            self.held.retain(|id, _| !done.contains(id));
            if let Err(error) = self.save() {
                tracing::warn!("ducking: {error}");
            }
        }
    }

    /// The restore file holds the user's level of every app that is not at it.
    fn save(&self) -> Result<(), DeviceError> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let mut saved: BTreeMap<&str, &[f32]> = self
            .pending
            .iter()
            .map(|(app, own)| (app.as_str(), own.as_slice()))
            .collect();
        saved.extend(
            self.held
                .values()
                .map(|held| (held.app.as_str(), held.own.as_slice())),
        );
        let written = if saved.is_empty() {
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            let bytes = serde_json::to_vec(&saved).unwrap_or_default();
            let next = file.with_extension("tmp");
            std::fs::write(&next, bytes).and_then(|()| std::fs::rename(&next, file))
        };
        written.map_err(|error| {
            DeviceError::Io(format!("could not write the ducking restore file: {error}"))
        })
    }
}

#[cfg(test)]
mod tests;
