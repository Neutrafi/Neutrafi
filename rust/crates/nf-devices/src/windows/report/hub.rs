//! The configuration descriptor, asked from the hub with its documented
//! `IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION`, the way Microsoft's
//! USBView does. It is the standard GET_DESCRIPTOR Windows itself makes.

use super::{instance_id, number_of, parent, Node};
use crate::report::Facts;
use crate::windows::names::utf16z;
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::DEVPKEY_Device_Address;
use windows::Win32::Devices::Usb::{
    GUID_DEVINTERFACE_USB_HUB, IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
    IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, USB_NODE_CONNECTION_INFORMATION_EX,
    USB_PIPE_INFO,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

/// `USB_DESCRIPTOR_REQUEST` before its data: the port and the setup packet.
const REQUEST_HEADER: usize = 12;
const CONFIGURATION: u8 = 0x02;

struct Hub(HANDLE);

impl Drop for Hub {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful CreateFileW and is closed only here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Hub {
    /// Sends `buffer` and reads the answer into it. Returns the bytes answered.
    fn ask(&self, code: u32, buffer: &mut [u8]) -> windows::core::Result<usize> {
        let mut returned = 0_u32;
        let size = buffer.len() as u32;
        let data = buffer.as_mut_ptr().cast::<c_void>();
        // SAFETY: the one buffer is input and output, and both sizes are its length. The call is
        // synchronous.
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                Some(data),
                size,
                Some(data),
                size,
                Some(&mut returned),
                None,
            )
        }?;
        Ok((returned as usize).min(buffer.len()))
    }

    /// Configuration descriptor `index` of the device on `port`, `length` bytes of it.
    fn configuration(&self, port: u32, index: u8, length: u16) -> windows::core::Result<Vec<u8>> {
        let mut buffer = vec![0_u8; REQUEST_HEADER + usize::from(length)];
        buffer[0..4].copy_from_slice(&port.to_le_bytes());
        buffer[4] = 0x80; // device to host, standard, device
        buffer[5] = 0x06; // GET_DESCRIPTOR
        buffer[6] = index;
        buffer[7] = CONFIGURATION;
        buffer[10..12].copy_from_slice(&length.to_le_bytes());
        let answered = self.ask(IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION, &mut buffer)?;
        Ok(buffer[REQUEST_HEADER..answered.max(REQUEST_HEADER)].to_vec())
    }
}

/// Fills in bcdDevice and the configuration descriptor, or says why not.
pub(super) fn descriptors(facts: &mut Facts, usb: Node) {
    if let Err(reason) = read(facts, usb) {
        facts
            .missing
            .push(format!("The configuration descriptor: {reason}."));
    }
}

fn read(facts: &mut Facts, usb: Node) -> Result<(), String> {
    // For a USB device the address is the port of its hub.
    let port = number_of(usb, &DEVPKEY_Device_Address).ok_or("Windows names no hub port")?;
    let hub = open(parent(usb).ok_or("the device has no hub above it")?)?;

    let mut information = vec![
        0_u8;
        size_of::<USB_NODE_CONNECTION_INFORMATION_EX>()
            + 30 * size_of::<USB_PIPE_INFO>()
    ];
    information[0..4].copy_from_slice(&port.to_le_bytes());
    hub.ask(
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
        &mut information,
    )
    .map_err(|error| format!("the hub did not describe the port: {}", error.message()))?;
    // SAFETY: the buffer is longer than the structure, which is packed and plain data.
    let information = unsafe {
        information
            .as_ptr()
            .cast::<USB_NODE_CONNECTION_INFORMATION_EX>()
            .read_unaligned()
    };
    let device = information.DeviceDescriptor;
    let (vendor, product) = (device.idVendor, device.idProduct);
    if Some(vendor) != facts.vendor_id || Some(product) != facts.product_id {
        return Err("the hub port holds another device".to_string());
    }
    facts.bcd_device = Some(device.bcdDevice);

    let active = information.CurrentConfigurationValue;
    let mut first = None;
    for index in 0..device.bNumConfigurations {
        let start = hub
            .configuration(port, index, 9)
            .map_err(|error| format!("the hub refused the request: {}", error.message()))?;
        if start.len() < 9 {
            return Err("the answer is too short".to_string());
        }
        let total = u16::from_le_bytes([start[2], start[3]]);
        let whole = hub
            .configuration(port, index, total)
            .map_err(|error| format!("the hub refused the request: {}", error.message()))?;
        let in_use = whole.get(5) == Some(&active);
        if in_use || first.is_none() {
            first = Some(whole);
        }
        if in_use {
            break;
        }
    }
    if device.bNumConfigurations > 1 {
        facts.missing.push(format!(
            "The device has {} configurations; only the one in use is here.",
            device.bNumConfigurations
        ));
    }
    facts.configuration = Some(first.ok_or("the device declares no configuration")?);
    Ok(())
}

/// Opens the hub. USBView asks for write access, and an ordinary user gets it.
fn open(hub: Node) -> Result<Hub, String> {
    let instance = utf16z(&instance_id(hub).ok_or("the hub has no instance id")?);
    let mut length = 0_u32;
    // SAFETY: `instance` is NUL-terminated and `length` is a local.
    let result = unsafe {
        CM_Get_Device_Interface_List_SizeW(
            &mut length,
            &GUID_DEVINTERFACE_USB_HUB,
            PCWSTR(instance.as_ptr()),
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if result != CR_SUCCESS || length < 2 {
        return Err("Windows names no path to the hub".to_string());
    }
    let mut paths = vec![0_u16; length as usize];
    // SAFETY: the buffer and its length are passed together.
    let result = unsafe {
        CM_Get_Device_Interface_ListW(
            &GUID_DEVINTERFACE_USB_HUB,
            PCWSTR(instance.as_ptr()),
            &mut paths,
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if result != CR_SUCCESS {
        return Err("Windows names no path to the hub".to_string());
    }
    // The first of the list, which ends at its first NUL.
    // SAFETY: `paths` is NUL-terminated and lives for the call; no other pointer is passed.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(paths.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .map_err(|error| format!("the hub would not open for this user: {}", error.message()))?;
    Ok(Hub(handle))
}
