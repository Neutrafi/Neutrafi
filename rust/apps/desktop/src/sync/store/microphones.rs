//! The microphone calibration files.

use super::{expect, failed, invalid, list_folder, part, read_text, single, there, Files, Told};
use crate::mic_library::{self, MicFile, MicStoreError};
use nf_sync::engine::{LocalDocuments, Refused, WriteError};
use nf_sync::payload::{DocRef, Document, Kind};
use std::path::Path;

const MICROPHONE: &str = "microphone.json";

fn parse(document: &Document) -> Result<MicFile, Refused> {
    mic_library::parse(document.doc.id(), part(document, MICROPHONE)?).map_err(invalid)
}

fn document(mic: &MicFile) -> Result<Document, Refused> {
    let doc =
        DocRef::new(Kind::Microphone, &mic.id).ok_or_else(|| invalid("Its id is not valid."))?;
    Ok(single(
        doc,
        &mic.model,
        MICROPHONE,
        mic.to_text().map_err(invalid)?,
    ))
}

pub(super) fn check(checked: &Document) -> Result<Document, Refused> {
    document(&parse(checked)?)
}

pub(super) fn renamed(of: &Document, id: &DocRef, name: &str) -> Result<Document, Refused> {
    let mut mic = parse(of)?;
    id.id().clone_into(&mut mic.id);
    name.clone_into(&mut mic.model);
    document(&mic)
}

pub(super) fn list(files: &Files, found: &mut LocalDocuments) -> Result<(), String> {
    let _one = files.mics.lock();
    list_folder(
        files.mics.folder(),
        Kind::Microphone,
        |_| false,
        read,
        found,
    )
}

fn read(doc: &DocRef, path: &Path) -> Result<Document, String> {
    let text = read_text(path).map_err(|error| error.to_string())?;
    let mic = mic_library::parse(doc.id(), &text).map_err(|error| error.to_string())?;
    Ok(single(doc.clone(), &mic.model, MICROPHONE, text))
}

/// Compare with what is here and change it, under the lock of the files.
fn change(
    files: &Files,
    doc: &DocRef,
    expected: Option<&Document>,
    change: impl FnOnce() -> Result<(), MicStoreError>,
) -> Result<(), WriteError> {
    {
        let _one = files.mics.lock();
        let path = files.mics.folder().join(format!("{}.json", doc.id()));
        expect(there(&path, || read(doc, &path))?.as_ref(), expected)?;
        change().map_err(failed)?;
    }
    files.tell(Told::Microphones);
    Ok(())
}

/// `document` is checked.
pub(super) fn write(
    files: &Files,
    document: &Document,
    expected: Option<&Document>,
) -> Result<(), WriteError> {
    let mic = parse(document).map_err(super::not_written)?;
    change(files, &document.doc, expected, || files.mics.write(&mic))
}

pub(super) fn delete(files: &Files, expected: &Document) -> Result<(), WriteError> {
    let id = expected.doc.id();
    change(files, &expected.doc, Some(expected), || {
        files.mics.remove(id)
    })
}
