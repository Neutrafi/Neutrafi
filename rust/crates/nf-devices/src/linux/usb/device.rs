//! The USB device behind a sink, read from sysfs, and the transport that talks
//! to it through a spare interface.

use super::hidraw;
use crate::types::DeviceError;
use crate::usb_volume::{ControlRequest, Transport};
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// `errno` of a claim that another program holds.
pub(crate) const EBUSY: i32 = 16;
const BUSY_RETRIES: u32 = 3;
const BUSY_WAIT: Duration = Duration::from_millis(20);
const TRANSFER_TIMEOUT: Duration = Duration::from_millis(250);
/// All that one operation may take on a device that answers slowly or not at
/// all, so that no caller hangs on it.
const OPERATION_LIMIT: Duration = Duration::from_millis(300);
/// HID reports of other things read past in one wait.
const OTHER_REPORTS: usize = 16;

/// One open device node.
pub(crate) trait UsbHandle {
    fn claim(&mut self, interface: u8) -> io::Result<()>;
    /// One control transfer that ends after `timeout`, which is never zero.
    /// Returns the bytes transferred.
    fn control(
        &mut self,
        request: ControlRequest,
        data: &mut [u8],
        timeout: Duration,
    ) -> io::Result<usize>;
}

/// One open hidraw node.
pub(crate) trait HidHandle {
    /// `report` starts with its id.
    fn send(&mut self, report: &[u8]) -> io::Result<()>;
    /// The next input report, or 0 bytes when none came in time.
    fn receive(&mut self, data: &mut [u8], timeout: Duration) -> io::Result<usize>;
    /// The feature report `data[0]`, with that id in front of it.
    fn feature(&mut self, data: &mut [u8]) -> io::Result<usize>;
}

/// Opens device nodes. Tests replace it.
pub(crate) trait Usb: fmt::Debug + Send + Sync {
    fn open(&self, node: &Path) -> io::Result<Box<dyn UsbHandle>>;
    /// The hidraw node `name`, such as `hidraw3`.
    fn open_hid(&self, name: &str) -> io::Result<Box<dyn HidHandle>>;
}

/// Time, so that tests need not wait.
pub(crate) trait Clock: fmt::Debug + Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, duration: Duration);
}

#[derive(Debug)]
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// A USB device as sysfs describes it.
#[derive(Debug)]
pub(crate) struct Found {
    /// Its folder in sysfs. It stays the same for the same port.
    pub(crate) folder: PathBuf,
    /// Where sysfs is mounted.
    pub(crate) root: PathBuf,
    /// Its product name, or nothing.
    pub(crate) product: String,
    pub(crate) vendor_id: u16,
    pub(crate) product_id: u16,
    pub(crate) bus: u32,
    pub(crate) number: u32,
}

/// The attribute file `name`, without the padding the kernel puts around it.
fn attribute(folder: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(folder.join(name)).ok()?;
    Some(text.trim().to_string())
}

fn hex(folder: &Path, name: &str) -> Option<u16> {
    u16::from_str_radix(&attribute(folder, name)?, 16).ok()
}

/// The USB device above the sound card at `sysfs_path`, such as
/// `/devices/…/1-3.4/1-3.4:1.0/sound/card1`: the first folder upwards that has
/// `idVendor`.
pub(crate) fn find(sysfs_root: &Path, sysfs_path: &str) -> Option<Found> {
    let relative = Path::new(sysfs_path.trim_start_matches('/'));
    // The path comes from the sound server. It must not leave the root.
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let mut folder = sysfs_root.join(relative);
    while folder != sysfs_root {
        if folder.join("idVendor").is_file() {
            return Some(Found {
                vendor_id: hex(&folder, "idVendor")?,
                product_id: hex(&folder, "idProduct")?,
                bus: attribute(&folder, "busnum")?.parse().ok()?,
                number: attribute(&folder, "devnum")?.parse().ok()?,
                root: sysfs_root.to_path_buf(),
                product: attribute(&folder, "product").unwrap_or_default(),
                folder,
            });
        }
        if !folder.pop() {
            break;
        }
    }
    None
}

impl Found {
    /// Differs after a replug, which gives the device a new number.
    pub(crate) fn identity(&self) -> u64 {
        (u64::from(self.bus) << 8) | u64::from(self.number)
    }

    pub(crate) fn node(&self, dev_root: &Path) -> PathBuf {
        dev_root.join(format!("{:03}/{:03}", self.bus, self.number))
    }

    /// The configuration in use, from the `descriptors` file: the device
    /// descriptor, then every configuration.
    pub(crate) fn configuration(&self) -> Result<Vec<u8>, DeviceError> {
        let missing = || DeviceError::Io("cannot read the USB descriptor".to_string());
        let value: u8 = attribute(&self.folder, "bConfigurationValue")
            .and_then(|value| value.parse().ok())
            .ok_or_else(missing)?;
        let all = std::fs::read(self.folder.join("descriptors")).map_err(|_| missing())?;
        active_configuration(&all, value)
            .map(<[u8]>::to_vec)
            .ok_or_else(missing)
    }

