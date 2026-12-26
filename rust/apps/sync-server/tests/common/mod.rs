//! A server in this process and the clients that talk to it over HTTP.
#![allow(dead_code)] // Each test file uses its own part.

use std::path::Path;

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use neutrafi_sync::Settings;
use nf_sync::wire::{ErrorAnswer, ErrorCode, TokenAnswer, KEY_HEADER, VERSION_HEADER};
use reqwest::{header, Client, Method, RequestBuilder, Response, StatusCode, Url};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub const PASSWORD: &str = "correct horse battery";
pub const APP: &str = "http://127.0.0.1:49152/";
pub const KEY: &str = "0123456789abcdef0123456789abcdef";
pub const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
pub const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
pub const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

pub struct Server {
    pub address: String,
    pub dir: TempDir,
    pub http: Client,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Server {
    pub async fn start() -> Self {
        Self::with(|settings| settings).await
    }

    pub async fn with(change: impl FnOnce(Settings) -> Settings) -> Self {
        Self::in_folder(tempfile::tempdir().expect("dir"), change).await
    }

    pub async fn in_folder(dir: TempDir, change: impl FnOnce(Settings) -> Settings) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("port");
        let address = format!("http://{}", listener.local_addr().expect("address"));
        let settings = change(Settings::new(&address, dir.path()).expect("settings"));
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(neutrafi_sync::serve(settings, listener, async {
            let _ = stopped.await;
        }));
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .expect("client");
        Self {
            address,
            dir,
            http,
            stop: Some(stop),
            task,
        }
    }

    pub async fn stop(mut self) -> TempDir {
        self.stop.take().expect("running").send(()).expect("stop");
        self.task.await.expect("no panic").expect("clean stop");
        self.dir
    }

    /// The database, as another process sees it.
    pub fn database(&self) -> Connection {
        Connection::open(self.dir.path().join("neutrafi-sync.db")).expect("database")
    }

    /// An invite link of the owner.
    pub fn invite(&self, name: &str) -> String {
        invite_in(self.dir.path(), &self.address, name)
    }

    pub async fn get(&self, path: &str) -> Response {
        let request = self.http.get(format!("{}{path}", self.address));
        request.send().await.expect("answer")
    }

    /// Posts a form the way a browser does from a page of this server.
    pub async fn submit(&self, path: &str, form: &[(&str, &str)]) -> Response {
        self.submit_from(Some(&self.address), path, form).await
    }

    pub async fn submit_from(
        &self,
        origin: Option<&str>,
        path: &str,
        form: &[(&str, &str)],
    ) -> Response {
        let mut request = self.http.post(format!("{}{path}", self.address)).form(form);
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        request.send().await.expect("answer")
    }

    /// A new account with [`PASSWORD`].
    pub async fn account(&self, name: &str) {
        let link = self.invite(name);
        let path = link.strip_prefix(&self.address).expect("own link");
        let page = self.submit(path, &[("password", PASSWORD)]).await;
        assert_eq!(page.status(), StatusCode::OK);
    }

    pub async fn sign_in_form(&self, name: &str, password: &str) -> Response {
        let form = [("name", name), ("password", password)];
        self.submit(&authorize_path(&[]), &form).await
    }

    /// The authorization code for `name`.
    pub async fn code(&self, name: &str) -> String {
        let answer = self.sign_in_form(name, PASSWORD).await;
        query(&location(&answer), "code").expect("code")
    }

    pub async fn exchange(&self, code: &str) -> Response {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("client_id", "neutrafi-desktop"),
            ("code", code),
            ("redirect_uri", APP),
            ("code_verifier", VERIFIER),
        ])
        .await
    }

    pub async fn token(&self, form: &[(&str, &str)]) -> Response {
        self.submit_from(None, "/token", form).await
    }

    /// Signs a new computer in to the account `name`.
    pub async fn computer(&self, name: &str) -> Computer {
        let answer = self.exchange(&self.code(name).await).await;
        assert_eq!(answer.status(), StatusCode::OK);
        Computer {
            http: self.http.clone(),
            address: self.address.clone(),
            signed_in: read(answer).await,
            key: KEY.to_owned(),
        }
    }

    /// A new account with one computer that claimed [`KEY`].
    pub async fn ready(&self, name: &str) -> Computer {
        self.account(name).await;
        let computer = self.computer(name).await;
        computer.claim().await;
        computer
    }
}

