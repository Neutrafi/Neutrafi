//! Hardware volume over class-compliant USB MIDI, for interfaces whose main
//! output level is a MIDI-controlled setting rather than a USB Audio Class
//! feature unit. No device traffic here: the device table, message encoders,
//! the UCX II register decoder, endpoint matching and the known levels. The
//! transports live in `macos/midi.rs` and `windows/midi.rs`.
//!
//! Not included, for lack of verified protocol data: RME Fireface UFX II and
//! 802 FS (probably the same register protocol as the UCX II, but their
//! register maps are unverified) and Behringer XR18.

mod adi2;
pub mod levels;
mod ur824;

pub use adi2::{adi2_line_out, adi2_request, adi2_sysex, ADI2_LINE_OUT, ADI2_MIN_DB};
use std::time::Duration;
pub use ur824::{
    ur824_answer, ur824_change, ur824_level, ur824_request, ur824_value, UR824_KNOB, UR824_LINE_OUT,
};

/// How a device's main output level is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// RME ADI-2 series SysEx. `device` is the model byte.
    /// Source: RME "MIDITable_ADI-2" 1.2.
    RmeAdi2 { device: u8 },
    /// RME Fireface UCX II class-compliant register protocol.
    /// Source: github.com/michaelforney/oscmix (`oscmix.c` setreg and
    /// handleregs, `device_ffucxii.c`); oscmix wiki "Protocol".
    RmeUcxII,
    /// Behringer Flow 8 main bus fader: channel 8, CC 7. Set-only.
    Flow8,
    /// Steinberg UR824 mixer SysEx, line outputs 1 and 2. Linux only: see
    /// [`LINUX_ONLY`].
    SteinbergUr824,
}

/// Why macOS and Windows send a UR824 nothing. Its control port is on a
/// vendor interface, which Linux opens as a MIDI port. Steinberg's driver for
/// Windows hides it; no source says what the one for macOS does.
pub const LINUX_ONLY: &str = "Neutrafi can set this device's own volume on Linux only. On Windows, Steinberg's driver keeps the control port for its own mixer program. On macOS, nobody has checked yet whether the port can be used.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: &'static str,
    pub protocol: Protocol,
    /// 0-based ordinal of the MIDI port (destination and source) that carries
    /// the control protocol.
    pub port: usize,
    /// Setup the user must do on the device; appended to error text.
    pub hint: &'static str,
}

const RME_ADI2_HINT: &str = "enable MIDI Control in the device's setup menu, then try again";

/// Only these devices are ever sent MIDI. Matched by USB vendor/product ID.
pub const DEVICES: &[MidiDevice] = &[
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd2,
        name: "RME ADI-2 Pro",
        protocol: Protocol::RmeAdi2 { device: 0x72 },
        port: 0,
        hint: RME_ADI2_HINT,
    },
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd3,
        name: "RME ADI-2 DAC",
        protocol: Protocol::RmeAdi2 { device: 0x71 },
        port: 0,
        hint: RME_ADI2_HINT,
    },
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd4,
        name: "RME ADI-2/4 Pro SE",
        protocol: Protocol::RmeAdi2 { device: 0x73 },
        port: 0,
        hint: RME_ADI2_HINT,
    },
    MidiDevice {
        vendor_id: 0x2a39,
        product_id: 0x3fd9,
        name: "RME Fireface UCX II",
        protocol: Protocol::RmeUcxII,
        // oscmix opens ALSA rawmidi subdevice `,1` ("port 1" counted from 0),
        // i.e. the second port; the first port is the DIN MIDI jack.
        port: 1,
        hint: "put the interface in class-compliant mode",
    },
    MidiDevice {
        vendor_id: 0x1397,
        product_id: 0x050c,
        name: "Behringer Flow 8",
        protocol: Protocol::Flow8,
        port: 0,
        hint: "check that the mixer's USB MIDI port is connected",
    },
    MidiDevice {
        vendor_id: 0x0499,
        product_id: 0x1505,
        name: "Steinberg UR824",
        protocol: Protocol::SteinbergUr824,
        port: 0,
        hint: "check that no other program uses its MIDI port",
    },
];

pub fn lookup(vendor_id: u16, product_id: u16) -> Option<&'static MidiDevice> {
    DEVICES
        .iter()
        .find(|device| device.vendor_id == vendor_id && device.product_id == product_id)
}

/// Perceptual taper: dB = min_db * (1 - level)^2. Level clamps to 0..1, so
/// the result is never above 0 dB. `None` for a non-finite level.
pub fn level_to_db(level: f32, min_db: f64) -> Option<f64> {
    if !level.is_finite() {
        return None;
    }
    let level = f64::from(level.clamp(0.0, 1.0));
    Some(min_db * (1.0 - level).powi(2))
}

/// Inverse of [`level_to_db`]. Values above 0 dB read as 1.0.
pub fn db_to_level(db: f64, min_db: f64) -> f32 {
    if db >= 0.0 {
        return 1.0;
    }
    (1.0 - (db / min_db).clamp(0.0, 1.0).sqrt()) as f32
}

