//! What the raw numbers of an ALSA volume control mean, from its TLV (the
//! kernel's `uapi/sound/tlv.h`). No control is ever set above 0 dB.

use crate::usb_volume::{db_to_level, level_to_db, Scale as UsbScale, VolumeRange};

const DB_SCALE: u32 = 1;
const DB_LINEAR: u32 = 2;
const DB_MINMAX: u32 = 4;
const DB_MINMAX_MUTE: u32 = 5;
const DB_SCALE_STEP: u32 = 0xffff;
/// `TLV_DB_GAIN_MUTE`, in 0.01 dB.
const GAIN_MUTE: i32 = -9_999_999;
/// The taper of a linear gain. Level 0 is sent as raw 0, which is silence.
const AMPLITUDE_MIN_DB: f64 = -96.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scale {
    /// Even steps in dB from `bottom` at `min` to `top` at `max`.
    Decibel {
        min: i64,
        max: i64,
        bottom: f64,
        top: f64,
    },
    /// The raw number is the gain itself: 0 is silence, `unity` is 0 dB.
    Amplitude { unity: i64 },
    /// No dB to trust: the slider runs evenly over `min..max`.
    Linear { min: i64, max: i64 },
}

/// Whether the lowest step of a control with this TLV is silence.
pub(super) fn bottom_mutes(tlv: &[u32]) -> bool {
    match *tlv {
        [DB_MINMAX_MUTE, ..] => true,
        [DB_SCALE, _, _, step] => step & !DB_SCALE_STEP != 0,
        [DB_LINEAR, _, first, _] => first as i32 == GAIN_MUTE,
        _ => false,
    }
}

impl Scale {
    /// The scale of a control with the raw range `min..max`. `None` when the
    /// TLV says something that this code cannot read, so that nobody knows
    /// where 0 dB is.
    pub(super) fn from_tlv(min: i64, max: i64, tlv: Option<&[u32]>) -> Option<Self> {
        if max <= min {
            return None;
        }
        let Some(tlv) = tlv else {
            return Some(Self::Linear { min, max });
        };
        let &[kind, _length, first, second] = tlv else {
            return None;
        };
        let first = f64::from(first as i32) / 100.0;
        let (bottom, top) = match kind {
            DB_SCALE => {
                let step = f64::from(second & DB_SCALE_STEP) / 100.0;
                (first, first + step * (max - min) as f64)
            }
            DB_MINMAX | DB_MINMAX_MUTE => (first, f64::from(second as i32) / 100.0),
            // The kernel's linear volume quirk: silence up to 0 dB.
            DB_LINEAR if tlv[2] as i32 == GAIN_MUTE && second == 0 && min == 0 => {
                return Some(Self::Amplitude { unity: max });
            }
            _ => return None,
        };
        // The same test as for a Feature Unit's own range: a range that does
        // not look like dB is an arbitrary scale.
        let raw = |db: f64| (db * 256.0) as i16;
        let looks = UsbScale::from_range(VolumeRange {
            min: raw(bottom),
            max: raw(top),
            res: 0,
        });
        Some(match looks {
            UsbScale::Decibel { .. } => Self::Decibel {
                min,
                max,
                bottom,
                top,
            },
            UsbScale::Linear { .. } => Self::Linear { min, max },
        })
    }

    pub(super) fn bottom(self) -> i64 {
        match self {
            Self::Decibel { min, .. } | Self::Linear { min, .. } => min,
            Self::Amplitude { .. } => 0,
        }
    }

    /// The highest number that may be written.
    pub(super) fn cap(self) -> i64 {
        match self {
            Self::Decibel {
                min,
                max,
                bottom,
                top,
            } if top > 0.0 => min + (-bottom / (top - bottom) * (max - min) as f64).floor() as i64,
            Self::Decibel { max, .. } | Self::Linear { max, .. } => max,
            Self::Amplitude { unity } => unity,
        }
    }

    /// The raw number in the unit that a balance is kept in: dB, or the raw
    /// number itself where there is no dB.
    pub(super) fn position(self, raw: i64) -> f64 {
        match self {
            Self::Decibel {
                min,
                max,
                bottom,
                top,
            } => bottom + (raw - min) as f64 / (max - min) as f64 * (top - bottom),
            Self::Amplitude { unity } => 20.0 * (raw.max(0) as f64 / unity as f64).log10(),
            Self::Linear { .. } => raw as f64,
        }
    }

