//! The two usbfs calls Neutrafi needs, from the kernel header
//! `linux/usbdevice_fs.h`. No other call: nothing here can detach a driver or
//! reset a device.

use super::device::{HidHandle, Usb, UsbHandle};
use std::io;
use std::path::Path;

/// `struct usbdevfs_ctrltransfer`.
#[repr(C)]
struct CtrlTransfer {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    /// Milliseconds.
    timeout: u32,
    data: *mut u8,
}

/// The kernel's `_IOC` for type `'U'`.
const fn ioc(direction: u32, number: u32, size: usize) -> u32 {
    (direction << 30) | ((size as u32) << 16) | ((b'U' as u32) << 8) | number
}

/// `_IOWR('U', 0, struct usbdevfs_ctrltransfer)`.
const USBDEVFS_CONTROL: u32 = ioc(3, 0, std::mem::size_of::<CtrlTransfer>());
/// `_IOR('U', 15, unsigned int)`.
const USBDEVFS_CLAIMINTERFACE: u32 = ioc(2, 15, std::mem::size_of::<u32>());

/// The real usbfs.
#[derive(Debug)]
pub(crate) struct SystemUsb;

#[cfg(not(target_os = "linux"))]
impl Usb for SystemUsb {
    fn open(&self, _node: &Path) -> io::Result<Box<dyn UsbHandle>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    fn open_hid(&self, _name: &str) -> io::Result<Box<dyn HidHandle>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[cfg(target_os = "linux")]
impl Usb for SystemUsb {
    fn open(&self, node: &Path) -> io::Result<Box<dyn UsbHandle>> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(node)?;
        Ok(Box::new(Node(file)))
    }

    fn open_hid(&self, name: &str) -> io::Result<Box<dyn HidHandle>> {
        Ok(Box::new(super::hidraw::Hidraw::open(name)?))
    }
}

/// An open device node. Closing it releases the claimed interface.
#[cfg(target_os = "linux")]
struct Node(std::fs::File);

#[cfg(target_os = "linux")]
impl UsbHandle for Node {
    fn claim(&mut self, interface: u8) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        let number = u32::from(interface);
        // SAFETY: the descriptor is open, and the call reads one `unsigned int`
        // from `number`, which outlives it.
        let code = unsafe {
            libc::ioctl(
                self.0.as_raw_fd(),
                USBDEVFS_CLAIMINTERFACE as libc::Ioctl,
                &number,
            )
        };
        if code < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn control(
        &mut self,
        request: crate::usb_volume::ControlRequest,
        data: &mut [u8],
        timeout: std::time::Duration,
    ) -> io::Result<usize> {
        use std::os::fd::AsRawFd;
        let mut transfer = CtrlTransfer {
            request_type: request.bm_request_type,
            request: request.b_request,
            value: request.w_value,
            index: request.w_index,
            length: u16::try_from(data.len()).unwrap_or(u16::MAX),
            timeout: u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
            data: data.as_mut_ptr(),
        };
        // SAFETY: `transfer` has the kernel's layout, and `data` is valid for
        // `length` bytes, which never exceeds its size. Both outlive the call.
        let code = unsafe {
            libc::ioctl(
                self.0.as_raw_fd(),
                USBDEVFS_CONTROL as libc::Ioctl,
                &mut transfer,
            )
        };
        usize::try_from(code).map_err(|_| io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn the_transfer_struct_and_ioctl_numbers_match_the_kernel_header() {
        let pointer = size_of::<*mut u8>();
        assert_eq!(offset_of!(CtrlTransfer, request_type), 0);
        assert_eq!(offset_of!(CtrlTransfer, request), 1);
        assert_eq!(offset_of!(CtrlTransfer, value), 2);
        assert_eq!(offset_of!(CtrlTransfer, index), 4);
        assert_eq!(offset_of!(CtrlTransfer, length), 6);
        assert_eq!(offset_of!(CtrlTransfer, timeout), 8);
        // The pointer is aligned: four bytes of padding on 64-bit.
        let data = if pointer == 8 { 16 } else { 12 };
        assert_eq!(offset_of!(CtrlTransfer, data), data);
        assert_eq!(size_of::<CtrlTransfer>(), data + pointer);
        if pointer == 8 {
            assert_eq!(USBDEVFS_CONTROL, 0xC018_5500);
        }
        assert_eq!(USBDEVFS_CLAIMINTERFACE, 0x8004_550F);
    }
}
