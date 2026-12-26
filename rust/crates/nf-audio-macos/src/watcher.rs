//! Watcher thread that re-resolves exclusions and app taps when the process
//! list changes or the saved settings are updated.

use crate::app_taps::TapPlan;
use crate::audio_callback::AudioCallbackGuard;
use crate::exclusions::{current_plan, excluded_bundles, note_applied, stage};
use crate::mute::MuteGuard;
use crate::rest::Rest;
use crate::shim::nf_live_rebuild;
use crate::{last_error, lock, output_changed, LiveInfo};

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

static WATCHER_WAKE: Mutex<Option<Sender<()>>> = Mutex::new(None);
const WATCHER_DEBOUNCE: Duration = Duration::from_millis(120);
pub(crate) fn wake_watcher() {
    if let Some(sender) = lock(&WATCHER_WAKE).as_ref() {
        let _ = sender.send(());
    }
}

pub(crate) fn set_watcher_wake(sender: Option<Sender<()>>) {
    *lock(&WATCHER_WAKE) = sender;
}
pub(crate) unsafe extern "C" fn process_list_changed(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // A panic must not unwind into Core Audio. Dropping the wake-up is safe:
    // the watcher also wakes on its own timer.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _audio = AudioCallbackGuard::enter();
        // SAFETY: `ctx` is the `Sender` leaked by `Box::into_raw` when the
        // listener started; that allocation is never freed, so the pointer stays valid.
        let sender = unsafe { &*ctx.cast::<Sender<()>>() };
        let _ = sender.send(());
    }));
}

pub(crate) fn spawn_watcher(
    receiver: mpsc::Receiver<()>,
    stop: Arc<AtomicBool>,
    rebuild_lock: Arc<Mutex<()>>,
    info: Arc<Mutex<LiveInfo>>,
    initial: TapPlan,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("nf-tap-exclusions".to_string())
        .spawn(move || {
            let mut last = initial;
            let mut rest = Rest::default();
            loop {
                let woken = match receiver.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => true,
                    Err(RecvTimeoutError::Timeout) => false,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                // First: an app that starts to play waits for it in silence.
                let mut runs = rest.follow(&rebuild_lock, &last.excluded, woken);
                if runs && !woken {
                    continue;
                }
                // Launching a DAW creates several process objects in a burst. An
                // app that is new also plays a moment after the list changed.
                let burst = Instant::now() + WATCHER_DEBOUNCE;
                while receiver
                    .recv_timeout(burst.saturating_duration_since(Instant::now()))
                    .is_ok()
                    && !stop.load(Ordering::SeqCst)
                {
                    runs = rest.follow(&rebuild_lock, &last.excluded, true);
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }

                let plan = match current_plan(&excluded_bundles()) {
                    Ok(plan) => plan,
                    Err(error) => {
                        tracing::warn!("live tap: could not re-resolve exclusions: {error}");
                        continue;
                    }
                };
                if runs && plan == last {
                    continue;
                }

                let guard = lock(&rebuild_lock);
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                // A rebuild would move to the new output with a processor made
                // for the old sample rate. The desktop starts a new session.
                if output_changed(&guard, &info) {
                    continue;
                }
                // An app with a tap of its own is muted too, so only the
                // excluded apps are left out, not `main_exclusions`.
                let _muted = MuteGuard::new(&plan.excluded);
                for candidate in plan.fallbacks() {
                    stage(&candidate);
                    let objects = candidate.main_exclusions();
                    let mut actual = LiveInfo::default();
                    let mut err = [0_i8; 512];
                    // SAFETY: `objects` is alive for the call and `actual` and `err` are locals
                    // with the lengths passed. The watcher holds rebuild_lock, so no stop or other
                    // rebuild runs at the same time. With no IOProc running, the shim returns an
                    // error instead of touching state.
                    let code = unsafe {
                        nf_live_rebuild(
                            objects.as_ptr(),
                            objects.len() as u32,
                            &mut actual,
                            err.as_mut_ptr(),
                            err.len(),
                        )
                    };
                    // Not the rate: the processor is made for that of the start.
                    // At another one `output_changed` asks for a new session.
                    if code >= 0 {
                        lock(&info).buffer_frames = actual.buffer_frames;
                    }
                    if code == 0 {
                        last = candidate;
                        break;
                    } else if code == 1 {
                        // The tap restarted unfiltered and without app taps,
                        // so audio keeps flowing. Try a smaller plan; if none
                        // applies, the next process/list change retries.
                        stage(&TapPlan::default());
                        last = TapPlan::default();
                        tracing::warn!("live tap: rebuild fell back to an unfiltered tap");
                    } else {
                        stage(&TapPlan::default());
                        tracing::warn!("live tap: exclusion rebuild failed: {}", last_error(&err));
                        break;
                    }
                }
                note_applied(&plan, &last);
                // The rebuild started the IOProc.
                rest = Rest::default();
            }
        })
        .expect("spawn tap exclusion watcher")
}
