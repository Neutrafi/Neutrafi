//! The running group on Linux. The first destination plays as any output does:
//! it is the output of the system, with its own sound. The engine plays each
//! further one through a chain of its own (`group_sounds`), at the trim and
//! mute of its destination.

use super::group_sounds::{GroupSounds, Leveled};
#[allow(clippy::wildcard_imports)]
use super::*;
use crate::correction_commands::CorrectionControl;
use nf_audio_linux::{Destination, StereoProcessor};
use nf_live::SoftwareVolume;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, MutexGuard, PoisonError};

/// The trim and the mute of one destination, which change while it plays.
#[derive(Clone)]
struct Gain {
    level: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
}

impl Gain {
    fn unity() -> Self {
        Self {
            level: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            muted: Arc::new(AtomicBool::new(false)),
        }
    }

    fn set(&self, trim_db: f64, muted: bool) {
        // The taper of the software volume squares the level.
        let level = 10.0_f64.powf(trim_db.min(0.0) / 40.0) as f32;
        self.level.store(level.to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
    }

    fn stage(&self) -> SoftwareVolume {
        let none = || Arc::new(AtomicBool::new(false));
        SoftwareVolume::new(
            Arc::clone(&self.level),
            Arc::clone(&self.muted),
            none(),
            none(),
        )
    }
}

/// The gain of the first destination. Unity while no group plays.
static FIRST: LazyLock<Gain> = LazyLock::new(Gain::unity);

/// The processor of the output of the system, which a group can trim.
pub(crate) fn first_destination<P: StereoProcessor>(processor: P) -> Leveled<P> {
    Leveled::new(processor, FIRST.stage())
}

struct Running {
    group_id: String,
    sounds: GroupSounds,
    /// One for each destination, by route.
    gains: BTreeMap<String, Gain>,
    /// System audio was stopped before the group, and stops with it.
    stops_audio: bool,
    /// The first destination was not there at the last look.
    first_gone: bool,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn group_id() -> Option<String> {
    running().as_ref().map(|group| group.group_id.clone())
}

pub(super) fn publish_sounds() {
    if let Some(group) = running().as_mut() {
        group.sounds.publish();
    }
}

impl Running {
    fn new(
        group_id: &str,
        targets: Vec<GroupTarget>,
        control: Arc<Mutex<CorrectionControl>>,
        stops_audio: bool,
    ) -> Self {
        let mut group = Self {
            group_id: group_id.to_string(),
            sounds: GroupSounds::new(Vec::new(), control),
            gains: BTreeMap::new(),
            stops_audio,
            first_gone: false,
        };
        group.take(targets);
        group
    }

    /// Takes over the destinations, with their trims and mutes.
    fn take(&mut self, targets: Vec<GroupTarget>) {
        FIRST.set(0.0, false);
        self.gains = targets
            .iter()
            .enumerate()
            .map(|(index, target)| {
                let kept = self.gains.get(&target.route_id).cloned();
                let gain = match index {
                    0 => FIRST.clone(),
                    // The first one's gain stays with the first place.
                    _ => kept
                        .filter(|gain| !Arc::ptr_eq(&gain.level, &FIRST.level))
                        .unwrap_or_else(Gain::unity),
                };
                gain.set(target.trim_db, target.muted);
                (target.route_id.clone(), gain)
            })
            .collect();
        self.sounds.targets = targets;
    }

