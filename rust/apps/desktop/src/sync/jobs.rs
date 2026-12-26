//! What the person does. Each of these runs on the thread that syncs, between
//! two requests of a sync.

use super::contract::{DeletedItem, KeepOrDelete};
use super::documents::Documents;
use super::http::{Failure, SHORT_TIME};
use super::joining::Asking;
use super::notices::What;
use super::now_ms;
use super::view;
use super::worker::Worker;
use crate::CommandError;
use nf_sync::engine::{Choices, Refused, SyncError, WriteError};
use nf_sync::join::Introduction;
use nf_sync::keys::{RecoveryKeyError, Seed};
use nf_sync::payload::Document;
use std::time::{Duration, Instant};
use tauri::async_runtime::block_on;

/// How long the server keeps old versions.
const KEPT_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// And how many. A server that lists more gets no more questions.
const KEPT_VERSIONS: usize = 20;
const SIGN_OUT_TIME: Duration = Duration::from_secs(30);

pub(super) type Done<T = ()> = Result<T, CommandError>;

fn refuse<T>(code: &str, message: impl Into<String>) -> Done<T> {
    Err(CommandError::new(code, message))
}

fn here(message: impl Into<String>) -> CommandError {
    CommandError::new("sync.failed", message)
}

fn not_written(error: WriteError) -> CommandError {
    here(match error {
        WriteError::Busy => "A measurement or a test runs. Try again when it has ended.".to_owned(),
        WriteError::Changed => {
            "It changed in the meantime, so Neutrafi left it as it is.".to_owned()
        }
        WriteError::Failed(reason) => reason,
    })
}

impl From<SyncError> for CommandError {
    fn from(error: SyncError) -> Self {
        here(error.to_string())
    }
}

impl Worker {
    // --- Signing out ---

    /// Everything stays on this computer and in the account.
    pub(super) fn sign_out(&mut self) -> Done {
        let device = self.account.device_id.clone();
        if let Err(failure) = block_on(self.http.sign_out(&device, SHORT_TIME)) {
            // The token stays in the account until another computer removes it.
            tracing::warn!("the sync server does not know of the sign-out: {failure:?}");
        }
        self.leave()
    }

    pub(super) fn delete_account(&mut self) -> Done {
        block_on(self.http.delete_account())?;
        self.leave()
    }

    fn leave(&mut self) -> Done {
        self.folder.forget_account().map_err(|error| {
            here(format!(
                "Neutrafi could not remove the sign-in from this computer: {error}"
            ))
        })?;
        self.over = true;
        self.control.left();
        Ok(())
    }

    pub(super) fn sign_out_computer(&mut self, id: &str) -> Done {
        if id == self.account.device_id {
            return self.sign_out();
        }
        match block_on(self.http.sign_out(id, SIGN_OUT_TIME)) {
            Err(failure) if !failure.is_refused() => return Err(failure.into()),
            // It is signed out now, or it was before.
            _ => {}
        }
        // The server ends the request of that computer, too.
        self.asked.forget_computer(id);
        self.page.devices.retain(|device| device.id != id);
        Ok(())
    }

    // --- The key ---

    /// The key that this computer and the account have.
    fn seed(&self) -> Done<Seed> {
        match self.account.seed().filter(|_| self.fits) {
            Some(seed) => Ok(seed),
            None => refuse("sync.locked", "This computer does not have the key yet."),
        }
    }

    pub(super) fn recovery_key(&self) -> Done<String> {
        Ok(self.seed()?.recovery_key().to_string())
    }

    pub(super) fn recovery_key_saved(&mut self) -> Done {
        self.seed()?;
        self.account.recovery_key_saved = true;
        self.save()
    }

    fn save(&self) -> Done {
        let saved = self.folder.save_account(&self.account);
        saved.map_err(|error| here(format!("The sign-in could not be saved: {error}")))
    }

    pub(super) fn join_ask(&mut self) -> Done {
        if self.fits || self.asking.as_ref().is_some_and(Asking::is_open) {
            return Ok(());
        }
        let introduction = Introduction {
            name: self.this.name.clone(),
            system: self.this.system.clone(),
        };
        let asking = Asking::new(&self.http, introduction)?;
        if !self.account.locked {
            // The person knows now that the key changed.
            self.account.locked = true;
            self.save()?;
        }
        self.asking = Some(asking);
        Ok(())
    }

