//! DACs with their maker's own volume, on Windows. HID reports reach them.
//! Control transfers do not: only the audio driver may send those. An output
//! is matched to its device by container id, which Windows gives every part of
//! one physical device. See `crate::usb_volume` for what is sent.

use super::midi::{container_of, endpoint_container, usb_devices};
use crate::types::{DeviceError, DeviceVolume};
use crate::usb_volume::{self as uv, ControlRequest, Sessions, Transport, UsbVolumeControl};
use crate::windows_volume::external;
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, SetupDiGetDevicePropertyW, DIGCF_DEVICEINTERFACE,
    DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    SP_DEVINFO_DATA,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetPreparsedData,
    HidD_GetProductString, HidP_GetCaps, GUID_DEVINTERFACE_HID, HIDD_ATTRIBUTES, HIDP_CAPS,
    HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPROPTYPE, DEVPROP_TYPE_GUID,
};
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE};
use windows::Win32::Media::Audio::IMMDevice;
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_OVERLAPPED};
use windows::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};

/// Why a DAC that is set by control transfers keeps the system volume.
const NO_CONTROL_TRANSFERS: &str = "This DAC's own volume needs a USB command that Windows does not let apps send, so the system volume works in its place.";
const TIMEOUT_MS: u32 = 250;
/// Reports of other things read past in one wait.
const OTHER_REPORTS: usize = 16;

static SESSIONS: Sessions = Sessions::new();

/// The HID interface of a DAC.
struct Interface {
    path: String,
    /// The report lengths, with the report id.
    output: usize,
    input: usize,
    feature: usize,
}

enum Found {
    Hid(Interface, UsbVolumeControl),
    NeedsControlTransfers,
}

/// The DAC's own level, or `None` when this output is not such a DAC. Asked only
/// for an output that Windows itself gives no hardware volume.
pub(super) fn volume(device: &IMMDevice, uid: &str) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some((mut hid, identity, control)) = open(device)? else {
        return Ok(None);
    };
    SESSIONS.volume(uid, identity, &mut hid, |_| Ok(Some(control)))
}

/// Whether the level that [`volume`] read is one the device holds: one that
/// cannot be read holds it only once it was set. Sends nothing.
pub(super) fn knows_level(uid: &str) -> bool {
    SESSIONS.knows_level(uid)
}

/// Writes the DAC's own level and returns it, or `None` when this output is not
/// such a DAC.
pub(super) fn set_volume(
    device: &IMMDevice,
    uid: &str,
    level: f32,
) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some((mut hid, identity, control)) = open(device)? else {
        return Ok(None);
    };
    let held = SESSIONS.set_volume(uid, identity, level, &mut hid, |_| Ok(Some(control)))?;
    Ok(held.map(|level| DeviceVolume {
        level,
        writable: true,
        path: "usb".to_string(),
    }))
}

fn open(device: &IMMDevice) -> Result<Option<(Hid, u64, UsbVolumeControl)>, DeviceError> {
    match endpoint_container(device)
        .filter(|id| external(*id))
        .and_then(find)
    {
        None => Ok(None),
        Some(Found::NeedsControlTransfers) => {
            Err(DeviceError::Unsupported(NO_CONTROL_TRANSFERS.to_string()))
        }
        Some(Found::Hid(interface, control)) => {
            let mut hasher = DefaultHasher::new();
            interface.path.hash(&mut hasher);
            let hid = Hid {
                interface,
                file: None,
            };
            Ok(Some((hid, hasher.finish(), control)))
        }
    }
}

/// The listed DAC in `container`. Only its own parts are opened.
fn find(container: u128) -> Option<Found> {
    let hid = present(&GUID_DEVINTERFACE_HID)
        .into_iter()
        .filter(|(id, _)| *id == container)
        .filter_map(|(_, path)| describe(path))
        // Of several interfaces, the one with the largest output report.
        .max_by_key(|(interface, _)| interface.output);
    if let Some((interface, control)) = hid {
        return Some(Found::Hid(interface, control));
    }
    usb_devices()
        .filter(|(vendor, product, _)| {
            uv::listed_control(*vendor, *product, "").is_some_and(|(_, over_hid)| !over_hid)
        })
        .any(|(_, _, id)| container_of(&id) == Some(container))
        .then_some(Found::NeedsControlTransfers)
}

/// An open device information set.
struct Set(HDEVINFO);

