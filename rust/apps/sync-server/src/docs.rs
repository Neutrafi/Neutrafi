//! `/v1/docs`, SYNC.md section 6.3. The server stores envelopes and never looks
//! into one.

use std::sync::Arc;

use axum::extract::{FromRequestParts, Path, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use nf_sync::wire::{
    is_hex_id, DocumentEntry, Documents, VersionEntry, Versions, KEY_HEADER, VERSION_HEADER,
};
use rusqlite::{params, OptionalExtension, Transaction};

use crate::api::{used, Body, Computer};
use crate::db::now_ms;
use crate::error::ApiError;
use crate::json;
use crate::secret::sha256;
use crate::App;

/// Replaced versions that are kept for one document.
const MAX_VERSIONS: u64 = 20;

/// The `key_id` that the client encrypts with.
pub(crate) struct Key(String);

impl<S: Sync> FromRequestParts<S> for Key {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .headers
            .get(KEY_HEADER)
            .and_then(|value| value.to_str().ok())
            .filter(|key| is_hex_id(key))
            .map(|key| Self(key.to_owned()))
            .ok_or_else(|| ApiError::invalid("Neutrafi-Key must have 32 lowercase hex digits."))
    }
}

impl Key {
    /// Refuses a computer that has another key than its account, in the
    /// transaction that reads or writes.
    fn check(&self, tx: &Transaction<'_>, me: &Computer) -> Result<(), ApiError> {
        if me.account_key(tx)?.as_ref() == Some(&self.0) {
            Ok(())
        } else {
            Err(ApiError::key_changed())
        }
    }
}

