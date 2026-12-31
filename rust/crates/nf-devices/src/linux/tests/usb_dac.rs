//! DACs with their maker's own volume: a Moondrop Dawn Pro over usbfs, and a
//! SnowSky Melody over hidraw.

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

/// A Melody: `register` is its level of 60.
pub(super) struct FakeHid(pub(super) Arc<Mutex<Bus>>);

impl HidHandle for FakeHid {
    fn send(&mut self, report: &[u8]) -> io::Result<()> {
        let mut bus = self.0.lock().unwrap();
        if report[0] == 0 {
            bus.hid_sent.push(report.to_vec());
            return Ok(());
        }
        assert_eq!((report[0], report.len()), (7, 64));
        if report[1..3] == [0xBB, 0x0B] {
            // Another report id, even one that looks like an answer, is not it.
            bus.hid_waiting
                .push_back(vec![2, 0xBB, 0x0B, 0, 0, 0x02, 1, 60, 0, 0xEE]);
            let mut reply = vec![7, 0xBB, 0x0B, 0, 0, 0x02, 1, bus.register, 0, 0xEE];
            reply.resize(64, 0);
            bus.hid_waiting.push_back(reply);
        } else {
            bus.register = report[7];
        }
        Ok(())
    }

    fn receive(&mut self, data: &mut [u8], _: Duration) -> io::Result<usize> {
        let Some(report) = self.0.lock().unwrap().hid_waiting.pop_front() else {
            return Ok(0);
        };
        data[..report.len()].copy_from_slice(&report);
        Ok(report.len())
    }

    fn feature(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The rig with a Melody, and its hidraw node when `node`.
fn melody(node: bool) -> Rig {
    let rig = dawn(None);
    let device = rig.device();
    write(&device, "idVendor", "2972\n");
    write(&device, "idProduct", "0126\n");
    if node {
        let hid = device.join("1-3.4:1.3/0003:2972:0126.0001");
        // Output report 7.
        write(&hid, "report_descriptor", [0x85, 0x07, 0x91, 0x02]);
        let class = rig.root.join("sys/class/hidraw/hidraw0");
        std::fs::create_dir_all(&class).unwrap();
        std::os::unix::fs::symlink(&hid, class.join("device")).unwrap();
    }
    rig.usb.0.lock().unwrap().register = 30;
    rig
}

#[test]
fn a_hid_dac_is_read_and_set_over_its_hidraw_node() {
    let rig = melody(true);
    let volume = rig.volume(SPEAKERS);
    assert_eq!((volume.path.as_str(), volume.level), ("usb", 0.5));
    rig.later();
    assert_eq!(rig.backend.set_volume(SPEAKERS, 1.0).unwrap().level, 1.0);
    let bus = rig.usb.0.lock().unwrap();
    assert_eq!(bus.register, 60);
    assert!(bus.hid_opened.iter().all(|name| name == "hidraw0"));
    assert!(bus.opened.is_empty(), "usbfs is not opened");
}

#[test]
fn a_hid_dac_that_cannot_be_opened_keeps_the_sound_server_volume() {
    for (node, code, words) in [
        (true, Some(13), "Install the udev rule"),
        (false, None, "no free USB interface"),
    ] {
        let rig = melody(node);
        rig.usb.0.lock().unwrap().open_error = code;
        assert_eq!(rig.volume(SPEAKERS).path, "hardware");
        rig.later();
        assert!(rig.reason().unwrap().contains(words));
        assert_eq!(rig.usb.0.lock().unwrap().register, 30);
    }
}

/// The rig with a Topping E2x2 and the hidraw node of its HID interface.
fn e2x2() -> Rig {
    let rig = melody(false);
    let device = rig.device();
    write(&device, "idVendor", "152a\n");
    write(&device, "idProduct", "8756\n");
    let hid = device.join("1-3.4:1.3/0003:152A:8756.0001");
    write(&hid, "report_descriptor", [0x91, 0x02]);
    let class = rig.root.join("sys/class/hidraw/hidraw0");
    std::fs::create_dir_all(&class).unwrap();
    std::os::unix::fs::symlink(&hid, class.join("device")).unwrap();
    rig
}

#[test]
fn a_topping_e2x2_without_its_driver_is_set_over_hidraw() {
    let rig = e2x2();
    let volume = rig.volume(SPEAKERS);
    assert_eq!((volume.path.as_str(), volume.level), ("usb", 0.0));
    assert!(!rig.backend.volume_known(SPEAKERS, &volume));
    assert!(rig.usb.0.lock().unwrap().hid_opened.is_empty());
    rig.later();
    rig.backend.set_volume(SPEAKERS, 1.0).unwrap();
    assert_eq!(rig.usb.0.lock().unwrap().hid_sent.len(), 2, "both sides");
}

#[test]
fn a_topping_e2x2_with_its_driver_is_left_to_the_kernel_control() {
    let rig = e2x2();
    super::super::alsa_tests::topping_driver(&rig.device());
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    let bus = rig.usb.0.lock().unwrap();
    assert!(bus.hid_opened.is_empty() && bus.hid_sent.is_empty());
}
