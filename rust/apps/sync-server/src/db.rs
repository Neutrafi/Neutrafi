//! The one SQLite file. The server and the commands open it at the same time.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, ErrorCode, Transaction, TransactionBehavior};
use tokio::sync::Mutex;

const FILE: &str = "neutrafi-sync.db";
/// One entry for each schema version, oldest first.
const MIGRATIONS: &[&str] = &[include_str!("schema.sql")];

/// How long to wait for another program that uses the database.
const MAX_WAIT: Duration = Duration::from_secs(10);
/// How long a replaced version is kept.
const KEEP_VERSIONS_MS: i64 = 30 * DAY_MS;
/// A computer that was not seen for this long is signed out.
pub(crate) const UNUSED_COMPUTER_MS: i64 = 400 * DAY_MS;
pub(crate) const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Milliseconds since 1970 in UTC.
pub(crate) fn now_ms() -> i64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

/// SQLite takes one writer at a time anyway, so one connection is enough. The
/// async lock lets requests wait for it without holding a thread.
#[derive(Clone)]
pub(crate) struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub(crate) fn open(data_dir: &Path) -> Result<Self> {
        Ok(Self(Arc::new(Mutex::new(open(data_dir)?))))
    }

    /// Runs `work` in one write transaction off the async threads. An error
    /// takes back everything that `work` did.
    pub(crate) async fn run<T, E>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + From<anyhow::Error> + Send + 'static,
    {
        let mut connection = self.0.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || transact(&mut connection, work))
            .await
            .map_err(|error| E::from(anyhow::Error::new(error)))?
    }
}

/// Every transaction takes the write lock at its start. Two that read first and
/// write later could otherwise both see the old state.
pub(crate) fn transact<T, E: From<rusqlite::Error>>(
    connection: &mut Connection,
    work: impl FnOnce(&Transaction<'_>) -> Result<T, E>,
) -> Result<T, E> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = work(&transaction)?;
    transaction.commit()?;
    Ok(value)
}

/// The database in `data_dir`. Creates both if they are missing.
pub(crate) fn open(data_dir: &Path) -> Result<Connection> {
    let path = data_dir.join(FILE);
    create(data_dir, &path)
        .with_context(|| format!("Cannot write to the data folder {}", data_dir.display()))?;
    let mut connection = Connection::open(&path)
        .with_context(|| format!("Cannot open the database {}", path.display()))?;
    connection.busy_timeout(MAX_WAIT)?;
    use_wal(&connection)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    transact(&mut connection, migrate)?;
    Ok(connection)
}

/// SQLite does not wait for `busy_timeout` here when another program makes the
/// same new database at this moment, so this waits instead.
fn use_wal(connection: &Connection) -> Result<()> {
    let started = Instant::now();
    loop {
        match connection.pragma_update(None, "journal_mode", "WAL") {
            Err(error) if is_busy(&error) && started.elapsed() < MAX_WAIT => {
                std::thread::sleep(Duration::from_millis(10));
            }
            done => return Ok(done?),
        }
    }
}

fn is_busy(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}

/// The database in `data_dir`, for commands that must not start an empty one
/// after a typing mistake in the folder name.
pub(crate) fn open_existing(data_dir: &Path) -> Result<Connection> {
    if !data_dir.join(FILE).is_file() {
        bail!(
            "There is no Neutrafi Sync database in {}. Check DATA_DIR.",
            data_dir.display()
        );
    }
    open(data_dir)
}

/// The files hold password hashes, so only their owner may read them. SQLite
/// gives its `-wal` and `-shm` files the permissions of the database.
fn create(data_dir: &Path, path: &PathBuf) -> std::io::Result<()> {
    fs::create_dir_all(data_dir)?;
    private(OpenOptions::new().append(true).create(true))
        .open(path)
        .map(drop)
}

pub(crate) fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

fn migrate(transaction: &Transaction<'_>) -> Result<()> {
    let version: usize =
        transaction.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))? as usize;
    let Some(missing) = MIGRATIONS.get(version..) else {
        bail!("A newer neutrafi-sync wrote this database. Update this program to use it.");
    };
    for migration in missing {
        transaction.execute_batch(migration)?;
    }
    transaction.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
    Ok(())
}

/// Removes what is too old to be of use.
pub(crate) fn clean_up(transaction: &Transaction<'_>, now: i64) -> rusqlite::Result<()> {
    transaction.execute(
        "DELETE FROM versions WHERE replaced_at < ?1",
        [now - KEEP_VERSIONS_MS],
    )?;
    transaction.execute(
        "DELETE FROM devices WHERE last_seen_at < ?1",
        [now - UNUSED_COMPUTER_MS],
    )?;
    transaction.execute("DELETE FROM joins WHERE expires_at <= ?1", params![now])?;
    transaction.execute("DELETE FROM invites WHERE expires_at <= ?1", params![now])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_database_has_the_newest_schema_and_opens_again() {
        let dir = tempfile::tempdir().expect("dir");
        for _ in 0..2 {
            let connection = open(dir.path()).expect("open");
            let version: usize = connection
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .expect("version");
            assert_eq!(version, MIGRATIONS.len());
        }
    }

    #[test]
    fn the_server_and_a_command_can_make_the_database_at_the_same_moment() {
        for _ in 0..50 {
            let dir = tempfile::tempdir().expect("dir");
            let start = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        start.wait();
                        open(dir.path()).expect("open");
                    });
                }
            });
        }
    }

    #[test]
    fn a_database_of_a_newer_program_is_left_alone() {
        let dir = tempfile::tempdir().expect("dir");
        let connection = open(dir.path()).expect("open");
        connection
            .pragma_update(None, "user_version", MIGRATIONS.len() as u32 + 1)
            .expect("version");
        drop(connection);
        let error = open(dir.path()).expect_err("refused").to_string();
        assert!(error.contains("Update this program"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("dir");
        let connection = open(dir.path()).expect("open");
        for name in ["neutrafi-sync.db", "neutrafi-sync.db-wal"] {
            let mode = fs::metadata(dir.path().join(name))
                .expect("file")
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{name} has mode {mode:o}");
        }
        drop(connection);
    }
}
