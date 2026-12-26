//! Neutrafi Sync: this app and a sync server, as docs/protocol/SYNC.md says.
//!
//! Before a sign-in there is no thread and no request. A sign-in starts one
//! thread, the [`worker`], which ends with it. Commands of the UI and the CLI
//! run on that thread, and [`Control`] keeps the state that the page shows.

mod address;
mod contract;
mod documents;
mod folder;
mod http;
mod jobs;
mod joining;
mod notices;
mod schedule;
mod sign_in;
mod signing_in;
mod view;
mod worker;

pub(crate) mod backup;
pub(crate) mod commands;
mod host;
pub(crate) mod store;

#[cfg(test)]
mod tests;

use crate::CommandError;
use contract::{Holding, OutputOffer, SyncPhase, SyncState, SyncStatus, TakeSound};
use folder::{Account, Folder};
pub(crate) use host::{install, on_window_event, resume};
use http::Interrupt;
use nf_sync::engine::{LocalStore, ThisComputer};
use nf_sync::payload::{DocRef, Document};
use signing_in::SigningIn;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};
use store::Remember;
use worker::Worker;

/// What sync needs of the app. The tests bring their own.
pub(crate) trait Host: Send + Sync + 'static {
    fn this_computer(&self) -> Result<ThisComputer, String>;
    /// The files of this computer. `device_id`: its sign-in, for the `computer`
    /// document.
    fn files(
        &self,
        device_id: Option<&str>,
        remember: Remember,
    ) -> Result<Box<dyn LocalStore + Send>, String>;
    /// Names of the outputs that use a profile or an EQ.
    fn outputs_using(&self, doc: &DocRef) -> Vec<String>;
    /// Whether it is heard now.
    fn plays(&self, doc: &DocRef) -> bool;
    /// Whether nobody has chosen a sound for this output here.
    fn is_new_output(&self, output_id: &str) -> bool;
    /// `computers`: the ones that are signed in, without this one.
    fn output_offers(&self, computers: &[Document]) -> Result<Vec<OutputOffer>, CommandError>;
    fn take_output_sounds(
        &self,
        computers: &[Document],
        take: &[TakeSound],
    ) -> Result<(), CommandError>;
    fn open_browser(&self, page: &str) -> Result<(), CommandError>;
    fn window_is_open(&self) -> bool;
    /// Tell the windows. Called in the order of the changes; it must not call
    /// back into sync.
    fn publish(&self, state: &SyncState);
}

pub(crate) struct Control {
    host: Box<dyn Host>,
    folder: Folder,
    running: Mutex<Option<Running>>,
    shown: Mutex<Shown>,
}

/// The thread of a sign-in.
struct Running {
    messages: mpsc::Sender<Message>,
    interrupt: Arc<Interrupt>,
    thread: JoinHandle<()>,
}

enum Message {
    /// Something that the person asked for. It ends a sync that runs, which
    /// goes on after it.
    Job(Box<dyn FnOnce(&mut Worker) + Send>),
    Signal(Signal),
    Stop,
}

/// Something that happened in the app. It costs nothing while sync is off.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Signal {
    /// A profile, an EQ, a sound or a setting changed, whoever did it.
    Changed,
    /// A window of the app is in front.
    Focus,
    /// The outputs of this computer changed.
    Outputs,
    /// The person wants a sync.
    Now,
}

#[derive(Default)]
struct Shown {
    /// From the worker. `None`: this computer is not signed in.
    worker: Option<SyncState>,
    /// The `computer` documents of the others, for their sounds.
    computers: Arc<[Document]>,
    signing_in: Option<SigningIn>,
    next_sign_in: u64,
    here: Holding,
    published: Option<SyncState>,
}

impl Shown {
    fn state(&self) -> SyncState {
        let below = self.worker.clone();
        let mut state = below.unwrap_or_else(|| SyncState::off(self.here));
        if let Some(phase) = self.signing_in.as_ref().and_then(SigningIn::phase) {
            state.phase = phase;
        }
        state
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every change under these locks is complete before anything can fail.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

fn off() -> CommandError {
    CommandError::new(
        "sync.off",
        "This computer is not signed in to a sync server.",
    )
}

impl Control {
    pub(crate) fn new(host: Box<dyn Host>, data_dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            host,
            folder: Folder::new(data_dir),
            running: Mutex::default(),
            shown: Mutex::default(),
        })
    }

    /// Go on with the sign-in of the last time, if there is one.
    pub(crate) fn resume(self: &Arc<Self>) {
        let Some(account) = self.folder.account() else {
            return;
        };
        let control = Arc::clone(self);
        let interrupt = Arc::new(Interrupt::default());
        // The app starts on the main thread, which must not wait for files. What
        // a command asks for in the meantime waits for the thread.
        let started = self.launch(Arc::clone(&interrupt), move || {
            Worker::new(control, account, &interrupt, false)
        });
        if let Err(message) = started {
            tracing::warn!("sync did not start: {message}");
        }
    }

    // --- The thread ---

