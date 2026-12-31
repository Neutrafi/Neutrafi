//! The configuration descriptor in words. Ids, sources and terminal types come
//! from the volume parser; this adds the names, every control bit, the
//! interfaces and the endpoints, which the parser does not keep.

use crate::usb_volume::{parse_unit, Unit};
use std::fmt::Write as _;

const INTERFACE: u8 = 0x04;
const ENDPOINT: u8 = 0x05;
const CS_INTERFACE: u8 = 0x24;
const CLASS_AUDIO: u8 = 0x01;
const AUDIO_CONTROL: u8 = 0x01;
const UAC2: u8 = 0x20;
const UAC3: u8 = 0x30;

/// Feature unit controls in bit order: UAC1 has the first ten, one bit each.
/// UAC2 has all, two bits each.
const CONTROLS: [&str; 15] = [
    "mute",
    "volume",
    "bass",
    "mid",
    "treble",
    "graphic equalizer",
    "automatic gain",
    "delay",
    "bass boost",
    "loudness",
    "input gain",
    "input gain pad",
    "phase invert",
    "underflow",
    "overflow",
];
const UAC1_CONTROLS: usize = 10;

/// The records of a descriptor. A broken length ends the walk.
fn records(mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = usize::from(*bytes.first()?);
        if length < 2 || length > bytes.len() {
            return None;
        }
        let (record, rest) = bytes.split_at(length);
        bytes = rest;
        Some(record)
    })
}

/// Terminals and units of every audio control interface, one per line.
pub(super) fn audio(config: &[u8]) -> String {
    let mut out = String::new();
    let mut protocol = None;
    for record in records(config) {
        if record[1] == INTERFACE && record.len() >= 9 {
            protocol = (record[5] == CLASS_AUDIO && record[6] == AUDIO_CONTROL).then(|| record[7]);
            if let Some(protocol) = protocol {
                let version = match protocol {
                    UAC3 => "3, which is not decoded here: see the raw bytes",
                    UAC2 => "2",
                    _ => "1",
                };
                let _ = writeln!(
                    out,
                    "- Audio control interface {}: USB Audio {version}",
                    record[2]
                );
            }
        } else if let Some(protocol) = protocol.filter(|protocol| *protocol != UAC3) {
            if record[1] == CS_INTERFACE && record.len() >= 4 {
                if let Some(line) = entity(record, protocol == UAC2) {
                    let _ = writeln!(out, "  - {line}");
                }
            }
        }
    }
    if out.is_empty() {
        out.push_str("The descriptor declares no audio control interface.\n");
    }
    out
}

fn entity(record: &[u8], uac2: bool) -> Option<String> {
    let id = record[3];
    let unit = parse_unit(record, uac2);
    let from = |unit: &Option<Unit>| sources(unit.as_ref().map_or(&[][..], |unit| &unit.sources));
    let line = match (record[2], uac2) {
        // The header is the interface line above.
        (0x01, _) => return None,
        (0x02, _) => {
            let channels = record.get(if uac2 { 8 } else { 7 });
            format!(
                "input terminal {id}: {}, {} channels",
                terminal(unit.and_then(|unit| unit.terminal_type)),
                channels.map_or_else(|| "?".to_string(), u8::to_string)
            )
        }
        (0x03, _) => format!(
            "output terminal {id}: {}{}",
            terminal(unit.as_ref().and_then(|unit| unit.terminal_type)),
            from(&unit)
        ),
        (0x04, _) => format!("mixer unit {id}{}", from(&unit)),
        (0x05, _) => format!("selector unit {id}{}", from(&unit)),
        (0x06, _) => format!(
            "feature unit {id}{}: {}",
            from(&unit),
            controls(record, uac2)
        ),
        // Effect, processing and extension units keep their pins further on
        // than a mixer does, so they are read here and not by the parser.
        (0x07, true) => format!(
            "effect unit {id}{}",
            sources(record.get(6..7).unwrap_or_default())
        ),
        (0x07, false) | (0x08, true) => format!("processing unit {id}{}", pins(record)),
        (0x08, false) | (0x09, true) => format!("extension unit {id}{}", pins(record)),
        (0x0A, true) => format!("clock source {id}"),
        (0x0B, true) => format!("clock selector {id}{}", from(&unit)),
        (0x0C, true) => format!("clock multiplier {id}{}", from(&unit)),
        (0x0D, true) => format!("sample rate converter {id}{}", from(&unit)),
        (subtype, _) => format!("unit of subtype 0x{subtype:02x}, id {id}"),
    };
    Some(line)
}

