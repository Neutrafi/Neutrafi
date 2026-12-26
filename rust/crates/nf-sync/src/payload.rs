//! What is inside an envelope and in a backup file, SYNC.md section 3.

use crate::{hex, sha256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// The payload format that this version reads and writes.
pub const FORMAT: u32 = 1;
/// The longest name a copy gets. The EQ library takes no longer one.
pub(crate) const MAX_NAME_CHARS: usize = 120;
const MAX_ID_CHARS: usize = 64;
const SYSTEMS: [&str; 3] = ["macos", "windows", "linux"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Profile,
    Eq,
    Microphone,
    Settings,
    Computer,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Eq => "eq",
            Self::Microphone => "microphone",
            Self::Settings => "settings",
            Self::Computer => "computer",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            Self::Profile,
            Self::Eq,
            Self::Microphone,
            Self::Settings,
            Self::Computer,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
    }

    /// The parts of a document. The first one is always there.
    fn parts(self) -> &'static [&'static str] {
        match self {
            Self::Profile => &[
                "profile.json",
                "room/profile.json",
                "room/design-input.json",
            ],
            Self::Eq => &["eq.json"],
            Self::Microphone => &["microphone.json"],
            Self::Settings => &["settings.json"],
            Self::Computer => &["computer.json"],
        }
    }
}

/// Which document: its kind and its id on the computers.
///
/// The id is safe as a file name: 1 to 64 ASCII letters, digits, `-` and `_`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DocRef {
    kind: Kind,
    id: String,
}

impl DocRef {
    /// `None` for an id that never syncs: one that is no safe file name, the
    /// profile `flat`, or a settings document that this version does not know.
    pub fn new(kind: Kind, id: &str) -> Option<Self> {
        let safe = !id.is_empty()
            && id.len() <= MAX_ID_CHARS
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        let known = match kind {
            // File names ignore the case on macOS and Windows.
            Kind::Profile => !id.eq_ignore_ascii_case("flat"),
            Kind::Settings => {
                matches!(id, "appearance" | "reminders" | "hud") || system_of(id).is_some()
            }
            _ => true,
        };
        (safe && known).then(|| Self {
            kind,
            id: id.to_owned(),
        })
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// False for the shortcuts and apps of another operating system.
    pub(crate) fn fits(&self, system: &str) -> bool {
        self.kind != Kind::Settings || system_of(&self.id).is_none_or(|own| own == system)
    }
}

/// The system in `apps-<os>` and `shortcuts-<os>`.
fn system_of(id: &str) -> Option<&str> {
    let system = id
        .strip_prefix("apps-")
        .or_else(|| id.strip_prefix("shortcuts-"))?;
    SYSTEMS.contains(&system).then_some(system)
}

/// The content of one document as a computer keeps it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub doc: DocRef,
    pub name: String,
    /// Part name to text, as the table in section 3 lists them.
    pub parts: BTreeMap<String, String>,
}

/// Without the content, because debug output ends up in logs.
impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.doc.kind.as_str(), self.doc.id)
    }
}

impl Document {
    /// Whether the parts are the ones that other computers expect.
    pub(crate) fn has_right_parts(&self) -> bool {
        let known = self.doc.kind.parts();
        self.parts.contains_key(known[0])
            && self.parts.keys().all(|part| known.contains(&part.as_str()))
    }

    /// A name for this content. Two contents with the same one are the same.
    pub(crate) fn hash(&self) -> String {
        let mut all = Vec::new();
        for text in std::iter::once(&self.name).chain(self.parts.iter().flat_map(|(k, v)| [k, v])) {
            all.extend((text.len() as u64).to_be_bytes());
            all.extend(text.as_bytes());
        }
        hex(&sha256(&[&all])[..16])
    }
}

/// Which writes a content takes into account: for each writer the number of the
/// newest one. This tells a later content from one that somebody made without
/// knowing ours. The version cannot, because a server that was restored from a
/// backup gives the same versions out again.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Seen(BTreeMap<String, u64>);

impl Seen {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn covers(&self, other: &Self) -> bool {
        other
            .0
            .iter()
            .all(|(writer, number)| self.0.get(writer).is_some_and(|own| own >= number))
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        for (writer, number) in &other.0 {
            let own = self.0.entry(writer.clone()).or_default();
            *own = (*own).max(*number);
        }
    }