pub const UCX2_MIN_DB: f64 = -65.0;
/// Register value meaning -inf.
pub const UCX2_MUTE: i16 = -650;
/// Line out n volume is `0x0500 + 0x40 * (n - 1)`.
pub const UCX2_LINE_OUT_1: u16 = 0x0500;
pub const UCX2_LINE_OUT_2: u16 = 0x0540;
/// Writing 0x67CD here makes the device send a full register dump.
pub const UCX2_REFRESH: (u16, u16) = (0x3E04, 0x67CD);

/// UCX II register write: `F0 00 20 0D 10 00 <5 bytes> F7`. The word is
/// `reg << 16 | val` with bit 31 set so the total popcount is odd, sent as
/// five 7-bit groups, least significant first.
pub fn ucx2_sysex(reg: u16, val: u16) -> [u8; 12] {
    let reg = reg & 0x7FFF;
    let mut word = (u32::from(reg) << 16) | u32::from(val);
    if (reg.count_ones() + val.count_ones()).is_multiple_of(2) {
        word |= 1 << 31;
    }
    let mut out = [0xF0, 0x00, 0x20, 0x0D, 0x10, 0x00, 0, 0, 0, 0, 0, 0xF7];
    for (i, byte) in out[6..11].iter_mut().enumerate() {
        *byte = (word >> (7 * i)) as u8 & 0x7F;
    }
    out
}

/// Register updates in one complete UCX II SysEx frame (F0..F7). Empty for
/// anything that is not a sub-ID 0 register frame. Like oscmix, the parity
/// bit is not checked on receive.
pub fn ucx2_registers(frame: &[u8]) -> Vec<(u16, i16)> {
    let Some(data) = frame
        .strip_prefix(&[0xF0, 0x00, 0x20, 0x0D, 0x10, 0x00])
        .and_then(|rest| rest.strip_suffix(&[0xF7]))
    else {
        return Vec::new();
    };
    if !data.len().is_multiple_of(5) {
        return Vec::new();
    }
    data.as_chunks::<5>()
        .0
        .iter()
        .map(|b| {
            let word = u32::from(b[0] & 0x7F)
                | u32::from(b[1] & 0x7F) << 7
                | u32::from(b[2] & 0x7F) << 14
                | u32::from(b[3] & 0x7F) << 21
                | u32::from(b[4] & 0x0F) << 28;
            (((word >> 16) & 0x7FFF) as u16, word as u16 as i16)
        })
        .collect()
}

/// Level for a UCX II line-out register value (0.1 dB, -650 = -inf).
pub fn ucx2_level(value: i16) -> f32 {
    if value <= UCX2_MUTE {
        0.0
    } else {
        db_to_level(f64::from(value) / 10.0, UCX2_MIN_DB)
    }
}

pub const FLOW8_MIN_DB: f64 = -70.0;
/// CC value at 0 dB, assuming 1..127 is linear in dB over -70..+10 dB.
/// Behringer does not document the taper; this keeps the top at ~0 dB.
pub const FLOW8_ZERO_DB: u8 = 111;

/// Flow 8 main bus CC value: 0 = off, else 1..=111.
pub fn flow8_value(level: f32) -> Option<u8> {
    let db = level_to_db(level, FLOW8_MIN_DB)?;
    if level <= 0.0 {
        return Some(0);
    }
    let value = 1.0 + (db - FLOW8_MIN_DB) * 126.0 / 80.0;
    Some(value.round().clamp(1.0, f64::from(FLOW8_ZERO_DB)) as u8)
}

/// The message that asks a device for its level and changes nothing. `None`
/// where the device has no such request.
pub fn question(protocol: Protocol) -> Option<Vec<u8>> {
    match protocol {
        Protocol::RmeAdi2 { device } => Some(adi2_request(device).to_vec()),
        Protocol::RmeUcxII => {
            let (register, value) = UCX2_REFRESH;
            Some(ucx2_sysex(register, value).to_vec())
        }
        Protocol::Flow8 => None,
        // The knob first: it says whether the level means anything.
        Protocol::SteinbergUr824 => {
            Some([ur824_request(UR824_KNOB), ur824_request(UR824_LINE_OUT)].concat())
        }
    }
}

/// How long a device has to answer it.
pub const ANSWER_LIMIT: Duration = Duration::from_secs(1);

