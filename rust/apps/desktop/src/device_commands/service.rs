//! Device service accessor, the volume coalescer and the settings lock.

#[allow(clippy::wildcard_imports)]
use super::*;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppActivity {
    pub identifier: String,
    pub activity: u32,
}

#[cfg_attr(windows, allow(dead_code))]
pub(super) fn activity_percent(peak: f32) -> u32 {
    if !peak.is_finite() || peak <= 0.0 {
        0
    } else {
        (peak.clamp(0.0, 1.0) * 100.0).round() as u32
    }
}

pub(super) fn activity_supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        nf_audio_macos::exclusions_supported()
    }
    #[cfg(target_os = "linux")]
    {
        nf_audio_linux::available()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        cfg!(target_os = "windows")
    }
}

pub(crate) fn service() -> &'static DeviceService {
    SERVICE.get_or_init(DeviceService::default)
}

/// The coalescer worker calls this off the command thread. It is the only
/// place a volume drag becomes a CoreAudio write.
pub(super) struct BackendVolumeSink;

impl CoalesceSink for BackendVolumeSink {
    fn write(&self, uid: &str, level: f32) -> Result<(), DeviceError> {
        service().backend().set_volume(uid, level).map(|_| ())
    }
}

pub(super) fn volume_coalescer() -> &'static Coalescer<BackendVolumeSink> {
    VOLUME_COALESCER.get_or_init(|| {
        // 30 ms: fast enough to feel immediate, slow enough that a drag of
        // hundreds of events becomes a handful of property writes.
        Coalescer::new(BackendVolumeSink, Duration::from_millis(30))
    })
}

pub(super) fn settings_guard() -> std::sync::MutexGuard<'static, ()> {
    SETTINGS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the user reads instead of the system's own words.
const REFUSED: &str = if cfg!(windows) {
    "Windows refused the audio device. Unplug it and plug it in again, or choose another output."
} else {
    "macOS refused the audio device. Unplug it and plug it in again, or choose another output."
};

impl From<DeviceError> for CommandError {
    fn from(error: DeviceError) -> Self {
        let message = if matches!(error, DeviceError::CoreAudio(_)) {
            tracing::warn!("{error}");
            REFUSED.to_string()
        } else {
            error.to_string()
        };
        CommandError::new(error.code(), message)
    }
}

/// A failed read of the outputs or the apps, for the UI and the CLI. The sound
/// system's own words are for the log. Any other error already says what to do.
pub(crate) fn unreadable(what: &str, error: DeviceError) -> CommandError {
    let message = match &error {
        DeviceError::NoServer => format!("The {what} cannot be read now. {error}"),
        error if error.is_unreadable() => {
            tracing::warn!("Could not read the {what}: {error}");
            format!("The {what} cannot be read now. Try again in a moment.")
        }
        _ => return error.into(),
    };
    CommandError::new("devices.unreadable", message)
}

// ---------------------------------------------------------------------------
// Persisted state
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub(crate) enum SettingsError {
    #[error("Neutrafi cannot read its saved settings: {}. Check that you may open the Neutrafi data folder.", crate::saved_files::reason(.0))]
    Io(#[from] io::Error),
    #[error("device settings JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<SettingsError> for CommandError {
    fn from(error: SettingsError) -> Self {
        CommandError::new("devices.settings", error.to_string())
    }
}
