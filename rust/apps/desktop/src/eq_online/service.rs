//! Gate, download, cache and in-memory index. Every network entry point checks
//! the switch first.
use super::cache::{Cache, MAX_AGE};
use super::index::{CorrectionItem, Hit, Index, Loaded};
use super::opra;
use super::{Source, SourceInfo, OPRA_HOST};
use crate::CommandError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// Longest wait for one database download.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// Longest wait for the source to answer the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest database body accepted, streamed count.
pub const MAX_DATABASE_BYTES: usize = 32 * 1024 * 1024;
/// How long an old copy answers after a failed download, before the next try.
pub const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Network(String),
    TooLarge,
}

/// Text over the network. Tests replace this with an in-memory copy.
pub trait Fetch {
    fn text(&self, url: &str) -> Result<String, FetchError>;
}

pub struct HttpFetch;

/// Add a chunk of the body, refusing to pass [`MAX_DATABASE_BYTES`].
pub fn append_capped(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), FetchError> {
    if body.len().saturating_add(chunk.len()) > MAX_DATABASE_BYTES {
        return Err(FetchError::TooLarge);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

pub fn allowed_url(url: &str, host: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|parsed| {
        parsed.scheme() == "https"
            && parsed.host_str() == Some(host)
            && parsed.port_or_known_default() == Some(443)
            && parsed.username().is_empty()
            && parsed.password().is_none()
    })
}

fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.stop();
        }
        if allowed_url(attempt.url().as_str(), OPRA_HOST) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

impl Fetch for HttpFetch {
    fn text(&self, url: &str) -> Result<String, FetchError> {
        if !allowed_url(url, OPRA_HOST) {
            return Err(FetchError::Network(
                "only the OPRA database over HTTPS is requested".to_string(),
            ));
        }
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder()
                .timeout(TIMEOUT)
                .connect_timeout(CONNECT_TIMEOUT)
                .https_only(true)
                .redirect(redirect_policy())
                .gzip(true)
                .build()
                .map_err(|error| FetchError::Network(error.to_string()))?;
            let mut response = client
                .get(url)
                .send()
                .await
                .map_err(|error| FetchError::Network(error.to_string()))?;
            if !response.status().is_success() {
                return Err(FetchError::Network(format!(
                    "the source answered {}",
                    response.status()
                )));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|error| FetchError::Network(error.to_string()))?
            {
                append_capped(&mut bytes, &chunk)?;
            }
            String::from_utf8(bytes).map_err(|error| {
                FetchError::Network(format!("the source sent invalid text: {error}"))
            })
        })
    }
}

/// A parsed list and when to ask the source for a newer one.
#[derive(Clone)]
struct Held {
    list: Arc<Loaded>,
    stale_at: SystemTime,
}

/// Parsed lists kept in memory for fast searches.
#[derive(Default)]
pub struct Memory {
    held: Mutex<HashMap<&'static str, Held>>,
    /// Held during a download, so that searches made meanwhile do not start more.
    loading: Mutex<()>,
}

