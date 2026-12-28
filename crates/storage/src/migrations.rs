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

/// Configurations of switches and firewalls. Not a schema version of its own:
/// older versions of the app refuse a newer schema, but leave a table alone
/// that they do not know.
const DEVICE_CONFIGS: &str = r#"
CREATE TABLE IF NOT EXISTS device_configs (
    id TEXT PRIMARY KEY,
    node_id TEXT NOT NULL,
    taken_at INTEGER NOT NULL,
    meta BLOB NOT NULL,
    data BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_device_configs_node ON device_configs(node_id, taken_at);
"#;

/// What devices were doing and what they are, see `device_readings`. As above.
const DEVICE_READINGS: &str = r#"
CREATE TABLE IF NOT EXISTS device_checks (
    id TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    name BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS device_readings (
    set_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    phase INTEGER NOT NULL,
    taken_at INTEGER NOT NULL,
    meta BLOB NOT NULL,
    data BLOB NOT NULL,
    PRIMARY KEY (set_id, node_id, phase)
);
"#;

/// Deleted hosts and folders, see `deleted_nodes`. As above.
const DELETED_NODES: &str = r#"
CREATE TABLE IF NOT EXISTS deleted_nodes (
    id TEXT PRIMARY KEY,
    deleted_at INTEGER NOT NULL,
    data BLOB NOT NULL
);
"#;

/// Tables as they are, with encrypted values in them, see `cover`.
pub(crate) const COVERED_VERSION: i64 = SCHEMA_VERSION + 1;

/// Schema version of a vault whose hosts are plain text.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Apply all pending schema migrations transactionally.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current > COVERED_VERSION {
        return Err(StorageError::UnsupportedSchema(current));
    }

    for (idx, sql) in MIGRATIONS.iter().enumerate().skip(current.max(0) as usize) {
        let next_version = (idx + 1) as i64;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", next_version)?;
        tx.commit()?;
    }
    conn.execute_batch(DEVICE_CONFIGS)?;
    conn.execute_batch(DEVICE_READINGS)?;
    conn.execute_batch(DELETED_NODES)?;

    Ok(())
}
