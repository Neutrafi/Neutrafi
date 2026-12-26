//! The files of this computer, as the sync and the backup file see them.
//!
//! Each kind of document has a module. All of them follow the same rules:
//!
//! * `list` gives the text as it is in the file. `check` gives the text that
//!   this app writes for the same content, and that is what `write` stores, so
//!   the text of a document is the same from then on, on every system.
//! * A document from outside passes the import rules of its file and the ones
//!   here: a size, no control characters, no newer schema, and an id that is
//!   the name of the file.
//! * The comparison with the expected content and the write are under the lock
//!   that the app's own writers of these files take.
//!
//! Everything here reads files and may wait: call it from a blocking thread.

mod computer;
mod eqs;
mod microphones;
mod offers;
mod profiles;
mod settings;
mod uses;

pub(crate) use computer::{keep_restored, system_and_outputs, this_computer};
pub(crate) use offers::{output_offers, take_output_sounds};
pub(crate) use uses::{is_busy, outputs_using, plays_now};

use crate::config::ConfigManager;
use crate::config::ConfigSnapshot;
use crate::correction_commands::CorrectionControl;
use crate::eq_library_commands::EqLibraryStore;
use crate::mic_library::MicStore;
use crate::profile_store::ProfileStore;
use crate::AppState;
use nf_sync::engine::{LocalDocuments, LocalStore, Refused, SyncState, WriteError};
use nf_sync::payload::{DocRef, Document, Kind};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter, Manager};

/// More than any document of the app, for a file here and for one from outside.
const MAX_DOCUMENT_BYTES: u64 = 8 * 1024 * 1024;
pub(super) const MAX_NAME_CHARS: usize = 255;

/// What the windows, the tray and the paired phones have to hear.
pub(crate) enum Told<'a> {
    /// The list of the profiles or of the EQ library.
    Lists,
    /// What an output sounds like.
    Sound,
    Microphones,
    /// A section of config.toml.
    Settings(&'a str, &'a ConfigSnapshot),
}

/// Where the files are, and what of the running app they need. A test makes one
/// for each computer that it plays.
pub(crate) struct Files {
    app_data: PathBuf,
    profiles: ProfileStore,
    eqs: EqLibraryStore,
    mics: MicStore,
    config: ConfigManager,
    control: Arc<Mutex<CorrectionControl>>,
    /// `macos`, `windows` or `linux`
    system: &'static str,
    tell: Box<dyn Fn(Told<'_>) + Send>,
    is_busy: Box<dyn Fn() -> bool + Send>,
    /// Ids of the paired phones.
    phones: Box<dyn Fn() -> Vec<String> + Send>,
}

impl Files {
    pub(crate) fn of(app: &AppHandle) -> Result<Self, String> {
        let app_data = app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?;
        let (telling, asking, phoning) = (app.clone(), app.clone(), app.clone());
        Ok(Self {
            app_data,
            profiles: app.state::<ProfileStore>().inner().clone(),
            eqs: app.state::<EqLibraryStore>().inner().clone(),
            mics: app.state::<MicStore>().inner().clone(),
            config: crate::config::manager(app),
            control: app.state::<AppState>().correction.clone(),
            system: std::env::consts::OS,
            tell: Box::new(move |told| match told {
                Told::Lists => crate::profile_commands::notify_profile_activated(&telling),
                Told::Sound => crate::correction_commands::announce_sound(&telling),
                Told::Microphones => {
                    let _ = telling.emit(crate::mic_library::MICROPHONES_EVENT, ());
                }
                Told::Settings(section, snapshot) => {
                    crate::config::publish_saved(&telling, section, snapshot);
                }
            }),
            is_busy: Box::new(move || is_busy(&asking)),
            phones: Box::new(move || uses::paired_phones(&phoning)),
        })
    }

    /// Nothing panics while the control is held half changed.
    fn control(&self) -> MutexGuard<'_, CorrectionControl> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, told: Told<'_>) {
        (self.tell)(told);
    }
}

/// Saves what the engine has to know after a restart.
pub(crate) type Remember = Box<dyn FnMut(&SyncState) -> Result<(), String> + Send>;

/// The [`LocalStore`] of the app.
pub(crate) struct FileStore {
    files: Files,
    computer_id: String,
    device_id: Option<String>,
    remember: Remember,
}

impl FileStore {
    /// `device_id` is the id of this sign-in on the server, which the
    /// `computer` document carries for the list of computers.
    pub(crate) fn new(
        app: &AppHandle,
        device_id: Option<String>,
        remember: Remember,
    ) -> Result<Self, String> {
        Self::on(Files::of(app)?, device_id, remember)
    }

    fn on(files: Files, device_id: Option<String>, remember: Remember) -> Result<Self, String> {
        Ok(Self {
            computer_id: computer::id(&files.app_data)?,
            files,
            device_id,
            remember,
        })
    }

    /// A store for the backup file, which has nothing to remember.
    pub(crate) fn for_backup(app: &AppHandle) -> Result<Self, String> {
        Self::new(app, None, Box::new(|_| Ok(())))
    }

