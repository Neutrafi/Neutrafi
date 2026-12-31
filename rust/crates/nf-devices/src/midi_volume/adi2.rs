//! RME ADI-2 messages. Source: RME "MIDITable_ADI-2" 1.2 (30.10.26).

/// The device can be set 114.5 dB down; Neutrafi's slider ends at this.
pub const ADI2_MIN_DB: f64 = -114.0;
/// Line out (the main output) parameter: address 3, index 12.
pub const ADI2_LINE_OUT: (u8, u8) = (3, 12);
/// The line out volume's own range, -114.5..+6 dB, in 0.1 dB.
const RANGE: std::ops::RangeInclusive<i16> = -1145..=60;

const HEADER: [u8; 4] = [0xF0, 0x00, 0x20, 0x0D];
/// Command: parameters from the device.
const FROM_DEVICE: u8 = 0x01;

/// ADI-2 parameter write: `F0 00 20 0D <dev> 02 b0 b1 b2 F7`, where the
/// 21-bit word `addr(4) << 17 | index(5) << 12 | value(12)` goes out as three
/// 7-bit bytes, most significant first. `tenths` is the level in 0.1 dB.
pub fn adi2_sysex(device: u8, addr: u8, index: u8, tenths: i16) -> [u8; 10] {
    let word = (u32::from(addr & 0x0F) << 17)
        | (u32::from(index & 0x1F) << 12)
        | (u32::from(tenths as u16) & 0x0FFF);
    [
        0xF0,
        0x00,
        0x20,
        0x0D,
        device,
        0x02,
        (word >> 14) as u8 & 0x7F,
        (word >> 7) as u8 & 0x7F,
        word as u8 & 0x7F,
        0xF7,
    ]
}

/// "Send all settings". It changes nothing on the device. The answer is
/// several parameter messages, and there is no request for one value.
pub fn adi2_request(device: u8) -> [u8; 8] {
    [0xF0, 0x00, 0x20, 0x0D, device, 0x03, 0x09, 0xF7]
}

/// The line out volume in 0.1 dB, if `frame` (F0..F7) is a whole parameter
/// message of this model that holds it.
pub fn adi2_line_out(device: u8, frame: &[u8]) -> Option<i16> {
    let items = frame
        .strip_prefix(&HEADER)?
        .strip_prefix(&[device, FROM_DEVICE])?
        .strip_suffix(&[0xF7])?;
    let (items, rest) = items.as_chunks::<3>();
    if !rest.is_empty() || items.as_flattened().iter().any(|byte| *byte > 0x7F) {
        return None;
    }
    let value = items.iter().find_map(|&[first, second, third]| {
        let at = (first >> 3, (first & 0x07) << 2 | second >> 5);
        let bits = u16::from(second & 0x1F) << 7 | u16::from(third);
        // 12 bits with their sign.
        (at == ADI2_LINE_OUT).then_some((bits << 4) as i16 >> 4)
    })?;
    RANGE.contains(&value).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start of the second message of the table's own example of an answer.
    const ANSWER: &[u8] = &[
        0xF0, 0x00, 0x20, 0x0D, 0x73, 0x01, 0x13, 0x00, 0x0A, 0x1B, 0x1B, 0x73, 0x1B, 0x20, 0x00,
        0xF7,
    ];

    #[test]
    fn the_request_is_the_tables() {
        assert_eq!(
            adi2_request(0x73),
            [0xF0, 0x00, 0x20, 0x0D, 0x73, 0x03, 0x09, 0xF7]
        );
    }

    #[test]
    fn the_line_out_volume_is_read_from_an_answer() {
        assert_eq!(adi2_line_out(0x73, ANSWER), Some(-525));
        for tenths in [-1145, -300, 0, 60] {
            let mut frame = adi2_sysex(0x72, 3, 12, tenths);
            frame[5] = 0x01;
            assert_eq!(adi2_line_out(0x72, &frame), Some(tenths));
        }
    }

    #[test]
    fn a_broken_or_foreign_message_is_no_answer() {
        // Another model, and the status message.
        assert_eq!(adi2_line_out(0x72, ANSWER), None);
        let mut status = ANSWER.to_vec();
        status[5] = 0x07;
        assert_eq!(adi2_line_out(0x73, &status), None);
        // Cut off anywhere.
        for length in 0..ANSWER.len() {
            assert_eq!(adi2_line_out(0x73, &ANSWER[..length]), None, "{length}");
        }
        // Not whole items, and a status byte among them.
        let mut long = ANSWER.to_vec();
        long.insert(6, 0);
        assert_eq!(adi2_line_out(0x73, &long), None);
        let mut high = ANSWER.to_vec();
        high[6] = 0x93;
        assert_eq!(adi2_line_out(0x73, &high), None);
        // A level the device does not have.
        for tenths in [-1146, 61, 2047, -2048] {
            let mut frame = adi2_sysex(0x72, 3, 12, tenths);
            frame[5] = 0x01;
            assert_eq!(adi2_line_out(0x72, &frame), None, "{tenths}");
        }
        // The phones, not the line out.
        let mut phones = adi2_sysex(0x72, 6, 12, -100);
        phones[5] = 0x01;
        assert_eq!(adi2_line_out(0x72, &phones), None);
    }
}
