//! The Core Audio listeners behind [`DeviceMonitor`].

use super::{apps, last_error, mapped_error};
use crate::service::DeviceMonitor;
use crate::types::{DeviceError, DeviceEvent};
use std::ffi::{c_char, c_void};
use std::sync::mpsc;

unsafe extern "C" {
    fn nf_devices_monitor_start(
        callback: Option<unsafe extern "C" fn(u32, *mut c_void)>,
        context: *mut c_void,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
    fn nf_devices_monitor_stop();
}

pub(super) fn start() -> Result<DeviceMonitor, DeviceError> {
    struct MonitorContext {
        sender: mpsc::Sender<DeviceEvent>,
    }

    unsafe extern "C" fn callback(kind: u32, context: *mut c_void) {
        if context.is_null() {
            return;
        }
        let event = match kind {
            1 => DeviceEvent::DefaultOutput,
            2 => DeviceEvent::DefaultInput,
            3 => DeviceEvent::Volume,
            _ => DeviceEvent::Devices,
        };
        // SAFETY: `context` is the live `MonitorContext` leaked by `start`.
        let context = unsafe { &*(context as *const MonitorContext) };
        let _ = context.sender.send(event);
    }

    let (sender, receiver) = mpsc::channel();
    let context = Box::into_raw(Box::new(MonitorContext { sender }));
    let context_addr = context as usize;
    let mut err = [0_i8; 512];
    // SAFETY: `context` is the pointer from Box::into_raw above. It stays valid for the rest
    // of the process: the stop closure and the failure path below both leak it, never free
    // it, so a HAL callback still in flight can read it. The shim holds it only while the
    // monitor is registered. `callback` is a plain extern "C" fn. `err` is
    // passed with its length.
    let code = unsafe {
        nf_devices_monitor_start(
            Some(callback),
            context.cast::<c_void>(),
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if code != 0 {
        // SAFETY: `context` is the pointer from Box::into_raw above, and this is its only
        // owner. The shim may have added a HAL listener before it failed, and a callback
        // already in flight can still read the context, so it is leaked, not freed, as in the
        // stop closure below.
        let _ = unsafe { Box::leak(Box::from_raw(context)) };
        return Err(mapped_error(code, last_error(&err), None));
    }
    let (apps, stop_apps) = apps::listen();
    Ok(DeviceMonitor::new(receiver, move || {
        stop_apps();
        // SAFETY: DeviceMonitor runs this closure at most once (it is FnOnce), so the context
        // is leaked exactly once. nf_devices_monitor_stop removes the HAL listeners first.
        unsafe {
            nf_devices_monitor_stop();
            // A listener callback may already be in flight on a HAL
            // thread. Leaking the small context is safer than a use-after
            // free; the monitor is started once per process.
            let _ = Box::leak(Box::from_raw(context_addr as *mut MonitorContext));
        }
    })
    .with_apps(apps))
}
