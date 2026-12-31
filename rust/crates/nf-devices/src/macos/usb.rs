// USB hardware-volume path for the Core Audio backend. The C transport in
// usb.c opens devices non-exclusively and sends only default-pipe requests.
// Descriptor parsing, family selection and the protocols live in
// crate::usb_volume, as do the per-UID sessions; this file matches devices.

use super::hid;
use crate::types::{AudioDevice, DeviceError, DeviceVolume, Transport as AudioTransport};
use crate::usb_volume::{self as uv, ControlRequest, Sessions, Transport, UsbVolumeControl};
use std::fmt::Write as _;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub(super) mod report;

const DEVICE_CAPACITY: usize = 128;
const DESCRIPTOR_START: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct FfiUsbDevice {
    pub(super) location_id: u32,
    pub(super) vendor_id: u16,
    pub(super) product_id: u16,
    /// The registry entry, new after each replug.
    pub(super) entry_id: u64,
    /// UTF-8 with a zero at the end.
    product: [u8; 64],
}

impl Default for FfiUsbDevice {
    fn default() -> Self {
        Self {
            location_id: 0,
            vendor_id: 0,
            product_id: 0,
            entry_id: 0,
            product: [0; 64],
        }
    }
}

impl FfiUsbDevice {
    fn product(&self) -> &str {
        std::ffi::CStr::from_bytes_until_nul(&self.product)
            .ok()
            .and_then(|name| name.to_str().ok())
            .unwrap_or_default()
    }
}

unsafe extern "C" {
    fn nf_usb_list(out: *mut FfiUsbDevice, capacity: usize, count: *mut usize) -> i32;
    fn nf_usb_config(location_id: u32, buffer: *mut u8, capacity: usize, length: *mut usize)
        -> i32;
    fn nf_usb_control(
        location_id: u32,
        bm_request_type: u8,
        b_request: u8,
        w_value: u16,
        w_index: u16,
        data: *mut u8,
        length: u16,
        actual: *mut u16,
    ) -> i32;
}

/// Default-pipe transport for one device (non-seize open per transfer).
pub(super) struct Live {
    location_id: u32,
    /// Its HID interface, opened at the first report.
    hid: Option<hid::Hid>,
}

