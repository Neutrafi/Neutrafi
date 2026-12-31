//! Auto-ducking on Linux and Windows: a thread that listens to the apps and has
//! the system mixer lower the others while a call app talks. macOS ducks in the
//! mix of its live engine.

use crate::config::{AppsConfig, DEFAULT_TALK_APPS};
use nf_devices::DuckSettings;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// The restore file in the app data folder.
const FILE: &str = "ducking.json";
/// The step of a fade, while a call app has a stream.
const FAST: Duration = Duration::from_millis(50);
/// How often to look for a call app, and for a change of the preferences.
const SLOW: Duration = Duration::from_millis(500);

/// The app is on its way out: nothing is lowered any more.
static RELEASED: AtomicBool = AtomicBool::new(false);

/// The call apps that can run here. The ones a new config names are Mac apps:
/// with only those, nothing is polled or metered.
pub(crate) fn call_apps(apps: &AppsConfig) -> Vec<String> {
    apps.talk_apps
        .iter()
        .filter(|app| !DEFAULT_TALK_APPS.contains(&app.as_str()))
        .cloned()
        .collect()
}

fn settings(apps: &AppsConfig, switch_on: bool) -> DuckSettings {
    DuckSettings {
        enabled: apps.ducking && switch_on,
        level: f32::from(apps.duck_level.min(100)) / 100.0,
        call_apps: call_apps(apps),
        // Only Linux can exclude an app of the two.
        #[cfg(target_os = "linux")]
        excluded: crate::device_commands::excluded_identifiers(apps),
        #[cfg(not(target_os = "linux"))]
        excluded: Vec::new(),
    }
}

/// Starts the thread. It first puts back what a run that was killed left low.
pub(crate) fn start(app: &AppHandle) {
    let Ok(folder) = app.path().app_data_dir() else {
        return;
    };
    let app = app.clone();
    let run = move || {
        let Some((ducker, mixer)) = crate::device_commands::service()
            .backend()
            .app_mixer()
            .and_then(|mixer| mixer.ducking())
        else {
            return;
        };
        let _ = std::fs::create_dir_all(&folder);
        lock(ducker).open(folder.join(FILE));
        let clock = Instant::now();
        loop {
            let config = crate::config::manager(&app).config().apps;
            let switch_on = app
                .state::<crate::AppState>()
                .correction
                .lock()
                .map_or(true, |control| control.is_enabled());
            let settings = settings(&config, switch_on);
            let call_apps = settings.call_apps.clone();
            let mut ducker = lock(ducker);
            if RELEASED.load(Ordering::Acquire) {
                drop(ducker);
                std::thread::sleep(SLOW);
                continue;
            }
            ducker.configure(settings);
            let mut pause = SLOW;
            if ducker.active() {
                let heard = heard(&call_apps);
                let calling = heard.iter().any(|heard| {
                    call_apps
                        .iter()
                        .any(|app| app.eq_ignore_ascii_case(&heard.app))
                });
                ducker.tick(mixer, &heard, clock.elapsed());
                if calling || ducker.lowered() {
                    pause = FAST;
                }
            }
            drop(ducker);
            std::thread::sleep(pause);
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("nf-ducking".into())
        .spawn(run)
    {
        tracing::warn!("Auto-ducking could not start: {error}");
    }
}

#[cfg(target_os = "linux")]
fn heard(call_apps: &[String]) -> Vec<nf_devices::Heard> {
    // Only the call apps are metered; the others are only counted.
    nf_audio_linux::app_peaks(nf_audio_linux::Listener::Ducking, Some(call_apps))
}

#[cfg(not(target_os = "linux"))]
fn heard(_call_apps: &[String]) -> Vec<nf_devices::Heard> {
    crate::device_commands::service()
        .backend()
        .app_mixer()
        .and_then(|mixer| mixer.duck_heard().ok())
        .unwrap_or_default()
}

fn lock(ducker: &Mutex<nf_devices::Ducker>) -> std::sync::MutexGuard<'_, nf_devices::Ducker> {
    ducker
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Puts every level back, for a quit or an update.
pub(crate) fn release() {
    let Some((ducker, mixer)) = crate::device_commands::service()
        .backend()
        .app_mixer()
        .and_then(|mixer| mixer.ducking())
    else {
        return;
    };
    let mut ducker = lock(ducker);
    RELEASED.store(true, Ordering::Release);
    ducker.release(mixer);
}

/// Ducks again after an update that could not be installed.
pub(crate) fn resume() {
    RELEASED.store(false, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ducking_follows_the_main_switch() {
        let apps = AppsConfig {
            ducking: true,
            duck_level: 30,
            ..AppsConfig::default()
        };
        assert!(settings(&apps, true).enabled);
        assert!(!settings(&apps, false).enabled);
        assert!((settings(&apps, true).level - 0.3).abs() < 1e-6);
        assert!(settings(&apps, true).call_apps.is_empty());
    }
}
