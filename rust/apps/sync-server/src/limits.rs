//! What the server keeps in memory for a short time: codes and sign-ins that
//! wait for their next step, and counters. Requests without an account fill
//! these, so every map has an upper bound. A full one forgets the entry that
//! ends first: a flood shortens the time that a person has, and does not lock
//! everybody out. A restart forgets all of it.

use std::collections::HashMap;
use std::hash::Hash as Key;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;

use crate::secret::{new_secret, new_user_code, sha256, Hash};

const MINUTE_MS: i64 = 60_000;
const MAX_WAITING: usize = 10_000;
/// RFC 8628: seconds between two questions of a terminal, and what is added
/// each time it asks too early.
pub(crate) const POLL_SECONDS: i64 = 5;
/// How long an unfinished sign-in lasts.
pub(crate) const SIGN_IN_MS: i64 = 10 * MINUTE_MS;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Leaves room for one more of at most `max` entries.
fn make_room<K: Key + Eq + Clone, V>(
    entries: &mut HashMap<K, V>,
    max: usize,
    now: i64,
    ends_at: impl Fn(&V) -> i64,
) {
    if entries.len() < max {
        return;
    }
    entries.retain(|_, entry| ends_at(entry) > now);
    if entries.len() >= max {
        let first = entries.iter().min_by_key(|(_, entry)| ends_at(entry));
        if let Some(key) = first.map(|(key, _)| key.clone()) {
            entries.remove(&key);
        }
    }
}

/// Values that wait for the person who holds their secret. Each can be taken
/// once.
pub(crate) struct Waiting<T> {
    lifetime_ms: i64,
    entries: Mutex<HashMap<Hash, (i64, T)>>,
}

impl<T> Waiting<T> {
    pub(crate) fn new(lifetime_ms: i64) -> Self {
        Self {
            lifetime_ms,
            entries: Mutex::default(),
        }
    }

    /// The secret for `value`.
    pub(crate) fn add(&self, value: T, now: i64) -> Result<String> {
        let secret = new_secret()?;
        let mut entries = locked(&self.entries);
        make_room(&mut entries, MAX_WAITING, now, |(ends_at, _)| *ends_at);
        entries.insert(sha256(secret.as_bytes()), (now + self.lifetime_ms, value));
        Ok(secret)
    }

    pub(crate) fn forget_old(&self, now: i64) {
        locked(&self.entries).retain(|_, (ends_at, _)| *ends_at > now);
    }

