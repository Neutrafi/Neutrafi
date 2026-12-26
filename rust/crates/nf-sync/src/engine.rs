//! Keeping the documents of a computer and an account the same, SYNC.md
//! section 7.
//!
//! The engine decides; the app brings the two sides: a [`LocalStore`] for the
//! files and a [`Server`] for HTTP. Both are called from one thread and may
//! block. A sync may end anywhere, also in the middle of a call: the next one
//! goes on, and nothing is lost.

mod account;
mod copies;
mod pass;
mod state;

pub use account::Deleted;
pub(crate) use copies::save_copy;
pub use state::{Choices, SyncState};

use crate::keys::Keys;
use crate::payload::{DocRef, Document, Kind, Payload};
use crate::wire::DocumentEntry;
use crate::{hex, random, CryptoError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

/// A server that changes all the time ends a sync after this many rounds. The
/// next one goes on.
const MAX_PASSES: usize = 8;
/// More than any account can hold.
const MAX_LISTED: usize = 20_000;

/// The files of this computer.
pub trait LocalStore {
    /// Every document of this computer that syncs, with the `computer` document
    /// of this one, and the ones that cannot be read. **What is missing here
    /// was deleted by the person**, so fail if a folder cannot be read. The
    /// same file must give the same text each time.
    fn list(&mut self) -> Result<LocalDocuments, String>;

    /// Validate a document like an import and return it as this computer would
    /// store it. Writes nothing.
    fn check(&mut self, document: &Document) -> Result<Document, Refused>;

    /// Whether the document of this computer says the same as `theirs`, which is
    /// checked. Another version of the app may write the same content in another
    /// way. A store whose files hold the time of the last change leaves it out.
    fn same(&mut self, ours: &Document, theirs: &Document) -> bool {
        self.check(ours).is_ok_and(|ours| ours == *theirs)
    }

    /// The same content with another id and name, also inside the parts. Writes
    /// nothing.
    fn renamed(
        &mut self,
        document: &Document,
        id: &DocRef,
        name: &str,
    ) -> Result<Document, Refused>;

    /// Replace a document with all its parts, or make a new one, and return it as
    /// [`Self::list`] returns it from now on.
    /// Do nothing and answer [`WriteError::Changed`] unless the document here
    /// is still `expected`; `None` stands for no document. The person may have
    /// changed it since the list.
    fn write(
        &mut self,
        document: &Document,
        expected: Option<&Document>,
    ) -> Result<Document, WriteError>;

    /// Delete a document that is still `expected`. An output that uses it plays
    /// without it from now on.
    fn delete(&mut self, expected: &Document) -> Result<(), WriteError>;

    /// Whether an output, or anything else here, uses the document.
    fn in_use(&mut self, doc: &DocRef) -> bool;

    /// Let everything that uses `from` use `to`, which has the same content.
    fn move_uses(&mut self, from: &DocRef, to: &DocRef) -> Result<(), WriteError>;

    /// Save what the engine has to know after a restart, as a whole or not at
    /// all.
    fn remember(&mut self, state: &SyncState) -> Result<(), String>;
}

#[derive(Default)]
pub struct LocalDocuments {
    pub documents: Vec<Document>,
    /// Files that are there and cannot be read. They are left alone.
    pub unreadable: Vec<DocRef>,
}

/// Why a document of another computer cannot be used here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A part has a newer schema version than this app reads.
    Newer,
    /// Not valid, with the reason for the person.
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// Not now: a measurement, a level check or a blind test runs.
    Busy,
    /// The document here is not the expected one any more.
    Changed,
    /// For example a full disk, with the reason for the person.
    Failed(String),
}

