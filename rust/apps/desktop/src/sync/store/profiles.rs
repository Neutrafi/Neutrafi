//! Profiles, with the documents of their room.
//!
//! A profile and its room folder are two places on the disk. They change
//! together through [`StagedRoom`]: the new folder is built beside the live one,
//! the live one moves to `<id>.old`, the new one takes its place, and then the
//! profile document is saved, which names the folder by the hash of its file. If
//! the app ends in between, [`recover_room_dir`] sees that the document names the
//! old folder and puts it back. So there is the whole old or the whole new one.

use super::{
    check_name, expect, failed, invalid, list_folder, part, read_text, there, Files, Told,
};
use crate::room_commands::{
    borrowed_folder, copy_dir_all, delete_locked, lock_room_folders, name_room_file,
    recover_room_dir, RoomCommandError, StagedRoom, StoredDesignInput, DESIGN_INPUT_FILE,
};
use nf_headphone::sha256_hex;
use nf_profile::{Correction, Profile};
use nf_room::{RoomProfile, RoomSidecar};
use nf_sync::engine::{LocalDocuments, Refused, WriteError};
use nf_sync::payload::{DocRef, Document, Kind};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

const PROFILE: &str = "profile.json";
const ROOM: &str = "room/profile.json";
const DESIGN_INPUT: &str = "room/design-input.json";

/// The document of a profile and what its room folder holds.
struct Content {
    profile: Profile,
    room: Option<Room>,
}

struct Room {
    profile: RoomProfile,
    text: String,
    design_input: Option<String>,
}

impl Content {
    fn read(document: &Document) -> Result<Self, Refused> {
        let mut profile = Profile::from_json(part(document, PROFILE)?)
            .map_err(|error| invalid(format!("It is not a valid profile: {error}.")))?;
        if profile.id != document.doc.id() {
            return Err(invalid("It has the id of another profile."));
        }
        check_name(&profile.name)?;
        let room_text = document.parts.get(ROOM);
        let design_text = document.parts.get(DESIGN_INPUT);
        let room = match (&mut profile.correction, room_text) {
            (Correction::Room(reference), Some(text)) => {
                if reference.sha256 != sha256_hex(text.as_bytes()) {
                    return Err(invalid("Its room belongs to another version of it."));
                }
                Some(Room::read(&mut profile, text, design_text)?)
            }
            (_, None) if design_text.is_none() => None,
            _ => return Err(invalid("Its parts do not fit together.")),
        };
        // Without its room it still names its own folder, and no other path.
        if let (Correction::Room(reference), None) = (&profile.correction, &room) {
            let sha256 = reference.sha256.clone();
            name_room_file(&mut profile, &sha256);
        }
        Ok(Self { profile, room })
    }

    fn document(&self) -> Result<Document, Refused> {
        let text = self.profile.to_json_pretty().map_err(invalid)?;
        let mut parts = BTreeMap::from([(PROFILE.to_owned(), format!("{text}\n"))]);
        if let Some(room) = &self.room {
            parts.insert(ROOM.to_owned(), room.text.clone());
            if let Some(input) = &room.design_input {
                parts.insert(DESIGN_INPUT.to_owned(), input.clone());
            }
        }
        Ok(Document {
            doc: DocRef::new(Kind::Profile, &self.profile.id)
                .ok_or_else(|| invalid("Its id is not valid."))?,
            name: self.profile.name.clone(),
            parts,
        })
    }
}

impl Room {
    /// The room in the form of a profile with a folder of its own, and the
    /// profile names that folder.
    fn read(
        profile: &mut Profile,
        text: &str,
        design_input: Option<&String>,
    ) -> Result<Self, Refused> {
        let mut room = RoomProfile::from_json(text)
            .map_err(|error| invalid(format!("Its room is not valid: {error}.")))?;
        room.id.clone_from(&profile.id);
        let text = room.to_json_pretty().map_err(invalid)?;
        name_room_file(profile, &sha256_hex(text.as_bytes()));
        let design_input = design_input
            .map(|text| {
                let input: StoredDesignInput = serde_json::from_str(text)?;
                serde_json::to_string_pretty(&input)
            })
            .transpose()
            .map_err(|error| {
                invalid(format!(
                    "The measurement of its room is not valid: {error}."
                ))
            })?;
        Ok(Self {
            profile: room,
            text,
            design_input,
        })
    }
}

