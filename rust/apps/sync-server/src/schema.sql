-- Version 1. Never edit a released version: add the next one to `MIGRATIONS`.
CREATE TABLE accounts (
    -- Never used again: a sign-in that waits in memory names the account by it.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    -- An argon2id PHC string, or the identity at the OpenID provider.
    password TEXT,
    issuer TEXT,
    subject TEXT,
    key_id TEXT,
    created_at INTEGER NOT NULL,
    UNIQUE (issuer, subject),
    CHECK ((password IS NULL) = (subject IS NOT NULL)),
    CHECK ((issuer IS NULL) = (subject IS NULL))
);

CREATE TABLE invites (
    name TEXT PRIMARY KEY,
    token_hash BLOB NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL
);

CREATE TABLE devices (
    id TEXT PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    token_hash BLOB NOT NULL UNIQUE,
    -- The authorization code that the token came from. If it is used again,
    -- somebody else has it as well, and the token ends.
    code_hash BLOB UNIQUE,
    signed_in_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL
);
CREATE INDEX devices_of_account ON devices (account_id);

CREATE TABLE documents (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    version INTEGER NOT NULL,
    saved_at INTEGER NOT NULL,
    envelope BLOB NOT NULL,
    PRIMARY KEY (account_id, id)
);

CREATE TABLE versions (
    account_id INTEGER NOT NULL,
    id TEXT NOT NULL,
    version INTEGER NOT NULL,
    saved_at INTEGER NOT NULL,
    replaced_at INTEGER NOT NULL,
    envelope BLOB NOT NULL,
    PRIMARY KEY (account_id, id, version),
    FOREIGN KEY (account_id, id) REFERENCES documents (account_id, id) ON DELETE CASCADE
);

CREATE TABLE joins (
    id TEXT PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    device_id TEXT NOT NULL UNIQUE REFERENCES devices (id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    request TEXT NOT NULL,
    answer TEXT,
    reveal TEXT,
    granted TEXT
);
CREATE INDEX joins_of_account ON joins (account_id);
