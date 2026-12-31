//! The mixer inside an audio interface. The unit keeps its own state. For one
//! that cannot report it, the last mix Neutrafi set is saved here, per device,
//! so that the user can send it again. It is never sent by itself.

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

/// Adds what was just set to the saved last mix, for a unit that does not keep
/// it itself. Blocking.
fn save_change(path: &Path, mixer: &MixerState, change: &Change) -> Result<(), CommandError> {
    if mixer.keeps_mix {
        return Ok(());
    }
    let _guard = settings_guard();
    let mut settings = DeviceSettings::load(path)?;
    nf_devices::remember(settings.mixes.entry(mixer.id.clone()).or_default(), change);
    settings.save(path)?;
    Ok(())
}

fn ui_mixer(path: &Path, mixer: MixerState) -> Result<UiMixer, CommandError> {
    let can_restore = !mixer.keeps_mix && !saved_mix(path, &mixer.id)?.is_empty();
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
        save_change(&path, &mixer, &change)?;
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

/// For a unit whose state is `live`: returns once it may look different, or
/// after a few seconds. True says to read it again.
#[tauri::command]
pub async fn mixer_wait(id: String) -> Result<bool, CommandError> {
    blocking(move || Ok(mixers(service())?.wait(&id)?)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(id: &str, keeps_mix: bool) -> MixerState {
        MixerState {
            id: id.to_string(),
            name: "Interface".to_string(),
            mixes: Vec::new(),
            sources: Vec::new(),
            controls: Vec::new(),
            outputs: Vec::new(),
            strip_support: nf_devices::Support::NotTested,
            mix_level_support: nf_devices::Support::NotTested,
            notice: None,
            source_max_db: 6.0,
            mix_max_db: 0.0,
            keeps_mix,
            live: keeps_mix,
        }
    }

    #[test]
    fn the_last_mix_is_kept_only_for_a_unit_that_cannot_report_it() {
        let folder = std::env::temp_dir().join(format!("nf-mixer-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("state.json");
        let level = |db| Change::Level {
            source: 0,
            mix: 0,
            db,
        };
        let forgets = unit("2708:0008", false);
        save_change(&path, &forgets, &level(-10.0)).unwrap();
        save_change(&path, &forgets, &level(-3.0)).unwrap();
        assert_eq!(saved_mix(&path, "2708:0008").unwrap(), [level(-3.0)]);
        assert!(saved_mix(&path, "other").unwrap().is_empty());
        assert!(ui_mixer(&path, forgets).unwrap().can_restore);

        let keeps = unit("1235:8215@1-2", true);
        save_change(&path, &keeps, &level(-10.0)).unwrap();
        assert!(saved_mix(&path, &keeps.id).unwrap().is_empty());
        assert!(!ui_mixer(&path, keeps).unwrap().can_restore);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