/// The room folder of a profile, relative to the app data folder.
fn own_folder(profile: &Profile) -> Option<&str> {
    let Correction::Room(room) = &profile.correction else {
        return None;
    };
    let own =
        room.profile_id == profile.id && room.path == format!("room/{}/{PROFILE}", profile.id);
    own.then_some(profile.id.as_str())
}

pub(super) fn check(document: &Document) -> Result<Document, Refused> {
    Content::read(document)?.document()
}

pub(super) fn renamed(document: &Document, id: &DocRef, name: &str) -> Result<Document, Refused> {
    let mut content = Content::read(document)?;
    id.id().clone_into(&mut content.profile.id);
    name.clone_into(&mut content.profile.name);
    if let Some(room) = &mut content.room {
        id.id().clone_into(&mut room.profile.id);
        room.text = room.profile.to_json_pretty().map_err(invalid)?;
        name_room_file(&mut content.profile, &sha256_hex(room.text.as_bytes()));
    }
    content.document()
}

pub(super) fn list(files: &Files, found: &mut LocalDocuments) -> Result<(), String> {
    let _one = lock_room_folders();
    list_folder(
        files.profiles.root(),
        Kind::Profile,
        // Flat is on every computer, and the other one says what plays here.
        |id| id.eq_ignore_ascii_case("flat") || id.eq_ignore_ascii_case("active"),
        |doc, path| read(files, doc, path),
        found,
    )
}

/// Hold [`lock_room_folders`].
fn read(files: &Files, doc: &DocRef, path: &Path) -> Result<Document, String> {
    let text = read_text(path).map_err(|error| error.to_string())?;
    let profile = Profile::from_json(&text).map_err(|error| error.to_string())?;
    if profile.id != doc.id() {
        return Err(format!("it holds the profile {}", profile.id));
    }
    let mut parts = BTreeMap::from([(PROFILE.to_owned(), text)]);
    if let Some((room, input)) = read_room(files, &profile)? {
        parts.insert(ROOM.to_owned(), room);
        parts.extend(input.map(|input| (DESIGN_INPUT.to_owned(), input)));
    }
    Ok(Document {
        doc: doc.clone(),
        name: profile.name,
        parts,
    })
}

/// The documents in the room folder of a profile, or none if it has no folder,
/// as after a sync from a computer that has none.
fn read_room(files: &Files, profile: &Profile) -> Result<Option<(String, Option<String>)>, String> {
    let Correction::Room(reference) = &profile.correction else {
        return Ok(None);
    };
    let borrowed = borrowed_folder(profile);
    let Some(folder) = own_folder(profile).or(borrowed) else {
        return Ok(None);
    };
    if let Some(owner) = borrowed.and_then(|owner| files.profiles.get(owner).ok()) {
        recover_room_dir(&files.app_data, &owner).map_err(|error| error.message().to_owned())?;
    }
    recover_room_dir(&files.app_data, profile).map_err(|error| error.message().to_owned())?;
    let folder = files.app_data.join("room").join(folder);
    let Some(text) = if_there(read_text(&folder.join(PROFILE)))? else {
        return Ok(None);
    };
    if sha256_hex(text.as_bytes()) != reference.sha256 {
        // Its owner has another version by now.
        return match borrowed {
            Some(_) => Ok(None),
            None => Err("its room folder belongs to another version of it".to_owned()),
        };
    }
    RoomProfile::from_json(&text).map_err(|error| error.to_string())?;
    let input = if_there(read_text(&folder.join(DESIGN_INPUT_FILE)))?;
    if let Some(input) = &input {
        serde_json::from_str::<StoredDesignInput>(input).map_err(|error| error.to_string())?;
    }
    Ok(Some((text, input)))
}