/// The documents of the account, SYNC.md section 6.3. Every request carries the
/// `key_id`. The app bounds the size of an answer and the time it waits.
pub trait Server {
    fn list(&mut self) -> Result<Vec<DocumentEntry>, ServerError>;
    /// The version and the envelope.
    fn get(&mut self, id: &str) -> Result<(u64, Vec<u8>), ServerError>;
    fn put(&mut self, id: &str, version: u64, envelope: &[u8]) -> Result<(), ServerError>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ServerError {
    /// `409 version`, or `404` for a document of the list.
    #[error("The account changed during the sync. Neutrafi tries again.")]
    Changed,
    /// `413 too_large`
    #[error("This is too large to sync.")]
    TooLarge,
    /// `507 full`
    #[error("The storage of the account is full. Delete something to make room.")]
    Full,
    /// `409 key_changed`: this computer has to be let in again.
    #[error("Another computer made a new start. Let this computer in again.")]
    KeyChanged,
    /// `401 signed_out`
    #[error("This computer is signed out. Sign in again to sync.")]
    SignedOut,
    /// No connection, `429`, `5xx`, or an answer that makes no sense.
    #[error("{message}")]
    Unavailable {
        message: String,
        retry_after: Option<Duration>,
    },
}

/// Why a sync ended early. What it did before stays done.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// The files here could not be listed, or the state could not be saved.
    #[error("{0}")]
    Store(String),
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// This installation of Neutrafi.
#[derive(Clone, Debug)]
pub struct ThisComputer {
    /// The id of its `computer` document.
    pub id: String,
    pub name: String,
    /// `macos`, `windows` or `linux`
    pub system: String,
}

impl ThisComputer {
    /// An id for an installation that has none yet. The app keeps it.
    pub fn new_id() -> Result<String, CryptoError> {
        random::<8>().map(|bytes| hex(&bytes))
    }
}

pub enum Outcome {
    /// The account holds something and this computer has not met it yet.
    /// Nothing was changed. Show both sides, then call [`Engine::choose`] and
    /// sync again.
    FirstContact(Preview),
    Synced(Report),
}

/// What is on both sides, without deletions.
#[derive(Default)]
pub struct Preview {
    pub here: Vec<Item>,
    pub account: Vec<Item>,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub doc: DocRef,
    pub name: String,
    pub saved_by: String,
}

#[derive(Default)]
pub struct Report {
    pub changes: Vec<Change>,
    pub problems: Vec<Problem>,
    /// Changes of other computers that wait for the end of a measurement.
    pub waiting: usize,
    /// How many documents went to the account.
    pub uploaded: usize,
    /// False if the account changed all the time. Sync again soon.
    pub complete: bool,
}

/// What a sync changed on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A document is new here or has another content. To go back, save
    /// `previous` like an edit of the person.
    Taken {
        document: Document,
        saved_by: String,
        previous: Option<Document>,
    },
    Deleted {
        previous: Document,
        saved_by: String,
    },
    /// Two computers changed the document. `document` came from the account,
    /// `copy` is what was here and what plays here.
    KeptBoth { document: Document, copy: Document },
}

/// Something that did not sync. The rest did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Saved by a newer Neutrafi. Neither applied nor replaced.
    Newer {
        name: Option<String>,
        saved_by: Option<String>,
    },
    /// The document in the account cannot be opened, or is not valid. It is
    /// neither applied nor replaced.
    Damaged {
        doc: Option<DocRef>,
        name: Option<String>,
        reason: String,
    },
    /// The file here cannot be read. It is left alone.
    Unreadable(DocRef),
    /// This computer could not write the document, for example because the disk
    /// is full.
    NotSaved {
        doc: DocRef,
        name: String,
        reason: String,
    },
    TooLarge {
        doc: DocRef,
        name: String,
    },
    /// The account has no room for more.
    Full,
}

/// A deletion that waits for the person. The app gets the open ones from
/// [`Engine::questions`], also after a restart, and answers with
/// [`Engine::answer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub doc: DocRef,
    pub name: String,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Deleted on `saved_by`, but in use here.
    InUse { saved_by: String },
    /// Deleted on `saved_by`, together with most of what is here. Ask once for
    /// all of these.
    ManyHere { saved_by: String },
    /// Gone here, together with most of what the account has. Ask once for all
    /// of these.
    ManyInAccount,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Delete it on this computer and in the account.
    Delete,
    /// Keep it on this computer and in the account.
    Keep,
}

/// What the server gave for one document.
#[derive(Clone)]
enum Read {
    Payload(Arc<Payload>),
    Newer {
        name: Option<String>,
        saved_by: Option<String>,
    },
}

/// Something that was read but not remembered, so that the next pass does not
/// read it again: a preview, what waits for an answer, and what this version or
/// this computer does not use. It ends with the app, so an update reads the
/// documents of a newer version again.
struct Cached {
    version: u64,
    saved_at: u64,
    size: u64,
    read: Read,
}

const MAX_CACHED_BYTES: u64 = 32 * 1024 * 1024;

/// Syncs one computer with one account.
pub struct Engine {
    keys: Keys,
    this: ThisComputer,
    state: SyncState,
    cache: BTreeMap<String, Cached>,
    /// See [`Self::take_unreported`].
    unreported: Vec<Change>,
}

