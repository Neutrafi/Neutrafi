//! Requests to a sync server, SYNC.md section 6. Anybody can run one, and it may
//! answer anything. So each answer has a limit in size and time, no redirect is
//! followed, and no text of the server ends up in an error message.

use crate::CommandError;
use nf_sync::engine::ServerError;
use nf_sync::wire::{
    Account, ClaimKey, Devices, Documents, ErrorAnswer, ErrorCode, Join, JoinCreated, JoinMessage,
    Joins, NewJoin, Reset, TokenAnswer, VersionEntry, Versions, CLIENT_ID, KEY_HEADER,
    MAX_ENVELOPE_BYTES, VERSION_HEADER,
};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{Client, Method, RequestBuilder};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const CONNECT_TIME: Duration = Duration::from_secs(10);
/// For a request with its answer. Enough for the largest document on a slow line.
const REQUEST_TIME: Duration = Duration::from_secs(60);
/// For the small ones of a sign-in, which a terminal waits for.
const SIGN_IN_TIME: Duration = Duration::from_secs(15);
/// For what is only polite to tell the server.
pub(super) const SHORT_TIME: Duration = Duration::from_secs(5);
/// Enough for the list of the largest account that the engine reads.
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// Longer than any code that a server of ours gives.
const MAX_ID_CHARS: usize = 128;

/// Why there is no useful answer. No text in here comes from the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// The person wants something else first. The request is tried again later.
    Interrupted,
    NoAnswer,
    Certificate,
    /// Too large, or not what the protocol says.
    Nonsense,
    /// A request to be let in is over.
    Gone,
    Status {
        status: u16,
        code: Option<ErrorCode>,
        retry_after: Option<Duration>,
    },
}

impl Failure {
    fn of(error: &reqwest::Error) -> Self {
        if is_certificate(error) {
            Self::Certificate
        } else {
            Self::NoAnswer
        }
    }

    fn has(&self, wanted: ErrorCode) -> bool {
        matches!(self, Self::Status { code: Some(code), .. } if *code == wanted)
    }

    pub(super) fn is_signed_out(&self) -> bool {
        // Only with the code of a sync server. A proxy in front of it, or the
        // page of a hotel, also says 401 and must not end the sign-in.
        matches!(self, Self::Status { status: 401, .. }) && self.has(ErrorCode::SignedOut)
    }

    pub(super) fn is_key_changed(&self) -> bool {
        self.has(ErrorCode::KeyChanged)
    }

    /// The server is there and asks to wait. This is no problem to show.
    pub(super) fn is_slow_down(&self) -> bool {
        matches!(self, Self::Status { status: 429, .. })
    }

    /// The server understood it and says no, because something else came first.
    pub(super) fn is_refused(&self) -> bool {
        matches!(
            self,
            Self::Status {
                status: 400 | 404 | 409,
                ..
            }
        )
    }

    pub(super) fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Status { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::Interrupted => "The sync goes on in a moment.",
            Self::NoAnswer => {
                "The sync server does not answer. Check that it runs and that this computer is on the right network."
            }
            Self::Certificate => {
                "The certificate of the sync server is not trusted by this computer."
            }
            Self::Nonsense => "The sync server gave an answer that Neutrafi does not understand.",
            Self::Gone => "This request is over. Ask again on the other computer.",
            Self::Status { .. } if self.is_signed_out() => {
                "This computer is signed out. Sign in again to sync."
            }
            Self::Status { status: 429, .. } => {
                "The sync server asks to wait. Try again in a minute."
            }
            Self::Status { status: 507, .. } => {
                "The storage of the account is full. Delete something to make room."
            }
            Self::Status { .. } if self.is_key_changed() => {
                "The key of the account changed. This computer has to be let in again."
            }
            Self::Status { .. } => "The sync server has a problem. Try again later.",
        }
    }
}

/// For something that the person asked for.
impl From<Failure> for CommandError {
    fn from(failure: Failure) -> Self {
        let code = match &failure {
            Failure::NoAnswer => "sync.no_answer",
            Failure::Certificate => "sync.certificate",
            _ if failure.is_signed_out() => "sync.signed_out",
            _ => "sync.failed",
        };
        Self::new(code, failure.message())
    }
}