    pub(crate) fn files(&self) -> &Files {
        &self.files
    }

    /// The name of this computer.
    pub(super) fn name(&self) -> String {
        computer::name()
    }

    pub(super) fn app_data(&self) -> &Path {
        &self.files.app_data
    }

    pub(super) fn system(&self) -> &'static str {
        self.files.system
    }

    pub(super) fn is_busy(&self) -> bool {
        (self.files.is_busy)()
    }
}

impl LocalStore for FileStore {
    fn list(&mut self) -> Result<LocalDocuments, String> {
        let mut found = LocalDocuments::default();
        profiles::list(&self.files, &mut found)?;
        eqs::list(&self.files, &mut found)?;
        microphones::list(&self.files, &mut found)?;
        settings::list(&self.files, &mut found);
        found.documents.push(computer::document(
            &self.files,
            &self.computer_id,
            self.device_id.as_deref(),
        )?);
        Ok(found)
    }

    fn check(&mut self, document: &Document) -> Result<Document, Refused> {
        check(document)
    }

    fn same(&mut self, ours: &Document, theirs: &Document) -> bool {
        let content = |document: &Document| match document.doc.kind() {
            Kind::Eq => eqs::without_time(document),
            _ => check(document),
        };
        content(ours).is_ok_and(|ours| content(theirs) == Ok(ours))
    }

    fn renamed(
        &mut self,
        document: &Document,
        id: &DocRef,
        name: &str,
    ) -> Result<Document, Refused> {
        check_all(document)?;
        match document.doc.kind() {
            Kind::Profile => profiles::renamed(document, id, name),
            Kind::Eq => eqs::renamed(document, id, name),
            Kind::Microphone => microphones::renamed(document, id, name),
            Kind::Settings | Kind::Computer => Err(invalid("There is only one of this.")),
        }
    }

    fn write(
        &mut self,
        document: &Document,
        expected: Option<&Document>,
    ) -> Result<Document, WriteError> {
        self.may_write(&document.doc)?;
        let checked = check(document).map_err(not_written)?;
        match document.doc.kind() {
            Kind::Profile => profiles::write(&self.files, &checked, expected),
            Kind::Eq => eqs::write(&self.files, &checked, expected),
            Kind::Microphone => microphones::write(&self.files, &checked, expected),
            Kind::Settings => settings::write(&self.files, &checked, expected),
            Kind::Computer => Err(failed("A computer only writes its own description.")),
        }?;
        Ok(checked)
    }

    fn delete(&mut self, expected: &Document) -> Result<(), WriteError> {
        self.may_write(&expected.doc)?;
        match expected.doc.kind() {
            Kind::Profile => profiles::delete(&self.files, expected),
            Kind::Eq => eqs::delete(&self.files, expected),
            Kind::Microphone => microphones::delete(&self.files, expected),
            Kind::Settings | Kind::Computer => Err(failed("Settings cannot be deleted.")),
        }
    }

    fn in_use(&mut self, doc: &DocRef) -> bool {
        uses::in_use(&self.files, doc)
    }

    fn move_uses(&mut self, from: &DocRef, to: &DocRef) -> Result<(), WriteError> {
        self.may_write(to)?;
        uses::move_uses(&self.files, from, to)
    }

    fn remember(&mut self, state: &SyncState) -> Result<(), String> {
        (self.remember)(state)
    }
}

impl FileStore {
    fn may_write(&self, doc: &DocRef) -> Result<(), WriteError> {
        if self.is_busy() {
            return Err(WriteError::Busy);
        }
        // Windows gives such a file to a device, and what was written is gone.
        if self.files.system == "windows" && is_windows_device(doc.id()) {
            return Err(failed(format!(
                "Windows keeps the name “{}” for itself, so this cannot be saved on this computer.",
                doc.id()
            )));
        }
        Ok(())
    }
}

/// Names that Windows takes for a device in every folder, with any extension.
fn is_windows_device(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let port = id.strip_prefix("com").or_else(|| id.strip_prefix("lpt"));
    matches!(id.as_str(), "con" | "prn" | "aux" | "nul")
        || port.is_some_and(|number| number.len() == 1 && number.as_bytes()[0].is_ascii_digit())
}

fn check(document: &Document) -> Result<Document, Refused> {
    check_all(document)?;
    match document.doc.kind() {
        Kind::Profile => profiles::check(document),
        Kind::Eq => eqs::check(document),
        Kind::Microphone => microphones::check(document),
        Kind::Settings => settings::check(document),
        Kind::Computer => computer::check(document),
    }
}

/// The rules for every part of every kind.
fn check_all(document: &Document) -> Result<(), Refused> {
    let bytes: u64 = document.parts.values().map(|text| text.len() as u64).sum();
    if bytes > MAX_DOCUMENT_BYTES {
        return Err(invalid("It is too large."));
    }
    for text in document.parts.values() {
        let value: Value = serde_json::from_str(text).map_err(|_| invalid("It is damaged."))?;
        // A part without a version counts as 1.
        if value["schemaVersion"]
            .as_u64()
            .is_some_and(|version| version > 1)
        {
            return Err(Refused::Newer);
        }
        if !is_plain(&value) {
            return Err(invalid("It contains control characters."));
        }
    }
    Ok(())
}

