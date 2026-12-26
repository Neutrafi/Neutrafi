//! A sign-in from its start to a computer that syncs. Only one runs at a time,
//! and until it succeeds nothing here changes.

use super::contract::{ServerInfo, SignInEnd, SyncPhase};
use super::folder::Account;
use super::http::{Http, SHORT_TIME};
use super::sign_in::{Browser, Terminal};
use super::{address, lock, Control};
use crate::CommandError;
use nf_sync::wire::TokenAnswer;
use std::sync::Arc;
use tauri::async_runtime::{block_on, spawn, spawn_blocking};
use tokio::sync::watch;

pub(super) struct SigningIn {
    /// A later sign-in has another one, so the answer to this one is too late.
    id: u64,
    server: ServerInfo,
    step: Step,
    /// Ends the listener when this is dropped.
    _alive: watch::Sender<()>,
}

enum Step {
    Browser {
        page: String,
    },
    Terminal,
    Ended {
        reason: SignInEnd,
        terminal: bool,
    },
    /// The worker has it and shows itself after its first sync.
    Done {
        terminal: bool,
    },
}

/// What a terminal shows during a sign-in.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalCode {
    pub(crate) user_code: String,
    pub(crate) address: String,
    pub(crate) expires_in: u64,
}

/// How the sign-in of a terminal goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TerminalStep {
    Waiting,
    TimedOut,
    Refused,
    Failed,
}

impl SigningIn {
    /// Nothing for a sign-in in a terminal: the window did not start it.
    pub(super) fn phase(&self) -> Option<SyncPhase> {
        let ended = match self.step {
            Step::Browser { .. } | Step::Done { terminal: false } => None,
            Step::Ended {
                reason,
                terminal: false,
            } => Some(reason),
            _ => return None,
        };
        Some(SyncPhase::SigningIn {
            server_name: self.server.name.clone(),
            address: self.server.address.clone(),
            ended,
        })
    }

    pub(super) fn is_done(&self) -> bool {
        matches!(self.step, Step::Done { .. })
    }

    fn is_terminal(&self) -> bool {
        matches!(
            self.step,
            Step::Terminal | Step::Ended { terminal: true, .. } | Step::Done { terminal: true }
        )
    }
}

impl Control {
    pub(super) async fn check_server(&self, typed: &str) -> Result<ServerInfo, CommandError> {
        address::check(typed).await
    }

    /// Opens the browser. The rest happens by itself.
    pub(super) async fn sign_in(self: &Arc<Self>, typed: &str) -> Result<(), CommandError> {
        self.may_sign_in()?;
        let server = address::check(typed).await?;
        let browser = Browser::new(Http::new(&server.address)?).await?;
        let page = browser.page()?;
        let (id, mut alive) = self.begin(&server, Step::Browser { page: page.clone() });
        let control = Arc::clone(self);
        spawn(async move {
            let code = tokio::select! {
                code = browser.code() => code,
                // Cancelled. Nothing listens any more.
                _ = alive.changed() => return,
            };
            // From here it runs to its end: a token that nobody knows of would
            // stay in the account.
            let token = match code {
                Ok(code) => code.exchange().await,
                Err(end) => Err(end),
            };
            let _ = spawn_blocking(move || control.finish(id, &server, token)).await;
        });
        let control = Arc::clone(self);
        let opened = spawn_blocking(move || control.host.open_browser(&page)).await;
        let opened = opened.map_err(|error| CommandError::internal(error.to_string()))?;
        if opened.is_err() {
            self.cancel_sign_in();
        }
        opened
    }

    pub(super) fn open_browser_again(&self) -> Result<(), CommandError> {
        let page = match lock(&self.shown).signing_in.as_ref().map(|s| &s.step) {
            Some(Step::Browser { page }) => page.clone(),
            _ => {
                return Err(CommandError::new(
                    "sync.failed",
                    "This sign-in is over. Start again.",
                ))
            }
        };
        self.host.open_browser(&page)
    }

    pub(super) fn cancel_sign_in(&self) {
        self.show(|shown| {
            // Once the worker has it, only a sign-out ends it.
            if !shown.signing_in.as_ref().is_some_and(SigningIn::is_done) {
                shown.signing_in = None;
            }
        });
    }

    /// For a terminal. The app waits for the person, not the terminal.
    pub(crate) async fn sign_in_terminal(
        self: &Arc<Self>,
        typed: &str,
    ) -> Result<TerminalCode, CommandError> {
        self.may_sign_in()?;
        let server = address::check(typed).await?;
        let http = Http::new(&server.address)?;
        let terminal = Terminal::new(&http).await?;
        let code = TerminalCode {
            user_code: terminal.user_code.clone(),
            address: terminal.verification_uri.clone(),
            expires_in: terminal.expires_in,
        };
        let (id, mut alive) = self.begin(&server, Step::Terminal);
        let control = Arc::clone(self);
        spawn(async move {
            let token = tokio::select! {
                token = terminal.token(&http) => token,
                _ = alive.changed() => return,
            };
            let _ = spawn_blocking(move || control.finish(id, &server, token)).await;
        });
        Ok(code)
    }

