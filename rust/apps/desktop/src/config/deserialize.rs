use super::{de, Deserialize, Deserializer, ExcludedApp, CONFIG_VERSION};
use std::collections::BTreeSet;

pub(super) fn de_percent<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(d)?;
    if (0..=100).contains(&value) {
        Ok(value as u8)
    } else {
        Err(de::Error::custom("must be between 0 and 100"))
    }
}

pub(super) fn de_reminder_months<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(d)?;
    if matches!(value, 0 | 1 | 3 | 6) {
        Ok(value as u8)
    } else {
        Err(de::Error::custom("must be 0 (off), 1, 3 or 6"))
    }
}

pub(super) fn normalize_accent(value: &str) -> Option<String> {
    let hex = value.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let expanded = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => return None,
    };
    Some(format!("#{}", expanded.to_ascii_uppercase()))
}

pub(super) fn de_accent<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    normalize_accent(&String::deserialize(d)?)
        .ok_or_else(|| de::Error::custom("must be a hex colour like #111111"))
}

pub(super) fn de_non_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if value.trim().is_empty() {
        Err(de::Error::custom("must not be empty"))
    } else {
        Ok(value)
    }
}

/// One shared identifier check for config, commands and backend input.
pub(crate) fn validate_app_identifier(value: &str) -> Result<(), String> {
    let length = value.chars().count();
    let valid = (1..=256).contains(&length)
        && value.trim() == value
        && !value.chars().any(char::is_control);
    if valid {
        Ok(())
    } else {
        Err(
            "must be 1 to 256 characters with no control characters or leading or trailing space"
                .to_string(),
        )
    }
}

pub(super) fn de_identifier<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    validate_app_identifier(&value).map_err(de::Error::custom)?;
    Ok(value)
}

/// The identifier and name of the app itself for an entry that an older version
/// saved under a helper process: `com.google.Chrome.helper` is Chrome. `None`
/// for the helper that all WebKit apps share, which names no app.
fn app_of_saved_helper(identifier: &str, name: &str) -> Option<(String, String)> {
    if identifier.eq_ignore_ascii_case("com.apple.WebKit.GPU") {
        // Its name was that of the first app that played, in the system language.
        return name
            .contains("Safari")
            .then(|| ("com.apple.Safari".to_string(), "Safari".to_string()));
    }
    let parts: Vec<&str> = identifier.split('.').collect();
    match parts
        .iter()
        .position(|part| part.eq_ignore_ascii_case("helper"))
    {
        Some(helper) if helper >= 3 => {
            let app = name.split(" Helper").next().unwrap_or(name);
            Some((parts[..helper].join("."), app.to_string()))
        }
        _ => Some((identifier.to_string(), name.to_string())),
    }
}

/// Move saved entries from a helper process to its app. An entry that the app
/// already has wins over one that is moved to it.
pub(crate) fn move_to_apps<T>(
    mut saved: Vec<T>,
    fields: impl Fn(&mut T) -> (&mut String, &mut String),
) -> Vec<T> {
    let mut taken: BTreeSet<String> = saved
        .iter_mut()
        .map(|entry| fields(entry).0.to_lowercase())
        .collect();
    saved.retain_mut(|entry| {
        let (identifier, name) = fields(entry);
        let Some((app, app_name)) = app_of_saved_helper(identifier, name) else {
            return false;
        };
        if app == *identifier {
            return true;
        }
        (*identifier, *name) = (app, app_name);
        taken.insert(identifier.to_lowercase())
    });
    saved
}

pub(super) fn de_saved_apps<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ExcludedApp>, D::Error> {
    let saved = Vec::<ExcludedApp>::deserialize(d)?;
    Ok(move_to_apps(saved, |app| {
        (&mut app.identifier, &mut app.name)
    }))
}

pub(super) fn de_talk_apps<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let values = Vec::<String>::deserialize(d)?;
    if values.iter().any(|value| value.trim().is_empty()) {
        Err(de::Error::custom("entries must not be empty"))
    } else {
        Ok(values
            .iter()
            .filter_map(|value| app_of_saved_helper(value, ""))
            .map(|(identifier, _)| identifier)
            .collect())
    }
}

pub(super) fn de_version<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if value == CONFIG_VERSION {
        Ok(value)
    } else {
        Err(de::Error::custom(format!(
            "must be {CONFIG_VERSION}; this build does not read version {value}"
        )))
    }
}

pub(super) fn de_optional_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match Option::<String>::deserialize(d)? {
        Some(value) if value.trim().is_empty() => Err(de::Error::custom("must not be empty")),
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(saved: &[(&str, &str)]) -> Vec<(String, String)> {
        let saved = saved
            .iter()
            .map(|(identifier, name)| (identifier.to_string(), name.to_string()))
            .collect();
        move_to_apps(saved, |(identifier, name)| (identifier, name))
    }

    #[test]
    fn an_entry_saved_for_a_helper_moves_to_its_app() {
        assert_eq!(
            moved(&[
                ("com.google.Chrome.helper", "Google Chrome Helper"),
                (
                    "com.brave.Browser.helper.renderer",
                    "Brave Helper (Renderer)"
                ),
                ("com.apple.WebKit.GPU", "Safari Graphics and Media"),
                ("us.zoom.xos", "Zoom"),
                ("com.helper", "Helper"),
            ]),
            [
                ("com.google.Chrome", "Google Chrome"),
                ("com.brave.Browser", "Brave"),
                ("com.apple.Safari", "Safari"),
                ("us.zoom.xos", "Zoom"),
                ("com.helper", "Helper"),
            ]
            .map(|(identifier, name)| (identifier.to_string(), name.to_string()))
        );
    }

    #[test]
    fn a_helper_that_names_no_app_goes_and_the_entry_of_an_app_wins() {
        assert_eq!(
            moved(&[
                ("com.apple.WebKit.GPU", "Gemini Graphics and Media"),
                ("com.google.Chrome.helper", "Google Chrome Helper"),
                ("com.google.chrome", "My Chrome"),
            ]),
            [("com.google.chrome".to_string(), "My Chrome".to_string())]
        );
    }
}
