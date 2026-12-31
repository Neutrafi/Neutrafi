//! The microphone calibration files that the person imported.
//!
//! One JSON document each under `<app data>/microphones/<id>.json`, written
//! atomically. Which file is the default and which one belongs to which input
//! are choices of this computer, so they are in a file of their own beside the
//! folder and never sync.

use crate::{config::write_atomic, offload, CommandError};
use nf_room::MicCalibration;
use nf_sync::payload::{DocRef, Kind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, State};

/// Emitted after every change of the files or of the choices.
pub const MICROPHONES_EVENT: &str = "mics://changed";
/// Real files have a few hundred lines.
const MAX_TEXT_BYTES: usize = 512 * 1024;
const MAX_NAME_CHARS: usize = 120;
const MAX_FIELD_CHARS: usize = 255;

/// One calibration file, with what the lists show about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicFile {
    pub id: String,
    pub model: String,
    #[serde(default)]
    pub serial: Option<String>,
    /// 0, 30 or 90 degrees.
    #[serde(default)]
    pub orientation: Option<u16>,
    #[serde(default)]
    pub sensitivity_db: Option<f64>,
    #[serde(default)]
    pub range: String,
    #[serde(default)]
    pub points: u32,
    pub file_name: String,
    /// The text of the file, as it was imported.
    pub calibration_text: String,
    /// The paired phone that a calibration made in the app belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// ISO 8601 in UTC, so its order as text is the order in time.
    #[serde(default)]
    pub added_at: String,
}

/// The choices of this computer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Choices {
    default_id: Option<String>,
    /// Input uid to microphone file.
    by_input: BTreeMap<String, String>,
}

/// Everything that the screens show, the oldest file first.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicList {
    pub mics: Vec<MicFile>,
    pub default_id: Option<String>,
    pub by_input: BTreeMap<String, String>,
    /// Names of the files that are damaged or from a newer Neutrafi.
    pub unreadable: Vec<String>,
}

/// The library that an older version kept in the web view.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OldLibrary {
    /// Read one by one, so a damaged one does not stop the others.
    mics: Vec<serde_json::Value>,
    default_id: Option<String>,
    by_input: BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error)]
pub enum MicStoreError {
    #[error("That microphone file no longer exists. Choose another one.")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
    #[error("Your microphone files cannot be read or saved: {}. Check the Neutrafi data folder.", crate::saved_files::reason(.0))]
    Io(#[from] io::Error),
}

impl From<MicStoreError> for CommandError {
    fn from(error: MicStoreError) -> Self {
        let code = match &error {
            MicStoreError::NotFound => "mics.not_found",
            MicStoreError::Invalid(_) => "mics.invalid",
            MicStoreError::Io(_) => "io",
        };
        CommandError::new(code, error.to_string())
    }
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_safe_id(id: &str) -> bool {
    DocRef::new(Kind::Microphone, id).is_some()
}

/// The id itself, or a safe one in its place. It is always the same one, so an
/// import that was interrupted makes no second file.
fn safe_id(id: &str) -> String {
    if is_safe_id(id) {
        return id.to_string();
    }
    format!("mic-{}", &sha256_hex(id)[..16])
}

impl MicFile {
    /// The rules for every file, also for one from another computer.
    pub(crate) fn validate(&self) -> Result<(), MicStoreError> {
        let invalid = |what: &str| Err(MicStoreError::Invalid(what.to_string()));
        if !is_safe_id(&self.id) {
            return invalid("The id of the microphone file is not valid.");
        }
        let line = |text: &str, max: usize| {
            text.chars().count() <= max && !text.chars().any(char::is_control)
        };
        if self.model.trim().is_empty() || !line(&self.model, MAX_NAME_CHARS) {
            return invalid("The name of the microphone is not valid.");
        }
        let fields = [&self.range, &self.file_name, &self.added_at];
        let optional = [&self.serial, &self.phone_id];
        if !fields
            .into_iter()
            .chain(optional.into_iter().flatten())
            .all(|text| line(text, MAX_FIELD_CHARS))
        {
            return invalid("A text of the microphone file is not valid.");
        }
        if !matches!(self.orientation, None | Some(0 | 30 | 90))
            || self.sensitivity_db.is_some_and(|db| !db.is_finite())
        {
            return invalid("A number of the microphone file is not valid.");
        }
        if self.calibration_text.len() > MAX_TEXT_BYTES {
            return invalid("The microphone file is too large.");
        }
        if self
            .sha256
            .as_ref()
            .is_some_and(|sha256| *sha256 != sha256_hex(&self.calibration_text))
        {
            return invalid("The microphone file was changed or damaged.");
        }
        MicCalibration::parse(&self.calibration_text)
            .map(|_| ())
            .map_err(|error| MicStoreError::Invalid(format!("The microphone file: {error}.")))
    }

