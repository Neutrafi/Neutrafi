// ---------------------------------------------------------------------------
// Level mapping
// ---------------------------------------------------------------------------

use super::VolumeRange;

/// Shared perceptual taper for every dB-scaled control
/// (`-128 + 128 * sqrt(position)`):
/// `dB = min_db * (1 - sqrt(level))`. Level 0 is `min_db`, level 1 is 0 dB;
/// nothing ever maps above 0 dB.
pub fn level_to_db(level: f32, min_db: f64) -> f64 {
    let level = f64::from(level.clamp(0.0, 1.0));
    min_db * (1.0 - level.sqrt())
}

/// Inverse of [`level_to_db`], clamped to 0..1.
pub fn db_to_level(db: f64, min_db: f64) -> f32 {
    if min_db >= 0.0 {
        return if db >= 0.0 { 1.0 } else { 0.0 };
    }
    let root = (1.0 - db / min_db).clamp(0.0, 1.0);
    (root * root) as f32
}

/// How a raw 16-bit control value maps to a 0..1 level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// Signed 1/256 dB (UAC Feature Unit and the Audient monitor node). Tapered over `min..0 dB`; `max`
    /// above 0 dB is never used.
    Decibel { min: i16, max: i16 },
    /// A range that is not in dB (a device that counts 0..50, say): the
    /// slider runs evenly over `min..max`.
    Linear { min: i16, max: i16 },
}

impl Scale {
    /// The scale of a Feature Unit's MIN..MAX. It is dB only if it looks like
    /// dB: starts below 0 dB, spans 10 dB or more and ends above -96 dB.
    pub fn from_range(range: VolumeRange) -> Self {
        // 0x8000 means minus infinity and is not a legal MIN.
        let (min, max) = (range.min.max(i16::MIN + 1), range.max);
        let span = i32::from(max) - i32::from(min);
        if min < 0 && span >= 10 * 256 && i32::from(max) > -96 * 256 {
            Self::Decibel { min, max }
        } else {
            Self::Linear { min, max }
        }
    }
}

/// Level (0..1) to raw control value. None for a non-finite level.
/// Out-of-range levels clamp to 0..1.
pub fn encode(scale: Scale, level: f32) -> Option<i16> {
    if !level.is_finite() {
        return None;
    }
    let level = level.clamp(0.0, 1.0);
    Some(match scale {
        Scale::Decibel { min, .. } if level <= 0.0 => min,
        Scale::Decibel { min, max } => {
            let db = level_to_db(level, f64::from(min) / 256.0);
            ((db * 256.0).round() as i16).max(min).min(max.min(0))
        }
        Scale::Linear { min, max } => {
            let span = f32::from(max) - f32::from(min);
            (f32::from(min) + level * span).round() as i16
        }
    })
}

/// Raw control value to level (0..1).
pub fn decode(scale: Scale, raw: i16) -> f32 {
    match scale {
        Scale::Decibel { min, .. } if raw <= min => 0.0,
        Scale::Decibel { min, .. } => db_to_level(f64::from(raw) / 256.0, f64::from(min) / 256.0),
        Scale::Linear { min, max } => {
            let span = (f32::from(max) - f32::from(min)).max(1.0);
            ((f32::from(raw) - f32::from(min)) / span).clamp(0.0, 1.0)
        }
    }
}
