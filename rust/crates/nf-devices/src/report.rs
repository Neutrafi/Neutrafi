//! The device report: one plain Markdown file about one USB audio device, for
//! adding support for devices nobody has published anything about. The owner
//! reads it and sends it by hand.
//!
//! Everything here only reads. No request goes to the device beyond the
//! standard GET_DESCRIPTOR that the systems make themselves, and no serial
//! number goes into the file. Each system gathers [`Facts`] in its own module
//! (`linux/report.rs`, `windows/report.rs`, `macos/usb/report.rs`).

mod words;

use crate::service::DeviceBackend;
use crate::types::{AudioDevice, DeviceError, DeviceVolume, OutputFormat, Transport};
use std::fmt::Write as _;

/// A serial shorter than this names nobody, and removing it would take every
/// such run of characters out of the report.
const SHORTEST_SERIAL: usize = 4;
const HEX_BYTES_PER_LINE: usize = 32;

/// What the app knows and this crate does not.
pub struct ReportHeader<'a> {
    pub version: &'a str,
    pub system: &'a str,
    pub date: &'a str,
}

pub struct DeviceReport {
    /// The whole file.
    pub text: String,
    /// Ids and product name, for the title of the issue.
    pub device: String,
}

/// What one system could read about one USB device.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub bcd_device: Option<u16>,
    /// The product string the device gives.
    pub product: Option<String>,
    /// Only used to take them out of the text. Never written.
    pub serials: Vec<String>,
    /// The raw configuration descriptor.
    pub configuration: Option<Vec<u8>>,
    /// The system's own parts, as title and text.
    pub sections: Vec<(&'static str, String)>,
    /// What could not be read, each with its reason.
    pub missing: Vec<String>,
}

/// The report on one USB output. Reads only.
pub fn device_report(
    backend: &dyn DeviceBackend,
    uid: &str,
    header: &ReportHeader<'_>,
) -> Result<DeviceReport, DeviceError> {
    let device = backend
        .list_devices()?
        .into_iter()
        .find(|device| device.uid == uid && device.is_output())
        .ok_or_else(|| DeviceError::NotFound(uid.to_string()))?;
    if device.transport != Transport::Usb {
        return Err(DeviceError::Unsupported(
            "A device report is only for USB devices.".to_string(),
        ));
    }
    let format = backend.output_format(uid);
    let facts = gather(&device);
    Ok(render(facts, &device, format, header))
}

fn gather(device: &AudioDevice) -> Facts {
    #[cfg(target_os = "macos")]
    {
        crate::macos::report_facts(device)
    }
    #[cfg(windows)]
    {
        crate::windows::report_facts(device)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        crate::linux::report_facts(device)
    }
}

pub(crate) fn render(
    mut facts: Facts,
    device: &AudioDevice,
    format: Result<OutputFormat, DeviceError>,
    header: &ReportHeader<'_>,
) -> DeviceReport {
    let serials = serial_forms(&facts.serials);
    // Before anything is decoded or printed: a vendor's own record may hold it.
    if let Some(bytes) = &mut facts.configuration {
        if blank_in_bytes(bytes, &serials) {
            facts.missing.push(
                "Some bytes of the configuration descriptor: they held the serial number."
                    .to_string(),
            );
        }
    }
    let ids = match (facts.vendor_id, facts.product_id) {
        (Some(vendor), Some(product)) => format!("{vendor:04x}:{product:04x}"),
        _ => "not read".to_string(),
    };
    let release = facts.bcd_device.map_or_else(
        || "not read".to_string(),
        |bcd| format!("{:x}.{:02x}", bcd >> 8, bcd & 0xff),
    );
    let product = facts.product.as_deref().unwrap_or("not read");

    let mut head = String::from(
        "# Neutrafi device report\n\n\
         This file has no serial number. Neutrafi does not send it anywhere.\n\n",
    );
    let _ = writeln!(head, "- Neutrafi: {}", header.version);
    let _ = writeln!(head, "- System: {}", header.system);
    let _ = writeln!(head, "- Date: {}", header.date);
    let _ = writeln!(head, "- Vendor and product id: {ids}");
    let _ = writeln!(head, "- bcdDevice: {release}");
    let _ = writeln!(head, "- Product name: {}", one_line(product));
    head.push_str("\n## What Neutrafi shows for it\n\n");
    head.push_str(&shown(device, format));
    head.push_str("\n## USB configuration descriptor\n");
    let raw = match &facts.configuration {
        Some(bytes) => {
            let _ = write!(head, "\n### Audio control parts\n\n{}", words::audio(bytes));
            let _ = write!(
                head,
                "\n### Interfaces and endpoints\n\n{}",
                words::interfaces(bytes)
            );
            format!("\n### Raw bytes\n\n```text\n{}```\n", hex(bytes))
        }
        None => "\nNot read. See \"What could not be read\".\n".to_string(),
    };

    let mut tail = String::new();
    for (title, body) in &facts.sections {
        let body = body.trim_end();
        if body.is_empty() {
            let _ = write!(tail, "\n## {title}\n\nThe system gave nothing here.\n");
        } else {
            let _ = write!(tail, "\n## {title}\n\n```text\n{body}\n```\n");
        }
    }
    tail.push_str("\n## What could not be read\n\n");
    if facts.missing.is_empty() {
        tail.push_str("Nothing: every part above was read.\n");
    }
    for reason in &facts.missing {
        let _ = writeln!(tail, "- {}", one_line(reason));
    }

    // The raw bytes are already clean, and text rules would corrupt the hex.
    let text = format!(
        "{}{raw}{}",
        without(&head, &serials),
        without(&tail, &serials)
    );
    DeviceReport {
        text,
        device: without(&format!("{ids} {}", one_line(product)), &serials),
    }
}

