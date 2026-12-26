//! Locating the desktop profiles directory and listing profiles.
#![allow(clippy::wildcard_imports)]

use super::*;

/// Resolve the desktop profile store directory.
///
/// `NEUTRAFI_PROFILE_DIR` wins so tests and development builds can point at a
/// fixture directory. The fallback mirrors Tauri's app-data directory for the
/// identifier in `rust/apps/desktop/tauri.conf.json`.
pub fn desktop_profiles_dir() -> Option<PathBuf> {
    if let Some(override_dir) = std::env::var_os("NEUTRAFI_PROFILE_DIR") {
        return Some(PathBuf::from(override_dir));
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library/Application Support")
                .join(DESKTOP_APP_IDENTIFIER)
                .join("profiles"),
        )
    }

    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join(DESKTOP_APP_IDENTIFIER)
                .join("profiles"),
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = xdg_data_home(|name| std::env::var_os(name))?;
        Some(base.join(DESKTOP_APP_IDENTIFIER).join("profiles"))
    }
}

/// Base data dir on Linux and other Unixes. Relative XDG values are ignored,
/// as the XDG spec and Tauri's path resolver do. Pure over `var` so the rules
/// are tested on every host.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub(super) fn xdg_data_home(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(data) = absolute("XDG_DATA_HOME") {
        return Some(data);
    }
    Some(PathBuf::from(var("HOME")?).join(".local/share"))
}

/// Validate a profile id before it is ever joined onto a path.
///
/// The desktop `ProfileStore` uses the same alphabet, so anything valid there
/// is accepted here; `..`, `/`, `\`, NUL and absolute paths are rejected.
pub fn validate_profile_id(id: &str) -> Result<(), ProfileLoadError> {
    let valid = !id.is_empty()
        && id.len() <= MAX_PROFILE_ID_LEN
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        });
    if valid {
        Ok(())
    } else {
        Err(ProfileLoadError::InvalidProfileId(id.to_string()))
    }
}

/// List the desktop profiles available in a store.
///
/// Each file is read as a load would read it. One that cannot be loaded is
/// listed with its problem, so that it does not vanish without a word. This
/// runs on the profile worker, never in `process()`.
pub fn list_profiles(profiles_dir: &Path) -> Vec<ProfileListEntry> {
    let Ok(entries) = std::fs::read_dir(profiles_dir) else {
        return Vec::new();
    };

    let mut profiles = Vec::new();
    for entry in entries.flatten().take(256) {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if id == "active" || validate_profile_id(id).is_err() {
            continue;
        }
        let (name, problem) = match read_profile(profiles_dir, id) {
            Ok(profile) => (profile.name, None),
            // Deleted since the folder was read.
            Err(error) if error.is_deleted(id) => continue,
            Err(error) => (
                name_in(&path).unwrap_or_else(|| id.to_string()),
                Some(error.explain().0),
            ),
        };
        profiles.push(ProfileListEntry {
            id: id.to_string(),
            name,
            problem,
        });
    }

    profiles.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    profiles.truncate(128);
    profiles
}

/// The name in a profile file that cannot be loaded, if it still has one.
fn name_in(path: &Path) -> Option<String> {
    let text = read_capped(path, MAX_PROFILE_JSON_BYTES).ok()?;
    let document: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = document.get("name")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Read and validate only the `active.json` pointer.
pub(super) fn read_active_pointer(profiles_dir: &Path) -> Result<ActivePointer, ProfileLoadError> {
    let path = profiles_dir.join(ACTIVE_FILE);
    let text = match read_capped(&path, MAX_ACTIVE_JSON_BYTES) {
        Err(ProfileLoadError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Err(ProfileLoadError::ActiveMissing);
        }
        other => other?,
    };
    let pointer: ActivePointer = serde_json::from_str(&text)?;
    validate_profile_id(&pointer.id)?;
    Ok(pointer)
}
