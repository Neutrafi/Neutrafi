//! The Audient iD14 MkII is two outputs. The speakers play USB channels 1/2.
//! The headphones normally repeat the speakers' mix, so while Neutrafi plays on
//! them it routes USB channels 3/4 to them. Each has its own level.

use super::device::{Found, Usbfs};
use crate::linux::model::Sink;
use crate::linux::pw_format::base_name;
use crate::types::{DeviceError, DeviceVolume};
use crate::usb_volume::{
    decode, encode, parse_topology, ControlRequest, Transport, UacNode, AUDIENT_SCALE,
};

const ID14_MKII: (u16, u16) = (0x2708, 0x0008);

/// The headphones' two outputs, and the USB channels 3/4 as their source.
/// A request for a channel above 5 hangs the unit until it is unplugged.
const HEADPHONE_OUTPUTS: [u8; 2] = [4, 5];
pub(super) const OWN_SOURCES: [u8; 2] = [2, 3];
/// Sources 18 to 32 are the unit's mixes. Anything else found on the headphone
/// outputs is not restored.
const MIXES: std::ops::RangeInclusive<u8> = 18..=32;
/// The maker's setting: the monitor mix for the headphones.
const FACTORY_SOURCES: [u8; 2] = [31, 32];

/// The unit that routes the outputs, and the Feature Unit and its channels that
/// set the headphones' level.
const ROUTER: u8 = 0x33;
const LEVEL_UNIT: u8 = 0x0a;
const LEVEL_CHANNELS: [u8; 2] = [5, 6];
/// The unit answers 0 dB for a level that it does not report. Neutrafi never
/// writes 0, so that its own full level still reads back.
const LOUDEST: i16 = -1;

pub(super) const NO_LEVEL: &str = "The interface does not report the level of the headphones now, so the system volume works in its place. Turn the knob for the headphones down a little to change that.";
pub(super) const OTHER_PROFILE: &str = "With this sound card profile the system volume works. Choose the HiFi profile to set the interface's own levels.";
pub(super) const NO_ROUTE: &str =
    "The headphones may stay silent: Neutrafi could not give them their own signal.";

/// Whether the unit lists `entity`. One that it does not have is never asked:
/// such a request can hang the unit.
fn has_unit(found: &Found, entity: u8) -> bool {
    found.configuration().is_ok_and(|bytes| {
        let units = parse_topology(&bytes).units;
        units.iter().any(|unit| unit.id == entity)
    })
}

/// Which of the interface's levels an output has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Level {
    /// The monitor level: the speakers of the iD14, the main output of the iD24.
    Monitor,
    Headphones,
}

/// The two outputs of the sound card's HiFi profile, by the profile's device
/// name in the sink name. The description can be translated.
pub(super) fn level_of(found: &Found, sink: &Sink) -> Option<Level> {
    if (found.vendor_id, found.product_id) != ID14_MKII {
        return Some(Level::Monitor);
    }
    let name = base_name(&sink.name);
    let is = |device: &str| name.ends_with(&format!(".HiFi__{device}__sink"));
    if is("Headphones") {
        Some(Level::Monitor)
    } else if is("Line") || is("Line1") {
        Some(Level::Headphones)
    } else {
        None
    }
}

/// The name Neutrafi shows. The sound server calls the speakers "Headphones".
pub(super) fn shown_name(found: &Found, sink: &Sink) -> Option<&'static str> {
    if (found.vendor_id, found.product_id) != ID14_MKII {
        return None;
    }
    Some(match level_of(found, sink)? {
        Level::Monitor => "Audient iD14 (Speakers)",
        Level::Headphones => "Audient iD14 (Headphones)",
    })
}

fn route_request(channel: u8, write: bool) -> ControlRequest {
    let node = UacNode {
        entity: ROUTER,
        selector: 0x06,
        channels: Vec::new(),
        interface: 0,
        uac2: true,
        scale: AUDIENT_SCALE,
        balance: Vec::new(),
    };
    // One byte per output, where a volume has two.
    ControlRequest {
        w_length: 1,
        ..node.request(channel, write)
    }
}

fn level_request(channel: u8, write: bool) -> ControlRequest {
    UacNode {
        entity: LEVEL_UNIT,
        selector: 0x02,
        channels: Vec::new(),
        interface: 0,
        uac2: true,
        scale: AUDIENT_SCALE,
        balance: Vec::new(),
    }
    .request(channel, write)
}