    fn start(self: &Arc<Self>, account: Account) -> Result<(), String> {
        let interrupt = Arc::new(Interrupt::default());
        let worker = Worker::new(Arc::clone(self), account, &interrupt, true)?;
        self.launch(interrupt, || Ok(worker))
    }

    fn launch(
        self: &Arc<Self>,
        interrupt: Arc<Interrupt>,
        worker: impl FnOnce() -> Result<Worker, String> + Send + 'static,
    ) -> Result<(), String> {
        let control = Arc::clone(self);
        let (messages, receiver) = mpsc::channel();
        let mut running = lock(&self.running);
        let thread = std::thread::Builder::new()
            .name("nf-sync".into())
            .spawn(move || match worker() {
                Ok(worker) => worker.run(&receiver),
                Err(message) => {
                    tracing::warn!("sync did not start: {message}");
                    *lock(&control.running) = None;
                }
            })
            .map_err(|error| error.to_string())?;
        *running = Some(Running {
            messages,
            interrupt,
            thread,
        });
        Ok(())
    }

    /// End the thread and wait for it. A sync that runs ends at its next
    /// request; the engine goes on from there the next time.
    fn stop(&self) {
        let running = lock(&self.running).take();
        if let Some(running) = running {
            running.interrupt.add();
            let _ = running.messages.send(Message::Stop);
            let _ = running.thread.join();
        }
    }

    /// The worker removed the sign-in and ends.
    fn left(&self) {
        *lock(&self.running) = None;
        let here = self.holding();
        self.show(|shown| {
            shown.worker = None;
            shown.computers = Arc::default();
            shown.here = here;
        });
    }

    pub(crate) fn signal(&self, signal: Signal) {
        if let Some(running) = &*lock(&self.running) {
            let _ = running.messages.send(Message::Signal(signal));
        }
    }

    pub(crate) fn now(&self) -> Result<(), CommandError> {
        if lock(&self.running).is_none() {
            return Err(off());
        }
        self.signal(Signal::Now);
        Ok(())
    }

    /// Run something on the thread of the sign-in and wait for its answer. Not
    /// from the main thread and not from an async task: it can take a minute.
    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Worker) -> Result<T, CommandError> + Send + 'static,
    ) -> Result<T, CommandError> {
        let (reply, answer) = mpsc::sync_channel(1);
        {
            let running = lock(&self.running);
            let running = running.as_ref().ok_or_else(off)?;
            let interrupt = Arc::clone(&running.interrupt);
            running.interrupt.add();
            let job = Message::Job(Box::new(move |worker| {
                interrupt.done();
                let result = job(worker);
                // The page has the new state before it has the answer.
                worker.publish();
                let _ = reply.send(result);
            }));
            running.messages.send(job).map_err(|_| off())?;
        }
        answer.recv().map_err(|_| off())?
    }

    // --- The state ---

    /// Every change of the state goes through here, so that the windows hear of
    /// each one once and in order.
    fn show<T>(&self, change: impl FnOnce(&mut Shown) -> T) -> T {
        let mut shown = lock(&self.shown);
        let result = change(&mut shown);
        let state = shown.state();
        if shown.published.as_ref() != Some(&state) {
            self.host.publish(&state);
            shown.published = Some(state);
        }
        result
    }

    /// `computers`: `None` while a sync runs, as they are the same until it ends.
    fn show_worker(&self, state: SyncState, computers: Option<Vec<Document>>) {
        self.show(|shown| {
            shown.worker = Some(state);
            if let Some(computers) = computers {
                shown.computers = computers.into();
            }
            // Now it is known what comes after the sign-in.
            if shown.signing_in.as_ref().is_some_and(SigningIn::is_done) {
                shown.signing_in = None;
            }
        });
    }

    /// What the page shows. Reads files while sync is off.
    pub(crate) fn state(&self) -> SyncState {
        let unknown = |shown: &Shown| shown.worker.is_none() && shown.signing_in.is_none();
        if unknown(&lock(&self.shown)) {
            // The app starts just now, or sync is off, which this says at once.
            let _ = self.ask(|_| Ok(()));
        }
        if lock(&self.shown).worker.is_none() {
            let here = self.holding();
            self.show(|shown| shown.here = here);
        }
        lock(&self.shown).state()
    }

    /// How much is on this computer, for a page without an account.
    fn holding(&self) -> Holding {
        let files = self.host.files(None, Box::new(|_| Ok(())));
        let here = files.and_then(|mut files| files.list());
        here.map_or_else(
            |_| Holding::default(),
            |here| Holding::of(here.documents.iter().map(|document| document.doc.kind())),
        )
    }

    /// Whether the server does not know this computer any more.
    fn is_signed_out(&self) -> bool {
        let signed_out = SyncPhase::On {
            status: SyncStatus::SignedOut,
        };
        let shown = lock(&self.shown);
        shown
            .worker
            .as_ref()
            .is_some_and(|state| state.phase == signed_out)
    }

    fn computers(&self) -> Arc<[Document]> {
        Arc::clone(&lock(&self.shown).computers)
    }
}
