//! Versioned SQLite schema migrations tracked via `PRAGMA user_version`.

use rusqlite::Connection;

use crate::error::{Result, StorageError};

const V1: &str = r#"
CREATE TABLE vault_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    kdf_params TEXT NOT NULL,
    key_verifier BLOB NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE tree_defaults (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    data TEXT NOT NULL
);

CREATE TABLE nodes (
    id TEXT PRIMARY KEY,
    parent_id TEXT REFERENCES nodes(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('folder', 'connection')),
    data TEXT NOT NULL
);

CREATE INDEX idx_nodes_parent ON nodes(parent_id, position);

CREATE TABLE credentials (
    id TEXT PRIMARY KEY,
    secret BLOB NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE snippets (
    id TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    data TEXT NOT NULL
);
"#;

const V2: &str = r#"
CREATE TABLE known_hosts (
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (host, port)
);
"#;

const V3: &str = r#"
CREATE TABLE app_kv (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

const V4: &str = r#"
ALTER TABLE nodes ADD COLUMN icon TEXT;
"#;

const V5: &str = r#"
ALTER TABLE nodes ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0;
CREATE TABLE recent_connections (
    node_id TEXT PRIMARY KEY,
    connected_at INTEGER NOT NULL
);
"#;

const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5];

/// Latest schema version supported by this build.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Apply all pending schema migrations transactionally.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchema(current));
    }

    for (idx, sql) in MIGRATIONS.iter().enumerate().skip(current.max(0) as usize) {
        let next_version = (idx + 1) as i64;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", next_version)?;
        tx.commit()?;
    }

    Ok(())
}