    /// `None`: no terminal signs in, or it is done.
    pub(crate) fn terminal_step(&self) -> Option<TerminalStep> {
        let shown = lock(&self.shown);
        match shown.signing_in.as_ref()?.step {
            Step::Terminal | Step::Done { terminal: true } => Some(TerminalStep::Waiting),
            Step::Ended {
                reason,
                terminal: true,
            } => Some(match reason {
                SignInEnd::TimedOut => TerminalStep::TimedOut,
                SignInEnd::Refused => TerminalStep::Refused,
                SignInEnd::Failed => TerminalStep::Failed,
            }),
            _ => None,
        }
    }

    fn may_sign_in(&self) -> Result<(), CommandError> {
        // Without the files of this computer there is nothing to sync.
        self.host
            .files(None, Box::new(|_| Ok(())))
            .map_err(|message| CommandError::new("sync.failed", message))?;
        if lock(&self.running).is_some() && !self.is_signed_out() {
            return Err(CommandError::new(
                "sync.signed_in",
                "This computer is signed in already. Sign out first.",
            ));
        }
        Ok(())
    }

    /// Replaces a sign-in that runs. The receiver ends with it.
    fn begin(&self, server: &ServerInfo, step: Step) -> (u64, watch::Receiver<()>) {
        let (alive, ends) = watch::channel(());
        let id = self.show(|shown| {
            shown.next_sign_in += 1;
            shown.signing_in = Some(SigningIn {
                id: shown.next_sign_in,
                server: server.clone(),
                step,
                _alive: alive,
            });
            shown.next_sign_in
        });
        (id, ends)
    }

    fn finish(
        self: &Arc<Self>,
        id: u64,
        server: &ServerInfo,
        token: Result<TokenAnswer, SignInEnd>,
    ) {
        let end = match token {
            Err(end) => end,
            Ok(token) => match self.take_in(id, server, &token) {
                Ok(()) => return tracing::info!("this computer is signed in to a sync server"),
                Err(message) => {
                    tracing::warn!("the sign-in did not work: {message}");
                    // Nobody will use the token, so it must not stay valid.
                    if let Ok(http) = Http::new(&server.address) {
                        let http = http.signed_in(&token.access_token);
                        let _ = block_on(http.sign_out(&token.device_id, SHORT_TIME));
                    }
                    SignInEnd::Failed
                }
            },
        };
        self.show(|shown| {
            if let Some(ours) = shown.signing_in.as_mut().filter(|ours| ours.id == id) {
                let terminal = ours.is_terminal();
                ours.step = Step::Ended {
                    reason: end,
                    terminal,
                };
            }
        });
    }

    /// Save the sign-in and start to sync.
    fn take_in(
        self: &Arc<Self>,
        id: u64,
        server: &ServerInfo,
        token: &TokenAnswer,
    ) -> Result<(), String> {
        let http = Http::new(&server.address).map_err(|_| "no HTTP client")?;
        let http = http.signed_in(&token.access_token);
        let there = block_on(http.account()).map_err(|failure| format!("{failure:?}"))?;
        // From here on, a cancel is too late.
        let ours = self.show(|shown| {
            let ours = shown.signing_in.as_mut().filter(|ours| ours.id == id);
            ours.map(|ours| {
                ours.step = Step::Done {
                    terminal: ours.is_terminal(),
                }
            })
        });
        ours.ok_or("it was cancelled")?;
        // The one that the server does not know any more.
        self.stop();
        let before = self.folder.account();
        // An account without a key is not the one of before, and it must not get
        // the key of that one.
        let before =
            before.filter(|before| before.address == server.address && there.key_id.is_some());
        if before.is_none() {
            let forgotten = self.folder.forget_account();
            forgotten.map_err(|error| error.to_string())?;
        }
        let mut account = before.unwrap_or(Account {
            address: server.address.clone(),
            server_name: String::new(),
            token: String::new(),
            device_id: String::new(),
            seed: None,
            next_seed: None,
            locked: false,
            recovery_key_saved: false,
        });
        account.server_name = server.name.clone();
        account.token = token.access_token.clone();
        account.device_id = token.device_id.clone();
        // The person just signed in, so a key that does not fit needs no word
        // about a change: this computer has to be let in.
        let keys = account.seed().and_then(|seed| seed.keys().ok());
        let own = keys.as_ref().map(|keys| keys.key_id());
        account.locked = there.key_id.is_some() && there.key_id.as_deref() != own;
        let saved = self.folder.save_account(&account);
        saved.map_err(|error| error.to_string())?;
        self.start(account)
    }
}
