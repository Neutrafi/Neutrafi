//! Letting a computer in, SYNC.md section 5.1, from both sides. The steps and
//! the cryptography are in `nf_sync::join`; this carries the messages.
//!
//! The server is asked again and again for all requests, and each answer moves a
//! request on by one step. So a lost answer or a sleeping computer changes
//! nothing: the next look continues.

use super::contract::{JoinEnd, JoinHere, JoinRequest};
use super::http::{Failure, Http};
use super::now_ms;
use nf_sync::join::{
    Introduction, JoinError, NewComputer, NewComputerConfirmed, NewComputerNumber, OtherComputer,
    OtherComputerNumber, TIME_LIMIT,
};
use nf_sync::keys::Seed;
use nf_sync::wire::Join;
use std::collections::{BTreeMap, BTreeSet};
use tauri::async_runtime::block_on;

/// This computer asks to be let in.
pub(super) struct Asking {
    /// The request on the server.
    id: String,
    /// The clock of the server is not needed for it.
    ends_at_ms: u64,
    step: Step,
}

enum Step {
    Waiting(NewComputer),
    Compare {
        state: NewComputerNumber,
        /// Our message to the other computer, until the server has it.
        reveal: String,
    },
    Confirmed {
        state: NewComputerConfirmed,
        number: String,
        reveal: String,
    },
    Ended(JoinEnd),
}

impl Asking {
    pub(super) fn new(http: &Http, introduction: Introduction) -> Result<Self, Failure> {
        let (state, request) = NewComputer::ask(introduction).map_err(|error| {
            tracing::warn!("sync cannot make a request: {error}");
            Failure::Nonsense
        })?;
        Ok(Self {
            id: block_on(http.ask_to_join(request))?,
            ends_at_ms: ends_at_ms(),
            step: Step::Waiting(state),
        })
    }

    pub(super) fn is_open(&self) -> bool {
        !matches!(self.step, Step::Ended(_))
    }

    pub(super) fn show(&self) -> JoinHere {
        let ends_at_ms = self.ends_at_ms;
        match &self.step {
            Step::Waiting(_) => JoinHere::Waiting { ends_at_ms },
            Step::Compare { state, .. } => JoinHere::Compare {
                number: state.number().to_owned(),
                ends_at_ms,
            },
            Step::Confirmed { number, .. } => JoinHere::Confirmed {
                number: number.clone(),
                ends_at_ms,
            },
            Step::Ended(reason) => JoinHere::Ended { reason: *reason },
        }
    }

    /// End a request whose time is over, also without a connection.
    pub(super) fn check_time(&mut self) {
        if self.is_open() && now_ms() >= self.ends_at_ms {
            self.step = Step::Ended(JoinEnd::TimedOut);
        }
    }

    pub(super) fn end(&mut self, http: &Http, reason: JoinEnd) {
        if self.is_open() {
            // Without it, the other computer waits until the time is over.
            let _ = block_on(http.end_join(&self.id));
            self.step = Step::Ended(reason);
        }
    }

    /// The person compared the number here.
    pub(super) fn answer(&mut self, http: &Http, same: bool) {
        if !same {
            return self.end(http, JoinEnd::NotTheSame);
        }
        // Only a number that is on the screen can be confirmed.
        self.step = match self.take_step() {
            Step::Compare { state, reveal } => Step::Confirmed {
                number: state.number().to_owned(),
                state: state.person_said_yes(),
                reveal,
            },
            other => other,
        };
    }