impl Transport for Live {
    fn control(&mut self, request: ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError> {
        transfer(self.location_id, request, data)
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn hid_send(&mut self, id: u8, data: &[u8]) -> Result<(), DeviceError> {
        let mut report = vec![id];
        report.extend_from_slice(data);
        self.hid(data.len())?.send(&report)
    }

    fn hid_receive(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        self.hid(0)?.receive(id, data)
    }

    fn hid_feature(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        self.hid(0)?.feature(id, data)
    }
}

impl Live {
    pub(super) fn at(location_id: u32) -> Self {
        Self {
            location_id,
            hid: None,
        }
    }

    /// The open interface; opening takes the one for reports of `output` bytes.
    fn hid(&mut self, output: usize) -> Result<&mut hid::Hid, DeviceError> {
        let open = match self.hid.take() {
            Some(open) => open,
            None => hid::Hid::open(self.location_id, output)?,
        };
        Ok(self.hid.insert(open))
    }
}

static SESSIONS: Sessions = Sessions::new();

/// One operation at a time on a unit, volume or mixer.
static BUS: Mutex<()> = Mutex::new(());

pub(super) fn bus() -> MutexGuard<'static, ()> {
    BUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The transport for the device a UID names, and its identity: the location ID.
fn live(uid: &str) -> (Live, u64) {
    let location_id = location(uid).unwrap_or(0);
    (Live::at(location_id), u64::from(location_id))
}

/// Reads the current USB level for an output device, see [`Sessions::volume`].
pub fn volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    let (mut transport, identity) = live(&device.uid);
    let _bus = bus();
    SESSIONS.volume(&device.uid, identity, &mut transport, |live| {
        resolve(device, live)
    })
}

/// Whether the level that [`volume`] read last is one the device holds. Sends
/// nothing.
pub fn knows_level(uid: &str) -> bool {
    SESSIONS.knows_level(uid)
}

/// Writes a level over USB, see [`Sessions::set_volume`].
pub fn set_volume(device: &AudioDevice, level: f32) -> Result<Option<f32>, DeviceError> {
    let (mut transport, identity) = live(&device.uid);
    let _bus = bus();
    SESSIONS.set_volume(&device.uid, identity, level, &mut transport, |live| {
        resolve(device, live)
    })
}

fn resolve(device: &AudioDevice, live: &mut Live) -> Result<Option<UsbVolumeControl>, DeviceError> {
    let attached = attached()?;
    let Some(usb) = match_device(&device.uid, &attached) else {
        return Ok(None);
    };
    let descriptor = configuration(usb.location_id)?;
    let standard = uv::resolve(
        usb.vendor_id,
        usb.product_id,
        &descriptor,
        &stream_interfaces(&device.uid),
        live,
    );
    let maker = || uv::maker_control(usb.vendor_id, usb.product_id, usb.product(), &descriptor);
    Ok(standard.or_else(maker))
}

/// CoreAudio USB UIDs carry the location ID as bare hex in the field before
/// the last one: `AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2` is
/// location 0x01124000.
pub(super) fn location(uid: &str) -> Option<u32> {
    let fields: Vec<&str> = uid.split(':').collect();
    if fields.len() < 4 {
        return None;
    }
    u32::from_str_radix(fields[fields.len() - 2], 16).ok()
}

/// The last field of a CoreAudio USB UID lists the streaming interfaces of the
/// engine: `...:1124000:1,2` is interfaces 1 and 2.
fn stream_interfaces(uid: &str) -> Vec<u8> {
    let last = uid.rsplit(':').next().unwrap_or_default();
    last.split(',')
        .filter_map(|number| number.parse().ok())
        .collect()
}

/// Matches only an attached device; anything else is no match.
fn match_device(uid: &str, attached: &[FfiUsbDevice]) -> Option<FfiUsbDevice> {
    let location = location(uid)?;
    attached
        .iter()
        .copied()
        .find(|device| device.location_id == location)
}

pub(super) fn attached() -> Result<Vec<FfiUsbDevice>, DeviceError> {
    let mut devices = vec![FfiUsbDevice::default(); DEVICE_CAPACITY];
    let mut count = 0_usize;
    // SAFETY: `devices` holds `DEVICE_CAPACITY` records and the shim writes at most that many.
    // `count` is always set; the truncate below clamps it to the capacity.
    let status = unsafe { nf_usb_list(devices.as_mut_ptr(), devices.len(), &mut count) };
    check(status, "list USB devices")?;
    devices.truncate(count.min(DEVICE_CAPACITY));
    Ok(devices)
}

pub(super) fn configuration(location_id: u32) -> Result<Vec<u8>, DeviceError> {
    let mut buffer = vec![0_u8; DESCRIPTOR_START];
    for _ in 0..2 {
        let mut length = 0_usize;
        // SAFETY: the shim writes `wTotalLength` bytes only when `capacity` covers them. Otherwise
        // it returns NF_USB_BUFFER_TOO_SMALL with the needed length, so `buffer` is never written
        // past its length. `length` is a local.
        let status =
            unsafe { nf_usb_config(location_id, buffer.as_mut_ptr(), buffer.len(), &mut length) };
        if status == 5 && length > buffer.len() {
            buffer = vec![0_u8; length];
            continue;
        }
        check(status, "read the USB descriptor")?;
        buffer.truncate(length);
        return Ok(buffer);
    }
    Err(DeviceError::Io(
        "USB descriptor changed size while it was read".to_string(),
    ))
}

fn transfer(
    location_id: u32,
    request: ControlRequest,
    data: &mut [u8],
) -> Result<usize, DeviceError> {
    let mut actual = 0_u16;
    // SAFETY: `data` is valid for `length` bytes. `length` is `data.len()`, or u16::MAX when that
    // is larger, so it never exceeds the buffer. The shim moves at most `length` bytes and sets
    // `actual` to the count it reports.
    let status = unsafe {
        nf_usb_control(
            location_id,
            request.bm_request_type,
            request.b_request,
            request.w_value,
            request.w_index,
            data.as_mut_ptr(),
            u16::try_from(data.len()).unwrap_or(u16::MAX),
            &mut actual,
        )
    };
    check(status, "send a volume request")?;
    Ok(usize::from(actual))
}

fn check(status: i32, action: &str) -> Result<(), DeviceError> {
    let reason = match status {
        0 => return Ok(()),
        1 => "the device is no longer attached",
        2 => "macOS would not open the device, so another app may hold it",
        4 => "the device stalled the request",
        _ => "the transfer failed",
    };
    Err(DeviceError::Io(format!(
        "cannot {action} over USB: {reason}"
    )))
}

/// Diagnostic: matches each USB output, parses its descriptor and reads the
/// selected control. Never writes a level. (A Scarlett2 read runs the
/// protocol init, which sends INIT packets but changes no setting.)
pub fn probe_report() -> Result<String, DeviceError> {
    let mut out = String::new();
    let attached = attached()?;
    for usb in &attached {
        let _ = writeln!(
            out,
            "usb location=0x{:08x} vid=0x{:04x} pid=0x{:04x}",
            usb.location_id, usb.vendor_id, usb.product_id
        );
    }
    let devices = super::MacOsBackend::new().list_devices_inner()?;
    for device in devices
        .iter()
        .filter(|device| device.is_output() && device.transport == AudioTransport::Usb)
    {
        let _ = writeln!(out, "output uid={} name={}", device.uid, device.name);
        let matched = match_device(&device.uid, &attached);
        let _ = writeln!(
            out,
            "  matched location={:?}",
            matched.map(|d| format!("0x{:08x}", d.location_id))
        );
        let Some(usb) = matched else { continue };
        let topology = uv::parse_topology(&configuration(usb.location_id)?);
        let _ = writeln!(
            out,
            "  uac2={} audio_control_interface={} vendor_interface={:?} units={}",
            topology.is_uac2,
            topology.audio_control_interface,
            topology.vendor_interface,
            topology.units.len()
        );
        let (mut transport, identity) = live(&device.uid);
        let report = SESSIONS.with(
            &device.uid,
            identity,
            &mut transport,
            |live| resolve(device, live),
            |session, live| {
                let readback = session.control.readback();
                let level = session.level(live)?;
                Ok(format!(
                    "  control {:?}\n  readable={} writable={} level={:.4}%",
                    session.control,
                    readback,
                    session.writable(),
                    level * 100.0
                ))
            },
        );
        let _ = writeln!(
            out,
            "{}",
            match report {
                Ok(Some(text)) => text,
                Ok(None) => "  control: none".to_string(),
                Err(error) => format!("  control error: {error}"),
            }
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(location_id: u32) -> FfiUsbDevice {
        FfiUsbDevice {
            location_id,
            vendor_id: 0x2708,
            product_id: 0x0008,
            ..FfiUsbDevice::default()
        }
    }

    #[test]
    fn uid_ends_in_the_stream_interfaces() {
        let uid = "AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2";
        assert_eq!(stream_interfaces(uid), [1, 2]);
        assert!(stream_interfaces("built-in:output").is_empty());
    }

    #[test]
    fn uid_location_field_is_bare_hex_and_matches_only_attached_devices() {
        let attached = [device(0x0112_4000), device(0x0112_0000)];
        let uid = "AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2";
        assert_eq!(
            match_device(uid, &attached).map(|d| d.location_id),
            Some(0x0112_4000)
        );
        // Decimal reading of the same digits must not match anything.
        assert!(
            match_device("AppleUSBAudioEngine:X:Y:1124000:1,2", &[device(1_124_000)]).is_none()
        );
        assert!(match_device("AppleUSBAudioEngine:Audient:iD14:0112ffff:1,2", &attached).is_none());
        assert!(match_device("built-in:output", &attached).is_none());
        assert!(match_device("AppleUSBAudioEngine:x:y:zz:1", &attached).is_none());
    }
}
