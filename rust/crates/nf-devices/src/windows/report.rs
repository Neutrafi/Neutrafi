//! What the device report reads on Windows: the configuration descriptor
//! through the hub the device hangs on, the service bound to each interface,
//! and the parts of its endpoints. Reads only.

mod hub;
mod parts;

use super::names::{take_wide, utf16z};
use super::{wide, with_enumerator};
use crate::report::Facts;
use crate::types::AudioDevice;
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Child, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Device_Interface_PropertyW,
    CM_Get_Parent, CM_Get_Sibling, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_InstanceId, DEVPKEY_Device_Service,
    DEVPROPTYPE,
};
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::Media::Audio::{IDeviceTopology, IMMDevice, IMMDeviceEnumerator};
use windows::Win32::System::Com::CLSCTX_ALL;

/// A devnode handle of the configuration manager.
type Node = u32;

/// How far above an audio function the USB device can be.
const PARENTS: usize = 6;

pub(crate) fn report_facts(device: &AudioDevice) -> Facts {
    let mut facts = Facts::default();
    let read = with_enumerator(|enumerator| {
        gather(&mut facts, enumerator, &device.uid);
        Ok(())
    });
    if let Err(error) = read {
        facts.missing.push(format!("The audio system: {error}."));
    }
    facts
}

fn gather(facts: &mut Facts, enumerator: &IMMDeviceEnumerator, uid: &str) {
    let usb = endpoint(enumerator, uid).and_then(|endpoint| usb_device_of(&endpoint));
    let usb = match usb {
        Ok(usb) => usb,
        Err(reason) => {
            facts.missing.push(format!("The USB device: {reason}."));
            return;
        }
    };
    let id = instance_id(usb).unwrap_or_default();
    let (vendor, product, serial) = ids(&id);
    facts.vendor_id = vendor;
    facts.product_id = product;
    facts.serials.extend(serial);
    facts.product = text_of(usb, &DEVPKEY_Device_BusReportedDeviceDesc);
    hub::descriptors(facts, usb);
    services(facts, usb);
    parts::endpoints(facts, enumerator, &id);
}

/// `USB\VID_2708&PID_0008\serial`. An id Windows made up for a device without
/// a serial number has `&` in its last part.
fn ids(instance: &str) -> (Option<u16>, Option<u16>, Option<String>) {
    let upper = instance.to_ascii_uppercase();
    let hex = |key: &str| {
        let at = upper.find(key)? + key.len();
        u16::from_str_radix(upper.get(at..at + 4)?, 16).ok()
    };
    let serial = instance
        .split('\\')
        .nth(2)
        .filter(|last| !last.contains('&'))
        .map(str::to_string);
    (hex("VID_"), hex("PID_"), serial)
}

/// The device itself and not one of its interfaces or its audio endpoints.
fn is_usb_device(instance: &str) -> bool {
    let upper = instance.to_ascii_uppercase();
    upper.starts_with("USB\\VID_") && !upper.contains("&MI_")
}

/// The number in `...&MI_03\...`.
fn interface_number(instance: &str) -> Option<String> {
    let upper = instance.to_ascii_uppercase();
    let at = upper.find("&MI_")? + 4;
    Some(upper.get(at..at + 2)?.to_string())
}

