//! USB hardware volume: descriptor parsing, per-family control selection,
//! request layout, level mapping and the sessions that read and write a
//! device. Pure logic over a [`Transport`], so it builds and tests on every
//! OS. The transports live in `macos/usb.rs` and `linux/usb.rs`; each
//! platform says which devices it drives this way.
//!
//! Safety: only controls returned by [`resolve`] and [`maker_control`] are ever written. Reads
//! (GET_CUR, GET RANGE, vendor GETs) may be used to probe; writes go only to
//! the node a family names. Readable controls are read before every write
//! and read back after it. Write-only controls start at level 0 (silent) in
//! each session, so the first change can only produce a quiet level.

mod choice;
mod control;
mod descriptor;
mod level;
mod maker;
mod scarlett2;
mod select;
mod sessions;
mod vendor;
pub use control::ControlSession;
pub use control::{UacNode, UsbVolumeControl};
// The device report names each unit with it.
pub(crate) use descriptor::parse_unit;
pub use descriptor::{parse_range, parse_topology, Topology, Unit, UnitKind, VolumeRange};
pub use level::{db_to_level, decode, encode, level_to_db, Scale};
#[cfg(windows)]
pub use maker::listed_control;
#[cfg(test)]
pub use maker::maker_ids;
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub use maker::TOPPING_E2X2;
pub use maker::{is_maker_model, maker_control, UNREADABLE};
// Linux drives listed families only (linux/usb.rs).
#[cfg_attr(not(target_os = "macos"), allow(unused_imports))]
pub use select::resolve;
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub use select::AUDIENT_SCALE;
pub use select::{family_control, in_families, Family};
pub use sessions::Sessions;

use crate::types::DeviceError;
use std::time::{Duration, Instant};

/// UAC2 CUR request; also UAC1 SET_CUR.
pub const REQUEST_CUR: u8 = 0x01;
/// UAC2 RANGE request.
pub const REQUEST_RANGE: u8 = 0x02;
/// UAC1 GET_CUR / GET_MIN / GET_MAX.
pub const UAC1_GET_CUR: u8 = 0x81;
pub const UAC1_GET_MIN: u8 = 0x82;
pub const UAC1_GET_MAX: u8 = 0x83;
/// bmRequestType for a class-specific SET to an interface recipient.
pub const REQUEST_TYPE_SET: u8 = 0x21;
/// bmRequestType for a class-specific GET from an interface recipient.
pub const REQUEST_TYPE_GET: u8 = 0xA1;
/// Feature Unit volume control selector (channel 0 is the master).
pub const FU_VOLUME_SELECTOR: u8 = 0x02;

/// Fallback Feature Unit range when the device answers no range request:
/// -96..0 dB in 1/256 dB.
pub const DEFAULT_MIN_RAW: i16 = -96 * 256;

/// Upper bound on records walked in one configuration blob.
const MAX_RECORDS: usize = 1024;
/// USB-Streaming terminal: where playback enters the device.
const USB_STREAMING_TERMINAL: u16 = 0x0101;

/// One control transfer on the default control pipe. The transport sends
/// `data.len()` as wLength; builders keep `w_length` equal to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlRequest {
    pub bm_request_type: u8,
    pub b_request: u8,
    pub w_value: u16,
    pub w_index: u16,
    pub w_length: u16,
}

/// Default-pipe access to one device. The macOS implementation never seizes
/// the device or claims an interface.
pub trait Transport {
    /// One control transfer. Returns the bytes transferred.
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError>;
    fn sleep(&mut self, duration: Duration);

    /// Sends one HID output report. `data` follows the report id; 0 means the
    /// device numbers none.
    fn hid_send(&mut self, _report: u8, _data: &[u8]) -> Result<(), DeviceError> {
        Err(no_hid())
    }

    /// The next HID input report with that id, without the id. 0 bytes: none
    /// came.
    fn hid_receive(&mut self, _report: u8, _data: &mut [u8]) -> Result<usize, DeviceError> {
        Err(no_hid())
    }

    /// A HID feature report, without its id.
    fn hid_feature(&mut self, _report: u8, _data: &mut [u8]) -> Result<usize, DeviceError> {
        Err(no_hid())
    }
}

fn no_hid() -> DeviceError {
    DeviceError::Unsupported("Neutrafi cannot send HID reports to this output here.".to_string())
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod tests_control;

#[cfg(test)]
#[path = "usb_volume/tests/control_more.rs"]
mod control_more;
