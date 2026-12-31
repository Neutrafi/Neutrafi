//! The unit chosen on real descriptors, and how its range and channels are
//! driven.

use super::real_descriptors::*;
use super::{uac, uac_control, MockTransport};
use crate::types::DeviceError;
use crate::usb_volume::{
    parse_topology, resolve, ControlRequest, Scale, Transport, UacNode, UnitKind, UsbVolumeControl,
};
use std::collections::BTreeMap;

/// The node chosen for a device that no family names.
fn chosen(records: &[&[u8]], streams: &[u8]) -> Option<UacNode> {
    let mut transport = uac(Some(-512), Some((-12800, 0)));
    let control = resolve(0x1234, 0x5678, &records.concat(), streams, &mut transport);
    control.as_ref().map(|_| uac_control(&control).clone())
}

fn unit_and_channels(records: &[&[u8]]) -> Option<(u8, Vec<u8>)> {
    chosen(records, &[]).map(|node| (node.entity, node.channels))
}

#[test]
fn spdif_and_headset_outputs_are_outputs() {
    assert_eq!(unit_and_channels(UAC1_SPDIF), Some((16, vec![1, 2])));
    assert_eq!(unit_and_channels(UAC1_HEADSET), Some((2, vec![0])));
}

#[test]
fn the_path_goes_through_processing_and_extension_units() {
    assert_eq!(unit_and_channels(UAC1_PROCESSING), Some((9, vec![1, 2])));
    // Read at the wrong byte, its type code (3) looks like three pins.
    let processing = parse_topology(&UAC1_PROCESSING.concat());
    let unit8 = processing.units.iter().find(|unit| unit.id == 8).unwrap();
    assert_eq!(unit8.sources, [7]);
    assert_eq!(unit_and_channels(UAC2_EVO4), Some((10, vec![1, 2, 3, 4])));
}

#[test]
fn a_monitor_mix_bus_is_not_the_volume_of_the_output() {
    let topology = parse_topology(&UAC2_ID14.concat());
    // Unit 12 has a volume and is on the path, so it is refused, not missed.
    assert!(topology.playback_path().contains(&12));
    let fu12 = topology.units.iter().find(|unit| unit.id == 12).unwrap();
    assert_eq!(fu12.kind, UnitKind::Feature);
    assert_eq!(fu12.channel_volumes, [1, 2, 3, 4]);
    assert!(topology.volume_units(&[]).is_empty());
    assert_eq!(unit_and_channels(UAC2_ID14), None);
}

#[test]
fn the_unit_follows_the_stream_and_its_audio_function() {
    let pick = |streams: &[u8]| {
        chosen(UAC1_TWO_OUTPUTS, streams).map(|node| (node.entity, node.interface))
    };
    // Interfaces 1 and 2 are the headset, interface 4 the speaker, which has
    // its own AudioControl interface, 3.
    assert_eq!(pick(&[1, 2]), Some((4, 0)));
    assert_eq!(pick(&[4]), Some((2, 3)));
    // Unknown stream: the first audio function.
    assert_eq!(pick(&[]), Some((4, 0)));
    assert_eq!(pick(&[9]), Some((4, 0)));
}

/// One function, stream 1 -> FU 10 -> speaker 20, stream 2 -> FU 11 ->
/// headphones 21; both also into the mixer before FU 12, which feeds neither.
fn two_streams() -> Vec<u8> {
    let records: [&[u8]; 9] = [
        &[9, 0x04, 0, 0, 0, 0x01, 0x01, 0x00, 0],
        &[12, 0x24, 0x02, 1, 0x01, 0x01, 0, 2, 3, 0, 0, 0],
        &[12, 0x24, 0x02, 2, 0x01, 0x01, 0, 2, 3, 0, 0, 0],
        &[9, 0x24, 0x06, 10, 1, 1, 0x02, 0, 0],
        &[9, 0x24, 0x06, 11, 2, 1, 0x02, 0, 0],
        &[9, 0x24, 0x03, 20, 0x01, 0x03, 0, 10, 0],
        &[9, 0x24, 0x03, 21, 0x02, 0x03, 0, 11, 0],
        &[9, 0x04, 1, 1, 1, 0x01, 0x02, 0x00, 0],
        &[7, 0x24, 0x01, 1, 0, 1, 0],
    ];
    let mut blob = records.concat();
    blob.extend([9, 0x04, 2, 1, 1, 0x01, 0x02, 0x00, 0]);
    blob.extend([7, 0x24, 0x01, 2, 0, 1, 0]);
    blob
}

#[test]
fn inside_one_function_the_stream_picks_its_own_unit() {
    let topology = parse_topology(&two_streams());
    let units = |streams: &[u8]| -> Vec<u8> {
        let found = topology.volume_units(streams);
        found.into_iter().map(|(id, _)| id).collect()
    };
    assert_eq!(units(&[1]), [10]);
    assert_eq!(units(&[2]), [11]);
    assert_eq!(units(&[]), [10, 11]);
}

#[test]
fn a_unit_over_more_outputs_beats_a_nearer_one() {
    // Stream -> FU 7 (master) -> FU 6 -> speaker; FU 7 -> headphones.
    let records: [&[u8]; 6] = [
        &[9, 0x04, 0, 0, 0, 0x01, 0x01, 0x00, 0],
        &[12, 0x24, 0x02, 1, 0x01, 0x01, 0, 2, 3, 0, 0, 0],
        &[9, 0x24, 0x06, 7, 1, 1, 0x02, 0, 0],
        &[9, 0x24, 0x06, 6, 7, 1, 0x02, 0, 0],
        &[9, 0x24, 0x03, 20, 0x01, 0x03, 0, 6, 0],
        &[9, 0x24, 0x03, 21, 0x02, 0x03, 0, 7, 0],
    ];
    let topology = parse_topology(&records.concat());
    let units: Vec<u8> = topology
        .volume_units(&[])
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(units, [7, 6]);
}