/// For the engine.
impl From<Failure> for ServerError {
    fn from(failure: Failure) -> Self {
        match &failure {
            _ if failure.is_signed_out() => Self::SignedOut,
            _ if failure.is_key_changed() => Self::KeyChanged,
            _ if failure.has(ErrorCode::Version) || failure.has(ErrorCode::NotFound) => {
                Self::Changed
            }
            Failure::Status { status: 413, .. } => Self::TooLarge,
            Failure::Status { status: 507, .. } => Self::Full,
            _ => Self::Unavailable {
                message: failure.message().to_owned(),
                retry_after: failure.retry_after(),
            },
        }
    }
}

fn is_certificate(error: &(dyn Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(rustls::Error::InvalidCertificate(_)) = error.downcast_ref() {
            return true;
        }
        // An I/O error leaves out the error inside it when asked for its source.
        let inside = error.downcast_ref::<std::io::Error>();
        if let Some(inside) = inside.and_then(std::io::Error::get_ref) {
            if is_certificate(inside) {
                return true;
            }
        }
        next = error.source();
    }
    false
}

/// Ends a running sync when the person wants something else, so that they do not
/// wait for a slow server. The sync goes on right after it.
#[derive(Default)]
pub(super) struct Interrupt {
    waiting: AtomicUsize,
    wake: tokio::sync::Notify,
}

impl Interrupt {
    pub(super) fn add(&self) {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }

    pub(super) fn done(&self) {
        self.waiting.fetch_sub(1, Ordering::SeqCst);
    }

    async fn wanted(&self) {
        while self.waiting.load(Ordering::SeqCst) == 0 {
            self.wake.notified().await;
        }
    }
}

pub(super) struct Answer {
    pub(super) status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    pub(super) fn json<T: DeserializeOwned>(&self) -> Result<T, Failure> {
        serde_json::from_slice(&self.body).map_err(|_| Failure::Nonsense)
    }

    fn succeeded(self) -> Result<Self, Failure> {
        if (200..300).contains(&self.status) {
            return Ok(self);
        }
        let retry_after = self.headers.get(RETRY_AFTER);
        let retry_after = retry_after
            .and_then(|seconds| seconds.to_str().ok()?.trim().parse().ok())
            .map(|seconds| Duration::from_secs(seconds).min(MAX_RETRY_AFTER));
        let error = self.json::<ErrorAnswer>().ok();
        Err(Failure::Status {
            status: self.status,
            code: error.map(|answer| answer.error.code),
            retry_after,
        })
    }

    /// The version and the envelope.
    fn envelope(self) -> Result<(u64, Vec<u8>), Failure> {
        let version = self.headers.get(VERSION_HEADER);
        let version = version.and_then(|version| version.to_str().ok()?.parse().ok());
        Ok((version.ok_or(Failure::Nonsense)?, self.body))
    }
}

/// One server and, after the sign-in, one computer there.
#[derive(Clone)]
pub(super) struct Http {
    client: Client,
    /// Scheme, host and port, as `address::parse` returns it.
    address: String,
    token: Option<String>,
    interrupt: Option<Arc<Interrupt>>,
}

