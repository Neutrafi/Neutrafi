//! The thread that syncs. It exists only while this computer is signed in, and
//! it alone changes the files of sync and talks to the server about the account.

use super::contract::{FirstContact, Holding, SyncPhase, SyncState, SyncStatus};
use super::documents::Documents;
use super::folder::{Account, Folder, Page};
use super::http::{Failure, Http, Interrupt};
use super::joining::{Asked, Asking};
use super::schedule::{Due, Schedule, POLL, WATCH};
use super::view::{self, Outcome};
use super::{notices, now_ms, Control, Message, Signal};
use nf_sync::engine::{self, Engine, LocalStore, SyncError, ThisComputer};
use nf_sync::keys::Seed;
use nf_sync::payload::{DocRef, Document};
use nf_sync::wire::Join;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Instant;
use tauri::async_runtime::block_on;

/// Between two saves of what is only there to be shown.
const SAVE_PAGE_EVERY_MS: u64 = 60 * 60 * 1000;

pub(super) struct Worker {
    pub(super) control: Arc<Control>,
    pub(super) folder: Folder,
    pub(super) this: ThisComputer,
    pub(super) account: Account,
    pub(super) page: Page,
    page_saved_at_ms: u64,
    pub(super) files: Box<dyn LocalStore + Send>,
    /// For what the person asks for. A sync uses `patient`.
    pub(super) http: Http,
    patient: Http,
    /// With the key that this computer has.
    pub(super) engine: Option<Engine>,
    /// Whether the account has that key, too.
    pub(super) fits: bool,
    pub(super) preview: Option<FirstContact>,
    pub(super) asking: Option<Asking>,
    pub(super) asked: Asked,
    /// The hash of each document here.
    here: BTreeMap<DocRef, String>,
    /// The same right after the last sync.
    synced: Option<BTreeMap<DocRef, String>>,
    unsynced: usize,
    outcome: Option<Outcome>,
    trouble: Option<Trouble>,
    pub(super) schedule: Schedule,
    poll: Option<Instant>,
    /// Whether `poll` belongs to an open request.
    follows: bool,
    /// Keep the page as it is until the first sync says what comes next.
    quiet: bool,
    /// Signed out here, so this thread ends.
    pub(super) over: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trouble {
    SignedOut,
    Offline,
    Unreachable,
}

/// Why a round ended early.
enum Stop {
    Server(Failure),
    /// Something on this computer, with the reason for the person.
    Here(String),
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        Self::Server(failure)
    }
}

impl Worker {
    /// `fresh`: right after a sign-in.
    pub(super) fn new(
        control: Arc<Control>,
        account: Account,
        interrupt: &Arc<Interrupt>,
        fresh: bool,
    ) -> Result<Self, String> {
        let folder = control.folder.clone();
        let this = control.host.this_computer()?;
        let saves = folder.clone();
        let remember = move |state: &engine::SyncState| {
            let saved = saves.save_state(state);
            saved.map_err(|error| format!("The state of sync could not be saved: {error}"))
        };
        let files = control
            .host
            .files(Some(&account.device_id), Box::new(remember))?;
        let http = Http::new(&account.address).map_err(|_| "no HTTP client")?;
        let http = http.signed_in(&account.token);
        let mut worker = Self {
            page: folder.page(),
            page_saved_at_ms: now_ms(),
            files,
            patient: http.interrupted_by(interrupt),
            http,
            engine: None,
            fits: account.seed.is_some() && !account.locked,
            preview: None,
            asking: None,
            asked: Asked::default(),
            here: BTreeMap::new(),
            synced: None,
            unsynced: 0,
            outcome: None,
            trouble: None,
            schedule: Schedule::new(Instant::now()),
            poll: None,
            follows: false,
            quiet: fresh,
            over: false,
            control,
            folder,
            this,
            account,
        };
        if let Some(seed) = worker.account.seed() {
            worker.engine = Some(worker.new_engine(&seed)?);
        }
        if fresh {
            worker.schedule.now(Instant::now());
        }
        Ok(worker)
    }

