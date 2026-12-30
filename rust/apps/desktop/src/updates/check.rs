//! What the check asks, what it remembers and when it is due.

use crate::config::write_atomic;
use nf_profile::SOURCE_URL;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;
use std::time::Duration;

const DAY: u64 = 24 * 60 * 60;
const TIMEOUT: Duration = Duration::from_secs(20);
/// `latest.json` is a few hundred bytes for each platform.
const MAX_BYTES: usize = 1024 * 1024;

/// A plain `MAJOR.MINOR.PATCH`, the only form Neutrafi releases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Version(u64, u64, u64);

impl Version {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut number = || {
            let part = parts.next()?;
            part.bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| part.parse().ok())
                .flatten()
        };
        let version = Self(number()?, number()?, number()?);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The release page of `version`, or of the newest release.
pub(super) fn release_url(version: Option<Version>) -> String {
    match version {
        Some(version) => format!("{SOURCE_URL}/releases/tag/v{version}"),
        None => format!("{SOURCE_URL}/releases/latest"),
    }
}

/// Why a check found nothing out. The text is what Settings shows.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum CheckError {
    #[error("Neutrafi could not reach GitHub. Check your internet connection.")]
    Unreachable,
    #[error("GitHub answered with an error (HTTP {0}). Try again later.")]
    Status(u16),
    #[error("The answer from GitHub could not be read. Try again later.")]
    Unreadable,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
}

/// The version in `latest.json`. `None` when nothing is released yet, which
/// GitHub answers with 404.
pub(super) async fn latest_version(url: &str) -> Result<Option<Version>, CheckError> {
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("Neutrafi")
        .build()
        .map_err(|_| CheckError::Unreachable)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| CheckError::Unreachable)?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(CheckError::Status(status.as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| CheckError::Unreachable)?
    {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(CheckError::Unreadable);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice::<Manifest>(&body)
        .ok()
        .and_then(|manifest| Version::parse(&manifest.version))
        .map(Some)
        .ok_or(CheckError::Unreadable)
}

/// What is kept between starts, in `updates.json`.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Record {
    /// Seconds since 1970 of the last check.
    pub(super) checked_at: Option<u64>,
    /// Why it failed.
    pub(super) error: Option<String>,
    /// The version of the newest release it saw.
    pub(super) latest: Option<String>,
    /// The version whose notice the user put away.
    pub(super) dismissed: Option<String>,
}

impl Record {
    /// A missing or damaged file means no check yet.
    pub(super) fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(super) fn save(&self, path: &Path) -> std::io::Result<()> {
        write_atomic(path, &serde_json::to_string(self)?)
    }

    /// Whether to check now: never when switched off, else a day after the last
    /// check, at the next opportunity after one that failed, and at once when
    /// the clock went back past it.
    pub(super) fn due(&self, enabled: bool, now: u64) -> bool {
        enabled
            && (self.error.is_some()
                || self
                    .checked_at
                    .and_then(|then| now.checked_sub(then))
                    .is_none_or(|age| age >= DAY))
    }

    /// Take in the outcome of a check. A failed one keeps the version seen before.
    pub(super) fn checked(&mut self, found: Result<Option<Version>, CheckError>, now: u64) {
        self.checked_at = Some(now);
        match found {
            Ok(version) => {
                self.error = None;
                self.latest = version.map(|version| version.to_string());
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// The release to offer: only one newer than the running version.
    pub(super) fn available(&self, current: Version) -> Option<Version> {
        self.latest
            .as_deref()
            .and_then(Version::parse)
            .filter(|latest| *latest > current)
    }
}
