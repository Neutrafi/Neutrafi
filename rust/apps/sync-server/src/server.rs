//! The routes, the connections and the clean-up.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::serve::Listener;
use axum::Router;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use nf_sync::wire::{Discovery, DISCOVERY_PATH, MAX_ENVELOPE_BYTES, PROTOCOL, PROTOCOL_VERSION};
use serde::Serialize;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::accounts::Passwords;
use crate::db::{clean_up, now_ms, Db};
use crate::error::{ApiError, PageError};
use crate::limits::{PerMinute, Terminals, Waiting, SIGN_IN_MS};
use crate::provider::Provider;
use crate::sign_in::{Code, Confirm, ProviderSignIn};
use crate::{api, docs, joins, pages, sign_in, token, Settings};

/// Everything but an envelope is small.
const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 512;
/// Longer than the two minutes that Caddy keeps an unused connection, so that
/// the proxy closes it first and never sends a request into a closed one.
const IDLE: Duration = Duration::from_secs(150);
/// For one request with its body.
const MAX_REQUEST: Duration = Duration::from_secs(60);
/// Shorter than the ten seconds that Docker waits before it kills a program.
const MAX_STOP: Duration = Duration::from_secs(8);
const CLEAN_UP_EVERY: Duration = Duration::from_secs(60 * 60);
const WRONG_PASSWORDS_PER_MINUTE: u32 = 5;
const CODE_MS: i64 = 60_000;

pub(crate) struct App {
    pub(crate) settings: Settings,
    pub(crate) db: Db,
    pub(crate) passwords: Passwords,
    pub(crate) provider: Option<Provider>,
    pub(crate) wrong_passwords: PerMinute<String>,
    pub(crate) requests: PerMinute<String>,
    pub(crate) codes: Waiting<Code>,
    pub(crate) at_provider: Waiting<ProviderSignIn>,
    pub(crate) confirms: Waiting<Confirm>,
    pub(crate) terminals: Terminals,
}

/// Runs the server on `listener` until `stop` is done, then finishes the open
/// requests.
pub async fn serve(
    settings: Settings,
    mut listener: TcpListener,
    stop: impl Future<Output = ()>,
) -> Result<()> {
    let provider = settings
        .provider
        .as_ref()
        .map(|provider| Provider::new(provider, &settings.issuer))
        .transpose()?;
    let app = Arc::new(App {
        db: Db::open(&settings.data_dir)?,
        passwords: Passwords::new()?,
        provider,
        wrong_passwords: PerMinute::new(WRONG_PASSWORDS_PER_MINUTE),
        requests: PerMinute::new(settings.requests_per_minute),
        codes: Waiting::new(CODE_MS),
        at_provider: Waiting::new(SIGN_IN_MS),
        confirms: Waiting::new(SIGN_IN_MS),
        terminals: Terminals::default(),
        settings,
    });
    let service = TowerToHyperService::new(router(app.clone()));
    // `axum::serve` has no limits for slow and unused connections.
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(IDLE);
    let connections = GracefulShutdown::new();
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut stop = pin!(stop);
    // Ends with this function, also when the caller drops it.
    let mut cleaner = JoinSet::new();
    cleaner.spawn(keep_clean(app));
    loop {
        let next = async {
            let slot = slots.clone().acquire_owned().await;
            (Listener::accept(&mut listener).await.0, slot)
        };
        let (stream, slot) = tokio::select! {
            next = next => next,
            () = &mut stop => break,
        };
        let connection = http.serve_connection(TokioIo::new(stream), service.clone());
        let connection = connections.watch(connection);
        tokio::spawn(async move {
            // An error here is a client that left.
            let _ = connection.await;
            drop(slot);
        });
    }
    drop(listener);
    if tokio::time::timeout(MAX_STOP, connections.shutdown())
        .await
        .is_err()
    {
        tracing::warn!("Some requests did not finish in time");
    }
    Ok(())
}

async fn keep_clean(app: Arc<App>) {
    loop {
        let cleaned = app
            .db
            .run(|tx| -> Result<()> { Ok(clean_up(tx, now_ms())?) })
            .await;
        if let Err(error) = cleaned {
            tracing::error!("Cannot remove old data: {error:#}");
        }
        app.forget_old(now_ms());
        tokio::time::sleep(CLEAN_UP_EVERY).await;
    }
}

