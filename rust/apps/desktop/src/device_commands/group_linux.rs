//! The running group on Linux. The first destination plays as any output does:
//! it is the output of the system, with its own sound. The engine plays each
//! further one through a chain of its own, which gets what that output sounds
//! like and follows its changes.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::app_state::LiveEqProcessor;
use crate::correction_commands::CorrectionControl;
use nf_audio_linux::{Destination, StereoProcessor};
use nf_live::{build_live_chain, LiveChainPublisher, LiveParams, SoftwareVolume};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, LazyLock, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

/// Several changes in a row become one.
const SETTLE: Duration = Duration::from_millis(30);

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
}

/// The gain of the first destination. Unity while no group plays.
static FIRST: LazyLock<Gain> = LazyLock::new(Gain::unity);

/// A processor with the trim and mute of its destination behind it.
pub(crate) struct Trimmed<P> {
    inner: P,
    gain: SoftwareVolume,
}

impl<P: StereoProcessor> Trimmed<P> {
    fn new(inner: P, gain: &Gain) -> Self {
        let none = || Arc::new(AtomicBool::new(false));
        Self {
            inner,
            gain: SoftwareVolume::new(
                Arc::clone(&gain.level),
                Arc::clone(&gain.muted),
                none(),
                none(),
            ),
        }
    }
}

/// The processor of the output of the system, which a group can trim.
pub(crate) fn first_destination<P: StereoProcessor>(processor: P) -> Trimmed<P> {
    Trimmed::new(processor, &FIRST)
}

impl<P: StereoProcessor> StereoProcessor for Trimmed<P> {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.inner.prepare(sample_rate, max_frames);
        self.gain.prepare(sample_rate);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.inner.process(input, output, frames);
        self.gain.apply(&mut output[..frames * 2]);
    }

    fn channels(&self) -> [u16; 2] {
        self.inner.channels()
    }

    fn latency(&self) -> usize {
        self.inner.latency()
    }

    fn volume(&self) -> f32 {
        self.inner.volume() * self.gain.target()
    }
}

/// The chain of one destination as the engine has it.
struct Chain {
    route_id: String,
    publisher: LiveChainPublisher,
    plays: LiveParams,
}

struct Running {
    group_id: String,
    /// Every destination, the one the group plays on first at the front.
    targets: Vec<GroupTarget>,
    /// One for each of `targets`, by route.
    gains: BTreeMap<String, Gain>,
    chains: Vec<Chain>,
    control: Arc<Mutex<CorrectionControl>>,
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

fn sound_of(control: &Mutex<CorrectionControl>, target: &GroupTarget) -> LiveParams {
    control
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .destination_params(&target.device_uid, target.route)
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
            targets: Vec::new(),
            gains: BTreeMap::new(),
            chains: Vec::new(),
            control,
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
        self.targets = targets;
    }

    /// The destinations for the engine, at its `rate`, and the output the group
    /// plays on first.
    fn destinations(&mut self, rate: u32) -> (String, Vec<Destination>) {
        self.chains.clear();
        let mut destinations = Vec::new();
        for target in self.targets.iter().skip(1) {
            let plays = sound_of(&self.control, target);
            let (chain, publisher) = match build_live_chain(&plays, rate) {
                Ok(built) => built,
                Err(error) => {
                    tracing::error!("group playback: {} cannot play: {error}", target.device_uid);
                    continue;
                }
            };
            let gain = self.gains.get(&target.route_id).cloned();
            let processor = Trimmed::new(
                LiveEqProcessor::from_chain(chain),
                &gain.unwrap_or_else(Gain::unity),
            );
            destinations.push(Destination {
                output: target.device_uid.clone(),
                processor: Box::new(processor),
            });
            self.chains.push(Chain {
                route_id: target.route_id.clone(),
                publisher,
                plays,
            });
        }
        let first = self.targets.first().map(|target| target.device_uid.clone());
        (first.unwrap_or_default(), destinations)
    }

    /// Gives each chain what its output sounds like now, when that changed.
    fn publish(&mut self) {
        for chain in &mut self.chains {
            let target = self.targets.iter().find(|t| t.route_id == chain.route_id);
            let Some(target) = target else {
                continue;
            };
            let plays = sound_of(&self.control, target);
            if plays == chain.plays {
                continue;
            }
            match chain.publisher.publish(&plays) {
                Ok(()) => chain.plays = plays,
                Err(error) => tracing::error!(
                    "group playback: {} keeps its old sound: {error}",
                    target.device_uid
                ),
            }
        }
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

/// The sound of some output changed. It can be called while the correction is
/// locked, so another thread takes it from there.
pub(crate) fn sound_changed() {
    static CHANGES: OnceLock<Sender<()>> = OnceLock::new();
    let changes = CHANGES.get_or_init(|| {
        let (sender, changes) = mpsc::channel();
        std::thread::spawn(move || {
            while changes.recv().is_ok() {
                std::thread::sleep(SETTLE);
                while changes.try_recv().is_ok() {}
                if let Some(group) = running().as_mut() {
                    group.publish();
                }
            }
        });
        sender
    });
    let _ = changes.send(());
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
        .map(|group| (group.group_id.clone(), group.targets.clone()))?;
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
            group.publish();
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