    pub(crate) fn to_text(&self) -> Result<String, MicStoreError> {
        let text = serde_json::to_string_pretty(self).map_err(io::Error::from)?;
        Ok(format!("{text}\n"))
    }

    /// What the web view sends, without what the rules for names do not allow: a
    /// calibration file may have any text in its header.
    fn tidy(mut self) -> Self {
        self.id = safe_id(&self.id);
        let line = |text: &str, max: usize| -> String {
            text.chars()
                .filter(|character| !character.is_control())
                .take(max)
                .collect()
        };
        self.model = line(&self.model, MAX_NAME_CHARS);
        if self.model.trim().is_empty() {
            self.model = "Microphone".to_string();
        }
        self.serial = self.serial.map(|text| line(&text, MAX_FIELD_CHARS));
        self.phone_id = self.phone_id.map(|text| line(&text, MAX_FIELD_CHARS));
        self.range = line(&self.range, MAX_FIELD_CHARS);
        self.file_name = line(&self.file_name, MAX_FIELD_CHARS);
        self.added_at = line(&self.added_at, MAX_FIELD_CHARS);
        self.sha256 = Some(sha256_hex(&self.calibration_text));
        self
    }
}

/// The files and the choices under one app data folder.
#[derive(Clone, Debug)]
pub struct MicStore {
    folder: PathBuf,
    choices: PathBuf,
    /// Shared by clones: held over each read, change and write.
    one: Arc<Mutex<()>>,
}

impl MicStore {
    pub fn new(app_data: &Path) -> Self {
        Self {
            folder: app_data.join("microphones"),
            choices: app_data.join("microphone-choices.json"),
            one: Arc::default(),
        }
    }

    /// The lock guards files, and every user reads them again.
    pub(crate) fn lock(&self) -> MutexGuard<'_, ()> {
        self.one.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    fn path(&self, id: &str) -> Result<PathBuf, MicStoreError> {
        if !is_safe_id(id) {
            return Err(MicStoreError::NotFound);
        }
        Ok(self.folder.join(format!("{id}.json")))
    }

    /// The text of every file, by id. For a name that is no id it is an error,
    /// as for a file that cannot be read. Hold the lock.
    pub(crate) fn texts(&self) -> io::Result<Vec<(String, io::Result<String>)>> {
        fs::create_dir_all(&self.folder)?;
        let mut texts = Vec::new();
        for item in fs::read_dir(&self.folder)? {
            let path = item?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy();
            texts.push((id.into_owned(), fs::read_to_string(&path)));
        }
        Ok(texts)
    }

    fn read_all(&self) -> io::Result<(Vec<MicFile>, Vec<String>)> {
        let mut mics = Vec::new();
        let mut unreadable = Vec::new();
        for (id, text) in self.texts()? {
            match text
                .map_err(MicStoreError::from)
                .and_then(|text| parse(&id, &text))
            {
                Ok(mic) => mics.push(mic),
                Err(error) => {
                    tracing::warn!("skipping the unreadable microphone file {id}: {error}");
                    unreadable.push(self.name_of_unreadable(&id));
                }
            }
        }
        mics.sort_by(|left, right| (&left.added_at, &left.id).cmp(&(&right.added_at, &right.id)));
        unreadable.sort();
        Ok((mics, unreadable))
    }

    /// The name that the person knows, if there is still one in the file.
    fn name_of_unreadable(&self, id: &str) -> String {
        fs::read_to_string(self.folder.join(format!("{id}.json")))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|file| Some(file["fileName"].as_str()?.to_string()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("{id}.json"))
    }