fn get<const N: usize>(
    transport: &mut Usbfs<'_>,
    request: ControlRequest,
) -> Result<[u8; N], DeviceError> {
    let mut data = [0; N];
    if transport.control(request, &mut data)? < N {
        return Err(DeviceError::Io("USB device sent a short reply".to_string()));
    }
    Ok(data)
}

/// The sources the headphone outputs have now.
pub(super) fn sources(found: &Found, transport: &mut Usbfs<'_>) -> Result<[u8; 2], DeviceError> {
    if !has_unit(found, ROUTER) {
        return Err(DeviceError::Unsupported(
            "the unit has no router".to_string(),
        ));
    }
    let [left, right] = HEADPHONE_OUTPUTS;
    let [left] = get(transport, route_request(left, false))?;
    let [right] = get(transport, route_request(right, false))?;
    Ok([left, right])
}

fn set_sources(transport: &mut Usbfs<'_>, sources: [u8; 2]) -> Result<(), DeviceError> {
    for (output, source) in HEADPHONE_OUTPUTS.into_iter().zip(sources) {
        transport.control(route_request(output, true), &mut [source])?;
    }
    Ok(())
}

/// Gives the headphones USB channels 3/4.
pub(super) fn route(transport: &mut Usbfs<'_>) -> Result<(), DeviceError> {
    set_sources(transport, OWN_SOURCES)
}

/// Writes back what the headphone outputs had, or the maker's setting.
pub(super) fn restore(transport: &mut Usbfs<'_>, had: [u8; 2]) -> Result<(), DeviceError> {
    let mixes = had.iter().all(|source| MIXES.contains(source));
    set_sources(transport, if mixes { had } else { FACTORY_SOURCES })
}

/// Both channels as the unit holds them. `None` when it reports no level.
fn channels(found: &Found, transport: &mut Usbfs<'_>) -> Result<Option<[i16; 2]>, DeviceError> {
    if !has_unit(found, LEVEL_UNIT) {
        return Ok(None);
    }
    let [left, right] = LEVEL_CHANNELS;
    let left = i16::from_le_bytes(get(transport, level_request(left, false))?);
    let right = i16::from_le_bytes(get(transport, level_request(right, false))?);
    Ok((left != 0 || right != 0).then_some([left, right]))
}

/// The probe's lines for the iD14: the headphones' level and route. Reads only.
pub(super) fn report(found: &Found, transport: &mut Usbfs<'_>) -> String {
    if (found.vendor_id, found.product_id) != ID14_MKII {
        return String::new();
    }
    let level = match channels(found, transport) {
        Ok(Some(raw)) => format!(
            "level={:.4}% raw={raw:?}",
            decode(AUDIENT_SCALE, raw[0].max(raw[1])) * 100.0
        ),
        Ok(None) => "not reported".to_string(),
        Err(error) => format!("error: {error}"),
    };
    let route = match sources(found, transport) {
        Ok(sources) => format!("{sources:?}"),
        Err(error) => format!("error: {error}"),
    };
    format!("  headphones channels 5/6 {level}\n  headphone outputs 4/5 sources={route}\n")
}

/// Reads the headphones' level, or writes `level`: the louder channel takes it
/// and the other moves by as many dB. Nothing is written when the unit reports
/// no level, since a step from a guessed level could be very loud.
pub(super) fn headphones(
    found: &Found,
    transport: &mut Usbfs<'_>,
    level: Option<f32>,
) -> Result<Option<DeviceVolume>, DeviceError> {
    // A read that fails is the same as no answer: the transport keeps the failure.
    let Ok(Some(mut held)) = channels(found, transport) else {
        return Ok(None);
    };
    if let Some(level) = level {
        let target = encode(AUDIENT_SCALE, level)
            .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".into()))?;
        let step = i32::from(target.min(LOUDEST)) - i32::from(held[0].max(held[1]));
        for (channel, value) in LEVEL_CHANNELS.into_iter().zip(&mut held) {
            let moved = (i32::from(*value) + step).clamp(i32::from(i16::MIN), LOUDEST.into());
            *value = moved as i16;
            transport.control(level_request(channel, true), &mut value.to_le_bytes())?;
        }
        let Ok(Some(now)) = channels(found, transport) else {
            return Ok(None);
        };
        held = now;
    }
    Ok(Some(DeviceVolume {
        level: decode(AUDIENT_SCALE, held[0].max(held[1])),
        writable: true,
        path: "usb".to_string(),
    }))
}
