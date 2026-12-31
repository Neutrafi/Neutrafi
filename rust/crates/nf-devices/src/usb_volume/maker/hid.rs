//! Volume over HID reports: FiiO's frames, Fosi's DS3 and C1, miniDSP and
//! the Topping E2x2. Byte layouts: Chronosauros/contour (Apache-2.0),
//! DivitMittal/fiioctl (MIT), mrene/minidsp-rs (Apache-2.0) and, for the
//! facts of the E2x2 only, the Linux kernel's `mixer_topping.c`.

use super::super::{db_to_level, level_to_db, Transport};
use super::{unreadable, Protocol};
use crate::types::DeviceError;
use std::time::Duration;

/// The gap before every report that is sent.
const GAP: Duration = Duration::from_millis(100);
/// How long a Fosi takes to put its answer where it is read.
const FOSI_ANSWER: Duration = Duration::from_millis(60);
/// Reports of other things read past before the answer is given up.
const OTHER_REPORTS: usize = 16;

const FIIO_GET: [u8; 2] = [0xBB, 0x0B];
const FIIO_SET: [u8; 2] = [0xAA, 0x0A];
const FIIO_MAXIMUM: u8 = 0x01;
const FIIO_VOLUME: u8 = 0x02;

const FOSI_ID: u8 = 1;
const FOSI_MAGIC: u8 = 0x77;
const FOSI_SET: u8 = 0x93;
const FOSI_GET: u8 = 0x94;

const MINIDSP_MIN_DB: f64 = -127.0;
/// The quietest value of the master volume, -127 dB. 0 is 0 dB.
const MINIDSP_QUIETEST: u8 = 0xFE;

/// The two halves of the E2x2's fader for outputs 1 and 2.
const TOPPING_FADER: [u8; 2] = [0x31, 0x32];
const TOPPING_VOLUME: u8 = 0x03;
/// The fader's quietest step, -80 dB. Below it is off.
const TOPPING_MIN_DB: f64 = -80.0;
/// 0 dB of its linear gain.
const TOPPING_UNITY: f64 = (1_u32 << 25) as f64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hid {
    /// Higher is louder, 0..60, or up to the maximum the unit names.
    Fiio {
        report: u8,
        /// Bytes of a report after its id.
        length: usize,
        asks_maximum: bool,
        /// How long a write takes to hold.
        settle_ms: u64,
    },
    /// Higher is louder, 0..max.
    Fosi { max: u8, settle_ms: u64 },
    /// Attenuation in 0.5 dB steps: 0 is full level.
    MiniDsp,
    /// A fader in whole dB, -80..0 and off, that cannot be read.
    ToppingE2x2,
}

const fn fiio(report: u8, length: usize, asks_maximum: bool, settle_ms: u64) -> Protocol {
    Protocol::Hid(Hid::Fiio {
        report,
        length,
        asks_maximum,
        settle_ms,
    })
}

pub(super) const KA15: Protocol = fiio(7, 63, true, 100);
/// A write to a JA11 takes about 1.1 s.
pub(super) const JA11: Protocol = fiio(2, 20, false, 1100);
/// SnowSky Melody, SnowSky Tiny A and JadeAudio JIEZI.
pub(super) const SNOWSKY: Protocol = fiio(7, 63, false, 100);
pub(super) const DS3: Protocol = Protocol::Hid(Hid::Fosi {
    max: 60,
    settle_ms: 700,
});
pub(super) const C1: Protocol = Protocol::Hid(Hid::Fosi {
    max: 67,
    settle_ms: 60,
});
pub(super) const MINIDSP: Protocol = Protocol::Hid(Hid::MiniDsp);
pub(super) const TOPPING_E2X2: Protocol = Protocol::Hid(Hid::ToppingE2x2);

/// CRC-8/MAXIM: reflected polynomial 0x31, start 0.
fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |crc, byte| {
        (0..8).fold(crc ^ byte, |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { 0x8C } else { 0 }
        })
    })
}

/// A FiiO frame with sequence 0, padded to `length`.
fn fiio_frame(header: [u8; 2], command: u8, data: &[u8], length: usize) -> Vec<u8> {
    let mut frame = vec![header[0], header[1], 0, 0, command, data.len() as u8];
    frame.extend_from_slice(data);
    frame.push(crc8(&frame));
    frame.push(0xEE);
    frame.resize(length, 0);
    frame
}

/// The one byte a FiiO answers for `command`. Its checksum is not the same
/// sum on every model, so the frame is checked by its shape.
fn fiio_value(reply: &[u8], command: u8) -> Option<u8> {
    let frame = reply.get(..9)?;
    let shape = frame[..2] == FIIO_GET && frame[2] == 0;
    (shape && frame[4] == command && frame[5] == 1 && frame[8] == 0xEE).then_some(frame[6])
}

/// A miniDSP frame: length, payload, sum of what came before, padded.
fn minidsp_frame(payload: &[u8]) -> [u8; 64] {
    let mut frame = [0xFF; 64];
    frame[0] = payload.len() as u8 + 1;
    frame[1..=payload.len()].copy_from_slice(payload);
    let end = payload.len() + 1;
    frame[end] = frame[..end]
        .iter()
        .fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
    frame
}

/// CRC-16/MODBUS.
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { 0xA001 } else { 0 }
        })
    })
}

/// An E2x2 frame: `22 33 20 01 01`, target, property, the value, the checksum
/// of bytes 2..11 and `66 77`.
fn topping_frame(target: u8, value: u32) -> [u8; 15] {
    let mut frame = [
        0x22, 0x33, 0x20, 0x01, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0x66, 0x77,
    ];
    frame[5] = target;
    frame[6] = TOPPING_VOLUME;
    frame[7..11].copy_from_slice(&value.to_be_bytes());
    let checksum = crc16(&frame[2..11]).to_be_bytes();
    frame[11..13].copy_from_slice(&checksum);
    frame
}

