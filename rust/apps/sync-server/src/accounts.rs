//! Accounts, invites and passwords.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use argon2::password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use rusqlite::{named_params, params, OptionalExtension, Transaction};
use tokio::sync::Semaphore;

use crate::db::{self, now_ms, DAY_MS};
use crate::secret::{new_secret, random, sha256, Hash};
use crate::settings::Settings;

const INVITE_MS: i64 = 7 * DAY_MS;
pub(crate) const MIN_PASSWORD_CHARS: usize = 12;
const MAX_NAME_CHARS: usize = 64;

/// The name as it is stored. Case does not matter when a person signs in.
pub(crate) fn plain_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn new_name(name: &str) -> Result<String> {
    let name = plain_name(name);
    let valid = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || !name.chars().all(valid) {
        bail!("A name has 1 to 64 letters, digits, dots, dashes or underscores.");
    }
    Ok(name)
}

/// A link that creates an account, or gives an account that exists a new way
/// to sign in.
pub struct Invite {
    pub link: String,
    pub name: String,
    pub account_exists: bool,
}

/// Makes an invite. It replaces an open one for the same name.
pub fn invite(settings: &Settings, name: &str) -> Result<Invite> {
    let name = new_name(name)?;
    let token = new_secret()?;
    let mut connection = db::open(&settings.data_dir)?;
    let account_exists = db::transact(&mut connection, |tx| -> Result<bool> {
        tx.execute(
            "INSERT OR REPLACE INTO invites (name, token_hash, expires_at) VALUES (?1, ?2, ?3)",
            params![name, sha256(token.as_bytes()), now_ms() + INVITE_MS],
        )?;
        Ok(account_exists(tx, &name)?)
    })?;
    Ok(Invite {
        link: format!("{}/invite/{token}", settings.issuer),
        name,
        account_exists,
    })
}

fn account_exists(tx: &Transaction<'_>, name: &str) -> rusqlite::Result<bool> {
    tx.prepare("SELECT 1 FROM accounts WHERE name = ?1")?
        .exists([name])
}

/// The name of an invite that still works, and whether the account exists.
pub(crate) fn find_invite(tx: &Transaction<'_>, token: &Hash) -> Result<Option<(String, bool)>> {
    let name = tx
        .query_row(
            "SELECT name FROM invites WHERE token_hash = ?1 AND expires_at > ?2",
            params![token, now_ms()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    name.map(|name| {
        let exists = account_exists(tx, &name)?;
        Ok((name, exists))
    })
    .transpose()
}

/// Who somebody is at the OpenID provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) issuer: String,
    pub(crate) subject: String,
}

/// How an account signs in. It has exactly one way.
pub(crate) enum Credential {
    Password(String),
    Provider(Identity),
}

pub(crate) enum Accepted {
    Yes,
    DeadInvite,
    IdentityInUse,
}

/// Uses up the invite.
pub(crate) fn accept_invite(
    tx: &Transaction<'_>,
    token: &Hash,
    credential: &Credential,
) -> Result<Accepted> {
    let Some((name, _)) = find_invite(tx, token)? else {
        return Ok(Accepted::DeadInvite);
    };
    let (password, identity) = match credential {
        Credential::Password(hash) => (Some(hash), None),
        Credential::Provider(identity) => (None, Some(identity)),
    };
    if let Some(identity) = identity {
        let owner = tx
            .query_row(
                "SELECT name FROM accounts WHERE issuer = ?1 AND subject = ?2",
                [&identity.issuer, &identity.subject],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if owner.is_some_and(|owner| owner != name) {
            return Ok(Accepted::IdentityInUse);
        }
    }
    tx.execute("DELETE FROM invites WHERE token_hash = ?1", [token])?;
    tx.execute(
        "INSERT INTO accounts (name, password, issuer, subject, created_at)
         VALUES (:name, :password, :issuer, :subject, :now)
         ON CONFLICT (name) DO UPDATE SET
             password = excluded.password, issuer = excluded.issuer, subject = excluded.subject",
        named_params! {
            ":name": name,
            ":password": password,
            ":issuer": identity.map(|identity| &identity.issuer),
            ":subject": identity.map(|identity| &identity.subject),
            ":now": now_ms(),
        },
    )?;
    Ok(Accepted::Yes)
}

/// The account of a provider identity. With open sign-up a new person gets one,
/// under a random name that the commands of the owner can use.
pub(crate) fn account_of(
    tx: &Transaction<'_>,
    identity: &Identity,
    open_sign_up: bool,
) -> Result<Option<i64>> {
    let found = tx
        .query_row(
            "SELECT id FROM accounts WHERE issuer = ?1 AND subject = ?2",
            [&identity.issuer, &identity.subject],
            |row| row.get(0),
        )
        .optional()?;
    if found.is_some() || !open_sign_up {
        return Ok(found);
    }
    let digits: String = random::<6>()?.iter().map(|b| format!("{b:02x}")).collect();
    tx.execute(
        "INSERT INTO accounts (name, issuer, subject, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            format!("account-{digits}"),
            identity.issuer,
            identity.subject,
            now_ms()
        ],
    )?;
    Ok(Some(tx.last_insert_rowid()))
}

pub(crate) fn account_name(tx: &Transaction<'_>, account: i64) -> Result<String> {
    let sql = "SELECT name FROM accounts WHERE id = ?1";
    Ok(tx.query_row(sql, [account], |row| row.get(0))?)
}

/// Hashes passwords, two at a time: each takes 19 MiB and most of a core.
pub(crate) struct Passwords {
    slots: Arc<Semaphore>,
    argon2: Argon2<'static>,
    /// Checked when the name is unknown, so that the answer takes as long.
    nobody: String,
}

/// Too many hashes wait already.
#[derive(Debug)]
pub(crate) struct Busy;

const MAX_WAIT: Duration = Duration::from_secs(10);

impl Passwords {
    pub(crate) fn new() -> Result<Self> {
        // The minimum of the OWASP password storage cheat sheet for argon2id.
        let params = Params::new(19 * 1024, 2, 1, None).map_err(|error| anyhow!("{error}"))?;
        let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        Ok(Self {
            slots: Arc::new(Semaphore::new(2)),
            nobody: hash(&argon2, &new_secret()?)?,
            argon2,
        })
    }

    async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Argon2<'static>) -> T + Send + 'static,
    ) -> Result<Result<T, Busy>> {
        let waiting = self.slots.clone().acquire_owned();
        let Ok(slot) = tokio::time::timeout(MAX_WAIT, waiting).await else {
            return Ok(Err(Busy));
        };
        let (slot, argon2) = (slot?, self.argon2.clone());
        // The slot goes with the work: it stays taken when the browser leaves.
        let done = tokio::task::spawn_blocking(move || {
            let value = work(&argon2);
            drop(slot);
            value
        });
        Ok(Ok(done.await?))
    }

    pub(crate) async fn hash(&self, password: String) -> Result<Result<String, Busy>> {
        match self.work(move |argon2| hash(argon2, &password)).await? {
            Ok(hash) => hash.map(Ok),
            Err(busy) => Ok(Err(busy)),
        }
    }

    /// `stored` is `None` when there is no such account.
    pub(crate) async fn check(
        &self,
        password: String,
        stored: Option<String>,
    ) -> Result<Result<bool, Busy>> {
        let known = stored.is_some();
        let stored = stored.unwrap_or_else(|| self.nobody.clone());
        self.work(move |argon2| {
            let matches = PasswordHash::new(&stored)
                .is_ok_and(|hash| argon2.verify_password(password.as_bytes(), &hash).is_ok());
            matches && known
        })
        .await
    }
}

