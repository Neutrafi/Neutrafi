//! The mixer inside an audio interface. The unit keeps its own state; the only
//! thing saved here is the last mix Neutrafi set, per device, so that the user
//! can send it again. It is never sent by itself.

#[allow(clippy::wildcard_imports)]
use super::*;
use nf_devices::{Change, InterfaceMixers, MixerState, MixerUnit};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiMixer {
    #[serde(flatten)]
    mixer: MixerState,
    can_restore: bool,
}

fn mixers(service: &DeviceService) -> Result<&dyn InterfaceMixers, CommandError> {
    service.backend().mixers().ok_or_else(|| {
        CommandError::new(
            "mixer.unsupported",
            "Neutrafi cannot drive an interface's mixer on this system.",
        )
    })
}

/// The saved last mix of the unit `id`. Blocking.
fn saved_mix(path: &Path, id: &str) -> Result<Vec<Change>, CommandError> {
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(path)?;
    Ok(settings.mixes.remove(id).unwrap_or_default())
}

/// Adds what was just set to the saved last mix. Blocking.
fn save_change(path: &Path, id: &str, change: &Change) -> Result<(), CommandError> {
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(path)?;
    nf_devices::remember(settings.mixes.entry(id.to_string()).or_default(), change);
    settings.save(path)?;
    Ok(())
}

fn ui_mixer(path: &Path, mixer: MixerState) -> Result<UiMixer, CommandError> {
    let can_restore = !saved_mix(path, &mixer.id)?.is_empty();
    Ok(UiMixer { mixer, can_restore })
}

/// Device requests can take a while, so none runs on the command thread.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::internal(error.to_string()))?
}

#[tauri::command]
pub async fn mixer_list() -> Result<Vec<MixerUnit>, CommandError> {
    blocking(|| match service().backend().mixers() {
        Some(mixers) => Ok(mixers.list()?),
        None => Ok(Vec::new()),
    })
    .await
}

#[tauri::command]
pub async fn mixer_state(app: AppHandle, id: String) -> Result<UiMixer, CommandError> {
    let path = device_settings_path(&app)?;
    blocking(move || ui_mixer(&path, mixers(service())?.state(&id)?)).await
}

/// Writes the one thing the user moved.
#[tauri::command]
pub async fn mixer_apply(
    app: AppHandle,
    id: String,
    change: Change,
) -> Result<UiMixer, CommandError> {
    let path = device_settings_path(&app)?;
    blocking(move || {
        let mixer = mixers(service())?.apply(&id, std::slice::from_ref(&change))?;
        save_change(&path, &id, &change)?;
        ui_mixer(&path, mixer)
    })
    .await
}

/// Sends the saved last mix, only because the user asked for it.
#[tauri::command]
pub async fn mixer_restore(app: AppHandle, id: String) -> Result<UiMixer, CommandError> {
    let path = device_settings_path(&app)?;
    blocking(move || {
        let saved = saved_mix(&path, &id)?;
        ui_mixer(&path, mixers(service())?.apply(&id, &saved)?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_mix_is_kept_per_device() {
        let folder = std::env::temp_dir().join(format!("nf-mixer-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("state.json");
        let level = |db| Change::Level {
            source: 0,
            mix: 0,
            db,
        };
        save_change(&path, "2708:0008", &level(-10.0)).unwrap();
        save_change(&path, "2708:0008", &level(-3.0)).unwrap();

        assert_eq!(saved_mix(&path, "2708:0008").unwrap(), [level(-3.0)]);
        assert!(saved_mix(&path, "other").unwrap().is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