impl Engine {
    /// `saved` is what [`LocalStore::remember`] saved last. If it belongs to
    /// another key, this computer meets the account for the first time.
    pub fn new(
        keys: Keys,
        this: ThisComputer,
        saved: Option<SyncState>,
    ) -> Result<Self, CryptoError> {
        let state = SyncState::for_key(keys.key_id(), saved)?;
        Ok(Self {
            keys,
            this,
            state,
            cache: BTreeMap::new(),
            unreported: Vec::new(),
        })
    }

    pub fn choices(&self) -> Choices {
        self.state.choices
    }

    /// Set what syncs on this computer: the answer to
    /// [`Outcome::FirstContact`], and the two switches later. What is off is
    /// ignored in both directions. Settings that are turned on take the ones of
    /// the account, so ask first.
    pub fn choose(
        &mut self,
        store: &mut dyn LocalStore,
        choices: Choices,
    ) -> Result<(), SyncError> {
        let here = store.list().map_err(SyncError::Store)?;
        let is_here: Vec<&DocRef> = here
            .documents
            .iter()
            .map(|document| &document.doc)
            .chain(&here.unreadable)
            .collect();
        self.state.choose(choices, &is_here);
        self.save(store)
    }

    /// Deletions that wait for the person.
    pub fn questions(&self) -> &[Question] {
        &self.state.questions
    }

    /// Answer a question. The next sync acts on it, whenever that is.
    pub fn answer(
        &mut self,
        store: &mut dyn LocalStore,
        doc: &DocRef,
        answer: Answer,
    ) -> Result<(), SyncError> {
        self.state.questions.retain(|question| question.doc != *doc);
        self.state.answers.insert(self.id_of(doc), answer);
        self.save(store)
    }

    /// The `computer` documents of the other computers, for their names and for
    /// the sounds they offer.
    pub fn computers(&self) -> impl Iterator<Item = &Document> {
        self.state.computers.values()
    }

    /// Exchange everything that changed. What was done before an error stays
    /// done, and [`Self::take_unreported`] names it.
    pub fn sync(
        &mut self,
        store: &mut dyn LocalStore,
        server: &mut dyn Server,
    ) -> Result<Outcome, SyncError> {
        let mut report = Report::default();
        match self.sync_into(store, server, &mut report) {
            Ok(Some(preview)) => Ok(Outcome::FirstContact(preview)),
            Ok(None) => Ok(Outcome::Synced(report)),
            Err(error) => {
                self.unreported.append(&mut report.changes);
                Err(error)
            }
        }
    }

    fn sync_into(
        &mut self,
        store: &mut dyn LocalStore,
        server: &mut dyn Server,
        report: &mut Report,
    ) -> Result<Option<Preview>, SyncError> {
        // Uploads of this sync. The list that follows names their time.
        let mut uploads = BTreeMap::new();
        for _ in 0..MAX_PASSES {
            let here = store.list().map_err(SyncError::Store)?;
            let listed = checked_list(server.list()?)?;
            self.forget_cached(&listed);
            if !self.state.met {
                if !listed.is_empty() {
                    match self.preview(here, &listed, server)? {
                        Some(preview) => return Ok(Some(preview)),
                        None => continue,
                    }
                }
                self.state.met = true;
                self.save(store)?;
            }
            if pass::run(self, store, server, here, &listed, &mut uploads, report)? {
                report.complete = true;
                break;
            }
        }
        Ok(None)
    }

    fn save(&self, store: &mut dyn LocalStore) -> Result<(), SyncError> {
        store.remember(&self.state).map_err(SyncError::Store)
    }

    fn id_of(&self, doc: &DocRef) -> String {
        self.keys.document_id(doc.kind().as_str(), doc.id())
    }

    fn is_own_computer(&self, doc: &DocRef) -> bool {
        doc.kind() == Kind::Computer && doc.id() == self.this.id
    }

    /// Whether this computer syncs the document at all.
    fn takes_part(&self, doc: &DocRef) -> bool {
        self.state.choices.include(doc.kind()) && doc.fits(&self.this.system)
    }

