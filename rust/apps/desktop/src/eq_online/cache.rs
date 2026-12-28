//! Index and file cache in the app cache folder. Each entry is one file,
//! named by the SHA-256 of its key, so no key can escape the folder.
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How long a fresh copy is used before the source is asked again.
pub const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.root
            .join(format!("{}.txt", nf_headphone::sha256_hex(key.as_bytes())))
    }

    /// The saved text for `key` and when it was saved.
    pub fn read(&self, key: &str) -> Option<(String, SystemTime)> {
        let path = self.path(key);
        let saved_at = fs::metadata(&path).ok()?.modified().ok()?;
        Some((fs::read_to_string(path).ok()?, saved_at))
    }

    pub fn write(&self, key: &str, text: &str) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::write(self.path(key), text)
    }
}