fn if_there(text: Result<String, Error>) -> Result<Option<String>, String> {
    match text {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Hold [`lock_room_folders`].
fn expect_here(files: &Files, doc: &DocRef, expected: Option<&Document>) -> Result<(), WriteError> {
    let path = path(files, doc);
    expect(there(&path, || read(files, doc, &path))?.as_ref(), expected)
}

fn path(files: &Files, doc: &DocRef) -> PathBuf {
    files.profiles.root().join(format!("{}.json", doc.id()))
}

/// `document` is checked.
pub(super) fn write(
    files: &Files,
    document: &Document,
    expected: Option<&Document>,
) -> Result<(), WriteError> {
    let content = Content::read(document).map_err(super::not_written)?;
    let guard = lock_room_folders();
    expect_here(files, &document.doc, expected)?;
    let live = files.app_data.join("room").join(document.doc.id());
    let profile = &content.profile;
    let is_room = matches!(profile.correction, Correction::Room(_));
    // Also without a new room: the one of before belongs to another version.
    if is_room && (content.room.is_some() || live.join(PROFILE).exists()) {
        let staged = StagedRoom::locked(&files.app_data, document.doc.id(), guard)
            .map_err(|error| failed(error.message()))?;
        fill(&staged.dir, &live, content.room.as_ref())
            .map_err(|error| failed(format!("Its room could not be saved: {error}.")))?;
        staged
            .install(&files.profiles, profile, |error| {
                RoomCommandError::new("sync", error.to_string())
            })
            .map_err(|error| failed(error.message()))?;
    } else {
        files.profiles.save(profile).map_err(failed)?;
        drop(guard);
    }
    let heard = files.control().profile_changed(profile);
    match heard {
        Ok(true) => files.tell(Told::Sound),
        Ok(false) => files.tell(Told::Lists),
        // As after an edit of the person that the live sound refuses: the
        // document is saved, and the output keeps what it plays.
        Err(error) => {
            tracing::warn!("A synced profile cannot play: {error}");
            files.tell(Told::Lists);
        }
    }
    Ok(())
}

/// Build the next room folder. Impulse responses and the microphone file do not
/// sync, so the ones here stay, unless the new version names another content.
fn fill(next: &Path, live: &Path, room: Option<&Room>) -> std::io::Result<()> {
    if live.exists() {
        copy_dir_all(live, next).map_err(|error| Error::other(error.message().to_owned()))?;
    }
    for file in [PROFILE, DESIGN_INPUT_FILE] {
        remove(&next.join(file))?;
    }
    let Some(room) = room else { return Ok(()) };
    for sidecar in sidecars(&room.profile) {
        let file = next.join(&sidecar.path);
        if file.is_file() && !holds(&file, sidecar)? {
            fs::remove_file(file)?;
        }
    }
    fs::write(next.join(PROFILE), &room.text)?;
    if let Some(input) = &room.design_input {
        fs::write(next.join(DESIGN_INPUT_FILE), input)?;
    }
    Ok(())
}

/// Recordings do not sync, so a document does not have them. A copy takes the
/// ones that it names from the room it was made of, before that one changes.
pub(super) fn copy_recordings(files: &Files, from: &DocRef, to: &DocRef) -> Result<(), WriteError> {
    let _one = lock_room_folders();
    let rooms = files.app_data.join("room");
    let made_of = files.profiles.get(from.id()).map_err(failed)?;
    let Some(source) = own_folder(&made_of).or(borrowed_folder(&made_of)) else {
        return Ok(());
    };
    let (source, copy) = (rooms.join(source), rooms.join(to.id()));
    let Some(text) = if_there(read_text(&copy.join(PROFILE))).map_err(failed)? else {
        return Ok(());
    };
    let room = RoomProfile::from_json(&text).map_err(failed)?;
    for sidecar in sidecars(&room) {
        let (have, next) = (source.join(&sidecar.path), copy.join(&sidecar.path));
        if holds(&next, sidecar).map_err(failed)? || !holds(&have, sidecar).map_err(failed)? {
            continue;
        }
        if let Some(folder) = next.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        fs::copy(have, next).map_err(failed)?;
    }
    Ok(())
}

/// Whether the file is there with the content that the room names.
fn holds(file: &Path, sidecar: &RoomSidecar) -> std::io::Result<bool> {
    Ok(file.is_file() && sha256_hex(&fs::read(file)?) == sidecar.sha256)
}

fn sidecars(room: &RoomProfile) -> impl Iterator<Item = &RoomSidecar> {
    let impulse_responses = room.measurements.iter().map(|measurement| &measurement.ir);
    impulse_responses.chain(room.mic.calibration.as_ref())
}

fn remove(file: &Path) -> std::io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(super) fn delete(files: &Files, expected: &Document) -> Result<(), WriteError> {
    {
        let _one = lock_room_folders();
        expect_here(files, &expected.doc, Some(expected))?;
        delete_locked(&files.app_data, &files.profiles, expected.doc.id()).map_err(failed)?;
    }
    let used = files.control().forget_profile(expected.doc.id());
    files.tell(if used.is_empty() {
        Told::Lists
    } else {
        Told::Sound
    });
    Ok(())
}
