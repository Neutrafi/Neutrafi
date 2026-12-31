//! What the device report reads on macOS: the configuration descriptor the
//! same way the volume code gets it, the strings the registry already holds,
//! and the controls Core Audio publishes. No control value is read or set.

use super::{attached, configuration, match_device, FfiUsbDevice};
use crate::report::Facts;
use crate::types::AudioDevice;
use std::ffi::{c_char, CStr, CString};

const TEXT: usize = 256;
const CONTROLS: usize = 256;
const NO_DEVICE: i32 = -1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfiControl {
    class_id: u32,
    scope: u32,
    element: u32,
    has_range: u8,
    min_db: f64,
    max_db: f64,
}

unsafe extern "C" {
    fn nf_usb_identity(
        location_id: u32,
        product: *mut c_char,
        serial: *mut c_char,
        capacity: usize,
        release: *mut u16,
    ) -> i32;
    fn nf_report_controls(
        uid: *const c_char,
        out: *mut FfiControl,
        capacity: usize,
        count: *mut usize,
    ) -> i32;
}

struct Identity {
    product: Option<String>,
    serial: Option<String>,
    release: Option<u16>,
}

fn identity(location_id: u32) -> Identity {
    let mut product = [0 as c_char; TEXT];
    let mut serial = [0 as c_char; TEXT];
    let mut release = 0_u16;
    // SAFETY: both buffers hold `TEXT` bytes, which is the capacity passed. The shim writes a
    // NUL-terminated string or an empty one into each, and `release` is a local.
    unsafe {
        nf_usb_identity(
            location_id,
            product.as_mut_ptr(),
            serial.as_mut_ptr(),
            TEXT,
            &mut release,
        );
    }
    let text = |buffer: &[c_char]| {
        // SAFETY: the buffer started as zeros and the shim keeps it NUL-terminated.
        let text = unsafe { CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        (!text.is_empty()).then_some(text)
    };
    Identity {
        product: text(&product),
        serial: text(&serial),
        release: (release != 0).then_some(release),
    }
}

/// Core Audio puts the serial number into the UID in place of the location,
/// when the device has one.
fn matching(uid: &str, attached: &[FfiUsbDevice]) -> Option<FfiUsbDevice> {
    match_device(uid, attached).or_else(|| {
        let field = uid.rsplit(':').nth(1)?;
        attached.iter().copied().find(|device| {
            identity(device.location_id)
                .serial
                .is_some_and(|serial| serial.eq_ignore_ascii_case(field))
        })
    })
}

pub(crate) fn report_facts(device: &AudioDevice) -> Facts {
    let mut facts = Facts::default();
    usb(&mut facts, &device.uid);
    controls(&mut facts, &device.uid);
    facts
}

fn usb(facts: &mut Facts, uid: &str) {
    let found = attached().map(|attached| matching(uid, &attached));
    let usb = match found {
        Ok(Some(usb)) => usb,
        Ok(None) => {
            facts
                .missing
                .push("The USB device: none of the attached ones matches this output.".to_string());
            return;
        }
        Err(error) => {
            facts.missing.push(format!("The USB device: {error}."));
            return;
        }
    };
    let identity = identity(usb.location_id);
    facts.vendor_id = Some(usb.vendor_id);
    facts.product_id = Some(usb.product_id);
    facts.bcd_device = identity.release;
    facts.product = identity.product;
    facts.serials.extend(identity.serial);
    match configuration(usb.location_id) {
        Ok(bytes) => facts.configuration = Some(bytes),
        Err(error) => facts
            .missing
            .push(format!("The configuration descriptor: {error}.")),
    }
}

fn controls(facts: &mut Facts, uid: &str) {
    let mut found = vec![FfiControl::default(); CONTROLS];
    let mut count = 0_usize;
    let Ok(uid) = CString::new(uid) else { return };
    // SAFETY: `uid` is NUL-terminated and lives for the call. `found` holds `CONTROLS` records,
    // the capacity passed, and `count` is a local.
    let status =
        unsafe { nf_report_controls(uid.as_ptr(), found.as_mut_ptr(), found.len(), &mut count) };
    found.truncate(count.min(CONTROLS));
    let lines: Vec<String> = found.iter().map(line).collect();
    if status == NO_DEVICE {
        facts
            .missing
            .push("The Core Audio controls: Core Audio no longer lists the device.".to_string());
    } else if status != 0 {
        facts.missing.push(format!(
            "The Core Audio controls: Core Audio answered {status}."
        ));
    } else if lines.is_empty() {
        facts
            .missing
            .push("The Core Audio controls: Core Audio publishes none.".to_string());
    }
    facts
        .sections
        .push(("Controls Core Audio publishes", lines.join("\n")));
}

fn line(control: &FfiControl) -> String {
    let code = |value: u32| String::from_utf8_lossy(&value.to_be_bytes()).into_owned();
    let range = if control.has_range != 0 {
        format!(", {:.2} to {:.2} dB", control.min_db, control.max_db)
    } else {
        String::new()
    };
    format!(
        "class {}, scope {}, element {}{range}",
        code(control.class_id),
        code(control.scope),
        control.element
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_reads_as_its_four_letter_codes() {
        let control = FfiControl {
            class_id: u32::from_be_bytes(*b"vlme"),
            scope: u32::from_be_bytes(*b"outp"),
            element: 2,
            has_range: 1,
            min_db: -127.5,
            max_db: 0.0,
        };
        assert_eq!(
            line(&control),
            "class vlme, scope outp, element 2, -127.50 to 0.00 dB"
        );
    }

    #[test]
    fn a_uid_that_core_audio_does_not_know_is_said_to_be_missing() {
        let mut facts = Facts::default();
        controls(&mut facts, "com.neutrafi.no-such-device");
        assert_eq!(facts.missing.len(), 1, "{facts:?}");
        assert!(facts.missing[0].contains("no longer lists"), "{facts:?}");
    }
}
