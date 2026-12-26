//! The state that the page shows, from what the engine and the server say.

use super::contract::{
    FailedItem, FirstContact, Holding, SyncAccount, SyncComputer, SyncQuestion, SyncStatus,
};
use nf_sync::engine::{Answer, Preview, Problem, Question, Reason};
use nf_sync::payload::{DocRef, Document, Kind};
use nf_sync::wire;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const UNREADABLE: &str = "Neutrafi cannot read the file on this computer.";

/// What the last sync left behind.
#[derive(Clone, Default)]
pub(super) struct Outcome {
    pub(super) full: bool,
    failed: Vec<FailedItem>,
    /// Computers with a newer Neutrafi that saved something.
    newer: Option<Vec<String>>,
    pub(super) waiting: usize,
}

impl Outcome {
    pub(super) fn new(problems: &[Problem], waiting: usize) -> Self {
        let mut outcome = Self {
            waiting,
            ..Self::default()
        };
        for problem in problems {
            outcome.add(problem);
        }
        outcome
    }

    /// The files here cannot be used at all.
    pub(super) fn of_this_computer(name: &str, reason: String) -> Self {
        Self {
            failed: vec![FailedItem {
                kind: Kind::Computer,
                name: name.to_owned(),
                reason: sentence(reason),
            }],
            ..Self::default()
        }
    }

    fn add(&mut self, problem: &Problem) {
        let (kind, name, reason) = match problem {
            Problem::Full => return self.full = true,
            Problem::Newer { saved_by, .. } => {
                let newer = self.newer.get_or_insert_default();
                let computer = saved_by.clone().filter(|name| !newer.contains(name));
                return newer.extend(computer);
            }
            Problem::Damaged { doc, name, reason } => {
                let kind = doc.as_ref().map(DocRef::kind);
                (kind, name.clone(), reason.clone())
            }
            Problem::Unreadable(doc) => {
                let name = doc.id().to_owned();
                (Some(doc.kind()), Some(name), UNREADABLE.to_owned())
            }
            Problem::NotSaved { doc, name, reason } => {
                (Some(doc.kind()), Some(name.clone()), reason.clone())
            }
            Problem::TooLarge { doc, name } => {
                let reason = "It is larger than the 1 MB that a sync server takes.";
                (Some(doc.kind()), Some(name.clone()), reason.to_owned())
            }
        };
        self.failed.push(FailedItem {
            // The server cannot say what it is, and most things are profiles.
            kind: kind.unwrap_or(Kind::Profile),
            name: name.unwrap_or_else(|| "Something in the account".to_owned()),
            reason: sentence(reason),
        });
    }

    pub(super) fn status(&self, synced_at_ms: u64) -> SyncStatus {
        if self.full {
            SyncStatus::Full
        } else if !self.failed.is_empty() {
            SyncStatus::SomeFailed {
                failed: self.failed.clone(),
                synced_at_ms,
            }
        } else if let Some(saved_by) = &self.newer {
            SyncStatus::NeedsUpdate {
                saved_by: saved_by.clone(),
                synced_at_ms,
            }
        } else if self.waiting > 0 {
            SyncStatus::WaitingForMeasurement
        } else {
            SyncStatus::UpToDate { synced_at_ms }
        }
    }
}

fn sentence(mut text: String) -> String {
    let first = text.chars().next();
    if let Some(first) = first.filter(char::is_ascii_lowercase) {
        text.replace_range(..1, &first.to_ascii_uppercase().to_string());
    }
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

pub(super) fn first_contact(preview: &Preview) -> FirstContact {
    let settings = |item: &&nf_sync::engine::Item| item.doc.kind() == Kind::Settings;
    let from = preview.account.iter().find(settings);
    FirstContact {
        account: Holding::of(preview.account.iter().map(|item| item.doc.kind())),
        here: Holding::of(preview.here.iter().map(|item| item.doc.kind())),
        settings_from: from.map(|item| item.saved_by.clone()),
    }
}

/// `there`: what the server said last, if it ever did.
pub(super) fn account(
    there: Option<&wire::Account>,
    server_name: &str,
    address: &str,
) -> SyncAccount {
    SyncAccount {
        server_name: server_name.to_owned(),
        address: address.to_owned(),
        sign_in: there.map_or_else(String::new, |there| there.sign_in.clone()),
        account_name: there.and_then(|there| there.account_name.clone()),
        used_bytes: there.map_or(0, |there| there.used_bytes),
        max_bytes: there.map_or(0, |there| there.max_bytes),
    }
}

/// The names that the UI has for the systems.
pub(super) fn platform(system: &str) -> Option<&'static str> {
    match system.to_ascii_lowercase().as_str() {
        "macos" => Some("mac"),
        "windows" => Some("win"),
        "linux" => Some("linux"),
        _ => None,
    }
}

/// What a `computer` document says besides its name, SYNC.md section 3.
#[derive(Default, Deserialize)]
#[serde(default)]
struct About {
    system: String,
    device_id: Option<String>,
}

fn about(computer: &Document) -> About {
    let text = computer.parts.get("computer.json");
    text.and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default()
}

/// The `computer` document of a sign-in.
fn of_device<'a>(computers: &'a [Document], device: &str) -> Option<&'a Document> {
    let is_it = |computer: &&Document| about(computer).device_id.as_deref() == Some(device);
    computers.iter().find(is_it)
}

pub(super) fn computers(
    devices: &[wire::Device],
    computers: &[Document],
    this: &nf_sync::engine::ThisComputer,
) -> Vec<SyncComputer> {
    let show = |device: &wire::Device| {
        let (name, platform) = if device.this {
            (Some(this.name.clone()), platform(&this.system))
        } else {
            // Its name is encrypted. It is not there before its first sync.
            let known = of_device(computers, &device.id);
            let system = known.map(|known| about(known).system);
            (
                known.map(|known| known.name.clone()),
                system.and_then(|system| platform(&system)),
            )
        };
        SyncComputer {
            id: device.id.clone(),
            name,
            platform,
            this: device.this,
            last_seen_at_ms: device.last_seen_at,
        }
    };
    devices.iter().map(show).collect()
}

