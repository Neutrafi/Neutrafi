//! What the app shows about an account besides a sync: what waits here, how far
//! a sync is, and what was deleted.

use super::{checked_list, Change, Engine, LocalDocuments, Read, ReadError, Server, SyncError};
use crate::payload::{DocRef, Document, Kind};
use crate::wire::DocumentEntry;
use std::collections::{BTreeMap, BTreeSet};

/// A deletion in the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    /// The id on the server, for its older versions.
    pub id: String,
    pub doc: DocRef,
    pub name: String,
    pub deleted_by: String,
    /// For display only, like every time in a payload.
    pub deleted_at_ms: u64,
}

impl Engine {
    /// The key that this engine encrypts with.
    pub fn key_id(&self) -> &str {
        self.keys.key_id()
    }

    /// Whether the first contact is over, so that nothing is left to ask before
    /// a sync changes something.
    pub fn has_met(&self) -> bool {
        self.state.met
    }

    /// How many documents the person changed here since the account last got
    /// them, deletions included.
    pub fn unsynced(&self, here: &LocalDocuments) -> usize {
        // The app writes the `computer` document by itself.
        let counts = |doc: &DocRef| doc.kind() != Kind::Computer && self.takes_part(doc);
        let known = &self.state.documents;
        let mut present: BTreeSet<String> =
            here.unreadable.iter().map(|doc| self.id_of(doc)).collect();
        let mut waiting = 0;
        for document in here.documents.iter().filter(|here| counts(&here.doc)) {
            let id = self.id_of(&document.doc);
            let hash = known.get(&id).and_then(|known| known.hash.as_ref());
            waiting += usize::from(hash != Some(&document.hash()));
            present.insert(id);
        }
        let gone = known.iter().filter(|(id, known)| {
            known.hash.is_some() && counts(&known.doc) && !present.contains(*id)
        });
        waiting + gone.count()
    }

    /// The versions that this computer has read or written, by the id on the
    /// server. What the list says beyond them is new there.
    pub fn versions(&self) -> BTreeMap<String, u64> {
        let documents = self.state.documents.iter();
        documents
            .map(|(id, known)| (id.clone(), known.version))
            .collect()
    }

    /// What a sync changed here before it ended with an error. They are done, so
    /// the person has to hear of them too.
    pub fn take_unreported(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.unreported)
    }

    /// What was deleted in the account since `since_ms`, in the time of the
    /// server, and is not here. Newest first.
    pub fn deleted(
        &mut self,
        server: &mut dyn Server,
        since_ms: u64,
    ) -> Result<Vec<Deleted>, SyncError> {
        let listed = checked_list(server.list()?)?;
        self.forget_cached(&listed);
        let mut deleted = Vec::new();
        for entry in listed.values().filter(|entry| entry.saved_at >= since_ms) {
            let gone = self.state.documents.get(&entry.id).is_some_and(|known| {
                known.hash.is_none()
                    && known.doc.kind() != Kind::Computer
                    && self.takes_part(&known.doc)
            });
            if !gone {
                continue;
            }
            match self.read(entry, server) {
                Ok(Read::Payload(payload)) if payload.parts.is_none() => deleted.push(Deleted {
                    id: entry.id.clone(),
                    doc: payload.doc.clone(),
                    name: payload.name.clone(),
                    deleted_by: payload.saved_by.clone(),
                    deleted_at_ms: payload.saved_at_ms,
                }),
                Err(ReadError::Sync(error)) => return Err(error),
                // It came back, or the next sync reports it.
                _ => {}
            }
        }
        deleted.sort_by_key(|deleted| std::cmp::Reverse(deleted.deleted_at_ms));
        Ok(deleted)
    }

    /// Open an older version that the server gave for `id`. `None` for a
    /// deletion, and for anything that this account did not save under that id
    /// and version. Check the document like every other one before you save it.
    pub fn open_version(&self, id: &str, version: u64, envelope: &[u8]) -> Option<Document> {
        let entry = DocumentEntry {
            id: id.to_owned(),
            version,
            size: envelope.len() as u64,
            saved_at: 0,
        };
        match self.open(&entry, envelope) {
            Ok(Read::Payload(payload)) => payload.document(),
            _ => None,
        }
    }
}
