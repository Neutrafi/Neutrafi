//! DACs whose volume is a register of their maker, not a USB Audio control.
//! On most of them 0 is full level. So the only values ever sent are entries
//! of the model's own table, and nothing is written unless the device first
//! reported a value from that table: no default, zeroed or missing value can
//! become a level. None of these models is tested on the real device yet.

mod register;

use super::descriptor::parse_functions;
use super::{Transport, UnitKind, UsbVolumeControl};
use crate::types::DeviceError;

/// Why such a control is left alone when its level cannot be read.
pub const UNREADABLE: &str = "This output has its own volume over USB, but its answer about the level could not be used, so Neutrafi leaves it alone. The system volume works in its place.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Vendor control transfers with a table of register values.
    Register(register::Register),
}

#[derive(Clone, Copy, Debug)]
struct Model {
    vendor_id: u16,
    product_id: u16,
    protocol: Protocol,
}

const fn row(vendor_id: u16, product_id: u16, protocol: Protocol) -> Model {
    Model {
        vendor_id,
        product_id,
        protocol,
    }
}

const MOONDROP: u16 = 0x2fc6;
const FIIO: u16 = 0x2972;

const MODELS: &[Model] = &[
    row(MOONDROP, 0xf06a, register::DAWN),      // Moondrop Dawn Pro
    row(MOONDROP, 0xf067, register::DAWN),      // Moondrop Dawn 4.4
    row(MOONDROP, 0xf068, register::DAWN),      // Moondrop Dawn 3.5
    row(MOONDROP, 0xf06b, register::MOONRIVER), // Moondrop Moonriver 2 Ti
    row(FIIO, 0x0055, register::KA5),           // FiiO KA5
];

fn model(vendor_id: u16, product_id: u16) -> Option<Model> {
    MODELS
        .iter()
        .copied()
        .find(|model| model.vendor_id == vendor_id && model.product_id == product_id)
}

/// Whether VID:PID names a model whose volume is its maker's register.
pub fn is_maker_model(vendor_id: u16, product_id: u16) -> bool {
    model(vendor_id, product_id).is_some()
}

/// Every id that [`is_maker_model`] knows.
#[cfg(test)]
pub fn maker_ids() -> impl Iterator<Item = (u16, u16)> {
    MODELS
        .iter()
        .map(|model| (model.vendor_id, model.product_id))
}

/// Whether the descriptor shows a playback path without a standard volume on
/// it. With one, the system sets that, and a second attenuator would multiply.
fn has_no_standard_volume(descriptor: &[u8]) -> bool {
    let mut playback = false;
    for topology in parse_functions(descriptor) {
        for id in topology.playback_path() {
            playback = true;
            let standard = topology.unit(id).is_some_and(|unit| {
                unit.kind == UnitKind::Feature
                    && (unit.master_volume || !unit.channel_volumes.is_empty())
            });
            if standard {
                return false;
            }
        }
    }
    // A descriptor that shows no playback path proves nothing.
    playback
}

/// The maker's control of a listed model, when its descriptor has no standard
/// volume. Sends nothing.
pub fn maker_control(
    vendor_id: u16,
    product_id: u16,
    descriptor: &[u8],
) -> Option<UsbVolumeControl> {
    let model = model(vendor_id, product_id)?;
    has_no_standard_volume(descriptor).then_some(UsbVolumeControl::Maker(model.protocol))
}

fn unreadable() -> DeviceError {
    DeviceError::Unsupported(UNREADABLE.to_string())
}

impl Protocol {
    /// The level the device holds, 0..1.
    pub(super) fn read(self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        match self {
            Self::Register(register) => register.read(transport),
        }
    }

    /// Writes a level and returns the one the device should now hold.
    pub(super) fn write(
        self,
        transport: &mut dyn Transport,
        level: f32,
    ) -> Result<f32, DeviceError> {
        match self {
            Self::Register(register) => register.write(transport, level),
        }
    }
}

#[cfg(test)]
mod tests;
