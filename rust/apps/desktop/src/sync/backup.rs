//! The backup file: one file with everything that syncs, for a person who wants
//! no account. `nf_sync::backup` holds the format and its limits.

use super::store::{keep_restored, system_and_outputs, FileStore, Holding, MAX_NAME_CHARS};
use crate::config::write_atomic;
use crate::diagnostics_commands::iso_utc;
use crate::eq_commands::offload;
use crate::CommandError;
use nf_sync::backup::{About, Backup, BackupError};
use nf_sync::engine::{Change, Choices, LocalStore, Problem};
use nf_sync::payload::Kind;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};

const EXTENSION: &str = "neutrafi-backup";
/// In the app data folder: this computer as it was before each restore.
const BEFORE_RESTORE: &str = "backups";
/// A longer list of what stayed out does not help.
const MAX_REASONS: usize = 5;

/// The file that the person opened last, until the next one.
#[derive(Default)]
pub(crate) struct OpenedBackup(Mutex<Option<Arc<Backup>>>);

/// What is in the file, before anything of it is used.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackupPreview {
    file_name: String,
    computer: String,
    created_at_ms: u64,
    sound: Sound,
    app_settings: bool,
    other_system: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Sound {
    #[serde(flatten)]
    holding: Holding,
    outputs: usize,
}

#[derive(Serialize)]
pub(crate) struct Saved {
    path: String,
    /// One sentence for each file of this computer that is not in the backup.
    missing: Vec<String>,
}

#[derive(Serialize)]
pub(crate) struct Restored {
    #[serde(flatten)]
    holding: Holding,
    /// One sentence for each thing that stayed out.
    problems: Vec<String>,
}

/// What a restore did, and where this computer is as it was before.
struct Done {
    restored: Restored,
    settings: usize,
    before: PathBuf,
}