    pub(super) fn join_answer(&mut self, same: bool) -> Done {
        match &mut self.asking {
            Some(asking) => {
                asking.answer(&self.http, same);
                Ok(())
            }
            None => Err(Failure::Gone.into()),
        }
    }

    pub(super) fn request_look(&mut self, id: &str) -> Done {
        self.seed()?;
        Ok(self.asked.look_at(&self.http, id)?)
    }

    pub(super) fn request_answer(&mut self, id: &str, same: bool) -> Done {
        let seed = self.seed()?;
        Ok(self.asked.answer(&self.http, id, same, &seed)?)
    }

    pub(super) fn use_recovery_key(&mut self, typed: &str) -> Done {
        let seed = match Seed::from_recovery_key(typed) {
            Ok(seed) => seed,
            Err(error) => {
                let code = match error {
                    RecoveryKeyError::Length => "sync.key_incomplete",
                    RecoveryKeyError::Mistake => "sync.key_wrong",
                };
                return refuse(code, error.to_string());
            }
        };
        let keys = seed.keys().map_err(|error| here(error.to_string()))?;
        let there = block_on(self.http.account())?;
        if there.key_id.is_some_and(|key_id| key_id != keys.key_id()) {
            return refuse(
                "sync.key_other_account",
                "This key belongs to another account.",
            );
        }
        if let Some(asking) = &mut self.asking {
            asking.end(&self.http, super::contract::JoinEnd::Refused);
        }
        self.unlock(&seed, true).map_err(here)?;
        // The page goes on once it is known what the account holds.
        self.round();
        Ok(())
    }

    /// SYNC.md section 5.2. Nothing on any computer is deleted.
    pub(super) fn start_new(&mut self) -> Done {
        let there = block_on(self.http.account())?;
        let id_of = |seed: &Seed| match seed.keys() {
            Ok(keys) => Ok(keys.key_id().to_owned()),
            Err(error) => Err(here(error.to_string())),
        };
        // One from before, if its answer was lost.
        let next = match self.account.next_seed() {
            Some(seed) => seed,
            None => Seed::generate().map_err(|error| here(error.to_string()))?,
        };
        let next_id = id_of(&next)?;
        // Saved first: after the next line nobody else has this key.
        self.account.next_seed = Some(next.recovery_key().to_string());
        self.save()?;
        let done = match there.key_id {
            Some(old) if old == next_id => Ok(()),
            Some(old) => block_on(self.http.reset(&old, &next_id)),
            None => block_on(self.http.claim(&next_id)),
        };
        match done {
            Err(failure) if failure.is_key_changed() => {
                return refuse(
                    "sync.failed",
                    "Another computer started anew a moment ago. Ask it to let this one in.",
                )
            }
            done => done?,
        }
        if let Some(asking) = &mut self.asking {
            asking.end(&self.http, super::contract::JoinEnd::Refused);
        }
        self.asked.clear();
        self.unlock(&next, false).map_err(here)?;
        self.schedule.now(Instant::now());
        Ok(())
    }

    // --- Every day ---

    pub(super) fn first_contact(&mut self, app_settings: bool) -> Done {
        let (Some(engine), Some(preview)) = (&mut self.engine, &self.preview) else {
            // Answered already, for example in another window.
            return Ok(());
        };
        let choices = Choices {
            sound: true,
            // Without settings in the account there was nothing to choose, and
            // the ones of this computer go there.
            settings: app_settings || preview.settings_from.is_none(),
        };
        engine.choose(&mut *self.files, choices)?;
        self.preview = None;
        self.round();
        Ok(())
    }

    pub(super) fn set_kinds(&mut self, sound: bool, settings: bool) -> Done {
        let engine = self.engine.as_mut().filter(|engine| engine.has_met());
        let Some(engine) = engine.filter(|_| self.fits) else {
            return refuse(
                "sync.not_ready",
                "This works after the first sync with the account.",
            );
        };
        engine.choose(&mut *self.files, Choices { sound, settings })?;
        self.schedule.now(Instant::now());
        Ok(())
    }

