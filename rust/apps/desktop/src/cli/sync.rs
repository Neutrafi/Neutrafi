use super::run::{emit, emit_error, send_request, CliError, Request};
use super::{Action, Query, Value};
use clap::Subcommand;
use serde_json::json;
use std::time::Duration;

/// The server asks for at least five seconds between two questions, and the
/// app does those. This only looks at the app.
const LOOK_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Subcommand)]
pub(crate) enum SyncCommand {
    /// Show whether this computer is up to date with the account.
    ///
    /// Does not start Neutrafi; exits with code 3 if it is not running.
    Status {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Sync now instead of in a few minutes.
    ///
    /// Starts Neutrafi hidden in the tray if it is not running.
    Now {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Sign in to a sync server without a browser on this computer.
    ///
    /// Prints a page and a code. Open the page on any computer or phone and
    /// enter the code there. Starts Neutrafi hidden in the tray if it is not
    /// running.
    SignIn {
        /// Address of the server, such as https://sync.example.com.
        address: String,
        /// Print JSON. The page and the code go to stderr.
        #[arg(long)]
        json: bool,
    },
    /// Sign this computer out. Everything stays here and in the account.
    ///
    /// Stops if the recovery key was not saved, because signing out removes
    /// the key from this computer. Starts Neutrafi hidden in the tray if it is
    /// not running.
    SignOut {
        /// Sign out although the recovery key was not saved.
        #[arg(long)]
        without_recovery_key: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

impl SyncCommand {
    pub(super) fn json(&self) -> bool {
        match self {
            Self::Status { json }
            | Self::Now { json }
            | Self::SignIn { json, .. }
            | Self::SignOut { json, .. } => *json,
        }
    }

    pub(super) fn run(self) -> i32 {
        let json = self.json();
        match self {
            Self::Status { .. } => emit(status(false), json, |state| Ok(plain(state))),
            Self::Now { .. } => done(
                Action::SyncNow,
                json,
                "Neutrafi syncs now. `neutrafi sync status` shows how it went.",
            ),
            Self::SignIn { address, .. } => match sign_in(address) {
                Ok(state) => emit(Ok(state), json, |state| Ok(plain(state))),
                Err(error) => emit_error(&error, json),
            },
            Self::SignOut {
                without_recovery_key,
                ..
            } => {
                if !without_recovery_key {
                    if let Err(error) = status(true).and_then(|state| may_sign_out(&state)) {
                        return emit_error(&error, json);
                    }
                }
                done(
                    Action::SyncSignOut,
                    json,
                    "This computer is signed out. Everything stays here and in the account.",
                )
            }
        }
    }
}

fn status(allow_start: bool) -> Result<Value, CliError> {
    send_request(Request::Query(Query::SyncStatus), allow_start)
}

fn done(action: Action, json: bool, text: &str) -> i32 {
    let result = send_request(Request::Action(action), true);
    let result = result.map(|_| json!({ "ok": true }));
    emit(result, json, |_| Ok(vec![text.to_owned()]))
}

fn sign_in(address: String) -> Result<Value, CliError> {
    let code = send_request(Request::Action(Action::SyncSignIn { address }), true)?;
    let text = |key: &str| code[key].as_str().unwrap_or_default();
    eprintln!("Open this page on any computer or phone:\n\n    {}\n\nand enter this code:\n\n    {}\n\nWaiting for you. The code works for 10 minutes.", text("address"), text("userCode"));
    loop {
        std::thread::sleep(LOOK_EVERY);
        let state = status(false)?;
        if let Some(end) = after_sign_in(&state) {
            return end.map(|()| state);
        }
    }
}

/// `None` while the person has not answered on the page.
pub(super) fn after_sign_in(state: &Value) -> Option<Result<(), CliError>> {
    let problem = match state["terminalSignIn"].as_str() {
        Some("waiting") => return None,
        Some("timed_out") => "Nobody entered the code in time. Start again.",
        Some("refused") => "The sign-in was refused on the page.",
        Some(_) => "The sign-in did not work. Try again.",
        None if state["phase"]["kind"] == "off" => "The sign-in was cancelled.",
        None => return Some(Ok(())),
    };
    Some(Err(CliError::new("sync.sign_in_failed", problem)))
}

/// The key goes with the sign-out. While nobody saved it, it may be the only one.
pub(super) fn may_sign_out(state: &Value) -> Result<(), CliError> {
    let phase = &state["phase"];
    let opens = phase["kind"] == "on" && phase["status"]["kind"] != "key_changed";
    if opens && state["recoveryKeySaved"] == false {
        return Err(CliError::new(
            "sync.key_not_saved",
            "The recovery key was not saved, and signing out removes the key from this computer. Unless another computer of yours has it, nobody can open the account again. Save the key first (in Neutrafi: Settings > Sync > Recovery key), or sign out anyway with `neutrafi sync sign-out --without-recovery-key`.",
        ));
    }
    Ok(())
}

/// The state of rust/ui/src/lib/syncApi.ts in a few lines.
pub(super) fn plain(state: &Value) -> Vec<String> {
    let phase = &state["phase"];
    let line = match phase["kind"].as_str().unwrap_or_default() {
        "off" => {
            return vec![
                "Sync: off. Sign in with `neutrafi sync sign-in <address>` or in the app.".into(),
            ]
        }
        "signing_in" => "waiting for the sign-in in the browser",
        "locked" => "signed in, without the key. Open Neutrafi to let this computer in",
        "first_contact" => "waiting for you. Open Neutrafi to see what is in the account",
        _ => match phase["status"]["kind"].as_str().unwrap_or_default() {
            "up_to_date" => "up to date",
            "syncing" => "syncing",
            "offline" => "waiting for a network",
            "server_unreachable" => "the server does not answer",
            "signed_out" => "signed out on another computer. Sign in again",
            "key_changed" => "another computer started anew. Open Neutrafi to let this computer in",
            "full" => "the storage of the account is full",
            "some_failed" => "something could not sync",
            "needs_update" => "a newer Neutrafi saved something. Update this one",
            "waiting_for_measurement" => "waiting for the end of a measurement",
            _ => "unknown",
        },
    };
    let mut lines = vec![format!("Sync: {line}")];
    let failed = phase["status"]["failed"].as_array();
    for item in failed.into_iter().flatten() {
        let text = |key: &str| item[key].as_str().unwrap_or_default();
        lines.push(format!("  {}: {}", text("name"), text("reason")));
    }
    if let Some(address) = state["account"]["address"].as_str() {
        lines.push(format!("Server: {address}"));
    }
    if let Some(name) = state["account"]["accountName"].as_str() {
        lines.push(format!("Account: {name}"));
    }
    if let Some(waiting) = state["unsynced"].as_u64().filter(|count| *count > 0) {
        lines.push(format!("Changes that wait here: {waiting}"));
    }
    let questions = state["questions"].as_array().map_or(0, Vec::len);
    if questions > 0 {
        lines.push("Neutrafi has a question. Open it to answer.".into());
    }
    lines
}