/// The path in `{2}.\\?\usb#vid_...`, which is what DeviceTopology names a
/// filter by.
fn interface_path(connected: &str) -> Option<&str> {
    connected.get(connected.find(r"\\?\")?..)
}

fn endpoint(enumerator: &IMMDeviceEnumerator, uid: &str) -> Result<IMMDevice, String> {
    let id = wide(uid).map_err(|error| error.to_string())?;
    // SAFETY: `id` is NUL-terminated UTF-16 that lives for the call; the device returned is owned.
    unsafe { enumerator.GetDevice(PCWSTR(id.as_ptr())) }
        .map_err(|error| format!("Windows no longer has the output: {}", error.message()))
}

/// The devnode of the USB device behind an endpoint.
fn usb_device_of(endpoint: &IMMDevice) -> Result<Node, String> {
    // SAFETY: each call takes a live interface and returns an owned one, or a string that
    // `take_wide` frees once.
    let connected = unsafe {
        endpoint
            .Activate::<IDeviceTopology>(CLSCTX_ALL, None)
            .and_then(|topology| topology.GetConnector(0))
            .and_then(|connector| connector.GetDeviceIdConnectedTo())
    }
    .map(take_wide)
    .map_err(|error| format!("its audio driver is not named: {}", error.message()))?;
    let path = interface_path(&connected).ok_or("its audio driver has no device path")?;
    let instance = interface_instance(path).ok_or("its audio device has no instance id")?;
    let mut node = locate(&instance).ok_or("its audio device is not in the device tree")?;
    for _ in 0..PARENTS {
        if instance_id(node).is_some_and(|id| is_usb_device(&id)) {
            return Ok(node);
        }
        node = parent(node).ok_or("no USB device is above its audio device")?;
    }
    Err("no USB device is above its audio device".to_string())
}

fn interface_instance(path: &str) -> Option<String> {
    let path = utf16z(path);
    let mut buffer = [0_u8; 1024];
    let mut size = buffer.len() as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: `path` is NUL-terminated, `buffer` holds `size` bytes and both out-pointers are
    // locals.
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(buffer.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    (result == CR_SUCCESS).then(|| utf16_bytes(&buffer))
}

/// A NUL-terminated UTF-16 string held in bytes.
fn utf16_bytes(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn locate(instance: &str) -> Option<Node> {
    let instance = utf16z(instance);
    let mut node = 0;
    // SAFETY: `instance` is NUL-terminated and `node` is a local.
    let result = unsafe {
        CM_Locate_DevNodeW(
            &mut node,
            PCWSTR(instance.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    (result == CR_SUCCESS).then_some(node)
}

fn instance_id(node: Node) -> Option<String> {
    let mut buffer = [0_u16; 512];
    // SAFETY: the buffer and its length are passed together.
    let result = unsafe { CM_Get_Device_IDW(node, &mut buffer, 0) };
    let length = buffer.iter().position(|unit| *unit == 0)?;
    (result == CR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..length]))
}

/// The raw bytes of one device property.
fn value_of(node: Node, key: &DEVPROPKEY) -> Option<[u8; 1024]> {
    let mut buffer = [0_u8; 1024];
    let mut size = buffer.len() as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: `buffer` holds `size` bytes and every pointer is to a live local or constant.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            key,
            &mut kind,
            Some(buffer.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    (result == CR_SUCCESS).then_some(buffer)
}

fn text_of(node: Node, key: &DEVPROPKEY) -> Option<String> {
    let text = utf16_bytes(&value_of(node, key)?);
    (!text.is_empty()).then_some(text)
}

fn number_of(node: Node, key: &DEVPROPKEY) -> Option<u32> {
    let bytes = value_of(node, key)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn parent(node: Node) -> Option<Node> {
    let mut parent = 0;
    // SAFETY: `parent` is a local.
    let result = unsafe { CM_Get_Parent(&mut parent, node, 0) };
    (result == CR_SUCCESS).then_some(parent)
}

fn children(node: Node) -> Vec<Node> {
    let mut children = Vec::new();
    let mut child = 0;
    // SAFETY: `child` is a local.
    let mut result = unsafe { CM_Get_Child(&mut child, node, 0) };
    while result == CR_SUCCESS {
        children.push(child);
        // SAFETY: as above; `child` is the devnode just listed.
        result = unsafe { CM_Get_Sibling(&mut child, child, 0) };
    }
    children
}

/// The service, which is the driver, of the device and of each interface.
fn services(facts: &mut Facts, usb: Node) {
    let service =
        |node| text_of(node, &DEVPKEY_Device_Service).unwrap_or_else(|| "no service".to_string());
    let mut lines = vec![format!("the device: {}", service(usb))];
    for child in children(usb) {
        if let Some(number) = instance_id(child).as_deref().and_then(interface_number) {
            lines.push(format!("interface {number}: {}", service(child)));
        }
    }
    facts
        .sections
        .push(("Services bound to the device", lines.join("\n")));
}

#[cfg(test)]
mod tests;
