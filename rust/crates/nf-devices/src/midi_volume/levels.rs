//! What is known of the level of each MIDI device, shared by the platforms'
//! transports.

use super::{
    adi2_line_out, db_to_level, ucx2_level, ucx2_registers, Protocol, SysexAssembler, ADI2_MIN_DB,
    UCX2_LINE_OUT_1,
};
use crate::types::DeviceVolume;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Questions about one device that are closer together than this get the last
/// answer, as with the other USB controls.
const READ_GAP: Duration = Duration::from_millis(200);
/// How long a device that did not answer is left alone.
pub const RETRY_AFTER: Duration = Duration::from_secs(10);

/// Whether to ask a device for its level again. `last` is how long ago it was
/// asked and whether it answered. `fresh` is a read of this one output: the
/// knob on the device may have moved. A listing asks only once.
pub fn ask_again(last: Option<(Duration, bool)>, fresh: bool) -> bool {
    match last {
        None => true,
        Some((ago, answered)) => fresh && ago >= if answered { READ_GAP } else { RETRY_AFTER },
    }
}

/// When each device was last asked, and whether it answered.
static ASKED: LazyLock<Mutex<HashMap<String, (Instant, bool)>>> = LazyLock::new(Default::default);

/// [`ask_again`] for the device `uid`.
pub fn may_ask(uid: &str, fresh: bool) -> bool {
    let last = ASKED
        .lock()
        .ok()
        .and_then(|asked| asked.get(uid).copied())
        .map(|(at, answered)| (at.elapsed(), answered));
    ask_again(last, fresh)
}

/// Keeps what came of a question. With no answer the level is unknown again:
/// the device may have been replaced or had its MIDI control switched off.
pub fn asked(uid: &str, answer: Option<f32>) {
    match answer {
        Some(level) => store(uid, level),
        None => forget(uid),
    }
    if let Ok(mut asked) = ASKED.lock() {
        asked.insert(uid.to_string(), (Instant::now(), answer.is_some()));
    }
}

/// Last known level per audio UID: what was last written, or what the device
/// reported. Absent means unknown and reads as 0.0, never unity, so the
/// first relative change can only produce a quiet level.
static LEVELS: LazyLock<Mutex<HashMap<String, f32>>> = LazyLock::new(Default::default);

/// The volume to show for a MIDI device.
pub fn reported(uid: &str) -> DeviceVolume {
    DeviceVolume {
        level: LEVELS
            .lock()
            .ok()
            .and_then(|levels| levels.get(uid).copied())
            .unwrap_or(0.0),
        writable: true,
        path: "midi".to_string(),
    }
}

/// Whether a level was written to this device, or reported by it.
pub fn knows_level(uid: &str) -> bool {
    LEVELS.lock().is_ok_and(|levels| levels.contains_key(uid))
}

pub fn store(uid: &str, level: f32) {
    if let Ok(mut levels) = LEVELS.lock() {
        levels.insert(uid.to_string(), level);
    }
}

pub fn forget(uid: &str) {
    if let Ok(mut levels) = LEVELS.lock() {
        levels.remove(uid);
    }
}

/// The main output's level in what the device sends, if these bytes hold it.
/// The assembler keeps a frame that is split across calls.
pub fn line_out(protocol: Protocol, assembler: &mut SysexAssembler, bytes: &[u8]) -> Option<f32> {
    let mut latest = None;
    assembler.push(bytes, |frame| match protocol {
        Protocol::RmeAdi2 { device } => {
            if let Some(tenths) = adi2_line_out(device, frame) {
                latest = Some(db_to_level(f64::from(tenths) / 10.0, ADI2_MIN_DB));
            }
        }
        Protocol::RmeUcxII => {
            for (register, value) in ucx2_registers(frame) {
                if register == UCX2_LINE_OUT_1 {
                    latest = Some(ucx2_level(value));
                }
            }
        }
        // `linux/midi.rs` reads it: the level counts only with the knob's word.
        Protocol::Flow8 | Protocol::SteinbergUr824 => {}
    });
    latest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi_volume::{adi2_sysex, ucx2_sysex};

    #[test]
    fn write_only_level_starts_silent_and_tracks_writes() {
        let uid = "test:midi:never-written";
        assert_eq!(reported(uid).level, 0.0);
        assert_eq!(reported(uid).path, "midi");
        assert!(!knows_level(uid));
        store(uid, 0.25);
        assert_eq!(reported(uid).level, 0.25);
        assert!(knows_level(uid));
    }

    #[test]
    fn a_ucx2_dump_gives_the_level_of_line_out_1_only() {
        let mut assembler = SysexAssembler::default();
        let mut read = |bytes: &[u8]| line_out(Protocol::RmeUcxII, &mut assembler, bytes);
        assert_eq!(read(&ucx2_sysex(0x0540, 0)), None);
        let frame = ucx2_sysex(UCX2_LINE_OUT_1, -200_i16 as u16);
        assert_eq!(read(&frame[..5]), None);
        assert_eq!(read(&frame[5..]), Some(ucx2_level(-200)));
    }

    #[test]
    fn an_adi2_answer_gives_its_level_on_the_slider() {
        let mut assembler = SysexAssembler::default();
        let protocol = Protocol::RmeAdi2 { device: 0x72 };
        let mut frame = adi2_sysex(0x72, 3, 12, -300);
        frame[5] = 0x01;
        assert_eq!(line_out(protocol, &mut assembler, &frame[..4]), None);
        let level = line_out(protocol, &mut assembler, &frame[4..]).unwrap();
        assert_eq!(level, db_to_level(-30.0, ADI2_MIN_DB));
        // Above 0 dB is the top of the slider, and a write never goes there.
        let mut loud = adi2_sysex(0x72, 3, 12, 60);
        loud[5] = 0x01;
        assert_eq!(line_out(protocol, &mut assembler, &loud), Some(1.0));
    }

    #[test]
    fn a_silent_device_is_left_alone_and_its_level_forgotten() {
        let second = Duration::from_secs(1);
        assert!(ask_again(None, false));
        assert!(ask_again(None, true));
        // A listing never asks twice.
        assert!(!ask_again(Some((second * 60, true)), false));
        assert!(!ask_again(Some((second * 60, false)), false));
        assert!(ask_again(Some((second, true)), true));
        assert!(!ask_again(Some((Duration::ZERO, true)), true));
        assert!(!ask_again(Some((second, false)), true));
        assert!(ask_again(Some((RETRY_AFTER, false)), true));

        let uid = "test:midi:asked";
        assert!(may_ask(uid, false));
        asked(uid, Some(0.5));
        assert_eq!((reported(uid).level, knows_level(uid)), (0.5, true));
        assert!(!may_ask(uid, true));
        asked(uid, None);
        assert_eq!((reported(uid).level, knows_level(uid)), (0.0, false));
    }
}
