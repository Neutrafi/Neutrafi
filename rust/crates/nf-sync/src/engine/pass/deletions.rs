//! Deletions of a round. They are the only thing that a sync asks about.

use super::{Pass, There};
use crate::engine::state::Remembered;
use crate::engine::{Answer, Change, Question, Reason, SyncError};
use crate::payload::{DocRef, Document, Kind};

pub(super) struct DeletedHere {
    pub(super) id: String,
    pub(super) version: u64,
    pub(super) known: Remembered,
}

pub(super) struct DeletedThere {
    pub(super) there: There,
    pub(super) ours: Document,
}

impl Pass<'_> {
    /// Delete here what was deleted there. Returns what is still open.
    pub(super) fn delete_here(&mut self, count_here: usize) -> Result<Vec<String>, SyncError> {
        let deleted: Vec<(DeletedThere, bool)> = std::mem::take(&mut self.deleted_there)
            .into_iter()
            .map(|deleted| {
                let in_use = self.store.in_use(&deleted.ours.doc);
                (deleted, in_use)
            })
            .collect();
        let answers = self.engine.state.answers.clone();
        let quiet = deleted
            .iter()
            .filter(|(deleted, in_use)| !in_use && !answers.contains_key(&deleted.there.entry.id))
            .count();
        let many = is_most(quiet, count_here);
        let mut open = Vec::new();
        for (DeletedThere { there, ours }, in_use) in deleted {
            let id = there.entry.id.clone();
            let saved_by = there.payload.saved_by.clone();
            let reason = match answers.get(&id) {
                Some(Answer::Keep) => {
                    open.push(id);
                    self.upload(&ours, there.entry.version, there.both_seen)?;
                    continue;
                }
                None if in_use => Reason::InUse { saved_by },
                None if many => Reason::ManyHere { saved_by },
                _ => {
                    match self.store.delete(&ours) {
                        Ok(()) => {
                            self.note_theirs(&there, None);
                            self.report.changes.push(Change::Deleted {
                                previous: ours,
                                saved_by,
                            });
                            self.save()?;
                        }
                        Err(error) => {
                            open.push(id);
                            self.not_written(error, &ours);
                        }
                    }
                    continue;
                }
            };
            self.questions.push(Question {
                doc: ours.doc,
                name: ours.name,
                reason,
            });
        }
        Ok(open)
    }

    /// Delete in the account what was deleted here. Returns what is still open.
    pub(super) fn delete_there(&mut self) -> Result<Vec<String>, SyncError> {
        let deleted = std::mem::take(&mut self.deleted_here);
        let answers = self.engine.state.answers.clone();
        let unasked = |deleted: &&DeletedHere| !answers.contains_key(&deleted.id);
        let state = &self.engine.state;
        // What was deleted before comes back with an old backup of the server.
        let back = deleted
            .iter()
            .filter(|deleted| deleted.known.hash.is_none())
            .count();
        let count_there = back
            + count_personal(
                state
                    .documents
                    .values()
                    .filter(|known| known.hash.is_some() && self.engine.takes_part(&known.doc))
                    .map(|known| &known.doc),
            );
        let many = is_most(deleted.iter().filter(unasked).count(), count_there);
        let mut open = Vec::new();
        for DeletedHere { id, version, known } in deleted {
            match answers.get(&id) {
                Some(Answer::Keep) => {
                    // Without a memory of it, the next round takes it as new.
                    self.engine.state.documents.remove(&id);
                    self.dirty = true;
                    self.again = true;
                }
                None if many => self.questions.push(Question {
                    doc: known.doc,
                    name: known.name,
                    reason: Reason::ManyInAccount,
                }),
                _ => {
                    self.put(&known.doc, &known.name, None, version, known.seen)?;
                    open.push(id);
                }
            }
        }
        Ok(open)
    }
}

/// So many deletions at once are more likely a lost folder than a wish.
fn is_most(deleted: usize, all: usize) -> bool {
    deleted > 3 && deleted * 2 > all
}

/// Without the documents that the app writes about the computers.
pub(super) fn count_personal<'a>(docs: impl Iterator<Item = &'a DocRef>) -> usize {
    docs.filter(|doc| doc.kind() != Kind::Computer).count()
}
