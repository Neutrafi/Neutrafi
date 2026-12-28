//! Says when an app starts or stops playing, so that nothing has to poll.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

unsafe extern "C" {
    fn nf_devices_apps_listen_start(
        changed: unsafe extern "C" fn(*mut c_void),
        context: *mut c_void,
    ) -> i32;
    fn nf_devices_apps_listen_refresh();
    fn nf_devices_apps_listen_stop();
}

enum Wake {
    Changed,
    Stop,
}

unsafe extern "C" fn changed(context: *mut c_void) {
    // SAFETY: `context` is the sender that `listen` leaked, so it is never freed.
    let wake = unsafe { &*context.cast::<Sender<Wake>>() };
    let _ = wake.send(Wake::Changed);
}

/// A message for each change of the apps that play, and what ends it. On a
/// macOS without the process list the receiver is closed at once.
pub(super) fn listen() -> (Receiver<()>, impl FnOnce() + Send) {
    let (sender, receiver) = mpsc::channel();
    let (wake, woken) = mpsc::channel();
    // Leaked: Core Audio may still be in a callback after the listener is gone.
    let context = Box::into_raw(Box::new(wake.clone()));
    // SAFETY: `changed` is a plain extern "C" fn and `context` stays valid for good. One monitor
    // runs at a time, which `nf_devices_monitor_start` made sure of before this call.
    let started = unsafe { nf_devices_apps_listen_start(changed, context.cast()) } == 0;
    let thread = started.then(|| {
        thread::spawn(move || {
            while let Ok(Wake::Changed) = woken.recv() {
                // An app that starts reports several changes at once.
                let stop = woken.try_iter().any(|wake| matches!(wake, Wake::Stop));
                if stop {
                    break;
                }
                // SAFETY: the shim takes no pointers, and only this thread calls it.
                unsafe { nf_devices_apps_listen_refresh() };
                if sender.send(()).is_err() {
                    break;
                }
            }
            // SAFETY: as above. No refresh runs any more.
            unsafe { nf_devices_apps_listen_stop() };
        })
    });
    (receiver, move || {
        let _ = wake.send(Wake::Stop);
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    })
}