fn hash(argon2: &Argon2<'_>, password: &str) -> Result<String> {
    let hash = argon2
        .hash_password(password.as_bytes())
        .map_err(|error| anyhow!("Cannot hash a password: {error}"))?;
    Ok(hash.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_simple_words() {
        assert_eq!(new_name(" Mira ").expect("name"), "mira");
        assert_eq!(new_name("søren.k-2").expect("name"), "søren.k-2");
        for name in ["", " ", "a b", "mira@example.com", "../x", &"a".repeat(65)] {
            assert!(new_name(name).is_err(), "{name}");
        }
    }

    #[tokio::test]
    async fn passwords_are_argon2id_with_the_owasp_parameters() {
        let passwords = Passwords::new().expect("passwords");
        let secret = || "correct horse battery".to_owned();
        let hash = passwords.hash(secret()).await.expect("work").expect("slot");
        assert!(
            hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{hash}"
        );
        let check = |password: String, stored| async {
            let result = passwords.check(password, stored).await;
            result.expect("work").expect("slot")
        };
        assert!(check(secret(), Some(hash.clone())).await);
        assert!(!check("wrong horse battery".to_owned(), Some(hash)).await);
        assert!(!check(secret(), None).await);
    }

    #[tokio::test]
    async fn at_most_two_passwords_are_hashed_at_the_same_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let passwords = Arc::new(Passwords::new().expect("passwords"));
        let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let (passwords, running, most) = (passwords.clone(), running.clone(), most.clone());
                tokio::spawn(async move {
                    let work = move |_: &Argon2<'static>| {
                        most.fetch_max(
                            running.fetch_add(1, Ordering::SeqCst) + 1,
                            Ordering::SeqCst,
                        );
                        std::thread::sleep(Duration::from_millis(20));
                        running.fetch_sub(1, Ordering::SeqCst);
                    };
                    passwords.work(work).await.expect("work").expect("slot");
                })
            })
            .collect();
        for task in tasks {
            task.await.expect("task");
        }
        assert_eq!(most.load(Ordering::SeqCst), 2);
    }
}
