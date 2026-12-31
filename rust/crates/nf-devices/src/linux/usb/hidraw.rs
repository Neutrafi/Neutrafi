//! The hidraw node of a USB device, for DACs whose volume goes over HID
//! reports. The kernel's HID driver keeps the device; nothing is claimed.

use std::path::Path;

/// Whether a HID report descriptor has an output report `id`; 0 stands for a
/// descriptor that numbers none.
fn has_output_report(descriptor: &[u8], id: u8) -> bool {
    let mut report = 0;
    let mut at = 0;
    while let Some(&prefix) = descriptor.get(at) {
        // A long item: its data size comes after the prefix.
        if prefix == 0xFE {
            at += 3 + usize::from(descriptor.get(at + 1).copied().unwrap_or(0));
            continue;
        }
        match prefix & 0xFC {
            0x84 => report = descriptor.get(at + 1).copied().unwrap_or(0),
            0x90 if report == id => return true,
            _ => {}
        }
        at += 1 + [0, 1, 2, 4][usize::from(prefix & 3)];
    }
    false
}

/// The node name, such as `hidraw3`, of the interface of `device` (its sysfs
/// folder) that takes output report `id`.
pub(super) fn node(sysfs_root: &Path, device: &Path, id: u8) -> Option<String> {
    let device = device.canonicalize().ok()?;
    std::fs::read_dir(sysfs_root.join("class/hidraw"))
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let hid = entry.path().join("device").canonicalize().ok()?;
            let descriptor = std::fs::read(hid.join("report_descriptor")).ok()?;
            if !hid.starts_with(&device) || !has_output_report(&descriptor, id) {
                return None;
            }
            entry.file_name().into_string().ok()
        })
        .min()
}

/// An open `/dev/hidraw*` node.
#[cfg(target_os = "linux")]
pub(super) struct Hidraw(std::fs::File);

#[cfg(target_os = "linux")]
impl Hidraw {
    pub(super) fn open(name: &str) -> std::io::Result<Self> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(Path::new("/dev").join(name))
            .map(Self)
    }
}

/// `HIDIOCGFEATURE(length)` of `linux/hidraw.h`: `_IOC(_IOC_WRITE|_IOC_READ,
/// 'H', 0x07, length)`.
#[cfg(any(test, target_os = "linux"))]
const fn get_feature(length: usize) -> u32 {
    (3 << 30) | ((length as u32) << 16) | ((b'H' as u32) << 8) | 0x07
}

#[cfg(target_os = "linux")]
impl super::device::HidHandle for Hidraw {
    fn send(&mut self, report: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        // One write is one report.
        match self.0.write(report)? {
            written if written == report.len() => Ok(()),
            _ => Err(std::io::ErrorKind::WriteZero.into()),
        }
    }

    fn receive(&mut self, data: &mut [u8], timeout: std::time::Duration) -> std::io::Result<usize> {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one record, which outlives the call, and the count says so.
        match unsafe { libc::poll(&mut poll, 1, millis) } {
            0 => Ok(0),
            code if code < 0 => Err(std::io::Error::last_os_error()),
            _ => self.0.read(data),
        }
    }

    fn feature(&mut self, data: &mut [u8]) -> std::io::Result<usize> {
        use std::os::fd::AsRawFd;
        // SAFETY: the request names `data.len()` bytes, and the kernel writes
        // no more than that into `data`.
        let code = unsafe {
            libc::ioctl(
                self.0.as_raw_fd(),
                get_feature(data.len()) as libc::Ioctl,
                data.as_mut_ptr(),
            )
        };
        usize::try_from(code).map_err(|_| std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The report descriptor of a Fosi DS3 as Chronosauros/contour read it:
    /// report 1 with input, output and feature, report 2 the volume keys.
    const FOSI: &[u8] = &[
        0x06, 0x83, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x03, 0x85, 0x01, 0x15, 0x00, 0x26, 0xff,
        0x00, 0x75, 0x08, 0x95, 0x3f, 0x81, 0x02, 0x09, 0x04, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75,
        0x08, 0x95, 0x3f, 0x91, 0x02, 0x09, 0x05, 0x75, 0x08, 0x95, 0x3f, 0xb1, 0x01, 0xc0, 0x05,
        0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x02, 0x15, 0x00, 0x25, 0x01, 0x09, 0xe9, 0x81, 0x02,
        0xc0,
    ];

    #[test]
    fn an_output_report_is_found_by_its_id() {
        assert!(has_output_report(FOSI, 1));
        assert!(!has_output_report(FOSI, 2), "volume keys only send");
        assert!(!has_output_report(FOSI, 0));
        // No report ids at all.
        assert!(has_output_report(&[0x75, 0x08, 0x91, 0x02], 0));
        // Cut off anywhere, it ends.
        for length in 0..FOSI.len() {
            has_output_report(&FOSI[..length], 1);
        }
        assert!(!has_output_report(&[0xFE], 0));
    }

    #[test]
    fn the_feature_request_number_matches_the_kernel_header() {
        assert_eq!(get_feature(64), 0xC040_4807);
    }
}
