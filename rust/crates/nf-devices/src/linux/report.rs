//! What the device report reads on Linux. Almost all of it is a file the
//! kernel keeps: sysfs holds the descriptors it read when the device was
//! plugged in, and `/proc/asound` what it made of them. A control value is
//! asked for only where the list of outputs asks for it too, for volumes in
//! series (`alsa/full_range.rs`): asking can make the kernel ask the device,
//! which has hung an Audient unit, so its card is never opened.

use super::model::parse_sinks;
use super::pw_format::base_name;
use super::{LinuxBackend, PactlRunner, SystemPactl};
use crate::report::Facts;
use crate::types::AudioDevice;
use std::fs;
use std::path::{Path, PathBuf};

const DEVICE_DESCRIPTOR: usize = 18;

pub(crate) fn report_facts(device: &AudioDevice) -> Facts {
    let mut facts = facts(
        alsa_card(&SystemPactl, &device.uid),
        Path::new("/sys/bus/usb/devices"),
        Path::new("/proc/asound"),
    );
    if let Some(levels) = LinuxBackend::default().series_levels(&device.uid) {
        facts.sections.push(("Volume controls in series", levels));
    }
    facts
}

/// The ALSA card the sound server made this output from.
fn alsa_card(pactl: &dyn PactlRunner, uid: &str) -> Result<u32, String> {
    let sinks = pactl
        .run(&["-f", "json", "list", "sinks"])
        .and_then(|json| parse_sinks(&json))
        .map_err(|error| error.to_string())?;
    sinks
        .iter()
        .find(|sink| base_name(&sink.name) == uid)
        .and_then(|sink| sink.properties.get("alsa.card")?.as_str()?.parse().ok())
        .ok_or_else(|| "the sound server does not name an ALSA card for this output".to_string())
}

/// `sys` is `/sys/bus/usb/devices` and `asound` is `/proc/asound`.
fn facts(card: Result<u32, String>, sys: &Path, asound: &Path) -> Facts {
    let mut facts = Facts::default();
    let device = card.and_then(|card| {
        let card = asound.join(format!("card{card}"));
        let address = usb_address(&card)
            .ok_or_else(|| format!("{} is not there", card.join("usbbus").display()))?;
        let device = usb_device(sys, address)
            .ok_or_else(|| "sysfs has no USB device at the card's address".to_string())?;
        Ok((device, address))
    });
    let (device, address) = match device {
        Ok(found) => found,
        Err(reason) => {
            facts.missing.push(format!("The USB device: {reason}."));
            return facts;
        }
    };
    facts.product = word(&device.join("product"));
    facts.serials.extend(word(&device.join("serial")));
    descriptors(&mut facts, &device);
    drivers(&mut facts, sys, &device);
    alsa(&mut facts, asound, address);
    facts
}

/// A file with one value.
fn word(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn number(path: &Path) -> Option<u32> {
    word(path)?.parse().ok()
}

/// `usbbus` reads `001/018`: the bus and the device number on it.
fn usb_address(card: &Path) -> Option<(u32, u32)> {
    let text = word(&card.join("usbbus"))?;
    let (bus, device) = text.split_once('/')?;
    Some((bus.parse().ok()?, device.parse().ok()?))
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    paths.sort();
    paths
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn usb_device(sys: &Path, (bus, device): (u32, u32)) -> Option<PathBuf> {
    entries(sys).into_iter().find(|path| {
        number(&path.join("busnum")) == Some(bus) && number(&path.join("devnum")) == Some(device)
    })
}

/// The `descriptors` file: the device descriptor, then each configuration.
fn descriptors(facts: &mut Facts, device: &Path) {
    let bytes = match fs::read(device.join("descriptors")) {
        Ok(bytes) if bytes.len() >= DEVICE_DESCRIPTOR => bytes,
        Ok(_) => {
            facts
                .missing
                .push("The descriptors: the file is too short.".to_string());
            return;
        }
        Err(error) => {
            facts.missing.push(format!("The descriptors: {error}."));
            return;
        }
    };
    let le = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    facts.vendor_id = Some(le(8));
    facts.product_id = Some(le(10));
    facts.bcd_device = Some(le(12));

    let active = number(&device.join("bConfigurationValue"));
    let mut configurations = Vec::new();
    let mut rest = &bytes[DEVICE_DESCRIPTOR..];
    while rest.len() >= 9 && rest[1] == 0x02 {
        let total = usize::from(u16::from_le_bytes([rest[2], rest[3]])).clamp(9, rest.len());
        let (configuration, after) = rest.split_at(total);
        configurations.push(configuration);
        rest = after;
    }
    facts.configuration = configurations
        .iter()
        .find(|configuration| active == Some(u32::from(configuration[5])))
        .or_else(|| configurations.first())
        .map(|configuration| configuration.to_vec());
    if facts.configuration.is_none() {
        facts
            .missing
            .push("The configuration descriptor: the file holds none.".to_string());
    } else if configurations.len() > 1 {
        facts.missing.push(format!(
            "The device has {} configurations; only the one in use is here.",
            configurations.len()
        ));
    }
}

/// The driver bound to each interface.
fn drivers(facts: &mut Facts, sys: &Path, device: &Path) {
    let prefix = format!("{}:", file_name(device));
    let lines: Vec<String> = entries(sys)
        .iter()
        .filter(|path| file_name(path).starts_with(&prefix))
        .map(|path| {
            let driver = fs::read_link(path.join("driver")).ok();
            format!(
                "interface {} (class {}): {}",
                word(&path.join("bInterfaceNumber")).unwrap_or_else(|| "?".to_string()),
                word(&path.join("bInterfaceClass")).unwrap_or_else(|| "?".to_string()),
                driver.as_deref().map_or("no driver", file_name)
            )
        })
        .collect();
    if lines.is_empty() {
        facts
            .missing
            .push("The drivers: sysfs lists no interface of the device.".to_string());
    }
    facts
        .sections
        .push(("Drivers bound to the interfaces", lines.join("\n")));
}

/// `usbmixer` and `stream*` of every card at this address.
fn alsa(facts: &mut Facts, asound: &Path, address: (u32, u32)) {
    let (mut mixer, mut streams) = (String::new(), String::new());
    for card in entries(asound)
        .iter()
        .filter(|card| file_name(card).starts_with("card") && usb_address(card) == Some(address))
    {
        for file in entries(card) {
            let name = file_name(&file);
            let out = if name.starts_with("usbmixer") {
                &mut mixer
            } else if name.starts_with("stream") {
                &mut streams
            } else {
                continue;
            };
            match fs::read_to_string(&file) {
                Ok(text) => {
                    out.push_str(&format!(
                        "== {}/{name}\n{}\n",
                        file_name(card),
                        text.trim_end()
                    ));
                }
                Err(error) => facts
                    .missing
                    .push(format!("{}/{name}: {error}.", file_name(card))),
            }
        }
    }
    if mixer.is_empty() {
        facts
            .missing
            .push("The ALSA mixer: the kernel made no usbmixer file for this device.".to_string());
    }
    if streams.is_empty() {
        facts
            .missing
            .push("The ALSA streams: the card has no stream file.".to_string());
    }
    facts.sections.push(("ALSA mixer", mixer));
    facts.sections.push(("ALSA streams", streams));
}

#[cfg(all(test, unix))]
mod tests;
