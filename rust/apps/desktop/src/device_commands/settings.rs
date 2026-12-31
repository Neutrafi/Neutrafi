//! Stored device and app settings and their file locations.

#[allow(clippy::wildcard_imports)]
use super::*;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredRoute {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) device_id: String,
    pub(super) left_channel: u32,
    pub(super) right_channel: u32,
    pub(super) mode: String,
    pub(super) trim_db: f64,
    pub(super) balance: i32,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredDestination {
    pub(super) route_id: String,
    pub(super) muted: bool,
    pub(super) trim_db: f64,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredGroup {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) sample_rate: f64,
    pub(super) destinations: Vec<StoredDestination>,
    pub(super) playing: bool,
    /// Why playback stopped on its own, or which destinations a degraded
    /// group left out. Cleared by the next Play or Stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) notice: Option<String>,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct DeviceSettings {
    pub(super) routes: Vec<StoredRoute>,
    pub(super) groups: Vec<StoredGroup>,
    pub(super) active_route_id: Option<String>,
    /// The route each output was used with last, by device uid. An output comes
    /// back with it, also when its channels were gone for a while.
    pub(super) last_routes: BTreeMap<String, String>,
    pub(super) compare_pair: Vec<String>,
    /// Software volume `0.0..=1.0` for outputs without hardware volume.
    #[serde(default = "unity_level")]
    pub(super) software_volume: f32,
    /// The login item value Neutrafi last applied. A user switching it off in
    /// the system settings must not get it switched on again at each start.
    #[serde(default)]
    pub(super) launch_at_login_applied: Option<bool>,
    /// The program that login item starts.
    #[serde(default)]
    pub(super) launch_at_login_program: Option<String>,
    /// The first Close has explained that Neutrafi keeps running in the tray.
    #[serde(default)]
    pub(super) tray_close_notice_shown: bool,
    /// First launch explained why macOS asks about system audio, or audio ran
    /// before. Neutrafi starts audio by itself only after that.
    #[serde(default)]
    pub(super) system_audio_explained: bool,
    /// The last mix Neutrafi set in each interface's mixer, by device. Sent
    /// again only when the user asks for it.
    pub(super) mixes: BTreeMap<String, Vec<nf_devices::Change>>,
}

fn unity_level() -> f32 {
    1.0
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            routes: Vec::new(),
            groups: Vec::new(),
            active_route_id: None,
            last_routes: BTreeMap::new(),
            compare_pair: Vec::new(),
            software_volume: unity_level(),
            launch_at_login_applied: None,
            launch_at_login_program: None,
            tray_close_notice_shown: false,
            system_audio_explained: false,
            mixes: BTreeMap::new(),
        }
    }
}

/// Settings that could not be written. They stay in use, and the next save tries
/// again: a full disk must not undo what the user hears.
static UNWRITTEN: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

fn unwritten() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, String>> {
    UNWRITTEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Read a settings file. A missing one gives defaults. So does a damaged one,
/// which is copied to `<name>.json.bad` first: the next save replaces it.
pub(crate) fn load_json<T: Default + DeserializeOwned>(path: &Path) -> Result<T, SettingsError> {
    let waiting = unwritten().get(path).cloned();
    let bytes = match waiting.map_or_else(|| fs::read(path), |text| Ok(text.into_bytes())) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(SettingsError::Io(error)),
    };
    serde_json::from_slice(&bytes).or_else(|error| {
        tracing::warn!("settings {} are damaged: {error}", path.display());
        let kept = path.with_extension("json.bad");
        // The same copy is there from an earlier read, and the user knows.
        if !fs::read(&kept).is_ok_and(|copy| copy == bytes) {
            let copied = fs::write(&kept, &bytes).inspect_err(|error| {
                tracing::warn!("could not keep the damaged settings: {error}");
            });
            crate::saved_files::damaged(path, copied.is_ok().then_some(&kept));
        }
        Ok(T::default())
    })
}

/// Write a settings file if it changed. When that fails, the user is told and
/// the settings stay in use, so it is no error for the caller.
fn save_json(settings: &impl Serialize, path: &Path) -> Result<(), SettingsError> {
    let text = format!("{}\n", serde_json::to_string_pretty(settings)?);
    let mut unwritten = unwritten();
    if !unwritten.contains_key(path) && fs::read_to_string(path).is_ok_and(|saved| saved == text) {
        return Ok(());
    }
    let written = crate::config::write_atomic(path, &text);
    match written {
        Ok(()) => unwritten.remove(path),
        Err(_) => unwritten.insert(path.to_path_buf(), text),
    };
    drop(unwritten);
    crate::saved_files::written(path, &written);
    Ok(())
}

impl DeviceSettings {
    pub(super) fn load(path: &Path) -> Result<Self, SettingsError> {
        load_json(path)
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), SettingsError> {
        save_json(self, path)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredAppLevel {
    pub(super) identifier: String,
    pub(super) name: String,
    pub(super) level: u32,
    pub(super) muted: bool,
    #[serde(default, flatten)]
    pub(super) extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct AppsSettings {
    pub(super) apps: Vec<StoredAppLevel>,
}

impl AppsSettings {
    pub(super) fn load(path: &Path) -> Result<Self, SettingsError> {
        let mut settings: Self = load_json(path)?;
        settings.apps =
            crate::config::move_to_apps(settings.apps, |app| (&mut app.identifier, &mut app.name));
        Ok(settings)
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), SettingsError> {
        save_json(self, path)
    }
}

fn database_dir(app: &AppHandle) -> Result<PathBuf, CommandError> {
    app.path()
        .app_data_dir()
        .map(|root| root.join("devices"))
        .map_err(|error| CommandError::internal(format!("app data directory: {error}")))
}

pub(super) fn device_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("state.json"))
}

pub(super) fn apps_settings_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    Ok(database_dir(app)?.join("apps.json"))
}

// ---------------------------------------------------------------------------
// UI-facing output model
// ---------------------------------------------------------------------------
