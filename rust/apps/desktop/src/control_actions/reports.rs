//! What the queries answer, as JSON.

use crate::correction_commands::CorrectionSnapshot;
use crate::volume_control;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct NamedRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeStatus {
    pub level: f32,
    pub percent: u32,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchReport {
    pub enabled: bool,
    pub bypassed: bool,
    /// What the main switch does to the sound now, such as "On · Target only".
    pub status: String,
}

impl SwitchReport {
    pub(super) fn new(sound: &CorrectionSnapshot, engine: &crate::AudioStatus) -> Self {
        Self {
            enabled: sound.settings.enabled,
            bypassed: sound.bypassed,
            status: sound.status(
                engine.running,
                engine.correction_faulted,
                engine.stepped_aside,
            ),
        }
    }
}

/// The part of the status that comes from the sound system, which can be
/// unable to answer while the rest is known.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsStatus {
    /// The output that plays: the rest of the report is about it.
    pub output: Option<NamedRef>,
    pub volume: Option<VolumeStatus>,
    pub mute: Option<bool>,
    /// Why the three above are missing, in plain words.
    pub outputs_error: Option<String>,
}

impl OutputsStatus {
    pub(super) fn new(
        output: Option<(String, String)>,
        change: volume_control::VolumeChange,
    ) -> Self {
        let level = change.level.clamp(0.0, 1.0);
        Self {
            output: output.map(|(id, name)| NamedRef { id, name }),
            volume: Some(VolumeStatus {
                level,
                percent: (level * 100.0).round() as u32,
                path: change.path,
            }),
            mute: Some(change.muted),
            outputs_error: None,
        }
    }

    pub(super) fn unknown(reason: impl Into<String>) -> Self {
        Self {
            outputs_error: Some(reason.into()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub version: String,
    #[serde(flatten)]
    pub outputs: OutputsStatus,
    pub neutrafi: SwitchReport,
    pub active_profile: Option<NamedRef>,
    pub engine: crate::AudioStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputListItem {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputListReport {
    pub active_id: Option<String>,
    pub outputs: Vec<OutputListItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppListItem {
    pub id: String,
    pub name: String,
    pub level: u32,
    pub muted: bool,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppListReport {
    pub apps: Vec<AppListItem>,
    pub per_app_volume: bool,
    pub per_app_mute: bool,
    pub detail: Option<String>,
}
