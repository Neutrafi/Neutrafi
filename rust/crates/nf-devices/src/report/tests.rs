use super::*;
use crate::fake::{sample_output, FakeBackend};

fn usb_output() -> AudioDevice {
    let mut device = sample_output("usb-dac", "USB DAC");
    device.transport = Transport::Usb;
    device
}

fn header() -> ReportHeader<'static> {
    ReportHeader {
        version: "0.1.0",
        system: "Linux Arch Linux, x86_64",
        date: "2026-12-31T10:00:00Z",
    }
}

fn report(facts: Facts) -> String {
    render(
        facts,
        &usb_output(),
        Ok(OutputFormat::unreported(2)),
        &header(),
    )
    .text
}

#[test]
fn nothing_read_is_said_and_never_left_empty() {
    let text = report(Facts {
        sections: vec![("ALSA mixer", String::new())],
        missing: vec!["The USB device: it is gone.".to_string()],
        ..Facts::default()
    });
    assert!(text.contains("- Vendor and product id: not read"), "{text}");
    assert!(text.contains("- bcdDevice: not read"), "{text}");
    assert!(
        text.contains("## USB configuration descriptor\n\nNot read."),
        "{text}"
    );
    assert!(
        text.contains("## ALSA mixer\n\nThe system gave nothing here."),
        "{text}"
    );
    assert!(text.contains("- The USB device: it is gone."), "{text}");
    assert!(
        !text.contains("Nothing: every part above was read."),
        "{text}"
    );
    assert!(report(Facts::default()).contains("Nothing: every part above was read."));
}

#[test]
fn the_serial_number_is_taken_out_wherever_it_hides() {
    let serial = "ab12 CD34".to_string();
    let wide: Vec<u8> = serial.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut configuration = vec![2 + wide.len() as u8, 0x41];
    configuration.extend(&wide);
    let text = report(Facts {
        product: Some("DAC AB12 cd34".to_string()),
        serials: vec![serial],
        configuration: Some(configuration),
        sections: vec![("ALSA streams", "usb-DAC_ab12_CD34-00 x".to_string())],
        missing: vec!["card of ab12 CD34x".to_string()],
        ..Facts::default()
    });
    let lower = text.to_ascii_lowercase();
    assert!(!lower.contains("ab12"), "{text}");
    assert!(text.contains("usb-DAC_<serial>-00"), "{text}");
    assert!(text.contains("- Product name: DAC <serial>"), "{text}");
    // UTF-16 "ab" would read 61006200.
    assert!(!text.contains("61006200"), "{text}");
    assert!(text.contains("they held the serial number"), "{text}");
}

#[test]
fn a_device_whose_serial_number_is_the_word_serial_gets_its_report() {
    let serials = vec!["Serial".to_string()];
    assert_eq!(
        without("DAC serial, SERIAL", &serials),
        "DAC <serial>, <serial>"
    );
}

#[test]
fn a_serial_too_short_to_name_anyone_stays() {
    let text = report(Facts {
        serials: vec!["1".to_string(), "000".to_string()],
        ..Facts::default()
    });
    assert!(!text.contains("<serial>"), "{text}");
}

#[test]
fn raw_bytes_are_unbroken_hex_and_device_strings_stay_on_one_line() {
    assert_eq!(hex(&[0x09, 0x04, 0xed]), "0904ed\n");
    let text = report(Facts {
        product: Some("DAC\n## Forged".to_string()),
        ..Facts::default()
    });
    assert!(!text.contains("\n## Forged"), "{text}");
}

#[test]
fn what_neutrafi_shows_is_in_the_file() {
    let mut device = usb_output();
    device.volume = None;
    device.sample_rate_reason = Some("the sound server fixes it".to_string());
    device.volume_reason = Some("another app holds the control".to_string());
    let format = OutputFormat {
        bit_depth: Some(24),
        available_bit_depths: vec![16, 24],
        read_only_reason: Some("another app holds it".to_string()),
        ..OutputFormat::unreported(2)
    };
    let text = render(Facts::default(), &device, Ok(format), &header()).text;
    for line in [
        "- Volume: none, the system reports no volume control for this device",
        "- Why the sample rate is fixed: the sound server fixes it",
        "- Note on the volume: another app holds the control",
        "- Bit depth: 24 bit",
        "- Bit depths offered: [16, 24]",
        "- Why the format is fixed: another app holds it",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
}

#[test]
fn only_a_usb_output_gets_a_report() {
    let mut speakers = usb_output();
    speakers.uid = "speakers".to_string();
    speakers.transport = Transport::BuiltIn;
    let backend = FakeBackend::with_devices(vec![speakers]);
    let refused = device_report(&backend, "speakers", &header());
    assert!(matches!(refused, Err(DeviceError::Unsupported(_))));
    let unknown = device_report(&backend, "no-such-output", &header());
    assert!(matches!(unknown, Err(DeviceError::NotFound(_))));
}
