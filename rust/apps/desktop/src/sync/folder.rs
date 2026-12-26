//! What sync keeps on this computer: the sign-in, the key, and what it knows of
//! the account. One folder that only this user can read, like the keys of Remote.

use super::notices::Notice;
use nf_sync::engine::SyncState;
use nf_sync::keys::Seed;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ACCOUNT: &str = "account.json";
const STATE: &str = "state.json";
const PAGE: &str = "page.json";

/// The sign-in and the key. It has no `Debug`, because it holds both secrets.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Account {
    pub(super) address: String,
    pub(super) server_name: String,
    pub(super) token: String,
    /// Names this sign-in on the server.
    pub(super) device_id: String,
    /// The key of the account as a recovery key.
    pub(super) seed: Option<String>,
    /// The key of a new start that the server has not confirmed yet. It is saved
    /// first: if the answer is lost, the account may have this key already.
    pub(super) next_seed: Option<String>,
    /// The account has another key, and the person knows it.
    pub(super) locked: bool,
    pub(super) recovery_key_saved: bool,
}

/// What the page shows and the engine does not know.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Page {
    pub(super) synced_at_ms: Option<u64>,
    /// What the server said last, for a start without a connection.
    pub(super) account: Option<nf_sync::wire::Account>,
    pub(super) devices: Vec<nf_sync::wire::Device>,
    pub(super) notices: Vec<Notice>,
    /// The outputs that were here before, so that only a new one gets an offer.
    /// Not there before the first look.
    pub(super) outputs: Option<BTreeSet<String>>,
}

#[derive(Clone)]
pub(super) struct Folder(PathBuf);

impl Folder {
    pub(super) fn new(data_dir: &Path) -> Self {
        Self(data_dir.join("sync"))
    }

    pub(super) fn account(&self) -> Option<Account> {
        self.read(ACCOUNT)
    }

    pub(super) fn save_account(&self, account: &Account) -> io::Result<()> {
        self.write(ACCOUNT, account)
    }

    pub(super) fn state(&self) -> Option<SyncState> {
        self.read(STATE)
    }

    pub(super) fn save_state(&self, state: &SyncState) -> io::Result<()> {
        self.write(STATE, state)
    }

    pub(super) fn page(&self) -> Page {
        self.read(PAGE).unwrap_or_default()
    }

    pub(super) fn save_page(&self, page: &Page) -> io::Result<()> {
        self.write(PAGE, page)
    }

    pub(super) fn forget_account(&self) -> io::Result<()> {
        // The sign-in goes first: without it, nothing uses the rest.
        for name in [ACCOUNT, STATE, PAGE] {
            match fs::remove_file(self.0.join(name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let path = self.0.join(name);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("sync cannot read {name}: {error}");
                }
                return None;
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(value) => Some(value),
            Err(error) => {
                // Its text could quote the file, so only say where it is damaged.
                let (line, column) = (error.line(), error.column());
                tracing::warn!("sync cannot use {name}: damaged at {line}:{column}");
                // Kept, because it may hold the only copy of the key.
                let _ = fs::rename(&path, path.with_extension("json.bad"));
                None
            }
        }
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        self.create()?;
        write_private(&self.0.join(name), &serde_json::to_vec(value)?)
    }

    fn create(&self) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
}

/// Replace a file in one step with one that only this user can read.
pub(super) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    // One that is left from a crash, or a link that somebody put there.
    let _ = fs::remove_file(&temporary);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        crate::config::rename_replace(&temporary, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

impl Account {
    pub(super) fn seed(&self) -> Option<Seed> {
        read_seed(self.seed.as_deref())
    }

    pub(super) fn next_seed(&self) -> Option<Seed> {
        read_seed(self.next_seed.as_deref())
    }
}

fn read_seed(text: Option<&str>) -> Option<Seed> {
    text.and_then(|text| Seed::from_recovery_key(text).ok())
}
