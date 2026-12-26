//! One round over all documents: the table in SYNC.md section 7.

mod deletions;

use super::state::{Remembered, Sent};
use super::{
    save_copy, Change, Engine, LocalDocuments, LocalStore, Problem, Question, Read, ReadError,
    Refused, Report, Server, ServerError, SyncError, WriteError,
};
use crate::envelope::EnvelopeError;
use crate::payload::{DocRef, Document, Kind, Payload, Seen};
use crate::wire::DocumentEntry;
use deletions::{count_personal, DeletedHere, DeletedThere};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct Pass<'a> {
    engine: &'a mut Engine,
    store: &'a mut dyn LocalStore,
    server: &'a mut dyn Server,
    report: &'a mut Report,
    /// Versions that this sync uploaded.
    uploads: &'a mut BTreeMap<String, u64>,
    /// Deletions wait for the end of the round, because their number counts.
    deleted_there: Vec<DeletedThere>,
    deleted_here: Vec<DeletedHere>,
    questions: Vec<Question>,
    /// Something is left to do or to confirm, so read the list again.
    again: bool,
    /// The account takes nothing more.
    full: bool,
    /// The state has something that is not saved yet.
    dirty: bool,
}

/// What the account has for a document.
struct There {
    entry: DocumentEntry,
    payload: Arc<Payload>,
    /// What ours takes into account if it replaces this one.
    both_seen: Seen,
}

/// Returns true when both sides are the same, apart from what the report and
/// the open questions name.
pub(super) fn run(
    engine: &mut Engine,
    store: &mut dyn LocalStore,
    server: &mut dyn Server,
    here: LocalDocuments,
    listed: &BTreeMap<String, DocumentEntry>,
    uploads: &mut BTreeMap<String, u64>,
    report: &mut Report,
) -> Result<bool, SyncError> {
    // These describe the last round only.
    report.problems.clear();
    report.waiting = 0;
    let mut pass = Pass {
        engine,
        store,
        server,
        report,
        uploads,
        deleted_there: Vec::new(),
        deleted_here: Vec::new(),
        questions: Vec::new(),
        again: false,
        full: false,
        dirty: false,
    };
    let result = pass.all(here, listed);
    if pass.dirty {
        pass.save()?;
    }
    result?;
    Ok(!pass.again)
}

