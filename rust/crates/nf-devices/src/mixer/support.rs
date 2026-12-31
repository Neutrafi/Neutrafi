//! The support matrix, `supported-interfaces.json`: what is driven on which
//! system and how far it is verified. The app's words and the website's
//! "Supported interfaces" page both come from that file.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The one word the mixer says about a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    Tested,
    Reported,
    NotTested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    Tested,
    Reported,
    CodeOnly,
    NotPossible,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
// The website reads the fields the app does not.
#[allow(dead_code)]
struct Row {
    device: String,
    ids: Vec<String>,
    system: String,
    function: String,
    state: State,
    evidence: String,
    #[serde(default)]
    note: String,
}

const MATRIX: &str = include_str!("../../supported-interfaces.json");

fn rows() -> &'static [Row] {
    static ROWS: OnceLock<Vec<Row>> = OnceLock::new();
    // The file is part of the build and a test parses it.
    ROWS.get_or_init(|| serde_json::from_str(MATRIX).unwrap_or_default())
}

fn row(vendor_id: u16, product_id: u16, system: &str, function: &str) -> Option<&'static Row> {
    let id = format!("{vendor_id:04x}:{product_id:04x}");
    rows()
        .iter()
        .find(|row| row.system == system && row.function == function && row.ids.contains(&id))
}

/// The word for one function of one device. What the file does not list is not
/// tested.
pub(crate) fn of(vendor_id: u16, product_id: u16, system: &str, function: &str) -> Support {
    match row(vendor_id, product_id, system, function).map(|row| row.state) {
        Some(State::Tested) => Support::Tested,
        Some(State::Reported) => Support::Reported,
        _ => Support::NotTested,
    }
}

/// Whether the file says anything about this function of this device.
#[cfg(test)]
pub(crate) fn lists(vendor_id: u16, product_id: u16, system: &str, function: &str) -> bool {
    row(vendor_id, product_id, system, function).is_some_and(|row| row.state != State::NotPossible)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_of_the_matrix_is_complete_and_said_once() {
        let rows: Vec<Row> = serde_json::from_str(MATRIX).expect("the matrix parses");
        let mut seen = std::collections::BTreeSet::new();
        for row in &rows {
            assert!(
                !row.device.is_empty() && !row.evidence.is_empty(),
                "{row:?}"
            );
            assert!(matches!(row.system.as_str(), "linux" | "macos" | "windows"));
            for id in &row.ids {
                assert!(seen.insert((id, &row.system, &row.function)), "{row:?}");
            }
            // "Tested" needs a measurement, which only this file holds.
            if row.state == State::Tested {
                assert!(
                    row.evidence.starts_with("DEVICE_COMPATIBILITY.md"),
                    "{row:?}"
                );
            }
        }
    }
}
