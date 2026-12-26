use super::{
    fs, invalid_file, io_error, parse_config, ser_error, Array, ArrayOfTables, AtomicU64,
    ConfigProblem, DocumentMut, Inner, Item, Ordering, Path, PathBuf, RawString, Table, TableLike,
    UserConfig, Value, Write, TEMPLATE,
};
#[cfg(windows)]
use std::time::Duration;

pub(crate) fn resolve_target(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..16 {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => match fs::read_link(&current) {
                Ok(link) => {
                    current = if link.is_absolute() {
                        link
                    } else {
                        current
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .join(link)
                    }
                }
                Err(_) => break,
            },
            _ => break,
        }
    }
    current
}

pub(super) static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replace `target` in one step, so a crash leaves the old file or the new one.
pub(crate) fn write_atomic(target: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    let temporary = target.with_file_name(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let permissions = fs::metadata(target).ok().map(|meta| meta.permissions());
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(content.as_ref())?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&temporary, permissions)?;
        }
        // Without this a power cut can leave an empty file behind the rename.
        file.sync_all()?;
        drop(file);
        rename_replace(&temporary, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Rename, trying again on Windows while a scanner still holds the file.
pub(crate) fn rename_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut result = fs::rename(from, to);
        for _ in 0..4 {
            if result.is_ok() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(20));
            result = fs::rename(from, to);
        }
        result
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

pub(super) fn replace_item(user: &mut Item, new_item: &Item) {
    if let (Some(old_value), Some(new_value)) = (user.as_value(), new_item.as_value()) {
        let decor = old_value.decor().clone();
        let mut value = new_value.clone();
        *value.decor_mut() = decor;
        *user = Item::Value(value);
    } else {
        *user = new_item.clone();
    }
}

/// What an entry of a list stands for: an app, an output, or the text itself.
fn identity(entry: &Value) -> Option<String> {
    let Some(table) = entry.as_inline_table() else {
        return entry.as_str().map(str::to_string);
    };
    ["identifier", "id", "name"]
        .iter()
        .find_map(|key| Some(format!("{key} {}", table.get(key)?.as_str()?)))
}

/// For each new entry, the place of the same entry in the old list. An entry that
/// gains or loses a key, such as the id of an output, is another entry: the user's
/// key must not stay with it.
fn places_in(old: &Array, new: &Array) -> Vec<Option<usize>> {
    let mut free: Vec<_> = old.iter().map(identity).collect();
    let same_keys = |old: &Value, new: &Value| match (old.as_inline_table(), new.as_inline_table())
    {
        (Some(old), Some(new)) => {
            old.len() == new.len() && old.iter().all(|(key, _)| new.contains_key(key))
        }
        (old, new) => old.is_none() && new.is_none(),
    };
    new.iter()
        .map(|entry| {
            let wanted = identity(entry)?;
            let place = free.iter().position(|id| id.as_ref() == Some(&wanted))?;
            free[place] = None;
            same_keys(old.get(place)?, entry).then_some(place)
        })
        .collect()
}

/// Change a list entry by entry, so the comments and unknown keys of the entries
/// that stay are kept. False when `user` does not hold the entries of `old`.
pub(super) fn diff_array(user: &mut Item, old: &Item, new: &Item) -> bool {
    let (Some(old), Some(new)) = (
        old.as_value().and_then(Value::as_array),
        new.as_value().and_then(Value::as_array),
    ) else {
        return false;
    };
    match user {
        Item::ArrayOfTables(tables) if tables.len() == old.len() => {
            merge_tables(tables, old, new);
            true
        }
        Item::Value(Value::Array(array)) if array.len() == old.len() => {
            merge_values(array, old, new);
            true
        }
        _ => false,
    }
}

fn merge_tables(user: &mut ArrayOfTables, old: &Array, new: &Array) {
    let written: Vec<Table> = user.iter().cloned().collect();
    // One position for all: they are written in the order of the list then.
    let position = written.iter().filter_map(Table::position).min();
    user.clear();
    for (entry, place) in new.iter().zip(places_in(old, new)) {
        let Some(entry) = entry.as_inline_table() else {
            continue;
        };
        let kept = place.and_then(|place| {
            let old = old.get(place)?.as_inline_table()?;
            let mut table = written.get(place)?.clone();
            diff_table(&mut table, old, entry);
            Some(table)
        });
        let mut table = kept.unwrap_or_else(|| entry.clone().into_table());
        set_position(&mut table, position);
        user.push(table);
    }
}