impl App {
    fn forget_old(&self, now: i64) {
        self.wrong_passwords.forget_old(now);
        self.requests.forget_old(now);
        self.codes.forget_old(now);
        self.at_provider.forget_old(now);
        self.confirms.forget_old(now);
        self.terminals.forget_old(now);
    }
}

fn router(app: Arc<App>) -> Router {
    Router::new()
        .route(DISCOVERY_PATH, get(discovery))
        .route("/healthz", get(health))
        .route("/style.css", get(style))
        .route(
            "/authorize",
            get(sign_in::authorize).post(sign_in::authorize_form),
        )
        .route("/callback", get(sign_in::callback))
        .route("/confirm", post(sign_in::confirm))
        .route("/signed-in", get(|| async { pages::signed_in() }))
        .route("/not-signed-in", get(|| async { pages::not_signed_in() }))
        .route(
            "/connect",
            get(sign_in::connect).post(sign_in::connect_form),
        )
        .route(
            "/invite/{token}",
            get(sign_in::invite).post(sign_in::invite_form),
        )
        .route("/token", post(token::token))
        .route("/device_authorization", post(token::device_authorization))
        .route("/v1/account", get(api::account).delete(api::delete_account))
        .route("/v1/account/key", put(api::claim_key))
        .route("/v1/account/reset", post(api::reset))
        .route("/v1/devices", get(api::devices))
        .route("/v1/devices/{id}", delete(api::sign_out))
        .route("/v1/docs", get(docs::list))
        .route(
            "/v1/docs/{id}",
            get(docs::get)
                .put(docs::put)
                .layer(DefaultBodyLimit::max(MAX_ENVELOPE_BYTES)),
        )
        .route("/v1/docs/{id}/versions", get(docs::versions))
        .route("/v1/docs/{id}/versions/{version}", get(docs::version))
        .route("/v1/joins", get(joins::list).post(joins::create))
        .route("/v1/joins/{id}", delete(joins::end))
        .route("/v1/joins/{id}/{step}", put(joins::step))
        .fallback(not_found)
        .method_not_allowed_fallback(not_found)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn(around))
        .with_state(app)
}

/// Bounds the time of a request and sets the headers that every answer has.
async fn around(request: Request, next: Next) -> Response {
    let Ok(mut answer) = tokio::time::timeout(MAX_REQUEST, next.run(request)).await else {
        return StatusCode::REQUEST_TIMEOUT.into_response();
    };
    let headers = answer.headers_mut();
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    answer
}

pub(crate) fn json(status: StatusCode, body: &impl Serialize) -> Response {
    match serde_json::to_vec(body) {
        Ok(body) => {
            let kind = HeaderValue::from_static("application/json");
            (status, [(header::CONTENT_TYPE, kind)], body).into_response()
        }
        Err(error) => {
            tracing::error!("Cannot write an answer: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn discovery(State(app): State<Arc<App>>) -> Response {
    let mut sign_in = vec!["password".to_owned()];
    if app.provider.is_some() {
        sign_in.push(pages::provider_name(&app.settings).to_owned());
    }
    json(
        StatusCode::OK,
        &Discovery {
            protocol: PROTOCOL.to_owned(),
            versions: vec![PROTOCOL_VERSION],
            issuer: app.settings.issuer.clone(),
            server_name: app.settings.server_name.clone(),
            server_version: env!("CARGO_PKG_VERSION").to_owned(),
            sign_in,
        },
    )
}

async fn health(State(app): State<Arc<App>>) -> Result<&'static str, PageError> {
    app.db
        .run(|tx| -> Result<()> {
            tx.query_row("SELECT COUNT(*) FROM accounts", [], |_| Ok(()))?;
            Ok(())
        })
        .await?;
    Ok("ok\n")
}

async fn style() -> Response {
    let headers = [
        (header::CONTENT_TYPE, "text/css; charset=utf-8"),
        (header::CACHE_CONTROL, "public, max-age=86400"),
    ];
    (headers, pages::STYLE).into_response()
}

async fn not_found(uri: Uri) -> Response {
    if uri.path().starts_with("/v1/") {
        ApiError::not_found().into_response()
    } else {
        pages::not_found().into_response()
    }
}