    fn new_engine(&self, seed: &Seed) -> Result<Engine, String> {
        let keys = seed.keys().map_err(|error| error.to_string())?;
        Engine::new(keys, self.this.clone(), self.folder.state()).map_err(|error| error.to_string())
    }

    pub(super) fn run(mut self, messages: &Receiver<Message>) {
        if let Err(message) = self.look_here() {
            self.outcome = Some(Outcome::of_this_computer(&self.this.name, message));
        }
        while !self.over {
            self.publish();
            let now = Instant::now();
            let open = self.a_request_is_open();
            if open != self.follows {
                (self.follows, self.poll) = (open, None);
            }
            let polls = open || (self.fits && self.trouble.is_none());
            let wait = if open { POLL } else { WATCH };
            self.poll = polls.then(|| self.poll.unwrap_or(now + wait));
            let next = self.schedule.next().into_iter().chain(self.poll).min();
            let message = match next {
                Some(next) => messages.recv_timeout(next.saturating_duration_since(now)),
                None => messages.recv().map_err(RecvTimeoutError::from),
            };
            match message {
                Ok(Message::Job(job)) => job(&mut self),
                Ok(Message::Signal(signal)) => self.signal(signal),
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => self.tick(),
            }
        }
    }

    fn signal(&mut self, signal: Signal) {
        let now = Instant::now();
        match signal {
            Signal::Changed => self.schedule.changed(now),
            Signal::Focus => self.schedule.focus(now),
            Signal::Now => self.schedule.now(now),
            Signal::Outputs => self.look_at_outputs(),
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        match self.schedule.due(now) {
            Some(Due::Round) => self.round(),
            Some(Due::Change) => {
                self.schedule.change_seen();
                // The app says that something changed for many things that do
                // not sync. The server hears nothing of those.
                if self.look_here().is_err() || self.synced.as_ref() != Some(&self.here) {
                    self.round();
                }
            }
            None if self.poll.is_some_and(|poll| poll <= now) => self.look_at_requests(),
            None => {}
        }
    }

    /// One sync with everything around it.
    pub(super) fn round(&mut self) {
        let result = self.sync_account();
        let interrupted = matches!(result, Err(Stop::Server(Failure::Interrupted)));
        let now = Instant::now();
        let listed = self.look_here();
        match result {
            Ok(soon) => {
                self.trouble = None;
                self.schedule.succeeded(now, soon);
                if self.fits && self.preview.is_none() {
                    self.page.synced_at_ms = Some(now_ms());
                    self.synced = listed.is_ok().then(|| self.here.clone());
                    self.look_at_outputs();
                }
            }
            Err(Stop::Server(failure)) => self.failed(&failure),
            Err(Stop::Here(reason)) => {
                tracing::warn!("a sync ended early: {reason}");
                self.outcome = Some(Outcome::of_this_computer(&self.this.name, reason));
                self.schedule.failed(now, None, false);
            }
        }
        self.quiet &= interrupted;
        if now_ms().saturating_sub(self.page_saved_at_ms) >= SAVE_PAGE_EVERY_MS {
            self.save_page();
        }
    }

    fn failed(&mut self, failure: &Failure) {
        let now = Instant::now();
        if *failure == Failure::Interrupted {
            return self.schedule.now(now);
        }
        tracing::info!("a sync ended early: {failure:?}");
        if failure.is_signed_out() {
            self.trouble = Some(Trouble::SignedOut);
            self.asking = None;
            self.asked.clear();
            return self.schedule.stop();
        }
        if failure.is_key_changed() {
            self.fits = false;
        } else if !failure.is_slow_down() {
            let local = self.http.address().starts_with("http://");
            self.trouble = Some(if *failure == Failure::NoAnswer && !local && !has_route() {
                Trouble::Offline
            } else {
                Trouble::Unreachable
            });
        }
        let firm = matches!(failure, Failure::Status { .. });
        self.schedule.failed(now, failure.retry_after(), firm);
    }

    /// True if something is left to do soon.
    fn sync_account(&mut self) -> Result<bool, Stop> {
        let there = block_on(self.patient.account())?;
        self.page.devices = block_on(self.patient.devices())?;
        let key_id = there.key_id.clone();
        self.page.account = Some(there);
        self.settle(key_id.as_deref())?;
        let joins = block_on(self.patient.joins())?;
        self.take_joins(&joins)?;
        if !self.fits {
            return Ok(false);
        }
        self.sync_documents()
    }

    /// Find out whether this computer has the key of the account, SYNC.md
    /// section 5.
    fn settle(&mut self, key_id: Option<&str>) -> Result<(), Stop> {
        let is_there = |seed: &Seed| {
            let keys = seed.keys();
            keys.is_ok_and(|keys| Some(keys.key_id()) == key_id)
        };
        if self.account.seed().is_some_and(|seed| is_there(&seed)) && self.engine.is_some() {
            self.fits = true;
            if self.account.locked {
                self.account.locked = false;
                self.save_account()?;
            }
            return Ok(());
        }
        // The answer to a new start was lost, but it arrived.
        if let Some(seed) = self.account.next_seed().filter(is_there) {
            return self.unlock(&seed, false).map_err(Stop::Here);
        }
        if key_id.is_some() {
            self.fits = false;
            self.preview = None;
            self.asked.clear();
            return Ok(());
        }
        // Nobody has claimed this account. The key is saved before the server
        // hears of it: nobody could read the account without it.
        let (seed, saved) = match (self.account.next_seed(), self.account.seed()) {
            (Some(seed), _) => (seed, false),
            (None, Some(seed)) => (seed, self.account.recovery_key_saved),
            (None, None) => {
                let seed = Seed::generate().map_err(|error| Stop::Here(error.to_string()))?;
                (seed, false)
            }
        };
        self.unlock(&seed, saved).map_err(Stop::Here)?;
        let keys = seed.keys();
        let keys = keys.map_err(|error| Stop::Here(error.to_string()))?;
        match block_on(self.patient.claim(keys.key_id())) {
            Err(failure) if failure.is_key_changed() => {
                // Another computer was faster, so this one has to be let in.
                self.fits = false;
                self.account.locked = true;
                self.save_account()
            }
            result => Ok(result?),
        }
    }

    /// Use this key from now on. `saved`: whether the person has it on paper.
    pub(super) fn unlock(&mut self, seed: &Seed, saved: bool) -> Result<(), String> {
        let before = self.account.clone();
        self.account.seed = Some(seed.recovery_key().to_string());
        self.account.next_seed = None;
        self.account.locked = false;
        self.account.recovery_key_saved = saved;
        let ready = self.new_engine(seed).and_then(|engine| {
            let kept = self.folder.save_account(&self.account);
            kept.map_err(|error| format!("The key could not be saved: {error}"))?;
            Ok(engine)
        });
        match ready {
            Ok(engine) => self.engine = Some(engine),
            Err(message) => {
                self.account = before;
                return Err(message);
            }
        }
        self.fits = true;
        self.preview = None;
        self.outcome = None;
        self.synced = None;
        self.asking = None;
        Ok(())
    }

    fn save_account(&self) -> Result<(), Stop> {
        let saved = self.folder.save_account(&self.account);
        saved.map_err(|error| Stop::Here(format!("The sign-in could not be saved: {error}")))
    }

    fn sync_documents(&mut self) -> Result<bool, Stop> {
        let _ = self.look_here();
        let mut going_on = self.state();
        let Some(engine) = &mut self.engine else {
            return Ok(false);
        };
        let control = Arc::clone(&self.control);
        let key_id = engine.key_id().to_owned();
        let show = move |done, total| {
            going_on.phase = SyncPhase::On {
                status: SyncStatus::Syncing { done, total },
            };
            control.show_worker(going_on.clone(), None);
        };
        let mut server = Documents::new(&self.patient, &key_id).counting(
            engine.versions(),
            self.unsynced,
            engine.has_met(),
            Box::new(show),
        );
        let result = engine.sync(&mut *self.files, &mut server);
        let failure = server.failure.take();
        drop(server);
        let mut changes = engine.take_unreported();
        let result = match result {
            Ok(engine::Outcome::FirstContact(preview)) => {
                self.preview = Some(view::first_contact(&preview));
                Ok(None)
            }
            Ok(engine::Outcome::Synced(mut report)) => {
                changes.append(&mut report.changes);
                self.preview = None;
                self.outcome = Some(Outcome::new(&report.problems, report.waiting));
                Ok(Some(report))
            }
            Err(SyncError::Server(error)) => {
                let message = error.to_string();
                Err(failure.map_or(Stop::Here(message), Stop::Server))
            }
            Err(SyncError::Store(message)) => Err(Stop::Here(message)),
            Err(SyncError::Crypto(error)) => Err(Stop::Here(error.to_string())),
        };
        if !changes.is_empty() {
            let host = &self.control.host;
            notices::add_changes(&mut self.page.notices, changes, |doc| host.plays(doc));
            self.save_page();
        }
        let Some(report) = result? else {
            return Ok(false);
        };
        if report.uploaded > 0 {
            // For the room that is left.
            self.page.account = Some(block_on(self.patient.account())?);
        }
        Ok(!report.complete || report.waiting > 0)
    }

    /// Read what is on this computer.
    pub(super) fn look_here(&mut self) -> Result<(), String> {
        let here = self.files.list()?;
        let hashed = here.documents.iter();
        self.here = hashed
            .map(|document| (document.doc.clone(), document.hash()))
            .collect();
        self.unsynced = self
            .engine
            .as_ref()
            .map_or(0, |engine| engine.unsynced(&here));
        Ok(())
    }

    fn take_joins(&mut self, joins: &[Join]) -> Result<(), Stop> {
        if let Some(asking) = &mut self.asking {
            let http = &self.patient;
            let key_id = || block_on(http.account()).map(|account| account.key_id);
            if let Some(seed) = asking.look(http, joins, key_id)? {
                // Another computer has this key, and maybe the paper.
                self.unlock(&seed, true).map_err(Stop::Here)?;
                self.quiet = true;
                self.schedule.now(Instant::now());
            }
        }
        if self.fits {
            self.asked.look(&self.patient, joins)?;
        }
        Ok(())
    }

    fn a_request_is_open(&self) -> bool {
        self.asking.as_ref().is_some_and(Asking::is_open) || self.asked.any_open()
    }

    /// While a window is open: every two seconds if there is a request, else
    /// often enough that a person with both computers in front of them sees it.
    fn look_at_requests(&mut self) {
        self.poll = None;
        self.asked.check_time();
        if let Some(asking) = &mut self.asking {
            asking.check_time();
        }
        if !self.control.host.window_is_open() {
            return;
        }
        let joins = block_on(self.patient.joins()).map_err(Stop::Server);
        match joins.and_then(|joins| self.take_joins(&joins)) {
            Ok(()) => {}
            Err(Stop::Server(failure)) => {
                if failure.is_signed_out() || !self.a_request_is_open() {
                    self.failed(&failure);
                }
                let wait = failure.retry_after().map(|wait| Instant::now() + wait);
                self.poll = wait;
            }
            Err(Stop::Here(reason)) => {
                self.outcome = Some(Outcome::of_this_computer(&self.this.name, reason));
            }
        }
    }

    /// Offer the sound of another computer for an output that is new here.
    pub(super) fn look_at_outputs(&mut self) {
        if !self.fits || !self.engine.as_ref().is_some_and(Engine::has_met) {
            return;
        }
        let Ok(offers) = self.control.host.output_offers(&self.others()) else {
            return;
        };
        let before = self.page.outputs.clone();
        let now = offers.iter().map(|offer| offer.output_id.clone());
        match &before {
            // The page of the first contact shows these.
            None => self.page.outputs = Some(now.collect()),
            Some(known) => {
                let known: BTreeSet<String> = known.iter().cloned().chain(now).collect();
                self.page.outputs = Some(known);
            }
        }
        if self.page.outputs == before {
            return;
        }
        if let Some(before) = before {
            for offer in offers.iter().filter(|o| !before.contains(&o.output_id)) {
                if self.control.host.is_new_output(&offer.output_id) {
                    notices::add_offer(&mut self.page.notices, offer);
                }
            }
        }
        self.save_page();
    }

    pub(super) fn save_page(&mut self) {
        self.page_saved_at_ms = now_ms();
        if let Err(error) = self.folder.save_page(&self.page) {
            tracing::warn!("sync could not save its notices: {error}");
        }
    }

    /// The other computers of the account that are still signed in.
    fn others(&self) -> Vec<Document> {
        let computers = self.engine.iter().flat_map(Engine::computers);
        view::signed_in(&self.page.devices, computers.cloned().collect())
    }

    pub(super) fn publish(&mut self) {
        if !self.quiet && !self.over {
            self.control.show_worker(self.state(), Some(self.others()));
        }
    }

    fn state(&self) -> SyncState {
        let open = self.engine.as_ref().filter(|_| self.fits);
        let choices = self.engine.as_ref().map(Engine::choices);
        let computers: Vec<Document> = open
            .into_iter()
            .flat_map(Engine::computers)
            .cloned()
            .collect();
        let host = &self.control.host;
        let there = self.page.account.as_ref();
        SyncState {
            phase: self.phase(),
            account: Some(view::account(
                there,
                &self.account.server_name,
                &self.account.address,
            )),
            computers: view::computers(&self.page.devices, &computers, &self.this),
            here: Holding::of(self.here.keys().map(DocRef::kind)),
            unsynced: self.unsynced,
            your_sound: choices.is_none_or(|choices| choices.sound),
            app_settings: choices.is_none_or(|choices| choices.settings),
            recovery_key_saved: self.account.recovery_key_saved,
            join_requests: self.asked.show(),
            questions: open.map_or_else(Vec::new, |engine| {
                view::questions(engine.questions(), |doc| host.outputs_using(doc))
            }),
            notices: notices::show(&self.page.notices, &self.here),
        }
    }

    fn phase(&self) -> SyncPhase {
        let status = if self.trouble == Some(Trouble::SignedOut) {
            SyncStatus::SignedOut
        } else if !self.fits {
            if self.account.locked || self.engine.is_none() {
                let join = self.asking.as_ref().map(Asking::show);
                return SyncPhase::Locked { join };
            }
            SyncStatus::KeyChanged
        } else if let Some(preview) = &self.preview {
            let preview = preview.clone();
            return SyncPhase::FirstContact { preview };
        } else {
            self.status()
        };
        SyncPhase::On { status }
    }

    fn status(&self) -> SyncStatus {
        let synced_at_ms = self.page.synced_at_ms;
        match self.trouble {
            Some(Trouble::Offline) => SyncStatus::Offline {
                waiting: self.unsynced,
                synced_at_ms,
            },
            Some(_) => SyncStatus::ServerUnreachable { synced_at_ms },
            None => match (&self.outcome, synced_at_ms) {
                (Some(outcome), synced) => outcome.status(synced.unwrap_or(0)),
                (None, Some(synced_at_ms)) => SyncStatus::UpToDate { synced_at_ms },
                (None, None) => SyncStatus::Syncing { done: 0, total: 0 },
            },
        }
    }
}

/// Whether this computer is in any network. Nothing is sent: connecting a UDP
/// socket only looks for a way to an address that is reserved for examples.
fn has_route() -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
    let ways: [(SocketAddr, SocketAddr); 2] = [
        (
            (Ipv4Addr::UNSPECIFIED, 0).into(),
            (Ipv4Addr::new(192, 0, 2, 1), 9).into(),
        ),
        (
            (Ipv6Addr::UNSPECIFIED, 0).into(),
            (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1), 9).into(),
        ),
    ];
    ways.iter()
        .any(|(from, to)| UdpSocket::bind(from).is_ok_and(|socket| socket.connect(to).is_ok()))
}
