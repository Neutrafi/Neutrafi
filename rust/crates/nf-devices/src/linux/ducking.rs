//! Auto-ducking through `pactl` sink inputs. A volume there is cubic: the raw
//! value of `VOLUME_NORM` is unity, and half of it is an eighth in amplitude.

use super::{LinuxBackend, VOLUME_NORM};
use crate::duck::{DuckMixer, DuckStream, Ducker};
use crate::types::{AudioProcess, DeviceError};
use std::sync::MutexGuard;

fn amplitude(scale: f64) -> f32 {
    (scale * scale * scale) as f32
}

fn scale(amplitude: f32) -> f64 {
    f64::from(amplitude.max(0.0).cbrt())
}

impl LinuxBackend {
    fn lock_ducker(&self) -> MutexGuard<'_, Ducker> {
        self.ducker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A lowered app is listed with the level that the user gave it.
    pub(super) fn show_own_levels(&self, processes: &mut [AudioProcess]) {
        let ducker = self.lock_ducker();
        for process in processes {
            if let Some(own) = ducker.own_level(&process.bundle_id) {
                process.level = Some((scale(own) * 100.0).round() as u32);
            }
        }
    }

    pub(super) fn set_lowered_level(&self, app: &str, percent: u32) -> Result<bool, DeviceError> {
        let level = amplitude(f64::from(percent) / 100.0);
        self.lock_ducker().set_level(self, app, level)
    }
}

impl DuckMixer for LinuxBackend {
    fn streams(&self) -> Result<Vec<DuckStream>, DeviceError> {
        Ok(self
            .sink_inputs()?
            .into_iter()
            .filter(|input| !input.is_engine_output() && !input.is_event() && !input.is_self())
            .filter_map(|input| {
                Some(DuckStream {
                    id: input.index.to_string(),
                    app: input.identifier()?,
                    volume: input
                        .channel_volumes()
                        .into_iter()
                        .map(|raw| amplitude(f64::from(raw) / VOLUME_NORM))
                        .collect(),
                })
            })
            .collect())
    }

    fn set_volume(&self, id: &str, volume: &[f32]) -> Result<(), DeviceError> {
        let values: Vec<String> = volume
            .iter()
            .map(|value| ((scale(*value) * VOLUME_NORM).round() as u32).to_string())
            .collect();
        let mut args = vec!["set-sink-input-volume", id];
        args.extend(values.iter().map(String::as_str));
        self.pactl.run(&args).map(|_| ())
    }
}
