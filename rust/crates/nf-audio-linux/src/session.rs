//! The public handle. `start` runs a session on its own thread; `probe`,
//! `available` and `restore_after_crash` run on the caller's thread and leave
//! no session behind.

use crate::conn::Conn;
use crate::engine::apps::target_on;
use crate::engine::{self, Command, Destination, OutputCallback, Setup};
use crate::graph::{base_name, choose_target, FALLBACK_QUANTUM, FALLBACK_RATE};
use crate::measurement::live;
use crate::rt::Shared;
use crate::volume::SinkVolume;
use crate::{restore, LinuxAudioError, LiveInfo, StereoProcessor, SINK_NODE_NAME};
use pipewire::channel::Sender;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Only one session may run in this process.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// The commands of the session, and whether it still runs, for [`play_on`].
type Live = (Sender<Command>, Arc<AtomicBool>);
static LIVE: Mutex<Option<Live>> = Mutex::new(None);

/// How long a move to another output may take. Longer than the time limits of
/// the engine for its parts.
const MOVE_TIME: Duration = Duration::from_secs(2);

/// How long to wait for PipeWire: a server that hangs accepts the connection and
/// never answers.
const WAIT: Duration = Duration::from_secs(5);

fn no_answer() -> LinuxAudioError {
    LinuxAudioError::Unavailable("PipeWire did not answer in 5 s".into())
}

/// Runs `work` on a thread of its own and gives up on it after [`WAIT`]. The flag
/// it gets is true from then on. The thread goes on until the answer comes. It
/// must not disconnect before that: PipeWire 1.0 would then stop sending changes
/// of the metadata to every client.
pub(crate) fn answered<T: Send + 'static, E: Send + 'static>(
    no_answer: E,
    work: impl FnOnce(&AtomicBool) -> Result<T, E> + Send + 'static,
) -> Result<T, E> {
    let (done, result) = mpsc::channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let flag = given_up.clone();
    std::thread::spawn(move || done.send(work(&flag)));
    result.recv_timeout(WAIT).unwrap_or_else(|_| {
        given_up.store(true, Ordering::Release);
        Err(no_answer)
    })
}

/// How a session starts. `restore_file` is where the previous default is kept.
/// `initial_volume` is the device's volume to mirror. Without it the engine takes
/// the sound server's, which stays at 100 % where a USB or MIDI control holds the
/// real level: a step down from there would make the device loud. `on_sink_volume` gets every volume the user sets on
/// the Neutrafi sink, on the engine's thread, so it must not block for long.
/// `on_output` gets the node name of each output, without a duplicate suffix,
/// before the first block goes to it, on the same thread and while nothing plays,
/// so the caller can load that output's sound.
#[derive(Default)]
pub struct SessionOptions {
    pub restore_file: PathBuf,
    pub initial_volume: Option<SinkVolume>,
    pub on_sink_volume: Option<Box<dyn Fn(SinkVolume) + Send>>,
    pub on_output: Option<OutputCallback>,
    /// The apps that keep their original sound, as the Apps list identifies
    /// them. See [`set_excluded_apps`].
    pub excluded_apps: Vec<String>,
    /// The output a group plays on first, and its further outputs, see
    /// [`LinuxAudioSession::set_destinations`].
    pub destinations: (String, Vec<Destination>),
    /// Gets the node name of each further output before it starts to play, on the
    /// engine's thread.
    pub on_destination: Option<OutputCallback>,
}

/// A running live session. Dropping it, or calling [`stop`](Self::stop),
/// restores the default output.
pub struct LinuxAudioSession {
    shared: Arc<Shared>,
    info: Arc<Mutex<LiveInfo>>,
    running: Arc<AtomicBool>,
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
}

impl LinuxAudioSession {
    /// Reads the output the session would use, without changing anything.
    pub fn probe() -> Result<LiveInfo, LinuxAudioError> {
        answered(no_answer(), |_| Self::read_output())
    }

