//! `/token` and `/device_authorization`. Their errors have the form of RFC 6749
//! section 5.2, not the one of `/v1`.

use std::sync::Arc;

use axum::extract::rejection::FormRejection;
use axum::extract::{Form, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use nf_sync::wire::{TokenAnswer, CLIENT_ID};
use rusqlite::{params, Transaction};
use serde::Deserialize;
use serde_json::json;

use crate::db::now_ms;
use crate::error::ApiError;
use crate::json;
use crate::limits::{Decision, Poll, POLL_SECONDS, SIGN_IN_MS};
use crate::secret::{challenge, new_id, new_secret, same, sha256, show_user_code};
use crate::sign_in::{computers, end_token_of_code};
use crate::App;

const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const TOO_MANY_COMPUTERS: &str =
    "This account has too many computers. Sign out one that you do not use.";

#[derive(Deserialize)]
pub(crate) struct TokenForm {
    grant_type: Option<String>,
    client_id: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    device_code: Option<String>,
}

fn refuse(error: &str, description: &str) -> Response {
    let body = json!({ "error": error, "error_description": description });
    json(StatusCode::BAD_REQUEST, &body)
}

fn invalid_grant() -> Response {
    refuse(
        "invalid_grant",
        "This sign-in does not work any more. Start again.",
    )
}

pub(crate) async fn token(
    State(app): State<Arc<App>>,
    form: Result<Form<TokenForm>, FormRejection>,
) -> Result<Response, ApiError> {
    let Ok(Form(form)) = form else {
        return Ok(refuse("invalid_request", "This is not a form."));
    };
    if form.client_id.as_deref() != Some(CLIENT_ID) {
        return Ok(refuse("invalid_client", "This client is not known."));
    }
    match form.grant_type.as_deref() {
        Some("authorization_code") => {
            let (Some(code), Some(redirect_uri), Some(verifier)) =
                (form.code, form.redirect_uri, form.code_verifier)
            else {
                return Ok(refuse(
                    "invalid_request",
                    "code, redirect_uri and code_verifier are needed.",
                ));
            };
            exchange_code(app, code, redirect_uri, verifier).await
        }
        Some(DEVICE_CODE_GRANT) => {
            let Some(device_code) = form.device_code else {
                return Ok(refuse("invalid_request", "device_code is needed."));
            };
            poll(app, &device_code).await
        }
        _ => Ok(refuse(
            "unsupported_grant_type",
            "This grant type is not known.",
        )),
    }
}

async fn exchange_code(
    app: Arc<App>,
    code: String,
    redirect_uri: String,
    verifier: String,
) -> Result<Response, ApiError> {
    let db = app.db.clone();
    // The code is taken inside the transaction. Of two requests at the same
    // moment the second one then finds the token of the first, and ends it.
    db.run(move |tx| {
        let Some(granted) = app.codes.take(&code, now_ms()) else {
            end_token_of_code(tx, &code)?;
            return Ok(invalid_grant());
        };
        let verified = (43..=128).contains(&verifier.len())
            && same(
                challenge(&verifier).as_bytes(),
                granted.challenge.as_bytes(),
            );
        if !verified || granted.redirect_uri != redirect_uri {
            return Ok(invalid_grant());
        }
        let code_hash = sha256(code.as_bytes());
        add_computer(&app, tx, granted.account, Some(code_hash.as_slice()))
    })
    .await
}

/// Signs a computer in to `account`.
fn add_computer(
    app: &App,
    tx: &Transaction<'_>,
    account: i64,
    code_hash: Option<&[u8]>,
) -> Result<Response, ApiError> {
    if computers(tx, account)? >= app.settings.max_computers {
        return Ok(refuse("access_denied", TOO_MANY_COMPUTERS));
    }
    let (token, device_id, now) = (new_secret()?, new_id()?, now_ms());
    let added = tx.execute(
        "INSERT INTO devices (id, account_id, token_hash, code_hash, signed_in_at, last_seen_at)
         SELECT ?1, id, ?3, ?4, ?5, ?5 FROM accounts WHERE id = ?2",
        params![device_id, account, sha256(token.as_bytes()), code_hash, now],
    )?;
    if added == 0 {
        // The account was removed a moment ago.
        return Ok(invalid_grant());
    }
    let answer = TokenAnswer {
        access_token: token,
        token_type: "Bearer".to_owned(),
        device_id,
    };
    Ok(json(StatusCode::OK, &answer))
}

async fn poll(app: Arc<App>, device_code: &str) -> Result<Response, ApiError> {
    match app.terminals.poll(device_code, now_ms()) {
        Poll::Pending => Ok(refuse(
            "authorization_pending",
            "Nobody has entered the code yet.",
        )),
        Poll::TooFast => Ok(refuse("slow_down", "Wait five seconds longer each time.")),
        Poll::Expired => Ok(refuse("expired_token", "The code is too old. Start again.")),
        Poll::Decided(Decision::Refuse) => {
            Ok(refuse("access_denied", "The sign-in was cancelled."))
        }
        Poll::Decided(Decision::Connect { account }) => {
            let db = app.db.clone();
            db.run(move |tx| add_computer(&app, tx, account, None))
                .await
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct DeviceForm {
    client_id: Option<String>,
}

/// Starts the sign-in of a terminal without a browser (RFC 8628).
pub(crate) async fn device_authorization(
    State(app): State<Arc<App>>,
    form: Result<Form<DeviceForm>, FormRejection>,
) -> Result<Response, ApiError> {
    if form.ok().and_then(|Form(form)| form.client_id).as_deref() != Some(CLIENT_ID) {
        return Ok(refuse("invalid_client", "This client is not known."));
    }
    let Some((device_code, user_code)) = app.terminals.add(now_ms())? else {
        let body = json!({ "error": "temporarily_unavailable" });
        let answer = json(StatusCode::SERVICE_UNAVAILABLE, &body);
        return Ok(([(header::RETRY_AFTER, "60")], answer).into_response());
    };
    let body = json!({
        "device_code": device_code,
        "user_code": show_user_code(&user_code),
        "verification_uri": format!("{}/connect", app.settings.issuer),
        "expires_in": SIGN_IN_MS / 1000,
        "interval": POLL_SECONDS,
    });
    Ok(json(StatusCode::OK, &body))
}
