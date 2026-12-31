//! The transfers of the iD14 mixer and the parts its descriptor lists.

use super::{HEADPHONES, INPUTS, MIXER, MIX_LEVELS, MONITOR, ROUTER};
use crate::types::DeviceError;
use crate::usb_volume::{parse_topology, ControlRequest, Transport};

/// One transfer to the unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Write {
    pub(crate) request: ControlRequest,
    pub(crate) data: Vec<u8>,
}

/// Which parts the unit's descriptor lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(super) mix_levels: bool,
    pub(super) monitor: bool,
    pub(super) headphones: bool,
    pub(super) inputs: bool,
    pub(super) router: bool,
    /// The headphones have no sound output of their own, so their level is a
    /// control of the mixer.
    pub(crate) headphone_level: bool,
}

/// The logical channels of unit `id`: of a Feature Unit its channels, of a
/// mixer or extension unit its output channels. UAC2 records.
pub(super) fn channels(descriptor: &[u8], id: u8) -> Option<u8> {
    let mut rest = descriptor;
    let mut in_audio_control = false;
    while let Some(&length) = rest.first() {
        let length = usize::from(length);
        if length < 2 || length > rest.len() {
            break;
        }
        let (record, after) = rest.split_at(length);
        rest = after;
        if record[1] == 0x04 {
            in_audio_control = record.get(5..7) == Some(&[0x01, 0x01]);
        }
        if !in_audio_control || record[1] != 0x24 || record.get(3) != Some(&id) {
            continue;
        }
        match record[2] {
            // bmaControls holds four bytes per channel, the master first.
            0x06 => return u8::try_from((length.checked_sub(6)? / 4).checked_sub(1)?).ok(),
            // bNrChannels follows the input pins.
            0x04 => return record.get(5 + usize::from(*record.get(4)?)).copied(),
            0x09 => return record.get(7 + usize::from(*record.get(6)?)).copied(),
            _ => {}
        }
    }
    None
}

impl Layout {
    /// `None` when the descriptor lists no mixer of the expected size.
    pub(crate) fn read(descriptor: &[u8], headphone_level: bool) -> Option<Self> {
        let topology = parse_topology(descriptor);
        let has = |unit: u8, count: u8| {
            channels(descriptor, unit).is_some_and(|channels| channels >= count)
        };
        let feeds = topology.units.iter().find(|unit| unit.id == MIXER)?;
        let inputs: u32 = feeds
            .sources
            .iter()
            .filter_map(|unit| channels(descriptor, *unit))
            .map(u32::from)
            .sum();
        (has(MIXER, 6) && inputs >= 16).then(|| Self {
            mix_levels: has(MIX_LEVELS, 6),
            monitor: topology.units.iter().any(|unit| unit.id == MONITOR),
            headphones: has(HEADPHONES, 6),
            inputs: has(INPUTS, 2),
            router: has(ROUTER, 6),
            headphone_level: headphone_level && has(HEADPHONES, 6),
        })
    }
}

fn request(unit: u8, selector: u8, channel: u8, length: u16, write: bool) -> ControlRequest {
    ControlRequest {
        bm_request_type: if write { 0x21 } else { 0xA1 },
        b_request: 0x01,
        w_value: (u16::from(selector) << 8) | u16::from(channel),
        // Linux puts the claimed spare interface in the low byte.
        w_index: u16::from(unit) << 8,
        w_length: length,
    }
}

pub(super) fn write(unit: u8, selector: u8, channel: u8, data: &[u8]) -> Write {
    Write {
        request: request(unit, selector, channel, data.len() as u16, true),
        data: data.to_vec(),
    }
}

pub(super) fn raw(db: f32) -> [u8; 2] {
    ((db * 256.0).round() as i16).to_le_bytes()
}

pub(super) fn get<const N: usize>(
    transport: &mut dyn Transport,
    unit: u8,
    selector: u8,
    channel: u8,
) -> Result<[u8; N], DeviceError> {
    let mut data = [0; N];
    let asked = request(unit, selector, channel, N as u16, false);
    if transport.control(asked, &mut data)? < N {
        return Err(DeviceError::Io("USB device sent a short reply".to_string()));
    }
    Ok(data)
}

pub(super) fn get_db(
    transport: &mut dyn Transport,
    unit: u8,
    selector: u8,
    channel: u8,
) -> Result<f32, DeviceError> {
    let data = get::<2>(transport, unit, selector, channel)?;
    Ok(f32::from(i16::from_le_bytes(data)) / 256.0)
}

/// Sends `writes` in order and stops at the first that fails.
pub(crate) fn send(transport: &mut dyn Transport, writes: &[Write]) -> Result<(), DeviceError> {
    for write in writes {
        transport.control(write.request, &mut write.data.clone())?;
    }
    Ok(())
}
