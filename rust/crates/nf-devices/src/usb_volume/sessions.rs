//! The control sessions that stay between operations, shared by every platform
//! that drives a USB control itself.

use super::{ControlSession, Transport, UsbVolumeControl};
use crate::types::{DeviceError, DeviceVolume};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

#[derive(Debug)]
struct Entry {
    /// Which plugged-in device this belongs to. A replugged one differs.
    identity: u64,
    /// `None` means the device was read and has no USB volume control
    /// (including a failed probe), so it is not probed again.
    session: Option<ControlSession>,
}

/// Per-output cache. The lock is held for a whole operation, which also
/// serialises requests per device.
#[derive(Debug)]
pub struct Sessions(Mutex<BTreeMap<String, Entry>>);

impl Sessions {
    pub const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Entry>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `op` on the session of `key`, calling `resolve` first when there is
    /// none for this `identity`. `Ok(None)` when the device has no control. A
    /// failed operation drops the entry (the device may have moved or been
    /// re-plugged), so the next call initialises again; a write-only device
    /// then restarts from its safe level 0.
    pub fn with<T: Transport, R>(
        &self,
        key: &str,
        identity: u64,
        transport: &mut T,
        resolve: impl FnOnce(&mut T) -> Result<Option<UsbVolumeControl>, DeviceError>,
        op: impl FnOnce(&mut ControlSession, &mut T) -> Result<R, DeviceError>,
    ) -> Result<Option<R>, DeviceError> {
        let mut map = self.lock();
        if map.get(key).is_none_or(|entry| entry.identity != identity) {
            let session = resolve(transport)?.map(ControlSession::new);
            map.insert(key.to_string(), Entry { identity, session });
        }
        let Some(session) = map.get_mut(key).and_then(|entry| entry.session.as_mut()) else {
            return Ok(None);
        };
        let result = op(session, transport);
        if result.is_err() {
            map.remove(key);
        }
        result.map(Some)
    }

    /// The current level. `Ok(None)` when the device has no USB control.
    /// Write-only devices report the last level written this session, or 0.0
    /// (silent) before the first write.
    pub fn volume<T: Transport>(
        &self,
        key: &str,
        identity: u64,
        transport: &mut T,
        resolve: impl FnOnce(&mut T) -> Result<Option<UsbVolumeControl>, DeviceError>,
    ) -> Result<Option<DeviceVolume>, DeviceError> {
        self.with(key, identity, transport, resolve, |session, transport| {
            Ok(DeviceVolume {
                level: session.level(transport)?,
                writable: session.writable(),
                path: "usb".to_string(),
            })
        })
    }

    /// Writes a level. Returns the level now held, or `Ok(None)` when the
    /// device has no USB control. Errors are returned as-is; no other control
    /// is tried.
    pub fn set_volume<T: Transport>(
        &self,
        key: &str,
        identity: u64,
        level: f32,
        transport: &mut T,
        resolve: impl FnOnce(&mut T) -> Result<Option<UsbVolumeControl>, DeviceError>,
    ) -> Result<Option<f32>, DeviceError> {
        self.with(key, identity, transport, resolve, |session, transport| {
            session.set_level(transport, level)
        })
    }

    /// Whether the level that [`volume`](Self::volume) read last is one the
    /// device holds. Sends nothing.
    pub fn knows_level(&self, key: &str) -> bool {
        self.lock()
            .get(key)
            .and_then(|entry| entry.session.as_ref())
            .is_none_or(ControlSession::knows_level)
    }
}
