//! The backup file, SYNC.md section 8.

use crate::engine::{save_copy, Change, Choices, LocalStore, Problem, Refused, WriteError};
use crate::payload::{DocRef, Document, Kind, Payload, PayloadError, Seen};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The backup format that this version reads and writes.
const FORMAT: u32 = 1;
const ABOUT_NAME: &str = "backup.json";
/// Limits for reading. A small file can claim to hold a huge one. An entry of a
/// ZIP file takes at least 46 bytes, so the first limit also bounds their number.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ABOUT_BYTES: u64 = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("This is not a Neutrafi backup file.")]
    NotABackup,
    #[error("This backup file is damaged. Use another one.")]
    Damaged,
    #[error("A newer version of Neutrafi made this backup. Update Neutrafi, then restore it.")]
    Newer,
    #[error("This is too large for a backup file.")]
    TooLarge,
    #[error("The backup file could not be read or written: {0}.")]
    Io(#[from] std::io::Error),
}

/// Who made a backup, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub created_at_ms: u64,
    pub computer: String,
    pub app_version: String,
}

#[derive(Serialize, Deserialize)]
struct AboutText {
    format: u32,
    #[serde(flatten)]
    about: About,
}

pub struct Backup {
    pub about: About,
    pub documents: Vec<Document>,
    /// Documents of the file that this version cannot read.
    pub problems: Vec<Problem>,
}

/// What [`Backup::restore`] did.
#[derive(Default)]
pub struct Restored {
    /// All of them are new here, apart from settings.
    pub changes: Vec<Change>,
    pub problems: Vec<Problem>,
    /// The id here of each document that came in as a copy, by its id in the file.
    pub copies: BTreeMap<DocRef, DocRef>,
    /// The `computer` documents of the file. The app offers their sounds like
    /// the ones of a computer of the account.
    pub computers: Vec<Document>,
}

impl Backup {
    /// Write everything that [`LocalStore::list`] returns into a file. It is
    /// **not encrypted**, and the app has to say so.
    pub fn write(
        file: impl Write + Seek,
        about: &About,
        documents: &[Document],
    ) -> Result<(), BackupError> {
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut add = |name: String, text: &[u8]| -> Result<(), BackupError> {
            zip.start_file(name, options)
                .map_err(std::io::Error::from)?;
            Ok(zip.write_all(text)?)
        };
        let head = AboutText {
            format: FORMAT,
            about: about.clone(),
        };
        add(ABOUT_NAME.to_owned(), &json(serde_json::to_vec(&head))?)?;
        let mut total = 0;
        for (number, document) in documents.iter().enumerate() {
            let payload = Payload {
                doc: document.doc.clone(),
                name: document.name.clone(),
                saved_at_ms: about.created_at_ms,
                saved_by: about.computer.clone(),
                seen: Seen::default(),
                parts: Some(document.parts.clone()),
            };
            let text = json(payload.to_json())?;
            // What this writes can be read again.
            total += text.len() as u64;
            if total > MAX_TOTAL_BYTES {
                return Err(BackupError::TooLarge);
            }
            add(format!("documents/{}.json", number + 1), &text)?;
        }
        let mut file = zip.finish().map_err(std::io::Error::from)?;
        if file.stream_position()? > MAX_FILE_BYTES {
            return Err(BackupError::TooLarge);
        }
        Ok(file.flush()?)
    }

    /// Read a file that a person chose. It may come from anyone.
    pub fn read(mut file: impl Read + Seek) -> Result<Self, BackupError> {
        if file.seek(SeekFrom::End(0))? > MAX_FILE_BYTES {
            return Err(BackupError::TooLarge);
        }
        let mut start = Vec::new();
        file.rewind()?;
        file.by_ref().take(4).read_to_end(&mut start)?;
        if start != b"PK\x03\x04" {
            return Err(BackupError::NotABackup);
        }
        let mut zip = ZipArchive::new(file).map_err(|_| BackupError::Damaged)?;
        if zip.index_for_name(ABOUT_NAME).is_none() {
            return Err(BackupError::NotABackup);
        }
        let about = zip.by_name(ABOUT_NAME).map_err(|_| BackupError::Damaged)?;
        let about = limited(about, MAX_ABOUT_BYTES)?;
        let about: serde_json::Value =
            serde_json::from_slice(&about).map_err(|_| BackupError::Damaged)?;
        match about["format"].as_u64() {
            Some(format) if format == u64::from(FORMAT) => {}
            Some(format) if format > u64::from(FORMAT) => return Err(BackupError::Newer),
            _ => return Err(BackupError::Damaged),
        }
        let about = About::deserialize(about).map_err(|_| BackupError::Damaged)?;

        let mut backup = Self {
            about,
            documents: Vec::new(),
            problems: Vec::new(),
        };
        let mut left = MAX_TOTAL_BYTES;
        for index in 0..zip.len() {
            let entry = zip.by_index(index).map_err(|_| BackupError::Damaged)?;
            let is_document = entry
                .name()
                .is_ok_and(|name| name.starts_with("documents/") && name.ends_with(".json"));
            if !is_document {
                continue;
            }
            let text = limited(entry, left)?;
            left -= text.len() as u64;
            match Payload::from_json(&text) {
                // A backup has no deletions, and one deletes nothing.
                Ok(payload) => backup.documents.extend(payload.document()),
                Err(PayloadError::Newer { name, saved_by }) => {
                    backup.problems.push(Problem::Newer { name, saved_by });
                }
                Err(error) => backup.problems.push(Problem::Damaged {
                    doc: None,
                    name: None,
                    reason: error.to_string(),
                }),
            }
        }
        Ok(backup)
    }