/// With its sub-tables, which must follow it in the file.
fn set_position(table: &mut Table, position: Option<isize>) {
    table.set_position(position);
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(table) => set_position(table, position),
            Item::ArrayOfTables(tables) => {
                for table in tables.iter_mut() {
                    set_position(table, position);
                }
            }
            _ => {}
        }
    }
}

/// Split at the end of the first line: what stands there belongs to the entry
/// before, the rest to the entry after.
fn split_line(text: &str) -> (&str, &str) {
    text.split_at(text.find('\n').unwrap_or(0))
}

/// A comment needs a new line after it.
fn joined(behind: &str, above: &str) -> String {
    let line = if behind.contains('#') && !above.starts_with('\n') {
        "\n"
    } else {
        ""
    };
    format!("{behind}{line}{above}")
}

fn merge_values(user: &mut Array, old: &Array, new: &Array) {
    let text = |raw: Option<&RawString>| raw.and_then(RawString::as_str).unwrap_or("").to_string();
    // What stands behind `[` or an entry on its line, and above each entry.
    let mut behind = vec![String::new()];
    let mut above = Vec::new();
    let mut written: Vec<Value> = user.iter().cloned().collect();
    for value in &mut written {
        let prefix = text(value.decor().prefix());
        let (before, own) = split_line(&prefix);
        if let Some(last) = behind.last_mut() {
            last.push_str(before);
        }
        above.push(own.to_string());
        behind.push(String::new());
    }
    let mut rest = text(Some(user.trailing()));
    if let (Some(last), false) = (written.last_mut(), user.trailing_comma()) {
        rest.insert_str(0, &text(last.decor().suffix()));
        last.decor_mut().set_suffix("");
    }
    let (before, end) = split_line(&rest);
    if let Some(last) = behind.last_mut() {
        last.push_str(before);
    }

    let first_above = above.first().filter(|text| !text.contains('\n')).cloned();
    let line = above
        .iter()
        .find_map(|text| text.rfind('\n').map(|at| &text[at..]));
    let new_above = match line {
        Some(line) => line.to_string(),
        None if end.contains('\n') => "\n  ".to_string(),
        None => " ".to_string(),
    };
    user.clear();
    let mut before = behind[0].clone();
    for (index, (entry, place)) in new.iter().zip(places_in(old, new)).enumerate() {
        let mut value = place.map_or_else(|| entry.clone(), |place| written[place].clone());
        let mut own = place.map_or(&new_above, |place| &above[place]).clone();
        if !own.contains('\n') {
            own = match index {
                0 => first_above.clone().unwrap_or_default(),
                _ => " ".to_string(),
            };
        }
        if let (Some(place), Some(table)) = (place, value.as_inline_table_mut()) {
            if let (Some(old), Some(new)) = (
                old.get(place).and_then(Value::as_inline_table),
                entry.as_inline_table(),
            ) {
                diff_table(table, old, new);
            }
        }
        value.decor_mut().set_prefix(joined(&before, &own));
        user.push_formatted(value);
        before = place.map_or_else(String::new, |place| behind[place + 1].clone());
    }
    user.set_trailing(joined(&before, end));
}

pub(super) fn diff_table(user: &mut dyn TableLike, old: &dyn TableLike, new: &dyn TableLike) {
    for (key, new_item) in new.iter() {
        let Some(old_item) = old.get(key) else {
            continue;
        };
        if let Some(user_item) = user.get_mut(key) {
            if let (Some(old_table), Some(new_table)) =
                (old_item.as_table_like(), new_item.as_table_like())
            {
                if let Some(user_table) = user_item.as_table_like_mut() {
                    diff_table(user_table, old_table, new_table);
                    continue;
                }
            }
            if old_item.to_string() != new_item.to_string()
                && !diff_array(user_item, old_item, new_item)
            {
                replace_item(user_item, new_item);
            }
        } else if old_item.to_string() != new_item.to_string() {
            let item = new_item
                .as_inline_table()
                .map(|table| Item::Table(table.clone().into_table()))
                .unwrap_or_else(|| new_item.clone());
            user.insert(key, item);
        }
    }
}