    pub(super) fn answer(&mut self, id: &str, answer: KeepOrDelete) -> Done {
        let Some(engine) = &mut self.engine else {
            return refuse("sync.locked", "This computer does not have the key yet.");
        };
        let docs = view::asked_about(engine.questions(), id);
        if docs.is_empty() {
            return refuse(
                "sync.question_changed",
                "This question changed in the meantime. Look at it once more.",
            );
        }
        for doc in &docs {
            engine.answer(&mut *self.files, doc, answer.into())?;
        }
        self.schedule.now(Instant::now());
        Ok(())
    }

    pub(super) fn close_notice(&mut self, id: &str) -> Done {
        self.page.notices.retain(|notice| notice.id != id);
        self.save_page();
        Ok(())
    }

    /// Bring back what played before another computer changed it. For the
    /// account this is an edit of the person.
    pub(super) fn go_back(&mut self, id: &str) -> Done {
        let notice = self.page.notices.iter().find(|notice| notice.id == id);
        let Some(What::ChangedWhilePlaying { previous, now, .. }) =
            notice.map(|notice| &notice.what)
        else {
            return refuse("sync.failed", "There is nothing to go back to.");
        };
        let is_it = |document: &&Document| document.doc == previous.doc && document.hash() == *now;
        let documents = self.files.list().map_err(here)?.documents;
        let Some(current) = documents.iter().find(is_it) else {
            return Err(not_written(WriteError::Changed));
        };
        let previous = previous.clone();
        self.files
            .write(&previous, Some(current))
            .map_err(not_written)?;
        self.look_here().map_err(here)?;
        self.schedule.changed(Instant::now());
        self.close_notice(id)
    }

    pub(super) fn deleted(&mut self) -> Done<Vec<DeletedItem>> {
        self.seed()?;
        let Some(engine) = &mut self.engine else {
            return Ok(Vec::new());
        };
        let key_id = engine.key_id().to_owned();
        let mut server = Documents::new(&self.http, &key_id);
        let since = now_ms().saturating_sub(KEPT_MS);
        let deleted = engine.deleted(&mut server, since);
        let failure = server.failure.take();
        let deleted = match (deleted, failure) {
            (Err(_), Some(failure)) => return Err(failure.into()),
            (deleted, _) => deleted?,
        };
        let show = |item: nf_sync::engine::Deleted| DeletedItem {
            id: item.id,
            kind: item.doc.kind(),
            name: item.name,
            deleted_by: item.deleted_by,
            deleted_at_ms: item.deleted_at_ms,
        };
        Ok(deleted.into_iter().map(show).collect())
    }

    /// `id`: the one on the server, from [`Self::deleted`].
    pub(super) fn restore_deleted(&mut self, id: &str) -> Done {
        self.seed()?;
        let Some(document) = self.version_before(id)? else {
            return refuse(
                "sync.failed",
                "The server does not have it any more. It keeps deleted things for 30 days.",
            );
        };
        let document = self.files.check(&document).map_err(|refused| {
            here(match refused {
                Refused::Newer => "A newer Neutrafi saved it. Update this one first.".to_owned(),
                Refused::Invalid(reason) => reason,
            })
        })?;
        self.files.write(&document, None).map_err(not_written)?;
        self.look_here().map_err(here)?;
        self.schedule.now(Instant::now());
        Ok(())
    }

    fn version_before(&self, id: &str) -> Done<Option<Document>> {
        let Some(engine) = &self.engine else {
            return Ok(None);
        };
        let mut versions = block_on(self.http.versions(engine.key_id(), id))?;
        versions.sort_by_key(|entry| std::cmp::Reverse(entry.version));
        for entry in versions.iter().take(KEPT_VERSIONS) {
            let old = self.http.old_document(engine.key_id(), id, entry.version);
            match block_on(old) {
                Ok(envelope) => {
                    // Not a deletion, and not something that the server made up.
                    let document = engine.open_version(id, entry.version, &envelope);
                    if document.is_some() {
                        return Ok(document);
                    }
                }
                Err(failure) if failure.is_refused() => {}
                Err(failure) => return Err(failure.into()),
            }
        }
        Ok(None)
    }
}
