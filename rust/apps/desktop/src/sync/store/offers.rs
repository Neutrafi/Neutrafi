//! Sounds of other computers, and of a restored backup, for the outputs here.

use super::computer::{self, Computer, Sound};
use super::{Files, Told};
use crate::correction_commands::OutputSound;
use crate::eq_library_commands::{EqLibraryDraft, EqLibraryKind};
use crate::profile_store::FLAT_ID;
use crate::CommandError;
use nf_eq::GlobalEq;
use nf_profile::Profile;
use nf_sync::payload::Document;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// The sounds that an output here can take.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OutputOffer {
    output_id: String,
    output_name: String,
    /// The ones with the same name first.
    offers: Vec<Offer>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Offer {
    id: String,
    computer: String,
    output_name: String,
    same_name: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TakeSound {
    output_id: String,
    offer_id: String,
}

/// A sound that can be taken, with its id and the name of its computer.
struct Found {
    id: String,
    computer: String,
    sound: Sound,
}

/// What the connected outputs can take. `computers` are the documents of the
/// other computers that are signed in; the sounds of a restored backup are
/// always there.
pub(crate) fn output_offers(
    app: &AppHandle,
    computers: &[Document],
) -> Result<Vec<OutputOffer>, CommandError> {
    let files = Files::of(app).map_err(CommandError::internal)?;
    Ok(offers_for(&files, computers, &connected(app)?))
}

fn connected(app: &AppHandle) -> Result<Vec<(String, String)>, CommandError> {
    let state =
        tauri::async_runtime::block_on(crate::device_commands::outputs_state_for(app.clone()))?;
    Ok(state.connected_outputs())
}

fn found(files: &Files, computers: &[Document]) -> Vec<Found> {
    let restored = computer::restored(files);
    let mut found = Vec::new();
    for document in computers.iter().chain(&restored) {
        let Ok(Computer { name, outputs, .. }) = computer::parse(document) else {
            continue;
        };
        for (output, sound) in outputs {
            // Without its profile it is not the sound that it was over there.
            let profile_is_here = sound
                .correction
                .as_ref()
                .is_none_or(|id| files.profiles.get(id).is_ok());
            if profile_is_here {
                found.push(Found {
                    id: format!("{}/{output}", document.doc.id()),
                    computer: name.clone(),
                    sound,
                });
            }
        }
    }
    found
}

pub(super) fn offers_for(
    files: &Files,
    computers: &[Document],
    outputs: &[(String, String)],
) -> Vec<OutputOffer> {
    let found = found(files, computers);
    let sounds = files.control().sounds();
    let mut all = Vec::new();
    for (output_id, output_name) in outputs {
        let now = sounds.get(output_id).cloned().unwrap_or_default();
        let mut offers: Vec<Offer> = found
            .iter()
            .filter(|offer| !sounds_like(&now, &offer.sound))
            .map(|offer| Offer {
                id: offer.id.clone(),
                computer: offer.computer.clone(),
                output_name: offer.sound.name.clone(),
                same_name: offer.sound.name == *output_name,
            })
            .collect();
        offers.sort_by_key(|offer| !offer.same_name);
        if !offers.is_empty() {
            all.push(OutputOffer {
                output_id: output_id.clone(),
                output_name: output_name.clone(),
                offers,
            });
        }
    }
    all
}

/// Whether taking the sound would change nothing that can be heard.
fn sounds_like(now: &OutputSound, sound: &Sound) -> bool {
    now.correction == sound.correction && now.target == sound.target && now.eq == sound.eq
}

/// Give outputs the correction, the target and the EQ of an offer. The volume
/// stays. An EQ that is in no library entry yet goes there first.
pub(crate) fn take_output_sounds(
    app: &AppHandle,
    computers: &[Document],
    take: &[TakeSound],
) -> Result<(), CommandError> {
    let files = Files::of(app).map_err(CommandError::internal)?;
    take_for(&files, computers, take, &connected(app)?)
}

pub(super) fn take_for(
    files: &Files,
    computers: &[Document],
    take: &[TakeSound],
    outputs: &[(String, String)],
) -> Result<(), CommandError> {
    if (files.is_busy)() {
        return Err(CommandError::new(
            "sync.busy",
            "A measurement or a comparison is running. Finish it, then copy the sound.",
        ));
    }
    let found = found(files, computers);
    // Everything that can go wrong comes first, so that all of them change or none.
    let mut taken: Vec<(&str, &str, &Sound, Profile)> = Vec::new();
    for TakeSound {
        output_id,
        offer_id,
    } in take
    {
        let offer = found.iter().find(|offer| offer.id == *offer_id);
        let output = outputs.iter().find(|(id, _)| id == output_id);
        let (Some(offer), Some((id, name))) = (offer, output) else {
            return Err(CommandError::new(
                "sync.offer_gone",
                "This sound or this output is not there any more. Open the list again.",
            ));
        };
        let profile = offer.sound.correction.as_deref().unwrap_or(FLAT_ID);
        taken.push((id, name, &offer.sound, files.profiles.get(profile)?));
    }
    for (output, name, ..) in &taken {
        let now = files.control().sound_of(output);
        keep_eq(files, name, &now)?;
    }
    let mut control = files.control();
    for (output, name, sound, profile) in taken {
        control
            .set_correction(output, &profile)
            .map_err(|message| CommandError::new("correction.invalid", message))?;
        control.set_target_of(output, sound.target.clone());
        control.set_eq_of(output, sound.eq.clone());
        let entry = sound.eq_entry.clone();
        control.set_eq_entry_of(output, entry.filter(|id| files.eqs.get(id).is_ok()));
        control.name_outputs(std::iter::once((output, name)));
    }
    drop(control);
    files.tell(Told::Sound);
    Ok(())
}

/// Save the EQ of an output in the library, unless it is there or empty.
fn keep_eq(files: &Files, output_name: &str, sound: &OutputSound) -> Result<(), CommandError> {
    let is_saved = || {
        let entry = sound.eq_entry.as_deref();
        entry.is_some_and(|id| files.eqs.get(id).is_ok_and(|entry| entry.eq == sound.eq))
    };
    if sound.eq == GlobalEq::default() || is_saved() {
        return Ok(());
    }
    let output_name: String = output_name.chars().take(80).collect();
    files.eqs.save(EqLibraryDraft {
        id: None,
        name: format!("{output_name} (before the copy)"),
        kind: EqLibraryKind::My,
        source_format: None,
        file_name: None,
        sha256: None,
        credit: None,
        eq: sound.eq.clone(),
    })?;
    Ok(())
}
