//! Keeps the computer awake while a measurement runs. The user walks around
//! with the phone and does not touch the computer, and a playing sound does
//! not count as use on every system.

use std::sync::Mutex;

/// Dropping it lets the computer sleep again. The system does the same when
/// Neutrafi ends in any other way.
#[cfg(windows)]
type Hold = std::sync::mpsc::Sender<()>;
#[cfg(not(windows))]
type Hold = std::process::ChildStdin;

static HOLD: Mutex<Option<Hold>> = Mutex::new(None);

/// Hold or release the computer after a measurement started or ended.
// shortcut: an open phone survey counts until its page ends it, also when the phone has left.
// Follow the phone's connection once a computer stays awake for that.
pub(crate) fn follow_measurement() {
    let mut hold = HOLD.lock().unwrap_or_else(|error| error.into_inner());
    if !crate::output_fallback::survey_running() {
        *hold = None;
    } else if hold.is_none() {
        *hold = begin().map_err(|error| not_held(&error)).ok();
    }
}

fn not_held(reason: &dyn std::fmt::Debug) {
    tracing::warn!("the computer may sleep during this measurement: {reason:?}");
}

/// The tool of the system holds the computer for as long as its `cat` runs, and
/// that ends when the pipe closes.
#[cfg(not(windows))]
fn begin() -> std::io::Result<Hold> {
    use std::process::{Command, Stdio};
    let (tool, options): (_, &[&str]) = if cfg!(target_os = "macos") {
        ("/usr/bin/caffeinate", &["-i"])
    } else {
        let options = &[
            "--what=sleep:idle",
            "--who=Neutrafi",
            "--why=Room measurement",
        ];
        ("systemd-inhibit", options)
    };
    let mut child = Command::new(tool)
        .args(options)
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let hold = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    std::thread::spawn(move || match child.wait() {
        Ok(status) if status.success() => {}
        ended => not_held(&ended),
    });
    Ok(hold)
}

#[cfg(windows)]
fn begin() -> std::io::Result<Hold> {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
    };
    let (hold, released) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        // SAFETY: a call without pointers. What it asks for belongs to this thread, which waits
        // here until the measurement ends.
        if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) }.0 == 0 {
            not_held(&std::io::Error::last_os_error());
        }
        let _ = released.recv();
        // SAFETY: as above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    })?;
    Ok(hold)
}

#[cfg(test)]
pub(super) fn held() -> bool {
    HOLD.lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_some()
}
