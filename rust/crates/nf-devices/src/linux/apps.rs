//! The level and the mute of each app, through its `pactl` sink inputs.

use super::model::{scaled_volumes_to, SinkInput};
use super::{LinuxBackend, APP_MAX_PERCENT, VOLUME_NORM};
use crate::duck::{DuckMixer, Ducker};
use crate::service::AppMixer;
use crate::types::{DeviceError, Heard};
use std::sync::Mutex;

impl LinuxBackend {
    fn app_inputs(&self, app: &str) -> Result<Vec<SinkInput>, DeviceError> {
        let inputs: Vec<SinkInput> = self
            .sink_inputs()?
            .into_iter()
            .filter(|input| {
                !input.is_self()
                    && !input.is_engine_output()
                    && input
                        .identifier()
                        .is_some_and(|identifier| identifier.eq_ignore_ascii_case(app))
            })
            .collect();
        if inputs.is_empty() {
            return Err(DeviceError::AppNotFound(app.to_string()));
        }
        Ok(inputs)
    }
}

impl AppMixer for LinuxBackend {
    fn app_activity(&self) -> Result<Vec<(String, u32)>, DeviceError> {
        // pactl has no peaks; the live engine meters the apps on Linux.
        Ok(Vec::new())
    }

    fn duck_heard(&self) -> Result<Vec<Heard>, DeviceError> {
        // The live engine meters the call apps too.
        Ok(Vec::new())
    }

    fn set_app_level(&self, app: &str, percent: u32) -> Result<(), DeviceError> {
        // A lowered app keeps playing lowered; the level comes back after.
        if self.set_lowered_level(app, percent.min(APP_MAX_PERCENT))? {
            return Ok(());
        }
        let inputs = self.app_inputs(app)?;
        let target = f64::from(percent.min(APP_MAX_PERCENT)) * VOLUME_NORM / 100.0;
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let values: Vec<String> = scaled_volumes_to(&input.channel_volumes(), target)
                .iter()
                .map(u32::to_string)
                .collect();
            let mut args = vec!["set-sink-input-volume".to_string(), input.index.to_string()];
            args.extend(values);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match self.pactl.run(&args) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }

    fn set_app_mute(&self, app: &str, muted: bool) -> Result<(), DeviceError> {
        let inputs = self.app_inputs(app)?;
        let value = if muted { "1" } else { "0" };
        let mut succeeded = 0usize;
        let mut last_error = None;
        for input in inputs {
            let index = input.index.to_string();
            match self.pactl.run(&["set-sink-input-mute", &index, value]) {
                Ok(_) => succeeded += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if succeeded > 0 {
            Ok(())
        } else {
            Err(last_error.unwrap_or_else(|| DeviceError::AppNotFound(app.to_string())))
        }
    }

    fn ducking(&self) -> Option<(&Mutex<Ducker>, &dyn DuckMixer)> {
        Some((&self.ducker, self))
    }
}
