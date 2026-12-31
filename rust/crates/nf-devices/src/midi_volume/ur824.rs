//! The mixer SysEx of the Steinberg UR824, on its USB MIDI control port. The
//! facts are from github.com/andeedotnet/UR824-Mixer (MIT), `docs/PROTOCOL.md`
//! and `src/params.rs`.

use super::{db_to_level, level_to_db};

/// The level of line outputs 1 and 2.
pub const UR824_LINE_OUT: u16 = 73;
/// The line output pairs that the front OUTPUT LEVEL knob holds; bit 0 is
/// outputs 1 and 2. A level written to a held pair does nothing.
pub const UR824_KNOB: u16 = 78;
/// The quietest step that is not silence.
const MIN_DB: f64 = -96.0;
/// 0 dB, the loudest step.
const TOP: u8 = 127;

/// Asks for a parameter and changes nothing.
pub fn ur824_request(param: u16) -> [u8; 14] {
    let (high, low) = ((param >> 7) as u8 & 0x7F, param as u8 & 0x7F);
    [
        0xF0, 0x43, 0x30, 0x3E, 0x14, 0x01, 0x01, 0x00, high, low, 0, 0, 0, 0xF7,
    ]
}

/// Sets a parameter to `value`. A device sends the same as its answer.
pub fn ur824_change(param: u16, value: u8) -> [u8; 19] {
    let mut message = [0; 19];
    message[..13].copy_from_slice(&ur824_request(param)[..13]);
    message[2] = 0x10;
    message[17] = value & 0x7F;
    message[18] = 0xF7;
    message
}

/// The parameter and value of an answer. `None` for anything else, also for a
/// value that does not fit one byte: neither parameter has such a value.
pub fn ur824_answer(frame: &[u8]) -> Option<(u16, u8)> {
    let frame: &[u8; 19] = frame.try_into().ok()?;
    let [.., high, low, _, _, _, _, _, _, _, value, _] = *frame;
    let param = u16::from(high) << 7 | u16::from(low);
    // Every other byte is the one this value and parameter would be sent as.
    (high < 0x80 && low < 0x80 && value < 0x80 && *frame == ur824_change(param, value))
        .then_some((param, value))
}

/// The device's level law for line outputs, for 1..=127.
fn db(value: u8) -> f64 {
    let above = |first: u8| f64::from(value - first);
    match value {
        0 | 1 => MIN_DB,
        2 => -90.0,
        3..=12 => -87.5 + above(3) * 2.5,
        13..=47 => -64.0 + above(13),
        48..=87 => -29.5 + above(48) * 0.5,
        _ => -9.75 + above(88) * 0.25,
    }
}

/// The step for a slider level: 0 is silence, else the loudest step that is
/// not above what the slider asks for. `None` for a non-finite level.
pub fn ur824_value(level: f32) -> Option<u8> {
    let target = level_to_db(level, MIN_DB)?;
    if level <= 0.0 {
        return Some(0);
    }
    let below = (1..=TOP).rev().find(|value| db(*value) <= target + 1e-9);
    Some(below.unwrap_or(1))
}

/// The slider level of a step; `None` for a number that is not one.
pub fn ur824_level(value: u8) -> Option<f32> {
    match value {
        0 => Some(0.0),
        1..=TOP => Some(db_to_level(db(value), MIN_DB)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_messages_are_the_ones_the_source_gives() {
        assert_eq!(
            ur824_request(UR824_LINE_OUT),
            [0xF0, 0x43, 0x30, 0x3E, 0x14, 1, 1, 0, 0, 0x49, 0, 0, 0, 0xF7]
        );
        assert_eq!(
            ur824_change(UR824_LINE_OUT, 87),
            [0xF0, 0x43, 0x10, 0x3E, 0x14, 1, 1, 0, 0, 0x49, 0, 0, 0, 0, 0, 0, 0, 0x57, 0xF7]
        );
    }

    #[test]
    fn only_a_whole_answer_is_read() {
        let frame = ur824_change(UR824_KNOB, 15);
        assert_eq!(ur824_answer(&frame), Some((UR824_KNOB, 15)));
        for length in 0..frame.len() {
            assert_eq!(ur824_answer(&frame[..length]), None, "{length}");
        }
        // Another model, another channel, a value beyond one byte.
        for (at, byte) in [(4, 0x15), (12, 1), (16, 1), (17, 0x80), (8, 0x80)] {
            let mut broken = frame;
            broken[at] = byte;
            assert_eq!(ur824_answer(&broken), None, "{at}");
        }
        assert_eq!(ur824_answer(&ur824_request(UR824_KNOB)), None);
    }

    #[test]
    fn the_law_is_the_device_one_and_never_above_0_db() {
        // The places where one piece of the law ends and the next begins.
        for (value, at) in [
            (12, -65.0),
            (13, -64.0),
            (48, -29.5),
            (87, -10.0),
            (127, 0.0),
        ] {
            assert_eq!(db(value), at, "{value}");
        }
        assert_eq!(ur824_value(1.0), Some(127));
        assert_eq!(ur824_value(7.0), Some(127));
        assert_eq!(ur824_value(0.0), Some(0));
        assert_eq!(ur824_value(f32::NAN), None);
        assert_eq!(ur824_level(128), None);
        for value in 0..=127 {
            let level = ur824_level(value).unwrap();
            let back = ur824_value(level).unwrap();
            assert!(value.abs_diff(back) <= 1 && back <= value, "{value} {back}");
        }
    }
}