pub(crate) async fn list(
    State(app): State<Arc<App>>,
    me: Computer,
    key: Key,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let documents = app
        .db
        .run(move |tx| -> Result<_, ApiError> {
            key.check(tx, &me)?;
            let mut query = tx.prepare(
                "SELECT id, version, LENGTH(envelope), saved_at FROM documents
                 WHERE account_id = ?1 ORDER BY id",
            )?;
            let documents = query.query_map([me.account], |row| {
                Ok(DocumentEntry {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    size: row.get(2)?,
                    saved_at: row.get(3)?,
                })
            })?;
            Ok(documents.collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    let body = serde_json::to_vec(&Documents { documents }).map_err(anyhow::Error::from)?;
    // The tag comes from the content. A counter would repeat its numbers after
    // the server was restored from a backup.
    let tag: String = sha256(&body)[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let etag = HeaderValue::from_str(&format!("\"{tag}\"")).map_err(anyhow::Error::from)?;
    let known = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        // A proxy that compresses the answer marks the tag as weak.
        .any(|given| given.trim().trim_start_matches("W/").trim_matches('"') == tag);
    if known {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response());
    }
    let json = HeaderValue::from_static("application/json");
    Ok(([(header::ETAG, etag), (header::CONTENT_TYPE, json)], body).into_response())
}

fn envelope((version, envelope): (u64, Vec<u8>)) -> Response {
    let headers = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        ),
        (
            HeaderName::from_static(VERSION_HEADER),
            HeaderValue::from(version),
        ),
    ];
    (headers, envelope).into_response()
}

pub(crate) async fn get(
    State(app): State<Arc<App>>,
    me: Computer,
    key: Key,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let found = app
        .db
        .run(move |tx| -> Result<_, ApiError> {
            key.check(tx, &me)?;
            Ok(tx
                .query_row(
                    "SELECT version, envelope FROM documents WHERE account_id = ?1 AND id = ?2",
                    params![me.account, id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?)
        })
        .await?;
    found.map(envelope).ok_or_else(ApiError::not_found)
}

pub(crate) async fn put(
    State(app): State<Arc<App>>,
    me: Computer,
    key: Key,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, ApiError> {
    if !is_hex_id(&id) {
        return Err(ApiError::invalid(
            "A document id has 32 lowercase hex digits.",
        ));
    }
    let version = headers
        .get(VERSION_HEADER)
        .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
        .ok_or_else(|| ApiError::invalid("Neutrafi-Version must be a number."))?;
    let envelope = body?;
    if envelope.is_empty() {
        return Err(ApiError::invalid("The envelope is empty."));
    }
    let db = app.db.clone();
    db.run(move |tx| {
        key.check(tx, &me)?;
        let stored: Option<(u64, u64)> = tx
            .query_row(
                "SELECT version, LENGTH(envelope) FROM documents WHERE account_id = ?1 AND id = ?2",
                params![me.account, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (current, old_size) = stored.unwrap_or_default();
        if version.checked_sub(1) != Some(current) {
            return Err(ApiError::version(current));
        }
        let (documents, bytes) = used(tx, me.account)?;
        if stored.is_none() && documents >= app.settings.max_documents {
            return Err(ApiError::full("The account has too many documents."));
        }
        if bytes - old_size + envelope.len() as u64 > app.settings.max_bytes {
            return Err(ApiError::full("The account has no room for this document."));
        }
        save(tx, me.account, &id, version, &envelope)?;
        if stored.is_some() {
            drop_oldest_versions(tx, me.account, &id, version, app.settings.max_bytes)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn save(
    tx: &Transaction<'_>,
    account: i64,
    id: &str,
    version: u64,
    envelope: &[u8],
) -> rusqlite::Result<()> {
    let now = now_ms();
    tx.execute(
        "INSERT INTO versions (account_id, id, version, saved_at, replaced_at, envelope)
         SELECT account_id, id, version, saved_at, ?3, envelope FROM documents
         WHERE account_id = ?1 AND id = ?2",
        params![account, id, now],
    )?;
    tx.execute(
        "INSERT INTO documents (account_id, id, version, saved_at, envelope)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (account_id, id) DO UPDATE SET
             version = excluded.version, saved_at = excluded.saved_at, envelope = excluded.envelope",
        params![account, id, version, now, envelope],
    )?;
    Ok(())
}

fn drop_oldest_versions(
    tx: &Transaction<'_>,
    account: i64,
    id: &str,
    current: u64,
    max_bytes: u64,
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM versions WHERE account_id = ?1 AND id = ?2 AND version < ?3",
        params![account, id, current.saturating_sub(MAX_VERSIONS)],
    )?;
    // Keeps the newest ones whose sizes together fit.
    tx.execute(
        "DELETE FROM versions WHERE rowid IN (
             SELECT rowid FROM (
                 SELECT rowid, SUM(LENGTH(envelope))
                     OVER (ORDER BY replaced_at DESC, rowid DESC) AS total
                 FROM versions WHERE account_id = ?1
             ) WHERE total > ?2
         )",
        params![account, max_bytes],
    )?;
    Ok(())
}

pub(crate) async fn versions(
    State(app): State<Arc<App>>,
    me: Computer,
    key: Key,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let versions = app
        .db
        .run(move |tx| -> Result<_, ApiError> {
            key.check(tx, &me)?;
            let exists = tx
                .prepare("SELECT 1 FROM documents WHERE account_id = ?1 AND id = ?2")?
                .exists(params![me.account, id])?;
            if !exists {
                return Err(ApiError::not_found());
            }
            let mut query = tx.prepare(
                "SELECT version, LENGTH(envelope), saved_at FROM versions
                 WHERE account_id = ?1 AND id = ?2 ORDER BY version DESC",
            )?;
            let versions = query.query_map(params![me.account, id], |row| {
                Ok(VersionEntry {
                    version: row.get(0)?,
                    size: row.get(1)?,
                    saved_at: row.get(2)?,
                })
            })?;
            Ok(versions.collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    Ok(json(StatusCode::OK, &Versions { versions }))
}

pub(crate) async fn version(
    State(app): State<Arc<App>>,
    me: Computer,
    key: Key,
    Path((id, version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let version: i64 = version.parse().map_err(|_| ApiError::not_found())?;
    let found = app
        .db
        .run(move |tx| -> Result<_, ApiError> {
            key.check(tx, &me)?;
            Ok(tx
                .query_row(
                    "SELECT version, envelope FROM versions
                     WHERE account_id = ?1 AND id = ?2 AND version = ?3",
                    params![me.account, id, version],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?)
        })
        .await?;
    found.map(envelope).ok_or_else(ApiError::not_found)
}
