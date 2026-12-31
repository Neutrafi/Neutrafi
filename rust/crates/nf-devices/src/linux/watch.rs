//! The device events of the sound server, from `pactl subscribe`, which is
//! started again when it ends.

use super::{pactl_command, spawn_error, PactlRunner};
use crate::service::DeviceMonitor;
use crate::types::{DeviceError, DeviceEvent};
use std::io::{self, BufRead, BufReader};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// The device events one line of `pactl subscribe` (with `LC_ALL=C`) implies,
/// for example `Event 'change' on sink #56`. A sink change may carry both the
/// list and the level; the caller sends both in order.
pub(super) fn parse_events(line: &str) -> [Option<DeviceEvent>; 2] {
    let Some(rest) = line.strip_prefix("Event '") else {
        return [None, None];
    };
    let Some((kind, rest)) = rest.split_once("' on ") else {
        return [None, None];
    };
    let Some(facility) = rest.split_whitespace().next() else {
        return [None, None];
    };
    match (facility, kind) {
        ("sink", "new" | "remove") => [Some(DeviceEvent::Devices), None],
        // `change` covers volume, mute and port changes made elsewhere.
        ("sink", "change") => [Some(DeviceEvent::Devices), Some(DeviceEvent::Volume)],
        // The server object changes when the default sink or source moves.
        ("server", "change") => [Some(DeviceEvent::DefaultOutput), None],
        _ => [None, None],
    }
}

/// Whether a line of `pactl subscribe` says that an app started, stopped or
/// changed its level.
pub(super) fn is_app_event(line: &str) -> bool {
    line.starts_with("Event '") && line.contains("' on sink-input #")
}

pub(super) fn spawn_subscribe() -> io::Result<Child> {
    let mut command = pactl_command();
    command
        .arg("subscribe")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    end_with_this_thread(&mut command).spawn()
}

/// Linux ends the program when the thread that starts it ends, so also when the
/// app quits, restarts or crashes. `pactl subscribe` does not end when its pipe
/// closes, and an AppImage stays mounted for as long as it runs.
pub(super) fn end_with_this_thread(command: &mut Command) -> &mut Command {
    // The host tests also compile this module on macOS.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: between `fork` and `exec` the closure makes one `prctl` call. It
        // is async-signal-safe, takes no pointer and changes only the new process.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong);
                Ok(())
            });
        }
    }
    command
}

/// Starts the first `pactl subscribe`, puts it in `slot` and returns its lines.
fn first_subscriber(
    pactl: &dyn PactlRunner,
    slot: &Mutex<Option<Child>>,
) -> Result<BufReader<ChildStdout>, DeviceError> {
    let mut child = pactl.subscribe().map_err(spawn_error)?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(DeviceError::Io(
            "could not start the `pactl subscribe` reader".to_string(),
        ));
    };
    *lock_child(slot) = Some(child);
    Ok(BufReader::new(stdout))
}

pub(super) fn lock_child(slot: &Mutex<Option<Child>>) -> std::sync::MutexGuard<'_, Option<Child>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn next_backoff(delay: Duration) -> Duration {
    (delay * 2).min(Duration::from_secs(30))
}

pub(super) fn stop_requested(stop: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    *stop
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn wait_for_stop(stop: &Arc<(Mutex<bool>, Condvar)>, delay: Duration) -> bool {
    let (flag, changed) = &**stop;
    let stopped = flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *stopped {
        return true;
    }
    let (stopped, _) = changed
        .wait_timeout(stopped, delay)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *stopped
}

/// Tells the monitors of a level that Neutrafi set in the device itself. The
/// sound server does not see it, so it sends no event for it.
#[derive(Clone, Debug, Default)]
pub(super) struct OwnChanges(Arc<Mutex<Vec<mpsc::Sender<DeviceEvent>>>>);

impl OwnChanges {
    fn senders(&self) -> std::sync::MutexGuard<'_, Vec<mpsc::Sender<DeviceEvent>>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn listen(&self, sender: mpsc::Sender<DeviceEvent>) {
        self.senders().push(sender);
    }

    pub(super) fn volume(&self) {
        self.senders()
            .retain(|sender| sender.send(DeviceEvent::Volume).is_ok());
    }
}

/// Watches until the monitor is dropped.
pub(super) fn start(
    pactl: Arc<dyn PactlRunner>,
    own: &OwnChanges,
) -> Result<DeviceMonitor, DeviceError> {
    let (started, first) = mpsc::channel();
    let (sender, receiver) = mpsc::channel();
    own.listen(sender.clone());
    let (apps, apps_changed) = mpsc::channel();
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
    let thread_stop = Arc::clone(&stop);
    let thread_slot = Arc::clone(&child_slot);
    let reader = thread::Builder::new()
        .name("nf-devices-pactl".to_string())
        .spawn(move || {
            // Here and not in the caller: `pactl` ends with the thread that starts it.
            let mut lines = match first_subscriber(&*pactl, &thread_slot) {
                Ok(lines) => Some(lines),
                Err(error) => {
                    let _ = started.send(Err(error));
                    return;
                }
            };
            let _ = started.send(Ok(()));
            let mut delay = Duration::from_secs(1);
            let mut disconnected = false;
            loop {
                if let Some(reader) = lines.take() {
                    for line in reader.lines().map_while(Result::ok) {
                        if is_app_event(&line) {
                            let _ = apps.send(());
                        }
                        for event in parse_events(&line).into_iter().flatten() {
                            if sender.send(event).is_err() {
                                disconnected = true;
                                break;
                            }
                        }
                        if disconnected {
                            break;
                        }
                    }
                }
                if let Some(mut child) = lock_child(&thread_slot).take() {
                    let _ = child.wait();
                }
                if disconnected || stop_requested(&thread_stop) {
                    break;
                }
                if wait_for_stop(&thread_stop, delay) {
                    break;
                }
                match pactl.subscribe() {
                    Ok(mut child) => {
                        let stdout = child.stdout.take();
                        let mut alive = stdout.is_some();
                        if alive {
                            // A running server keeps `pactl subscribe` alive; one that
                            // refuses the connection exits at once.
                            thread::sleep(Duration::from_millis(100));
                            alive = matches!(child.try_wait(), Ok(None));
                        }
                        // Check and store under the slot lock: a stop that lands
                        // after the check still finds this child and kills it.
                        let mut slot = lock_child(&thread_slot);
                        if alive && !stop_requested(&thread_stop) {
                            *slot = Some(child);
                            drop(slot);
                            lines = stdout.map(BufReader::new);
                            let _ = apps.send(());
                            if sender.send(DeviceEvent::Devices).is_err() {
                                break;
                            }
                            delay = Duration::from_secs(1);
                        } else {
                            drop(slot);
                            let _ = child.kill();
                            let _ = child.wait();
                            delay = next_backoff(delay);
                            // Check the stop flag before waiting again.
                            if stop_requested(&thread_stop) {
                                break;
                            }
                        }
                    }
                    Err(_) => {
                        delay = next_backoff(delay);
                    }
                }
            }
        })
        .map_err(|error| {
            DeviceError::Io(format!(
                "could not start the `pactl subscribe` reader: {error}"
            ))
        })?;
    first.recv().unwrap_or_else(|_| {
        Err(DeviceError::Io(
            "the `pactl subscribe` reader ended at its start".to_string(),
        ))
    })?;
    Ok(DeviceMonitor::new(receiver, move || {
        {
            let (flag, changed) = &*stop;
            *flag.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
            changed.notify_all();
        }
        if let Some(mut child) = lock_child(&child_slot).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = reader.join();
    })
    .with_apps(apps_changed))
}