    /// Whether the HID driver `name` holds an interface of this device.
    pub(crate) fn hid_driver(&self, name: &str) -> bool {
        let inside = |folder: PathBuf| {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            entries.map(|entry| entry.path())
        };
        // The device, its interfaces, then their HID devices.
        inside(self.folder.clone()).flat_map(inside).any(|hid| {
            std::fs::read_link(hid.join("driver"))
                .is_ok_and(|to| to.file_name().is_some_and(|driver| driver == name))
        })
    }

    /// The first vendor or firmware-update interface that no driver holds.
    /// Claiming one with a driver would stop the sound. The driver `usbfs` is
    /// another app, which can let go again: the claim waits for that.
    pub(crate) fn spare_interface(&self) -> Option<u8> {
        let name = self.folder.file_name()?.to_str()?;
        let prefix = format!(
            "{name}:{}.",
            attribute(&self.folder, "bConfigurationValue")?
        );
        std::fs::read_dir(&self.folder)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let number: u8 = entry
                    .file_name()
                    .to_str()?
                    .strip_prefix(&prefix)?
                    .parse()
                    .ok()?;
                let folder = entry.path();
                let class = attribute(&folder, "bInterfaceClass")?;
                let driver = folder.join("driver");
                let free = driver.symlink_metadata().is_err()
                    || std::fs::read_link(driver).is_ok_and(|to| to.ends_with("usbfs"));
                let spare = matches!(class.as_str(), "fe" | "ff")
                    && attribute(&folder, "bAlternateSetting")?.parse() == Ok(0_u8)
                    && free;
                spare.then_some(number)
            })
            .min()
    }
}

/// The first configuration whose `bConfigurationValue` is `value`.
fn active_configuration(descriptors: &[u8], value: u8) -> Option<&[u8]> {
    let mut rest = descriptors.get(usize::from(*descriptors.first()?)..)?;
    while rest.len() >= 9 && rest[1] == 0x02 {
        let total = usize::from(u16::from_le_bytes([rest[2], rest[3]]));
        if total < 9 || total > rest.len() {
            break;
        }
        if rest[5] == value {
            return Some(&rest[..total]);
        }
        rest = &rest[total..];
    }
    None
}

/// Why a control that exists cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Blocked {
    Permission,
    Busy,
    NoInterface,
    NotAnswering,
    /// Not tried on this model, see `DRIVEN`.
    Model,
}

impl Blocked {
    /// What the user reads.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Permission => "This output has its own volume over USB, but Linux does not let Neutrafi open the device. Install the udev rule from the guide, then plug the device in again.",
            Self::Busy => "Another app holds this output's volume control. Close it, for example BiD, and try again.",
            Self::NoInterface => "This output has its own volume over USB, but it has no free USB interface for Neutrafi to set it through.",
            Self::NotAnswering => "This output's own volume does not answer. Unplug the device, plug it in again, and close other apps that control it.",
            Self::Model => "This model's own volume cannot be set on Linux yet. The system volume works in its place.",
        }
    }
}

/// The transport for one operation. It opens the device and claims the spare
/// interface at the first transfer, and lets both go when it is dropped, since
/// other programs need the same interface.
pub(crate) struct Usbfs<'a> {
    found: &'a Found,
    node: PathBuf,
    usb: &'a dyn Usb,
    clock: &'a dyn Clock,
    /// The node, and the interface claimed on it. A vendor request needs none.
    open: Option<(Box<dyn UsbHandle>, Option<u8>)>,
    /// The hidraw node, for a DAC that is set over HID.
    hid: Option<Box<dyn HidHandle>>,
    deadline: Instant,
    /// Set when the device could not be opened or claimed.
    pub(crate) blocked: Option<Blocked>,
    /// Set when a transfer failed. True when it ran out of time.
    pub(crate) timed_out: Option<bool>,
}

impl<'a> Usbfs<'a> {
    pub(crate) fn new(
        found: &'a Found,
        dev_root: &Path,
        usb: &'a dyn Usb,
        clock: &'a dyn Clock,
    ) -> Self {
        Self {
            found,
            node: found.node(dev_root),
            usb,
            clock,
            open: None,
            hid: None,
            deadline: clock.now() + OPERATION_LIMIT,
            blocked: None,
            timed_out: None,
        }
    }

    fn failed(&mut self, error: &io::Error) -> DeviceError {
        if error.kind() == io::ErrorKind::PermissionDenied {
            self.blocked = Some(Blocked::Permission);
        } else if error.raw_os_error() == Some(EBUSY) {
            self.blocked = Some(Blocked::Busy);
            return DeviceError::Io(
                "another app such as BiD holds the USB interface of this output".to_string(),
            );
        }
        DeviceError::Io(format!("cannot open the device over USB: {error}"))
    }

    fn open_node(&mut self) -> Result<Box<dyn UsbHandle>, DeviceError> {
        self.usb
            .open(&self.node)
            .map_err(|error| self.failed(&error))
    }

