//! `/v1/joins`, SYNC.md sections 5.1 and 6.4. The server passes the messages on
//! and cannot read or change them without the two computers noticing.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use nf_sync::wire::{Join, JoinCreated, JoinMessage, Joins, NewJoin};
use rusqlite::params;

use crate::api::{read, Body, Computer};
use crate::db::now_ms;
use crate::error::ApiError;
use crate::json;
use crate::secret::{is_base64url, new_id};
use crate::App;

const JOIN_MS: i64 = 10 * 60 * 1000;
/// Enough for every message of section 5.1 with a long computer name.
const MAX_MESSAGE_CHARS: usize = 4096;

fn valid(message: &str) -> Result<(), ApiError> {
    if (1..=MAX_MESSAGE_CHARS).contains(&message.len()) && is_base64url(message) {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "A message is up to 4096 characters of base64url.",
        ))
    }
}

pub(crate) async fn create(
    State(app): State<Arc<App>>,
    me: Computer,
    body: Body,
) -> Result<Response, ApiError> {
    let NewJoin { request } = read(body)?;
    valid(&request)?;
    let id = new_id()?;
    let expires_at = now_ms() + JOIN_MS;
    let created = JoinCreated {
        id: id.clone(),
        expires_at: expires_at.unsigned_abs(),
    };
    app.db
        .run(move |tx| -> Result<_, ApiError> {
            me.account_key(tx)?;
            // `device_id` is unique, so this replaces an older request.
            tx.execute(
                "INSERT OR REPLACE INTO joins (id, account_id, device_id, expires_at, request)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, me.account, me.id, expires_at, request],
            )?;
            Ok(())
        })
        .await?;
    Ok(json(StatusCode::OK, &created))
}

pub(crate) async fn list(State(app): State<Arc<App>>, me: Computer) -> Result<Response, ApiError> {
    let joins = app
        .db
        .run(move |tx| -> Result<_, ApiError> {
            let mut query = tx.prepare(
                "SELECT id, device_id, expires_at, request, answer, reveal, granted
                 FROM joins WHERE account_id = ?1 AND expires_at > ?2 ORDER BY expires_at, id",
            )?;
            let joins = query.query_map(params![me.account, now_ms()], |row| {
                let device_id: String = row.get(1)?;
                Ok(Join {
                    id: row.get(0)?,
                    mine: device_id == me.id,
                    device_id,
                    expires_at: row.get(2)?,
                    request: row.get(3)?,
                    answer: row.get(4)?,
                    reveal: row.get(5)?,
                    grant: row.get(6)?,
                })
            })?;
            Ok(joins.collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    Ok(json(StatusCode::OK, &Joins { joins }))
}

/// Each step is one statement that only fits the state before it, so the first
/// of two answers wins and no message is ever replaced.
const ANSWER: &str = "UPDATE joins SET answer = ?4 WHERE id = ?1 AND account_id = ?2
    AND device_id <> ?3 AND expires_at > ?5 AND answer IS NULL";
const REVEAL: &str = "UPDATE joins SET reveal = ?4 WHERE id = ?1 AND account_id = ?2
    AND device_id = ?3 AND expires_at > ?5 AND answer IS NOT NULL AND reveal IS NULL";
const GRANT: &str = "UPDATE joins SET granted = ?4 WHERE id = ?1 AND account_id = ?2
    AND device_id <> ?3 AND expires_at > ?5 AND reveal IS NOT NULL AND granted IS NULL";

pub(crate) async fn step(
    State(app): State<Arc<App>>,
    me: Computer,
    Path((id, step)): Path<(String, String)>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let sql = match step.as_str() {
        "answer" => ANSWER,
        "reveal" => REVEAL,
        "grant" => GRANT,
        _ => return Err(ApiError::not_found()),
    };
    let JoinMessage { message } = read(body)?;
    valid(&message)?;
    app.db
        .run(move |tx| {
            me.account_key(tx)?;
            let now = now_ms();
            if tx.execute(sql, params![id, me.account, me.id, message, now])? == 1 {
                return Ok(StatusCode::NO_CONTENT);
            }
            let open = tx
                .prepare(
                    "SELECT 1 FROM joins WHERE id = ?1 AND account_id = ?2 AND expires_at > ?3",
                )?
                .exists(params![id, me.account, now])?;
            Err(if open {
                ApiError::join_state()
            } else {
                ApiError::not_found()
            })
        })
        .await
}

pub(crate) async fn end(
    State(app): State<Arc<App>>,
    me: Computer,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.db
        .run(move |tx| {
            let ended = tx.execute(
                "DELETE FROM joins WHERE id = ?1 AND account_id = ?2",
                params![id, me.account],
            )?;
            if ended == 0 {
                return Err(ApiError::not_found());
            }
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}
