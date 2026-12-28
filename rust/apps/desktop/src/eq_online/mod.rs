//! Online search for headphone corrections. Nothing is fetched unless
//! `[eq] online_search` is on. Corrections go through the headphone parser.
//!
//! The data is from OPRA by Roon, an open headphone database, under
//! CC BY-SA 4.0 (<https://creativecommons.org/licenses/by-sa/4.0/>).

mod cache;
pub mod commands;
mod index;
mod opra;
mod search;
mod service;
#[cfg(test)]
mod tests;

pub use cache::Cache;
pub use index::{CorrectionItem, Hit};
pub use service::{
    correction_link, corrections, match_device, prepare, search, sources, HttpFetch, Memory,
};

use serde::Serialize;

/// Host that serves the OPRA database.
pub const OPRA_HOST: &str = "opra.roonlabs.net";

/// A source of online headphone corrections.
#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    pub homepage: &'static str,
    pub description: &'static str,
    pub licence_name: &'static str,
    pub licence_url: &'static str,
    /// Address of the source database.
    pub database_url: &'static str,
}

/// Online headphone correction sources.
pub const SOURCES: &[Source] = &[Source {
    id: "opra",
    name: "OPRA by Roon",
    homepage: "https://github.com/opra-project/OPRA",
    description:
        "OPRA is an open, community-maintained directory of headphones and corrections for them.",
    licence_name: "CC BY-SA 4.0",
    licence_url: "https://creativecommons.org/licenses/by-sa/4.0/",
    database_url: "https://opra.roonlabs.net/database_v1.jsonl",
}];

/// Whether `url` is a credit link of a source, which the app may open.
pub fn is_credit_link(url: &str) -> bool {
    SOURCES
        .iter()
        .any(|source| url == source.homepage || url == source.licence_url)
}

/// Authors whose entries are not listed.
pub const UNLISTED_AUTHORS: &[&str] = &["Rtings/AutoEQ"];

/// A source as the Settings and Import screens show it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub homepage: String,
    pub description: String,
    pub licence_name: String,
    pub licence_url: String,
    pub headphones: Option<usize>,
}

impl SourceInfo {
    pub fn of(source: &Source, headphones: Option<usize>) -> Self {
        Self {
            id: source.id.to_string(),
            name: source.name.to_string(),
            homepage: source.homepage.to_string(),
            description: source.description.to_string(),
            licence_name: source.licence_name.to_string(),
            licence_url: source.licence_url.to_string(),
            headphones,
        }
    }
}
