//! Updates inside the app: look for a newer release once a day or with "Check
//! now", and install it only on a click. The check reads
//! the version in `latest.json`; the download and its signature are the updater
//! plugin's, driven from here so that no window has the permission to install.

mod check;
mod install;
#[cfg(all(test, unix))]
mod plugin_tests;
#[cfg(test)]
mod tests;

use crate::host_commands::open_target;
use crate::{config, CommandError};
use check::{Record, Version};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

pub(crate) const UPDATE_EVENT: &str = "update://changed";
/// How often a running copy asks itself if a check is due.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Where the download has got to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// What Home and Settings show.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current_version: String,
    /// Seconds since 1970.
    pub checked_at: Option<u64>,
    /// Why the last check failed.
    pub error: Option<String>,
    /// A version newer than this one.
    pub available: Option<String>,
    /// The notice on Home was put away for `available`.
    pub dismissed: bool,
    /// This copy can replace itself. Otherwise the new version is downloaded by hand.
    pub can_install: bool,
    pub checking: bool,
    pub installing: Option<Progress>,
    pub install_error: Option<String>,
}

pub(crate) struct Updates {
    inner: Mutex<Inner>,
    /// Asked once: it probes the folder of the app, and progress reports often.
    can_install: OnceLock<bool>,
}

struct Inner {
    path: PathBuf,
    record: Record,
    checking: bool,
    installing: Option<Progress>,
    install_error: Option<String>,
}

impl Updates {
    pub(crate) fn open(path: PathBuf) -> Self {
        Self {
            inner: Mutex::new(Inner {
                record: Record::load(&path),
                path,
                checking: false,
                installing: None,
                install_error: None,
            }),
            can_install: OnceLock::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    fn save(&self) {
        if let Err(error) = self.record.save(&self.path) {
            tracing::warn!("Neutrafi cannot save the update check: {error}");
        }
    }

    fn status(&self, current: Version, can_install: bool) -> UpdateStatus {
        let available = self.record.available(current);
        UpdateStatus {
            current_version: current.to_string(),
            checked_at: self.record.checked_at,
            error: self.record.error.clone(),
            dismissed: available.is_some_and(|version| {
                self.record.dismissed.as_deref() == Some(&version.to_string())
            }),
            available: available.map(|version| version.to_string()),
            can_install,
            checking: self.checking,
            installing: self.installing,
            install_error: self.install_error.clone(),
        }
    }
}

fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

fn status(app: &AppHandle) -> UpdateStatus {
    let updates = app.state::<Updates>();
    let can_install = *updates
        .can_install
        .get_or_init(|| install::can_replace(&install::this_copy(app), install::writable));
    let status = updates.lock().status(current_version(), can_install);
    status
}

/// Change the state and tell the windows.
fn change(app: &AppHandle, change: impl FnOnce(&mut Inner)) -> UpdateStatus {
    change(&mut app.state::<Updates>().lock());
    let status = status(app);
    let _ = app.emit(UPDATE_EVENT, &status);
    status
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// A setting of the updater in the Tauri configuration.
fn updater_setting<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    key: &str,
) -> Option<serde_json::Value> {
    app.config().plugins.0.get("updater")?.get(key).cloned()
}

async fn look(app: &AppHandle) -> UpdateStatus {
    let mut running = false;
    change(app, |inner| {
        running = inner.checking;
        inner.checking = true;
    });
    if running {
        return status(app);
    }
    let endpoint = updater_setting(app, "endpoints")
        .and_then(|list| list.get(0)?.as_str().map(str::to_string))
        .unwrap_or_default();
    let found = check::latest_version(&endpoint).await;
    if let Err(error) = &found {
        tracing::info!("the update check failed: {error}");
    }
    change(app, |inner| {
        inner.checking = false;
        inner.record.checked(found, now());
        inner.save();
    })
}

/// The check once a day while `[updates] check` is on: at start, and later for
/// a copy that keeps running for weeks.
pub(crate) fn check_daily(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        let enabled = config::manager(&app).config().updates.check;
        let due = app.state::<Updates>().lock().record.due(enabled, now());
        if due {
            tauri::async_runtime::block_on(look(&app));
        }
        // By the clock, not one sleep of a day: a computer that sleeps stops the timer.
        std::thread::sleep(LOOK_EVERY);
    });
}

#[tauri::command]
pub fn update_status(app: AppHandle) -> UpdateStatus {
    status(&app)
}

/// "Check now": asks even when the automatic check is off.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<UpdateStatus, CommandError> {
    change(&app, |inner| inner.install_error = None);
    Ok(look(&app).await)
}

/// "Later": the notice stays away until there is a newer version.
#[tauri::command]
pub fn update_dismiss(app: AppHandle) -> UpdateStatus {
    change(&app, |inner| {
        inner.record.dismissed = inner
            .record
            .available(current_version())
            .map(|version| version.to_string());
        inner.save();
    })
}

/// Opens the release page of the new version. The address is built here from the
/// version number; nothing else from `latest.json` is used.
#[tauri::command]
pub fn update_open_release(updates: State<'_, Updates>) -> Result<(), CommandError> {
    let version = updates.lock().record.available(current_version());
    open_target(&check::release_url(version))
}

/// "Install and restart". The outcome is in the status.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<UpdateStatus, CommandError> {
    if !status(&app).can_install {
        return Err(CommandError::new(
            "update.unsupported",
            "This copy of Neutrafi cannot replace itself. Download the new version instead.",
        ));
    }
    let mut running = false;
    change(&app, |inner| {
        running = inner.installing.is_some();
        inner.installing.get_or_insert_default();
        inner.install_error = None;
    });
    if running {
        return Ok(status(&app));
    }
    let progress = app.clone();
    let result = install::run(&app, move |now| {
        change(&progress, |inner| inner.installing = Some(now));
    })
    .await;
    match result {
        // The restart is on its way: the buttons stay away until then.
        Ok(()) => Ok(status(&app)),
        Err(message) => Ok(change(&app, |inner| {
            inner.installing = None;
            inner.install_error = Some(message);
        })),
    }
}
