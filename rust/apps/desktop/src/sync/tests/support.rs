//! The real server in this process, and computers with their files in memory.

use super::super::contract::*;
use super::super::jobs::Done;
use super::super::worker::Worker;
use super::super::{lock, Control, Host, Remember, Signal};
use crate::CommandError;
use neutrafi_sync::Settings;
use nf_sync::engine::{self, LocalDocuments, LocalStore, Refused, ThisComputer, WriteError};
use nf_sync::payload::{DocRef, Document, Kind};
use reqwest::{header, Client, Response, Url};
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::ops::Deref;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::async_runtime::{block_on, JoinHandle};
use tempfile::TempDir;
use tokio::sync::oneshot;

pub(super) const PASSWORD: &str = "correct horse battery";
const PATIENCE: Duration = Duration::from_secs(30);

pub(super) fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < end, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A client like a browser that does not follow redirects by itself.
pub(super) fn browser() -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .expect("client")
}

pub(super) fn get(address: &str) -> Response {
    block_on(browser().get(address).send()).expect("answer")
}

pub(super) fn location(answer: &Response) -> String {
    assert_eq!(answer.status(), 303, "{answer:?}");
    let location = answer.headers()[header::LOCATION].to_str();
    location.expect("text").to_owned()
}

pub(super) fn query(address: &str, name: &str) -> Option<String> {
    let url = Url::parse(address).expect("address");
    let mut pairs = url.query_pairs();
    let pair = pairs.find(|(key, _)| key == name);
    pair.map(|(_, value)| value.into_owned())
}

pub(super) struct Server {
    pub(super) address: String,
    pub(super) dir: TempDir,
    socket: SocketAddr,
    change: fn(&mut Settings),
    running: Option<(oneshot::Sender<()>, JoinHandle<()>)>,
}

impl Server {
    pub(super) fn start() -> Self {
        Self::with(|_| {})
    }

    pub(super) fn with(change: fn(&mut Settings)) -> Self {
        let free = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
        let socket = free.local_addr().expect("address");
        drop(free);
        let mut server = Self {
            address: format!("http://{socket}"),
            dir: tempfile::tempdir().expect("dir"),
            socket,
            change,
            running: None,
        };
        server.start_again();
        server
    }

    fn settings(&self) -> Settings {
        let mut settings = Settings::new(&self.address, self.dir.path()).expect("settings");
        // The tests ask much more often than an app.
        settings.requests_per_minute = 100_000;
        (self.change)(&mut settings);
        settings
    }

    pub(super) fn start_again(&mut self) {
        let listener = block_on(tokio::net::TcpListener::bind(self.socket)).expect("port");
        let (stop, stopped) = oneshot::channel();
        let settings = self.settings();
        let served = neutrafi_sync::serve(settings, listener, async {
            let _ = stopped.await;
        });
        let task = tauri::async_runtime::spawn(async { served.await.expect("clean stop") });
        self.running = Some((stop, task));
    }

    pub(super) fn stop(&mut self) {
        let (stop, task) = self.running.take().expect("running");
        stop.send(()).expect("stop");
        block_on(task).expect("no panic");
        // SQLite puts everything in one file when the last user of it leaves.
        let open = self.dir.path().join("neutrafi-sync.db-wal");
        wait_until("the database is closed", || !open.exists());
    }

    pub(super) fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.path().join("neutrafi-sync.db")).expect("database")
    }

    /// Posts a form the way a browser does from a page of this server.
    pub(super) fn submit(&self, address: &str, form: &[(&str, &str)]) -> Response {
        let request = browser().post(address).form(form);
        let request = request.header(header::ORIGIN, &self.address);
        block_on(request.send()).expect("answer")
    }

    pub(super) fn account(&self, name: &str) {
        let invite = neutrafi_sync::invite(&self.settings(), name).expect("invite");
        let page = self.submit(&invite.link, &[("password", PASSWORD)]);
        assert_eq!(page.status(), 200);
    }

    /// The person signs in on the page that the app opened. Returns where the
    /// browser goes next, with the code in it.
    pub(super) fn approve(&self, page: &str, name: &str) -> String {
        location(&self.submit(page, &[("name", name), ("password", PASSWORD)]))
    }

    pub(super) fn computers(&self) -> u64 {
        let count = "SELECT count(*) FROM devices";
        let rows = self.database().query_row(count, [], |row| row.get(0));
        rows.expect("devices")
    }
}