    /// Go on with what the server has. `key_id` is asked for when the other
    /// computer sent the key. `Some` is that key: this computer is let in.
    pub(super) fn look(
        &mut self,
        http: &Http,
        joins: &[Join],
        key_id: impl FnOnce() -> Result<Option<String>, Failure>,
    ) -> Result<Option<Seed>, Failure> {
        self.check_time();
        if !self.is_open() {
            return Ok(None);
        }
        let Some(join) = joins.iter().find(|join| join.id == self.id && join.mine) else {
            // Somebody said no on the other computer, or signed this one out.
            self.step = Step::Ended(JoinEnd::Refused);
            return Ok(None);
        };
        if let (Step::Waiting(_), Some(answer)) = (&self.step, &join.answer) {
            let Step::Waiting(state) = self.take_step() else {
                return Ok(None);
            };
            match state.take_answer(answer) {
                Ok((state, reveal)) => self.step = Step::Compare { state, reveal },
                Err(error) => self.end_with(http, &error),
            }
        }
        if let Step::Compare { reveal, .. } | Step::Confirmed { reveal, .. } = &self.step {
            match &join.reveal {
                None => block_on(http.join_message(&self.id, "reveal", reveal))?,
                Some(theirs) if theirs != reveal => {
                    self.end(http, JoinEnd::NotTheSame);
                    return Ok(None);
                }
                Some(_) => {}
            }
        }
        let (Step::Confirmed { .. }, Some(grant)) = (&self.step, &join.grant) else {
            return Ok(None);
        };
        let key_id = key_id()?.ok_or(Failure::Nonsense)?;
        let Step::Confirmed { state, .. } = self.take_step() else {
            return Ok(None);
        };
        match state.take_grant(grant, &key_id) {
            Ok(seed) => {
                let _ = block_on(http.end_join(&self.id));
                Ok(Some(seed))
            }
            Err(error) => {
                self.end_with(http, &error);
                Ok(None)
            }
        }
    }

    /// The steps of `nf_sync::join` use up the state before them.
    fn take_step(&mut self) -> Step {
        std::mem::replace(&mut self.step, Step::Ended(JoinEnd::NotTheSame))
    }

    fn end_with(&mut self, http: &Http, error: &JoinError) {
        tracing::warn!("a request to be let in ended: {error}");
        let _ = block_on(http.end_join(&self.id));
        self.step = Step::Ended(match error {
            JoinError::TimedOut => JoinEnd::TimedOut,
            _ => JoinEnd::NotTheSame,
        });
    }
}

fn ends_at_ms() -> u64 {
    now_ms() + TIME_LIMIT.as_millis() as u64
}

/// Other computers ask to be let in.
#[derive(Default)]
pub(super) struct Asked {
    open: BTreeMap<String, Request>,
    /// Requests that ended here. The server may go on to list them.
    over: BTreeSet<String>,
}

struct Request {
    device_id: String,
    ends_at_ms: u64,
    message: String,
    step: Look,
}

enum Look {
    /// The person has not looked at it.
    Asked,
    /// Our answer is out. The number needs the next message of the other one.
    Answered {
        state: OtherComputer,
        answer: String,
    },
    Compare(OtherComputerNumber),
    /// The person said yes. This is the key, encrypted for the other computer.
    Granted(String),
}

impl Asked {
    pub(super) fn any_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Without a connection nobody else says that a request is over.
    pub(super) fn check_time(&mut self) {
        let now = now_ms();
        self.open.retain(|_, request| now < request.ends_at_ms);
    }

    pub(super) fn show(&self) -> Vec<JoinRequest> {
        let show = |(id, request): (&String, &Request)| match &request.step {
            Look::Asked | Look::Answered { .. } => Some(JoinRequest::Asked {
                id: id.clone(),
                computer_id: request.device_id.clone(),
            }),
            Look::Compare(state) => Some(JoinRequest::Compare {
                id: id.clone(),
                number: state.number().to_owned(),
                name: state.introduction().name.clone(),
                platform: match super::view::platform(&state.introduction().system) {
                    Some(platform) => platform.to_owned(),
                    None => state.introduction().system.clone(),
                },
            }),
            Look::Granted(_) => None,
        };
        self.open.iter().filter_map(show).collect()
    }

    /// The person chose to look at a request. Before this, nothing answers it.
    pub(super) fn look_at(&mut self, http: &Http, id: &str) -> Result<(), Failure> {
        let request = self.open.get_mut(id).ok_or(Failure::Gone)?;
        if !matches!(request.step, Look::Asked) {
            return Ok(());
        }
        let Ok((state, answer)) = OtherComputer::answer(&request.message) else {
            self.end(http, id);
            return Err(Failure::Nonsense);
        };
        let sent = block_on(http.join_message(id, "answer", &answer));
        if sent.as_ref().is_err_and(Failure::is_refused) {
            // Another computer of the account answered first, or it is over.
            self.close(id);
            return Err(Failure::Gone);
        }
        // Without a connection the next look sends it again.
        request.step = Look::Answered { state, answer };
        Ok(())
    }

