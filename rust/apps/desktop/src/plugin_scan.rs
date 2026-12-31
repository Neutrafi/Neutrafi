//! The installed-plugin scan of Settings › Plugin.

use crate::host_commands::{home_dir, platform_name};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstall {
    /// `AU`, `VST3` or `CLAP`.
    pub format: String,
    pub path: String,
    /// `user` or `system`.
    pub scope: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStatus {
    pub platform: String,
    pub installed: Vec<PluginInstall>,
    pub scanned_paths: Vec<String>,
}

/// One folder to scan: where, which bundle extension, and which format/scope.
#[derive(Debug, Clone)]
pub struct ScanRoot {
    pub dir: PathBuf,
    pub extension: &'static str,
    pub format: &'static str,
    pub scope: &'static str,
}

fn root(
    dir: PathBuf,
    extension: &'static str,
    format: &'static str,
    scope: &'static str,
) -> ScanRoot {
    ScanRoot {
        dir,
        extension,
        format,
        scope,
    }
}

/// Scan `roots` for plugin bundles whose file name contains "neutrafi"
/// (case-insensitive) and whose extension matches the root. Missing folders
/// are skipped; results are sorted for stable output.
pub fn scan_plugins(roots: &[ScanRoot]) -> Vec<PluginInstall> {
    let mut found = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root.dir) else {
            continue;
        };
        let suffix = format!(".{}", root.extension);
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower.contains("neutrafi") && lower.ends_with(&suffix) {
                found.push(PluginInstall {
                    format: root.format.to_string(),
                    path: path.display().to_string(),
                    scope: root.scope.to_string(),
                });
            }
        }
    }
    found.sort_by(|a, b| (&a.format, &a.path).cmp(&(&b.format, &b.path)));
    found
}

/// Folders of the formats that the plugin has on this platform: AU exists on
/// macOS only. `home` and the env lookup are injected for tests.
pub fn default_roots(home: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Vec<ScanRoot> {
    let mut roots = Vec::new();
    if cfg!(target_os = "macos") {
        let sys = Path::new("/Library/Audio/Plug-Ins");
        roots.push(root(sys.join("Components"), "component", "AU", "system"));
        roots.push(root(sys.join("VST3"), "vst3", "VST3", "system"));
        roots.push(root(sys.join("CLAP"), "clap", "CLAP", "system"));
        if let Some(home) = home {
            let user = home.join("Library/Audio/Plug-Ins");
            roots.push(root(user.join("Components"), "component", "AU", "user"));
            roots.push(root(user.join("VST3"), "vst3", "VST3", "user"));
            roots.push(root(user.join("CLAP"), "clap", "CLAP", "user"));
        }
    } else if cfg!(windows) {
        if let Some(common) = env("CommonProgramFiles") {
            let common = PathBuf::from(common);
            roots.push(root(common.join("VST3"), "vst3", "VST3", "system"));
            roots.push(root(common.join("CLAP"), "clap", "CLAP", "system"));
        }
        if let Some(local) = env("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs").join("Common");
            roots.push(root(base.join("VST3"), "vst3", "VST3", "user"));
            roots.push(root(base.join("CLAP"), "clap", "CLAP", "user"));
        }
    } else {
        roots.push(root("/usr/lib/vst3".into(), "vst3", "VST3", "system"));
        roots.push(root("/usr/local/lib/vst3".into(), "vst3", "VST3", "system"));
        roots.push(root("/usr/lib/clap".into(), "clap", "CLAP", "system"));
        if let Some(home) = home {
            roots.push(root(home.join(".vst3"), "vst3", "VST3", "user"));
            roots.push(root(home.join(".clap"), "clap", "CLAP", "user"));
        }
    }
    roots
}

#[tauri::command]
pub fn host_plugin_status() -> PluginStatus {
    let home = home_dir();
    let roots = default_roots(home.as_deref(), &|key| std::env::var(key).ok());
    PluginStatus {
        platform: platform_name().to_string(),
        installed: scan_plugins(&roots),
        scanned_paths: roots.iter().map(|r| r.dir.display().to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nf-plugin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn scan_finds_only_neutrafi_bundles_with_the_right_extension() {
        let base = temp("scan");
        let vst3 = base.join("VST3");
        let clap = base.join("CLAP");
        fs::create_dir_all(vst3.join("Neutrafi Monitor Correction.vst3")).unwrap();
        fs::create_dir_all(vst3.join("Other.vst3")).unwrap();
        fs::create_dir_all(vst3.join("Neutrafi Notes.txt")).unwrap();
        fs::create_dir_all(&clap).unwrap();
        fs::write(clap.join("neutrafi-monitor.clap"), "").unwrap();
        let roots = vec![
            root(vst3, "vst3", "VST3", "user"),
            root(clap, "clap", "CLAP", "system"),
            root(base.join("missing"), "component", "AU", "user"),
        ];
        let found = scan_plugins(&roots);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].format, "CLAP");
        assert_eq!(found[0].scope, "system");
        assert_eq!(found[1].format, "VST3");
        assert!(found[1].path.ends_with("Neutrafi Monitor Correction.vst3"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn empty_or_missing_folders_find_nothing() {
        let base = temp("empty");
        let roots = vec![root(base.clone(), "clap", "CLAP", "user")];
        assert!(scan_plugins(&roots).is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn default_roots_cover_the_formats_of_the_current_platform() {
        let home = temp("home");
        let roots = default_roots(Some(&home), &|key| match key {
            "CommonProgramFiles" => Some(r"C:\Common".into()),
            "LOCALAPPDATA" => Some(r"C:\Local".into()),
            _ => None,
        });
        let formats: Vec<&str> = roots.iter().map(|r| r.format).collect();
        assert!(formats.contains(&"CLAP"));
        assert_eq!(formats.contains(&"AU"), cfg!(target_os = "macos"));
        let user_vst3 = roots
            .iter()
            .find(|r| r.format == "VST3" && r.scope == "user")
            .expect("a VST3 folder of the account");
        let expected = if cfg!(target_os = "macos") {
            home.join("Library/Audio/Plug-Ins/VST3")
        } else if cfg!(windows) {
            PathBuf::from(r"C:\Local")
                .join("Programs")
                .join("Common")
                .join("VST3")
        } else {
            home.join(".vst3")
        };
        assert_eq!(user_vst3.dir, expected);
        if cfg!(target_os = "macos") {
            assert!(roots
                .iter()
                .any(|r| r.dir.ends_with("Library/Audio/Plug-Ins/Components")));
        }
        if cfg!(windows) {
            assert!(roots.iter().all(|r| !r.dir.to_string_lossy().contains('/')));
        }
        let _ = fs::remove_dir_all(home);
    }
}