    fn read_output() -> Result<LiveInfo, LinuxAudioError> {
        let conn = Conn::open()?;
        conn.settle()?;
        let graph = conn.graph.borrow();
        let target =
            choose_target(&graph, graph.configured_name()).ok_or(LinuxAudioError::NoOutput)?;
        let sink = graph.sink(&target).ok_or(LinuxAudioError::NoOutput)?;
        Ok(LiveInfo {
            sample_rate: f64::from(sink.rate.or(graph.clock_rate()).unwrap_or(FALLBACK_RATE)),
            buffer_frames: graph.clock_quantum().unwrap_or(FALLBACK_QUANTUM),
            target,
            target_description: sink.description.clone(),
            moved_streams: 0,
            passthrough_streams: 0,
        })
    }

    /// Takes the default output over and starts processing. Returns once both
    /// streams are linked, or with the reason they are not.
    pub fn start(
        processor: Box<dyn StereoProcessor>,
        options: SessionOptions,
    ) -> Result<Self, LinuxAudioError> {
        if ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(LinuxAudioError::AlreadyRunning);
        }
        let result = Self::spawn(processor, options);
        if result.is_err() {
            ACTIVE.store(false, Ordering::Release);
        }
        result
    }

    fn spawn(
        processor: Box<dyn StereoProcessor>,
        options: SessionOptions,
    ) -> Result<Self, LinuxAudioError> {
        let shared = Arc::new(Shared::new());
        let info = Arc::new(Mutex::new(LiveInfo {
            sample_rate: 0.0,
            buffer_frames: 0,
            target: String::new(),
            target_description: String::new(),
            moved_streams: 0,
            passthrough_streams: 0,
        }));
        let running = Arc::new(AtomicBool::new(false));
        let (command_tx, command_rx) = pipewire::channel::channel::<Command>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let setup = Setup {
            processor,
            restore_file: options.restore_file,
            shared: shared.clone(),
            info: info.clone(),
            running: running.clone(),
            on_sink_volume: options.on_sink_volume,
            on_output: options.on_output,
            initial_volume: options.initial_volume,
            excluded_apps: options.excluded_apps,
            destinations: options.destinations,
            on_destination: options.on_destination,
        };
        let thread = std::thread::Builder::new()
            .name("neutrafi-pipewire".into())
            .spawn(move || engine::run(setup, command_rx, ready_tx))
            .map_err(|err| LinuxAudioError::Unavailable(err.to_string()))?;
        match ready_rx.recv_timeout(WAIT) {
            Ok(Ok(_)) => {
                set_live(Some((command_tx.clone(), running.clone())));
                Ok(Self {
                    shared,
                    info,
                    running,
                    commands: Some(command_tx),
                    thread: Some(thread),
                })
            }
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                // The session thread finishes on its own once its own timers
                // give up; it restores the default when it does.
                let _ = command_tx.send(Command::Stop);
                Err(no_answer())
            }
        }
    }

    /// Mirrors a device volume onto the Neutrafi sink. The sink's report of it
    /// does not reach `on_sink_volume`.
    pub fn set_sink_volume(&self, volume: SinkVolume) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(Command::SetVolume(volume));
        }
    }

    /// Plays what the apps play also on the outputs of `destinations`, each
    /// through its own processor, built for [`info`](Self::info)'s rate. It
    /// replaces the destinations before, which fade out; an empty list ends the
    /// group. `first` is the output the group plays on first: when the sound moves
    /// from there to one of the others, that one is silent, so nothing plays
    /// twice. A destination whose output is not there waits for it.
    pub fn set_destinations(&self, first: &str, destinations: Vec<Destination>) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(Command::Group(first.to_owned(), destinations));
        }
    }

    /// The live values: the target, the rate, and the last block's frames.
    pub fn info(&self) -> LiveInfo {
        let mut info = self
            .info
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        info.buffer_frames = self.shared.buffer_frames.load(Ordering::Relaxed);
        info
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// True once a processor panicked and audio passes through: that of the
    /// first output, or of a destination of a group.
    pub fn faulted(&self) -> bool {
        let first = self.shared.faulted.load(Ordering::Relaxed);
        first || self.shared.group_faulted.load(Ordering::Relaxed)
    }

    /// Stops the session and restores the default output.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for LinuxAudioSession {
    fn drop(&mut self) {
        set_live(None);
        if let Some(commands) = self.commands.take() {
            let _ = commands.send(Command::Stop);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        ACTIVE.store(false, Ordering::Release);
    }
}

fn set_live(live: Option<Live>) {
    *LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = live;
}

/// Moves the sound of the running session to `output` and waits until it plays
/// there. The apps notice nothing, which a new system default cannot promise.
/// Returns false when no session runs or the sound did not move: the caller then
/// sets the default output.
pub fn play_on(output: &str) -> bool {
    let live = LIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let Some((commands, running)) = live else {
        return false;
    };
    let _ = commands.send(Command::PlayOn(output.to_owned()));
    let until = Instant::now() + MOVE_TIME;
    while running.load(Ordering::Acquire) && Instant::now() < until {
        if live::target().as_deref() == Some(base_name(output)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Gives the running session the apps that keep their original sound. Their
/// streams play past Neutrafi, on the output it plays to. Does nothing while no
/// session runs: the next start takes them in [`SessionOptions`].
pub fn set_excluded_apps(apps: Vec<String>) {
    let live = LIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if let Some((commands, _)) = live {
        let _ = commands.send(Command::Exclude(apps));
    }
}

/// True when a PipeWire server answers. PipeWire can lose the stop signal of a
/// connection that closes right after it opened, and then waits for its data
/// thread forever.
pub fn available() -> bool {
    answered((), |_| Conn::open().map(drop).map_err(drop)).is_ok()
}

/// Undoes a takeover that a crash left behind. Does nothing while a Neutrafi
/// sink exists. Restores the default, unless the user chose another output
/// since the crash, and the pin of every stream that still exists and that the
/// user has not moved since, then deletes the file. Returns whether it restored
/// anything.
pub fn restore_after_crash(restore_file: &Path) -> Result<bool, LinuxAudioError> {
    let Some(saved) = restore::read(restore_file)? else {
        return Ok(false);
    };
    let path = restore_file.to_owned();
    answered(no_answer(), move |given_up| {
        restore_saved(saved, &path, given_up)
    })
}

fn restore_saved(
    saved: restore::Saved,
    restore_file: &Path,
    given_up: &AtomicBool,
) -> Result<bool, LinuxAudioError> {
    // Never restore Neutrafi onto itself.
    let previous = saved
        .previous
        .filter(|name| base_name(name) != SINK_NODE_NAME);
    let conn = Conn::open()?;
    conn.settle()?;
    // Too late: a session may have started since, and the file is its own then.
    if given_up.load(Ordering::Acquire) || conn.graph.borrow().sink(SINK_NODE_NAME).is_some() {
        return Ok(false);
    }
    let configured = conn.graph.borrow().configured_name();
    let mut restored = configured.is_none_or(|name| name == SINK_NODE_NAME);
    if restored {
        let previous_name = previous
            .as_deref()
            .map(|name| conn.graph.borrow().full_name(name));
        conn.defaults.write_configured(previous_name.as_deref())?;
    }
    for pin in &saved.pins {
        let (target, sink) = {
            let graph = conn.graph.borrow();
            let same_name = pin.name.is_empty()
                || graph
                    .stream_name(pin.node)
                    .is_some_and(|name| base_name(name) == base_name(&pin.name));
            if !graph.has_stream(pin.node) || !same_name {
                continue;
            }
            // An excluded app: undo the pin only while it is still there.
            if let Some(past) = &pin.past {
                if graph.target(pin.node).map(|(_, value)| value) == Some(past) {
                    let previous = pin.previous.as_ref();
                    let previous = previous.map(|(ty, value)| (ty.as_str(), value.as_str()));
                    conn.defaults.write_target(pin.node, previous, None)?;
                    restored = true;
                }
                continue;
            }
            // The user has moved the app since the crash.
            if graph.has_live_target(pin.node) {
                continue;
            }
            let sink = match &pin.previous {
                Some((_, value)) => graph.sink_at(value),
                None => graph.target_node_sink(pin.node),
            };
            let Some(sink) = sink else { continue };
            (target_on(sink, pin.previous.as_ref()), sink.id)
        };
        let target = target
            .as_ref()
            .map(|(ty, value)| (ty.as_str(), value.as_str()));
        conn.defaults
            .write_target(pin.node, target, Some(i64::from(sink)))?;
        restored = true;
    }
    conn.sync_and_wait()?;
    restore::remove(restore_file)?;
    Ok(restored)
}