    /// The destinations for the engine, at its `rate`, and the output the group
    /// plays on first.
    fn destinations(&mut self, rate: u32) -> (String, Vec<Destination>) {
        let destinations = self
            .sounds
            .chains(rate)
            .into_iter()
            .filter_map(|(target, chain)| {
                let chain = chain
                    .map_err(|error| {
                        tracing::error!(
                            "group playback: {} cannot play: {error}",
                            target.device_uid
                        );
                    })
                    .ok()?;
                let gain = self.gains.get(&target.route_id).cloned();
                let gain = gain.unwrap_or_else(Gain::unity);
                Some(Destination {
                    output: target.device_uid,
                    processor: Box::new(Leveled::new(chain, gain.stage())),
                })
            })
            .collect();
        let first = self.sounds.targets.first();
        let first = first.map(|target| target.device_uid.clone());
        (first.unwrap_or_default(), destinations)
    }
}

/// The destinations of the group that plays, for a session that starts at
/// `rate`. Empty without one.
pub(crate) fn destinations_at(rate: u32) -> (String, Vec<Destination>) {
    running()
        .as_mut()
        .map(|group| group.destinations(rate))
        .unwrap_or_default()
}

/// The rate of the live session, while one runs.
fn live_rate(app: &AppHandle) -> Option<f64> {
    let state = app.state::<AppState>();
    let live = state.live.lock().unwrap_or_else(PoisonError::into_inner);
    let session = live.as_ref().filter(|session| session.is_running())?;
    Some(session.info().sample_rate)
}

/// Hands the destinations to the live session, when one runs.
fn play(app: &AppHandle) {
    let Some(rate) = live_rate(app) else {
        return;
    };
    let (first, destinations) = destinations_at(rate.round() as u32);
    let state = app.state::<AppState>();
    let live = state.live.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = live.as_ref() {
        session.set_destinations(&first, destinations);
    }
}

/// Play `targets`: the first is the output of the system already.
pub(super) fn start(
    app: &AppHandle,
    group_id: &str,
    targets: Vec<GroupTarget>,
) -> Result<(), CommandError> {
    let state = app.state::<AppState>();
    let runs = {
        let _one_at_a_time = crate::audio_start::one_at_a_time().blocking_lock();
        if crate::audio_start::test_sound_plays() {
            return Err(CommandError::new(
                crate::audio_start::MEASURING,
                "A measurement is running. Play the group when it ends.",
            ));
        }
        let runs = live_rate(app).is_some();
        let stops_audio = running().as_ref().map_or(!runs, |group| group.stops_audio);
        let control = Arc::clone(&state.correction);
        *running() = Some(Running::new(group_id, targets, control, stops_audio));
        if runs {
            play(app);
        }
        runs
    };
    // It takes the lock itself, and the session gets the destinations.
    if !runs {
        let started = tauri::async_runtime::block_on(crate::start_audio(app.clone(), app.state()));
        if let Err(error) = started {
            clear();
            return Err(CommandError::new(
                "outputs.group_start_failed",
                format!("The group could not start: {}", error.message),
            ));
        }
    }
    crate::volume_control::emit_current(app, None);
    super::group_engine::group_changed(app);
    Ok(())
}

/// Forget the group, for a stop of the whole audio. Returns whether one played.
pub(super) fn clear() -> bool {
    let was = running().take().is_some();
    FIRST.set(0.0, false);
    was
}

/// End the group. The first output plays on, unless the group started the audio.
pub(super) fn stop(app: &AppHandle) {
    let Some(group) = running().take() else {
        return;
    };
    FIRST.set(0.0, false);
    let state = app.state::<AppState>();
    if group.stops_audio {
        let _one_at_a_time = crate::audio_start::one_at_a_time().blocking_lock();
        if crate::audio_commands::end_session(state.inner()) {
            crate::tray::audio_changed(app);
        }
        crate::linux_audio::release_outputs();
    } else if let Some(session) = state
        .live
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        session.set_destinations("", Vec::new());
    }
    crate::volume_control::emit_current(app, None);
    super::group_engine::group_changed(app);
}

/// Follow the saved group and the outputs. Returns the notice for its card.
pub(super) fn follow(
    app: &AppHandle,
    service: &DeviceService,
    settings: &DeviceSettings,
) -> Option<(String, Option<String>)> {
    let (group_id, before) = running()
        .as_ref()
        .map(|group| (group.group_id.clone(), group.sounds.targets.clone()))?;
    // Unreadable devices say nothing about loss; keep playing.
    let devices = service.backend().list_devices().ok()?;
    let (targets, mut notice) = match kept_destinations(settings, &devices, &group_id, &before) {
        Ok(kept) => kept,
        Err(reason) => {
            stop(app);
            return Some((group_id, Some(reason)));
        }
    };
    let wiring = |targets: &[GroupTarget]| {
        targets
            .iter()
            .map(|target| (target.route_id.clone(), target.device_uid.clone()))
            .collect::<Vec<_>>()
    };
    let rewired = wiring(&targets) != wiring(&before);
    let back = {
        let mut running = running();
        let group = running.as_mut()?;
        let first = targets.first().map(|target| target.device_uid.clone());
        let there = first
            .as_ref()
            .is_some_and(|uid| output_device(&devices, uid).is_some_and(|device| device.alive));
        let back = first.filter(|_| there && group.first_gone);
        group.first_gone = !there;
        group.take(targets);
        if !rewired {
            group.sounds.publish();
        }
        back
    };
    if rewired {
        play(app);
    }
    // The sound went elsewhere while its first output was gone.
    if let Some(uid) = back {
        nf_audio_linux::play_on(&uid);
    }
    let state = app.state::<AppState>();
    if state
        .live
        .lock()
        .is_ok_and(|live| live.as_ref().is_some_and(|session| session.faulted()))
    {
        notice = Some(crate::FAULT_NOTICE.to_string());
    }
    Some((group_id, notice))
}

#[cfg(test)]
mod tests;