fn sources(ids: &[u8]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let ids: Vec<String> = ids.iter().map(u8::to_string).collect();
    format!(", from {}", ids.join(", "))
}

/// Code at 4 and 5, pin count at 6, then the source ids.
fn pins(record: &[u8]) -> String {
    let code = record
        .get(4..6)
        .map_or(0, |code| u16::from_le_bytes([code[0], code[1]]));
    let count = record.get(6).map_or(0, |count| usize::from(*count));
    let ids = record.get(7..7 + count).unwrap_or_default();
    format!(" (code 0x{code:04x}){}", sources(ids))
}

/// The controls of the master channel and of each channel that has any.
fn controls(record: &[u8], uac2: bool) -> String {
    let (size, start) = if uac2 {
        (4, 5)
    } else {
        (record.get(5).map_or(0, |size| usize::from(*size)), 6)
    };
    // The last byte of a feature unit is a string index, not a control.
    let body = record
        .get(start..record.len().saturating_sub(1))
        .unwrap_or_default();
    if size == 0 {
        return "no controls declared".to_string();
    }
    let channels: Vec<String> = body
        .chunks_exact(size)
        .enumerate()
        .filter_map(|(channel, entry)| {
            let bits = entry
                .iter()
                .take(4)
                .rev()
                .fold(0_u32, |bits, byte| (bits << 8) | u32::from(*byte));
            let names: Vec<String> = if uac2 {
                CONTROLS
                    .iter()
                    .enumerate()
                    .filter_map(|(at, name)| match (bits >> (2 * at)) & 0b11 {
                        0 => None,
                        0b11 => Some(format!("{name} (read and write)")),
                        0b01 => Some(format!("{name} (read only)")),
                        _ => Some(format!("{name} (invalid bits)")),
                    })
                    .collect()
            } else {
                CONTROLS[..UAC1_CONTROLS]
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| bits & (1 << at) != 0)
                    .map(|(_, name)| (*name).to_string())
                    .collect()
            };
            if names.is_empty() {
                return None;
            }
            let label = if channel == 0 {
                "master".to_string()
            } else {
                format!("channel {channel}")
            };
            Some(format!("{label}: {}", names.join(", ")))
        })
        .collect();
    if channels.is_empty() {
        "no controls declared".to_string()
    } else {
        channels.join("; ")
    }
}

/// USB Terminal Types, the ones audio devices use.
fn terminal(code: Option<u16>) -> String {
    let Some(code) = code else {
        return "type not given".to_string();
    };
    let name = match code {
        0x0101 => "USB streaming",
        0x0200 => "input, not named",
        0x0201 => "microphone",
        0x0202 => "desktop microphone",
        0x0203 => "personal microphone",
        0x0204 => "omni microphone",
        0x0205 => "microphone array",
        0x0300 => "output, not named",
        0x0301 => "speaker",
        0x0302 => "headphones",
        0x0304 => "desktop speaker",
        0x0305 => "room speaker",
        0x0307 => "low frequency speaker",
        0x0402 => "handset",
        0x0403 => "headset",
        0x0405 => "speakerphone",
        0x0601 => "analog connector",
        0x0602 => "digital audio interface",
        0x0603 => "line connector",
        0x0605 => "S/PDIF",
        0x0703 => "radio receiver",
        _ => "other",
    };
    format!("{name} (0x{code:04x})")
}

