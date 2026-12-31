//! DACs whose volume is their maker's own control, not a USB Audio one. On
//! several of them 0 is full level. So only values of the model's own scale are
//! ever sent, and nothing is written unless the device first reported a value
//! on that scale: no default, zeroed or missing value can become a level. The
//! exception is a model that cannot be read at all, whose level is unknown
//! until it is set. None of these models is tested on the real device yet.

mod hid;
mod register;

use super::descriptor::parse_functions;
use super::{Transport, UnitKind, UsbVolumeControl};
use crate::types::DeviceError;

/// Why such a control is left alone when its level cannot be read.
pub const UNREADABLE: &str = "This output has its own volume over USB, but its answer about the level could not be used, so Neutrafi does not change it. A volume that the system has for this output still works.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Vendor control transfers with a table of register values.
    Register(register::Register),
    /// HID reports.
    Hid(hid::Hid),
}

#[derive(Clone, Copy, Debug)]
struct Model {
    vendor_id: u16,
    product_id: u16,
    /// The product names that narrow an id other devices share. Empty: any.
    products: &'static [&'static str],
    protocol: Protocol,
}

const fn row(vendor_id: u16, product_id: u16, protocol: Protocol) -> Model {
    named(vendor_id, product_id, &[], protocol)
}

const fn named(
    vendor_id: u16,
    product_id: u16,
    products: &'static [&'static str],
    protocol: Protocol,
) -> Model {
    Model {
        vendor_id,
        product_id,
        products,
        protocol,
    }
}

const MOONDROP: u16 = 0x2fc6;
const FIIO: u16 = 0x2972;
/// Ids of the USB chip's maker, which other devices use too.
const THESYCON: u16 = 0x152a;
const XMOS: u16 = 0x20b1;
const MINIDSP: u16 = 0x2752;
/// Topping E2x2 OTG. A newer Linux kernel drives it itself, see `linux/usb.rs`.
pub const TOPPING_E2X2: (u16, u16) = (THESYCON, 0x8756);

const DS3_NAMES: &[&str] = &["Fosi Audio DS3"];
const C1_NAMES: &[&str] = &["Fosi StepSense C1", "Fosi Audio C1"];

const MODELS: &[Model] = &[
    row(MOONDROP, 0xf06a, register::DAWN),      // Moondrop Dawn Pro
    row(MOONDROP, 0xf067, register::DAWN),      // Moondrop Dawn 4.4
    row(MOONDROP, 0xf068, register::DAWN),      // Moondrop Dawn 3.5
    row(MOONDROP, 0xf06b, register::MOONRIVER), // Moondrop Moonriver 2 Ti
    row(FIIO, 0x0055, register::KA5),           // FiiO KA5
    row(FIIO, 0x0104, hid::KA15),               // FiiO KA15
    row(FIIO, 0x0103, hid::KA15),
    row(FIIO, 0x0102, hid::JA11), // FiiO JA11
    row(FIIO, 0x0101, hid::JA11),
    row(FIIO, 0x0126, hid::SNOWSKY), // SnowSky Melody
    row(FIIO, 0x0127, hid::SNOWSKY),
    row(FIIO, 0x0147, hid::SNOWSKY), // SnowSky Tiny A
    row(FIIO, 0x0146, hid::SNOWSKY),
    row(FIIO, 0x0151, hid::SNOWSKY), // JadeAudio JIEZI
    row(FIIO, 0x0150, hid::SNOWSKY),
    named(THESYCON, 0x889b, DS3_NAMES, hid::DS3),
    named(XMOS, 0x80d5, DS3_NAMES, hid::DS3),
    named(THESYCON, 0x27c1, C1_NAMES, hid::C1),
    row(MINIDSP, 0x0011, hid::MINIDSP), // miniDSP 2x4HD
    row(TOPPING_E2X2.0, TOPPING_E2X2.1, hid::TOPPING_E2X2),
];

fn model(vendor_id: u16, product_id: u16, product: &str) -> Option<Model> {
    MODELS.iter().copied().find(|model| {
        model.vendor_id == vendor_id
            && model.product_id == product_id
            && (model.products.is_empty() || model.products.contains(&product))
    })
}

/// Whether VID:PID and the product name are a model with its maker's volume.
pub fn is_maker_model(vendor_id: u16, product_id: u16, product: &str) -> bool {
    model(vendor_id, product_id, product).is_some()
}

/// Every model: its ids, whether it goes over HID, and its product names.
#[cfg(test)]
pub fn maker_ids() -> impl Iterator<Item = (u16, u16, bool, &'static [&'static str])> {
    MODELS.iter().map(|model| {
        let hid = matches!(model.protocol, Protocol::Hid(_));
        (model.vendor_id, model.product_id, hid, model.products)
    })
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
    product: &str,
    descriptor: &[u8],
) -> Option<UsbVolumeControl> {
    let model = model(vendor_id, product_id, product)?;
    has_no_standard_volume(descriptor).then_some(UsbVolumeControl::Maker(model.protocol))
}

/// The control of a listed model, and whether HID reports reach it. For
/// Windows, which reads no descriptor here: it asks only about an output
/// without a hardware volume, so there is no standard one.
#[cfg(any(windows, test))]
pub fn listed_control(
    vendor_id: u16,
    product_id: u16,
    product: &str,
) -> Option<(UsbVolumeControl, bool)> {
    let model = model(vendor_id, product_id, product)?;
    let over_hid = matches!(model.protocol, Protocol::Hid(_));
    Some((UsbVolumeControl::Maker(model.protocol), over_hid))
}

fn unreadable() -> DeviceError {
    DeviceError::Unsupported(UNREADABLE.to_string())
}

impl Protocol {
    /// Whether the device tells its level. One that does not is only written.
    pub(super) fn readable(self) -> bool {
        !matches!(self, Self::Hid(hid::Hid::ToppingE2x2))
    }

    /// The level the device holds, 0..1.
    pub(super) fn read(self, transport: &mut dyn Transport) -> Result<f32, DeviceError> {
        match self {
            Self::Register(register) => register.read(transport),
            Self::Hid(hid) => hid.read(transport),
        }
    }

    /// Writes a level and returns the one the device should now hold.
    pub(super) fn write(
        self,
        transport: &mut dyn Transport,
        level: f32,
    ) -> Result<f32, DeviceError> {
        // Anything that is not a number is the quietest level.
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Self::Register(register) => register.write(transport, level),
            Self::Hid(hid) => hid.write(transport, level),
        }
    }
}

#[cfg(test)]
mod tests;