    /// `None` if the account changed in the meantime.
    fn preview(
        &mut self,
        here: LocalDocuments,
        listed: &BTreeMap<String, DocumentEntry>,
        server: &mut dyn Server,
    ) -> Result<Option<Preview>, SyncError> {
        let mut preview = Preview {
            here: here
                .documents
                .into_iter()
                .map(|document| Item {
                    doc: document.doc,
                    name: document.name,
                    saved_by: self.this.name.clone(),
                })
                .collect(),
            account: Vec::new(),
            problems: here
                .unreadable
                .into_iter()
                .map(Problem::Unreadable)
                .collect(),
        };
        for entry in listed.values() {
            match self.read(entry, server) {
                Ok(Read::Payload(payload)) if payload.parts.is_some() => {
                    preview.account.push(Item {
                        doc: payload.doc.clone(),
                        name: payload.name.clone(),
                        saved_by: payload.saved_by.clone(),
                    });
                }
                Ok(Read::Payload(_)) => {}
                Ok(Read::Newer { name, saved_by }) => {
                    preview.problems.push(Problem::Newer { name, saved_by });
                }
                Err(ReadError::Changed) => return Ok(None),
                Err(ReadError::Damaged(reason)) => preview.problems.push(Problem::Damaged {
                    doc: None,
                    name: None,
                    reason,
                }),
                Err(ReadError::Sync(error)) => return Err(error),
            }
        }
        Ok(Some(preview))
    }

    /// Get, open and check a document of the list.
    fn read(&mut self, entry: &DocumentEntry, server: &mut dyn Server) -> Result<Read, ReadError> {
        if let Some(cached) = self.cache.get(&entry.id) {
            return Ok(cached.read.clone());
        }
        let (version, envelope) = match server.get(&entry.id) {
            Ok(answer) => answer,
            Err(ServerError::Changed) => return Err(ReadError::Changed),
            Err(error) => return Err(ReadError::Sync(error.into())),
        };
        if version != entry.version {
            return Err(ReadError::Changed);
        }
        let read = self.open(entry, &envelope)?;
        let cached: u64 = self.cache.values().map(|cached| cached.size).sum();
        let size = envelope.len() as u64;
        if cached + size <= MAX_CACHED_BYTES {
            let cached = Cached {
                version,
                saved_at: entry.saved_at,
                size,
                read: read.clone(),
            };
            self.cache.insert(entry.id.clone(), cached);
        }
        Ok(read)
    }

    fn open(&self, entry: &DocumentEntry, envelope: &[u8]) -> Result<Read, ReadError> {
        use crate::envelope::EnvelopeError;
        use crate::payload::PayloadError;
        let json = match self.keys.open(&entry.id, entry.version, envelope) {
            Ok(json) => json,
            Err(EnvelopeError::Newer) => {
                return Ok(Read::Newer {
                    name: None,
                    saved_by: None,
                })
            }
            Err(EnvelopeError::Crypto(error)) => return Err(ReadError::Sync(error.into())),
            Err(error) => return Err(ReadError::Damaged(error.to_string())),
        };
        let damaged = || ReadError::Damaged(PayloadError::Damaged.to_string());
        match Payload::from_json(&json) {
            // Every write in an account says what it has seen, itself included.
            Ok(payload) if self.id_of(&payload.doc) == entry.id && !payload.seen.is_empty() => {
                Ok(Read::Payload(Arc::new(payload)))
            }
            Err(PayloadError::Newer { name, saved_by }) => Ok(Read::Newer { name, saved_by }),
            _ => Err(damaged()),
        }
    }

    /// Keep only what is still the current version in the account.
    fn forget_cached(&mut self, listed: &BTreeMap<String, DocumentEntry>) {
        self.cache.retain(|id, cached| {
            listed.get(id).is_some_and(|entry| {
                (entry.version, entry.saved_at) == (cached.version, cached.saved_at)
            })
        });
    }
}

enum ReadError {
    /// The account changed since the list.
    Changed,
    Damaged(String),
    Sync(SyncError),
}

/// The list by id. The server is not trusted, so check what it says.
fn checked_list(
    documents: Vec<DocumentEntry>,
) -> Result<BTreeMap<String, DocumentEntry>, ServerError> {
    let count = documents.len();
    let listed: BTreeMap<_, _> = documents
        .into_iter()
        .filter(|entry| crate::wire::is_hex_id(&entry.id) && entry.version > 0)
        .map(|entry| (entry.id.clone(), entry))
        .collect();
    if listed.len() != count || count > MAX_LISTED {
        return Err(ServerError::Unavailable {
            message: "The sync server gave a wrong answer. Check its address.".to_owned(),
            retry_after: None,
        });
    }
    Ok(listed)
}

#[cfg(test)]
pub(crate) mod tests;
