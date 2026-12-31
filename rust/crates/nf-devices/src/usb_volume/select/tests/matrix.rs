//! Every device that is driven has a row in the support matrix.

use super::super::scarlett2;
use super::*;
use crate::midi_volume;
use crate::mixer::support;
use crate::usb_volume::maker_ids;

/// The MIDI devices that macOS and Windows drive too.
fn elsewhere() -> impl Iterator<Item = &'static midi_volume::MidiDevice> {
    let linux_only = midi_volume::Protocol::SteinbergUr824;
    let devices = midi_volume::DEVICES.iter();
    devices.filter(move |device| device.protocol != linux_only)
}

#[test]
fn the_matrix_lists_every_device_that_macos_drives() {
    let focusrite = scarlett2::MODELS
        .iter()
        .map(|model| (FOCUSRITE, model.product_id));
    let midi = elsewhere().map(|device| (device.vendor_id, device.product_id));
    let families = MODELS
        .iter()
        .map(|model| (model.vendor_id, model.product_id));
    for (vendor, product) in families.chain(focusrite).chain(midi) {
        assert!(
            support::lists(vendor, product, "macos", "Output volume"),
            "{vendor:04x}:{product:04x} is not in supported-interfaces.json"
        );
    }
}

#[test]
fn the_matrix_lists_every_device_that_windows_drives() {
    for device in elsewhere() {
        assert!(
            support::lists(
                device.vendor_id,
                device.product_id,
                "windows",
                "Output volume"
            ),
            "{} is not in supported-interfaces.json",
            device.name
        );
    }
}

#[test]
fn the_matrix_says_where_each_dac_is_driven() {
    for (vendor, product, over_hid, _) in maker_ids() {
        for system in ["linux", "macos", "windows"] {
            assert_eq!(
                support::lists(vendor, product, system, "Output volume"),
                over_hid || system != "windows",
                "{vendor:04x}:{product:04x} on {system}"
            );
        }
    }
}