/// The part that says what the app itself does with the device.
fn shown(device: &AudioDevice, format: Result<OutputFormat, DeviceError>) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "- Name: {}", one_line(&device.name));
    let _ = writeln!(out, "- Output channels: {}", device.output_channels);
    let _ = writeln!(out, "- Sample rate: {} Hz", device.nominal_sample_rate);
    let rates: Vec<String> = device
        .available_sample_rates
        .iter()
        .map(f64::to_string)
        .collect();
    let rates = if rates.is_empty() {
        "none listed".to_string()
    } else {
        rates.join(", ")
    };
    let _ = writeln!(out, "- Sample rates offered: {rates}");
    if let Some(reason) = &device.sample_rate_reason {
        let _ = writeln!(out, "- Why the sample rate is fixed: {}", one_line(reason));
    }
    let _ = writeln!(out, "- Volume: {}", volume(device.volume.as_ref()));
    if let Some(reason) = &device.volume_reason {
        let _ = writeln!(out, "- Note on the volume: {}", one_line(reason));
    }
    match format {
        Ok(format) => {
            let depth = format
                .bit_depth
                .map_or_else(|| "not reported".to_string(), |bits| format!("{bits} bit"));
            let _ = writeln!(out, "- Bit depth: {depth}");
            if !format.available_bit_depths.is_empty() {
                let _ = writeln!(
                    out,
                    "- Bit depths offered: {:?}",
                    format.available_bit_depths
                );
            }
            if let Some(reason) = &format.read_only_reason {
                let _ = writeln!(out, "- Why the format is fixed: {}", one_line(reason));
            }
        }
        Err(error) => {
            let _ = writeln!(
                out,
                "- Bit depth: not read: {}",
                one_line(&error.to_string())
            );
        }
    }
    out
}

fn volume(volume: Option<&DeviceVolume>) -> String {
    let Some(volume) = volume else {
        return "none, the system reports no volume control for this device".to_string();
    };
    let reason = match volume.path.as_str() {
        "system" => "the sound system scales the samples",
        "usb" => "Neutrafi's own USB control of the device",
        "virtualMain" => "a main volume that Core Audio makes from the channel controls",
        _ => "the device's control, through the system",
    };
    let access = if volume.writable {
        "can be set"
    } else {
        "read only"
    };
    format!("path \"{}\" ({reason}), {access}", volume.path)
}

/// Device strings are untrusted: one line, so none can pose as a heading.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Each serial as written, and as udev and PipeWire spell it in names.
fn serial_forms(serials: &[String]) -> Vec<String> {
    let mut forms = Vec::new();
    for serial in serials.iter().map(|serial| serial.trim()) {
        if serial.len() < SHORTEST_SERIAL {
            continue;
        }
        let spelled: String = serial
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        forms.push(serial.to_string());
        if spelled != serial {
            forms.push(spelled);
        }
    }
    forms
}

/// Every occurrence, also inside a longer word, ignoring ASCII case.
fn without(text: &str, serials: &[String]) -> String {
    let mut out = text.to_string();
    for serial in serials {
        let mut clean = String::with_capacity(out.len());
        let mut from = 0;
        // One pass: some devices give "Serial" as their number, which is also
        // in what replaces it.
        for (at, found) in out
            .to_ascii_lowercase()
            .match_indices(&serial.to_ascii_lowercase())
        {
            clean.push_str(&out[from..at]);
            clean.push_str("<serial>");
            from = at + found.len();
        }
        clean.push_str(&out[from..]);
        out = clean;
    }
    out
}

/// Zeroes each serial in the bytes, as ASCII and as UTF-16. True when it did.
fn blank_in_bytes(bytes: &mut [u8], serials: &[String]) -> bool {
    let mut found = false;
    for serial in serials {
        let ascii = serial.as_bytes().to_vec();
        let wide: Vec<u8> = serial.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for needle in [ascii, wide] {
            let mut at = 0;
            while at + needle.len() <= bytes.len() {
                if bytes[at..at + needle.len()].eq_ignore_ascii_case(&needle) {
                    bytes[at..at + needle.len()].fill(0);
                    found = true;
                    at += needle.len();
                } else {
                    at += 1;
                }
            }
        }
    }
    found
}

/// Without spaces between bytes, so the redaction of account names, which
/// replaces whole words, cannot hit a byte such as "ed".
fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for line in bytes.chunks(HEX_BYTES_PER_LINE) {
        for byte in line {
            let _ = write!(out, "{byte:02x}");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;