    /// The number of the newest write of `writer` in here.
    pub(crate) fn of(&self, writer: &str) -> u64 {
        self.0.get(writer).copied().unwrap_or(0)
    }

    pub(crate) fn add(&mut self, writer: &str, number: u64) {
        self.0.insert(writer.to_owned(), number);
    }
}

/// A document or a deletion, with what the app shows about it.
#[derive(Clone)]
pub struct Payload {
    pub doc: DocRef,
    pub name: String,
    /// For display only. No rule depends on a clock.
    pub saved_at_ms: u64,
    pub saved_by: String,
    pub(crate) seen: Seen,
    /// `None` for a deletion.
    pub(crate) parts: Option<BTreeMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PayloadError {
    /// This version must neither apply nor replace the document.
    #[error("A newer version of Neutrafi saved this. Update Neutrafi to read it.")]
    Newer {
        name: Option<String>,
        saved_by: Option<String>,
    },
    #[error("This is damaged.")]
    Damaged,
}

#[derive(Serialize, Deserialize)]
struct Text {
    format: u32,
    kind: String,
    id: String,
    name: String,
    saved_at_ms: u64,
    saved_by: String,
    deleted: bool,
    #[serde(default, skip_serializing_if = "Seen::is_empty")]
    seen: Seen,
    #[serde(default)]
    parts: BTreeMap<String, String>,
}

impl Payload {
    pub(crate) fn document(&self) -> Option<Document> {
        self.parts.clone().map(|parts| Document {
            doc: self.doc.clone(),
            name: self.name.clone(),
            parts,
        })
    }

    pub(crate) fn to_json(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&Text {
            format: FORMAT,
            kind: self.doc.kind.as_str().to_owned(),
            id: self.doc.id.clone(),
            name: self.name.clone(),
            saved_at_ms: self.saved_at_ms,
            saved_by: self.saved_by.clone(),
            deleted: self.parts.is_none(),
            seen: self.seen.clone(),
            parts: self.parts.clone().unwrap_or_default(),
        })
    }

