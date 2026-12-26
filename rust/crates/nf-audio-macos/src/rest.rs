//! Lets the Mac go to sleep. A running IOProc keeps it awake, also in silence,
//! so the live tap rests while the person is away and no app plays.
//!
//! An app that starts to play then would be heard past the software volume and
//! mute until the IOProc runs again. The mute tap covers that time, so such a
//! sound starts a moment late, never loud. With the person at the Mac the tap
//! does not rest: their input keeps the Mac awake anyway.
//!
//! shortcut: a group does not rest, so playing to a group still keeps the Mac
//! awake; do the same in group.rs when somebody misses it.

use crate::check_sweep::CHECK;
use crate::lock;
use crate::mute::MuteGuard;
use crate::shim::{
    nf_live_listen_for_play, nf_live_others_play, nf_live_pause, nf_live_resume,
    nf_live_seconds_without_input, nf_live_stop_listening_for_play,
};
use crate::watcher::wake_watcher;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

/// So long without input and without a playing app before the tap rests.
const AWAY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 60 });
/// Between two looks at what plays, which asks coreaudiod about each process.
/// Never in a test: there only an event may tell that an app plays.
const LOOK: Duration = Duration::from_secs(if cfg!(test) { 3600 } else { 5 });

static RESTING: AtomicBool = AtomicBool::new(false);

/// Whether the tap rests, for the watcher thread that owns it.
#[derive(Default)]
pub(crate) struct Rest {
    /// Held while the tap rests.
    muted: Option<MuteGuard>,
    quiet_since: Option<Instant>,
    looked: Option<Instant>,
}

impl Rest {
    /// Rest or go on, as the Mac needs it now. `woken` when an app started or
    /// ended playing. False when the IOProc did not start again: build the tap
    /// again, and keep the rest until then, because it keeps the apps silent.
    pub(crate) fn follow(&mut self, rebuild: &Mutex<()>, excluded: &[u32], woken: bool) -> bool {
        if woken && self.muted.is_some() {
            // An app that is new is one more to listen to. Before the look, so
            // one that starts now is not missed.
            listen();
        }
        let look = woken || self.looked.is_none_or(|looked| looked.elapsed() >= LOOK);
        let quiet = !person_here() && !CHECK.wanted() && {
            if !look {
                return true;
            }
            self.looked = Some(Instant::now());
            !others_play()
        };
        if self.muted.is_some() {
            return quiet || self.go_on(rebuild);
        }
        if !quiet {
            self.quiet_since = None;
        } else if self.quiet_since.get_or_insert_with(Instant::now).elapsed() >= AWAY {
            self.begin(rebuild, excluded);
        }
        true
    }

    fn begin(&mut self, rebuild: &Mutex<()>, excluded: &[u32]) {
        self.quiet_since = None;
        let _rebuild = lock(rebuild);
        let Some(muted) = MuteGuard::new(excluded) else {
            return;
        };
        RESTING.store(true, Ordering::SeqCst);
        // Once more after RESTING is set and the listeners are in place, so
        // nothing that starts now is missed.
        listen();
        // SAFETY: the shim takes no pointers. The rebuild lock is held, so the
        // aggregate and its IOProc stay as they are during the call.
        if CHECK.wanted() || others_play() || unsafe { nf_live_pause() } != 0 {
            stop_listening();
            RESTING.store(false, Ordering::SeqCst);
            return;
        }
        self.muted = Some(muted);
        tracing::debug!("live tap: nothing plays and nobody is here, so the Mac may sleep");
    }

    fn go_on(&mut self, rebuild: &Mutex<()>) -> bool {
        let _rebuild = lock(rebuild);
        let asked = Instant::now();
        // SAFETY: as for nf_live_pause.
        let status = unsafe { nf_live_resume() };
        if status != 0 {
            tracing::warn!("live tap: it did not start again after a rest (status {status})");
            return false;
        }
        *self = Self::default();
        tracing::debug!(
            "live tap: runs again after a rest, in {:?}",
            asked.elapsed()
        );
        true
    }
}

impl Drop for Rest {
    fn drop(&mut self) {
        if self.muted.is_some() {
            stop_listening();
            RESTING.store(false, Ordering::SeqCst);
        }
    }
}

/// Wait until the live callback runs again, for a sound of Neutrafi that needs it.
pub(crate) fn end_rest() {
    if !RESTING.load(Ordering::SeqCst) {
        return;
    }
    wake_watcher();
    let deadline = Instant::now() + Duration::from_secs(3);
    while RESTING.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
}

fn person_here() -> bool {
    // SAFETY: the shim takes no pointers.
    let away = unsafe { nf_live_seconds_without_input() };
    away <= AWAY.as_secs_f64()
}

fn others_play() -> bool {
    // SAFETY: the shim takes no pointers and only reads properties.
    unsafe { nf_live_others_play() }
}

fn listen() {
    // SAFETY: the shim takes no pointers. Only the watcher thread calls it.
    unsafe { nf_live_listen_for_play() };
}

fn stop_listening() {
    // SAFETY: the shim takes no pointers. Only the watcher thread calls it.
    unsafe { nf_live_stop_listening_for_play() };
}

#[cfg(test)]
mod tests;
