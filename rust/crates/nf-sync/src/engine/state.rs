//! What a computer remembers between two syncs.

use super::{Answer, Question};
use crate::payload::{DocRef, Document, Kind, Seen};
use crate::{hex, random, CryptoError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The switches of this computer. The `computer` documents always sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// Profiles, EQs and microphone files.
    pub sound: bool,
    pub settings: bool,
}

impl Choices {
    pub(crate) fn include(self, kind: Kind) -> bool {
        match kind {
            Kind::Profile | Kind::Eq | Kind::Microphone => self.sound,
            Kind::Settings => self.settings,
            Kind::Computer => true,
        }
    }
}

/// Everything the engine has to know after a restart. The app saves it as JSON
/// and does not look inside. Without it, this computer meets the account for
/// the first time again, which loses nothing.
#[derive(Clone, Serialize, Deserialize)]
pub struct SyncState {
    pub(super) key_id: String,
    /// Names the writes of this state in [`Seen`]. A new state gets a new one,
    /// because it does not know the numbers that were used.
    pub(super) writer: String,
    writes: u64,
    /// Whether the person knows what is in the account, or it was empty.
    pub(super) met: bool,
    pub(super) choices: Choices,
    /// By the id on the server.
    pub(super) documents: BTreeMap<String, Remembered>,
    pub(super) computers: BTreeMap<String, Document>,
    pub(super) questions: Vec<Question>,
    pub(super) answers: BTreeMap<String, Answer>,
}

/// One document right after the last sync.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Remembered {
    pub(super) doc: DocRef,
    /// For the list of deleted items, once the document is gone.
    pub(super) name: String,
    /// 0 before the first sync.
    pub(super) version: u64,
    /// When the server saved the version. Not known right after an upload.
    pub(super) saved_at: Option<u64>,
    pub(super) seen: Seen,
    /// Hash of the content **here**, not of the one in the account: this
    /// computer may write the same document in another way, and would take its
    /// own way of writing for a change. `None`: there was no document here.
    pub(super) hash: Option<String>,
    /// An upload without an answer yet. If it arrived, it is not a change of
    /// another computer.
    pub(super) sent: Option<Sent>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Sent {
    pub(super) seen: Seen,
    pub(super) hash: Option<String>,
}

impl Remembered {
    pub(super) fn nothing(doc: &DocRef) -> Self {
        Self {
            doc: doc.clone(),
            name: String::new(),
            version: 0,
            saved_at: None,
            seen: Seen::default(),
            hash: None,
            sent: None,
        }
    }
}

impl SyncState {
    pub(super) fn for_key(key_id: &str, saved: Option<Self>) -> Result<Self, CryptoError> {
        // A new start keeps the switches of this computer.
        let choices = saved.as_ref().map(|state| state.choices);
        match saved.filter(|state| state.key_id == key_id) {
            Some(state) => Ok(state),
            None => Ok(Self {
                key_id: key_id.to_owned(),
                writer: hex(&random::<8>()?),
                writes: 0,
                met: false,
                choices: choices.unwrap_or(Choices {
                    sound: true,
                    settings: true,
                }),
                documents: BTreeMap::new(),
                computers: BTreeMap::new(),
                questions: Vec::new(),
                answers: BTreeMap::new(),
            }),
        }
    }

    pub(super) fn choose(&mut self, choices: Choices, is_here: &[&DocRef]) {
        let turned_on = |kind| choices.include(kind) && !self.choices.include(kind);
        self.documents.retain(|_, known| match known.doc.kind() {
            // As if they met the account for the first time: it wins.
            kind @ Kind::Settings => !turned_on(kind),
            // What went away while the switch was off comes back. It must not
            // look like a deletion on the other computers.
            kind => !turned_on(kind) || known.hash.is_none() || is_here.contains(&&known.doc),
        });
        if self.choices != choices {
            self.questions.clear();
            self.answers.clear();
        }
        self.choices = choices;
        self.met = true;
    }

    /// Add a new write of this computer. The gap before its number is random, so
    /// that a copy of this state on another computer never gives the same one.
    pub(super) fn add_write(&mut self, seen: &mut Seen) -> Result<(), CryptoError> {
        let gap = u64::from(u32::from_le_bytes(random()?));
        let last = self.writes.max(seen.of(&self.writer));
        self.writes = last.saturating_add(1 + gap);
        seen.add(&self.writer, self.writes);
        Ok(())
    }
}
