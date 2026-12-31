use super::register::{DAWN, KA5, MOONRIVER};
use super::*;
use crate::usb_volume::tests::{dac_descriptor, uac1_descriptor, MockTransport};
use crate::usb_volume::{ControlRequest, ControlSession};

/// A DAC of one of the register models: it holds the register and answers a
/// volume read the way the sources describe.
#[derive(Default)]
struct Dac {
    register: u8,
    /// Bytes 0..3 of its reply.
    header: [u8; 3],
    /// It answers with no bytes at all.
    mute: bool,
}

fn answer(dac: &mut Dac, request: &ControlRequest, data: &mut [u8]) -> Result<usize, DeviceError> {
    assert_eq!((request.w_value, request.w_index), (0, 0x09A0));
    match (request.bm_request_type, request.b_request) {
        (0x43, 0xA0) => {
            if data[2] == 0x04 {
                dac.register = data[3];
            }
            Ok(data.len())
        }
        (0xC3, 0xA1) => {
            if dac.mute {
                return Ok(0);
            }
            data.fill(0);
            data[..3].copy_from_slice(&dac.header);
            data[4] = dac.register;
            Ok(data.len())
        }
        other => panic!("request {other:?}"),
    }
}

fn moondrop(register: u8) -> MockTransport<Dac> {
    let dac = Dac {
        register,
        header: [0xA0, 0xA5, 0xA2],
        mute: false,
    };
    MockTransport::new(dac, answer)
}

fn session(protocol: Protocol) -> ControlSession {
    ControlSession::new(UsbVolumeControl::Maker(protocol))
}

/// The data of every volume write.
fn volume_writes(dac: &MockTransport<Dac>) -> Vec<Vec<u8>> {
    let mut writes = dac.writes();
    writes.retain(|(_, data)| data[2] == 0x04);
    writes.into_iter().map(|(_, data)| data).collect()
}

#[test]
fn dawn_reads_and_writes_the_bytes_of_the_sources() {
    let mut dac = moondrop(0x28);
    let mut session = session(DAWN);
    let level = session.level(&mut dac).unwrap();
    assert_eq!(level, 40.0 / 60.0);
    assert_eq!(dac.requests[0].bm_request_type, 0x43);
    assert_eq!(dac.payloads[0], [0xC0, 0xA5, 0xA2, 0, 0, 0, 0]);
    assert_eq!(dac.requests[1].bm_request_type, 0xC3);
    // A gap before every transfer, as the maker's app leaves it.
    assert_eq!(dac.sleeps.len(), 2);

    session.set_level(&mut dac, 1.0).unwrap();
    session.set_level(&mut dac, 0.0).unwrap();
    assert_eq!(
        volume_writes(&dac),
        [
            [0xC0, 0xA5, 0x04, 0x00, 0, 0, 0],
            [0xC0, 0xA5, 0x04, 0xFF, 0, 0, 0]
        ]
    );
}

#[test]
fn ka5_and_moonriver_use_their_own_prefix_and_table() {
    let mut dac = moondrop(20);
    dac.state.header = [0xA7, 0, 0];
    assert_eq!(session(KA5).level(&mut dac).unwrap(), 40.0 / 60.0);
    session(KA5).set_level(&mut dac, 40.0 / 60.0).unwrap();
    assert_eq!(volume_writes(&dac), [[0xC7, 0xA5, 0x04, 20, 0, 0, 0]]);

    let mut dac = moondrop(20);
    session(MOONRIVER).set_level(&mut dac, 0.8).unwrap();
    assert_eq!(volume_writes(&dac), [[0xC0, 0xA5, 0x04, 0x14, 0, 0, 0]]);
    assert_eq!(session(MOONRIVER).level(&mut dac).unwrap(), 0.8);
}

#[test]
fn a_level_that_cannot_be_read_writes_nothing() {
    let zeroed = Dac::default();
    let silent = Dac {
        mute: true,
        ..Dac::default()
    };
    // A value the table does not hold: 0x71 lies between two steps.
    let unknown = Dac {
        register: 0x71,
        header: [0xA0, 0xA5, 0xA2],
        mute: false,
    };
    // The reply to another command, with a zero where the volume would be.
    let stale = Dac {
        register: 0,
        header: [0xA0, 0xA5, 0xA3],
        mute: false,
    };
    for state in [zeroed, silent, unknown, stale] {
        let mut dac = MockTransport::new(state, answer);
        let error = session(DAWN).set_level(&mut dac, 0.5).unwrap_err();
        assert!(matches!(&error, DeviceError::Unsupported(text) if text == UNREADABLE));
        assert!(volume_writes(&dac).is_empty());
    }
    let mut dac = MockTransport::new(Dac::default(), answer);
    assert!(session(KA5).set_level(&mut dac, 0.5).is_err());
    assert!(volume_writes(&dac).is_empty());
}

#[test]
fn a_zeroed_or_missing_level_never_becomes_full_level() {
    for protocol in [DAWN, MOONRIVER, KA5] {
        let mut dac = moondrop(0x28);
        // The encoder itself: nothing and not-a-number are the quietest step.
        protocol.write(&mut dac, 0.0).unwrap();
        protocol.write(&mut dac, f32::NAN).unwrap();
        let written = volume_writes(&dac);
        let quietest = if protocol == MOONRIVER { 100 } else { 0xFF };
        assert_eq!(written[0][3], quietest);
        assert_eq!(written[1][3], quietest);
    }
}

#[test]
fn a_standard_volume_on_the_output_path_wins() {
    let ids = (0x2fc6, 0xf06a);
    let control = |descriptor: &[u8]| maker_control(ids.0, ids.1, "", descriptor);
    assert!(control(&dac_descriptor(None)).is_some());
    // A Feature Unit that only mutes sets no volume.
    assert!(control(&dac_descriptor(Some([0x01, 0x00]))).is_some());
    assert!(control(&dac_descriptor(Some([0x02, 0x00]))).is_none());
    assert!(control(&dac_descriptor(Some([0x00, 0x02]))).is_none());
    assert!(control(&uac1_descriptor()).is_none());
    // A descriptor that shows no playback path proves nothing.
    assert!(control(&[]).is_none());
    assert!(control(&dac_descriptor(None)[..20]).is_none());
    // Only the listed models.
    assert!(maker_control(0x2fc6, 0xf0ff, "", &dac_descriptor(None)).is_none());
}

#[test]
fn a_shared_id_needs_its_product_name() {
    let control = |name| maker_control(0x152a, 0x27c1, name, &dac_descriptor(None));
    assert!(control("Fosi Audio C1").is_some());
    assert!(control("Fosi StepSense C1").is_some());
    assert!(control("Another DAC").is_none());
    assert!(!is_maker_model(0x152a, 0x889b, ""));
}

#[test]
fn the_tables_run_from_the_quietest_value_to_full_level() {
    for protocol in [DAWN, MOONRIVER, KA5] {
        let mut dac = moondrop(0);
        protocol.write(&mut dac, 1.0).unwrap();
        assert_eq!(dac.state.register, 0, "full level is 0");
    }
}

#[test]
fn a_model_without_a_descriptor_says_whether_hid_reaches_it() {
    let over_hid = |vendor, product| listed_control(vendor, product, "").map(|(_, hid)| hid);
    assert_eq!(over_hid(0x2972, 0x0104), Some(true));
    assert_eq!(over_hid(0x2fc6, 0xf06a), Some(false));
    assert_eq!(over_hid(0x2708, 0x0008), None);
}