impl Drop for Set {
    fn drop(&mut self) {
        // SAFETY: the set came from SetupDiGetClassDevsW and is freed only here.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

/// Every present interface of `class`, with the container of its device.
/// Asks Windows only; nothing is sent to a device.
fn present(class: &GUID) -> Vec<(u128, String)> {
    let flags = DIGCF_PRESENT | DIGCF_DEVICEINTERFACE;
    // SAFETY: `class` is a live GUID and no other pointer is passed.
    let set = unsafe { SetupDiGetClassDevsW(Some(class), PCWSTR::null(), None, flags) };
    let Ok(set) = set.map(Set) else {
        return Vec::new();
    };
    (0..)
        .map_while(|index| {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            // SAFETY: `set` is open and `interface` names its own size.
            unsafe { SetupDiEnumDeviceInterfaces(set.0, None, class, index, &mut interface) }
                .ok()
                .map(|()| interface)
        })
        .filter_map(|interface| described(&set, &interface))
        .collect()
}

fn described(set: &Set, interface: &SP_DEVICE_INTERFACE_DATA) -> Option<(u128, String)> {
    // The record ends in a path of any length; `u32`s keep it aligned.
    let mut buffer = [0_u32; 512];
    let detail = buffer
        .as_mut_ptr()
        .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    let mut info = SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    // SAFETY: `detail` points at `buffer`, which is large enough for the fixed
    // part, and the call is told its size in bytes.
    unsafe {
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        SetupDiGetDeviceInterfaceDetailW(
            set.0,
            interface,
            Some(detail),
            size_of_val(&buffer) as u32,
            None,
            Some(&mut info),
        )
    }
    .ok()?;
    let mut kind = DEVPROPTYPE::default();
    let mut id = [0_u8; 16];
    // SAFETY: `info` belongs to `set`, and the call writes at most `id.len()`.
    unsafe {
        SetupDiGetDevicePropertyW(
            set.0,
            &info,
            &DEVPKEY_Device_ContainerId,
            &mut kind,
            Some(&mut id),
            None,
            0,
        )
    }
    .ok()?;
    if kind != DEVPROP_TYPE_GUID {
        return None;
    }
    let units: Vec<u16> = buffer
        .iter()
        .flat_map(|word| [*word as u16, (*word >> 16) as u16])
        // The path follows the 4 bytes of the size.
        .skip(2)
        .take_while(|unit| *unit != 0)
        .collect();
    Some((guid(id).to_u128(), String::from_utf16(&units).ok()?))
}

/// A GUID from the bytes Windows keeps it in.
fn guid(bytes: [u8; 16]) -> GUID {
    let [a, b, c, d, e, f, g, h, rest @ ..] = bytes;
    GUID::from_values(
        u32::from_le_bytes([a, b, c, d]),
        u16::from_le_bytes([e, f]),
        u16::from_le_bytes([g, h]),
        rest,
    )
}

/// The interface at `path` and its control, when it is a listed model's that
/// takes output reports.
fn describe(path: String) -> Option<(Interface, UsbVolumeControl)> {
    // No access rights: the ids and the name need none.
    let file = OpenOptions::new().access_mode(0).open(&path).ok()?;
    let handle = HANDLE(file.as_raw_handle());
    let mut attributes = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: `handle` is open, and `attributes` names its own size.
    if !unsafe { HidD_GetAttributes(handle, &mut attributes) } {
        return None;
    }
    let mut name = [0_u16; 127];
    // SAFETY: the call writes at most `size_of_val(&name)` bytes into `name`.
    let named = unsafe {
        HidD_GetProductString(handle, name.as_mut_ptr().cast(), size_of_val(&name) as u32)
    };
    let length = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    let product = if named {
        String::from_utf16_lossy(&name[..length])
    } else {
        String::new()
    };
    let (control, over_hid) =
        uv::listed_control(attributes.VendorID, attributes.ProductID, &product)?;
    if !over_hid {
        return None;
    }
    let mut data = PHIDP_PREPARSED_DATA::default();
    // SAFETY: `handle` is open and `data` receives the pointer.
    if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
        return None;
    }
    let mut caps = HIDP_CAPS::default();
    // SAFETY: `data` came from the call above and is freed once, after its use.
    let status = unsafe {
        let status = HidP_GetCaps(data, &mut caps);
        let _ = HidD_FreePreparsedData(data);
        status
    };
    if status != HIDP_STATUS_SUCCESS || caps.OutputReportByteLength == 0 {
        return None;
    }
    let interface = Interface {
        path,
        output: usize::from(caps.OutputReportByteLength),
        input: usize::from(caps.InputReportByteLength),
        feature: usize::from(caps.FeatureReportByteLength),
    };
    Some((interface, control))
}

/// The reports of one operation. The interface is opened at the first.
struct Hid {
    interface: Interface,
    file: Option<File>,
}

impl Hid {
    fn file(&mut self) -> Result<&File, DeviceError> {
        let file = match self.file.take() {
            Some(file) => file,
            None => OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(FILE_FLAG_OVERLAPPED.0)
                .open(&self.interface.path)
                .map_err(failed)?,
        };
        Ok(self.file.insert(file))
    }
}

fn failed(error: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("cannot set the volume over HID: {error}"))
}

