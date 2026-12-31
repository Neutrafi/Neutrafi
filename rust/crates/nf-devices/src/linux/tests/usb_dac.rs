//! A DAC whose volume is its maker's register: a Moondrop Dawn Pro.

use super::*;
use crate::usb_volume::tests::dac_descriptor;
use crate::usb_volume::UNREADABLE;

/// The rig with a Dawn Pro, which has one sink and no free interface.
fn dawn(controls: Option<[u8; 2]>) -> Rig {
    let rig = Rig::new();
    let device = rig.device();
    write(&device, "idVendor", "2fc6\n");
    write(&device, "idProduct", "f06a\n");
    let mut descriptors = vec![18, 0x01];
    descriptors.resize(18, 0);
    descriptors.extend(dac_descriptor(controls));
    write(&device, "descriptors", descriptors);
    std::fs::remove_dir_all(device.join("1-3.4:1.4")).unwrap();
    let mut bus = rig.usb.0.lock().unwrap();
    bus.register = 0x28;
    bus.reply = [0xA0, 0xA5, 0xA2];
    drop(bus);
    rig
}

#[test]
fn a_maker_register_is_read_and_set_without_a_claim() {
    let rig = dawn(None);
    let volume = rig.volume(SPEAKERS);
    assert_eq!((volume.path.as_str(), volume.level), ("usb", 40.0 / 60.0));
    rig.later();
    assert_eq!(rig.backend.set_volume(SPEAKERS, 1.0).unwrap().level, 1.0);
    let bus = rig.usb.0.lock().unwrap();
    assert_eq!(bus.register, 0, "full level");
    assert!(bus.claimed.is_empty(), "vendor requests need no claim");
    assert_eq!(bus.closed, bus.opened.len());
}

#[test]
fn an_unusable_answer_writes_nothing_and_leaves_the_sound_server_volume() {
    let rig = dawn(None);
    rig.usb.0.lock().unwrap().reply = [0; 3];
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    rig.later();
    assert_eq!(rig.reason().as_deref(), Some(UNREADABLE));
    rig.later();
    rig.pactl
        .ok(&format!("set-sink-volume {SPEAKERS} 32768 32768"), "");
    rig.backend.set_volume(SPEAKERS, 0.5).unwrap();
    let bus = rig.usb.0.lock().unwrap();
    assert_eq!(bus.register, 0x28, "nothing was written");
}

#[test]
fn a_dac_with_a_standard_volume_is_left_to_the_sound_server() {
    let rig = dawn(Some([0x03, 0x00]));
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert_eq!((rig.opens(), rig.transfers()), (0, 0));
    assert_eq!(rig.reason(), None);
}
