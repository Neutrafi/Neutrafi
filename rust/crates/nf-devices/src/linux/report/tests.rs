//! A made-up sysfs and `/proc/asound` of one UAC2 interface that has a serial
//! number, which its sink name carries too.

use super::*;
use crate::report::{render, ReportHeader};
use crate::types::{DeviceError, DeviceKind, DeviceVolume, OutputFormat, Transport};
use std::os::unix::fs::symlink;
use std::process::Child;

const SERIAL: &str = "SN77Q20481";
const UID: &str = "alsa_output.usb-Example_Audio_Two_SN77Q20481-00.analog-stereo";

#[derive(Debug)]
struct Pactl(String);

impl PactlRunner for Pactl {
    fn run(&self, _args: &[&str]) -> Result<String, DeviceError> {
        Ok(self.0.clone())
    }

    fn subscribe(&self) -> std::io::Result<Child> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

fn sinks(card: &str) -> Pactl {
    Pactl(format!(r#"[{{"name":"{UID}.2","properties":{{{card}}}}}]"#))
}

/// Device descriptor, then one configuration: an audio control interface with
/// a clock, two terminals, a feature, a selector and an extension unit, and a
/// streaming interface with one endpoint.
fn descriptor_bytes() -> Vec<u8> {
    let device: &[u8] = &[
        18, 1, 0x00, 0x02, 0xef, 2, 1, 64, // header
        0x34, 0x12, 0x78, 0x56, 0x14, 0x01, // ids 1234:5678, bcdDevice 1.14
        1, 2, 3, 1,
    ];
    let records: &[&[u8]] = &[
        &[9, 4, 0, 0, 0, 1, 1, 0x20, 0],
        &[9, 0x24, 0x01, 0x00, 0x02, 8, 64, 0, 0],
        &[8, 0x24, 0x0a, 41, 3, 7, 0, 0],
        &[
            17, 0x24, 0x02, 1, 0x01, 0x01, 0, 41, 2, 3, 0, 0, 0, 0, 0, 0, 0,
        ],
        // Master: mute and volume to read and write. Channel 1: volume, read only.
        &[
            18, 0x24, 0x06, 2, 1, 0x0f, 0, 0, 0, 0x04, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
        &[8, 0x24, 0x05, 4, 1, 2, 0, 0],
        &[12, 0x24, 0x09, 5, 0xcd, 0xab, 1, 4, 2, 0, 0, 0],
        &[12, 0x24, 0x03, 3, 0x02, 0x03, 0, 5, 41, 0, 0, 0],
        &[9, 4, 1, 1, 1, 1, 2, 0x20, 0],
        &[7, 5, 0x01, 0x05, 0x88, 0x01, 1],
    ];
    let mut configuration = vec![9, 2, 0, 0, 2, 1, 0, 0xc0, 50];
    for record in records {
        configuration.extend_from_slice(record);
    }
    // A vendor's record that holds the serial number as text.
    configuration.push(2 + SERIAL.len() as u8);
    configuration.push(0x41);
    configuration.extend_from_slice(SERIAL.as_bytes());
    let total = (configuration.len() as u16).to_le_bytes();
    configuration[2..4].copy_from_slice(&total);
    [device, &configuration].concat()
}

struct Tree(PathBuf);

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: PathBuf, text: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    fs::write(path, text).expect("file");
}

fn tree(name: &str) -> Tree {
    let root = std::env::temp_dir().join(format!("nf-report-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let device = root.join("sys/1-3.4");
    write(device.join("busnum"), "1\n");
    write(device.join("devnum"), "18\n");
    write(device.join("product"), "Example Two\n");
    write(device.join("serial"), format!("{SERIAL}\n"));
    write(device.join("bConfigurationValue"), "1\n");
    write(device.join("descriptors"), descriptor_bytes());
    for (interface, class, driver) in [("00", "01", Some("snd-usb-audio")), ("03", "ff", None)] {
        let folder = root.join(format!("sys/1-3.4:1.{}", &interface[1..]));
        write(folder.join("bInterfaceNumber"), interface);
        write(folder.join("bInterfaceClass"), class);
        if let Some(driver) = driver {
            symlink(format!("../drivers/{driver}"), folder.join("driver")).expect("driver");
        }
    }
    let card = root.join("asound/card1");
    write(card.join("usbbus"), "001/018\n");
    write(
        card.join("usbmixer"),
        "USB Mixer: usb_id=0x12345678, ctrlif=0, ctlerr=0\n  Unit: 2\n    \
         Control: name=\"PCM Playback Volume\", index=0\n",
    );
    write(
        card.join("stream0"),
        format!("Example Two {SERIAL} at usb-0000:00:14.0-3.4 : USB Audio\n"),
    );
    // Another card on another device must not appear.
    write(root.join("asound/card2/usbbus"), "001/002\n");
    write(root.join("asound/card2/usbmixer"), "Card: Another one\n");
    Tree(root)
}

fn output() -> AudioDevice {
    AudioDevice {
        uid: UID.to_string(),
        name: "Example Two Analog Stereo".to_string(),
        kind: DeviceKind::Output,
        transport: Transport::Usb,
        output_channels: 2,
        input_channels: 0,
        nominal_sample_rate: 48_000.0,
        available_sample_rates: vec![44_100.0, 48_000.0],
        sample_rate_reason: None,
        is_default_output: true,
        is_default_input: false,
        alive: true,
        volume: Some(DeviceVolume {
            level: 0.5,
            writable: true,
            path: "system".to_string(),
        }),
        volume_reason: None,
        volume_held_db: None,
        mute: None,
    }
}

#[test]
fn the_card_comes_from_the_sink_of_this_output() {
    assert_eq!(alsa_card(&sinks(r#""alsa.card":"1""#), UID), Ok(1));
    assert!(alsa_card(&sinks(""), UID).is_err());
    assert!(alsa_card(&sinks(r#""alsa.card":"1""#), "another").is_err());
}

#[test]
fn a_report_from_the_fixture_has_every_part_and_no_serial_number() {
    let tree = tree("whole");
    let gathered = facts(Ok(1), &tree.0.join("sys"), &tree.0.join("asound"));
    let report = render(
        gathered,
        &output(),
        Ok(OutputFormat {
            bit_depth: Some(24),
            ..OutputFormat::unreported(2)
        }),
        &ReportHeader {
            version: "0.1.0",
            system: "Linux Arch Linux, x86_64",
            date: "2026-12-31T10:00:00Z",
        },
    );
    let text = &report.text;
    println!("{text}");
    for line in [
        "- Vendor and product id: 1234:5678",
        "- bcdDevice: 1.14",
        "- Product name: Example Two",
        "- Volume: path \"system\" (the sound system scales the samples), can be set",
        "- Audio control interface 0: USB Audio 2",
        "  - clock source 41",
        "  - input terminal 1: USB streaming (0x0101), 2 channels",
        "  - feature unit 2, from 1: master: mute (read and write), volume (read and write); \
         channel 1: volume (read only)",
        "  - selector unit 4, from 2",
        "  - extension unit 5 (code 0xabcd), from 4",
        "  - output terminal 3: headphones (0x0302), from 5",
        "- Interface 1 alternate 1: audio streaming (class 0x01, subclass 0x02, protocol 0x20)",
        "  - endpoint 0x01: out, isochronous, asynchronous, 392 bytes, interval 1",
        "interface 00 (class 01): snd-usb-audio",
        "interface 03 (class ff): no driver",
        "== card1/usbmixer",
        "== card1/stream0",
        "Example Two <serial> at usb",
        "they held the serial number",
    ] {
        assert!(text.contains(line), "missing: {line}\n{text}");
    }
    assert!(!text.to_ascii_uppercase().contains(SERIAL), "{text}");
    let hex: String = SERIAL.bytes().map(|byte| format!("{byte:02x}")).collect();
    assert!(!text.replace('\n', "").contains(&hex), "{text}");
    assert!(!text.contains("Another one"), "{text}");
    assert_eq!(report.device, "1234:5678 Example Two");
}

#[test]
fn what_is_missing_is_named_with_its_reason() {
    let tree = tree("missing");
    fs::remove_file(tree.0.join("sys/1-3.4/descriptors")).expect("remove");
    fs::remove_file(tree.0.join("asound/card1/usbmixer")).expect("remove");
    let gathered = facts(Ok(1), &tree.0.join("sys"), &tree.0.join("asound"));
    let reasons = gathered.missing.join("\n");
    assert!(reasons.contains("The descriptors:"), "{reasons}");
    assert!(reasons.contains("no usbmixer file"), "{reasons}");
    assert!(gathered.configuration.is_none());

    let none = facts(Err("no card".to_string()), &tree.0, &tree.0);
    assert_eq!(none.missing, ["The USB device: no card."]);
    let gone = facts(Ok(7), &tree.0.join("sys"), &tree.0.join("asound"));
    assert!(gone.missing[0].contains("usbbus is not there"), "{gone:?}");
}
