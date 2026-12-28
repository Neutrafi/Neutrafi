//! The app behind a program that many apps share.
//!
//! PipeWire names a stream after the program that plays it. For a WebKitGTK app
//! that is a helper, and for an app on the system's Electron it is Electron, so
//! all of them would be one app.

use std::fs;
use std::path::Path;

/// Folders and files of an Electron app that do not name it.
const UNNAMED: [&str; 7] = [
    "app.asar",
    "app",
    "resources",
    "out",
    "dist",
    "build",
    "src",
];
/// A helper is started by its app or by a helper of it, never deeper than this.
const DEPTH: usize = 6;

fn is_electron(program: &str) -> bool {
    program
        .strip_prefix("electron")
        .is_some_and(|version| version.chars().all(|c| c.is_ascii_digit()))
}

fn is_webkit(program: &str) -> bool {
    program.starts_with("WebKit")
}

fn program(proc: &Path, pid: u32) -> Option<String> {
    let path = fs::read_link(proc.join(pid.to_string()).join("exe")).ok()?;
    let name = path.file_name()?.to_str()?;
    Some(name.trim_end_matches(" (deleted)").to_string())
}

fn parent(proc: &Path, pid: u32) -> Option<u32> {
    let status = fs::read_to_string(proc.join(pid.to_string()).join("status")).ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("PPid:"))?;
    line.trim().parse().ok().filter(|pid| *pid > 1)
}

/// The app folder in `electron /usr/lib/notes/app.asar`: `notes`.
fn electron_app(proc: &Path, pid: u32) -> Option<String> {
    let command = fs::read(proc.join(pid.to_string()).join("cmdline")).ok()?;
    let command = String::from_utf8_lossy(&command);
    let app = command
        .split('\0')
        .skip(1)
        .find(|argument| argument.starts_with('/'))?;
    app.rsplit('/')
        .find(|part| {
            !part.is_empty()
                && !UNNAMED.contains(part)
                && !["js", "cjs", "mjs"]
                    .iter()
                    .any(|kind| part.rsplit_once('.').is_some_and(|(_, end)| end == *kind))
        })
        .map(|part| part.trim_end_matches(".asar").to_string())
}

/// The app that process `pid`, which runs `shared`, plays for. `None` when
/// `shared` is an app itself, or when the app cannot be told.
pub(super) fn owner(proc: &Path, pid: u32, shared: &str) -> Option<String> {
    if is_webkit(shared) {
        let mut pid = pid;
        for _ in 0..DEPTH {
            pid = parent(proc, pid)?;
            let name = program(proc, pid)?;
            // WebKitGTK puts its helpers into a bubblewrap sandbox.
            if !is_webkit(&name) && name != "bwrap" {
                return Some(name);
            }
        }
        return None;
    }
    if !is_electron(shared) {
        return None;
    }
    let mut main = pid;
    for _ in 0..DEPTH {
        match parent(proc, main) {
            Some(above) if program(proc, above).as_deref() == Some(shared) => main = above,
            _ => break,
        }
    }
    electron_app(proc, main)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    struct Proc(PathBuf);

    impl Proc {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("nf-owner-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            Self(root)
        }

        fn add(&self, pid: u32, parent: u32, exe: &str, command: &[&str]) {
            let dir = self.0.join(pid.to_string());
            fs::create_dir_all(&dir).expect("process folder");
            symlink(exe, dir.join("exe")).expect("exe link");
            let status = format!("Name:\tx\nPPid:\t{parent}\n");
            fs::write(dir.join("status"), status).expect("status");
            fs::write(dir.join("cmdline"), command.join("\0")).expect("cmdline");
        }
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_webkit_helper_plays_for_the_app_above_its_sandbox() {
        let proc = Proc::new("webkit");
        proc.add(10, 1, "/usr/bin/epiphany", &["epiphany"]);
        proc.add(11, 10, "/usr/bin/bwrap", &["bwrap"]);
        proc.add(12, 11, "/usr/lib/WebKitWebProcess", &["WebKitWebProcess"]);
        let app = owner(&proc.0, 12, "WebKitWebProcess");
        assert_eq!(app.as_deref(), Some("epiphany"));
    }

    #[test]
    fn apps_on_one_electron_are_told_apart_by_their_folder() {
        let proc = Proc::new("electron");
        let electron = "/usr/lib/electron39/electron";
        let notes = ["electron", "--no-sandbox", "/usr/lib/notes/app.asar"];
        proc.add(20, 1, electron, &notes);
        proc.add(21, 20, electron, &["electron", "--type=utility"]);
        let code = ["electron", "/usr/lib/code/out/cli.js", "/home/me/file"];
        proc.add(30, 1, electron, &code);
        assert_eq!(owner(&proc.0, 21, "electron").as_deref(), Some("notes"));
        assert_eq!(owner(&proc.0, 30, "electron").as_deref(), Some("code"));
    }

    #[test]
    fn an_app_of_its_own_or_a_process_that_ended_has_no_owner() {
        let proc = Proc::new("none");
        proc.add(40, 1, "/usr/bin/mpv", &["mpv", "/music/a.flac"]);
        assert_eq!(owner(&proc.0, 40, "mpv"), None);
        assert_eq!(owner(&proc.0, 99, "WebKitWebProcess"), None);
        assert_eq!(owner(&proc.0, 99, "electron39"), None);
        assert_eq!(owner(&proc.0, 40, "electron-notes"), None);
    }
}
