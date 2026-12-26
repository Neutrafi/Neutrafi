//! Signing in, SYNC.md section 4: in the browser with a listener on this
//! computer, or in a terminal with a code to type.

use super::contract::SignInEnd;
use super::http::{token_answer, token_error, Failure, Http};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{digest, SHA256};
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use nf_sync::wire::{TokenAnswer, CLIENT_ID};
use reqwest::Url;
use serde::Deserialize;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Semaphore};
use tokio::time::{sleep, timeout, Instant};

/// An unfinished sign-in ends after this time.
const TIME_LIMIT: Duration = Duration::from_secs(10 * 60);
/// A browser sends its request at once.
const READ_TIME: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 8 * 1024;
const MAX_CONNECTIONS: usize = 32;
const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// 32 random bytes as text.
fn secret() -> Result<String, Failure> {
    let mut bytes = [0; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| {
        tracing::warn!("sync has no random numbers");
        Failure::NoAnswer
    })?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

/// A sign-in that waits for the browser.
pub(super) struct Browser {
    http: Http,
    listener: TcpListener,
    /// Where the server sends the browser back to.
    here: String,
    /// Tells the browser of this person from a page that opens the same address.
    state: String,
    /// Tells this app from another one that got hold of the code (PKCE).
    verifier: String,
}

impl Browser {
    pub(super) async fn new(http: Http) -> Result<Self, Failure> {
        // Only this computer reaches this address, not the network around it.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        let port = listener
            .as_ref()
            .ok()
            .and_then(|l| Some(l.local_addr().ok()?.port()));
        let (Ok(listener), Some(port)) = (listener, port) else {
            tracing::warn!("sync cannot listen for the answer of the browser");
            return Err(Failure::NoAnswer);
        };
        Ok(Self {
            http,
            listener,
            here: format!("http://127.0.0.1:{port}/"),
            state: secret()?,
            verifier: secret()?,
        })
    }

    /// The page to open.
    pub(super) fn page(&self) -> Result<String, Failure> {
        let challenge = digest(&SHA256, self.verifier.as_bytes());
        let query = [
            ("response_type", "code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", &self.here),
            ("state", &self.state),
            ("code_challenge", &BASE64_URL_SAFE_NO_PAD.encode(challenge)),
            ("code_challenge_method", "S256"),
        ];
        let page = format!("{}/authorize", self.http.address());
        Url::parse_with_params(&page, query)
            .map(String::from)
            .map_err(|_| Failure::Nonsense)
    }

    /// Wait until the browser comes back with the code. Then nothing listens
    /// any more. Dropping this ends the sign-in.
    pub(super) async fn code(self) -> Result<Code, SignInEnd> {
        let waiting = timeout(TIME_LIMIT, self.answer());
        let code = waiting.await.map_err(|_| SignInEnd::TimedOut)??;
        Ok(Code {
            http: self.http,
            here: self.here,
            verifier: self.verifier,
            code,
        })
    }

    /// The first request with the right `state` decides. Anybody on this
    /// computer, and any web page, can send others: they change nothing.
    async fn answer(&self) -> Result<String, SignInEnd> {
        let room = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let (found, mut decided) = mpsc::channel(1);
        loop {
            let connection = tokio::select! {
                Some(answer) = decided.recv() => return answer,
                connection = self.listener.accept() => connection,
            };
            let stream = match connection {
                Ok((stream, _)) => stream,
                Err(error) => {
                    tracing::warn!("sync could not take a connection: {error}");
                    sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            // Too many at once: this one is closed. A browser tries again.
            let Ok(place) = Arc::clone(&room).try_acquire_owned() else {
                continue;
            };
            let judge = Judge {
                state: self.state.clone(),
                address: self.http.address().to_owned(),
            };
            let found = found.clone();
            tokio::spawn(async move {
                let _place = place;
                if let Ok(Some(answer)) = timeout(READ_TIME, judge.serve(stream)).await {
                    let _ = found.try_send(answer);
                }
            });
        }
    }
}

/// Reads one request of the browser and answers it.
struct Judge {
    state: String,
    address: String,
}

impl Judge {
    async fn serve(&self, mut stream: TcpStream) -> Option<Result<String, SignInEnd>> {
        let mut request = Vec::new();
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            if request.len() >= MAX_REQUEST_BYTES || stream.read_buf(&mut request).await.ok()? == 0
            {
                return None;
            }
        }
        let request = String::from_utf8_lossy(&request);
        let answer = self.judge(request.lines().next().unwrap_or_default());
        let text = match &answer {
            None => {
                let page = "Neutrafi did not ask for this page. You can close it.";
                format!(
                    "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                )
            }
            // The page of the server replaces this address, which has the code
            // in it, in the history of the browser.
            Some(result) => {
                let page = if result.is_ok() {
                    "signed-in"
                } else {
                    "not-signed-in"
                };
                format!(
                    "HTTP/1.1 303 See Other\r\nLocation: {}/{page}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
                    self.address
                )
            }
        };
        // The sign-in goes on, whether or not the browser gets its page.
        let _ = stream.write_all(text.as_bytes()).await;
        let _ = stream.shutdown().await;
        answer
    }

    /// `None`: not the answer to this sign-in.
    fn judge(&self, first_line: &str) -> Option<Result<String, SignInEnd>> {
        let mut words = first_line.split(' ');
        let (Some("GET"), Some(target)) = (words.next(), words.next()) else {
            return None;
        };
        let url = Url::parse("http://127.0.0.1/").ok()?.join(target).ok()?;
        if url.path() != "/" || !target.starts_with('/') {
            return None;
        }
        // A value that is there twice counts as missing.
        let value = |name: &str| {
            let mut values = url.query_pairs().filter(|(key, _)| key == name);
            let value = values.next().map(|(_, value)| value.into_owned());
            value.filter(|_| values.next().is_none())
        };
        let state = value("state")?;
        verify_slices_are_equal(state.as_bytes(), self.state.as_bytes()).ok()?;
        // Another server that the person signs in to at the same time must not
        // pass its code off as one of this server (RFC 9207).
        if value("iss").as_deref() != Some(&self.address) {
            tracing::warn!("the sign-in ended: the answer is not from the sync server");
            return Some(Err(SignInEnd::Failed));
        }
        Some(match (value("error"), value("code")) {
            (Some(error), _) if error == "access_denied" => Err(SignInEnd::Refused),
            (None, Some(code)) if (1..=1024).contains(&code.len()) => Ok(code),
            _ => Err(SignInEnd::Failed),
        })
    }
}

/// The answer of the browser. It has to become a token within a minute.
pub(super) struct Code {
    http: Http,
    here: String,
    verifier: String,
    code: String,
}

impl Code {
    pub(super) async fn exchange(&self) -> Result<TokenAnswer, SignInEnd> {
        let fields = [
            ("grant_type", "authorization_code"),
            ("code", self.code.as_str()),
            ("redirect_uri", &self.here),
            ("code_verifier", &self.verifier),
        ];
        let answer = self.http.form("/token", &fields).await;
        let answer = answer.map_err(|_| SignInEnd::Failed)?;
        if answer.status == 200 {
            return token_answer(&answer).map_err(|_| SignInEnd::Failed);
        }
        tracing::warn!("the sync server refused the sign-in: {}", answer.status);
        Err(SignInEnd::Failed)
    }
}

/// A sign-in in a terminal: the person types a code on a page of the server,
/// on any computer or phone.
#[derive(Deserialize)]
pub(super) struct Terminal {
    device_code: String,
    pub(super) user_code: String,
    pub(super) verification_uri: String,
    pub(super) expires_in: u64,
    #[serde(default = "five")]
    interval: u64,
}

fn five() -> u64 {
    5
}

impl Terminal {
    pub(super) async fn new(http: &Http) -> Result<Self, Failure> {
        let answer = http.form("/device_authorization", &[]).await?;
        if answer.status != 200 {
            return Err(Failure::Status {
                status: answer.status,
                code: None,
                retry_after: None,
            });
        }
        let mut terminal: Self = answer.json()?;
        // Both go to a terminal, where a control character is a command.
        let plain = |text: &str, most: usize| {
            (1..=most).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
        };
        let own_page = terminal.verification_uri.strip_prefix(http.address());
        if !plain(&terminal.user_code, 32)
            || !plain(&terminal.verification_uri, 300)
            || !own_page.is_some_and(|rest| rest.starts_with('/'))
        {
            return Err(Failure::Nonsense);
        }
        terminal.expires_in = terminal.expires_in.min(TIME_LIMIT.as_secs());
        terminal.interval = terminal.interval.clamp(1, 60);
        Ok(terminal)
    }

    pub(super) async fn token(&self, http: &Http) -> Result<TokenAnswer, SignInEnd> {
        let fields = [
            ("grant_type", DEVICE_CODE_GRANT),
            ("device_code", self.device_code.as_str()),
        ];
        let end = Instant::now() + Duration::from_secs(self.expires_in);
        let mut interval = self.interval;
        while Instant::now() < end {
            sleep(Duration::from_secs(interval)).await;
            // The network may be away for a moment.
            let Ok(answer) = http.form("/token", &fields).await else {
                continue;
            };
            if answer.status == 200 {
                return token_answer(&answer).map_err(|_| SignInEnd::Failed);
            }
            match token_error(&answer).as_str() {
                "authorization_pending" => {}
                "slow_down" => interval = (interval + 5).min(60),
                "access_denied" => return Err(SignInEnd::Refused),
                "expired_token" => return Err(SignInEnd::TimedOut),
                _ if answer.status >= 429 => interval = (interval + 5).min(60),
                _ => return Err(SignInEnd::Failed),
            }
        }
        Err(SignInEnd::TimedOut)
    }
}