    pub fn list(&self) -> Result<MicList, MicStoreError> {
        let _one = self.lock();
        let (mics, unreadable) = self.read_all()?;
        let choices = self.read_choices()?;
        let is_here = |id: &String| mics.iter().any(|mic| mic.id == *id);
        Ok(MicList {
            default_id: choices.default_id.filter(|id| is_here(id)),
            by_input: choices.by_input,
            mics,
            unreadable,
        })
    }

    /// Missing or damaged choices are none: the person chooses again.
    fn read_choices(&self) -> io::Result<Choices> {
        match fs::read_to_string(&self.choices) {
            Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_else(|error| {
                tracing::warn!("The microphone choices are damaged: {error}");
                Choices::default()
            })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Choices::default()),
            Err(error) => Err(error),
        }
    }

    fn change_choices(&self, change: impl FnOnce(&mut Choices)) -> Result<(), MicStoreError> {
        let before = self.read_choices()?;
        let mut choices = before.clone();
        change(&mut choices);
        if choices != before {
            let text = serde_json::to_string_pretty(&choices).map_err(io::Error::from)?;
            write_atomic(&self.choices, format!("{text}\n"))?;
        }
        Ok(())
    }

    pub fn save(&self, mic: MicFile) -> Result<(), MicStoreError> {
        let mic = mic.tidy();
        mic.validate()?;
        let _one = self.lock();
        self.write(&mic)
    }

    /// Hold the lock.
    pub(crate) fn write(&self, mic: &MicFile) -> Result<(), MicStoreError> {
        Ok(write_atomic(&self.path(&mic.id)?, &mic.to_text()?)?)
    }

    /// The web view may still list a file of the old library: one that was
    /// never written, or was written under its safe id.
    pub fn delete(&self, id: &str) -> Result<(), MicStoreError> {
        let _one = self.lock();
        match self.remove(&safe_id(id)) {
            Err(MicStoreError::NotFound) => Ok(()),
            done => done,
        }
    }

    /// Delete a file and take it out of the choices. Without the default file,
    /// the oldest of the others becomes the default. Hold the lock.
    pub(crate) fn remove(&self, id: &str) -> Result<(), MicStoreError> {
        match fs::remove_file(self.path(id)?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(MicStoreError::NotFound)
            }
            removed => removed?,
        }
        let first = self.read_all()?.0.first().map(|mic| mic.id.clone());
        self.change_choices(|choices| {
            if choices.default_id.as_deref() == Some(id) {
                choices.default_id = first;
            }
            choices.by_input.retain(|_, mic| mic != id);
        })
    }

    pub fn set_default(&self, id: Option<String>) -> Result<(), MicStoreError> {
        let _one = self.lock();
        self.change_choices(|choices| choices.default_id = id)
    }

    /// Remember which file belongs to an input; `None` forgets it.
    pub fn remember_input(&self, input: String, id: Option<String>) -> Result<(), MicStoreError> {
        let _one = self.lock();
        self.change_choices(|choices| match id {
            Some(id) => {
                choices.by_input.insert(input, id);
            }
            None => {
                choices.by_input.remove(&input);
            }
        })
    }

    /// Whether the file is the default or belongs to an input here.
    pub(crate) fn is_chosen(&self, id: &str) -> bool {
        let _one = self.lock();
        // Unknown counts as chosen, so nothing goes without a question.
        self.read_choices().map_or(true, |choices| {
            choices.default_id.as_deref() == Some(id)
                || choices.by_input.values().any(|mic| mic == id)
        })
    }

    /// Let every choice of `from` be `to`.
    pub(crate) fn move_choices(&self, from: &str, to: &str) -> Result<(), MicStoreError> {
        let _one = self.lock();
        self.change_choices(|choices| {
            let named = choices
                .default_id
                .iter_mut()
                .chain(choices.by_input.values_mut());
            for mic in named.filter(|mic| *mic == from) {
                *mic = to.to_string();
            }
        })
    }

