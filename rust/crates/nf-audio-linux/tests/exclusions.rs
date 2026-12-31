//! An excluded app plays past Neutrafi, on the output that Neutrafi plays to,
//! and leaves no pin behind.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe::{self, Pipe};
use common::session::{await_graph, options, wait_for_sinks, ChildGuard, Gain, WAIT};
use nf_audio_linux::{restore_after_crash, set_excluded_apps, LinuxAudioSession, SessionOptions};
use pipewire::types::ObjectType;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The app that the tests exclude, and the node that it plays with.
const APP: &str = "org.example.Player";
const NODE: &str = "player";

/// An app that plays silence until it goes out of scope.
struct App {
    stop: Arc<AtomicBool>,
    stream: Option<JoinHandle<()>>,
}

impl App {
    fn open(node: &str, app: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stream = Some(client::hold_app(node, Some(app), stop.clone()));
        Self { stop, stream }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(stream) = self.stream.take() {
            let _ = stream.join();
        }
    }
}

fn session(pipe: &Pipe, excluded: &[&str]) -> LinuxAudioSession {
    let options = SessionOptions {
        excluded_apps: excluded.iter().map(|app| (*app).to_owned()).collect(),
        ..options(pipe)
    };
    LinuxAudioSession::start(Box::new(Gain(1.0)), options).expect("start the session")
}

/// Waits until `node` plays into `sink` and into nothing else of the two.
fn plays_on(node: &str, sink: &str) {
    await_graph(&format!("{node} plays on {sink} only"), |snap| {
        ["neutrafi", "fake-speakers", "fake-headphones"]
            .iter()
            .all(|other| snap.linked(node, other) == (*other == sink))
    });
}

fn target_of(node: &str) -> Option<String> {
    let snap = client::snapshot();
    snap.targets.get(&snap.id(node)?).cloned()
}

fn serial_of(sink: &str) -> String {
    client::snapshot().serial(sink).expect("serial").to_string()
}

/// Every sink that a node ever linked to, from now until [`Links::seen`].
struct Links {
    stop: Arc<AtomicBool>,
    watch: JoinHandle<BTreeSet<String>>,
}

impl Links {
    fn watch(node: &'static str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (ready, started) = mpsc::channel();
        let watch = std::thread::spawn(move || {
            let client = Client::connect();
            let names = Rc::new(RefCell::new(BTreeMap::new()));
            let links = Rc::new(RefCell::new(Vec::new()));
            let (n, l) = (names.clone(), links.clone());
            let _listener = client
                .registry
                .add_listener_local()
                .global(move |global| {
                    let Some(props) = global.props else { return };
                    let id = |key| props.get(key).and_then(|v| v.parse::<u32>().ok());
                    match global.type_ {
                        ObjectType::Node => {
                            let name = props.get("node.name").unwrap_or_default();
                            n.borrow_mut().insert(global.id, name.to_owned());
                        }
                        ObjectType::Link => {
                            let ends = id("link.output.node").zip(id("link.input.node"));
                            l.borrow_mut().extend(ends);
                        }
                        _ => {}
                    }
                })
                .register();
            client.sync();
            let _ = ready.send(());
            while !flag.load(Ordering::Relaxed) {
                let wait = pipewire::loop_::Timeout::Finite(Duration::from_millis(5));
                client.ml.loop_().iterate(wait);
            }
            let names = names.borrow();
            let links = links.borrow();
            links
                .iter()
                .filter(|(from, _)| names.get(from).is_some_and(|name| name == node))
                .filter_map(|(_, to)| names.get(to).cloned())
                .collect()
        });
        started.recv().expect("the watcher runs");
        Self { stop, watch }
    }

    fn seen(self) -> BTreeSet<String> {
        self.stop.store(true, Ordering::Relaxed);
        self.watch.join().expect("watcher")
    }
}

#[test]
fn a_new_stream_of_an_excluded_app_is_kept_out_of_neutrafi() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-speakers"));
    let session = session(&pipe, &[&APP.to_uppercase()]);
    // On a busy computer the session manager can link a new stream before the
    // pin arrives, and moves it then. So one time of three has to be clean.
    let mut clean = 0;
    for _ in 0..3 {
        let links = Links::watch(NODE);
        let app = App::open(NODE, APP);
        plays_on(NODE, "fake-speakers");
        std::thread::sleep(Duration::from_millis(300));
        plays_on(NODE, "fake-speakers");
        let seen = links.seen();
        assert!(!seen.contains("fake-headphones"), "{seen:?}");
        clean += usize::from(!seen.contains("neutrafi"));
        drop(app);
        await_graph("the app closed", |snap| snap.id(NODE).is_none());
    }
    assert!(clean > 0, "it went through neutrafi every time");
    // Another app goes through Neutrafi, as before.
    let _other = App::open("other", "org.example.Other");
    plays_on("other", "neutrafi");
    assert_eq!(session.info().moved_streams, 0);
    assert_eq!(session.info().passthrough_streams, 0);
    session.stop();
}

