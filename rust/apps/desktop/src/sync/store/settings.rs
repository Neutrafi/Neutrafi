//! The settings that sync, each one a section of config.toml or a part of one.
//!
//! A document has the names of the keys in the file, and only the keys that
//! this list knows. Everything else in config.toml stays on this computer.

use super::{expect, failed, invalid, part, single, Files, Told};
use crate::config::{parse_config_json, UserConfig};
use nf_sync::engine::{LocalDocuments, Refused, WriteError};
use nf_sync::payload::{DocRef, Document, Kind};
use serde::Serialize;
use serde_json::{json, Value};

const SETTINGS: &str = "settings.json";

/// The part of `general` that syncs. Open at login does not.
#[derive(Serialize)]
struct Reminders {
    reminder_months: u8,
}

#[derive(Clone, Copy)]
enum Group {
    Appearance,
    Reminders,
    Hud,
    Apps,
    Shortcuts,
}

impl Group {
    fn of(id: &str) -> Option<Self> {
        Some(match id.split('-').next()? {
            "appearance" => Self::Appearance,
            "reminders" => Self::Reminders,
            "hud" => Self::Hud,
            "apps" => Self::Apps,
            "shortcuts" => Self::Shortcuts,
            _ => return None,
        })
    }

    /// The section of config.toml.
    fn section(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Reminders => "general",
            Self::Hud => "hud",
            Self::Apps => "apps",
            Self::Shortcuts => "shortcuts",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Reminders => "Reminders",
            Self::Hud => "Volume display",
            Self::Apps => "Apps",
            Self::Shortcuts => "Shortcuts",
        }
    }

    fn text(self, config: &UserConfig) -> serde_json::Result<String> {
        fn pretty(value: &impl Serialize) -> serde_json::Result<String> {
            Ok(format!("{}\n", serde_json::to_string_pretty(value)?))
        }
        match self {
            Self::Appearance => pretty(&config.appearance),
            Self::Reminders => pretty(&Reminders {
                reminder_months: config.general.reminder_months,
            }),
            Self::Hud => pretty(&config.hud),
            Self::Apps => pretty(&config.apps),
            Self::Shortcuts => pretty(&config.shortcuts),
        }
    }

    fn put(self, to: &mut UserConfig, from: UserConfig) {
        match self {
            Self::Appearance => to.appearance = from.appearance,
            Self::Reminders => to.general.reminder_months = from.general.reminder_months,
            Self::Hud => to.hud = from.hud,
            Self::Apps => to.apps = from.apps,
            Self::Shortcuts => to.shortcuts = from.shortcuts,
        }
    }

    fn document(self, doc: DocRef, config: &UserConfig) -> serde_json::Result<Document> {
        Ok(single(doc, self.name(), SETTINGS, self.text(config)?))
    }
}

/// The settings in a document. The rest of the configuration is the default.
fn parse(document: &Document) -> Result<(Group, UserConfig), Refused> {
    let group = Group::of(document.doc.id()).ok_or(Refused::Newer)?;
    let text = part(document, SETTINGS)?;
    let value: Value = serde_json::from_str(text).map_err(invalid)?;
    let Value::Object(fields) = &value else {
        return Err(invalid("It is damaged."));
    };
    let names: Vec<String> = fields.keys().cloned().collect();
    let config = parse_config_json(json!({ group.section(): value }))
        .map_err(|problem| invalid(problem.message))?;
    // A key that this version does not know would be lost for the others.
    let known: Value =
        serde_json::from_str(&group.text(&config).map_err(invalid)?).map_err(invalid)?;
    let is_known = |name: &String| known.get(name).is_some();
    if !matches!(group, Group::Shortcuts) && !names.iter().all(is_known) {
        return Err(Refused::Newer);
    }
    Ok((group, config))
}

pub(super) fn check(document: &Document) -> Result<Document, Refused> {
    let (group, config) = parse(document)?;
    group
        .document(document.doc.clone(), &config)
        .map_err(invalid)
}

pub(super) fn list(files: &Files, found: &mut LocalDocuments) {
    let config = files.config.on_disk();
    if let Err(problem) = &config {
        tracing::warn!("The settings do not sync now: {}", problem.message);
    }
    let own = [
        format!("apps-{}", files.system),
        format!("shortcuts-{}", files.system),
    ];
    let ids = ["appearance", "reminders", "hud"];
    for id in ids.into_iter().chain(own.iter().map(String::as_str)) {
        let (Some(doc), Some(group)) = (DocRef::new(Kind::Settings, id), Group::of(id)) else {
            continue;
        };
        let document = config
            .as_ref()
            .ok()
            .and_then(|config| group.document(doc.clone(), config).ok());
        match document {
            Some(document) => found.documents.push(document),
            None => found.unreadable.push(doc),
        }
    }
}

/// `document` is checked.
pub(super) fn write(
    files: &Files,
    document: &Document,
    expected: Option<&Document>,
) -> Result<(), WriteError> {
    let (group, config) = parse(document).map_err(super::not_written)?;
    let is_expected = |now: &UserConfig| {
        let now = group.document(document.doc.clone(), now).ok();
        expect(now.as_ref(), expected).is_ok()
    };
    let snapshot = files
        .config
        .change_if(is_expected, |now| group.put(now, config))
        .map_err(|problem| failed(problem.message))?
        .ok_or(WriteError::Changed)?;
    files.tell(Told::Settings(group.section(), &snapshot));
    Ok(())
}
