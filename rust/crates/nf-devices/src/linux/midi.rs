//! The output level over MIDI, for the devices of `midi_volume::DEVICES`. The
//! port is opened for one change or one question and closed again. An ADI-2
//! and a UR824 are asked; the others have a level once Neutrafi has set it.
// shortcut: the Fireface UCX II can report its level over MIDI; read it when
// an owner can test that on Linux.

use super::alsa_sys::Sound;
use crate::midi_volume::levels::{asked, line_out, may_ask};
use crate::midi_volume::{self as mv, MidiDevice, Protocol, SysexAssembler, ANSWER_LIMIT};
use crate::midi_volume::{ur824_answer, ur824_level, UR824_KNOB, UR824_LINE_OUT};
use std::io;

const BUSY: &str = "Another program holds this device's MIDI port, so the system volume works in its place. Close that program and try again.";
const PERMISSION: &str =
    "Linux does not let Neutrafi open this device's MIDI port, so the system volume works in its place.";
pub(super) const ON_KNOB: &str = "The front OUTPUT LEVEL knob sets line outputs 1 and 2, so the system volume works in Neutrafi. Take LINE OUT 1/2 off the knob in the interface's mixer program to let Neutrafi set it.";

/// What the user reads when the device cannot be reached.
fn not_reached(model: &MidiDevice) -> &'static str {
    match model.protocol {
        Protocol::RmeAdi2 { .. } => "Neutrafi cannot reach this device over MIDI, so the system volume works in its place. Turn on MIDI Control in the device's setup menu.",
        Protocol::RmeUcxII => "Neutrafi cannot reach this device over MIDI, so the system volume works in its place. Put the interface in class-compliant mode.",
        Protocol::Flow8 => "Neutrafi cannot reach this device over MIDI, so the system volume works in its place. Check that the mixer's USB MIDI port is connected.",
        Protocol::SteinbergUr824 => "This device does not answer over MIDI, so the system volume works in its place.",
    }
}

/// Sends the level, 0..1, to `model` on `card`.
pub(super) fn write(
    sound: &dyn Sound,
    card: u32,
    model: &'static MidiDevice,
    level: f32,
) -> Result<(), &'static str> {
    let messages = mv::messages(model.protocol, level).ok_or(not_reached(model))?;
    let port = u32::try_from(model.port).unwrap_or(0);
    sound
        .midi(card, port, &messages)
        .map_err(|error| why(&error, model))
}

fn why(error: &io::Error, model: &MidiDevice) -> &'static str {
    match error.kind() {
        io::ErrorKind::ResourceBusy => BUSY,
        io::ErrorKind::PermissionDenied => PERMISSION,
        _ => not_reached(model),
    }
}

/// Asks an ADI-2 or a UR824 for its level, when it is time, and keeps the
/// answer for `key`. `Some` only for a UR824 that was asked: whether it may be
/// written now, or why not. An ADI-2 that is silent is set all the same.
pub(super) fn ask(
    sound: &dyn Sound,
    card: u32,
    model: &'static MidiDevice,
    key: &str,
    fresh: bool,
) -> Option<Result<(), &'static str>> {
    let protocol = model.protocol;
    let ur824 = protocol == Protocol::SteinbergUr824;
    if !ur824 && !matches!(protocol, Protocol::RmeAdi2 { .. }) {
        return None;
    }
    let question = mv::question(protocol).filter(|_| may_ask(key, fresh))?;
    let port = u32::try_from(model.port).unwrap_or(0);
    let mut assembler = SysexAssembler::default();
    let (mut knob, mut answer) = (None, None);
    let mut heard = |bytes: &[u8]| {
        if !ur824 {
            answer = line_out(protocol, &mut assembler, bytes);
            return answer.is_some();
        }
        assembler.push(bytes, |frame| match ur824_answer(frame) {
            Some((UR824_KNOB, pairs)) => knob = Some(pairs),
            Some((UR824_LINE_OUT, value)) => answer = ur824_level(value),
            _ => {}
        });
        knob.is_some() && answer.is_some()
    };
    if let Err(error) = sound.ask(card, port, &question, ANSWER_LIMIT, &mut heard) {
        tracing::debug!("Cannot ask {} for its level: {error}", model.name);
        return ur824.then(|| Err(why(&error, model)));
    }
    let held = match knob {
        _ if !ur824 => None,
        Some(pairs) if pairs & 1 != 0 => Some(ON_KNOB),
        Some(_) if answer.is_some() => None,
        _ => Some(not_reached(model)),
    };
    asked(key, answer.filter(|_| held.is_none()));
    ur824.then(|| held.map_or(Ok(()), Err))
}