#[test]
fn a_read_only_volume_and_a_one_sided_pair_are_left_alone() {
    let blob = |unit: &[u8]| {
        let records: [&[u8]; 4] = [
            &[9, 0x04, 0, 0, 0, 0x01, 0x01, 0x20, 0],
            &[
                17, 0x24, 0x02, 1, 0x01, 0x01, 0, 9, 2, 3, 0, 0, 0, 0, 0, 0, 0,
            ],
            unit,
            &[12, 0x24, 0x03, 20, 0x01, 0x03, 0, 5, 9, 0, 0, 0],
        ];
        records.concat()
    };
    let feature = |master: u8, left: u8, right: u8| {
        [
            18, 0x24, 0x06, 5, 1, master, 0, 0, 0, left, 0, 0, 0, right, 0, 0, 0, 0,
        ]
    };
    let units = |unit: [u8; 18]| parse_topology(&blob(&unit)).volume_units(&[]);
    // 0b11 can be set, 0b01 can only be read.
    assert_eq!(units(feature(0x0C, 0, 0)), [(5, vec![0])]);
    assert!(units(feature(0x04, 0x04, 0x04)).is_empty());
    assert!(units(feature(0, 0x0C, 0)).is_empty());
}

#[test]
fn a_range_that_is_not_db_maps_the_slider_evenly_and_stays_inside() {
    for (min, max) in [(0, 50), (0, 4096), (-5 * 256, 0), (-127 * 256, -100 * 256)] {
        let mut transport = uac(Some(min), Some((min, max)));
        let mut control =
            resolve(0x1234, 0x5678, &UAC1_HEADSET.concat(), &[], &mut transport).unwrap();
        assert_eq!(
            uac_control(&Some(control.clone())).scale,
            Scale::Linear { min, max }
        );
        for (level, raw) in [(0.0, min), (0.5, min + (max - min) / 2), (1.0, max)] {
            let held = control.write(&mut transport, level).unwrap();
            assert_eq!(transport.state.cur, Some(raw), "{min}..{max} at {level}");
            assert_eq!(control.read(&mut transport).unwrap(), Some(held));
            assert!((held - level).abs() < 0.001);
        }
    }
}

#[test]
fn a_db_range_from_minus_infinity_starts_one_step_above_it() {
    let node = chosen_with_range((i16::MIN, 0));
    assert_eq!(
        node.scale,
        Scale::Decibel {
            min: i16::MIN + 1,
            max: 0
        }
    );
}

fn chosen_with_range(range: (i16, i16)) -> UacNode {
    let mut transport = uac(Some(-512), Some(range));
    let control = resolve(0x1234, 0x5678, &UAC1_HEADSET.concat(), &[], &mut transport);
    uac_control(&control).clone()
}

/// A device that keeps one value per channel.
struct Channels;

impl Channels {
    fn handler(
        values: &mut BTreeMap<u8, i16>,
        request: &ControlRequest,
        data: &mut [u8],
    ) -> Result<usize, DeviceError> {
        let channel = request.w_value as u8;
        if request.bm_request_type & 0x80 == 0 {
            values.insert(channel, i16::from_le_bytes([data[0], data[1]]));
        } else {
            data.copy_from_slice(&values[&channel].to_le_bytes());
        }
        Ok(2)
    }

    fn holding(values: &[i16]) -> MockTransport<BTreeMap<u8, i16>> {
        let state = (1..).zip(values.iter().copied()).collect();
        MockTransport::new(state, Self::handler)
    }
}

fn held(transport: &MockTransport<BTreeMap<u8, i16>>) -> Vec<i16> {
    transport.state.values().copied().collect()
}

fn channels(count: u8) -> UsbVolumeControl {
    UsbVolumeControl::Uac(UacNode {
        entity: 10,
        selector: 0x02,
        channels: (1..=count).collect(),
        interface: 0,
        uac2: true,
        scale: Scale::Decibel {
            min: -96 * 256,
            max: 0,
        },
        balance: Vec::new(),
    })
}

fn write(control: &mut UsbVolumeControl, transport: &mut dyn Transport, level: f32) -> f32 {
    control.write(transport, level).unwrap()
}

#[test]
fn every_channel_moves_by_the_same_db_and_the_balance_stays() {
    let mut transport = Channels::holding(&[-2560, -4096, -2560, -3072]);
    let mut control = channels(4);
    let level = control.read(&mut transport).unwrap().unwrap();
    // The level is the loudest channel's.
    write(&mut control, &mut transport, level);
    assert_eq!(held(&transport), [-2560, -4096, -2560, -3072]);
    write(&mut control, &mut transport, 1.0);
    assert_eq!(held(&transport), [0, -1536, 0, -512]);
}

#[test]
fn a_balance_survives_the_bottom_of_the_range() {
    let mut transport = Channels::holding(&[0, -1536]);
    let mut control = channels(2);
    write(&mut control, &mut transport, 0.0);
    assert_eq!(held(&transport), [-24576, -24576]);
    write(&mut control, &mut transport, 1.0);
    assert_eq!(held(&transport), [0, -1536]);
    // Changed elsewhere: the new balance counts.
    transport.state.insert(2, -256);
    write(&mut control, &mut transport, 1.0);
    assert_eq!(held(&transport), [0, -256]);
}
