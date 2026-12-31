//! What the audio callback counts for the app, since the stream locked. The
//! effect cannot know whether Windows underran; it counts only what happened
//! to its own blocks. Platform-neutral. Real-time safe.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

#[derive(Default)]
pub struct Counters {
    /// Blocks whose processing took longer than the block lasts.
    pub late: AtomicU32,
    /// Blocks that could not be processed, so silence played.
    pub refused: AtomicU32,
}

impl Counters {
    /// Starts over, for a stream that locks.
    pub fn reset(&self) {
        self.late.store(0, Ordering::Relaxed);
        self.refused.store(0, Ordering::Relaxed);
    }

    /// Counts the block if `elapsed` is longer than `frames` at `rate` last.
    pub fn note_time(&self, elapsed: Duration, frames: u32, rate: u32) {
        if elapsed.as_nanos() * u128::from(rate) > u128::from(frames) * 1_000_000_000 {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts a refused block, unless it held no sound anyway.
    pub fn note_refused(&self, frames: u32) {
        if frames > 0 {
            self.refused.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_late_only_past_its_own_length() {
        let counters = Counters::default();
        // 480 frames at 48 kHz last 10 ms.
        counters.note_time(Duration::from_millis(10), 480, 48_000);
        counters.note_time(Duration::from_micros(9_999), 480, 48_000);
        assert_eq!(counters.late.load(Ordering::Relaxed), 0);
        counters.note_time(Duration::from_micros(10_001), 480, 48_000);
        assert_eq!(counters.late.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn empty_blocks_are_not_refusals_and_a_new_stream_starts_over() {
        let counters = Counters::default();
        counters.note_refused(0);
        assert_eq!(counters.refused.load(Ordering::Relaxed), 0);
        counters.note_refused(480);
        assert_eq!(counters.refused.load(Ordering::Relaxed), 1);
        counters.reset();
        assert_eq!(counters.refused.load(Ordering::Relaxed), 0);
    }
}