impl Pass<'_> {
    fn all(
        &mut self,
        here: LocalDocuments,
        listed: &BTreeMap<String, DocumentEntry>,
    ) -> Result<(), SyncError> {
        let mut left_alone = BTreeSet::new();
        let mut ours = BTreeMap::new();
        for document in here.documents {
            let doc = &document.doc;
            let own = doc.kind() != Kind::Computer || self.engine.is_own_computer(doc);
            if !own || !self.engine.takes_part(doc) {
                continue;
            }
            let id = self.engine.id_of(doc);
            if document.has_right_parts() {
                ours.insert(id, document);
            } else {
                self.report.problems.push(Problem::Unreadable(document.doc));
                left_alone.insert(id);
            }
        }
        for doc in here.unreadable {
            if self.engine.takes_part(&doc) {
                left_alone.insert(self.engine.id_of(&doc));
                self.report.problems.push(Problem::Unreadable(doc));
            }
        }
        let count_here = count_personal(ours.values().map(|document| &document.doc));

        // New documents first: one of them may be the copy that another
        // computer made of a document that is in conflict here too.
        let known = &self.engine.state.documents;
        let ids: BTreeSet<&String> = listed
            .keys()
            .chain(known.keys())
            .chain(ours.keys())
            .collect();
        let (new, met): (Vec<String>, Vec<String>) = ids
            .into_iter()
            .filter(|id| !left_alone.contains(*id))
            .cloned()
            .partition(|id| !known.contains_key(id) && !ours.contains_key(id));
        for id in new.into_iter().chain(met) {
            self.one(&id, listed.get(&id), ours.remove(&id))?;
        }

        let mut open = self.delete_here(count_here)?;
        open.extend(self.delete_there()?);
        if self.again {
            // This round left something out. The next one knows what is open.
            return Ok(());
        }
        // An answer is for the question that was asked, not for a later one.
        let answers = self.engine.state.answers.len();
        self.engine.state.answers.retain(|id, _| open.contains(id));
        if self.engine.state.answers.len() != answers
            || self.engine.state.questions != self.questions
        {
            self.engine.state.questions = std::mem::take(&mut self.questions);
            self.dirty = true;
        }
        Ok(())
    }

    fn one(
        &mut self,
        id: &str,
        entry: Option<&DocumentEntry>,
        ours: Option<Document>,
    ) -> Result<(), SyncError> {
        let mut known = self.engine.state.documents.get(id).cloned();
        if known
            .as_ref()
            .is_some_and(|known| !self.engine.takes_part(&known.doc))
        {
            return Ok(());
        }
        let Some(entry) = entry else {
            return self.missing_there(id, known, ours);
        };
        if let Some(known) = &mut known {
            if known.version == entry.version {
                if known.saved_at.is_none() && self.uploads.get(id) == Some(&entry.version) {
                    known.saved_at = Some(entry.saved_at);
                    self.note(id, known.clone());
                }
                // Not the version alone: a server that was restored from a
                // backup gives the same one to another content.
                if known.saved_at == Some(entry.saved_at) {
                    return self.unchanged_there(id, entry, known.clone(), ours);
                }
            }
        }

        let payload = match self.engine.read(entry, self.server) {
            Ok(Read::Payload(payload)) => payload,
            Ok(Read::Newer { name, saved_by }) => {
                self.report.problems.push(Problem::Newer { name, saved_by });
                return Ok(());
            }
            Err(ReadError::Changed) => {
                self.again = true;
                return Ok(());
            }
            Err(ReadError::Damaged(reason)) => {
                let doc = known.map(|known| known.doc);
                self.report.problems.push(Problem::Damaged {
                    doc: doc.or_else(|| ours.as_ref().map(|ours| ours.doc.clone())),
                    name: ours.map(|ours| ours.name),
                    reason,
                });
                return Ok(());
            }
            Err(ReadError::Sync(error)) => return Err(error),
        };
        if !self.engine.takes_part(&payload.doc) {
            return Ok(());
        }
        if payload.doc.kind() == Kind::Computer && !self.engine.is_own_computer(&payload.doc) {
            self.other_computer(entry, &payload);
            return Ok(());
        }

        let mut known = known.unwrap_or_else(|| Remembered::nothing(&payload.doc));
        if let Some(sent) = known.sent.take() {
            let writer = &self.engine.state.writer;
            let is_exact = payload.seen.of(writer) == sent.seen.of(writer);
            // Our upload arrived, only its answer did not. A higher number is of
            // a computer that was set up from a copy of this one.
            if is_exact && payload.seen.covers(&sent.seen) {
                known.seen = sent.seen;
                known.hash = sent.hash;
            }
        }
        if known.seen == payload.seen {
            known.version = entry.version;
            known.saved_at = Some(entry.saved_at);
            self.note(id, known.clone());
            return self.unchanged_there(id, entry, known, ours);
        }
        if known.seen.covers(&payload.seen) {
            // Older than what we had: the server was restored from a backup.
            return match ours {
                Some(ours) => self.upload(&ours, entry.version, known.seen),
                None => {
                    self.deleted_here.push(DeletedHere {
                        id: id.to_owned(),
                        version: entry.version,
                        known,
                    });
                    Ok(())
                }
            };
        }
        let mut both_seen = known.seen.clone();
        both_seen.merge(&payload.seen);
        let there = There {
            entry: entry.clone(),
            payload,
            both_seen,
        };
        self.changed_there(there, &known, ours)
    }

    /// The list is always complete, so the server lost it or never had it. That
    /// is no deletion.
    fn missing_there(
        &mut self,
        id: &str,
        known: Option<Remembered>,
        ours: Option<Document>,
    ) -> Result<(), SyncError> {
        match ours {
            Some(ours) => self.upload(&ours, 0, known.map(|known| known.seen).unwrap_or_default()),
            None => {
                self.engine.state.documents.remove(id);
                self.dirty = true;
                Ok(())
            }
        }
    }

    fn unchanged_there(
        &mut self,
        id: &str,
        entry: &DocumentEntry,
        known: Remembered,
        ours: Option<Document>,
    ) -> Result<(), SyncError> {
        match ours {
            Some(ours) if known.hash.as_ref() != Some(&ours.hash()) => {
                self.upload(&ours, entry.version, known.seen)
            }
            None if known.hash.is_some() => {
                self.deleted_here.push(DeletedHere {
                    id: id.to_owned(),
                    version: entry.version,
                    known,
                });
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn changed_there(
        &mut self,
        there: There,
        known: &Remembered,
        ours: Option<Document>,
    ) -> Result<(), SyncError> {
        // Somebody wrote it without knowing the content that we had, so ours
        // counts as changed: nobody else may have it any more.
        let unrelated = !there.payload.seen.covers(&known.seen);
        let changed_here = unrelated || known.hash != ours.as_ref().map(Document::hash);
        let never_met = known.seen.is_empty();
        let (ours, theirs) = match (ours, there.payload.document()) {
            (None, None) => {
                self.note_theirs(&there, None);
                return Ok(());
            }
            (Some(ours), None) => {
                if changed_here || self.engine.is_own_computer(&ours.doc) {
                    return self.upload(&ours, there.entry.version, there.both_seen);
                }
                self.deleted_there.push(DeletedThere { there, ours });
                return Ok(());
            }
            (ours, Some(theirs)) => (ours, theirs),
        };
        if let Some(ours) = ours
            .as_ref()
            .filter(|ours| self.engine.is_own_computer(&ours.doc))
        {
            // Only written, never taken. Without a change here it stays, or two
            // installations with the same id would write it in turns.
            if changed_here && *ours != theirs {
                return self.upload(ours, there.entry.version, there.both_seen);
            }
            self.note_theirs(&there, Some(ours.hash()));
            return Ok(());
        }

        let theirs = match self.store.check(&theirs) {
            Ok(theirs) => theirs,
            Err(refused) => {
                self.report.problems.push(match refused {
                    Refused::Newer => Problem::Newer {
                        name: Some(theirs.name),
                        saved_by: Some(there.payload.saved_by.clone()),
                    },
                    Refused::Invalid(reason) => Problem::Damaged {
                        doc: Some(theirs.doc),
                        name: Some(theirs.name),
                        reason,
                    },
                });
                return Ok(());
            }
        };
        let Some(ours) = ours else {
            return self.take(&there, &theirs, None);
        };
        // Both as this computer writes them: another version of the app may
        // write the same content in another way.
        if self.store.check(&ours).is_ok_and(|ours| ours == theirs) {
            self.note_theirs(&there, Some(ours.hash()));
            return Ok(());
        }
        let settings = ours.doc.kind() == Kind::Settings;
        if !changed_here || (settings && never_met) {
            self.take(&there, &theirs, Some(ours))
        } else if settings {
            self.upload(&ours, there.entry.version, there.both_seen)
        } else {
            self.keep_both(&there, &theirs, &ours)
        }
    }

    fn take(
        &mut self,
        there: &There,
        theirs: &Document,
        ours: Option<Document>,
    ) -> Result<(), SyncError> {
        match self.store.write(theirs, ours.as_ref()) {
            Ok(stored) => {
                self.note_theirs(there, Some(stored.hash()));
                self.report.changes.push(Change::Taken {
                    document: stored,
                    saved_by: there.payload.saved_by.clone(),
                    previous: ours,
                });
                self.save()
            }
            Err(error) => {
                self.not_written(error, theirs);
                Ok(())
            }
        }
    }

    /// The order matters: at each moment ours is here under one of the two ids,
    /// and what plays does not change.
    fn keep_both(
        &mut self,
        there: &There,
        theirs: &Document,
        ours: &Document,
    ) -> Result<(), SyncError> {
        let name = self.engine.this.name.clone();
        let saved = save_copy(self.store, ours, &name).and_then(|copy| {
            self.store.move_uses(&ours.doc, &copy.doc)?;
            Ok((copy, self.store.write(theirs, Some(ours))?))
        });
        match saved {
            Ok((copy, document)) => {
                self.note_theirs(there, Some(document.hash()));
                self.report
                    .changes
                    .push(Change::KeptBoth { document, copy });
                // The copy is new and has to go to the account.
                self.again = true;
                self.save()
            }
            Err(error) => {
                self.not_written(error, theirs);
                Ok(())
            }
        }
    }

    fn upload(&mut self, ours: &Document, over: u64, seen: Seen) -> Result<(), SyncError> {
        if self.full {
            return Ok(());
        }
        self.put(&ours.doc, &ours.name, Some(ours), over, seen)
    }

    /// Write a document, or a deletion for `None`, over version `over` of the
    /// account. `seen` is what it takes into account.
    fn put(
        &mut self,
        doc: &DocRef,
        name: &str,
        ours: Option<&Document>,
        over: u64,
        mut seen: Seen,
    ) -> Result<(), SyncError> {
        let id = self.engine.id_of(doc);
        let version = over.saturating_add(1);
        self.engine.state.add_write(&mut seen)?;
        let json = Payload {
            doc: doc.clone(),
            name: name.to_owned(),
            saved_at_ms: now_ms(),
            saved_by: self.engine.this.name.clone(),
            seen: seen.clone(),
            parts: ours.map(|ours| ours.parts.clone()),
        }
        .to_json()
        .map_err(|error| SyncError::Store(error.to_string()))?;
        let too_large = Problem::TooLarge {
            doc: doc.clone(),
            name: name.to_owned(),
        };
        let envelope = match self.engine.keys.seal(&id, version, &json) {
            Ok(envelope) => envelope,
            Err(EnvelopeError::Crypto(error)) => return Err(error.into()),
            Err(_) => {
                self.report.problems.push(too_large);
                return Ok(());
            }
        };
        let hash = ours.map(Document::hash);
        // Remember the upload before it is sent. If the answer is lost, the
        // next sync can tell our own write from one of another computer.
        let documents = &mut self.engine.state.documents;
        documents
            .entry(id.clone())
            .or_insert_with(|| Remembered::nothing(doc))
            .sent = Some(Sent {
            seen: seen.clone(),
            hash: hash.clone(),
        });
        self.save()?;
        match self.server.put(&id, version, &envelope) {
            Ok(()) => {
                let known = Remembered {
                    doc: doc.clone(),
                    name: name.to_owned(),
                    version,
                    saved_at: None,
                    seen,
                    hash,
                    sent: None,
                };
                self.note(&id, known);
                self.uploads.insert(id, version);
                self.report.uploaded += 1;
                self.again = true;
                self.save()
            }
            Err(ServerError::Changed) => {
                self.again = true;
                Ok(())
            }
            Err(ServerError::TooLarge) => {
                self.report.problems.push(too_large);
                Ok(())
            }
            Err(ServerError::Full) => {
                if !self.full {
                    self.report.problems.push(Problem::Full);
                }
                self.full = true;
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The document of another computer is only kept for its name and sounds.
    fn other_computer(&mut self, entry: &DocumentEntry, payload: &Arc<Payload>) {
        let computers = &mut self.engine.state.computers;
        match payload.document() {
            Some(document) => computers.insert(entry.id.clone(), document),
            None => computers.remove(&entry.id),
        };
        let there = There {
            entry: entry.clone(),
            payload: Arc::clone(payload),
            both_seen: Seen::default(),
        };
        self.note_theirs(&there, None);
    }

    /// Both sides have what the account has. `hash` is the one of what is here.
    fn note_theirs(&mut self, there: &There, hash: Option<String>) {
        let known = Remembered {
            doc: there.payload.doc.clone(),
            name: there.payload.name.clone(),
            version: there.entry.version,
            saved_at: Some(there.entry.saved_at),
            seen: there.payload.seen.clone(),
            hash,
            sent: None,
        };
        self.note(&there.entry.id, known);
    }

    fn note(&mut self, id: &str, known: Remembered) {
        self.engine.cache.remove(id);
        self.engine.state.documents.insert(id.to_owned(), known);
        self.dirty = true;
    }

    fn save(&mut self) -> Result<(), SyncError> {
        self.engine.save(self.store)?;
        self.dirty = false;
        Ok(())
    }

    fn not_written(&mut self, error: WriteError, document: &Document) {
        match error {
            WriteError::Busy => self.report.waiting += 1,
            WriteError::Changed => self.again = true,
            WriteError::Failed(reason) => self.report.problems.push(Problem::NotSaved {
                doc: document.doc.clone(),
                name: document.name.clone(),
                reason,
            }),
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}