impl Http {
    pub(super) fn new(address: &str) -> Result<Self, Failure> {
        let local = address.starts_with("http://");
        let mut client = Client::builder()
            // A redirect could lead the token to another host.
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!local)
            .user_agent(concat!("Neutrafi/", env!("CARGO_PKG_VERSION")))
            .referer(false)
            .connect_timeout(CONNECT_TIME)
            .timeout(REQUEST_TIME);
        if local {
            // Without encryption nothing may leave this computer.
            client = client.no_proxy();
        }
        Ok(Self {
            client: client.build().map_err(|error| {
                tracing::warn!("sync has no HTTP client: {error}");
                Failure::NoAnswer
            })?,
            address: address.to_owned(),
            token: None,
            interrupt: None,
        })
    }

    pub(super) fn signed_in(mut self, token: &str) -> Self {
        self.token = Some(token.to_owned());
        self
    }

    /// The same, but the person can interrupt each request.
    pub(super) fn interrupted_by(&self, interrupt: &Arc<Interrupt>) -> Self {
        Self {
            interrupt: Some(Arc::clone(interrupt)),
            ..self.clone()
        }
    }

    pub(super) fn address(&self) -> &str {
        &self.address
    }

    pub(super) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let request = self
            .client
            .request(method, format!("{}{path}", self.address));
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    pub(super) async fn send(
        &self,
        request: RequestBuilder,
        limit: usize,
    ) -> Result<Answer, Failure> {
        let work = async {
            let mut answer = request.send().await.map_err(|error| Failure::of(&error))?;
            let mut body = Vec::new();
            while let Some(part) = answer.chunk().await.map_err(|error| Failure::of(&error))? {
                if body.len() + part.len() > limit {
                    return Err(Failure::Nonsense);
                }
                body.extend_from_slice(&part);
            }
            Ok(Answer {
                status: answer.status().as_u16(),
                headers: std::mem::take(answer.headers_mut()),
                body,
            })
        };
        match &self.interrupt {
            Some(interrupt) => tokio::select! {
                biased;
                () = interrupt.wanted() => Err(Failure::Interrupted),
                answer = work => answer,
            },
            None => work.await,
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        let request = self.request(Method::GET, path);
        self.send(request, MAX_JSON_BYTES)
            .await?
            .succeeded()?
            .json()
    }

    async fn tell(&self, request: RequestBuilder) -> Result<(), Failure> {
        self.send(request, MAX_JSON_BYTES)
            .await?
            .succeeded()
            .map(drop)
    }

    /// `/token` and `/device_authorization` have errors of their own.
    pub(super) async fn form(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<Answer, Failure> {
        let request = self
            .request(Method::POST, path)
            .timeout(SIGN_IN_TIME)
            .form(&[&[("client_id", CLIENT_ID)], fields].concat());
        self.send(request, MAX_JSON_BYTES).await
    }

    // --- Account and computers ---

    pub(super) async fn account(&self) -> Result<Account, Failure> {
        let mut account: Account = self.get("/v1/account").await?;
        account.sign_in = tidy(&account.sign_in);
        account.account_name = account.account_name.map(|name| tidy(&name));
        Ok(account)
    }

    pub(super) async fn claim(&self, key_id: &str) -> Result<(), Failure> {
        let request = self.request(Method::PUT, "/v1/account/key");
        let key_id = key_id.to_owned();
        self.tell(request.json(&ClaimKey { key_id })).await
    }

    pub(super) async fn reset(&self, old_key_id: &str, key_id: &str) -> Result<(), Failure> {
        let request = self.request(Method::POST, "/v1/account/reset");
        let (old_key_id, key_id) = (old_key_id.to_owned(), key_id.to_owned());
        self.tell(request.json(&Reset { old_key_id, key_id })).await
    }

    pub(super) async fn delete_account(&self) -> Result<(), Failure> {
        self.tell(self.request(Method::DELETE, "/v1/account")).await
    }

    pub(super) async fn devices(&self) -> Result<Vec<nf_sync::wire::Device>, Failure> {
        let mut devices = self.get::<Devices>("/v1/devices").await?.devices;
        devices.retain(|device| is_id(&device.id));
        devices.truncate(200);
        Ok(devices)
    }

    /// `within`: how long the person waits for it.
    pub(super) async fn sign_out(&self, device: &str, within: Duration) -> Result<(), Failure> {
        let request = self.request(Method::DELETE, &format!("/v1/devices/{}", id(device)?));
        self.tell(request.timeout(within)).await
    }

    // --- Documents ---

    pub(super) async fn documents(&self, key_id: &str) -> Result<Documents, Failure> {
        let request = self.request(Method::GET, "/v1/docs");
        self.send(request.header(KEY_HEADER, key_id), MAX_JSON_BYTES)
            .await?
            .succeeded()?
            .json()
    }

    pub(super) async fn document(
        &self,
        key_id: &str,
        document: &str,
    ) -> Result<(u64, Vec<u8>), Failure> {
        let request = self.request(Method::GET, &format!("/v1/docs/{}", id(document)?));
        self.send(request.header(KEY_HEADER, key_id), MAX_ENVELOPE_BYTES)
            .await?
            .succeeded()?
            .envelope()
    }

    pub(super) async fn save_document(
        &self,
        key_id: &str,
        document: &str,
        version: u64,
        envelope: &[u8],
    ) -> Result<(), Failure> {
        let request = self
            .request(Method::PUT, &format!("/v1/docs/{}", id(document)?))
            .header(KEY_HEADER, key_id)
            .header(VERSION_HEADER, version)
            .body(envelope.to_vec());
        self.tell(request).await
    }

    pub(super) async fn versions(
        &self,
        key_id: &str,
        document: &str,
    ) -> Result<Vec<VersionEntry>, Failure> {
        let path = format!("/v1/docs/{}/versions", id(document)?);
        let request = self.request(Method::GET, &path).header(KEY_HEADER, key_id);
        let answer = self.send(request, MAX_JSON_BYTES).await?.succeeded()?;
        Ok(answer.json::<Versions>()?.versions)
    }

    pub(super) async fn old_document(
        &self,
        key_id: &str,
        document: &str,
        version: u64,
    ) -> Result<Vec<u8>, Failure> {
        let path = format!("/v1/docs/{}/versions/{version}", id(document)?);
        let request = self.request(Method::GET, &path).header(KEY_HEADER, key_id);
        let answer = self.send(request, MAX_ENVELOPE_BYTES).await?.succeeded()?;
        Ok(answer.body)
    }

    // --- Requests to be let in ---

    pub(super) async fn joins(&self) -> Result<Vec<Join>, Failure> {
        let mut joins = self.get::<Joins>("/v1/joins").await?.joins;
        joins.retain(|join| is_id(&join.id) && is_id(&join.device_id));
        joins.truncate(20);
        Ok(joins)
    }

    pub(super) async fn ask_to_join(&self, request: String) -> Result<String, Failure> {
        let body = NewJoin { request };
        let request = self.request(Method::POST, "/v1/joins").json(&body);
        let answer = self.send(request, MAX_JSON_BYTES).await?.succeeded()?;
        let created: JoinCreated = answer.json()?;
        id(&created.id)?;
        Ok(created.id)
    }

    /// `step` is `answer`, `reveal` or `grant`.
    pub(super) async fn join_message(
        &self,
        join: &str,
        step: &str,
        message: &str,
    ) -> Result<(), Failure> {
        let path = format!("/v1/joins/{}/{step}", id(join)?);
        let message = message.to_owned();
        let request = self.request(Method::PUT, &path);
        self.tell(request.json(&JoinMessage { message })).await
    }

    pub(super) async fn end_join(&self, join: &str) -> Result<(), Failure> {
        let request = self.request(Method::DELETE, &format!("/v1/joins/{}", id(join)?));
        self.tell(request.timeout(SHORT_TIME)).await
    }
}

/// An answer of `/token`, if it is a good one.
pub(super) fn token_answer(answer: &Answer) -> Result<TokenAnswer, Failure> {
    let token: TokenAnswer = answer.json()?;
    // The token goes into a header and the id into addresses.
    let fine = is_id(&token.device_id)
        && token.token_type.eq_ignore_ascii_case("bearer")
        && (1..=1024).contains(&token.access_token.len())
        && token
            .access_token
            .bytes()
            .all(|byte| byte.is_ascii_graphic());
    if fine {
        Ok(token)
    } else {
        Err(Failure::Nonsense)
    }
}

/// The error code of `/token`, RFC 6749 section 5.2.
pub(super) fn token_error(answer: &Answer) -> String {
    #[derive(Deserialize)]
    struct OauthError {
        error: String,
    }
    let error = answer.json::<OauthError>();
    error.map(|answer| answer.error).unwrap_or_default()
}

/// An id that the server chose. It becomes a part of an address, so it must not
/// lead to another one.
fn is_id(text: &str) -> bool {
    (1..=MAX_ID_CHARS).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn id(text: &str) -> Result<&str, Failure> {
    if is_id(text) {
        Ok(text)
    } else {
        Err(Failure::Nonsense)
    }
}

/// A short text of the server that the page shows.
pub(super) fn tidy(text: &str) -> String {
    let shown = text.chars().filter(|character| !character.is_control());
    shown.take(100).collect::<String>().trim().to_owned()
}
