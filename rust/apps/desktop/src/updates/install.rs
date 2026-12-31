//! Which copies can replace themselves, and replacing one.

use super::{updater_setting, Progress};
use crate::cli::AFTER_UPDATE;
use crate::AppState;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::utils::config::BundleType;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Error, UpdaterExt};

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

pub(super) const MEASUREMENT: &str =
    "A measurement is running. Finish or cancel it, then install the update.";

/// The facts about the running copy that decide whether it can replace itself.
pub(super) struct ThisCopy {
    /// Built for a release: `tauri.release.conf.json` sets it.
    pub(super) release_build: bool,
    pub(super) bundle: Option<BundleType>,
    pub(super) exe: PathBuf,
    /// The AppImage file that runs.
    pub(super) appimage: Option<PathBuf>,
}

pub(super) fn this_copy(app: &AppHandle) -> ThisCopy {
    #[cfg(target_os = "linux")]
    let appimage = app.env().appimage.map(PathBuf::from);
    #[cfg(not(target_os = "linux"))]
    let appimage = None;
    ThisCopy {
        release_build: updater_setting(app, "releaseBuild") == Some(true.into()),
        bundle: tauri::utils::platform::bundle_type(),
        exe: std::env::current_exe().unwrap_or_default(),
        appimage,
    }
}

/// The Windows installer version, the macOS app and the AppImage, where their
/// files can be replaced. A package manager owns the other Linux copies.
pub(super) fn can_replace(copy: &ThisCopy, writable: impl Fn(&Path) -> bool) -> bool {
    if !copy.release_build {
        return false;
    }
    match copy.bundle {
        // The installer asks for administrator rights itself.
        Some(BundleType::Nsis) => true,
        Some(BundleType::AppImage) => copy
            .appimage
            .as_deref()
            .and_then(Path::parent)
            .is_some_and(writable),
        Some(BundleType::App) => folder_of_app(&copy.exe).is_some_and(writable),
        _ => false,
    }
}

/// The folder that holds `Name.app`, for `Name.app/Contents/MacOS/binary`.
fn folder_of_app(exe: &Path) -> Option<&Path> {
    let bundle = exe.parent()?.parent()?.parent()?;
    bundle
        .extension()
        .is_some_and(|extension| extension == "app")
        .then(|| bundle.parent())
        .flatten()
}

/// Whether a file can be made in `folder`.
pub(super) fn writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".neutrafi-update-{}", std::process::id()));
    let made = std::fs::File::create_new(&probe).is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
}

/// The sentence for a failed download or install.
pub(super) fn sentence(error: &Error) -> String {
    match error {
        Error::Reqwest(_) | Error::Network(_) => {
            "The download failed. Check your internet connection and try again.".into()
        }
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => {
            "The download is not signed by Neutrafi, so nothing was installed.".into()
        }
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => {
            "This release has no update for this computer.".into()
        }
        Error::ReleaseNotFound => "GitHub has no release to install.".into(),
        Error::AuthenticationFailed => "Neutrafi was not allowed to install the update.".into(),
        Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            "Neutrafi was not allowed to install the update.".into()
        }
        other => format!("The update could not be installed: {other}"),
    }
}

fn failed(error: Error) -> String {
    tracing::warn!("the update failed: {error}");
    sentence(&error)
}

/// Downloads, checks the signature, gives the sound back as Quit does and
/// replaces the app, which then restarts. A failure leaves this version running.
pub(super) async fn run(
    app: &AppHandle,
    progress: impl Fn(Progress) + Send + 'static,
) -> Result<(), String> {
    refuse_in_a_measurement(crate::tray::survey_running())?;
    let tray = app.clone();
    let mut update = app
        .updater_builder()
        .timeout(CHECK_TIMEOUT)
        // Windows only: the installer ends the process without the exit event.
        .on_before_exit(move || crate::tray::set_icon_visible(&tray, false))
        .build()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?
        .ok_or("There is no newer version to install.")?;
    update.timeout = Some(DOWNLOAD_TIMEOUT);

    let mut now = Progress::default();
    let mut shown = 0;
    let bytes = update
        .download(
            move |chunk, total| {
                now.downloaded += chunk as u64;
                now.total = total;
                // A window needs each percent, not each chunk.
                let step = total.map_or(now.downloaded >> 20, |total| {
                    now.downloaded * 100 / total.max(1)
                });
                if step != shown {
                    shown = step;
                    progress(now);
                }
            },
            || {},
        )
        .await
        .map_err(failed)?;
    // One may have begun during the download.
    refuse_in_a_measurement(crate::tray::survey_running())?;

    let turn = crate::audio_start::one_at_a_time().lock().await;
    let was_running = crate::live_tap_running(&app.state::<AppState>());
    crate::release_audio(app);
    let installed = tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|error| format!("The update could not be installed: {error}"))
        .and_then(|result| result.map_err(failed));
    if let Err(message) = installed {
        drop(turn);
        #[cfg(not(target_os = "macos"))]
        crate::ducking::resume();
        crate::tray::set_icon_visible(app, true);
        // A group that played stays stopped; the windows show it.
        crate::tray::audio_changed(app);
        if was_running {
            let started = crate::start_audio(app.clone(), app.state()).await;
            if let Err(error) = started {
                tracing::warn!("System audio did not start again: {}", error.message);
            }
        }
        return Err(message);
    }
    restart(app);
    Ok(())
}

/// An install ends the app, so a survey or a room measurement comes first.
pub(super) fn refuse_in_a_measurement(running: bool) -> Result<(), String> {
    if running {
        return Err(MEASUREMENT.into());
    }
    Ok(())
}

/// Starts the new version with its window: a copy that was started hidden at
/// login would otherwise come back with nothing to see. The new copy waits
/// until this one has ended.
fn restart(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let mut env = handle.env();
        env.args_os
            .retain(|argument| argument != "--hidden" && argument != AFTER_UPDATE);
        env.args_os.push(AFTER_UPDATE.into());
        handle.cleanup_before_exit();
        crate::logging::shutdown();
        tauri::process::restart(&env);
    });
}
