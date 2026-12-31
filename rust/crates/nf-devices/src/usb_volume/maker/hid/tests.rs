use super::*;
use crate::usb_volume::maker::UNREADABLE;
use crate::usb_volume::{ControlRequest, ControlSession, UsbVolumeControl};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Fiio,
    Fosi,
    MiniDsp,
}

/// A DAC that holds its register and answers as the sources describe.
struct Dac {
    kind: Kind,
    volume: u8,
    maximum: u8,
    /// Reports it sends by itself before its answer.
    noise: Vec<Vec<u8>>,
    /// It never answers.
    mute: bool,
    /// Every report sent, as (report id, bytes).
    sent: Vec<(u8, Vec<u8>)>,
    pending: VecDeque<Vec<u8>>,
    mailbox: Vec<u8>,
}

fn dac(kind: Kind, volume: u8, maximum: u8) -> Dac {
    Dac {
        kind,
        volume,
        maximum,
        noise: Vec::new(),
        mute: false,
        sent: Vec::new(),
        pending: VecDeque::new(),
        mailbox: vec![0; 63],
    }
}

impl Dac {
    /// The frames that change the volume.
    fn writes(&self) -> Vec<Vec<u8>> {
        let write = |data: &[u8]| match self.kind {
            Kind::Fiio => data[..2] == FIIO_SET,
            Kind::Fosi => data[1] == FOSI_SET,
            Kind::MiniDsp => data[1] == 0x42,
        };
        self.sent
            .iter()
            .filter(|(_, data)| write(data))
            .map(|(_, data)| data.clone())
            .collect()
    }
}

impl Transport for Dac {
    fn control(&mut self, _: ControlRequest, _: &mut [u8]) -> Result<usize, DeviceError> {
        panic!("a HID model takes no control transfer");
    }

    fn sleep(&mut self, _: Duration) {}

    fn hid_send(&mut self, report: u8, data: &[u8]) -> Result<(), DeviceError> {
        self.sent.push((report, data.to_vec()));
        self.pending = self.noise.clone().into();
        match self.kind {
            Kind::Fiio if data[..2] == FIIO_GET => {
                let value = if data[4] == FIIO_MAXIMUM {
                    self.maximum
                } else {
                    self.volume
                };
                let mut reply = vec![0xBB, 0x0B, 0, 9, data[4], 1, value, 0x55, 0xEE];
                // Stale bytes follow the frame.
                reply.resize(data.len(), 0x77);
                self.pending.push_back(reply);
            }
            Kind::Fiio => self.volume = data[6],
            Kind::Fosi if data[1] == FOSI_GET => {
                self.mailbox[..3].copy_from_slice(&[FOSI_MAGIC, FOSI_GET, self.volume]);
            }
            Kind::Fosi => self.volume = data[2],
            Kind::MiniDsp if data[1] == 0x05 => {
                let mut reply = vec![0x05, 0x05, 0xFF, 0xDA, self.volume];
                reply.resize(64, 0xFF);
                self.pending.push_back(reply);
            }
            Kind::MiniDsp => self.volume = data[2],
        }
        if self.mute {
            self.pending.clear();
            self.mailbox.fill(0);
        }
        Ok(())
    }

    fn hid_receive(&mut self, _: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        let Some(reply) = self.pending.pop_front() else {
            return Ok(0);
        };
        data[..reply.len()].copy_from_slice(&reply);
        Ok(reply.len())
    }

    fn hid_feature(&mut self, _: u8, data: &mut [u8]) -> Result<usize, DeviceError> {
        data.copy_from_slice(&self.mailbox);
        Ok(data.len())
    }
}

fn session(protocol: Protocol) -> ControlSession {
    ControlSession::new(UsbVolumeControl::Maker(protocol))
}

fn starts(frame: &[u8], bytes: &[u8]) {
    assert_eq!(&frame[..bytes.len()], bytes);
}

#[test]
fn fiio_frames_match_the_sources() {
    let mut unit = dac(Kind::Fiio, 30, 60);
    assert_eq!(session(SNOWSKY).level(&mut unit).unwrap(), 0.5);
    assert_eq!(unit.sent[0].0, 7);
    assert_eq!(unit.sent[0].1.len(), 63);
    starts(&unit.sent[0].1, &[0xBB, 0x0B, 0, 0, 0x02, 0, 0x1E, 0xEE, 0]);
    session(SNOWSKY).set_level(&mut unit, 59.0 / 60.0).unwrap();
    starts(
        &unit.writes()[0],
        &[0xAA, 0x0A, 0, 0, 0x02, 1, 0x3B, 0x29, 0xEE, 0],
    );

    let mut unit = dac(Kind::Fiio, 30, 60);
    session(JA11).level(&mut unit).unwrap();
    assert_eq!((unit.sent[0].0, unit.sent[0].1.len()), (2, 20));
}

#[test]
fn a_ka15_is_asked_for_its_maximum_before_anything_else() {
    let mut unit = dac(Kind::Fiio, 60, 120);
    assert_eq!(session(KA15).set_level(&mut unit, 1.0).unwrap(), 1.0);
    assert_eq!(unit.sent[0].1[4], FIIO_MAXIMUM);
    assert_eq!(unit.volume, 120);

    // A limit set on the unit is its full level.
    let mut unit = dac(Kind::Fiio, 20, 40);
    session(KA15).set_level(&mut unit, 1.0).unwrap();
    assert_eq!(unit.volume, 40);

    // No maximum, or one that makes no sense, writes nothing.
    for maximum in [0, 121] {
        let mut unit = dac(Kind::Fiio, 0, maximum);
        assert!(session(KA15).set_level(&mut unit, 0.5).is_err());
        assert!(unit.writes().is_empty());
    }
}