/// The addresses that an app opened in the browser.
pub(super) type Pages = Arc<Mutex<Vec<String>>>;

/// The files of a computer, and what the person sees of it.
pub(super) struct Machine {
    pub(super) this: ThisComputer,
    pub(super) files: Mutex<BTreeMap<DocRef, Document>>,
    pub(super) unreadable: AtomicBool,
    pub(super) busy: AtomicBool,
    pub(super) playing: Mutex<BTreeSet<DocRef>>,
    pub(super) offers: Mutex<Vec<OutputOffer>>,
    /// An output with a sound that was chosen here.
    pub(super) own_sound: Mutex<Option<String>>,
    pub(super) window: AtomicBool,
    pages: Pages,
    pub(super) published: Mutex<Vec<SyncState>>,
}

struct TestHost(Arc<Machine>);

struct Files {
    machine: Arc<Machine>,
    device_id: Option<String>,
    remember: Remember,
}

fn part(kind: Kind) -> &'static str {
    match kind {
        Kind::Profile => "profile.json",
        Kind::Eq => "eq.json",
        Kind::Microphone => "microphone.json",
        Kind::Settings => "settings.json",
        Kind::Computer => "computer.json",
    }
}

pub(super) fn eq(id: &str) -> DocRef {
    DocRef::new(Kind::Eq, id).expect("id")
}

pub(super) fn document(doc: &DocRef, name: &str, text: &str) -> Document {
    Document {
        doc: doc.clone(),
        name: name.to_owned(),
        parts: BTreeMap::from([(part(doc.kind()).to_owned(), text.to_owned())]),
    }
}

impl LocalStore for Files {
    fn list(&mut self) -> Result<LocalDocuments, String> {
        if self.machine.unreadable.load(Ordering::SeqCst) {
            return Err("the folder cannot be read".into());
        }
        let mut documents: Vec<_> = lock(&self.machine.files).values().cloned().collect();
        let this = &self.machine.this;
        let doc = DocRef::new(Kind::Computer, &this.id).expect("id");
        let about = serde_json::json!({ "system": this.system, "device_id": self.device_id });
        documents.push(document(&doc, &this.name, &about.to_string()));
        Ok(LocalDocuments {
            documents,
            unreadable: Vec::new(),
        })
    }

    fn check(&mut self, document: &Document) -> Result<Document, Refused> {
        Ok(document.clone())
    }

    fn renamed(&mut self, old: &Document, id: &DocRef, name: &str) -> Result<Document, Refused> {
        let mut new = old.clone();
        (new.doc, new.name) = (id.clone(), name.to_owned());
        Ok(new)
    }

    fn write(
        &mut self,
        document: &Document,
        expected: Option<&Document>,
    ) -> Result<Document, WriteError> {
        if self.machine.busy.load(Ordering::SeqCst) {
            return Err(WriteError::Busy);
        }
        let mut files = lock(&self.machine.files);
        if files.get(&document.doc) != expected {
            return Err(WriteError::Changed);
        }
        files.insert(document.doc.clone(), document.clone());
        Ok(document.clone())
    }

    fn delete(&mut self, expected: &Document) -> Result<(), WriteError> {
        if self.machine.busy.load(Ordering::SeqCst) {
            return Err(WriteError::Busy);
        }
        let mut files = lock(&self.machine.files);
        if files.get(&expected.doc) != Some(expected) {
            return Err(WriteError::Changed);
        }
        files.remove(&expected.doc);
        lock(&self.machine.playing).remove(&expected.doc);
        Ok(())
    }

    fn in_use(&mut self, doc: &DocRef) -> bool {
        lock(&self.machine.playing).contains(doc)
    }

