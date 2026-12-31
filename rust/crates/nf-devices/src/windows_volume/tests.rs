use super::*;
use crate::midi_volume::lookup;

fn volume(level: f32, path: &str) -> DeviceVolume {
    DeviceVolume {
        level,
        writable: true,
        path: path.to_string(),
    }
}

#[test]
fn only_the_hardware_bit_is_hardware_and_a_failed_query_is_not() {
    assert_eq!(endpoint_path::<()>(Ok(0b111), 1), "hardware");
    assert_eq!(endpoint_path::<()>(Ok(0b110), 1), "system");
    assert_eq!(endpoint_path::<()>(Err(()), 1), "system");
}

#[test]
fn a_boost_or_a_coarse_control_is_said_in_words() {
    assert_eq!(caveat(Some(0.0), Some(64)), None);
    assert_eq!(caveat(Some(0.001), Some(3)), None);
    assert_eq!(caveat(None, None), None);
    let boost = caveat(Some(12.0), Some(64)).unwrap();
    assert!(boost.contains("12.0 dB louder"), "{boost}");
    let coarse = caveat(Some(0.0), Some(2)).unwrap();
    assert!(coarse.contains("fewer than three steps"), "{coarse}");
    let both = caveat(Some(6.0), Some(1)).unwrap();
    assert!(both.contains("louder") && both.contains("steps"), "{both}");
}

#[test]
fn the_midi_level_replaces_windows_volume_and_says_when_windows_lowers_too() {
    let windows = volume(0.4, "system");
    let own = volume(0.7, "midi");
    let (shown, reason) = with_midi(windows.clone(), Midi::Level(own.clone()));
    assert_eq!(shown, own);
    assert!(reason.unwrap().contains("to 40 %"));
    let (_, reason) = with_midi(volume(1.0, "system"), Midi::Level(own));
    assert_eq!(reason, None);
    let (shown, reason) = with_midi(windows.clone(), Midi::Blocked("It is busy.".to_string()));
    assert_eq!(shown, windows);
    assert_eq!(
        reason.unwrap(),
        "It is busy. Windows software volume works in its place."
    );
    assert_eq!(with_midi(windows.clone(), Midi::Absent), (windows, None));
}

#[test]
fn ids_come_from_the_usb_device_and_not_from_an_interface_of_it() {
    assert_eq!(
        usb_ids("USB\\VID_2A39&PID_3FD9\\23F7A1"),
        Some((0x2a39, 0x3fd9))
    );
    assert_eq!(
        usb_ids("usb\\vid_1397&pid_050c\\5&1"),
        Some((0x1397, 0x050c))
    );
    assert_eq!(usb_ids("USB\\VID_2A39&PID_3FD9&MI_00\\6&1&0&0000"), None);
    assert_eq!(usb_ids("USB\\ROOT_HUB30\\4&1"), None);
    assert_eq!(usb_ids("SWD\\MMDEVAPI\\{0.0.0.00000000}"), None);
}

#[test]
fn the_computer_and_an_empty_container_match_nothing() {
    let ucx2 = lookup(0x2a39, 0x3fd9).unwrap();
    // As Windows writes it.
    let computer = "00000000-0000-0000-FFFF-FFFFFFFFFFFF".replace('-', "");
    let computer = u128::from_str_radix(&computer, 16).unwrap();
    for container in [0, computer] {
        assert!(!external(container));
        assert!(table_device(container, &[(container, ucx2)]).is_none());
    }
    assert!(external(7));
}

#[test]
fn a_table_device_is_the_one_in_the_container_of_the_output() {
    let ucx2 = lookup(0x2a39, 0x3fd9).unwrap();
    let flow8 = lookup(0x1397, 0x050c).unwrap();
    let usb = [(7, ucx2), (8, flow8)];
    assert_eq!(table_device(8, &usb), Some(Ok(flow8)));
    assert_eq!(table_device(9, &usb), None);
    let two = table_device(7, &[(7, ucx2), (7, ucx2)]).unwrap();
    assert!(two.unwrap_err().contains("RME Fireface UCX II nothing"));
}

fn port(container: u128, id: u32, name: &str, is_input: bool) -> Port {
    Port {
        container,
        id,
        name: name.to_string(),
        is_input,
    }
}

#[test]
fn the_ports_of_the_container_are_counted_in_their_own_order() {
    let ucx2 = lookup(0x2a39, 0x3fd9).unwrap();
    let ports = [
        port(1, 0, "Microsoft GS Wavetable Synth", false),
        port(7, 3, "MIDIOUT2 (Fireface UCX II)", false),
        port(7, 1, "Fireface UCX II", false),
        port(7, 0, "Fireface UCX II", true),
        port(7, 2, "MIDIIN2 (Fireface UCX II)", true),
    ];
    // The second port of each direction, as in the table.
    assert_eq!(pick_ports(ucx2, 7, &ports), Some((3, Some(2))));
    assert_eq!(pick_ports(ucx2, 8, &ports), None);
    // One port only: the control port of the UCX II is not there.
    assert_eq!(pick_ports(ucx2, 1, &ports), None);
    let flow8 = lookup(0x1397, 0x050c).unwrap();
    assert_eq!(
        pick_ports(flow8, 7, &[port(7, 4, "FLOW 8", false)]),
        Some((4, None))
    );
}

#[test]
fn a_silent_ucx2_is_left_alone_for_a_while() {
    let second = Duration::from_secs(1);
    assert!(ask_again(None, false));
    assert!(ask_again(None, true));
    // A listing never asks twice.
    assert!(!ask_again(Some((second * 60, true)), false));
    assert!(!ask_again(Some((second * 60, false)), false));
    assert!(ask_again(Some((second, true)), true));
    assert!(!ask_again(Some((second, false)), true));
    assert!(ask_again(Some((RETRY_AFTER, false)), true));
}
