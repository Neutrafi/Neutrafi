//! Computers and a server in memory. They fail when a test tells them to.

use crate::engine::{
    Answer, Choices, Engine, LocalDocuments, LocalStore, Outcome, Preview, Refused, Report, Server,
    ServerError, SyncError, SyncState, ThisComputer, WriteError,
};
use crate::keys::Seed;
use crate::payload::{DocRef, Document, Kind};
use crate::wire::DocumentEntry;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Ends the "process" after a number of calls. The last one still has its
/// effect, but its answer is lost. After it nothing works until a restart.
#[derive(Clone, Default)]
pub(crate) struct Fuse(Rc<Cell<Option<usize>>>);

impl Fuse {
    pub(crate) fn set(&self, calls: Option<usize>) {
        self.0.set(calls);
    }

    fn is_dead(&self) -> bool {
        self.0.get() == Some(0)
    }

    /// Count a call that had its effect. True if its answer is lost.
    fn burns(&self) -> bool {
        self.0.set(self.0.get().map(|left| left.saturating_sub(1)));
        self.is_dead()
    }
}

const DEAD: &str = "the process ended";

fn part_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Profile => "profile.json",
        Kind::Eq => "eq.json",
        Kind::Microphone => "microphone.json",
        Kind::Settings => "settings.json",
        Kind::Computer => "computer.json",
    }
}

pub(crate) fn eq(id: &str) -> DocRef {
    DocRef::new(Kind::Eq, id).expect("id")
}

/// A file as an app version writes it: `style|id|name|text`.
pub(crate) fn file(style: &str, doc: &DocRef, name: &str, text: &str) -> Document {
    let content = format!("{style}|{}|{name}|{text}", doc.id());
    Document {
        doc: doc.clone(),
        name: name.to_owned(),
        parts: BTreeMap::from([(part_name(doc.kind()).to_owned(), content)]),
    }
}

/// What the person sees in a file.
pub(crate) fn text(document: &Document) -> &str {
    let content = &document.parts[part_name(document.doc.kind())];
    content.splitn(4, '|').nth(3).expect("four fields")
}

pub(crate) struct Files {
    /// How this computer's version of the app writes a file.
    pub(crate) style: String,
    pub(crate) files: BTreeMap<DocRef, Document>,
    pub(crate) unreadable: BTreeSet<DocRef>,
    pub(crate) in_use: BTreeSet<DocRef>,
    pub(crate) busy: bool,
    pub(crate) disk_full: bool,
    /// The person changes this document while a sync writes it.
    pub(crate) edit_before_write: Option<Document>,
    pub(crate) state: Option<String>,
    pub(crate) writes: usize,
    pub(crate) fuse: Fuse,
}

impl Files {
    pub(crate) fn save(&mut self, doc: &DocRef, name: &str, text: &str) {
        let file = file(&self.style, doc, name, text);
        self.files.insert(doc.clone(), file);
    }

    fn may_change(&mut self) -> Result<(), WriteError> {
        if let Some(edited) = self.edit_before_write.take() {
            self.files.insert(edited.doc.clone(), edited);
        }
        if self.fuse.is_dead() {
            return Err(WriteError::Failed(DEAD.into()));
        }
        if self.busy {
            return Err(WriteError::Busy);
        }
        if self.disk_full {
            return Err(WriteError::Failed("the disk is full".into()));
        }
        Ok(())
    }

    fn written<T>(&mut self, value: T) -> Result<T, WriteError> {
        self.writes += 1;
        if self.fuse.burns() {
            return Err(WriteError::Failed(DEAD.into()));
        }
        Ok(value)
    }
}

impl LocalStore for Files {
    fn list(&mut self) -> Result<LocalDocuments, String> {
        if self.fuse.is_dead() {
            return Err(DEAD.into());
        }
        let (unreadable, readable): (Vec<_>, Vec<_>) = self
            .files
            .values()
            .cloned()
            .partition(|document| self.unreadable.contains(&document.doc));
        Ok(LocalDocuments {
            documents: readable,
            unreadable: unreadable
                .into_iter()
                .map(|document| document.doc)
                .collect(),
        })
    }

    fn check(&mut self, document: &Document) -> Result<Document, Refused> {
        let text = text(document);
        if text.starts_with("newer") {
            return Err(Refused::Newer);
        }
        if text.starts_with("invalid") {
            return Err(Refused::Invalid("a filter is not valid".into()));
        }
        Ok(file(&self.style, &document.doc, &document.name, text))
    }