    pub(crate) fn take(&self, secret: &str, now: i64) -> Option<T> {
        let (ends_at, value) = locked(&self.entries).remove(&sha256(secret.as_bytes()))?;
        (ends_at > now).then_some(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Connect { account: i64 },
    Refuse,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Poll {
    Decided(Decision),
    Pending,
    TooFast,
    Expired,
}

struct Terminal {
    user_code: Hash,
    ends_at: i64,
    decision: Option<Decision>,
    next_poll_at: i64,
    interval_ms: i64,
}

/// Terminals that wait until a person enters their code on the page.
#[derive(Default)]
pub(crate) struct Terminals(Mutex<HashMap<Hash, Terminal>>);

/// Fewer than [`MAX_WAITING`]: with 40 bits in a code, a guess must not find
/// one that is in use.
const MAX_TERMINALS: usize = 1_000;

impl Terminals {
    /// The device code and the user code.
    pub(crate) fn add(&self, now: i64) -> Result<(String, String)> {
        let (device_code, user_code) = (new_secret()?, new_user_code()?);
        let mut terminals = locked(&self.0);
        make_room(&mut terminals, MAX_TERMINALS, now, |terminal| {
            terminal.ends_at
        });
        terminals.insert(
            sha256(device_code.as_bytes()),
            Terminal {
                user_code: sha256(user_code.as_bytes()),
                ends_at: now + SIGN_IN_MS,
                decision: None,
                next_poll_at: now,
                interval_ms: POLL_SECONDS * 1000,
            },
        );
        Ok((device_code, user_code))
    }

    pub(crate) fn forget_old(&self, now: i64) {
        locked(&self.0).retain(|_, terminal| terminal.ends_at > now);
    }

    pub(crate) fn is_waiting(&self, user_code: &str, now: i64) -> bool {
        let user_code = sha256(user_code.as_bytes());
        locked(&self.0)
            .values()
            .any(|terminal| terminal.waits_with(&user_code, now))
    }

    /// False if no terminal waits with this code any more.
    pub(crate) fn decide(&self, user_code: &str, decision: Decision, now: i64) -> bool {
        let user_code = sha256(user_code.as_bytes());
        let mut terminals = locked(&self.0);
        let Some(terminal) = terminals
            .values_mut()
            .find(|terminal| terminal.waits_with(&user_code, now))
        else {
            return false;
        };
        terminal.decision = Some(decision);
        true
    }

    pub(crate) fn poll(&self, device_code: &str, now: i64) -> Poll {
        let key = sha256(device_code.as_bytes());
        let mut terminals = locked(&self.0);
        let Some(terminal) = terminals.get_mut(&key).filter(|t| t.ends_at > now) else {
            return Poll::Expired;
        };
        let too_fast = now < terminal.next_poll_at;
        if too_fast {
            terminal.interval_ms += POLL_SECONDS * 1000;
        }
        terminal.next_poll_at = now + terminal.interval_ms;
        match terminal.decision {
            _ if too_fast => Poll::TooFast,
            None => Poll::Pending,
            Some(decision) => {
                terminals.remove(&key);
                Poll::Decided(decision)
            }
        }
    }
}

impl Terminal {
    fn waits_with(&self, user_code: &Hash, now: i64) -> bool {
        self.user_code == *user_code && self.ends_at > now && self.decision.is_none()
    }
}

/// Counts to `max` for each key, then says no until the minute is over.
pub(crate) struct PerMinute<K> {
    max: u32,
    counts: Mutex<HashMap<K, (i64, u32)>>,
}

impl<K: Key + Eq + Clone> PerMinute<K> {
    pub(crate) fn new(max: u32) -> Self {
        Self {
            max,
            counts: Mutex::default(),
        }
    }

    /// Takes one, or gives the seconds to wait.
    pub(crate) fn take(&self, key: K, now: i64) -> Result<(), i64> {
        let mut counts = locked(&self.counts);
        if !counts.contains_key(&key) {
            make_room(&mut counts, MAX_WAITING, now, |(ends_at, _)| *ends_at);
        }
        let (ends_at, count) = counts.entry(key).or_insert((now + MINUTE_MS, 0));
        if *ends_at <= now {
            (*ends_at, *count) = (now + MINUTE_MS, 0);
        }
        if *count >= self.max {
            return Err((*ends_at - now + 999) / 1000);
        }
        *count += 1;
        Ok(())
    }

    pub(crate) fn forget_old(&self, now: i64) {
        locked(&self.counts).retain(|_, (ends_at, _)| *ends_at > now);
    }

    /// Gives back one that should not count.
    pub(crate) fn give_back(&self, key: &K) {
        if let Some((_, count)) = locked(&self.counts).get_mut(key) {
            *count = count.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_value_can_be_taken_once_and_not_too_late() {
        let waiting = Waiting::new(60_000);
        let secret = waiting.add("a", 0).expect("random");
        assert_eq!(waiting.take("something else", 1), None);
        assert_eq!(waiting.take(&secret, 59_999), Some("a"));
        assert_eq!(waiting.take(&secret, 59_999), None);
        let late = waiting.add("b", 0).expect("random");
        assert_eq!(waiting.take(&late, 60_000), None);
    }

    #[test]
    fn strangers_can_neither_fill_the_memory_nor_lock_anybody_out() {
        let waiting = Waiting::new(MINUTE_MS);
        let first = waiting.add((), 0).expect("random");
        let second = waiting.add((), 1).expect("random");
        for _ in 0..MAX_WAITING - 1 {
            waiting.add((), 2).expect("random");
        }
        assert_eq!(locked(&waiting.entries).len(), MAX_WAITING);
        assert_eq!(waiting.take(&first, 3), None, "the oldest made room");
        assert_eq!(waiting.take(&second, 3), Some(()));

        let limit = PerMinute::new(1);
        for key in 0..=MAX_WAITING {
            assert_eq!(limit.take(key, key as i64), Ok(()));
        }
        assert_eq!(locked(&limit.counts).len(), MAX_WAITING);
        assert!(limit.take(MAX_WAITING, 0).is_err(), "it still counts");

        let terminals = Terminals::default();
        let (first, _) = terminals.add(0).expect("random");
        let (second, _) = terminals.add(1).expect("random");
        for _ in 0..MAX_TERMINALS - 1 {
            terminals.add(2).expect("random");
        }
        assert_eq!(locked(&terminals.0).len(), MAX_TERMINALS);
        assert_eq!(terminals.poll(&first, 3), Poll::Expired);
        assert_eq!(terminals.poll(&second, 3), Poll::Pending);
    }

    #[test]
    fn a_limit_ends_with_its_minute_and_counts_each_key_alone() {
        let limit = PerMinute::new(2);
        assert_eq!(limit.take("a", 0), Ok(()));
        assert_eq!(limit.take("a", 1), Ok(()));
        assert_eq!(limit.take("a", 30_001), Err(30));
        assert_eq!(limit.take("b", 30_001), Ok(()));
        limit.give_back(&"a");
        assert_eq!(limit.take("a", 30_001), Ok(()));
        assert_eq!(limit.take("a", 60_000), Ok(()));
    }

    #[test]
    fn a_terminal_gets_its_answer_once_and_slows_down_when_told() {
        let terminals = Terminals::default();
        let (device_code, user_code) = terminals.add(0).expect("random");
        assert_eq!(terminals.poll(&device_code, 0), Poll::Pending);
        assert_eq!(terminals.poll(&device_code, 4_999), Poll::TooFast);
        // Now ten seconds apart.
        assert_eq!(terminals.poll(&device_code, 14_998), Poll::TooFast);
        assert_eq!(terminals.poll(&device_code, 29_998), Poll::Pending);
        assert!(terminals.is_waiting(&user_code, 30_000));
        let yes = Decision::Connect { account: 7 };
        assert!(terminals.decide(&user_code, yes, 30_000));
        // Nobody can change the answer afterwards.
        assert!(!terminals.decide(&user_code, Decision::Refuse, 30_000));
        assert_eq!(terminals.poll(&device_code, 60_000), Poll::Decided(yes));
        assert_eq!(terminals.poll(&device_code, 90_000), Poll::Expired);
    }

    #[test]
    fn a_terminal_code_ends_after_ten_minutes() {
        let terminals = Terminals::default();
        let (device_code, user_code) = terminals.add(0).expect("random");
        assert!(!terminals.is_waiting(&user_code, SIGN_IN_MS));
        assert!(!terminals.decide(&user_code, Decision::Refuse, SIGN_IN_MS));
        assert_eq!(terminals.poll(&device_code, SIGN_IN_MS), Poll::Expired);
    }
}