    /// Take over the library of an older version, and return the ids of the
    /// files that could not be written. A file whose text is damaged is written
    /// too, so it is counted as unreadable and not lost.
    ///
    /// The choices are taken only if there are none yet: after an interrupted
    /// import, this runs again and must not undo a later choice.
    fn import(&self, old: OldLibrary) -> Result<Vec<String>, MicStoreError> {
        let _one = self.lock();
        let mut moved = BTreeMap::new();
        let mut left = Vec::new();
        for old in old.mics {
            let id = old["id"].as_str().unwrap_or_default().to_string();
            // Also for a file that is left: it moves at the next start.
            moved.insert(id.clone(), safe_id(&id));
            let written = serde_json::from_value::<MicFile>(old)
                .map_err(|error| MicStoreError::Invalid(error.to_string()))
                .and_then(|mic| self.write(&mic.tidy()));
            if let Err(error) = written {
                tracing::warn!("A microphone file was not moved: {error}");
                left.push(id);
            }
        }
        if !self.choices.exists() {
            let choices = Choices {
                default_id: old.default_id.and_then(|id| moved.get(&id).cloned()),
                by_input: old
                    .by_input
                    .into_iter()
                    .filter_map(|(input, id)| Some((input, moved.get(&id)?.clone())))
                    .collect(),
            };
            let text = serde_json::to_string_pretty(&choices).map_err(io::Error::from)?;
            write_atomic(&self.choices, format!("{text}\n"))?;
        }
        Ok(left)
    }
}

/// Read a file whose name is `id`.
pub(crate) fn parse(id: &str, text: &str) -> Result<MicFile, MicStoreError> {
    let mic: MicFile = serde_json::from_str(text)
        .map_err(|error| MicStoreError::Invalid(format!("This is no microphone file: {error}.")))?;
    mic.validate()?;
    if mic.id != id {
        return Err(MicStoreError::Invalid(
            "The file has the name of another microphone file.".to_string(),
        ));
    }
    Ok(mic)
}

/// Run a command off the main thread. No screen waits for the result, so a
/// failure is a notice of its own.
async fn run<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce() -> Result<T, MicStoreError> + Send + 'static,
) -> Result<T, CommandError> {
    let done = offload(work).await;
    if let Err(error) = &done {
        let _ = app.emit(crate::output_fallback::OUTPUT_NOTICE_EVENT, &error.message);
    }
    done
}

/// Run a change and tell the windows, also after a failure: they show the change
/// already, and the event lets them read again what is on the disk.
async fn change<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce() -> Result<T, MicStoreError> + Send + 'static,
) -> Result<T, CommandError> {
    let changed = run(app, work).await;
    let _ = app.emit(MICROPHONES_EVENT, ());
    changed
}

#[tauri::command]
pub async fn mics_list(
    app: AppHandle,
    store: State<'_, MicStore>,
) -> Result<MicList, CommandError> {
    let store = store.inner().clone();
    run(&app, move || store.list()).await
}

#[tauri::command]
pub async fn mics_save(
    mic: MicFile,
    app: AppHandle,
    store: State<'_, MicStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    change(&app, move || store.save(mic)).await
}

#[tauri::command]
pub async fn mics_delete(
    id: String,
    app: AppHandle,
    store: State<'_, MicStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    change(&app, move || store.delete(&id)).await
}

#[tauri::command]
pub async fn mics_set_default(
    id: Option<String>,
    app: AppHandle,
    store: State<'_, MicStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    change(&app, move || store.set_default(id)).await
}

/// Remember which file belongs to an input, by its device uid.
#[tauri::command]
pub async fn mics_remember_input(
    input: String,
    id: Option<String>,
    app: AppHandle,
    store: State<'_, MicStore>,
) -> Result<(), CommandError> {
    let store = store.inner().clone();
    change(&app, move || store.remember_input(input, id)).await
}

/// Take over the library that an older version kept in the web view. Returns the
/// ids of the files that are not safely written, which the web view must keep.
#[tauri::command]
pub async fn mics_import(
    old: OldLibrary,
    app: AppHandle,
    store: State<'_, MicStore>,
) -> Result<Vec<String>, CommandError> {
    let store = store.inner().clone();
    change(&app, move || store.import(old)).await
}

#[cfg(test)]
pub(crate) mod tests;