    fn connect(&mut self) -> Result<(Box<dyn UsbHandle>, Option<u8>), DeviceError> {
        let Some(interface) = self.found.spare_interface() else {
            self.blocked = Some(Blocked::NoInterface);
            return Err(DeviceError::Io(
                "the device has no free USB interface".to_string(),
            ));
        };
        let mut handle = self.open_node()?;
        let mut retries = 0;
        while let Err(error) = handle.claim(interface) {
            if error.raw_os_error() != Some(EBUSY) || retries == BUSY_RETRIES {
                return Err(self.failed(&error));
            }
            retries += 1;
            self.clock.sleep(BUSY_WAIT);
        }
        Ok((handle, Some(interface)))
    }

    /// One call on the node of the HID interface that takes report `id`.
    fn with_hid<T>(
        &mut self,
        id: u8,
        call: impl FnOnce(&mut dyn HidHandle) -> io::Result<T>,
    ) -> Result<T, DeviceError> {
        let mut handle = match self.hid.take() {
            Some(handle) => handle,
            None => {
                let Some(name) = hidraw::node(&self.found.root, &self.found.folder, id) else {
                    self.blocked = Some(Blocked::NoInterface);
                    return Err(DeviceError::Io(
                        "the device shows no HID interface for its volume".to_string(),
                    ));
                };
                self.usb
                    .open_hid(&name)
                    .map_err(|error| self.failed(&error))?
            }
        };
        let result = call(handle.as_mut());
        self.hid = Some(handle);
        result.map_err(|error| {
            self.timed_out = Some(error.kind() == io::ErrorKind::TimedOut);
            DeviceError::Io(format!("cannot set the volume over HID: {error}"))
        })
    }
}

impl Transport for Usbfs<'_> {
    fn control(
        &mut self,
        mut request: ControlRequest,
        data: &mut [u8],
    ) -> Result<usize, DeviceError> {
        let vendor = request.bm_request_type & 0x60 == 0x40;
        let (mut handle, interface) = match self.open.take() {
            Some(open) => open,
            // usbfs asks for no claim before a vendor request.
            None if vendor => (self.open_node()?, None),
            None => self.connect()?,
        };
        // usbfs takes a class request to an interface only when the low byte of
        // wIndex names a claimed one. Audient firmware ignores that byte.
        if let (0x21, Some(interface)) = (request.bm_request_type & 0x7F, interface) {
            request.w_index = (request.w_index & 0xFF00) | u16::from(interface);
        }
        let left = self.deadline.saturating_duration_since(self.clock.now());
        // usbfs waits for ever on a timeout of zero.
        let result = if left < Duration::from_millis(1) {
            Err(io::Error::from(io::ErrorKind::TimedOut))
        } else {
            handle.control(request, data, left.min(TRANSFER_TIMEOUT))
        };
        self.open = Some((handle, interface));
        result.map_err(|error| {
            self.timed_out = Some(error.kind() == io::ErrorKind::TimedOut);
            DeviceError::Io(format!("cannot send a volume request over USB: {error}"))
        })
    }

    fn hid_send(&mut self, id: u8, data: &[u8]) -> Result<(), DeviceError> {
        let mut report = vec![id];
        report.extend_from_slice(data);
        self.with_hid(id, |hid| hid.send(&report))
    }

    fn hid_receive(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        self.with_hid(id, |hid| {
            // Reports with another id come from other things on the device.
            for _ in 0..OTHER_REPORTS {
                let mut report = [0_u8; 256];
                let length = hid
                    .receive(&mut report, TRANSFER_TIMEOUT)?
                    .min(report.len());
                if length == 0 {
                    break;
                }
                if id == 0 || report[0] == id {
                    let payload = &report[usize::from(id != 0)..length];
                    let size = payload.len().min(data.len());
                    data[..size].copy_from_slice(&payload[..size]);
                    return Ok(size);
                }
            }
            Ok(0)
        })
    }

    fn hid_feature(&mut self, id: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        let mut report = vec![0; data.len() + 1];
        report[0] = id;
        let length = self.with_hid(id, |hid| hid.feature(&mut report))?;
        let size = length.min(report.len()).saturating_sub(1);
        data[..size].copy_from_slice(&report[1..=size]);
        Ok(size)
    }

    fn sleep(&mut self, duration: Duration) {
        // A gap the protocol asks for is not the device being slow.
        self.deadline += duration;
        self.clock.sleep(duration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configuration(value: u8, marker: u8) -> Vec<u8> {
        vec![9, 0x02, 9, 0, 0, value, 0, 0x80, marker]
    }

    #[test]
    fn the_active_configuration_is_the_first_one_with_its_value() {
        let mut blob = vec![18, 0x01];
        blob.resize(18, 0);
        for (value, marker) in [(1, 10), (2, 20), (2, 30)] {
            blob.extend(configuration(value, marker));
        }
        assert_eq!(active_configuration(&blob, 2), Some(&blob[27..36]));
        assert_eq!(active_configuration(&blob, 1), Some(&blob[18..27]));
        assert_eq!(active_configuration(&blob, 3), None);
        // Cut off in the middle of a configuration.
        assert_eq!(active_configuration(&blob[..30], 2), None);
    }
}
