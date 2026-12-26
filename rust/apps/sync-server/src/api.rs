//! `/v1` for an account, its computers and its key, SYNC.md section 6.2.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::{header, request::Parts, StatusCode};
use axum::response::Response;
use nf_sync::wire::{is_hex_id, Account, ClaimKey, Device, Devices, Reset};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::de::DeserializeOwned;

use crate::db::{now_ms, UNUSED_COMPUTER_MS};
use crate::error::ApiError;
use crate::json;
use crate::secret::sha256;
use crate::App;

/// `last_seen_at` is written at most this often, so that a request that only
/// reads does not write to the disk each time.
const SEEN_MS: i64 = 60_000;

/// The signed-in computer that sends a request. Every query of a handler is
/// limited to `account`.
#[derive(Clone)]
pub(crate) struct Computer {
    pub(crate) account: i64,
    pub(crate) id: String,
}

impl FromRequestParts<Arc<App>> for Computer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| sha256(token.trim().as_bytes()))
            .ok_or_else(ApiError::signed_out)?;
        let now = now_ms();
        let computer = app
            .db
            .run(move |tx| -> Result<_, ApiError> {
                let found = tx
                    .query_row(
                        "SELECT account_id, id, last_seen_at FROM devices
                         WHERE token_hash = ?1 AND last_seen_at >= ?2",
                        params![token, now - UNUSED_COMPUTER_MS],
                        |row| {
                            let (account, id) = (row.get(0)?, row.get(1)?);
                            Ok((Self { account, id }, row.get::<_, i64>(2)?))
                        },
                    )
                    .optional()?;
                let (computer, seen) = found.ok_or_else(ApiError::signed_out)?;
                if now - seen >= SEEN_MS {
                    tx.execute(
                        "UPDATE devices SET last_seen_at = ?1 WHERE id = ?2",
                        params![now, computer.id],
                    )?;
                }
                Ok(computer)
            })
            .await?;
        app.requests
            .take(computer.id.clone(), now)
            .map_err(|seconds| ApiError::SlowDown { seconds })?;
        Ok(computer)
    }
}

impl Computer {
    /// The key of the account. Every write asks for it in its own transaction:
    /// this computer could have been signed out while its request came in.
    pub(crate) fn account_key(&self, tx: &Transaction<'_>) -> Result<Option<String>, ApiError> {
        tx.query_row(
            "SELECT accounts.key_id FROM devices JOIN accounts ON accounts.id = devices.account_id
             WHERE devices.id = ?1 AND devices.account_id = ?2",
            params![self.id, self.account],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(ApiError::signed_out)
    }
}

pub(crate) type Body = Result<Bytes, BytesRejection>;

pub(crate) fn read<T: DeserializeOwned>(body: Body) -> Result<T, ApiError> {
    serde_json::from_slice(&body?)
        .map_err(|_| ApiError::invalid("The body is not the JSON that this request needs."))
}

fn valid_key(key_id: &str) -> Result<(), ApiError> {
    if is_hex_id(key_id) {
        Ok(())
    } else {
        Err(ApiError::invalid("A key_id has 32 lowercase hex digits."))
    }
}

pub(crate) async fn account(
    State(app): State<Arc<App>>,
    me: Computer,
) -> Result<Response, ApiError> {
    let db = app.db.clone();
    let account = db
        .run(move |tx| -> Result<_, ApiError> {
            let key_id = me.account_key(tx)?;
            let (name, by_password) = tx.query_row(
                "SELECT name, password IS NOT NULL FROM accounts WHERE id = ?1",
                [me.account],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let (documents, used_bytes) = used(tx, me.account)?;
            Ok(Account {
                sign_in: if by_password {
                    "password".to_owned()
                } else {
                    crate::pages::provider_name(&app.settings).to_owned()
                },
                account_name: by_password.then_some(name),
                key_id,
                device_id: me.id,
                used_bytes,
                max_bytes: app.settings.max_bytes,
                documents,
                max_documents: app.settings.max_documents,
            })
        })
        .await?;
    Ok(json(StatusCode::OK, &account))
}

/// How many documents the account has, and their bytes. Replaced versions have
/// a budget of their own.
pub(crate) fn used(tx: &Transaction<'_>, account: i64) -> rusqlite::Result<(u64, u64)> {
    tx.query_row(
        "SELECT COUNT(*), COALESCE(SUM(LENGTH(envelope)), 0) FROM documents WHERE account_id = ?1",
        [account],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

pub(crate) async fn claim_key(
    State(app): State<Arc<App>>,
    me: Computer,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let ClaimKey { key_id } = read(body)?;
    valid_key(&key_id)?;
    app.db
        .run(move |tx| {
            if me.account_key(tx)?.is_some() {
                return Err(ApiError::key_changed());
            }
            set_key(tx, me.account, &key_id)
        })
        .await
}

fn set_key(tx: &Transaction<'_>, account: i64, key_id: &str) -> Result<StatusCode, ApiError> {
    tx.execute(
        "UPDATE accounts SET key_id = ?1 WHERE id = ?2",
        params![key_id, account],
    )?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn reset(
    State(app): State<Arc<App>>,
    me: Computer,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let Reset { old_key_id, key_id } = read(body)?;
    valid_key(&key_id)?;
    app.db
        .run(move |tx| {
            if me.account_key(tx)?.as_ref() != Some(&old_key_id) {
                return Err(ApiError::key_changed());
            }
            // Their versions go with them. Open join requests are about the old key.
            tx.execute("DELETE FROM documents WHERE account_id = ?1", [me.account])?;
            tx.execute("DELETE FROM joins WHERE account_id = ?1", [me.account])?;
            set_key(tx, me.account, &key_id)
        })
        .await
}

pub(crate) async fn delete_account(
    State(app): State<Arc<App>>,
    me: Computer,
) -> Result<StatusCode, ApiError> {
    app.db
        .run(move |tx| {
            me.account_key(tx)?;
            // Everything else of the account goes with it.
            tx.execute("DELETE FROM accounts WHERE id = ?1", [me.account])?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}

pub(crate) async fn devices(
    State(app): State<Arc<App>>,
    me: Computer,
) -> Result<Response, ApiError> {
    let devices = app
        .db
        .run(move |tx| -> Result<_, ApiError> {
            let mut query = tx.prepare(
                "SELECT id, signed_in_at, last_seen_at FROM devices
                 WHERE account_id = ?1 ORDER BY signed_in_at, id",
            )?;
            let devices = query.query_map([me.account], |row| {
                let id: String = row.get(0)?;
                Ok(Device {
                    this: id == me.id,
                    id,
                    signed_in_at: row.get(1)?,
                    last_seen_at: row.get(2)?,
                })
            })?;
            Ok(devices.collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    Ok(json(StatusCode::OK, &Devices { devices }))
}

pub(crate) async fn sign_out(
    State(app): State<Arc<App>>,
    me: Computer,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.db
        .run(move |tx| {
            let removed = tx.execute(
                "DELETE FROM devices WHERE id = ?1 AND account_id = ?2",
                params![id, me.account],
            )?;
            if removed == 0 {
                return Err(ApiError::not_found());
            }
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}