/// Every message to send for a level. `None` for a non-finite level.
/// The UCX II main pair is assumed to be outputs 1 and 2 (register 0x3050
/// selects it; reading that register is not implemented).
pub fn messages(protocol: Protocol, level: f32) -> Option<Vec<Vec<u8>>> {
    match protocol {
        Protocol::RmeAdi2 { device } => {
            let db = level_to_db(level, ADI2_MIN_DB)?;
            let tenths = (db * 10.0).round().clamp(ADI2_MIN_DB * 10.0, 0.0) as i16;
            let (addr, index) = ADI2_LINE_OUT;
            Some(vec![adi2_sysex(device, addr, index, tenths).to_vec()])
        }
        Protocol::RmeUcxII => {
            let db = level_to_db(level, UCX2_MIN_DB)?;
            let tenths = if level <= 0.0 {
                UCX2_MUTE
            } else {
                (db * 10.0).round().clamp(f64::from(UCX2_MUTE), 0.0) as i16
            };
            Some(
                [UCX2_LINE_OUT_1, UCX2_LINE_OUT_2]
                    .iter()
                    .map(|&reg| ucx2_sysex(reg, tenths as u16).to_vec())
                    .collect(),
            )
        }
        Protocol::Flow8 => Some(vec![vec![0xB7, 0x07, flow8_value(level)?]]),
        Protocol::SteinbergUr824 => {
            let value = ur824_value(level)?;
            Some(vec![ur824_change(UR824_LINE_OUT, value).to_vec()])
        }
    }
}

/// Reassembles SysEx frames from a MIDI byte stream that may split them
/// across packets. Real-time bytes inside a frame are skipped; any other
/// status byte aborts the frame.
#[derive(Debug, Default)]
pub struct SysexAssembler {
    buf: Vec<u8>,
    active: bool,
}

const SYSEX_MAX: usize = 64 * 1024;

impl SysexAssembler {
    pub fn push(&mut self, bytes: &[u8], mut done: impl FnMut(&[u8])) {
        for &byte in bytes {
            match byte {
                0xF0 => {
                    self.buf.clear();
                    self.buf.push(byte);
                    self.active = true;
                }
                0xF7 if self.active => {
                    self.buf.push(byte);
                    done(&self.buf);
                    self.active = false;
                }
                0xF8..=0xFF => {}
                0x80..=0xF7 => self.active = false,
                _ if self.active && self.buf.len() < SYSEX_MAX => self.buf.push(byte),
                _ => self.active = false,
            }
        }
    }
}

/// One MIDI port, flattened with its owning device's USB properties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiEndpoint {
    /// Enumeration index of the owning MIDI device.
    pub device: u32,
    pub location: Option<u32>,
    /// `vendor << 16 | product`.
    pub vendor_product: Option<u32>,
    pub entity: u32,
    pub index: u32,
    pub is_source: bool,
    pub name: String,
    pub unique_id: i32,
}

/// CoreAudio USB UIDs carry the location ID as bare hex in the field before
/// the last one: `AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2` is
/// location 0x01124000.
pub fn uid_location(uid: &str) -> Option<u32> {
    let fields: Vec<&str> = uid.split(':').collect();
    if fields.len() < 4 {
        return None;
    }
    u32::from_str_radix(fields[fields.len() - 2], 16).ok()
}

/// The MIDI device of the same USB device: same location ID, and a vendor/
/// product that, when present, agrees. Without any location match, a device
/// with no location property is accepted only if it is the single MIDI
/// device with this vendor/product.
fn match_device(location: u32, vendor_product: u32, endpoints: &[MidiEndpoint]) -> Option<u32> {
    if let Some(found) = endpoints
        .iter()
        .find(|endpoint| endpoint.location == Some(location))
    {
        return found
            .vendor_product
            .is_none_or(|value| value == vendor_product)
            .then_some(found.device);
    }
    let mut candidates = endpoints
        .iter()
        .filter(|endpoint| {
            endpoint.location.is_none() && endpoint.vendor_product == Some(vendor_product)
        })
        .map(|endpoint| endpoint.device);
    let first = candidates.next()?;
    candidates.all(|device| device == first).then_some(first)
}

/// The control port of a device: the endpoint named "... Port N" (N = port + 1)
/// if any, else the `port`-th endpoint in (entity, index) order.
fn pick_port(
    device: u32,
    is_source: bool,
    port: usize,
    endpoints: &[MidiEndpoint],
) -> Option<&MidiEndpoint> {
    let mut ports: Vec<&MidiEndpoint> = endpoints
        .iter()
        .filter(|endpoint| endpoint.device == device && endpoint.is_source == is_source)
        .collect();
    ports.sort_by_key(|endpoint| (endpoint.entity, endpoint.index));
    let label = format!("port {}", port + 1);
    ports
        .iter()
        .find(|endpoint| endpoint.name.to_lowercase().ends_with(&label))
        .or_else(|| ports.get(port))
        .copied()
}

/// Destination (required) and source (for readback) for a table device.
pub fn select_endpoints<'a>(
    location: u32,
    model: &MidiDevice,
    endpoints: &'a [MidiEndpoint],
) -> Option<(&'a MidiEndpoint, Option<&'a MidiEndpoint>)> {
    let vendor_product = u32::from(model.vendor_id) << 16 | u32::from(model.product_id);
    let device = match_device(location, vendor_product, endpoints)?;
    let destination = pick_port(device, false, model.port, endpoints)?;
    Some((destination, pick_port(device, true, model.port, endpoints)))
}

#[cfg(test)]
mod tests;