/// The linear gain for a level, and the level it stands for. 0 is off.
fn topping_gain(level: f32) -> (u32, f32) {
    if level <= 0.0 {
        return (0, 0.0);
    }
    let db = level_to_db(level, TOPPING_MIN_DB).round().min(0.0);
    let gain = (TOPPING_UNITY * 10f64.powf(db / 20.0)).round() as u32;
    (gain, db_to_level(db, TOPPING_MIN_DB))
}

/// Sends a report and reads until `value` finds its answer.
fn ask(
    transport: &mut dyn Transport,
    report: u8,
    request: &[u8],
    value: impl Fn(&[u8]) -> Option<u8>,
) -> Result<u8, DeviceError> {
    send(transport, report, request)?;
    for _ in 0..OTHER_REPORTS {
        let mut data = [0_u8; 64];
        let length = transport.hid_receive(report, &mut data)?.min(data.len());
        if length == 0 {
            break;
        }
        if let Some(value) = value(&data[..length]) {
            return Ok(value);
        }
    }
    Err(unreadable())
}

fn send(transport: &mut dyn Transport, report: u8, data: &[u8]) -> Result<(), DeviceError> {
    transport.sleep(GAP);
    transport.hid_send(report, data)
}

fn fosi_frame(command: u8, value: u8) -> [u8; 63] {
    let mut frame = [0; 63];
    frame[..3].copy_from_slice(&[FOSI_MAGIC, command, value]);
    frame
}

/// The top of a FiiO's scale.
fn fiio_maximum(
    transport: &mut dyn Transport,
    report: u8,
    length: usize,
    asks: bool,
) -> Result<u8, DeviceError> {
    if !asks {
        return Ok(60);
    }
    let request = fiio_frame(FIIO_GET, FIIO_MAXIMUM, &[], length);
    let max = ask(transport, report, &request, |reply| {
        fiio_value(reply, FIIO_MAXIMUM)
    })?;
    // 60 or 120 by the unit's volume steps, or a limit below that.
    (1..=120)
        .contains(&max)
        .then_some(max)
        .ok_or_else(unreadable)
}

impl Hid {
    pub(super) fn read(self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        match self {
            Self::Fiio {
                report,
                length,
                asks_maximum,
                ..
            } => {
                let max = fiio_maximum(transport, report, length, asks_maximum)?;
                let request = fiio_frame(FIIO_GET, FIIO_VOLUME, &[], length);
                let value = ask(transport, report, &request, |reply| {
                    fiio_value(reply, FIIO_VOLUME)
                })?;
                within(value, max)
            }
            Self::Fosi { max, .. } => {
                send(transport, FOSI_ID, &fosi_frame(FOSI_GET, 0))?;
                transport.sleep(FOSI_ANSWER);
                let mut reply = [0_u8; 63];
                let length = transport.hid_feature(FOSI_ID, &mut reply)?;
                // The buffer can still hold the answer to something else.
                if length < 3 || reply[..2] != [FOSI_MAGIC, FOSI_GET] {
                    return Err(unreadable());
                }
                within(reply[2], max)
            }
            Self::MiniDsp => {
                let request = minidsp_frame(&[0x05, 0xFF, 0xDA, 0x01]);
                let value = ask(transport, 0, &request, |reply| {
                    let frame = reply.get(..5)?;
                    (frame[..4] == [0x05, 0x05, 0xFF, 0xDA]).then_some(frame[4])
                })?;
                if value > MINIDSP_QUIETEST {
                    return Err(unreadable());
                }
                Ok(db_to_level(-f64::from(value) / 2.0, MINIDSP_MIN_DB))
            }
            // Never asked: see `Protocol::readable`.
            Self::ToppingE2x2 => Err(unreadable()),
        }
    }

    /// `level` is 0..1, checked by the caller.
    pub(super) fn write(
        self,
        transport: &mut dyn Transport,
        level: f32,
    ) -> Result<f32, DeviceError> {
        match self {
            Self::Fiio {
                report,
                length,
                asks_maximum,
                settle_ms,
            } => {
                let max = fiio_maximum(transport, report, length, asks_maximum)?;
                let value = (level * f32::from(max)).round() as u8;
                let frame = fiio_frame(FIIO_SET, FIIO_VOLUME, &[value], length);
                send(transport, report, &frame)?;
                transport.sleep(Duration::from_millis(settle_ms));
                Ok(f32::from(value) / f32::from(max))
            }
            Self::Fosi { max, settle_ms } => {
                let value = (level * f32::from(max)).round() as u8;
                send(transport, FOSI_ID, &fosi_frame(FOSI_SET, value))?;
                transport.sleep(Duration::from_millis(settle_ms));
                Ok(f32::from(value) / f32::from(max))
            }
            Self::MiniDsp => {
                let steps = -level_to_db(level, MINIDSP_MIN_DB) * 2.0;
                let value = (steps.round() as u8).min(MINIDSP_QUIETEST);
                send(transport, 0, &minidsp_frame(&[0x42, value]))?;
                Ok(db_to_level(-f64::from(value) / 2.0, MINIDSP_MIN_DB))
            }
            Self::ToppingE2x2 => {
                let (gain, held) = topping_gain(level);
                for target in TOPPING_FADER {
                    send(transport, 0, &topping_frame(target, gain))?;
                }
                Ok(held)
            }
        }
    }
}

/// The level of `value` on a scale up to `max`.
fn within(value: u8, max: u8) -> Result<f32, DeviceError> {
    (value <= max)
        .then(|| f32::from(value) / f32::from(max))
        .ok_or_else(unreadable)
}

#[cfg(test)]
mod tests;
