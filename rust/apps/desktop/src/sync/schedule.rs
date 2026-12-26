//! When to sync, SYNC.md section 7. Only times go in and out, so that a test
//! does not have to wait.

use std::time::{Duration, Instant};

const AFTER_START: Duration = Duration::from_secs(3);
const AFTER_CHANGE: Duration = Duration::from_secs(5);
/// Changes without a pause sync at least this often.
const CHANGES_AT_LEAST: Duration = Duration::from_secs(60);
const USUAL: Duration = Duration::from_secs(5 * 60);
/// Something waits, for example for the end of a measurement.
const SOON: Duration = Duration::from_secs(60);
/// Changing between two windows is not a reason to ask each time.
const AFTER_FOCUS: Duration = Duration::from_secs(10);
/// Between two looks at an open request.
pub(super) const POLL: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });
/// Between two looks whether another computer asks, while a window could show it.
pub(super) const WATCH: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 20_000 });
const AFTER_ERRORS: [Duration; 5] = [
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(30 * 60),
];

pub(super) struct Schedule {
    /// `None`: only a new sign-in helps.
    round: Option<Instant>,
    last: Option<Instant>,
    /// The first change that no sync has seen, and when to look at them.
    change: Option<(Instant, Instant)>,
    failures: usize,
    /// After an error nothing but the person makes a request before this.
    hold: Option<Hold>,
}

struct Hold {
    until: Instant,
    /// The server said so. A new look at the window does not change that.
    firm: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Due {
    Round,
    /// Look whether something changed here.
    Change,
}

impl Schedule {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            round: Some(now + AFTER_START),
            last: None,
            change: None,
            failures: 0,
            hold: None,
        }
    }

    pub(super) fn now(&mut self, now: Instant) {
        self.round = Some(now);
    }

    pub(super) fn changed(&mut self, now: Instant) {
        let first = self.change.map_or(now, |(first, _)| first);
        let due = (now + AFTER_CHANGE).min(first + CHANGES_AT_LEAST);
        self.change = Some((first, due));
    }

    pub(super) fn change_seen(&mut self) {
        self.change = None;
    }

    pub(super) fn focus(&mut self, now: Instant) {
        if self.hold.as_ref().is_some_and(|hold| hold.firm) {
            return;
        }
        let next = self.last.map_or(now, |last| now.max(last + AFTER_FOCUS));
        self.round = self.round.map(|round| round.min(next));
    }

    /// `soon`: something is left to do.
    pub(super) fn succeeded(&mut self, now: Instant, soon: bool) {
        self.ended(now, if soon { SOON } else { USUAL });
        self.failures = 0;
        self.hold = None;
    }

    /// `firm`: the server is there and has a problem, or asks to wait.
    pub(super) fn failed(&mut self, now: Instant, retry_after: Option<Duration>, firm: bool) {
        let ladder = AFTER_ERRORS[self.failures.min(AFTER_ERRORS.len() - 1)];
        let wait = retry_after.unwrap_or(ladder);
        self.ended(now, wait);
        self.failures += 1;
        let until = now + wait;
        self.hold = Some(Hold { until, firm });
    }

    pub(super) fn stop(&mut self) {
        self.round = None;
        self.change = None;
    }

    fn ended(&mut self, now: Instant, wait: Duration) {
        self.last = Some(now);
        self.round = Some(now + wait);
        self.change = None;
    }

    /// When to call [`Self::due`].
    pub(super) fn next(&self) -> Option<Instant> {
        let change = self.change_due();
        self.round.into_iter().chain(change).min()
    }

    fn change_due(&self) -> Option<Instant> {
        self.round?;
        let (_, due) = self.change?;
        Some(self.hold.as_ref().map_or(due, |hold| due.max(hold.until)))
    }

    pub(super) fn due(&self, now: Instant) -> Option<Due> {
        if self.round.is_some_and(|round| round <= now) {
            Some(Due::Round)
        } else if self.change_due().is_some_and(|change| change <= now) {
            Some(Due::Change)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const MINUTE: Duration = Duration::from_secs(60);

    fn after(schedule: &Schedule, now: Instant) -> Duration {
        schedule.next().expect("a next time") - now
    }

    #[test]
    fn a_sync_follows_the_start_and_then_comes_every_five_minutes() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        assert_eq!(after(&schedule, now), 3 * SECOND);
        assert_eq!(schedule.due(now + 2 * SECOND), None);
        assert_eq!(schedule.due(now + 3 * SECOND), Some(Due::Round));
        schedule.succeeded(now, false);
        assert_eq!(after(&schedule, now), 5 * MINUTE);
        schedule.succeeded(now, true);
        assert_eq!(after(&schedule, now), MINUTE);
    }

    #[test]
    fn a_change_waits_for_five_quiet_seconds_but_not_for_ever() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        schedule.succeeded(now, false);
        schedule.changed(now);
        assert_eq!(after(&schedule, now), 5 * SECOND);
        schedule.changed(now + 3 * SECOND);
        assert_eq!(schedule.due(now + 5 * SECOND), None);
        assert_eq!(schedule.due(now + 8 * SECOND), Some(Due::Change));
        // Somebody moves a slider for two minutes.
        for second in 4..120 {
            schedule.changed(now + second * SECOND);
        }
        assert_eq!(after(&schedule, now), MINUTE);
        schedule.change_seen();
        assert_eq!(after(&schedule, now), 5 * MINUTE);
    }

    #[test]
    fn errors_wait_longer_each_time() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        for minutes in [1, 2, 5, 15, 30, 30] {
            schedule.failed(now, None, false);
            assert_eq!(after(&schedule, now), minutes * MINUTE);
            // A change does not go around it.
            schedule.changed(now);
            assert_eq!(after(&schedule, now), minutes * MINUTE);
        }
        schedule.failed(now, Some(7 * SECOND), true);
        assert_eq!(after(&schedule, now), 7 * SECOND);
        schedule.succeeded(now, false);
        schedule.failed(now, None, false);
        assert_eq!(after(&schedule, now), MINUTE, "it starts anew");
    }

    #[test]
    fn a_look_at_the_window_syncs_unless_the_server_asked_to_wait() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        schedule.succeeded(now, false);
        schedule.focus(now + SECOND);
        assert_eq!(after(&schedule, now), 10 * SECOND);
        schedule.failed(now, None, false);
        schedule.focus(now + 20 * SECOND);
        assert_eq!(after(&schedule, now), 20 * SECOND);
        schedule.failed(now, Some(MINUTE), true);
        schedule.focus(now + 20 * SECOND);
        assert_eq!(after(&schedule, now), MINUTE);
        // The person asks for it.
        schedule.now(now + 20 * SECOND);
        assert_eq!(after(&schedule, now), 20 * SECOND);
    }

    #[test]
    fn nothing_happens_once_the_computer_is_signed_out() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        schedule.changed(now);
        schedule.stop();
        schedule.changed(now);
        schedule.focus(now);
        assert_eq!(schedule.next(), None);
    }
}