#[test]
fn an_exclusion_acts_at_once_follows_the_output_and_leaves_no_pin() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-speakers"));
    let _app = App::open(NODE, APP);
    plays_on(NODE, "fake-speakers");
    let session = session(&pipe, &[]);
    plays_on(NODE, "neutrafi");

    set_excluded_apps(vec![APP.to_owned()]);
    plays_on(NODE, "fake-speakers");
    // The user picks another output: Neutrafi moves, and the app with it.
    Client::connect().set_configured(Some("fake-headphones"));
    plays_on(NODE, "fake-headphones");
    set_excluded_apps(Vec::new());
    plays_on(NODE, "neutrafi");
    await_graph("no pin is left", |snap| {
        snap.id(NODE)
            .is_some_and(|id| !snap.targets.contains_key(&id))
    });

    set_excluded_apps(vec![APP.to_owned()]);
    plays_on(NODE, "fake-headphones");
    assert!(target_of(NODE).is_some());
    session.stop();
    plays_on(NODE, "fake-headphones");
    assert_eq!(target_of(NODE), None, "stop takes the pin off");
    // It follows the default again.
    Client::connect().set_configured(Some("fake-speakers"));
    plays_on(NODE, "fake-speakers");
}

#[test]
fn an_app_that_the_user_pinned_elsewhere_stays_there() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-speakers"));
    let _app = App::open(NODE, APP);
    plays_on(NODE, "fake-speakers");
    Client::connect().move_stream(NODE, Some("fake-headphones"));
    plays_on(NODE, "fake-headphones");
    let headphones = serial_of("fake-headphones");

    let session = session(&pipe, &[]);
    plays_on(NODE, "neutrafi");
    set_excluded_apps(vec![APP.to_owned()]);
    plays_on(NODE, "fake-headphones");
    assert_eq!(target_of(NODE), Some(headphones.clone()));

    // A pin that the user makes while it is excluded stays, also on stop.
    Client::connect().move_stream(NODE, Some("fake-speakers"));
    plays_on(NODE, "fake-speakers");
    Client::connect().move_stream(NODE, Some("fake-headphones"));
    plays_on(NODE, "fake-headphones");
    session.stop();
    plays_on(NODE, "fake-headphones");
    assert_eq!(target_of(NODE), Some(headphones));
}

#[test]
fn an_excluded_app_keeps_its_output_through_a_session_manager_restart() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-speakers"));
    let session = session(&pipe, &[APP]);
    let app = App::open(NODE, APP);
    plays_on(NODE, "fake-speakers");

    pipe.restart_wireplumber();
    await_graph("neutrafi is the default again", |snap| {
        snap.configured().as_deref() == Some("neutrafi")
    });
    pipe::wait_for(WAIT, || {
        target_of(NODE)
            == client::snapshot()
                .serial("fake-speakers")
                .map(|s| s.to_string())
    })
    .expect("pinned again");
    plays_on(NODE, "fake-speakers");
    session.stop();
    assert_eq!(target_of(NODE), None);

    // The session manager saved no output for the app.
    drop(app);
    Client::connect().set_configured(Some("fake-headphones"));
    let _app = App::open(NODE, APP);
    plays_on(NODE, "fake-headphones");
    assert_eq!(target_of(NODE), None);
}

/// Runs the engine in a child process, which the test below kills. Run
/// normally, it has nothing to do.
#[test]
fn excluding_engine_child() {
    let Some(ready) = std::env::var_os("NF_EXCLUDE_READY") else {
        return;
    };
    let restore_file = std::env::var_os("NF_EXCLUDE_RESTORE").expect("restore file path");
    let _session = LinuxAudioSession::start(
        Box::new(Gain(1.0)),
        SessionOptions {
            restore_file: restore_file.into(),
            excluded_apps: vec![APP.to_owned()],
            ..Default::default()
        },
    )
    .expect("child session");
    std::fs::write(ready, b"ready").expect("write ready");
    loop {
        std::thread::sleep(Duration::from_secs(10));
    }
}

#[test]
fn a_crash_leaves_no_pin_behind_after_the_next_start() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(Some("fake-speakers"));
    let _app = App::open(NODE, APP);
    plays_on(NODE, "fake-speakers");
    let ready = pipe.dir().join("ready");
    let restore_file = common::session::restore_path(&pipe);
    let child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "excluding_engine_child", "--nocapture"])
        .env("NF_EXCLUDE_READY", &ready)
        .env("NF_EXCLUDE_RESTORE", &restore_file)
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn the engine");
    let mut child = ChildGuard(child);
    let deadline = Instant::now() + WAIT;
    while !(ready.exists() && target_of(NODE).is_some()) {
        assert!(Instant::now() < deadline, "the child never pinned the app");
        std::thread::sleep(Duration::from_millis(100));
    }
    child.0.kill().expect("kill");
    let _ = child.0.wait();
    await_graph("neutrafi is gone", |snap| snap.id("neutrafi").is_none());
    assert!(target_of(NODE).is_some(), "the crash left the pin");

    assert!(restore_after_crash(&restore_file).expect("restore"));
    await_graph("no pin is left", |snap| {
        snap.id(NODE)
            .is_some_and(|id| !snap.targets.contains_key(&id))
    });
    assert_eq!(
        client::snapshot().configured().as_deref(),
        Some("fake-speakers")
    );
}