pub fn invite_in(dir: &Path, address: &str, name: &str) -> String {
    let settings = Settings::new(address, dir).expect("settings");
    neutrafi_sync::invite(&settings, name).expect("invite").link
}

/// `/authorize` as the app asks for it, with some parameters changed. An empty
/// value leaves the parameter out.
pub fn authorize_path(changes: &[(&str, &str)]) -> String {
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", "neutrafi-desktop"),
        ("redirect_uri", APP),
        ("state", "state-of-the-app"),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
    ];
    for (name, value) in changes {
        match pairs.iter_mut().find(|(known, _)| known == name) {
            Some(pair) => pair.1 = value,
            None => pairs.push((name, value)),
        }
    }
    pairs.retain(|(_, value)| !value.is_empty());
    let url = Url::parse_with_params("http://x/authorize", pairs).expect("url");
    format!("{}?{}", url.path(), url.query().expect("query"))
}

pub struct Computer {
    http: Client,
    address: String,
    pub signed_in: TokenAnswer,
    pub key: String,
}

impl Computer {
    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.address))
            .bearer_auth(&self.signed_in.access_token)
            .header(KEY_HEADER, &self.key)
    }

    pub async fn send(&self, method: Method, path: &str) -> Response {
        self.request(method, path).send().await.expect("answer")
    }

    pub async fn send_json(&self, method: Method, path: &str, body: Value) -> Response {
        let request = self.request(method, path).json(&body);
        request.send().await.expect("answer")
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> T {
        let answer = self.send(Method::GET, path).await;
        assert_eq!(answer.status(), StatusCode::OK, "{path}");
        read(answer).await
    }

    pub async fn claim(&self) {
        let body = json!({ "key_id": self.key });
        let answer = self.send_json(Method::PUT, "/v1/account/key", body).await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    }

    pub async fn write(&self, id: &str, version: u64, envelope: impl Into<Vec<u8>>) -> Response {
        self.request(Method::PUT, &format!("/v1/docs/{id}"))
            .header(VERSION_HEADER, version)
            .body(envelope.into())
            .send()
            .await
            .expect("answer")
    }

    pub async fn wrote(&self, id: &str, version: u64, envelope: impl Into<Vec<u8>>) {
        let answer = self.write(id, version, envelope).await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT, "{id} {version}");
    }
}

/// A document id that is easy to tell apart.
pub fn doc(number: u32) -> String {
    format!("{number:032x}")
}

pub fn message(byte: u8, length: usize) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(vec![byte; length])
}

pub async fn read<T: DeserializeOwned>(answer: Response) -> T {
    answer.json().await.expect("JSON")
}

/// Checks the status and the code of an error under `/v1`.
pub async fn refused(answer: Response, status: StatusCode, code: ErrorCode) -> ErrorAnswer {
    assert_eq!(answer.status(), status);
    let error: ErrorAnswer = read(answer).await;
    assert_eq!(error.error.code, code);
    error
}

/// Checks an error of `/token`.
pub async fn oauth_error(answer: Response, error: &str) {
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    assert_eq!(read::<Value>(answer).await["error"], error);
}

pub fn location(answer: &Response) -> Url {
    assert_eq!(answer.status(), StatusCode::SEE_OTHER);
    let location = answer.headers()[header::LOCATION].to_str().expect("text");
    Url::parse(location).expect("address")
}

pub fn query(url: &Url, name: &str) -> Option<String> {
    let mut pairs = url.query_pairs();
    pairs
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

/// The value of a hidden field in a page.
pub fn hidden(html: &str, name: &str) -> String {
    let start = format!("name=\"{name}\" value=\"");
    let (_, rest) = html.split_once(&start).expect("field");
    rest.split_once('"').expect("end").0.to_owned()
}
