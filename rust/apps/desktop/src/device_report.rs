//! "Save device report…": writes the report on one USB device to the file the
//! user chose, and gives the link to the issue form for it. `nf-devices` reads
//! the device and takes the serial number out; this adds the app's version and
//! system and passes all of it through the redactor. Nothing is sent.

use crate::diagnostics_commands::{
    current_report, resolve_report_path, suggested_path, ReportPathSuggestion,
};
use crate::host_commands::home_dir;
use crate::redact::Redactor;
use crate::{issue_link, CommandError};
use nf_devices::{DeviceReport, ReportHeader};
use serde::Serialize;
use std::path::Path;
use tauri::AppHandle;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceReportFile {
    pub path: String,
    pub issue_url: String,
}

#[tauri::command]
pub fn device_report_path() -> ReportPathSuggestion {
    suggested_path("Neutrafi-device-report", "md")
}

#[tauri::command]
pub async fn device_report_export(
    app: AppHandle,
    device_id: String,
    path: String,
) -> Result<DeviceReportFile, CommandError> {
    // It reads files and the system's device lists, so not on the main thread.
    tauri::async_runtime::spawn_blocking(move || export(&app, &device_id, &path))
        .await
        .map_err(|error| CommandError::internal(format!("device report failed: {error}")))?
}

fn export(app: &AppHandle, device_id: &str, path: &str) -> Result<DeviceReportFile, CommandError> {
    let redactor = Redactor::from_environment();
    let destination =
        resolve_report_path(path, home_dir().as_deref().and_then(Path::to_str), ".md")?;
    // The bug report already knows the version, the system and the time.
    let about = current_report(app, &[], &redactor);
    let system = format!(
        "{} {}, {}",
        about.system.platform, about.system.os_version, about.system.arch
    );
    let report = nf_devices::device_report(
        crate::device_commands::service().backend(),
        device_id,
        &ReportHeader {
            version: &about.app.version,
            system: &system,
            date: &about.generated_at,
        },
    )?;
    let issue_url = write(
        &destination,
        &report,
        &redactor,
        &about.app.version,
        &system,
    )?;
    Ok(DeviceReportFile {
        path: destination.display().to_string(),
        issue_url,
    })
}

/// Writes the redacted file and returns the link for it.
fn write(
    destination: &Path,
    report: &DeviceReport,
    redactor: &Redactor,
    version: &str,
    system: &str,
) -> Result<String, CommandError> {
    std::fs::write(destination, redactor.apply(&report.text))
        .map_err(|error| CommandError::new("io", format!("could not write the report: {error}")))?;
    Ok(issue_link::device_report_url(
        version,
        system,
        &redactor.apply(&report.device),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_and_the_link_name_no_account_folder_or_address() {
        let folder = std::env::temp_dir().join(format!("nf-device-report-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let destination = folder.join("report.md");
        let report = DeviceReport {
            text: "open /home/sam/x by sam, sam@example.org\n27b0ed01\n".to_string(),
            device: "2708:0008 sam's iD14 of sam@example.org".to_string(),
        };
        let redactor = Redactor::new(Some("/home/sam"), Some("sam"));
        let link = write(&destination, &report, &redactor, "0.1.0", "Linux").expect("written");
        let text = std::fs::read_to_string(&destination).expect("read");
        std::fs::remove_dir_all(&folder).expect("clean");
        assert_eq!(text, "open ~/x by <user>, <email>\n27b0ed01\n");
        assert!(!link.contains("example.org"), "{link}");
    }
}
