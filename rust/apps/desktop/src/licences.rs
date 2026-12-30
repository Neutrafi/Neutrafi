//! The licence texts of the libraries in this build, for Settings › About.
//! A release bundles the file that `rust/scripts/licences.py` writes, as
//! `tauri.release.conf.json` names it. A copy built by hand has none.

use crate::{AppHandle, CommandError};
use tauri::Manager;

#[tauri::command]
pub async fn licences_text(app: AppHandle) -> Result<Option<String>, CommandError> {
    let path = app
        .path()
        .resource_dir()
        .map_err(|error| CommandError::internal(format!("No resource folder: {error}")))?
        .join("licences.txt");
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(CommandError::internal(format!(
            "Cannot read {}: {error}",
            path.display()
        ))),
    }
}
