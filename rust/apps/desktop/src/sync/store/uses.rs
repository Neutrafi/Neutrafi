//! What on this computer names a profile, an EQ or a microphone file.
//!
//! * The correction of an output and the EQ that it was loaded from. The active
//!   profile that the plug-in reads follows them. A Compare pair names routes,
//!   and what each of them plays is the sound of its output.
//! * The default microphone file, the one of an input, and the one that belongs
//!   to a paired phone.
//! * A measurement, a refine, a check, live tracking and a blind test read a
//!   profile for a while. [`is_busy`] is true meanwhile, and nothing changes.

use super::{failed, Files, Told};
use crate::correction_commands::OutputSound;
use crate::mic_library;
use crate::AppState;
use nf_sync::engine::WriteError;
use nf_sync::payload::{DocRef, Kind};
use std::sync::PoisonError;
use tauri::{AppHandle, Manager};

/// Whether something runs that a change of a profile or an EQ would spoil.
pub(crate) fn is_busy(app: &AppHandle) -> bool {
    let control = app.state::<AppState>().correction.clone();
    let is_tried_out = control
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_tried_out();
    // The lock is free again: the last one waits for the main thread.
    is_tried_out
        || crate::output_fallback::survey_running()
        || crate::wired_tracking::is_running(app)
        || is_refining(app)
}

/// Whether the main window shows the steps that change or check one profile.
/// Only the page knows it between two sweeps, and it is in its address.
fn is_refining(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|window| window.url().ok())
        .is_some_and(|url| {
            url.path().starts_with("/calibrate/verify")
                || url.path().starts_with("/calibrate/survey")
                    && url.query_pairs().any(|(name, _)| name == "profile")
        })
}

/// Empty if they cannot be read. A sync that then deletes the file of a phone
/// can be taken back.
pub(super) fn paired_phones(app: &AppHandle) -> Vec<String> {
    crate::remote_commands::remote_devices_list(app.clone())
        .map(|paired| {
            paired
                .devices
                .into_iter()
                .map(|row| row.device.id)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a sound names the document.
fn names(sound: &OutputSound, doc: &DocRef) -> bool {
    let named = match doc.kind() {
        Kind::Profile => &sound.correction,
        Kind::Eq => &sound.eq_entry,
        _ => return false,
    };
    named.as_deref() == Some(doc.id())
}

pub(super) fn in_use(files: &Files, doc: &DocRef) -> bool {
    if doc.kind() == Kind::Microphone {
        return files.mics.is_chosen(doc.id()) || is_of_a_phone(files, doc.id());
    }
    files
        .control()
        .sounds()
        .values()
        .any(|sound| names(sound, doc))
}

fn is_of_a_phone(files: &Files, id: &str) -> bool {
    let path = files.mics.folder().join(format!("{id}.json"));
    super::read_text(&path)
        .ok()
        .and_then(|text| mic_library::parse(id, &text).ok()?.phone_id)
        .is_some_and(|phone| (files.phones)().contains(&phone))
}

/// Let everything that names `from` name `to`. The file of a phone names the
/// phone and not the other way round, so a copy of it belongs to the phone too.
pub(super) fn move_uses(files: &Files, from: &DocRef, to: &DocRef) -> Result<(), WriteError> {
    if from.kind() == Kind::Microphone {
        files
            .mics
            .move_choices(from.id(), to.id())
            .map_err(failed)?;
        files.tell(Told::Microphones);
        return Ok(());
    }
    let profile = match to.kind() {
        Kind::Profile => Some(files.profiles.get(to.id()).map_err(failed)?),
        _ => None,
    };
    let mut control = files.control();
    let mut moved = false;
    for (output, sound) in control.sounds() {
        if !names(&sound, from) {
            continue;
        }
        moved = true;
        match &profile {
            Some(profile) => control.set_correction(&output, profile).map_err(failed)?,
            None => control.set_eq_entry_of(&output, Some(to.id().to_owned())),
        }
    }
    drop(control);
    if moved {
        files.tell(Told::Sound);
    }
    Ok(())
}

/// The names of the outputs that use a profile or an EQ.
pub(crate) fn outputs_using(app: &AppHandle, doc: &DocRef) -> Vec<String> {
    let state = app.state::<AppState>();
    let control = state
        .correction
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let used = control
        .sounds()
        .into_iter()
        .filter(|(_, sound)| names(sound, doc));
    used.map(|(output, sound)| {
        if sound.name.is_empty() {
            output
        } else {
            sound.name
        }
    })
    .collect()
}

/// Whether the output that plays now uses a profile or an EQ.
pub(crate) fn plays_now(app: &AppHandle, doc: &DocRef) -> bool {
    let state = app.state::<AppState>();
    let control = state
        .correction
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let output = control.output().map(str::to_owned);
    output.is_some_and(|output| names(&control.sound_of(&output), doc))
}
