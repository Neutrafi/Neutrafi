// HID reports on macOS for the DACs whose volume goes over them. hid.c moves
// the bytes; what is sent is decided in crate::usb_volume.

use crate::types::DeviceError;
use std::ffi::c_void;
use std::time::Duration;

/// How long one wait for an input report may take.
const WAIT: Duration = Duration::from_millis(250);
/// Reports with another id that are read past in one wait.
const OTHER_REPORTS: usize = 16;

unsafe extern "C" {
    fn nf_hid_open(location_id: u32, output: usize, handle: *mut *mut c_void) -> i32;
    fn nf_hid_close(handle: *mut c_void);
    fn nf_hid_send(handle: *mut c_void, report: *const u8, length: usize) -> i32;
    fn nf_hid_receive(
        handle: *mut c_void,
        data: *mut u8,
        capacity: usize,
        milliseconds: u32,
        actual: *mut usize,
    ) -> i32;
    fn nf_hid_feature(
        handle: *mut c_void,
        data: *mut u8,
        capacity: usize,
        actual: *mut usize,
    ) -> i32;
}

/// An open HID interface. Not `Send`: it stays on the thread that opened it.
pub(super) struct Hid(*mut c_void);

impl Hid {
    /// The interface of the device at `location_id` that takes output reports
    /// of `output` bytes.
    pub(super) fn open(location_id: u32, output: usize) -> Result<Self, DeviceError> {
        let mut handle = std::ptr::null_mut();
        // SAFETY: `handle` is a local that the shim sets.
        let status = unsafe { nf_hid_open(location_id, output, &mut handle) };
        check(status)?;
        Ok(Self(handle))
    }

    /// `report` starts with its id.
    pub(super) fn send(&mut self, report: &[u8]) -> Result<(), DeviceError> {
        // SAFETY: the handle is open and `report` is valid for its length.
        check(unsafe { nf_hid_send(self.0, report.as_ptr(), report.len()) })
    }

    /// The payload of the next input report `id` (0: the device numbers none),
    /// or 0 bytes when none came.
    pub(super) fn receive(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        for _ in 0..OTHER_REPORTS {
            let mut report = [0_u8; 256];
            let mut length = 0;
            // SAFETY: the handle is open, `report` holds `report.len()` bytes
            // and the shim writes no more. `length` is a local.
            let status = unsafe {
                nf_hid_receive(
                    self.0,
                    report.as_mut_ptr(),
                    report.len(),
                    WAIT.as_millis() as u32,
                    &mut length,
                )
            };
            check(status)?;
            if length == 0 {
                break;
            }
            let skip = usize::from(id != 0);
            if id == 0 || report[0] == id {
                let payload = &report[skip..length.max(skip)];
                let size = payload.len().min(data.len());
                data[..size].copy_from_slice(&payload[..size]);
                return Ok(size);
            }
        }
        Ok(0)
    }

    /// The payload of feature report `id`.
    pub(super) fn feature(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        let mut report = vec![0_u8; data.len() + 1];
        report[0] = id;
        let mut length = 0;
        // SAFETY: the handle is open, `report` holds `report.len()` bytes and
        // the shim writes no more. `length` is a local.
        let status =
            unsafe { nf_hid_feature(self.0, report.as_mut_ptr(), report.len(), &mut length) };
        check(status)?;
        let size = length.min(report.len()).saturating_sub(1);
        data[..size].copy_from_slice(&report[1..=size]);
        Ok(size)
    }
}

impl Drop for Hid {
    fn drop(&mut self) {
        // SAFETY: the handle came from `nf_hid_open` and is closed only here.
        unsafe { nf_hid_close(self.0) };
    }
}

fn check(status: i32) -> Result<(), DeviceError> {
    let reason = match status {
        0 => return Ok(()),
        1 => "the device shows no such interface",
        2 => "macOS would not open the device",
        _ => "the transfer failed",
    };
    Err(DeviceError::Io(format!(
        "cannot set the volume over HID: {reason}"
    )))
}
