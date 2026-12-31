//! What is known of the level of each MIDI device, shared by the macOS and the
//! Windows transport.

use super::{ucx2_level, ucx2_registers, SysexAssembler, UCX2_LINE_OUT_1};
use crate::types::DeviceVolume;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Last known level per audio UID: what was last written, or what a UCX II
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

/// The main output's level in what a UCX II sends, if these bytes hold it.
/// The assembler keeps a frame that is split across calls.
pub fn ucx2_line_out(assembler: &mut SysexAssembler, bytes: &[u8]) -> Option<f32> {
    let mut latest = None;
    assembler.push(bytes, |frame| {
        for (reg, value) in ucx2_registers(frame) {
            if reg == UCX2_LINE_OUT_1 {
                latest = Some(ucx2_level(value));
            }
        }
    });
    latest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi_volume::ucx2_sysex;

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
        let other = ucx2_sysex(0x0540, 0);
        assert_eq!(ucx2_line_out(&mut assembler, &other), None);
        let frame = ucx2_sysex(UCX2_LINE_OUT_1, -200_i16 as u16);
        assert_eq!(ucx2_line_out(&mut assembler, &frame[..5]), None);
        assert_eq!(
            ucx2_line_out(&mut assembler, &frame[5..]),
            Some(ucx2_level(-200))
        );
    }
}
