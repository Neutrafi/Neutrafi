//! The running group on Windows. The first destination is the default output:
//! apps play there and its effect corrects them. The engine plays a copy on
//! each further one, where the effect of that output corrects it. So the first
//! one has its trim and mute in its effect's route, the others in the engine.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::correction_commands::CorrectionControl;
use nf_audio_windows::group::{Destination, DestinationStatus};

/// The further outputs as the engine takes them.
fn further(targets: &[GroupTarget]) -> Vec<Destination> {
    targets
        .iter()
        .skip(1)
        .map(|target| Destination {
            id: target.device_uid.clone(),
            gain: if target.muted {
                0.0
            } else {
                10.0_f64.powf(target.trim_db.min(0.0) / 20.0) as f32
            },
        })
        .collect()
}

/// What the effect of `output` plays while `targets` play as a group: the sound
/// of its output with the route of its destination. `None` outside the group.
fn params_for(
    control: &CorrectionControl,
    targets: &[GroupTarget],
    output: &str,
) -> Option<nf_live::LiveParams> {
    let index = targets
        .iter()
        .position(|target| target.device_uid.eq_ignore_ascii_case(output))?;
    let target = &targets[index];
    let mut route = target.route;
    if index == 0 {
        route.trim_db += target.trim_db as f32;
        route.muted = target.muted;
    }
    Some(control.destination_params(&target.device_uid, route))
}

/// What the card of the group says about its outputs: those the engine cannot
/// play on, and those without the effect.
fn notices(
    targets: &[GroupTarget],
    name: impl Fn(&str) -> String,
    set_up: &[String],
    default: Option<&str>,
    problems: &[DestinationStatus],
) -> Vec<String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut notices = Vec::new();
    for (index, target) in targets.iter().enumerate() {
        let uid = &target.device_uid;
        let problem = problems
            .iter()
            .find(|status| same(&status.id, uid))
            .and_then(|status| status.problem.as_deref());
        if let Some(problem) = problem {
            notices.push(format!("{}: {problem}", name(uid)));
        }
        if !set_up.iter().any(|id| same(id, uid)) {
            let lost = if index == 0 {
                ", and its trim and mute do nothing"
            } else {
                ""
            };
            notices.push(format!(
                "{} has no Neutrafi effect, so it plays without correction{lost}.",
                name(uid)
            ));
        }
        if index == 0 && default.is_some_and(|default| !same(default, uid)) {
            notices.push(format!(
                "{} is not the default output of Windows, so it does not play with the group.",
                name(uid)
            ));
        }
    }
    notices
}

#[cfg(windows)]
pub(crate) use running::sound_of;
#[cfg(windows)]
pub(super) use running::{clear, follow, group_id, start, stop};

#[cfg(windows)]
mod running {
    #[allow(clippy::wildcard_imports)]
    use super::super::*;
    use super::{further, notices, params_for, CorrectionControl};
    use nf_audio_windows::group::{windows_build, GroupEngine, GroupError, MIN_BUILD};
    use std::sync::{MutexGuard, PoisonError};

    struct Running {
        group_id: String,
        /// Every destination, the default output first.
        targets: Vec<GroupTarget>,
        /// None while the group starts.
        engine: Option<GroupEngine>,
        /// System audio was stopped before the group, and stops with it.
        stops_audio: bool,
        /// The first destination was not there at the last look.
        first_gone: bool,
    }

    static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

    fn running() -> MutexGuard<'static, Option<Running>> {
        RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn group_id() -> Option<String> {
        running().as_ref().map(|group| group.group_id.clone())
    }

    /// What the effect of `output` plays for the group, if it is part of one.
    pub(crate) fn sound_of(
        correction: &Mutex<CorrectionControl>,
        output: &str,
    ) -> Option<nf_live::LiveParams> {
        // Not held while the correction is locked.
        let targets = running().as_ref()?.targets.clone();
        let control = correction.lock().unwrap_or_else(PoisonError::into_inner);
        params_for(&control, &targets, output)
    }

    fn has_session(app: &AppHandle) -> bool {
        let state = app.state::<AppState>();
        let live = state.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.is_some()
    }

    fn failed(reason: &str) -> CommandError {
        CommandError::new(
            "outputs.group_start_failed",
            format!("The group could not start: {reason}"),
        )
    }