/// One overlapped transfer that ends after [`TIMEOUT_MS`]. `start` begins it.
/// Returns the bytes moved, or `None` when it did not end in time.
fn transfer(
    file: &File,
    start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<()>,
) -> windows::core::Result<Option<usize>> {
    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    match start(handle, &mut overlapped) {
        Ok(()) => {}
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
        Err(error) => return Err(error),
    }
    let mut moved = 0;
    // SAFETY: `overlapped` is the one the transfer was started with, and it and
    // the buffer live until this function and its caller return.
    let waited =
        unsafe { GetOverlappedResultEx(handle, &overlapped, &mut moved, TIMEOUT_MS, false) };
    if waited.is_ok() {
        return Ok(Some(moved as usize));
    }
    // SAFETY: as above. The second call returns only when the transfer has
    // ended, so nothing writes into the buffer after this function.
    unsafe {
        let _ = CancelIoEx(handle, Some(&overlapped));
        let _ = GetOverlappedResult(handle, &overlapped, &mut moved, true);
    }
    Ok(None)
}

impl Transport for Hid {
    fn control(&mut self, _: ControlRequest, _: &mut [u8]) -> Result<usize, DeviceError> {
        Err(DeviceError::Unsupported(NO_CONTROL_TRANSFERS.to_string()))
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn hid_send(&mut self, id: u8, data: &[u8]) -> Result<(), DeviceError> {
        // Windows takes a report of exactly the interface's length.
        let mut report = vec![id];
        report.extend_from_slice(data);
        report.resize(report.len().max(self.interface.output), 0);
        let file = self.file()?;
        // SAFETY: `report` outlives the transfer, see `transfer`.
        let sent = transfer(file, |handle, overlapped| unsafe {
            WriteFile(handle, Some(&report), None, Some(overlapped))
        })
        .map_err(failed)?;
        sent.map(|_| ())
            .ok_or_else(|| failed("the device did not take the report"))
    }

    fn hid_receive(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        let length = self.interface.input;
        let file = self.file()?;
        for _ in 0..OTHER_REPORTS {
            let mut report = vec![0_u8; length];
            // SAFETY: `report` outlives the transfer, see `transfer`.
            let read = transfer(file, |handle, overlapped| unsafe {
                ReadFile(handle, Some(&mut report), None, Some(overlapped))
            })
            .map_err(failed)?;
            let Some(read) = read.filter(|read| *read > 0) else {
                break;
            };
            // Windows always puts the id first, 0 when there is none.
            if report[0] == id {
                let payload = &report[1..read.min(report.len())];
                let size = payload.len().min(data.len());
                data[..size].copy_from_slice(&payload[..size]);
                return Ok(size);
            }
        }
        Ok(0)
    }

    fn hid_feature(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        let mut report = vec![0_u8; self.interface.feature.max(1)];
        report[0] = id;
        let file = self.file()?;
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: `handle` is open and the call writes at most `report.len()`.
        let got =
            unsafe { HidD_GetFeature(handle, report.as_mut_ptr().cast(), report.len() as u32) };
        if !got {
            return Err(failed(windows::core::Error::from_thread()));
        }
        let size = (report.len() - 1).min(data.len());
        data[..size].copy_from_slice(&report[1..=size]);
        Ok(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Devices::Usb::GUID_DEVINTERFACE_USB_DEVICE;

    #[test]
    fn the_bytes_of_a_guid_are_read_in_windows_order() {
        let bytes = [
            0x10, 0xbf, 0xdc, 0xa5, 0x30, 0x65, 0xd2, 0x11, 0x90, 0x1f, 0x00, 0xc0, 0x4f, 0xb9,
            0x51, 0xed,
        ];
        assert_eq!(guid(bytes), GUID_DEVINTERFACE_USB_DEVICE);
    }
}