#[cfg(test)]
impl Memory {
    /// Make every held list due for a new download.
    pub fn expire(&self) {
        for held in lock(&self.held).values_mut() {
            held.stale_at = SystemTime::UNIX_EPOCH;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn cache_key(source: &Source) -> String {
    format!("list:{}", source.id)
}

/// The list in memory, or else the saved one. Never uses the network.
fn saved(source: &Source, cache: &Cache, memory: &Memory) -> Option<Held> {
    if let Some(held) = lock(&memory.held).get(source.id) {
        return Some(held.clone());
    }
    let (text, saved_at) = cache.read(&cache_key(source))?;
    let index = opra::parse_reduced(&text).ok()?;
    let held = Held {
        list: Arc::new(Loaded::new(index)),
        stale_at: saved_at.min(SystemTime::now()) + MAX_AGE,
    };
    Some(lock(&memory.held).entry(source.id).or_insert(held).clone())
}

/// The source with `id`, if it exists and the switch is on.
fn gate<'a>(sources: &'a [Source], enabled: bool, id: &str) -> Result<&'a Source, CommandError> {
    let source = sources
        .iter()
        .find(|source| source.id == id)
        .ok_or_else(|| {
            CommandError::new(
                "eq.online.unknown_source",
                "this online source is not available",
            )
        })?;
    if !enabled {
        return Err(CommandError::new(
            "eq.online.off",
            "Online headphone search is off. Turn it on in Settings › Privacy, then search again.",
        ));
    }
    Ok(source)
}

fn too_large() -> CommandError {
    CommandError::new(
        "eq.online.too_large",
        "OPRA's headphone list is over 32 MB and was not read. Update Neutrafi, or try again later.",
    )
}

fn download(source: &Source, fetch: &dyn Fetch) -> Result<Index, CommandError> {
    let text = fetch.text(source.database_url).map_err(|error| match error {
        FetchError::TooLarge => too_large(),
        FetchError::Network(detail) => {
            tracing::warn!("the headphone list was not downloaded: {detail}");
            CommandError::new(
                "eq.online.offline",
                "Could not download OPRA's headphone list. Check your internet connection, then search again.",
            )
        }
    })?;
    opra::parse_database(&text).map_err(|detail| {
        tracing::warn!("the headphone list was not read: {detail}");
        CommandError::new(
            "eq.online.database",
            "OPRA's headphone list could not be read. Try again later, or update Neutrafi.",
        )
    })
}

/// The up-to-date list: a copy saved in the last 7 days, or else a new
/// download. When that fails, an old copy answers if there is one.
fn load_index(
    source: &Source,
    fetch: &dyn Fetch,
    cache: &Cache,
    memory: &Memory,
) -> Result<Arc<Loaded>, CommandError> {
    let _one_download = lock(&memory.loading);
    let old = saved(source, cache, memory);
    let now = SystemTime::now();
    if let Some(held) = old.as_ref().filter(|held| now < held.stale_at) {
        return Ok(held.list.clone());
    }
    let held = match download(source, fetch) {
        Ok(index) => {
            match opra::to_reduced(&index) {
                // A failed save means the next start downloads the list again.
                Ok(text) => {
                    if let Err(error) = cache.write(&cache_key(source), &text) {
                        tracing::warn!("the headphone list was not saved: {error}");
                    }
                }
                Err(error) => tracing::warn!("{error}"),
            }
            Held {
                list: Arc::new(Loaded::new(index)),
                stale_at: now + MAX_AGE,
            }
        }
        Err(error) => Held {
            list: old.ok_or(error)?.list,
            stale_at: now + RETRY_AFTER,
        },
    };
    lock(&memory.held).insert(source.id, held.clone());
    Ok(held.list)
}

/// The list to answer from: any saved copy at once, however old, so that a
/// search never waits for the network when it can answer. [`prepare`] renews it.
fn answering_index(
    source: &Source,
    fetch: &dyn Fetch,
    cache: &Cache,
    memory: &Memory,
) -> Result<Arc<Loaded>, CommandError> {
    match saved(source, cache, memory) {
        Some(held) => Ok(held.list),
        None => load_index(source, fetch, cache, memory),
    }
}

/// Download the list when there is none or it is over 7 days old, before the
/// first search needs it.
pub fn prepare(
    sources: &[Source],
    enabled: bool,
    fetch: &dyn Fetch,
    cache: &Cache,
    memory: &Memory,
    id: &str,
) -> Result<(), CommandError> {
    load_index(gate(sources, enabled, id)?, fetch, cache, memory).map(|_| ())
}

/// Every source with the headphone count in its saved list. Never uses the network.
pub fn sources(sources: &[Source], cache: &Cache, memory: &Memory) -> Vec<SourceInfo> {
    sources
        .iter()
        .map(|source| {
            let headphones =
                saved(source, cache, memory).map(|held| held.list.index.products.len());
            SourceInfo::of(source, headphones)
        })
        .collect()
}

pub fn search(
    sources: &[Source],
    enabled: bool,
    fetch: &dyn Fetch,
    cache: &Cache,
    memory: &Memory,
    id: &str,
    query: &str,
) -> Result<Vec<Hit>, CommandError> {
    let source = gate(sources, enabled, id)?;
    let loaded = answering_index(source, fetch, cache, memory)?;
    Ok(loaded.search(query))
}

pub fn corrections(
    sources: &[Source],
    enabled: bool,
    fetch: &dyn Fetch,
    cache: &Cache,
    memory: &Memory,
    id: &str,
    headphone_id: &str,
) -> Result<Vec<CorrectionItem>, CommandError> {
    let source = gate(sources, enabled, id)?;
    let loaded = answering_index(source, fetch, cache, memory)?;
    loaded.corrections(headphone_id).ok_or_else(|| {
        CommandError::new(
            "eq.online.unknown_headphone",
            "This headphone is no longer in the list. Search again.",
        )
    })
}

/// The headphone whose folded model name is in `device_name`, from the saved
/// list only. Longest model wins; a tie returns `None`.
pub fn match_device(
    sources: &[Source],
    cache: &Cache,
    memory: &Memory,
    id: &str,
    device_name: &str,
) -> Option<Hit> {
    let source = sources.iter().find(|source| source.id == id)?;
    saved(source, cache, memory)?.list.match_device(device_name)
}

/// The `https` link of the correction with `correction_id`, from the saved list only.
pub fn correction_link(
    sources: &[Source],
    cache: &Cache,
    memory: &Memory,
    correction_id: &str,
) -> Result<String, CommandError> {
    let link = sources
        .iter()
        .filter_map(|source| saved(source, cache, memory))
        .find_map(|held| held.list.link(correction_id))
        .ok_or_else(|| {
            CommandError::new(
                "eq.online.unknown_correction",
                "This correction is no longer in the list. Search again.",
            )
        })?
        .ok_or_else(|| {
            CommandError::new("eq.online.no_link", "This correction has no page to open.")
        })?;
    match reqwest::Url::parse(&link) {
        Ok(url) if url.scheme() == "https" => Ok(url.into()),
        _ => Err(CommandError::new(
            "eq.online.link_refused",
            "Neutrafi does not open this address.",
        )),
    }
}