/// The `computer` documents of the computers that are still signed in. The
/// others keep their document in the account, but offer no sounds.
pub(super) fn signed_in(devices: &[wire::Device], computers: Vec<Document>) -> Vec<Document> {
    let there = |computer: &Document| {
        let device = about(computer).device_id;
        device.is_some_and(|id| devices.iter().any(|device| device.id == id))
    };
    computers.into_iter().filter(there).collect()
}

/// The questions of the engine as the page asks them. A question about many
/// documents is one question.
pub(super) fn questions(
    open: &[Question],
    outputs: impl Fn(&DocRef) -> Vec<String>,
) -> Vec<SyncQuestion> {
    let mut shown = Vec::new();
    for question in open {
        if let Reason::InUse { saved_by } = &question.reason {
            shown.push(SyncQuestion::DeletedInUse {
                id: question_id(&[question]),
                name: question.name.clone(),
                deleted_by: saved_by.clone(),
                outputs: outputs(&question.doc),
            });
        }
    }
    for here in [true, false] {
        let many = many(open, here);
        if !many.is_empty() {
            shown.push(SyncQuestion::LargeDeletion {
                id: question_id(&many),
                count: many.len(),
                here,
            });
        }
    }
    shown
}

fn many(open: &[Question], here: bool) -> Vec<&Question> {
    let belongs = |question: &&Question| match question.reason {
        Reason::InUse { .. } => false,
        Reason::ManyHere { .. } => here,
        Reason::ManyInAccount => !here,
    };
    open.iter().filter(belongs).collect()
}

/// The documents that the question with this id is about. Empty if it is not
/// open any more, or about other documents now.
pub(super) fn asked_about(open: &[Question], id: &str) -> Vec<DocRef> {
    let single = open
        .iter()
        .filter(|question| matches!(question.reason, Reason::InUse { .. }))
        .map(|question| vec![question]);
    let groups = single.chain([many(open, true), many(open, false)]);
    let mut asked = groups.filter(|group| !group.is_empty() && question_id(group) == id);
    let docs = asked.next().unwrap_or_default();
    docs.into_iter()
        .map(|question| question.doc.clone())
        .collect()
}

/// Names exactly these deletions, so that an answer cannot be used for more
/// than the page showed.
fn question_id(questions: &[&Question]) -> String {
    let mut questions = questions.to_vec();
    questions.sort_by_key(|question| &question.doc);
    let mut hash = Sha256::new();
    for question in questions {
        let (kind, reason) = (
            question.doc.kind().as_str(),
            match question.reason {
                Reason::InUse { .. } => "in use",
                Reason::ManyHere { .. } => "here",
                Reason::ManyInAccount => "account",
            },
        );
        hash.update(format!("{reason}/{kind}/{}\n", question.doc.id()));
    }
    let hash = hash.finalize();
    hash.iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl From<super::contract::KeepOrDelete> for Answer {
    fn from(answer: super::contract::KeepOrDelete) -> Self {
        match answer {
            super::contract::KeepOrDelete::Keep => Self::Keep,
            super::contract::KeepOrDelete::Delete => Self::Delete,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eq(id: &str) -> DocRef {
        DocRef::new(Kind::Eq, id).expect("id")
    }

    fn many_here(ids: &[&str]) -> Vec<Question> {
        ids.iter()
            .map(|id| Question {
                doc: eq(id),
                name: (*id).into(),
                reason: Reason::ManyHere {
                    saved_by: "PC".into(),
                },
            })
            .collect()
    }

    #[test]
    fn an_answer_is_only_for_the_deletions_that_were_shown() {
        let open = many_here(&["a", "b", "c", "d"]);
        let shown = questions(&open, |_| Vec::new());
        let [SyncQuestion::LargeDeletion {
            id,
            count: 4,
            here: true,
        }] = &shown[..]
        else {
            panic!("one question: {shown:?}");
        };
        assert_eq!(asked_about(&open, id).len(), 4);
        // One more was deleted while the person thought about it.
        let more = many_here(&["a", "b", "c", "d", "e"]);
        assert_eq!(asked_about(&more, id), []);
    }

    #[test]
    fn the_worst_problem_is_shown_first() {
        let newer = Problem::Newer {
            name: None,
            saved_by: Some("PC".into()),
        };
        let large = Problem::TooLarge {
            doc: eq("a"),
            name: "Bass".into(),
        };
        let status = |problems: &[Problem], waiting| Outcome::new(problems, waiting).status(7);
        assert_eq!(status(&[], 0), SyncStatus::UpToDate { synced_at_ms: 7 });
        assert_eq!(status(&[], 1), SyncStatus::WaitingForMeasurement);
        assert_eq!(
            status(&[newer.clone(), newer.clone()], 1),
            SyncStatus::NeedsUpdate {
                saved_by: vec!["PC".into()],
                synced_at_ms: 7
            }
        );
        assert!(matches!(
            status(&[newer.clone(), large.clone()], 0),
            SyncStatus::SomeFailed { .. }
        ));
        assert_eq!(status(&[newer, large, Problem::Full], 0), SyncStatus::Full);
    }

    #[test]
    fn a_reason_reads_as_a_sentence() {
        assert_eq!(sentence("the disk is full".into()), "The disk is full.");
        assert_eq!(sentence("Ends well.".into()), "Ends well.");
        assert_eq!(sentence("ändert".into()), "ändert.");
    }
}
