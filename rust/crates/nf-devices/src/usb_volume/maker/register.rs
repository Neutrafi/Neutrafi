//! Moondrop (ComTrue) and FiiO KA5 volume over vendor control transfers.
//! Byte layouts and tables: Tommy-Geenexus/usb-dongle-control (MIT) and
//! RetR0-hex/moondrop-dawn-pro-gui (MIT).

use super::super::{ControlRequest, Transport};
use super::{unreadable, Protocol};
use crate::types::DeviceError;
use std::time::Duration;

/// Vendor request to the "other" recipient: it needs no claimed interface.
const OUT: u8 = 0x43;
const IN: u8 = 0xC3;
const REQUEST_WRITE: u8 = 0xA0;
const REQUEST_READ: u8 = 0xA1;
const INDEX: u16 = 0x09A0;
const LENGTH: usize = 7;
const SET_VOLUME: u8 = 0x04;
const GET_VOLUME: u8 = 0xA2;
/// The gap the maker's app leaves between two transfers.
const GAP: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Register {
    /// The first byte of every command.
    prefix: u8,
    /// What a reply to a volume read starts with. A zeroed or stale buffer
    /// does not, so it is never taken for full level.
    reply: &'static [u8],
    /// Register values, quietest first.
    steps: &'static [u8],
}

const fn register(prefix: u8, reply: &'static [u8], steps: &'static [u8]) -> Protocol {
    Protocol::Register(Register {
        prefix,
        reply,
        steps,
    })
}

const MOONDROP_REPLY: &[u8] = &[0xA0, 0xA5, GET_VOLUME];

pub(super) const DAWN: Protocol = register(0xC0, MOONDROP_REPLY, &DAWN_STEPS);
pub(super) const MOONRIVER: Protocol = register(0xC0, MOONDROP_REPLY, &MOONRIVER_STEPS);
/// suprcharg3d/dongleCTRL reads `A7` at the start of a KA5 reply.
pub(super) const KA5: Protocol = register(0xC7, &[0xA7], &KA5_STEPS);

#[rustfmt::skip]
const DAWN_STEPS: [u8; 61] = [
    0xFF, 0xC8, 0xB4, 0xAA, 0xA0, 0x96, 0x8C, 0x82, 0x7A, 0x74, 0x6E, 0x6A, 0x66, 0x62, 0x5E, 0x5A,
    0x58, 0x56, 0x54, 0x52, 0x50, 0x4E, 0x4C, 0x4A, 0x48, 0x46, 0x44, 0x42, 0x40, 0x3E, 0x3C, 0x3A,
    0x38, 0x36, 0x34, 0x32, 0x30, 0x2E, 0x2C, 0x2A, 0x28, 0x26, 0x24, 0x22, 0x20, 0x1E, 0x1C, 0x1A,
    0x18, 0x16, 0x14, 0x12, 0x10, 0x0E, 0x0C, 0x0A, 0x08, 0x06, 0x04, 0x02, 0x00,
];

/// The register counts 0..100 down from full level.
const MOONRIVER_STEPS: [u8; 101] = {
    let mut steps = [0; 101];
    let mut at = 0;
    while at <= 100 {
        steps[at] = 100 - at as u8;
        at += 1;
    }
    steps
};

#[rustfmt::skip]
const KA5_STEPS: [u8; 61] = [
    255, 190, 182, 174, 166, 158, 150, 142, 134, 126, 120, 114, 108, 102, 96, 90,
    86, 82, 78, 74, 70, 66, 62, 58, 54, 50, 48, 46, 44, 42, 40, 38,
    36, 34, 32, 30, 28, 26, 24, 22, 20, 19, 18, 17, 16, 15, 14, 13,
    12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0,
];

impl Register {
    /// Sends `command` with one data byte.
    fn send(
        self,
        transport: &mut dyn Transport,
        command: u8,
        value: u8,
    ) -> Result<(), DeviceError> {
        let mut data = [self.prefix, 0xA5, command, value, 0, 0, 0];
        transport.sleep(GAP);
        transport.control(request(OUT, REQUEST_WRITE), &mut data)?;
        Ok(())
    }

    pub(super) fn read(self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        self.send(transport, GET_VOLUME, 0)?;
        let mut data = [0_u8; LENGTH];
        transport.sleep(GAP);
        let length = transport.control(request(IN, REQUEST_READ), &mut data)?;
        // The value is the fifth byte.
        if length < 5 || !data.starts_with(self.reply) {
            return Err(unreadable());
        }
        let step = self.steps.iter().position(|step| *step == data[4]);
        step.map(|step| step as f32 / self.top())
            .ok_or_else(unreadable)
    }

    pub(super) fn write(
        self,
        transport: &mut dyn Transport,
        level: f32,
    ) -> Result<f32, DeviceError> {
        // A level that is not a number rounds to step 0, the quietest.
        let step = (level.clamp(0.0, 1.0) * self.top()).round() as usize;
        self.send(transport, SET_VOLUME, self.steps[step])?;
        Ok(step as f32 / self.top())
    }

    fn top(self) -> f32 {
        (self.steps.len() - 1) as f32
    }
}

fn request(bm_request_type: u8, b_request: u8) -> ControlRequest {
    ControlRequest {
        bm_request_type,
        b_request,
        w_value: 0,
        w_index: INDEX,
        w_length: LENGTH as u16,
    }
}