    fn renamed(
        &mut self,
        document: &Document,
        id: &DocRef,
        name: &str,
    ) -> Result<Document, Refused> {
        Ok(file(&self.style, id, name, text(document)))
    }

    fn write(
        &mut self,
        document: &Document,
        expected: Option<&Document>,
    ) -> Result<Document, WriteError> {
        self.may_change()?;
        if self.files.get(&document.doc) != expected {
            return Err(WriteError::Changed);
        }
        self.files.insert(document.doc.clone(), document.clone());
        self.written(document.clone())
    }

    fn delete(&mut self, expected: &Document) -> Result<(), WriteError> {
        self.may_change()?;
        if self.files.get(&expected.doc) != Some(expected) {
            return Err(WriteError::Changed);
        }
        self.files.remove(&expected.doc);
        self.in_use.remove(&expected.doc);
        self.written(())
    }

    fn in_use(&mut self, doc: &DocRef) -> bool {
        self.in_use.contains(doc)
    }

    fn move_uses(&mut self, from: &DocRef, to: &DocRef) -> Result<(), WriteError> {
        self.may_change()?;
        if self.in_use.remove(from) {
            self.in_use.insert(to.clone());
        }
        self.written(())
    }

    fn remember(&mut self, state: &SyncState) -> Result<(), String> {
        if self.fuse.is_dead() {
            return Err(DEAD.into());
        }
        self.state = Some(serde_json::to_string(state).expect("state"));
        if self.fuse.burns() {
            return Err(DEAD.into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Stored {
    pub(crate) version: u64,
    pub(crate) saved_at: u64,
    pub(crate) envelope: Vec<u8>,
}

/// The account on the server.
#[derive(Clone, Default)]
pub(crate) struct Account {
    pub(crate) key_id: String,
    pub(crate) documents: BTreeMap<String, Stored>,
}

#[derive(Default)]
pub(crate) struct Cloud {
    pub(crate) account: Account,
    pub(crate) clock: u64,
    pub(crate) puts: usize,
    pub(crate) gets: usize,
    pub(crate) lists: usize,
    pub(crate) max_documents: Option<usize>,
}

/// One computer's connection.
pub(crate) struct Line {
    pub(crate) cloud: Rc<RefCell<Cloud>>,
    pub(crate) key_id: String,
    pub(crate) fuse: Fuse,
    /// The first list is answered with this older one: others wrote right after
    /// the server had read it.
    pub(crate) old_list: Option<Account>,
}

impl Line {
    fn check(&self) -> Result<(), ServerError> {
        if self.fuse.is_dead() {
            return Err(offline());
        }
        if self.cloud.borrow().account.key_id != self.key_id {
            return Err(ServerError::KeyChanged);
        }
        Ok(())
    }

    fn answer<T>(&self, value: T) -> Result<T, ServerError> {
        if self.fuse.burns() {
            return Err(offline());
        }
        Ok(value)
    }
}

pub(crate) fn offline() -> ServerError {
    ServerError::Unavailable {
        message: "offline".into(),
        retry_after: None,
    }
}

impl Server for Line {
    fn list(&mut self) -> Result<Vec<DocumentEntry>, ServerError> {
        self.check()?;
        let mut cloud = self.cloud.borrow_mut();
        cloud.lists += 1;
        let account = self.old_list.take();
        let documents = &account.as_ref().unwrap_or(&cloud.account).documents;
        self.answer(
            documents
                .iter()
                .map(|(id, stored)| DocumentEntry {
                    id: id.clone(),
                    version: stored.version,
                    size: stored.envelope.len() as u64,
                    saved_at: stored.saved_at,
                })
                .collect(),
        )
    }

    fn get(&mut self, id: &str) -> Result<(u64, Vec<u8>), ServerError> {
        self.check()?;
        let mut cloud = self.cloud.borrow_mut();
        cloud.gets += 1;
        let stored = cloud.account.documents.get(id).cloned();
        let stored = stored.ok_or(ServerError::Changed)?;
        self.answer((stored.version, stored.envelope))
    }

    fn put(&mut self, id: &str, version: u64, envelope: &[u8]) -> Result<(), ServerError> {
        self.check()?;
        let mut cloud = self.cloud.borrow_mut();
        let stored = cloud.account.documents.get(id).map(|stored| stored.version);
        if version != stored.unwrap_or(0) + 1 {
            return Err(ServerError::Changed);
        }
        let count = cloud.account.documents.len();
        if stored.is_none() && cloud.max_documents.is_some_and(|max| count >= max) {
            return Err(ServerError::Full);
        }
        cloud.puts += 1;
        cloud.clock += 1;
        let stored = Stored {
            version,
            saved_at: cloud.clock,
            envelope: envelope.to_vec(),
        };
        cloud.account.documents.insert(id.to_owned(), stored);
        self.answer(())
    }
}

/// A computer with the app. The engine is made again for each sync from what
/// was saved, so every test also covers a restart.
pub(crate) struct Computer {
    pub(crate) this: ThisComputer,
    pub(crate) files: Files,
    pub(crate) seed: Rc<Seed>,
    pub(crate) line: Line,
}

pub(crate) fn both() -> Choices {
    Choices {
        sound: true,
        settings: true,
    }
}

impl Computer {
    pub(crate) fn new(name: &str, seed: &Rc<Seed>, cloud: &Rc<RefCell<Cloud>>) -> Self {
        let fuse = Fuse::default();
        let mut computer = Self {
            this: ThisComputer {
                id: format!("installation-{}", name.replace(' ', "-")),
                name: name.to_owned(),
                system: "linux".into(),
            },
            files: Files {
                style: format!("style-{name}"),
                files: BTreeMap::new(),
                unreadable: BTreeSet::new(),
                in_use: BTreeSet::new(),
                busy: false,
                disk_full: false,
                edit_before_write: None,
                state: None,
                writes: 0,
                fuse: fuse.clone(),
            },
            seed: Rc::clone(seed),
            line: Line {
                cloud: Rc::clone(cloud),
                key_id: seed.keys().expect("keys").key_id().to_owned(),
                fuse,
                old_list: None,
            },
        };
        let own = computer.own_document();
        computer.files.save(&own, name, "outputs");
        computer
    }

    pub(crate) fn own_document(&self) -> DocRef {
        DocRef::new(Kind::Computer, &self.this.id).expect("id")
    }

    pub(crate) fn engine(&self) -> Engine {
        let saved = self.files.state.as_ref().map(|state| {
            serde_json::from_str::<SyncState>(state).expect("a saved state always reads")
        });
        let keys = self.seed.keys().expect("keys");
        Engine::new(keys, self.this.clone(), saved).expect("engine")
    }

    pub(crate) fn try_sync(&mut self) -> Result<Outcome, SyncError> {
        self.engine().sync(&mut self.files, &mut self.line)
    }

    pub(crate) fn preview(&mut self) -> Preview {
        match self.try_sync() {
            Ok(Outcome::FirstContact(preview)) => preview,
            Ok(Outcome::Synced(_)) => panic!("the account was met before"),
            Err(error) => panic!("{error}"),
        }
    }

    pub(crate) fn choose(&mut self, sound: bool, settings: bool) {
        self.engine()
            .choose(&mut self.files, Choices { sound, settings })
            .expect("choose");
    }

    /// Sync, and let both sides come together at the first contact.
    pub(crate) fn sync(&mut self) -> Report {
        for _ in 0..2 {
            match self.try_sync().expect("sync") {
                Outcome::Synced(report) => return report,
                Outcome::FirstContact(_) => self.choose(true, true),
            }
        }
        panic!("the account was met twice")
    }

    pub(crate) fn answer(&mut self, doc: &DocRef, answer: Answer) {
        self.engine()
            .answer(&mut self.files, doc, answer)
            .expect("answer");
    }

    pub(crate) fn save(&mut self, doc: &DocRef, name: &str, text: &str) {
        self.files.save(doc, name, text);
    }

    pub(crate) fn delete(&mut self, doc: &DocRef) {
        self.files.files.remove(doc).expect("a file to delete");
        self.files.in_use.remove(doc);
    }

    /// What the person sees here, without what the app writes about computers.
    pub(crate) fn texts(&self) -> BTreeMap<DocRef, (String, String)> {
        self.files
            .files
            .values()
            .filter(|document| document.doc.kind() != Kind::Computer)
            .map(|document| {
                let shown = (document.name.clone(), text(document).to_owned());
                (document.doc.clone(), shown)
            })
            .collect()
    }

    pub(crate) fn text(&self, doc: &DocRef) -> Option<String> {
        self.files.files.get(doc).map(|file| text(file).to_owned())
    }
}