    /// The number nearest to `position` that may be written.
    pub(super) fn at(self, position: f64) -> i64 {
        let raw = match self {
            Self::Decibel {
                min,
                max,
                bottom,
                top,
            } => min as f64 + (position - bottom) / (top - bottom) * (max - min) as f64,
            Self::Amplitude { unity } => unity as f64 * 10f64.powf(position / 20.0),
            Self::Linear { .. } => position,
        };
        (raw.round() as i64).clamp(self.bottom(), self.cap())
    }

    /// Where the slider's perceptual taper starts and ends, in dB.
    fn taper(self) -> (f64, f64) {
        match self {
            Self::Decibel { bottom, top, .. } => (bottom, top.min(0.0)),
            _ => (AMPLITUDE_MIN_DB, 0.0),
        }
    }

    /// The number for a slider level of 0..1.
    pub(super) fn raw(self, level: f32) -> i64 {
        let level = level.clamp(0.0, 1.0);
        match self {
            _ if level <= 0.0 => self.bottom(),
            Self::Linear { min, max } => {
                min + (f64::from(level) * (max - min) as f64).round() as i64
            }
            _ => {
                let (bottom, top) = self.taper();
                self.at(top + level_to_db(level, bottom - top))
            }
        }
    }

    /// The slider level of a raw number.
    pub(super) fn level(self, raw: i64) -> f32 {
        match self {
            _ if raw <= self.bottom() => 0.0,
            Self::Linear { min, max } => ((raw - min) as f64 / (max - min) as f64).min(1.0) as f32,
            _ => {
                let (bottom, top) = self.taper();
                db_to_level(self.position(raw) - top, bottom - top)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minmax(min: i32, max: i32) -> [u32; 4] {
        [DB_MINMAX, 8, min as u32, max as u32]
    }

    #[test]
    fn a_range_that_looks_like_db_is_tapered_and_never_passes_0_db() {
        // Scarlett: 0..127 is -127..0 dB.
        let scale = Scale::from_tlv(0, 127, Some(&minmax(-12700, 0))).unwrap();
        assert_eq!((scale.raw(1.0), scale.raw(0.0), scale.cap()), (127, 0, 127));
        assert!((scale.level(scale.raw(0.5)) - 0.5).abs() < 0.01);
        // -128..+6 dB in 1 dB steps: the top is 0 dB, six steps under the end.
        let scale = Scale::from_tlv(0, 134, Some(&[DB_SCALE, 8, -12800_i32 as u32, 100])).unwrap();
        assert_eq!(
            (scale.cap(), scale.raw(1.0), scale.at(6.0)),
            (128, 128, 128)
        );
        assert_eq!(scale.level(134), 1.0);
        // A top below 0 dB is the top of the slider.
        let scale = Scale::from_tlv(0, 40, Some(&minmax(-6000, -2000))).unwrap();
        assert_eq!((scale.raw(1.0), scale.level(40)), (40, 1.0));
    }

    #[test]
    fn a_range_that_does_not_look_like_db_is_linear() {
        for (min, max) in [(0, 1600), (-600, 0), (-20000, -10000)] {
            let scale = Scale::from_tlv(0, 50, Some(&minmax(min, max))).unwrap();
            assert_eq!(scale, Scale::Linear { min: 0, max: 50 }, "{min}..{max}");
        }
        let scale = Scale::from_tlv(0, 50, None).unwrap();
        assert_eq!((scale.raw(0.5), scale.raw(1.0), scale.cap()), (25, 50, 50));
    }

    #[test]
    fn a_tlv_that_cannot_be_read_is_doubt() {
        assert_eq!(Scale::from_tlv(0, 99, Some(&[3, 8, 0, 0])), None);
        assert_eq!(Scale::from_tlv(0, 99, Some(&[DB_SCALE, 8])), None);
        assert_eq!(Scale::from_tlv(5, 5, None), None);
    }

    #[test]
    fn a_linear_gain_stops_at_unity_and_mutes_at_zero() {
        let scale = Scale::Amplitude { unity: 32768 };
        assert_eq!(
            (scale.raw(1.0), scale.raw(0.0), scale.cap()),
            (32768, 0, 32768)
        );
        assert_eq!(scale.at(6.0), 32768);
        assert!((scale.level(scale.raw(0.3)) - 0.3).abs() < 0.01);
        assert_eq!(scale.level(65536), 1.0);
        let tlv = [DB_LINEAR, 8, GAIN_MUTE as u32, 0];
        assert_eq!(
            Scale::from_tlv(0, 100, Some(&tlv)),
            Some(Scale::Amplitude { unity: 100 })
        );
    }
}
