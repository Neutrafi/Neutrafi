//! No test touches the network: `MemoryFetch` answers from a map and counts calls.
//! All names and values are invented.
mod parse;
mod service;

use super::service::{Fetch, FetchError};
use super::{Cache, Source};
use crate::CommandError;
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

const TEST_SOURCE: Source = Source {
    id: "test",
    name: "Test source",
    homepage: "https://example.test",
    description: "test only",
    licence_name: "CC BY-SA 4.0",
    licence_url: "https://creativecommons.org/licenses/by-sa/4.0/",
    database_url: "https://example.test/database.jsonl",
};
const TEST_SOURCES: &[Source] = &[TEST_SOURCE];

fn vendor(id: &str, name: &str) -> String {
    json!({"type": "vendor", "id": id, "data": {"name": name}}).to_string()
}

fn product(id: &str, vendor_id: &str, name: &str, subtype: &str) -> String {
    json!({"type": "product", "id": id, "data": {
        "name": name, "vendor_id": vendor_id, "subtype": subtype,
        "unknown_field": true
    }})
    .to_string()
}

fn band(kind: &str, frequency: f32, gain_db: f32, q: f32) -> Value {
    json!({"type": kind, "frequency": frequency, "gain_db": gain_db, "q": q})
}

#[allow(clippy::too_many_arguments)]
fn eq_line(
    id: &str,
    author: &str,
    details: &str,
    link: Option<&str>,
    preamp_db: f32,
    bands: Value,
    product_id: &str,
) -> String {
    let mut data = json!({
        "author": author,
        "details": details,
        "type": "parametric_eq",
        "parameters": {"gain_db": preamp_db, "bands": bands},
        "product_id": product_id,
        "extra": "ignored"
    });
    if let Some(link) = link {
        data["link"] = json!(link);
    }
    json!({"type": "eq", "id": id, "data": data}).to_string()
}

fn sample_bands() -> Value {
    json!([
        band("low_shelf", 105.0, 5.5, 0.71),
        band("peak_dip", 1_900.0, -3.2, 1.8),
        band("high_shelf", 10_000.0, -1.5, 0.7),
    ])
}

fn fixture_database() -> String {
    let lines = [
        // Unknown record types and record order must not matter.
        json!({"type": "other", "id": "x", "data": {"anything": [1, 2]}}).to_string(),
        eq_line(
            "e_best",
            "oratory1990",
            "Harman Target",
            Some("https://example.test/harman.pdf"),
            -5.5,
            sample_bands(),
            "p1",
        ),
        vendor("v1", "Acme"),
        vendor("v2", "Beta"),
        vendor("v3", "Gamma"),
        product("p1", "v1", "HD 650", "over_the_ear"),
        product("p2", "v1", "HD650", "over_the_ear"),
        product("p3", "v2", "Sundara", "over_the_ear"),
        product("p4", "v3", "HD 6", "in_ear"),
        product("p5", "v3", "Alpha One", "on_ear"),
        product("p6", "v3", "Beta Ones", "earbuds"),
        product("p7", "v3", "Alpha One Pro", "over_the_ear"),
        eq_line(
            "e_alpha",
            "oratory1990",
            "Harman Target",
            None,
            -4.0,
            sample_bands(),
            "p5",
        ),
        eq_line(
            "e_beta",
            "oratory1990",
            "Harman Target",
            None,
            -4.0,
            sample_bands(),
            "p6",
        ),
        eq_line(
            "e_long",
            "oratory1990",
            "Harman Target",
            None,
            -4.0,
            sample_bands(),
            "p7",
        ),
        // Second product of the same vendor merges by folded name.
        eq_line(
            "e_merge1",
            "oratory1990",
            "USound Target",
            Some("http://insecure.test/x"),
            -4.0,
            sample_bands(),
            "p1",
        ),
        eq_line(
            "e_merge2",
            "oratory1990",
            "Harman Target • 6 Band Parametric EQ",
            None,
            -4.0,
            sample_bands(),
            "p2",
        ),
        eq_line(
            "e_auto_oratory",
            "AutoEQ",
            "Measured by oratory1990",
            Some("javascript:alert(1)"),
            -4.0,
            sample_bands(),
            "p2",
        ),
        eq_line(
            "e_crinacle",
            "AutoEQ",
            "Measured by crinacle",
            None,
            -4.0,
            sample_bands(),
            "p2",
        ),
        eq_line(
            "e_sundara",
            "oratory1990",
            "Harman Target",
            Some("https://example.test/sundara.pdf"),
            -5.0,
            sample_bands(),
            "p3",
        ),
        // Unlisted author, low-pass, too many filters, over gain and positive preamp.
        eq_line(
            "e_unlisted",
            "Rtings/AutoEQ",
            "Measured by Rtings",
            None,
            -4.0,
            sample_bands(),
            "p3",
        ),
        eq_line(
            "e_short",
            "oratory1990",
            "Too short",
            None,
            -4.0,
            sample_bands(),
            "p4",
        ),
        eq_line(
            "e_lowpass",
            "oratory1990",
            "Low pass",
            None,
            -4.0,
            json!([
                band("peak_dip", 100.0, 1.0, 1.0),
                json!({"type": "low_pass", "frequency": 8000, "slope": 12}),
            ]),
            "p3",
        ),
        eq_line(
            "e_too_many",
            "oratory1990",
            "Too many",
            None,
            -4.0,
            Value::Array(vec![
                band("peak_dip", 100.0, 1.0, 1.0);
                nf_profile::MAX_CORRECTION_BANDS + 1
            ]),
            "p3",
        ),
        eq_line(
            "e_gain",
            "oratory1990",
            "Too loud",
            None,
            -4.0,
            json!([band("peak_dip", 100.0, 21.0, 1.0)]),
            "p3",
        ),
        eq_line(
            "e_preamp",
            "oratory1990",
            "Positive preamp",
            None,
            0.1,
            sample_bands(),
            "p3",
        ),
    ];
    lines.join("\n")
}

#[derive(Default)]
struct MemoryFetch {
    files: HashMap<String, String>,
    calls: Cell<usize>,
    offline: Cell<bool>,
}

impl MemoryFetch {
    fn with_database(text: &str) -> Self {
        let mut fetch = Self::default();
        fetch
            .files
            .insert(TEST_SOURCE.database_url.to_string(), text.to_string());
        fetch
    }

    fn valid() -> Self {
        Self::with_database(&fixture_database())
    }
}

impl Fetch for MemoryFetch {
    fn text(&self, url: &str) -> Result<String, FetchError> {
        self.calls.set(self.calls.get() + 1);
        if self.offline.get() {
            return Err(FetchError::Network("no route to host".to_string()));
        }
        self.files
            .get(url)
            .cloned()
            .ok_or_else(|| FetchError::Network("404 Not Found".to_string()))
    }
}

fn scratch_cache() -> Cache {
    scratch_cache_at().0
}

fn scratch_cache_at() -> (Cache, PathBuf) {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let root: PathBuf = std::env::temp_dir().join(format!(
        "nf-desktop-eq-online-{}-{nanos}-{seq}",
        std::process::id()
    ));
    (Cache::new(root.clone()), root)
}

fn code(error: CommandError) -> String {
    serde_json::to_value(&error).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Make the saved list 8 days old and return its path.
fn age_saved_list(root: &Path) -> PathBuf {
    let old = SystemTime::now() - Duration::from_secs(8 * 24 * 60 * 60);
    let path = fs::read_dir(root).unwrap().next().unwrap().unwrap().path();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    path
}