    /// Bring the documents of the file to this computer. Nothing here is
    /// replaced, renamed or deleted, apart from the settings if the person
    /// chose them. A sync later uploads what is new, like any other document.
    ///
    /// `system` is the one of this computer: `macos`, `windows` or `linux`.
    pub fn restore(
        &self,
        store: &mut dyn LocalStore,
        system: &str,
        choices: Choices,
    ) -> Result<Restored, String> {
        let here = store.list()?;
        let mut restored = Restored::default();
        for theirs in &self.documents {
            let doc = &theirs.doc;
            if !choices.include(doc.kind()) || !doc.fits(system) {
                continue;
            }
            if doc.kind() == Kind::Computer {
                restored.computers.push(theirs.clone());
                continue;
            }
            if here.unreadable.contains(doc) {
                restored.problems.push(Problem::Unreadable(doc.clone()));
                continue;
            }
            let theirs = match store.check(theirs) {
                Ok(theirs) => theirs,
                Err(Refused::Newer) => {
                    restored.problems.push(Problem::Newer {
                        name: Some(theirs.name.clone()),
                        saved_by: Some(self.about.computer.clone()),
                    });
                    continue;
                }
                Err(Refused::Invalid(reason)) => {
                    restored.problems.push(Problem::Damaged {
                        doc: Some(doc.clone()),
                        name: Some(theirs.name.clone()),
                        reason,
                    });
                    continue;
                }
            };
            let ours = here.documents.iter().find(|ours| ours.doc == *doc);
            if let Some(ours) = ours {
                if store.check(ours).is_ok_and(|ours| ours == theirs) {
                    continue;
                }
            }
            // Only settings are replaced. Of the rest, ours stays as it is.
            let replaced = ours.filter(|_| doc.kind() == Kind::Settings);
            let written = if ours.is_some() && replaced.is_none() {
                save_copy(store, &theirs, &self.about.computer)
            } else {
                store.write(&theirs, replaced)
            };
            if let Ok(document) = &written {
                if document.doc != *doc {
                    restored.copies.insert(doc.clone(), document.doc.clone());
                }
            }
            match written {
                // The copy of an earlier restore.
                Ok(document) if here.documents.contains(&document) => {}
                Ok(document) => restored.changes.push(Change::Taken {
                    document,
                    saved_by: self.about.computer.clone(),
                    previous: replaced.cloned(),
                }),
                Err(error) => restored.problems.push(Problem::NotSaved {
                    doc: doc.clone(),
                    name: theirs.name,
                    reason: match error {
                        WriteError::Busy => {
                            "A measurement is running. Restore again after it.".to_owned()
                        }
                        WriteError::Changed => {
                            "It changed at the same moment. Restore again.".to_owned()
                        }
                        WriteError::Failed(reason) => reason,
                    },
                }),
            }
        }
        Ok(restored)
    }
}

fn json(text: Result<Vec<u8>, serde_json::Error>) -> Result<Vec<u8>, BackupError> {
    Ok(text.map_err(std::io::Error::from)?)
}

/// Read an entry to its end, whatever size it claims to have.
fn limited(entry: impl Read, limit: u64) -> Result<Vec<u8>, BackupError> {
    let mut text = Vec::new();
    entry
        .take(limit + 1)
        .read_to_end(&mut text)
        .map_err(|_| BackupError::Damaged)?;
    if text.len() as u64 > limit {
        return Err(BackupError::TooLarge);
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