    /// The person compared the number, or does not want the request at all.
    pub(super) fn answer(
        &mut self,
        http: &Http,
        id: &str,
        same: bool,
        seed: &Seed,
    ) -> Result<(), Failure> {
        if !same {
            self.end(http, id);
            return Ok(());
        }
        let request = self.open.remove(id).ok_or(Failure::Gone)?;
        let Look::Compare(state) = request.step else {
            // No number was on the screen, so nobody can have compared it.
            self.open.insert(id.to_owned(), request);
            return Err(Failure::Gone);
        };
        let Ok(grant) = state.person_said_yes(seed) else {
            self.end(http, id);
            return Err(Failure::Gone);
        };
        let step = Look::Granted(grant);
        self.open.insert(id.to_owned(), Request { step, ..request });
        self.send_grant(http, id)
    }

    fn send_grant(&mut self, http: &Http, id: &str) -> Result<(), Failure> {
        let Some(Request {
            step: Look::Granted(grant),
            ..
        }) = self.open.get(id)
        else {
            return Ok(());
        };
        match block_on(http.join_message(id, "grant", grant)) {
            Err(failure) if !failure.is_refused() => Err(failure),
            // It is there now, or it was, or the other computer gave up.
            _ => {
                self.close(id);
                Ok(())
            }
        }
    }

    /// End the requests of a computer that is signed out.
    pub(super) fn forget_computer(&mut self, device: &str) {
        let of_it =
            |(id, request): (&String, &Request)| (request.device_id == device).then(|| id.clone());
        let ids: Vec<String> = self.open.iter().filter_map(of_it).collect();
        for id in ids {
            self.close(&id);
        }
    }

    pub(super) fn look(&mut self, http: &Http, joins: &[Join]) -> Result<(), Failure> {
        let theirs: BTreeMap<&str, &Join> = joins
            .iter()
            .filter(|join| !join.mine)
            .map(|join| (join.id.as_str(), join))
            .collect();
        self.open.retain(|id, _| theirs.contains_key(id.as_str()));
        self.over.retain(|id| theirs.contains_key(id.as_str()));
        for (id, join) in theirs {
            let Some(request) = self.open.get(id) else {
                // One with an answer belongs to the computer that gave it.
                if join.answer.is_none() && !self.over.contains(id) {
                    let request = Request {
                        device_id: join.device_id.clone(),
                        ends_at_ms: ends_at_ms(),
                        message: join.request.clone(),
                        step: Look::Asked,
                    };
                    self.open.insert(id.to_owned(), request);
                }
                continue;
            };
            match &request.step {
                Look::Asked if join.answer.is_some() => self.close(id),
                Look::Asked | Look::Compare(_) => {}
                Look::Granted(_) => self.send_grant(http, id)?,
                Look::Answered { answer, .. } => match (&join.answer, &join.reveal) {
                    (None, _) => block_on(http.join_message(id, "answer", answer))?,
                    (Some(given), _) if given != answer => self.close(id),
                    (Some(_), Some(reveal)) => self.take_reveal(http, id, reveal),
                    (Some(_), None) => {}
                },
            }
        }
        Ok(())
    }

    fn take_reveal(&mut self, http: &Http, id: &str, reveal: &str) {
        let Some(request) = self.open.remove(id) else {
            return;
        };
        let Look::Answered { state, .. } = request.step else {
            return;
        };
        match state.take_reveal(reveal) {
            Ok(state) => {
                let step = Look::Compare(state);
                self.open.insert(id.to_owned(), Request { step, ..request });
            }
            Err(error) => {
                tracing::warn!("a request to be let in ended: {error}");
                self.end(http, id);
            }
        }
    }

    fn end(&mut self, http: &Http, id: &str) {
        let _ = block_on(http.end_join(id));
        self.close(id);
    }

    fn close(&mut self, id: &str) {
        self.open.remove(id);
        self.over.insert(id.to_owned());
    }
}
