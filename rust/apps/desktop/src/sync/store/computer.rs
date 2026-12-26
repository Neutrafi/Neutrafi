//! The `computer` document: what this installation is, and the sound of each of
//! its outputs. Other computers offer these sounds for their own outputs.

use super::{check_name, invalid, part, single, Files, MAX_NAME_CHARS};
use crate::config::write_atomic;
use crate::correction_commands::OutputSound;
use nf_eq::GlobalEq;
use nf_profile::TargetRef;
use nf_sync::engine::{Refused, ThisComputer};
use nf_sync::payload::{DocRef, Document, Kind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Manager};

const COMPUTER: &str = "computer.json";
/// The id of this installation.
const ID_FILE: &str = "computer-id";
/// The `computer` documents of the backup that was restored last.
const RESTORED_FILE: &str = "restored-outputs.json";
const MAX_OUTPUTS: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Computer {
    pub(super) name: String,
    system: String,
    app_version: String,
    #[serde(default)]
    device_id: Option<String>,
    /// By device uid or group id.
    pub(super) outputs: BTreeMap<String, Sound>,
}

/// What an output plays, without its volume.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Sound {
    pub(super) name: String,
    /// The id of a profile, and of an EQ in the library.
    pub(super) correction: Option<String>,
    pub(super) eq_entry: Option<String>,
    pub(super) target: TargetRef,
    pub(super) eq: GlobalEq,
}

impl Sound {
    pub(super) fn of(sound: OutputSound) -> Self {
        Self {
            name: sound.name,
            correction: sound.correction,
            eq_entry: sound.eq_entry,
            target: sound.target,
            eq: sound.eq,
        }
    }
}

/// The id of this installation. It is made once, also without an account.
pub(super) fn id(app_data: &Path) -> Result<String, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let path = app_data.join(ID_FILE);
    let failed = |error: std::io::Error| {
        format!("Neutrafi cannot read or save {}: {error}.", path.display())
    };
    match fs::read_to_string(&path) {
        Ok(id) if DocRef::new(Kind::Computer, id.trim()).is_some() => Ok(id.trim().to_owned()),
        Err(error) if error.kind() != ErrorKind::NotFound => Err(failed(error)),
        _ => {
            let id = ThisComputer::new_id().map_err(|error| error.to_string())?;
            write_atomic(&path, &id).map_err(failed)?;
            Ok(id)
        }
    }
}

/// Id, name and system of this installation.
pub(crate) fn this_computer(app: &AppHandle) -> Result<ThisComputer, String> {
    let app_data = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    Ok(ThisComputer {
        id: id(&app_data)?,
        name: name(),
        system: std::env::consts::OS.to_owned(),
    })
}

pub(super) fn name() -> String {
    let name = crate::remote_commands::computer_name();
    name.chars()
        .filter(|character| !character.is_control())
        .collect()
}

/// The document of this computer.
pub(super) fn document(
    files: &Files,
    id: &str,
    device_id: Option<&str>,
) -> Result<Document, String> {
    let sounds = files.control().sounds();
    let computer = Computer {
        name: name(),
        system: files.system.to_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        device_id: device_id.map(str::to_owned),
        outputs: sounds
            .into_iter()
            .filter(|(output, sound)| !output.is_empty() && !sound.is_new())
            .map(|(output, sound)| (output, Sound::of(sound)))
            .collect(),
    };
    let doc = DocRef::new(Kind::Computer, id).ok_or("The id of this computer is not valid.")?;
    text_of(doc, &computer).map_err(|error| error.to_string())
}

fn text_of(doc: DocRef, computer: &Computer) -> serde_json::Result<Document> {
    let text = serde_json::to_string_pretty(computer)?;
    Ok(single(doc, &computer.name, COMPUTER, format!("{text}\n")))
}

/// Read the document of another computer.
pub(super) fn parse(document: &Document) -> Result<Computer, Refused> {
    super::check_all(document)?;
    let computer: Computer = serde_json::from_str(part(document, COMPUTER)?).map_err(invalid)?;
    check_name(&computer.name)?;
    let short = |text: &str| text.chars().count() <= MAX_NAME_CHARS;
    let texts = [
        Some(&computer.system),
        Some(&computer.app_version),
        computer.device_id.as_ref(),
    ];
    if !texts.into_iter().flatten().all(|text| short(text)) || computer.outputs.len() > MAX_OUTPUTS
    {
        return Err(invalid("It is too large."));
    }
    for (output, sound) in &computer.outputs {
        let links = [
            (Kind::Profile, &sound.correction),
            (Kind::Eq, &sound.eq_entry),
        ];
        let safe = |(kind, id): (Kind, &Option<String>)| {
            id.as_ref().is_none_or(|id| DocRef::new(kind, id).is_some())
        };
        if !short(output)
            || !short(&sound.name)
            || sound.name.chars().any(char::is_control)
            || !links.into_iter().all(safe)
        {
            return Err(invalid("One of its outputs is not valid."));
        }
        sound.target.validate().map_err(invalid)?;
        sound.eq.validate().map_err(invalid)?;
    }
    Ok(computer)
}

pub(super) fn check(document: &Document) -> Result<Document, Refused> {
    text_of(document.doc.clone(), &parse(document)?).map_err(invalid)
}

/// The id of the sign-in that a `computer` document belongs to.
pub(crate) fn device_id_of(computer: &Document) -> Option<String> {
    parse(computer).ok()?.device_id
}

/// The system of a computer, and how many of its outputs have a sound.
pub(crate) fn system_and_outputs(computer: &Document) -> Option<(String, usize)> {
    let computer = parse(computer).ok()?;
    Some((computer.system, computer.outputs.len()))
}

/// Keep the sounds of a restored backup, so that they are offered like the ones
/// of a computer of the account. `ids` says which profile or EQ here has the
/// content of one in the backup, if its id is another one.
pub(crate) fn keep_restored(
    files: &Files,
    computers: &[Document],
    ids: &BTreeMap<DocRef, DocRef>,
) -> Result<(), String> {
    let here = |kind, id: &mut Option<String>| {
        let moved = id
            .as_deref()
            .and_then(|id| ids.get(&DocRef::new(kind, id)?));
        if let Some(moved) = moved {
            *id = Some(moved.id().to_owned());
        }
    };
    let mut kept = Vec::new();
    for document in computers {
        let Ok(mut computer) = parse(document) else {
            continue;
        };
        for sound in computer.outputs.values_mut() {
            here(Kind::Profile, &mut sound.correction);
            here(Kind::Eq, &mut sound.eq_entry);
        }
        kept.push(text_of(document.doc.clone(), &computer).map_err(|error| error.to_string())?);
    }
    let text = serde_json::to_string(&kept).map_err(|error| error.to_string())?;
    write_atomic(&files.app_data.join(RESTORED_FILE), &text)
        .map_err(|error| format!("The sounds of the outputs could not be saved: {error}."))
}

/// Nothing if no backup was restored, or if the file is damaged.
pub(super) fn restored(files: &Files) -> Vec<Document> {
    super::read_text(&files.app_data.join(RESTORED_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}
