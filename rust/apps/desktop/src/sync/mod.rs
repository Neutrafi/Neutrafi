//! Neutrafi Sync and the backup file, `docs/protocol/SYNC.md`.

pub(crate) mod backup;
// The sync itself, with its commands, uses the rest of this module.
#[allow(dead_code, unused_imports)]
pub(crate) mod store;