/// Every interface and alternate setting with its class and endpoints.
pub(super) fn interfaces(config: &[u8]) -> String {
    let mut out = String::new();
    for record in records(config) {
        if record[1] == INTERFACE && record.len() >= 9 {
            let _ = writeln!(
                out,
                "- Interface {} alternate {}: {} (class 0x{:02x}, subclass 0x{:02x}, protocol 0x{:02x})",
                record[2],
                record[3],
                class(record[5], record[6]),
                record[5],
                record[6],
                record[7]
            );
        } else if record[1] == ENDPOINT && record.len() >= 7 {
            let direction = if record[2] & 0x80 != 0 { "in" } else { "out" };
            let kind = match record[3] & 0b11 {
                0 => "control",
                1 => "isochronous",
                2 => "bulk",
                _ => "interrupt",
            };
            let sync = match (record[3] & 0b11, (record[3] >> 2) & 0b11) {
                (1, 1) => ", asynchronous",
                (1, 2) => ", adaptive",
                (1, 3) => ", synchronous",
                _ => "",
            };
            let _ = writeln!(
                out,
                "  - endpoint 0x{:02x}: {direction}, {kind}{sync}, {} bytes, interval {}",
                record[2],
                u16::from_le_bytes([record[4], record[5]]),
                record[6]
            );
        }
    }
    if out.is_empty() {
        out.push_str("The descriptor declares no interface.\n");
    }
    out
}

fn class(class: u8, subclass: u8) -> &'static str {
    match (class, subclass) {
        (0x01, 0x01) => "audio control",
        (0x01, 0x02) => "audio streaming",
        (0x01, 0x03) => "MIDI streaming",
        (0x01, _) => "audio",
        (0x02, _) => "communications",
        (0x03, _) => "HID",
        (0x08, _) => "mass storage",
        (0x0a, _) => "communications data",
        (0x0e, _) => "video",
        (0xfe, _) => "application specific",
        (0xff, _) => "vendor specific",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uac1_feature_bits_and_an_old_processing_unit_read_right() {
        let config = [
            &[9, 4, 0, 0, 0, 1, 1, 0, 0][..],
            // bControlSize 2: master mute and volume, channel 1 loudness.
            &[13, 0x24, 0x06, 2, 1, 2, 0x03, 0, 0x00, 0x02, 0, 0, 0],
            &[13, 0x24, 0x07, 6, 0x01, 0x00, 1, 2, 2, 3, 0, 0, 0],
        ]
        .concat();
        let text = audio(&config);
        assert!(text.contains("USB Audio 1\n"), "{text}");
        assert!(
            text.contains("feature unit 2, from 1: master: mute, volume; channel 1: loudness"),
            "{text}"
        );
        assert!(
            text.contains("processing unit 6 (code 0x0001), from 2"),
            "{text}"
        );
    }

    #[test]
    fn a_broken_or_foreign_descriptor_is_said_and_never_walked_past() {
        let nothing = audio(&[]);
        assert!(nothing.contains("no audio control interface"), "{nothing}");
        assert!(interfaces(&[9, 4, 0]).contains("declares no interface"));
        assert!(interfaces(&[0, 0, 0]).contains("declares no interface"));
        let uac3 = audio(&[9, 4, 0, 0, 0, 1, 1, 0x30, 0, 4, 0x24, 6, 2]);
        assert!(uac3.contains("not decoded"), "{uac3}");
        assert!(!uac3.contains("feature unit"), "{uac3}");
        // A feature unit cut short has no controls and does not panic.
        assert_eq!(controls(&[4, 0x24, 6, 2], false), "no controls declared");
        assert_eq!(controls(&[4, 0x24, 6, 2], true), "no controls declared");
    }
}