    /// Read a payload. What the parts say is for the app to check.
    pub(crate) fn from_json(json: &[u8]) -> Result<Self, PayloadError> {
        let value: Value = serde_json::from_slice(json).map_err(|_| PayloadError::Damaged)?;
        let text_of = |field: &str| value[field].as_str().map(str::to_owned);
        let newer = || PayloadError::Newer {
            name: text_of("name"),
            saved_by: text_of("saved_by"),
        };
        // First, because another format may write every other field differently.
        if value["format"]
            .as_u64()
            .is_some_and(|format| format > FORMAT.into())
        {
            return Err(newer());
        }
        let kind = value["kind"].as_str().ok_or(PayloadError::Damaged)?;
        let kind = Kind::parse(kind).ok_or_else(newer)?;
        let text = Text::deserialize(&value).map_err(|_| PayloadError::Damaged)?;
        let doc = DocRef::new(kind, &text.id).ok_or_else(|| {
            // Settings that a later version adds.
            if kind == Kind::Settings {
                newer()
            } else {
                PayloadError::Damaged
            }
        })?;
        let known = kind.parts();
        if text
            .parts
            .keys()
            .any(|part| !known.contains(&part.as_str()))
        {
            return Err(newer());
        }
        if text.format == 0 || text.parts.contains_key(known[0]) == text.deleted {
            return Err(PayloadError::Damaged);
        }
        if text.deleted && !text.parts.is_empty() {
            return Err(PayloadError::Damaged);
        }
        Ok(Self {
            doc,
            name: text.name,
            saved_at_ms: text.saved_at_ms,
            saved_by: text.saved_by,
            seen: text.seen,
            parts: (!text.deleted).then_some(text.parts),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example() -> Value {
        json!({
            "format": 1,
            "kind": "profile",
            "id": "room-studio-room",
            "name": "Studio room",
            "saved_at_ms": 1_798_286_000_000_u64,
            "saved_by": "MacBook Air",
            "deleted": false,
            "seen": { "0123456789abcdef": 4 },
            "parts": { "profile.json": "{}", "room/profile.json": "{}" }
        })
    }

    fn read(change: impl FnOnce(&mut Value)) -> Result<Payload, PayloadError> {
        let mut value = example();
        change(&mut value);
        Payload::from_json(value.to_string().as_bytes())
    }

    fn error(change: impl FnOnce(&mut Value)) -> PayloadError {
        read(change).err().expect("an error")
    }

    fn newer() -> PayloadError {
        PayloadError::Newer {
            name: Some("Studio room".into()),
            saved_by: Some("MacBook Air".into()),
        }
    }

    #[test]
    fn reads_and_writes_the_example_of_the_specification() {
        let payload = read(|_| ()).expect("payload");
        assert_eq!(payload.doc.kind(), Kind::Profile);
        assert_eq!(payload.doc.id(), "room-studio-room");
        assert_eq!(payload.document().expect("document").parts.len(), 2);
        let written: Value =
            serde_json::from_slice(&payload.to_json().expect("json")).expect("value");
        assert_eq!(written, example());
        // A later version may add a field that this one can ignore.
        assert!(read(|value| value["color"] = json!("blue")).is_ok());
    }

    #[test]
    fn a_deletion_keeps_its_name_and_has_no_parts() {
        let payload = read(|value| {
            value["deleted"] = json!(true);
            value["parts"] = json!({});
        })
        .expect("payload");
        assert_eq!(payload.name, "Studio room");
        assert!(payload.document().is_none());
        assert_eq!(
            error(|value| value["deleted"] = json!(true)),
            PayloadError::Damaged
        );
        assert_eq!(
            error(|value| value["parts"] = json!({})),
            PayloadError::Damaged
        );
    }

    #[test]
    fn what_a_later_version_saved_is_newer_and_not_damaged() {
        assert_eq!(error(|value| value["format"] = json!(2)), newer());
        assert_eq!(error(|value| value["kind"] = json!("target")), newer());
        // Its other fields may have any form.
        assert_eq!(
            error(|value| {
                value["format"] = json!(2);
                value["parts"] = json!([1, 2]);
                value["id"] = json!(5);
                value["kind"] = json!(["profile"]);
            }),
            newer()
        );
        // Applying it without the part would drop the part everywhere.
        assert_eq!(
            error(|value| value["parts"]["phase.json"] = json!("{}")),
            newer()
        );
        assert_eq!(
            error(|value| {
                value["kind"] = json!("settings");
                value["id"] = json!("telemetry");
            }),
            newer()
        );
    }

    #[test]
    fn ids_that_are_no_safe_file_names_are_refused() {
        let long = "a".repeat(65);
        for id in ["", "../flat", "a/b", "a.json", "flat", "Flat", "ä", &long] {
            assert_eq!(
                error(|value| value["id"] = json!(id)),
                PayloadError::Damaged,
                "{id}"
            );
        }
        assert!(DocRef::new(Kind::Eq, "flat").is_some());
    }

    #[test]
    fn settings_of_another_system_do_not_fit() {
        let settings = |id| DocRef::new(Kind::Settings, id);
        assert!(settings("hud").expect("hud").fits("linux"));
        assert!(settings("apps-linux").expect("apps").fits("linux"));
        assert!(!settings("shortcuts-macos").expect("keys").fits("linux"));
        assert!(settings("apps-beos").is_none());
    }

    #[test]
    fn the_hash_tells_names_and_parts_apart() {
        let document = |name: &str, parts: &[(&str, &str)]| Document {
            doc: DocRef::new(Kind::Eq, "a").expect("id"),
            name: name.into(),
            parts: parts
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        let base = document("ab", &[("c", "d")]);
        assert_eq!(base.hash(), document("ab", &[("c", "d")]).hash());
        assert_ne!(base.hash(), document("a", &[("bc", "d")]).hash());
        assert_ne!(base.hash(), document("ab", &[("cd", "")]).hash());
        assert_eq!(format!("{base:?}"), "eq/a");
    }

    #[test]
    fn seen_tells_later_from_unrelated() {
        let seen =
            |all: &[(&str, u64)]| Seen(all.iter().map(|(w, n)| ((*w).to_owned(), *n)).collect());
        assert!(seen(&[("a", 2), ("b", 1)]).covers(&seen(&[("a", 2)])));
        assert!(!seen(&[("a", 1), ("b", 1)]).covers(&seen(&[("a", 2)])));
        assert!(seen(&[]).covers(&seen(&[])));
        let mut both = seen(&[("a", 1), ("b", 5)]);
        both.merge(&seen(&[("a", 2), ("c", 1)]));
        assert!(both == seen(&[("a", 2), ("b", 5), ("c", 1)]));
    }
}
