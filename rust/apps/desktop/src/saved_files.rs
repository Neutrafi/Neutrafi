//! What went wrong with the files that hold the sound, the outputs and the app
//! levels, and how the user hears of it: once at the start of the app, and once
//! for each time that saving stops working.

use crate::output_fallback::OUTPUT_NOTICE_EVENT;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Emitter};

static PROBLEMS: Mutex<Problems> = Mutex::new(Problems {
    window: None,
    lost: BTreeMap::new(),
    unsaved: BTreeMap::new(),
});

struct Problems {
    /// Set once the main window has asked. It is told of anything after that.
    window: Option<AppHandle>,
    /// Files that could not be used, with what to tell the user.
    lost: BTreeMap<PathBuf, String>,
    /// Files that cannot be written now, with the reason.
    unsaved: BTreeMap<PathBuf, String>,
}

fn problems() -> MutexGuard<'static, Problems> {
    PROBLEMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the user loses with a file.
fn holds(path: &Path) -> &'static str {
    match path.file_name().and_then(|name| name.to_str()) {
        Some("sound.json") => "your sound settings",
        Some("apps.json") => "your app levels",
        _ => "your output settings",
    }
}

/// The reason without the number that the system adds.
pub(crate) fn reason(error: &io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error") {
        Some(end) => text[..end].to_string(),
        None => text,
    }
}

impl Problems {
    fn lose(&mut self, path: &Path, text: String) -> Option<String> {
        let known = self.lost.insert(path.to_path_buf(), text.clone());
        known.is_none().then_some(text)
    }

    /// `None` while nothing changed, so a streak of failures is told once.
    fn write(&mut self, path: &Path, written: &io::Result<()>) -> Option<String> {
        match written {
            Ok(()) => {
                self.unsaved.remove(path)?;
                let over = self.unsaved.is_empty();
                over.then(|| "Neutrafi can save your settings again.".to_string())
            }
            Err(error) => {
                let known = self.unsaved.insert(path.to_path_buf(), reason(error));
                if known.is_some() {
                    return None;
                }
                tracing::warn!("Could not save {}: {error}", path.display());
                self.unsaved_text()
            }
        }
    }

    fn unsaved_text(&self) -> Option<String> {
        let reason = self.unsaved.values().next()?;
        let what: Vec<_> = self.unsaved.keys().map(|path| holds(path)).collect();
        Some(format!(
            "Neutrafi could not save {}: {reason}. The changes are lost when you quit.",
            what.join(" and ")
        ))
    }
}

/// Change the problems, and tell the main window what is new. Not under the
/// lock: the event can reach code that saves something.
fn note(change: impl FnOnce(&mut Problems) -> Option<String>) {
    let (window, notice) = {
        let mut problems = problems();
        let notice = change(&mut problems);
        (problems.window.clone(), notice)
    };
    if let (Some(app), Some(notice)) = (window, notice) {
        let _ = app.emit(OUTPUT_NOTICE_EVENT, notice);
    }
}

/// A damaged file, which the app starts without. `kept` is what is left of it.
pub(crate) fn damaged(path: &Path, kept: Option<&Path>) {
    let result = match holds(path) {
        "your sound settings" => "Neutrafi started with a flat sound",
        "your app levels" => "every app starts at 100 %",
        _ => "your routes and groups are gone. Check the volume before you play something",
    };
    let mut text = format!("The file with {} was damaged, so {result}.", holds(path));
    if let Some(name) = kept.and_then(Path::file_name) {
        text += &format!(" The old file is kept as {}.", name.to_string_lossy());
    }
    note(|problems| problems.lose(path, text));
}

/// The sound could not be read. Its file may be intact, so it is left alone.
pub(crate) fn sound_unreadable(path: &Path, error: &io::Error) {
    let text = format!(
        "Neutrafi cannot open {}: {}. It plays a flat sound and saves no changes to it. Make the file readable, then start Neutrafi again.",
        path.display(),
        reason(error)
    );
    note(|problems| problems.lose(path, text));
}

/// Call after each write of a file.
pub(crate) fn written(path: &Path, written: &io::Result<()>) {
    note(|problems| problems.write(path, written));
}

/// What is wrong now. The main window asks when it opens and at each notice.
#[tauri::command(async)]
pub fn saved_files_problems(app: AppHandle) -> Vec<String> {
    // Nothing has read the app levels yet.
    crate::device_commands::check_app_levels(&app);
    let config = crate::config::manager(&app).snapshot().error;
    let mut problems = problems();
    problems.window = Some(app);
    let config = config.map(|problem| match problem.code.as_str() {
        "io" => format!("{}.", problem.message),
        _ => "Neutrafi cannot read config.toml and uses the default preferences. Open Settings › General to see why.".to_string(),
    });
    let mut texts: Vec<String> = problems.lost.values().cloned().collect();
    texts.extend(problems.unsaved_text());
    texts.extend(config);
    texts
}

/// What the user was told is lost since the last call, and whether the file is unsaved.
#[cfg(test)]
pub(crate) fn told(path: &Path) -> (Option<String>, bool) {
    let mut problems = problems();
    let unsaved = problems.unsaved.contains_key(path);
    (problems.lost.remove(path), unsaved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streak_of_failed_writes_is_told_once_and_its_end_too() {
        let mut problems = Problems {
            window: None,
            lost: BTreeMap::new(),
            unsaved: BTreeMap::new(),
        };
        let full = || Err(io::Error::other("No space left on device (os error 28)"));
        let sound = Path::new("/data/sound.json");
        let outputs = Path::new("/data/devices/state.json");
        assert_eq!(problems.write(sound, &Ok(())), None, "nothing was wrong");
        assert_eq!(
            problems.write(sound, &full()).as_deref(),
            Some("Neutrafi could not save your sound settings: No space left on device. The changes are lost when you quit.")
        );
        assert_eq!(problems.write(sound, &full()), None, "the same streak");
        let both = problems.write(outputs, &full()).expect("another file");
        assert!(both.contains("your output settings and your sound settings"));

        assert_eq!(problems.write(sound, &Ok(())), None, "one still fails");
        let over = problems.write(outputs, &Ok(()));
        assert_eq!(
            over.as_deref(),
            Some("Neutrafi can save your settings again.")
        );
        assert!(problems.write(sound, &full()).is_some(), "a new streak");
    }
}
