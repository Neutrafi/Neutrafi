//! The output level over MIDI, for the devices of `midi_volume::DEVICES`. The
//! port is opened for one change and closed again. Nothing reads it, so a
//! level is known only once Neutrafi has set it.
// shortcut: the Fireface UCX II can report its level over MIDI; read it when
// an owner can test that on Linux.

use super::alsa_sys::Sound;
use crate::midi_volume::{self as mv, MidiDevice, Protocol};
use std::io;

const BUSY: &str = "Another program holds this device's MIDI port, so the system volume works in its place. Close that program and try again.";
const PERMISSION: &str =
    "Linux does not let Neutrafi open this device's MIDI port, so the system volume works in its place.";

/// What the user reads when the device cannot be reached.
fn not_reached(model: &MidiDevice) -> &'static str {
    match model.protocol {
        Protocol::RmeAdi2 { .. } => "Neutrafi cannot reach this device over MIDI, so the system volume works in its place. Turn on MIDI Control in the device's setup menu.",
        Protocol::RmeUcxII => "Neutrafi cannot reach this device over MIDI, so the system volume works in its place. Put the interface in class-compliant mode.",
        Protocol::Flow8 => "Neutrafi cannot reach this device over MIDI, so the system volume works in its place. Check that the mixer's USB MIDI port is connected.",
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
        .map_err(|error| match error.kind() {
            io::ErrorKind::ResourceBusy => BUSY,
            io::ErrorKind::PermissionDenied => PERMISSION,
            _ => not_reached(model),
        })
}