pub(super) fn diff_shortcuts(
    user: &mut DocumentMut,
    old: &UserConfig,
    new: &UserConfig,
    new_item: Option<Item>,
) {
    if old.shortcuts == new.shortcuts {
        return;
    }
    let new_table = new_item.as_ref().and_then(Item::as_table_like);
    let Some(shortcuts_item) = user.as_table_mut().get_mut("shortcuts") else {
        if !new.shortcuts.0.is_empty() {
            let mut table = toml_edit::Table::new();
            for (canonical, value) in &new.shortcuts.0 {
                table.insert(canonical, Item::Value(Value::from(value.as_str())));
            }
            user.as_table_mut().insert("shortcuts", Item::Table(table));
        }
        return;
    };
    let Some(table) = shortcuts_item.as_table_like_mut() else {
        if let Some(item) = new_item {
            *shortcuts_item = item;
        }
        return;
    };
    let existing: Vec<(String, String)> = table
        .iter()
        .filter_map(|(doc_key, _)| {
            crate::shortcuts::parse_key(doc_key)
                .ok()
                .map(|combo| (combo.canonical(), doc_key.to_string()))
        })
        .collect();
    let mut kept_comments = String::new();
    for (canonical, doc_key) in &existing {
        if !new.shortcuts.0.contains_key(canonical) {
            if let Some((key, _)) = table.get_key_value(doc_key) {
                if let Some(prefix) = key.leaf_decor().prefix().and_then(|raw| raw.as_str()) {
                    for line in prefix.lines() {
                        if line.trim_start().starts_with('#') {
                            kept_comments.push_str(line);
                            kept_comments.push('\n');
                        }
                    }
                }
            }
            table.remove(doc_key);
        }
    }
    if !kept_comments.is_empty() {
        let first = table.iter().next().map(|(key, _)| key.to_string());
        if let Some(first) = first {
            if let Some(mut key) = table.key_mut(&first) {
                let old = key
                    .leaf_decor()
                    .prefix()
                    .and_then(|raw| raw.as_str())
                    .unwrap_or("")
                    .to_string();
                key.leaf_decor_mut()
                    .set_prefix(format!("{kept_comments}{old}"));
            }
        }
    }
    for (canonical, value) in &new.shortcuts.0 {
        let doc_key = existing
            .iter()
            .find(|(existing_canonical, _)| existing_canonical == canonical)
            .map(|(_, doc_key)| doc_key.clone());
        match doc_key {
            Some(doc_key) => {
                if let Some(user_item) = table.get_mut(&doc_key) {
                    replace_item(user_item, &Item::Value(Value::from(value.as_str())));
                }
            }
            None => {
                let item = new_table
                    .and_then(|new_table| new_table.get(canonical))
                    .cloned()
                    .unwrap_or(Item::Value(Value::from(value.as_str())));
                table.insert(canonical, item);
            }
        }
    }
}

pub(super) fn apply_diff(
    user: &mut DocumentMut,
    old: &UserConfig,
    new: &UserConfig,
) -> Result<(), ConfigProblem> {
    let to_doc = |config: &UserConfig| toml_edit::ser::to_document(config).map_err(ser_error);
    let (old_doc, mut new_doc) = (to_doc(old)?, to_doc(new)?);
    let new_shortcuts = new_doc.as_table_mut().remove("shortcuts");
    diff_table(user.as_table_mut(), old_doc.as_table(), new_doc.as_table());
    diff_shortcuts(user, old, new, new_shortcuts);
    Ok(())
}

pub(super) fn read_disk(
    inner: &Inner,
) -> Result<(Option<String>, DocumentMut, UserConfig), ConfigProblem> {
    match fs::read_to_string(inner.target()) {
        Ok(text) => match parse_config(&text) {
            Ok((config, document, _)) => Ok((Some(text), document, config)),
            Err(error) => Err(invalid_file(&inner.path, &error)),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (config, document, _) = parse_config(TEMPLATE)?;
            Ok((None, document, config))
        }
        Err(error) => Err(io_error(&inner.path, "read", error)),
    }
}
