//! What the Windows backend decides about a volume: whether it is the device's
//! own, what to say about it, and which MIDI device belongs to an output.
//! No device traffic, so the tests run on every host.

use crate::midi_volume::{self as mv, MidiDevice, MidiEndpoint};
use crate::types::DeviceVolume;
use std::time::Duration;

/// `hardware` only when Windows says the device sets the volume. A query that
/// fails leaves the volume usable, so it counts as Windows software volume.
pub fn endpoint_path<E>(support: Result<u32, E>, hardware_bit: u32) -> &'static str {
    if support.is_ok_and(|mask| mask & hardware_bit != 0) {
        "hardware"
    } else {
        "system"
    }
}

/// What a device's own volume does that a plain slider does not show.
/// `max_db` and `steps` are `None` when Windows does not tell.
pub fn caveat(max_db: Option<f32>, steps: Option<u32>) -> Option<String> {
    let mut said = Vec::new();
    // Rounded as it is shown, so that 0.0001 dB of rounding says nothing.
    if let Some(db) = max_db.filter(|db| *db >= 0.05) {
        said.push(format!(
            "At 100 % this output makes the sound {db:.1} dB louder than it is."
        ));
    }
    if steps.is_some_and(|steps| steps < 3) {
        said.push(
            "This output’s own volume has fewer than three steps, so the slider jumps.".to_string(),
        );
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// What the MIDI control of an output says.
#[derive(Clone, Debug, PartialEq)]
pub enum Midi {
    /// Not a device of the MIDI table.
    Absent,
    Level(DeviceVolume),
    /// A device of the table whose level cannot be used, and why.
    Blocked(String),
}

/// The volume and the reason to show for an output without hardware volume.
pub fn with_midi(windows: DeviceVolume, midi: Midi) -> (DeviceVolume, Option<String>) {
    match midi {
        Midi::Absent => (windows, None),
        Midi::Level(own) => (own, also_turned_down(windows.level)),
        Midi::Blocked(reason) => (
            windows,
            Some(format!(
                "{reason} Windows software volume works in its place."
            )),
        ),
    }
}

/// Windows lowers the sound too, and Neutrafi moves only the device's own. It
/// is not raised here: speakers could get loud at once.
pub fn also_turned_down(windows: f32) -> Option<String> {
    let percent = (windows * 100.0).round();
    (percent < 100.0).then(|| {
        format!(
            "Windows also turns this output down, to {percent} %. For the full range, raise it \
             in Windows’ sound settings."
        )
    })
}

/// The container that Windows gives to what is built into the computer.
const COMPUTER: u128 = 0x0000_0000_0000_0000_ffff_ffff_ffff_ffff;

/// Whether a container ID names one device that was plugged in.
pub fn external(container: u128) -> bool {
    container != 0 && container != COMPUTER
}

/// `USB\VID_2A39&PID_3FD9\serial` gives the two IDs. `None` for one interface
/// of a device (`&MI_00`) and for anything that is not a USB device.
pub fn usb_ids(instance_id: &str) -> Option<(u16, u16)> {
    let id = instance_id.to_ascii_uppercase();
    let (hardware, _serial) = id.strip_prefix("USB\\")?.split_once('\\')?;
    let (vendor, product) = hardware.strip_prefix("VID_")?.split_once("&PID_")?;
    Some((
        u16::from_str_radix(vendor, 16).ok()?,
        u16::from_str_radix(product, 16).ok()?,
    ))
}

/// The table device behind an output, found by the container both share.
/// `None` when it is not one of the table. `usb` holds the table devices that
/// are plugged in, each with its container.
pub fn table_device(
    output: u128,
    usb: &[(u128, &'static MidiDevice)],
) -> Option<Result<&'static MidiDevice, String>> {
    if !external(output) {
        return None;
    }
    let mut found = usb.iter().filter(|(container, _)| *container == output);
    let (_, first) = found.next()?;
    Some(if found.next().is_none() {
        Ok(first)
    } else {
        Err(format!(
            "Windows cannot tell two devices apart here, so Neutrafi sends {} nothing.",
            first.name
        ))
    })
}

/// One WinMM MIDI port and the container of its device.
#[derive(Clone, Debug)]
pub struct Port {
    pub container: u128,
    /// The WinMM device ID; inputs and outputs count separately.
    pub id: u32,
    pub name: String,
    pub is_input: bool,
}

/// The output port (required) and input port of `model` in `container`.
pub fn pick_ports(
    model: &MidiDevice,
    container: u128,
    ports: &[Port],
) -> Option<(u32, Option<u32>)> {
    let endpoints: Vec<MidiEndpoint> = ports
        .iter()
        .filter(|port| port.container == container)
        .map(|port| MidiEndpoint {
            device: 0,
            // One container is one device: a made-up location selects it all.
            location: Some(0),
            vendor_product: None,
            entity: 0,
            index: port.id,
            is_source: port.is_input,
            name: port.name.clone(),
            unique_id: port.id as i32,
        })
        .collect();
    let (output, input) = mv::select_endpoints(0, model, &endpoints)?;
    Some((output.index, input.map(|input| input.index)))
}

/// How long a UCX II that did not answer is left alone.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// Whether to ask a UCX II for its registers again. `last` is how long ago it
/// was asked and whether it answered. `fresh` is a read of this one output: the
/// knob on the device may have moved. A listing asks only once.
pub fn ask_again(last: Option<(Duration, bool)>, fresh: bool) -> bool {
    match last {
        None => true,
        Some((ago, answered)) => fresh && (answered || ago >= RETRY_AFTER),
    }
}

#[cfg(test)]
mod tests;