/// Whether no text in it has control characters. Lines and tabs are allowed: a
/// microphone file is one text.
fn is_plain(value: &Value) -> bool {
    let plain = |text: &str| {
        text.chars()
            .all(|character| !character.is_control() || matches!(character, '\n' | '\r' | '\t'))
    };
    match value {
        Value::String(text) => plain(text),
        Value::Array(items) => items.iter().all(is_plain),
        Value::Object(fields) => fields
            .iter()
            .all(|(name, value)| plain(name) && is_plain(value)),
        _ => true,
    }
}

/// A name for lists and notices.
fn check_name(name: &str) -> Result<(), Refused> {
    let fits = !name.trim().is_empty() && name.chars().count() <= MAX_NAME_CHARS;
    if !fits || name.chars().any(char::is_control) {
        return Err(invalid("Its name is not valid."));
    }
    Ok(())
}

fn part<'a>(document: &'a Document, name: &str) -> Result<&'a str, Refused> {
    let text = document.parts.get(name).map(String::as_str);
    text.ok_or_else(|| invalid("It is not complete."))
}

/// A document with one part.
fn single(doc: DocRef, name: &str, part: &str, text: String) -> Document {
    Document {
        doc,
        name: name.to_owned(),
        parts: BTreeMap::from([(part.to_owned(), text)]),
    }
}

fn invalid(reason: impl Display) -> Refused {
    Refused::Invalid(reason.to_string())
}

fn failed(reason: impl Display) -> WriteError {
    WriteError::Failed(reason.to_string())
}

/// Checked before, unless somebody else changed the document in between.
fn not_written(refused: Refused) -> WriteError {
    failed(match refused {
        Refused::Newer => "A newer version of Neutrafi saved this. Update Neutrafi.".to_owned(),
        Refused::Invalid(reason) => reason,
    })
}

/// Read a file here, up to the size that a document may have.
fn read_text(path: &Path) -> std::io::Result<String> {
    let mut text = String::new();
    let mut file = std::fs::File::open(path)?.take(MAX_DOCUMENT_BYTES + 1);
    file.read_to_string(&mut text)?;
    if text.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(std::io::Error::other("the file is too large"));
    }
    Ok(text)
}

/// Read every `<id>.json` of a folder with `read`. `skip` names the files that
/// are no documents. A folder that cannot be read is an error, because a missing
/// document counts as deleted.
fn list_folder(
    folder: &Path,
    kind: Kind,
    skip: impl Fn(&str) -> bool,
    read: impl Fn(&DocRef, &Path) -> Result<Document, String>,
    found: &mut LocalDocuments,
) -> Result<(), String> {
    let error = |error: std::io::Error| {
        format!(
            "Neutrafi cannot read the folder {}: {error}.",
            folder.display()
        )
    };
    std::fs::create_dir_all(folder).map_err(error)?;
    let mut paths = Vec::new();
    for item in std::fs::read_dir(folder).map_err(error)? {
        paths.push(item.map_err(error)?.path());
    }
    paths.sort();
    for path in paths {
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let id = path.file_stem().unwrap_or_default().to_string_lossy();
        if skip(&id) {
            continue;
        }
        let Some(doc) = DocRef::new(kind, &id) else {
            tracing::warn!("{} does not sync: its name is no id", path.display());
            continue;
        };
        match read(&doc, &path) {
            Ok(document) => found.documents.push(document),
            Err(reason) => {
                tracing::warn!("{} cannot be read: {reason}", path.display());
                found.unreadable.push(doc);
            }
        }
    }
    Ok(())
}

/// Nothing but the expected document may be replaced.
fn expect(now: Option<&Document>, expected: Option<&Document>) -> Result<(), WriteError> {
    (now == expected).then_some(()).ok_or(WriteError::Changed)
}

/// Read the document that a write is about to replace.
fn there(
    path: &Path,
    read: impl FnOnce() -> Result<Document, String>,
) -> Result<Option<Document>, WriteError> {
    if !path.exists() {
        return Ok(None);
    }
    // Also a file of another id: some systems ignore the case of a file name.
    read().map(Some).map_err(|reason| {
        failed(format!(
            "The file {} is in the way: {reason}",
            path.display()
        ))
    })
}

/// How much there is of the kinds that a person counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Holding {
    pub(crate) profiles: usize,
    pub(crate) eqs: usize,
    pub(crate) microphones: usize,
}

impl Holding {
    pub(crate) fn of(kinds: impl Iterator<Item = Kind>) -> Self {
        let mut holding = Self::default();
        for kind in kinds {
            match kind {
                Kind::Profile => holding.profiles += 1,
                Kind::Eq => holding.eqs += 1,
                Kind::Microphone => holding.microphones += 1,
                Kind::Settings | Kind::Computer => {}
            }
        }
        holding
    }
}

#[cfg(test)]
pub(super) mod tests;
