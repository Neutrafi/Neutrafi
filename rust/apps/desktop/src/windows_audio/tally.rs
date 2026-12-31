//! What the effects counted since launch, from the state file of every output.
//! Each effect counts from 0 again when its stream locks, so only what is new
//! in a report is added. Windows underruns are not in it: an effect cannot see
//! them.

use super::platform::Platform;
use nf_audio_windows::state::EffectState;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Totals since launch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub late: u64,
    pub refused: u64,
    /// Times an effect faulted and passed sound through.
    pub faults: u64,
}

/// What one report said last.
#[derive(Clone, Copy, Default)]
struct Seen {
    late: u32,
    refused: u32,
    faulted: bool,
}

#[derive(Default)]
pub struct Tally {
    seen: HashMap<PathBuf, Seen>,
    /// Set by the first look. What was on disk then happened before this launch.
    started: bool,
    counts: Counts,
}

impl Tally {
    /// Takes in one look at the state files.
    pub fn observe(&mut self, reports: impl IntoIterator<Item = (PathBuf, EffectState)>) {
        for (path, state) in reports {
            let now = Seen {
                late: state.late_blocks,
                refused: state.refused_blocks,
                faulted: state.fault.is_some(),
            };
            let before = self.seen.insert(path, now);
            if !self.started {
                continue;
            }
            let before = before.unwrap_or_default();
            // A count that went down started over.
            let new = |now: u32, before: u32| u64::from(now.checked_sub(before).unwrap_or(now));
            self.counts.late += new(now.late, before.late);
            self.counts.refused += new(now.refused, before.refused);
            self.counts.faults += u64::from(now.faulted && !before.faulted);
        }
        self.started = true;
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }
}

static TALLY: Mutex<Option<Tally>> = Mutex::new(None);

fn tally() -> MutexGuard<'static, Option<Tally>> {
    TALLY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads every state file in `state_dir`. One that cannot be read now is read
/// at the next look.
pub fn look(platform: &dyn Platform, state_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(state_dir) else {
        return;
    };
    let reports: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "json"))
        .filter_map(|path| {
            let state = platform.read_state(&path).ok()??;
            Some((path, state))
        })
        .collect();
    tally().get_or_insert_default().observe(reports);
}

/// The totals since launch.
pub fn counts() -> Counts {
    tally().as_ref().map_or_else(Counts::default, Tally::counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(late: u32, refused: u32, fault: bool) -> (PathBuf, EffectState) {
        let state = EffectState {
            late_blocks: late,
            refused_blocks: refused,
            fault: fault.then(|| "processing fault".to_string()),
            ..EffectState::unlocked()
        };
        (PathBuf::from("a.json"), state)
    }

    #[test]
    fn only_what_happened_since_launch_is_counted() {
        let mut tally = Tally::default();
        // Left on disk by an earlier run.
        tally.observe([report(9, 9, true)]);
        assert_eq!(tally.counts(), Counts::default());
        tally.observe([report(11, 9, true)]);
        tally.observe([report(11, 9, true)]);
        assert_eq!(
            tally.counts(),
            Counts {
                late: 2,
                refused: 0,
                faults: 0
            }
        );
        // The stream locked again, and then faulted.
        tally.observe([report(1, 0, false)]);
        tally.observe([report(1, 2, true)]);
        assert_eq!(
            tally.counts(),
            Counts {
                late: 3,
                refused: 2,
                faults: 1
            }
        );
    }

    #[test]
    fn an_output_set_up_later_counts_from_zero() {
        let mut tally = Tally::default();
        tally.observe([]);
        tally.observe([report(4, 0, false)]);
        assert_eq!(tally.counts().late, 4);
    }
}