/// Null if the person cancelled the dialog.
#[tauri::command]
pub(crate) async fn backup_save(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Option<Saved>, CommandError> {
    offload(move || -> Result<_, CommandError> {
        let date: String = iso_utc(now_ms() / 1000).chars().take(10).collect();
        let chosen = dialog(&app)
            .set_parent(&window)
            .set_file_name(format!("neutrafi-backup-{date}.{EXTENSION}"))
            .blocking_save_file();
        let Some(chosen) = chosen else {
            return Ok(None);
        };
        let path = chosen.into_path().map_err(not_a_path)?;
        let missing = save(&mut FileStore::for_backup(&app).map_err(io)?, &path)?;
        let path = path.display().to_string();
        Ok(Some(Saved { path, missing }))
    })
    .await
}

/// Reads `path`, or asks for a file. Null if the person cancelled the dialog.
#[tauri::command]
pub(crate) async fn backup_open(
    app: AppHandle,
    window: WebviewWindow,
    path: Option<PathBuf>,
) -> Result<Option<BackupPreview>, CommandError> {
    offload(move || -> Result<_, CommandError> {
        let path = match path {
            Some(path) => path,
            None => match choose_file(&app, &window) {
                Some(chosen) => chosen.into_path().map_err(not_a_path)?,
                None => return Ok(None),
            },
        };
        let backup = read_file(&path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        opened(&app.state(), &name, backup).map(Some)
    })
    .await
}

/// A file that was dropped on the window. The page has its content, not its path.
#[tauri::command]
pub(crate) async fn backup_open_dropped(
    app: AppHandle,
    file_name: String,
    data: Vec<u8>,
) -> Result<BackupPreview, CommandError> {
    offload(move || opened(&app.state(), &file_name, read(Cursor::new(data))?)).await
}

/// Restore the file that was opened last.
#[tauri::command]
pub(crate) async fn backup_restore(
    app: AppHandle,
    opened: State<'_, OpenedBackup>,
    your_sound: bool,
    app_settings: bool,
) -> Result<Restored, CommandError> {
    let backup = opened
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let backup = backup.ok_or_else(|| {
        CommandError::new(
            "backup.not_open",
            "Open the backup file again, then restore it.",
        )
    })?;
    let choices = Choices {
        sound: your_sound,
        settings: app_settings,
    };
    let done = offload(move || {
        let mut store = FileStore::for_backup(&app).map_err(io)?;
        restore(&mut store, &backup, choices)
    })
    .await?;
    Ok(done.restored)
}

/// `neutrafi backup save`
pub(crate) async fn save_to(app: &AppHandle, path: String) -> Result<Value, CommandError> {
    let app = app.clone();
    offload(move || {
        let mut store = FileStore::for_backup(&app).map_err(io)?;
        let missing = save(&mut store, Path::new(&path))?;
        Ok::<_, CommandError>(json!({ "file": path, "missing": missing }))
    })
    .await
}

/// `neutrafi backup restore`, with both parts of the file.
pub(crate) async fn restore_from(app: &AppHandle, path: String) -> Result<Value, CommandError> {
    let app = app.clone();
    offload(move || {
        let backup = read_file(Path::new(&path))?;
        let choices = Choices {
            sound: true,
            settings: true,
        };
        let done = restore(
            &mut FileStore::for_backup(&app).map_err(io)?,
            &backup,
            choices,
        )?;
        Ok::<_, CommandError>(json!({
            "restored": done.restored.holding,
            "problems": done.restored.problems,
            "settings": done.settings,
            "before": done.before.display().to_string(),
        }))
    })
    .await
}

fn dialog(app: &AppHandle) -> FileDialogBuilder<tauri::Wry> {
    let dialog = app.dialog().file();
    dialog.add_filter("Neutrafi backup", &[EXTENSION])
}

/// Null if the person cancelled it.
fn choose_file(app: &AppHandle, window: &WebviewWindow) -> Option<FilePath> {
    let dialog = dialog(app);
    // The open dialog of the plug-in has no parent on Linux either.
    #[cfg(any(windows, target_os = "macos"))]
    let dialog = dialog.set_parent(window);
    #[cfg(target_os = "linux")]
    let _ = window;
    dialog.blocking_pick_file()
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

fn io(message: String) -> CommandError {
    CommandError::new("io", message)
}

fn not_a_path(error: impl std::fmt::Display) -> CommandError {
    io(format!("Neutrafi cannot use this place: {error}."))
}

fn refused(error: BackupError) -> CommandError {
    let code = match error {
        BackupError::NotABackup => "backup.not_a_backup",
        BackupError::Damaged => "backup.damaged",
        BackupError::Newer => "backup.newer",
        BackupError::TooLarge => "backup.too_large",
        BackupError::Io(_) => "io",
    };
    CommandError::new(code, error.to_string())
}

/// Write everything here into the file, and return what is not in it. The old
/// file stays if this fails.
fn save(store: &mut FileStore, path: &Path) -> Result<Vec<String>, CommandError> {
    let here = store.list().map_err(io)?;
    let about = About {
        created_at_ms: now_ms(),
        computer: store.name(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    let mut file = Cursor::new(Vec::new());
    Backup::write(&mut file, &about, &here.documents).map_err(refused)?;
    write_atomic(path, file.into_inner())
        .map_err(|error| io(format!("{} could not be saved: {error}.", path.display())))?;
    let missing = here.unreadable.iter().map(|doc| {
        format!(
            "The file of “{}” is damaged, so the backup does not have it.",
            doc.id()
        )
    });
    Ok(shorten(missing.collect()))
}

fn read_file(path: &Path) -> Result<Backup, CommandError> {
    let failed = |error| io(format!("{} could not be read: {error}.", path.display()));
    // Opening a pipe waits until somebody writes to it.
    if !path.metadata().map_err(failed)?.is_file() {
        return Err(refused(BackupError::NotABackup));
    }
    read(std::fs::File::open(path).map_err(failed)?)
}

fn read(file: impl Read + Seek) -> Result<Backup, CommandError> {
    let backup = Backup::read(file).map_err(refused)?;
    let name = &backup.about.computer;
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(refused(BackupError::Damaged));
    }
    Ok(backup)
}

fn opened(
    last: &OpenedBackup,
    file_name: &str,
    backup: Backup,
) -> Result<BackupPreview, CommandError> {
    let preview = preview(file_name, &backup);
    *last.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(backup));
    Ok(preview)
}

fn preview(file_name: &str, backup: &Backup) -> BackupPreview {
    let computers = backup.documents.iter().filter_map(system_and_outputs);
    let (systems, outputs): (Vec<_>, Vec<_>) = computers.unzip();
    let kinds = || backup.documents.iter().map(|document| document.doc.kind());
    BackupPreview {
        file_name: file_name.chars().take(MAX_NAME_CHARS).collect(),
        computer: backup.about.computer.clone(),
        created_at_ms: backup.about.created_at_ms,
        sound: Sound {
            holding: Holding::of(kinds()),
            outputs: outputs.iter().sum(),
        },
        app_settings: kinds().any(|kind| kind == Kind::Settings),
        other_system: systems.iter().any(|system| system != std::env::consts::OS),
    }
}

/// Bring the file in. The page promises two things: no sound here is replaced,
/// which is a rule of [`Backup::restore`], and there is a way back, so without a
/// backup of this computer nothing is restored.
fn restore(store: &mut FileStore, backup: &Backup, choices: Choices) -> Result<Done, CommandError> {
    if store.is_busy() {
        return Err(CommandError::new(
            "backup.busy",
            "A measurement or a comparison is running. Finish it, then restore the backup.",
        ));
    }
    let time = now_ms();
    let name = format!("before-restore-{}-{:03}", iso_utc(time / 1000), time % 1000);
    let folder = store.app_data().join(BEFORE_RESTORE);
    let before = folder.join(format!("{}.{EXTENSION}", name.replace(':', "-")));
    save(store, &before).map_err(|error| {
        CommandError::new(
            "backup.no_way_back",
            format!(
                "Neutrafi could not save a backup of this computer first, so nothing was restored. {}",
                error.message
            ),
        )
    })?;

    let system = store.system();
    let restored = backup.restore(store, system, choices).map_err(io)?;
    let mut reasons: Vec<String> = Vec::new();
    if choices.sound && !restored.computers.is_empty() {
        let kept = keep_restored(store.files(), &restored.computers, &restored.copies);
        reasons.extend(kept.err());
    }
    reasons.extend(backup.problems.iter().chain(&restored.problems).map(reason));
    let kinds: Vec<Kind> = restored
        .changes
        .iter()
        .filter_map(|change| match change {
            Change::Taken { document, .. } => Some(document.doc.kind()),
            _ => None,
        })
        .collect();
    Ok(Done {
        settings: kinds.iter().filter(|kind| **kind == Kind::Settings).count(),
        restored: Restored {
            holding: Holding::of(kinds.into_iter()),
            problems: shorten(reasons),
        },
        before,
    })
}

fn shorten(mut reasons: Vec<String>) -> Vec<String> {
    let more = reasons.len().saturating_sub(MAX_REASONS);
    if more > 0 {
        reasons.truncate(MAX_REASONS);
        reasons.push(format!("And {more} more."));
    }
    reasons
}

/// One sentence for what stayed out.
fn reason(problem: &Problem) -> String {
    let named = |name: Option<&String>| match name {
        Some(name) if !name.is_empty() => format!("“{name}”"),
        _ => "One item".to_owned(),
    };
    match problem {
        Problem::Newer { name, .. } => format!(
            "{} is from a newer version of Neutrafi. Update Neutrafi, then restore again.",
            named(name.as_ref())
        ),
        Problem::Damaged { name, reason, .. } => {
            format!("{} is not valid: {reason}", named(name.as_ref()))
        }
        Problem::Unreadable(doc) => format!(
            "The file of “{}” on this computer is damaged, so it stays as it is.",
            doc.id()
        ),
        Problem::NotSaved { name, reason, .. } => {
            format!("{} could not be saved: {reason}", named(Some(name)))
        }
        Problem::TooLarge { name, .. } => format!("{} is too large.", named(Some(name))),
        Problem::Full => "There is no room for more.".to_owned(),
    }
}

#[cfg(test)]
mod tests;