#[test]
fn fosi_reads_from_the_feature_report_and_keeps_each_scale() {
    let mut unit = dac(Kind::Fosi, 30, 0);
    assert_eq!(session(DS3).level(&mut unit).unwrap(), 0.5);
    assert_eq!((unit.sent[0].0, unit.sent[0].1.len()), (1, 63));
    session(DS3).set_level(&mut unit, 0.5).unwrap();
    starts(&unit.writes()[0], &[0x77, 0x93, 0x1E, 0]);
    session(C1).set_level(&mut unit, 1.0).unwrap();
    assert_eq!(unit.volume, 67);
}

#[test]
fn minidsp_frames_match_the_sources() {
    let mut unit = dac(Kind::MiniDsp, 0x28, 0);
    let level = session(MINIDSP).level(&mut unit).unwrap();
    assert_eq!(level, db_to_level(-20.0, -127.0));
    assert_eq!(unit.sent[0].0, 0);
    starts(&unit.sent[0].1, &[0x05, 0x05, 0xFF, 0xDA, 0x01, 0xE4, 0xFF]);
    session(MINIDSP).set_level(&mut unit, level).unwrap();
    starts(&unit.writes()[0], &[0x03, 0x42, 0x28, 0x6D, 0xFF]);
}

#[test]
fn other_reports_are_read_past() {
    let mut unit = dac(Kind::Fiio, 30, 60);
    // An empty report, and the answer to another command.
    unit.noise = vec![vec![0; 63], {
        let mut other = vec![0xBB, 0x0B, 0, 0, 0x16, 1, 0, 0, 0xEE];
        other.resize(63, 0);
        other
    }];
    assert_eq!(session(SNOWSKY).level(&mut unit).unwrap(), 0.5);
}

#[test]
fn a_level_that_cannot_be_read_writes_nothing() {
    for (protocol, kind) in [
        (KA15, Kind::Fiio),
        (SNOWSKY, Kind::Fiio),
        (DS3, Kind::Fosi),
        (MINIDSP, Kind::MiniDsp),
    ] {
        let mut silent = dac(kind, 10, 60);
        silent.mute = true;
        // Past the top of the scale.
        let beyond = dac(kind, 0xFF, 60);
        for mut unit in [silent, beyond] {
            let error = session(protocol).set_level(&mut unit, 0.5).unwrap_err();
            assert!(matches!(&error, DeviceError::Unsupported(text) if text == UNREADABLE));
            assert!(unit.writes().is_empty());
        }
    }
}

#[test]
fn a_level_that_is_not_a_number_is_the_quietest_one() {
    for (protocol, kind, quietest) in [
        (SNOWSKY, Kind::Fiio, 0),
        (DS3, Kind::Fosi, 0),
        (MINIDSP, Kind::MiniDsp, 0xFE),
    ] {
        for level in [f32::NAN, 0.0, -1.0] {
            let mut unit = dac(kind, 30, 60);
            protocol.write(&mut unit, level).unwrap();
            assert_eq!(unit.volume, quietest);
        }
    }
}

/// Keeps what an E2x2 is sent; it says nothing back.
#[derive(Default)]
struct Fader(Vec<(u8, Vec<u8>)>);

impl Transport for Fader {
    fn control(&mut self, _: ControlRequest, _: &mut [u8]) -> Result<usize, DeviceError> {
        panic!("an E2x2 takes no control transfer");
    }

    fn sleep(&mut self, _: Duration) {}

    fn hid_send(&mut self, report: u8, data: &[u8]) -> Result<(), DeviceError> {
        self.0.push((report, data.to_vec()));
        Ok(())
    }
}

#[test]
fn an_e2x2_is_unknown_until_it_is_set_and_gets_the_drivers_frames() {
    let mut session = ControlSession::new(UsbVolumeControl::Maker(TOPPING_E2X2));
    let mut fader = Fader::default();
    assert_eq!(session.level(&mut fader).unwrap(), 0.0);
    assert!(!session.knows_level());
    assert!(fader.0.is_empty(), "there is nothing to ask");

    let minus_10_db = db_to_level(-10.0, TOPPING_MIN_DB);
    session.set_level(&mut fader, minus_10_db).unwrap();
    assert!(session.knows_level());
    assert_eq!(session.level(&mut fader).unwrap(), minus_10_db);
    let frame = |target, last: [u8; 2]| {
        let mut bytes = vec![
            0x22, 0x33, 0x20, 0x01, 0x01, target, 0x03, 0x00, 0xA1, 0xE8, 0x9B,
        ];
        bytes.extend_from_slice(&last);
        bytes.extend_from_slice(&[0x66, 0x77]);
        (0, bytes)
    };
    assert_eq!(
        fader.0,
        [frame(0x31, [0x55, 0x5C]), frame(0x32, [0x66, 0x5C])]
    );
}

#[test]
fn an_e2x2_never_goes_above_0_db_and_is_off_at_0() {
    assert_eq!(topping_gain(1.0).0, 1 << 25);
    assert_eq!(topping_gain(2.0).0, 1 << 25);
    assert_eq!(topping_gain(0.0), (0, 0.0));
    assert_eq!(
        topping_frame(0x31, 1 << 25),
        [0x22, 0x33, 0x20, 0x01, 0x01, 0x31, 0x03, 0x02, 0, 0, 0, 0xA4, 0x03, 0x66, 0x77]
    );
    let mut last = 0;
    for step in 0..=100 {
        let gain = topping_gain(step as f32 / 100.0).0;
        assert!(gain >= last && gain <= 1 << 25);
        last = gain;
    }
}
