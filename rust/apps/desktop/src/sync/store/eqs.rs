//! The EQ library.

use super::{expect, failed, invalid, list_folder, part, read_text, single, there, Files, Told};
use crate::eq_library_commands::{valid_name, valid_sha256, EqLibraryEntry};
use nf_eq::GlobalEq;
use nf_sync::engine::{LocalDocuments, Refused, WriteError};
use nf_sync::payload::{DocRef, Document, Kind};
use std::path::{Path, PathBuf};

const EQ: &str = "eq.json";

fn parse(document: &Document) -> Result<EqLibraryEntry, Refused> {
    let mut entry: EqLibraryEntry = serde_json::from_str(part(document, EQ)?)
        .map_err(|error| invalid(format!("It is not a valid EQ: {error}.")))?;
    if entry.id != document.doc.id() {
        return Err(invalid("It has the id of another EQ."));
    }
    entry.name = valid_name(&entry.name).map_err(invalid)?;
    // Only the file name is of use, and a path tells too much.
    entry.file_name = entry
        .file_name
        .and_then(|name| name.rsplit(['/', '\\']).next().map(str::to_owned))
        .filter(|name| !name.is_empty());
    for name in [Some(&entry.name), entry.file_name.as_ref()]
        .into_iter()
        .flatten()
    {
        super::check_name(name)?;
    }
    if let Some(sha256) = &entry.sha256 {
        valid_sha256(sha256).map_err(invalid)?;
    }
    entry.eq.validate().map_err(invalid)?;
    Ok(entry)
}

fn document(entry: &EqLibraryEntry) -> Result<Document, Refused> {
    let doc = DocRef::new(Kind::Eq, &entry.id).ok_or_else(|| invalid("Its id is not valid."))?;
    Ok(single(
        doc,
        &entry.name,
        EQ,
        entry.to_text().map_err(invalid)?,
    ))
}

pub(super) fn check(checked: &Document) -> Result<Document, Refused> {
    document(&parse(checked)?)
}

/// The time of the last change is no content: the same edit on two computers
/// would else make a copy.
pub(super) fn without_time(of: &Document) -> Result<Document, Refused> {
    let mut entry = parse(of)?;
    entry.updated_at_ms = entry.created_at_ms;
    document(&entry)
}

pub(super) fn renamed(of: &Document, id: &DocRef, name: &str) -> Result<Document, Refused> {
    let mut entry = parse(of)?;
    id.id().clone_into(&mut entry.id);
    name.clone_into(&mut entry.name);
    document(&entry)
}

pub(super) fn list(files: &Files, found: &mut LocalDocuments) -> Result<(), String> {
    let _one = files.eqs.lock();
    list_folder(files.eqs.root(), Kind::Eq, |_| false, read, found)
}

fn read(doc: &DocRef, path: &Path) -> Result<Document, String> {
    let text = read_text(path).map_err(|error| error.to_string())?;
    let entry: EqLibraryEntry = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    entry.eq.validate().map_err(|error| error.to_string())?;
    if entry.id != doc.id() {
        return Err(format!("it holds the EQ {}", entry.id));
    }
    Ok(single(doc.clone(), &entry.name, EQ, text))
}

/// Hold the lock of the library.
fn expect_here(
    files: &Files,
    doc: &DocRef,
    expected: Option<&Document>,
) -> Result<Option<Document>, WriteError> {
    let path: PathBuf = files.eqs.root().join(format!("{}.json", doc.id()));
    let now = there(&path, || read(doc, &path))?;
    expect(now.as_ref(), expected)?;
    Ok(now)
}

/// `document` is checked.
pub(super) fn write(
    files: &Files,
    document: &Document,
    expected: Option<&Document>,
) -> Result<(), WriteError> {
    let entry = parse(document).map_err(super::not_written)?;
    let before = {
        let _one = files.eqs.lock();
        let before = expect_here(files, &document.doc, expected)?;
        files.eqs.write(&entry).map_err(failed)?;
        before
    };
    let before = before.and_then(|before| parse(&before).ok());
    let heard = before.is_some_and(|before| follow(files, &entry, &before.eq));
    files.tell(if heard { Told::Sound } else { Told::Lists });
    Ok(())
}

/// Let the outputs that play the saved EQ play its new version. An output whose
/// EQ the person changed since it was loaded keeps what it has.
fn follow(files: &Files, entry: &EqLibraryEntry, before: &GlobalEq) -> bool {
    if entry.eq == *before {
        return false;
    }
    let mut control = files.control();
    let mut followed = false;
    for (output, sound) in control.sounds() {
        if sound.eq_entry.as_deref() == Some(&entry.id) && sound.eq == *before {
            control.set_eq_of(&output, entry.eq.clone());
            followed = true;
        }
    }
    followed
}

/// The outputs that loaded it keep their sound, as after a delete by hand.
pub(super) fn delete(files: &Files, expected: &Document) -> Result<(), WriteError> {
    let id = expected.doc.id();
    {
        let _one = files.eqs.lock();
        expect_here(files, &expected.doc, Some(expected))?;
        files.eqs.remove(id).map_err(failed)?;
    }
    let mut control = files.control();
    let mut forgotten = false;
    for (output, sound) in control.sounds() {
        if sound.eq_entry.as_deref() == Some(id) {
            control.set_eq_entry_of(&output, None);
            forgotten = true;
        }
    }
    drop(control);
    files.tell(if forgotten { Told::Sound } else { Told::Lists });
    Ok(())
}