    /// Play `targets`: the first is the default output already.
    pub(crate) fn start(
        app: &AppHandle,
        group_id: &str,
        targets: Vec<GroupTarget>,
    ) -> Result<(), CommandError> {
        let build = windows_build();
        if build < MIN_BUILD {
            return Err(failed(&GroupError::TooOld(build).to_string()));
        }
        let rate = targets.first().map_or(0.0, |target| target.sample_rate);
        let further = further(&targets);
        {
            let _one_at_a_time = crate::audio_start::one_at_a_time().blocking_lock();
            if crate::audio_start::test_sound_plays() {
                return Err(CommandError::new(
                    crate::audio_start::MEASURING,
                    "A measurement is running. Play the group when it ends.",
                ));
            }
            let before = running().take();
            let stops_audio = before
                .as_ref()
                .map_or_else(|| !has_session(app), |group| group.stops_audio);
            // Its engine ends here, outside the lock.
            drop(before);
            *running() = Some(Running {
                group_id: group_id.to_string(),
                targets,
                engine: None,
                stops_audio,
                first_gone: false,
            });
        }
        if !has_session(app) {
            // It takes the lock itself. It reports an error too when only the
            // default output has no effect, with a session that runs.
            let started =
                tauri::async_runtime::block_on(crate::start_audio(app.clone(), app.state()));
            if !has_session(app) {
                running().take();
                return Err(failed(
                    &started.map_or_else(|error| error.message, |status| status.message),
                ));
            }
        }
        match GroupEngine::start(rate.round() as u32, further) {
            Ok(engine) => {
                if let Some(group) = running().as_mut() {
                    group.engine = Some(engine);
                }
            }
            Err(error) => {
                stop(app);
                return Err(failed(&error.to_string()));
            }
        }
        // Each effect gets the route of its destination.
        crate::windows_audio::sound_changed(None);
        super::super::group_engine::group_changed(app);
        Ok(())
    }

    /// Forget the group, for a stop of the whole audio. Returns whether one
    /// played.
    pub(crate) fn clear() -> bool {
        let group = running().take();
        let was = group.is_some();
        drop(group);
        if was {
            crate::windows_audio::sound_changed(None);
        }
        was
    }

    /// End the group. The first output plays on, unless the group started the
    /// audio.
    pub(crate) fn stop(app: &AppHandle) {
        let Some(group) = running().take() else {
            return;
        };
        let stops_audio = group.stops_audio;
        drop(group);
        if stops_audio {
            let _one_at_a_time = crate::audio_start::one_at_a_time().blocking_lock();
            if crate::audio_commands::end_session(&app.state::<AppState>()) {
                crate::tray::audio_changed(app);
            }
        } else {
            crate::windows_audio::sound_changed(None);
        }
        super::super::group_engine::group_changed(app);
    }

    /// Follow the saved group and the outputs. Returns the notice for its card.
    pub(crate) fn follow(
        app: &AppHandle,
        service: &DeviceService,
        settings: &DeviceSettings,
    ) -> Option<(String, Option<String>)> {
        let (group_id, before) = running()
            .as_ref()
            .map(|group| (group.group_id.clone(), group.targets.clone()))?;
        // Unreadable devices say nothing about loss; keep playing.
        let devices = service.backend().list_devices().ok()?;
        let (targets, lost) = match kept_destinations(settings, &devices, &group_id, &before) {
            Ok(kept) => kept,
            Err(reason) => {
                stop(app);
                return Some((group_id, Some(reason)));
            }
        };
        let present = |uid: &str| output_device(&devices, uid).is_some_and(|device| device.alive);
        let first = targets.first().map(|target| target.device_uid.clone());
        // Back after it was gone, or another one: it becomes the output again.
        let (claim, problems) = {
            let mut running = running();
            let group = running.as_mut()?;
            let there = first.as_deref().is_some_and(present);
            let moved = before.first().map(|target| &target.device_uid) != first.as_ref();
            let claim = first.filter(|_| there && (group.first_gone || moved));
            group.first_gone = !there;
            group.targets.clone_from(&targets);
            let problems = group.engine.as_ref().map(|engine| {
                engine.set(further(&targets));
                engine.status()
            });
            (claim, problems.unwrap_or_default())
        };
        if let Some(uid) = claim {
            if let Err(error) = service.backend().set_default_output(&uid) {
                tracing::warn!("group playback: could not take back the output: {error}");
            }
        }
        crate::windows_audio::sound_changed(None);
        let default = service.backend().default_output_uid().ok().flatten();
        let name = |uid: &str| {
            output_device(&devices, uid).map_or_else(|| uid.to_string(), |d| d.name.clone())
        };
        let there: Vec<GroupTarget> = targets
            .into_iter()
            .filter(|target| present(&target.device_uid))
            .collect();
        // When Windows cannot say which outputs have the effect, say nothing.
        let set_up = crate::windows_audio::set_up_outputs()
            .unwrap_or_else(|_| there.iter().map(|t| t.device_uid.clone()).collect());
        let mut said: Vec<String> = lost.into_iter().collect();
        said.extend(notices(
            &there,
            name,
            &set_up,
            default.as_deref(),
            &problems,
        ));
        Some((group_id, (!said.is_empty()).then(|| said.join(" "))))
    }
}

#[cfg(test)]
mod tests;
