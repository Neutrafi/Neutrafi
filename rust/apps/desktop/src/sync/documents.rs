//! The documents of the account, as the engine asks for them.

use super::http::{Failure, Http};
use nf_sync::engine::{Server, ServerError};
use nf_sync::wire::DocumentEntry;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tauri::async_runtime::block_on;

const SHOW_EVERY: Duration = Duration::from_millis(200);

/// Shows how many documents are done, and of how many.
pub(super) type Progress<'a> = Box<dyn FnMut(usize, usize) + 'a>;

pub(super) struct Documents<'a> {
    http: &'a Http,
    key_id: &'a str,
    /// Why the last request failed. The engine only needs less than that.
    pub(super) failure: Option<Failure>,
    count: Option<Count<'a>>,
}

struct Count<'a> {
    show: Progress<'a>,
    shown: Option<Instant>,
    /// The versions that are here already.
    known: BTreeMap<String, u64>,
    uploads: usize,
    /// False while this only looks what is in an account.
    counts: bool,
    done: usize,
    total: usize,
}

impl<'a> Documents<'a> {
    pub(super) fn new(http: &'a Http, key_id: &'a str) -> Self {
        Self {
            http,
            key_id,
            failure: None,
            count: None,
        }
    }

    /// `met`: this computer has synced with the account before.
    pub(super) fn counting(
        mut self,
        known: BTreeMap<String, u64>,
        uploads: usize,
        met: bool,
        show: Progress<'a>,
    ) -> Self {
        self.count = Some(Count {
            show,
            shown: None,
            known,
            uploads,
            counts: met,
            done: 0,
            total: 0,
        });
        self
    }

    fn answer<T>(&mut self, answer: Result<T, Failure>) -> Result<T, ServerError> {
        answer.map_err(|failure| {
            self.failure = Some(failure.clone());
            failure.into()
        })
    }

    fn one_more(&mut self) {
        if let Some(count) = &mut self.count {
            count.done += 1;
            count.show();
        }
    }
}

impl Count<'_> {
    fn listed(&mut self, documents: &[DocumentEntry]) {
        // Nothing to look at first in an empty account.
        self.counts |= documents.is_empty();
        let new = documents
            .iter()
            .filter(|entry| self.known.get(&entry.id) != Some(&entry.version));
        self.total = self.done + new.count() + std::mem::take(&mut self.uploads);
        self.known = documents
            .iter()
            .map(|entry| (entry.id.clone(), entry.version))
            .collect();
        self.show();
    }

    fn show(&mut self) {
        let now = Instant::now();
        let lately = self.shown.is_some_and(|shown| now - shown < SHOW_EVERY);
        if self.counts && self.total > 0 && !lately {
            self.shown = Some(now);
            (self.show)(self.done.min(self.total), self.total);
        }
    }
}

impl Server for Documents<'_> {
    fn list(&mut self) -> Result<Vec<DocumentEntry>, ServerError> {
        let list = block_on(self.http.documents(self.key_id));
        let list = self.answer(list)?.documents;
        if let Some(count) = &mut self.count {
            count.listed(&list);
        }
        Ok(list)
    }

    fn get(&mut self, id: &str) -> Result<(u64, Vec<u8>), ServerError> {
        let document = block_on(self.http.document(self.key_id, id));
        let document = self.answer(document)?;
        self.one_more();
        Ok(document)
    }

    fn put(&mut self, id: &str, version: u64, envelope: &[u8]) -> Result<(), ServerError> {
        let saved = self.http.save_document(self.key_id, id, version, envelope);
        let saved = block_on(saved);
        self.answer(saved)?;
        self.one_more();
        Ok(())
    }
}
