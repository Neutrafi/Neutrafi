use super::*;

const SERIAL_ID: &str = r"USB\VID_2708&PID_0008\A1B2C3D4";

#[test]
fn the_instance_id_gives_the_ids_and_only_a_real_serial() {
    assert_eq!(
        ids(SERIAL_ID),
        (Some(0x2708), Some(0x0008), Some("A1B2C3D4".to_string()))
    );
    // Windows made this last part up, so it is no serial number.
    assert_eq!(ids(r"USB\VID_2708&PID_0008\6&2a1b3c&0&4").2, None);
    assert_eq!(ids("nonsense"), (None, None, None));
}

#[test]
fn an_interface_is_not_the_device() {
    let interface = r"USB\VID_2708&PID_0008&MI_01\7&1&0&0001";
    assert!(is_usb_device(SERIAL_ID));
    assert!(!is_usb_device(interface));
    assert!(!is_usb_device(r"SWD\MMDEVAPI\{0.0.0.00000000}.{x}"));
    assert_eq!(interface_number(interface).as_deref(), Some("01"));
    assert_eq!(interface_number(SERIAL_ID), None);
}

#[test]
fn the_topology_device_id_holds_the_interface_path() {
    assert_eq!(
        interface_path(r"{2}.\\?\usb#vid_2708&pid_0008&mi_00#7&1#{guid}\global"),
        Some(r"\\?\usb#vid_2708&pid_0008&mi_00#7&1#{guid}\global")
    );
    assert_eq!(interface_path("{2}.hdaudio"), None);
}

#[test]
fn an_output_that_windows_does_not_know_is_said_to_be_missing() {
    let mut facts = Facts::default();
    with_enumerator(|enumerator| {
        gather(&mut facts, enumerator, "{0.0.0.00000000}.{no-such-output}");
        Ok(())
    })
    .expect("the enumerator");
    assert!(facts.missing[0].starts_with("The USB device:"), "{facts:?}");
    assert!(facts.configuration.is_none());
}