    fn move_uses(&mut self, from: &DocRef, to: &DocRef) -> Result<(), WriteError> {
        let mut playing = lock(&self.machine.playing);
        if playing.remove(from) {
            playing.insert(to.clone());
        }
        Ok(())
    }

    fn remember(&mut self, state: &engine::SyncState) -> Result<(), String> {
        (self.remember)(state)
    }
}

impl Host for TestHost {
    fn this_computer(&self) -> Result<ThisComputer, String> {
        Ok(self.0.this.clone())
    }

    fn files(
        &self,
        device_id: Option<&str>,
        remember: Remember,
    ) -> Result<Box<dyn LocalStore + Send>, String> {
        Ok(Box::new(Files {
            machine: Arc::clone(&self.0),
            device_id: device_id.map(str::to_owned),
            remember,
        }))
    }

    fn outputs_using(&self, doc: &DocRef) -> Vec<String> {
        let plays = lock(&self.0.playing).contains(doc);
        plays.then(|| "Speakers".to_owned()).into_iter().collect()
    }

    fn plays(&self, doc: &DocRef) -> bool {
        lock(&self.0.playing).contains(doc)
    }

    fn is_new_output(&self, output_id: &str) -> bool {
        lock(&self.0.own_sound).as_deref() != Some(output_id)
    }

    fn output_offers(&self, _computers: &[Document]) -> Result<Vec<OutputOffer>, CommandError> {
        Ok(lock(&self.0.offers).clone())
    }

    fn take_output_sounds(
        &self,
        _computers: &[Document],
        _take: &[TakeSound],
    ) -> Result<(), CommandError> {
        Ok(())
    }

    fn open_browser(&self, page: &str) -> Result<(), CommandError> {
        lock(&self.0.pages).push(page.to_owned());
        Ok(())
    }

    fn window_is_open(&self) -> bool {
        self.0.window.load(Ordering::SeqCst)
    }

    fn publish(&self, state: &SyncState) {
        lock(&self.0.published).push(state.clone());
    }
}

/// The running app of a computer, as a person uses it.
pub(super) struct App {
    pub(super) control: Arc<Control>,
    pages: Pages,
}

/// A computer with its files in memory.
pub(super) struct Computer {
    pub(super) machine: Arc<Machine>,
    app: App,
    pub(super) dir: TempDir,
}

impl Deref for Computer {
    type Target = App;

    fn deref(&self) -> &App {
        &self.app
    }
}

impl Computer {
    pub(super) fn new(name: &str) -> Self {
        let machine = Arc::new(Machine {
            this: ThisComputer {
                id: format!("installation-{}", name.replace(' ', "-")),
                name: name.to_owned(),
                system: "linux".into(),
            },
            files: Mutex::default(),
            unreadable: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            playing: Mutex::default(),
            offers: Mutex::default(),
            own_sound: Mutex::default(),
            window: AtomicBool::new(true),
            pages: Pages::default(),
            published: Mutex::default(),
        });
        let dir = tempfile::tempdir().expect("dir");
        let app = Self::app(&machine, &dir);
        Self { machine, app, dir }
    }

    fn app(machine: &Arc<Machine>, dir: &TempDir) -> App {
        let host = Box::new(TestHost(Arc::clone(machine)));
        App::new(host, Arc::clone(&machine.pages), dir.path())
    }

    /// Quit the app and open it again.
    pub(super) fn restart(&mut self) {
        self.control.stop();
        self.app = Self::app(&self.machine, &self.dir);
        self.control.resume();
    }

    pub(super) fn folder(&self) -> std::path::PathBuf {
        self.dir.path().join("sync")
    }

    // --- The person ---

    pub(super) fn save(&self, id: &str, name: &str, text: &str) {
        let document = document(&eq(id), name, text);
        lock(&self.machine.files).insert(eq(id), document);
    }

    pub(super) fn delete(&self, id: &str) {
        lock(&self.machine.files).remove(&eq(id));
    }

    pub(super) fn text(&self, id: &str) -> Option<String> {
        let files = lock(&self.machine.files);
        files.get(&eq(id)).map(|file| file.parts["eq.json"].clone())
    }

    pub(super) fn names(&self) -> Vec<String> {
        let files = lock(&self.machine.files);
        files.values().map(|file| file.name.clone()).collect()
    }

    pub(super) fn plays(&self, id: &str) {
        lock(&self.machine.playing).insert(eq(id));
    }
}

impl App {
    pub(super) fn new(host: Box<dyn Host>, pages: Pages, data_dir: &Path) -> Self {
        let control = Control::new(host, data_dir);
        Self { control, pages }
    }

    pub(super) fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Worker) -> Done<T> + Send + 'static,
    ) -> Done<T> {
        self.control.ask(job)
    }

    // --- The page ---

    pub(super) fn state(&self) -> SyncState {
        self.control.state()
    }

    pub(super) fn wait(&self, what: &str, done: impl Fn(&SyncState) -> bool) -> SyncState {
        let mut state = self.state();
        let end = Instant::now() + PATIENCE;
        while !done(&state) {
            assert!(Instant::now() < end, "waited too long: {what}: {state:#?}");
            std::thread::sleep(Duration::from_millis(10));
            state = self.state();
        }
        state
    }

    pub(super) fn status(&self) -> SyncStatus {
        match self.state().phase {
            SyncPhase::On { status } => status,
            other => panic!("not on: {other:?}"),
        }
    }

    /// One whole sync, and its result.
    pub(super) fn sync(&self) -> SyncStatus {
        self.ask(|worker| {
            worker.round();
            Ok(())
        })
        .expect("sync");
        self.status()
    }

    pub(super) fn is_up_to_date(&self) -> bool {
        matches!(self.sync(), SyncStatus::UpToDate { .. })
    }

    /// The page that the app opened last.
    pub(super) fn page(&self) -> String {
        lock(&self.pages).last().expect("a page").clone()
    }

    // --- Whole stories ---

    /// Sign in in the browser. Where it leads depends on the account.
    pub(super) fn sign_in(&self, server: &Server, name: &str) {
        block_on(self.control.sign_in(&server.address)).expect("sign in");
        let back = server.approve(&self.page(), name);
        let answer = get(&back);
        assert_eq!(location(&answer), format!("{}/signed-in", server.address));
        self.wait("the sign-in ends", |state| {
            !matches!(state.phase, SyncPhase::SigningIn { .. } | SyncPhase::Off)
        });
    }

    pub(super) fn recovery_key(&self) -> String {
        self.ask(|worker| worker.recovery_key()).expect("key")
    }

    /// Sign in and use the recovery key, then bring both sides together.
    pub(super) fn join_with_key(&self, server: &Server, name: &str, key: &str) {
        self.sign_in(server, name);
        let key = key.to_owned();
        self.ask(move |worker| worker.use_recovery_key(&key))
            .expect("the key");
        self.meet();
    }

    /// Answer the first contact.
    pub(super) fn meet(&self) {
        self.wait("the first contact", |state| {
            matches!(state.phase, SyncPhase::FirstContact { .. })
        });
        self.ask(|worker| worker.first_contact(true)).expect("meet");
        self.wait("it is on", |state| {
            matches!(state.phase, SyncPhase::On { .. })
        });
    }

    pub(super) fn signal(&self, signal: Signal) {
        self.control.signal(signal);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // The folder goes away after this.
        self.control.stop();
    }
}

/// `mac` and `pc` in one account, with the same three EQs.
pub(super) fn two_computers(server: &Server) -> (Computer, Computer) {
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    for id in ["a", "b", "c"] {
        mac.save(id, &format!("Name {id}"), "one");
    }
    mac.sign_in(server, "mira");
    assert!(mac.is_up_to_date());
    let pc = Computer::new("Studio PC");
    pc.join_with_key(server, "mira", &mac.recovery_key());
    assert_eq!(pc.names(), ["Name a", "Name b", "Name c"]);
    (mac, pc)
}

pub(super) fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read").flatten() {
        std::fs::copy(entry.path(), to.join(entry.file_name())).expect("copy");
    }
}
