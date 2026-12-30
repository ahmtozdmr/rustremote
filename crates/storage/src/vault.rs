//! SQLite-backed vault storing the connection tree, encrypted credentials, and commands.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use rustremote_core::command::OldSnippet;
use rustremote_core::config_search::AuditRules;
use rustremote_core::settings::{CredentialRef, Settings};
use rustremote_core::tags::tag_key;
use rustremote_core::{
    AppSettings, ConfigTemplate, DeviceLogin, DomainCredential, ExternalTool, FolderBookmark,
    SmartFolder, Tunnel, Workspace,
};
use rustremote_core::{CommandGroup, CommandLibrary, SavedCommand};
use rustremote_core::{Connection as ConnData, ConnectionTree, Folder, Node, NodeId, NodeKind};
use rustremote_crypto::cipher::{decrypt_secret, encrypt_secret};
use rustremote_crypto::{
    create_key_verifier, create_sealed_verifier, derive_master_key, is_sealed_verifier, verify_key,
    KdfParams, MasterKey, SecretString,
};
use rustremote_crypto::{decrypt, encrypt};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cover::{self, Cover, KnownHost, Stored};
use crate::error::{Result, StorageError};
use crate::hello::HELLO_KV;
use crate::locked_key::LockedKey;
use crate::migrations::migrate;
use crate::seal::{self, Change, Part};
use crate::stored;

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct FolderData {
    settings: Settings,
    expanded: bool,
}

/// Entries kept in the recent-connections list.
pub const MAX_RECENT: usize = 10;
/// `app_kv` flag: `"1"` when the vault opens without a master password.
const PASSWORDLESS_FLAG: &str = "vault.passwordless";

/// `app_kv` key of the domain login list (names and users, never passwords).
pub(crate) const DOMAIN_CREDENTIALS_KV: &str = "domain_credentials";

/// `app_kv` key of the tags by node id. They are not a column of `nodes`: this
/// needs no new schema version, and a version that knows no tags leaves them
/// alone when it saves the tree.
pub(crate) const NODE_TAGS_KV: &str = "node_tags";

/// `app_kv` key of the smart folders.
pub(crate) const SMART_FOLDERS_KV: &str = "smart_folders";
/// `app_kv` key of the workspaces.
pub(crate) const WORKSPACES_KV: &str = "workspaces";
/// Bookmarks of folders on servers.
pub(crate) const BOOKMARKS_KV: &str = "folder_bookmarks";

/// `app_kv` key of the links between hosts and the virtual machines they were
/// imported from. The name is that of the first system.
pub const MACHINE_LINKS_KV: &str = "proxmox_links";

/// Prefix of the credentials that belong to one host or folder.
pub const OWN_CREDENTIAL_PREFIX: &str = "conn:";

/// Credential holding the password of a domain login.
pub(crate) fn domain_credential_ref(id: Uuid) -> CredentialRef {
    CredentialRef(format!("domain:{id}"))
}

/// Credential prefix of the encrypted entries of the device password list.
/// The whole entry is encrypted, not only its password: which users exist on
/// which device is nobody's business either.
const DEVICE_ENTRY_PREFIX: &str = "device-entry:";

/// Credential prefix of the encrypted commands of the command vault. A command
/// can contain addresses, names or even a password.
const COMMAND_PREFIX: &str = "command:";

/// Credential holding the private keys of this person for their teams. Like
/// device passwords they are not kept in a vault without a master password.
pub const TEAM_IDENTITY: &str = "team-identity";

/// Credential holding a command.
fn command_ref(id: Uuid) -> CredentialRef {
    CredentialRef(format!("{COMMAND_PREFIX}{id}"))
}

/// Credential holding the words of all command groups.
fn command_groups_ref() -> CredentialRef {
    CredentialRef("command-groups".into())
}

/// Credential holding the rules for configurations.
fn audit_rules_ref() -> CredentialRef {
    CredentialRef("audit-rules".into())
}

/// Credential holding the external tools. Encrypted, so that nobody without the
/// vault can put another program behind an entry of the menu.
fn external_tools_ref() -> CredentialRef {
    CredentialRef("external-tools".into())
}

/// Credential holding the port forwardings. Encrypted like the tools: nobody
/// without the vault can lead one to another address.
fn tunnels_ref() -> CredentialRef {
    CredentialRef("tunnels".into())
}

/// Credential holding the templates of device configurations; they may contain
/// secrets such as SNMP communities.
fn config_templates_ref() -> CredentialRef {
    CredentialRef("config-templates".into())
}

/// Credential holding an entry (address, purpose, user) of the device list.
fn device_entry_ref(id: Uuid) -> CredentialRef {
    CredentialRef(format!("{DEVICE_ENTRY_PREFIX}{id}"))
}

/// Credential holding the password of an entry of the device list.
fn device_password_ref(id: Uuid) -> CredentialRef {
    CredentialRef(format!("device:{id}"))
}

/// Fixed secret used as the master password in passwordless mode. Existing
/// passwordless vaults were keyed with it, so the text must never change.
fn passwordless_secret() -> SecretString {
    SecretString::new("rustremote-passwordless-mode")
}

fn is_passwordless_secret(password: &SecretString) -> bool {
    password.expose() == passwordless_secret().expose()
}

fn new_verifier(key: &MasterKey, sealed: bool) -> Result<Vec<u8>> {
    Ok(if sealed {
        create_sealed_verifier(key)?
    } else {
        create_key_verifier(key)?
    })
}

/// Persistent SQLite repository with an optional unlocked [`MasterKey`].
///
/// Credential secret blobs, the whole device password list and the device
/// configurations are encrypted at rest. So are names, hosts and settings of the
/// tree (`cover`), except in a vault without a master password and in one of a
/// version up to 0.3.5 until [`Vault::encrypt_hosts`]. A seal ([`crate::seal`])
/// shows whether somebody without the master password changed them.
pub struct Vault {
    pub(crate) conn: Connection,
    key: Option<LockedKey>,
    /// The key was right, but the seal does not fit: the vault stays locked until
    /// somebody has seen what changed.
    waiting: Option<(LockedKey, Vec<Change>)>,
    /// The master password was typed since the app was started.
    pub(crate) password_typed: bool,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault")
            .field("unlocked", &self.key.is_some())
            .finish()
    }
}

impl Vault {
    fn locked(conn: Connection) -> Self {
        Self {
            conn,
            key: None,
            waiting: None,
            password_typed: false,
        }
    }

    /// Open (or create) a file-backed vault database with WAL mode and run migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        // Deleted and replaced secrets are overwritten, not only marked free.
        conn.pragma_update(None, "secure_delete", "ON")?;
        migrate(&mut conn)?;
        Ok(Self::locked(conn))
    }

    /// Open an isolated in-memory vault database (primarily for tests).
    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&mut conn)?;
        Ok(Self::locked(conn))
    }

    /// Returns `true` if a master password / verifier has been initialized.
    pub fn is_initialized(&self) -> Result<bool> {
        let exists: Option<i64> = self
            .conn
            .query_row("SELECT id FROM vault_meta WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(exists.is_some())
    }

    /// Initialize the vault with a new random Argon2id salt and default RFC 9106 costs.
    pub fn initialize(&mut self, password: &SecretString) -> Result<()> {
        self.initialize_with_params(password, KdfParams::generate())
    }

    /// Initialize the vault with explicit Argon2id parameters (useful for fast tests).
    pub fn initialize_with_params(
        &mut self,
        password: &SecretString,
        params: KdfParams,
    ) -> Result<()> {
        if self.is_initialized()? {
            return Err(StorageError::AlreadyInitialized);
        }

        let key = derive_master_key(password, &params)?;
        let sealed = !is_passwordless_secret(password);
        let verifier = new_verifier(&key, sealed)?;
        let params_json = serde_json::to_string(&params)?;
        let created_at = unix_timestamp_secs();

        // Undone when dropped before the commit.
        let tx = self.conn.unchecked_transaction()?;
        self.conn.execute(
            "INSERT INTO vault_meta (id, kdf_params, key_verifier, created_at) VALUES (1, ?1, ?2, ?3)",
            params![params_json, verifier, created_at],
        )?;
        if sealed {
            self.write_covered(&key, true)?;
        }
        self.mark_passwordless(!sealed)?;
        tx.commit()?;
        self.key = Some(LockedKey::new(key));
        self.password_typed = true;
        Ok(())
    }

    /// The master key, if `password` is the master password.
    pub fn check_password(&self, password: &SecretString) -> Result<MasterKey> {
        let (params_json, verifier) = self.load_meta()?.ok_or(StorageError::NotInitialized)?;
        let params: KdfParams = serde_json::from_str(&params_json)?;
        let key = derive_master_key(password, &params)?;
        if !verify_key(&key, &verifier) {
            return Err(StorageError::WrongPassword);
        }
        Ok(key)
    }

    /// Unlock the vault by deriving the master key from `password`. It stays
    /// locked, without an error, while there are [`Vault::changes`].
    pub fn unlock(&mut self, password: &SecretString) -> Result<()> {
        let key = match self.check_password(password) {
            // Versions up to 0.3.5 could be cut off between taking the password
            // off and noting it. Then no password opens the vault, but anyone can.
            Err(StorageError::WrongPassword)
                if !is_passwordless_secret(password)
                    && !self.is_passwordless()?
                    && self.check_password(&passwordless_secret()).is_ok() =>
            {
                tracing::warn!("vault: it has no password any more, noted now");
                self.mark_passwordless(true)?;
                return self.unlock(&passwordless_secret());
            }
            key => key?,
        };
        self.hello_password_typed(&key);
        self.password_typed = true;
        if is_passwordless_secret(password) {
            // Everybody has this key, so a seal would prove nothing.
            seal::remove(&self.conn)?;
            self.admit(key, Vec::new());
            return Ok(());
        }
        self.check_seal(key)
    }

    /// Unlock the vault directly using a cached [`MasterKey`] (e.g. from OS Keyring).
    pub fn unlock_with_key(&mut self, key: MasterKey) -> Result<()> {
        let (_, verifier) = self.load_meta()?.ok_or(StorageError::NotInitialized)?;
        if !verify_key(&key, &verifier) {
            return Err(StorageError::WrongPassword);
        }
        self.check_seal(key)
    }

    /// Open with `key`, or wait for somebody to look at the changes.
    fn check_seal(&mut self, key: MasterKey) -> Result<()> {
        let changes = self.seal_changes(&key)?;
        let (_, verifier) = self.load_meta()?.ok_or(StorageError::NotInitialized)?;
        if changes.is_empty() && !is_sealed_verifier(&key, &verifier) {
            // The first time with this version, or back from an older one.
            if let Err(err) = self.seal_all(&key) {
                tracing::warn!("vault: not sealed: {err}");
            }
        }
        if changes.is_empty() && cover::is_mixed(&self.conn)? {
            // Somebody took off the mark, so that new hosts would be written plain.
            self.atomically(|| self.write_covered(&key, true))?;
        }
        self.admit(key, changes);
        Ok(())
    }

    fn admit(&mut self, key: MasterKey, changes: Vec<Change>) {
        let key = LockedKey::new(key);
        if changes.is_empty() {
            self.waiting = None;
            self.key = Some(key);
            // Nobody is kept from the vault because of it.
            if let Err(err) = self.purge_deleted(unix_timestamp_secs()) {
                tracing::warn!("vault: old deleted hosts are still there: {err}");
            }
        } else {
            tracing::warn!(changes = changes.len(), "vault: the seal does not fit");
            self.key = None;
            self.waiting = Some((key, changes));
        }
    }

    fn seal_changes(&self, key: &MasterKey) -> Result<Vec<Change>> {
        let (_, verifier) = self.load_meta()?.ok_or(StorageError::NotInitialized)?;
        seal::changes(&self.conn, key, is_sealed_verifier(key, &verifier))
    }

    /// Write hosts and everything like them again, encrypted or not, and seal it.
    pub(crate) fn write_covered(&self, key: &MasterKey, on: bool) -> Result<()> {
        let now = Cover::of(&self.conn, Some(key))?;
        cover::rewrite(&self.conn, now, Cover::new(on, Some(key)))?;
        seal::write_all(&self.conn, key)
    }

    /// Whether names, addresses and settings of hosts are encrypted in the file.
    /// Works while locked.
    pub fn hosts_encrypted(&self) -> Result<bool> {
        cover::is_on(&self.conn)
    }

    /// Encrypt names, addresses and settings of hosts, trusted server keys, domain
    /// logins and tags in a vault of a version up to 0.3.5. All or nothing. Older
    /// versions of the app cannot open the vault any more.
    pub fn encrypt_hosts(&mut self) -> Result<()> {
        if self.is_passwordless()? {
            return Err(StorageError::MasterPasswordRequired);
        }
        let key = self.key()?;
        if self.hosts_encrypted()? {
            return Ok(());
        }
        self.atomically(|| self.write_covered(key, true))?;
        self.forget_old_pages();
        Ok(())
    }

    /// Plain text or copies made with an old key may be left in free pages and in
    /// the write-ahead log. What matters is done already, so a failure here is no
    /// error.
    fn forget_old_pages(&self) {
        let done = self
            .conn
            .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        if let Err(err) = done {
            tracing::warn!("vault: old pages not cleared: {err}");
        }
    }

    fn cover(&self) -> Result<Cover<'_>> {
        Cover::of(&self.conn, self.key.as_deref())
    }

    /// An app value that names hosts, people or addresses, see [`Vault::get_value`].
    /// Encrypted together with the hosts; then it needs an unlocked vault. `name`
    /// must be one the vault knows as private.
    pub fn private_value(&self, name: &str) -> Result<Option<String>> {
        debug_assert!(cover::PRIVATE_KV.contains(&name));
        self.cover()?.private_value(&self.conn, name)
    }

    /// Store a [`Vault::private_value`].
    pub fn set_private_value(&self, name: &str, value: &str) -> Result<()> {
        debug_assert!(cover::PRIVATE_KV.contains(&name));
        self.cover()?.set_private_value(&self.conn, name, value)
    }

    /// Seal everything as it is now, and say so in the verifier.
    fn seal_all(&self, key: &MasterKey) -> Result<()> {
        self.atomically(|| {
            seal::write_all(&self.conn, key)?;
            self.conn.execute(
                "UPDATE vault_meta SET key_verifier = ?1 WHERE id = 1",
                params![create_sealed_verifier(key)?],
            )?;
            Ok(())
        })
    }

    /// What somebody without the key changed in the plain parts of the file since
    /// this app wrote them. The key was right, but the vault is still locked;
    /// [`Vault::accept_changes`] opens it, [`Vault::lock`] forgets the key.
    pub fn changes(&self) -> &[Change] {
        self.waiting.as_ref().map_or(&[], |(_, changes)| changes)
    }

    /// Seal everything as it is now and open the vault.
    pub fn accept_changes(&mut self) -> Result<()> {
        let (key, changes) = self.waiting.take().ok_or(StorageError::Locked)?;
        let sealed = self.atomically(|| {
            // Replaces what cannot be read.
            let on = cover::is_on(&self.conn)? || cover::is_mixed(&self.conn)?;
            self.write_covered(&key, on)?;
            self.seal_all(&key)
        });
        if let Err(err) = sealed {
            self.waiting = Some((key, changes));
            return Err(err);
        }
        self.key = Some(key);
        Ok(())
    }

    /// Seal `part` again after a change, in the transaction of that change. In a
    /// sealed vault this needs the key.
    fn reseal(&self, part: Part) -> Result<()> {
        if !seal::exists(&self.conn)? {
            return Ok(());
        }
        seal::write(&self.conn, self.key()?, part)
    }

    /// [`Self::reseal`] for the entries whose name starts with `touched`.
    fn reseal_only(&self, part: Part, touched: &str) -> Result<()> {
        if !seal::exists(&self.conn)? {
            return Ok(());
        }
        seal::update(&self.conn, self.key()?, part, touched)
    }

    /// Do all of it or nothing, also inside a transaction that is open already.
    pub(crate) fn atomically<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return work();
        }
        // Undone when dropped before the commit.
        let tx = self.conn.unchecked_transaction()?;
        let done = work()?;
        tx.commit()?;
        Ok(done)
    }

    /// Change the master password: verify `old`, derive a new key with a fresh
    /// salt and re-encrypt every stored credential in one transaction.
    pub fn change_password(&mut self, old: &SecretString, new: &SecretString) -> Result<()> {
        self.change_password_with_params(old, new, KdfParams::generate())
    }

    /// [`Vault::change_password`] with explicit Argon2id parameters (fast tests).
    pub fn change_password_with_params(
        &mut self,
        old: &SecretString,
        new: &SecretString,
        params: KdfParams,
    ) -> Result<()> {
        let old_key = self.check_password(old)?;
        self.rekey(&old_key, new, params)
    }

    /// Re-encrypt every credential from `old_key` to a key derived from
    /// `new` and store the new verifier. The recovery key and Windows
    /// Hello end with the old key.
    fn rekey(&mut self, old_key: &MasterKey, new: &SecretString, params: KdfParams) -> Result<()> {
        // An open vault was checked when it was opened.
        let changes = match self.key {
            Some(_) => Vec::new(),
            None => self.seal_changes(old_key)?,
        };
        let sealed = !is_passwordless_secret(new);
        // A plain vault of an older version stays one until somebody has agreed.
        let covered = sealed && (self.hosts_encrypted()? || self.is_passwordless()?);
        let new_key = derive_master_key(new, &params)?;
        let new_verifier = new_verifier(&new_key, sealed)?;
        let new_params_json = serde_json::to_string(&params)?;

        // Undone when dropped before the commit.
        let tx = self.conn.unchecked_transaction()?;
        let rows: Vec<(String, Vec<u8>)> = {
            let mut stmt = tx.prepare("SELECT id, secret FROM credentials")?;
            let mapped = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            mapped.collect::<std::result::Result<_, _>>()?
        };
        for (id, blob) in rows {
            let aad = credential_aad(&id);
            let secret = match decrypt_secret(old_key, &blob, &aad) {
                Ok(secret) => secret,
                // A broken seal is one of the changes; the new password must not
                // fail because of it.
                Err(_) if seal::is_seal(&id) => {
                    tx.execute("DELETE FROM credentials WHERE id = ?1", params![id])?;
                    continue;
                }
                Err(err) => return Err(err.into()),
            };
            let reblob = encrypt_secret(&new_key, &secret, &aad)?;
            tx.execute(
                "UPDATE credentials SET secret = ?1 WHERE id = ?2",
                params![reblob, id],
            )?;
        }
        crate::device_configs::change_key(&tx, &new_key)?;
        crate::device_readings::change_key(&tx, &new_key)?;
        crate::deleted_nodes::change_key(&tx, &new_key)?;
        let now = Cover::of(&tx, Some(old_key))?;
        cover::rewrite(&tx, now, Cover::new(covered, Some(&new_key)))?;
        if !sealed {
            seal::remove(&tx)?;
        } else if changes.is_empty() {
            seal::write_all(&tx, &new_key)?;
        }
        tx.execute(
            "UPDATE vault_meta SET kdf_params = ?1, key_verifier = ?2 WHERE id = 1",
            params![new_params_json, new_verifier],
        )?;
        self.mark_passwordless(!sealed)?;
        // Turned on again by hand: a new password may be there because somebody
        // knows the PIN of Windows.
        tx.execute("DELETE FROM app_kv WHERE key = ?1", params![HELLO_KV])?;
        // An old copy of this file and the old password give the recovery key
        // away, so it must not open what is stored from now on.
        tx.execute("DELETE FROM app_kv WHERE key = ?1", params![RECOVERY_KV])?;
        tx.commit()?;
        self.admit(new_key, changes);
        self.password_typed = true;
        // The old key is well known when it was the passwordless one.
        self.forget_old_pages();
        Ok(())
    }

    /// A recovery key has been generated for this vault (works while locked).
    pub fn has_recovery_key(&self) -> Result<bool> {
        Ok(self.get_value(RECOVERY_KV)?.is_some())
    }

    /// The recovery key comes from a version up to 0.3.4, where it outlived a
    /// change of the master password: an old copy of the vault may give it away.
    pub fn recovery_key_is_old(&self) -> Result<bool> {
        Ok(self
            .load_recovery()?
            .is_some_and(|record| !record.one_password))
    }

    /// Generate (or replace) the one-time recovery key. Requires an unlocked
    /// vault. The returned code (24 characters, grouped by 4) is shown once;
    /// only an Argon2id-derived key wrapping the master key is stored. Refused
    /// without a master password: there is nothing to forget, and anyone with the
    /// file could read the key.
    pub fn create_recovery_key(&mut self) -> Result<SecretString> {
        self.create_recovery_key_with_params(KdfParams::generate())
    }

    /// [`Vault::create_recovery_key`] with explicit Argon2id parameters (fast tests).
    pub fn create_recovery_key_with_params(&mut self, params: KdfParams) -> Result<SecretString> {
        if self.is_passwordless()? {
            return Err(StorageError::MasterPasswordRequired);
        }
        let master = self.key()?;
        let code = generate_recovery_code();
        let rkey = derive_master_key(&normalize_recovery_code(code.expose()), &params)?;
        let record = RecoveryRecord {
            params,
            wrapped_master: encrypt(&rkey, master.as_bytes(), RECOVERY_AAD)?,
            wrapped_recovery: encrypt(master, rkey.as_bytes(), RECOVERY_AAD)?,
            one_password: true,
        };
        self.set_value(RECOVERY_KV, &serde_json::to_string(&record)?)?;
        Ok(code)
    }

    /// Unlock with a recovery key and set a new master password.
    pub fn recover_with_key(&mut self, code: &SecretString, new: &SecretString) -> Result<()> {
        self.recover_with_key_params(code, new, KdfParams::generate())
    }

    /// [`Vault::recover_with_key`] with explicit Argon2id parameters (fast tests).
    pub fn recover_with_key_params(
        &mut self,
        code: &SecretString,
        new: &SecretString,
        params: KdfParams,
    ) -> Result<()> {
        let record = self.load_recovery()?.ok_or(StorageError::WrongPassword)?;
        let (_, verifier) = self.load_meta()?.ok_or(StorageError::NotInitialized)?;
        let rkey = derive_master_key(&normalize_recovery_code(code.expose()), &record.params)?;
        let master = match decrypt(&rkey, &record.wrapped_master, RECOVERY_AAD) {
            Ok(bytes) => MasterKey::from_slice(&bytes)?,
            Err(_) => return Err(StorageError::WrongPassword),
        };
        if !verify_key(&master, &verifier) {
            return Err(StorageError::WrongPassword);
        }
        self.rekey(&master, new, params)
    }

    /// Create a new vault that opens without a master password (first run
    /// "continue without a password"). A password can be set later.
    pub fn initialize_passwordless(&mut self) -> Result<()> {
        self.initialize_passwordless_with_params(KdfParams::generate())
    }

    /// [`Self::initialize_passwordless`] with explicit KDF parameters (tests).
    pub fn initialize_passwordless_with_params(&mut self, params: KdfParams) -> Result<()> {
        self.initialize_with_params(&passwordless_secret(), params)
    }

    /// Whether the vault is in passwordless mode (opens without asking).
    pub fn is_passwordless(&self) -> Result<bool> {
        Ok(self.get_value(PASSWORDLESS_FLAG)?.as_deref() == Some("1"))
    }

    /// Note how the vault opens. Belongs into the transaction that stores the
    /// verifier: if the two disagree, nobody gets in.
    fn mark_passwordless(&self, on: bool) -> Result<()> {
        self.set_value(PASSWORDLESS_FLAG, if on { "1" } else { "0" })
    }

    /// Switch to passwordless mode: verify `current` and re-key the vault
    /// with the built-in secret. Data stays encrypted at rest, but anyone
    /// with access to the database file can open it. Refused while there are
    /// device passwords or device configurations.
    pub fn remove_password(&mut self, current: &SecretString) -> Result<()> {
        self.remove_password_with_params(current, KdfParams::generate())
    }

    /// [`Vault::remove_password`] with explicit Argon2id parameters (fast tests).
    pub fn remove_password_with_params(
        &mut self,
        current: &SecretString,
        params: KdfParams,
    ) -> Result<()> {
        if self.has_device_logins()? || self.has_device_configs()? {
            return Err(StorageError::MasterPasswordRequired);
        }
        if self.has_credential(TEAM_IDENTITY)? {
            return Err(StorageError::TeamKeyNeedsPassword);
        }
        self.change_password_with_params(current, &passwordless_secret(), params)
    }

    /// Leave passwordless mode by setting a master password again.
    pub fn set_password_from_passwordless(&mut self, new: &SecretString) -> Result<()> {
        self.set_password_from_passwordless_with_params(new, KdfParams::generate())
    }

    /// [`Vault::set_password_from_passwordless`] with explicit parameters (fast tests).
    pub fn set_password_from_passwordless_with_params(
        &mut self,
        new: &SecretString,
        params: KdfParams,
    ) -> Result<()> {
        if !self.is_passwordless()? {
            return Err(StorageError::WrongPassword);
        }
        self.change_password_with_params(&passwordless_secret(), new, params)
    }

    /// Unlock a passwordless vault; `Ok(false)` when a password is required.
    pub fn unlock_passwordless(&mut self) -> Result<bool> {
        if !self.is_passwordless()? {
            return Ok(false);
        }
        match self.unlock(&passwordless_secret()) {
            // Versions up to 0.3.5 could be cut off between setting a password
            // and noting it.
            Err(StorageError::WrongPassword) => {
                tracing::warn!("vault: it has a password, noted now");
                self.mark_passwordless(false)?;
                Ok(false)
            }
            done => done.map(|()| true),
        }
    }

    /// Wipe the vault after copying the whole database to `backup` (a new
    /// file; `VACUUM INTO`). UI settings are kept; connections, credentials,
    /// snippets, known hosts and the master password are removed.
    pub fn reset(&mut self, backup: &Path) -> Result<()> {
        let target = backup
            .to_str()
            .ok_or_else(|| StorageError::InvalidData("backup path is not UTF-8".into()))?;
        self.disable_hello()?;
        self.conn.execute("VACUUM INTO ?1", params![target])?;
        let tx = self.conn.transaction()?;
        tx.execute_batch(
            "DELETE FROM credentials; DELETE FROM nodes; DELETE FROM tree_defaults; \
             DELETE FROM snippets; DELETE FROM known_hosts; \
             DELETE FROM device_configs; DELETE FROM device_checks; \
             DELETE FROM device_readings; DELETE FROM deleted_nodes; \
             DELETE FROM app_kv WHERE key NOT IN ('settings', 'hello.key', 'app.last_version'); \
             DELETE FROM vault_meta;",
        )?;
        cover::mark(&tx, false)?;
        tx.commit()?;
        self.lock();
        Ok(())
    }

    /// Collect the tree and every credential it references for a backup.
    pub fn backup_payload(&self) -> Result<crate::backup::BackupPayload> {
        let mut payload = self.payload_of(
            self.load_tree()?,
            self.domain_credentials()?,
            self.device_logins()?,
            self.command_library()?,
        )?;
        payload.smart_folders = self.smart_folders()?;
        payload.device_configs = self.latest_device_configs()?;
        payload.workspaces = self.workspaces()?;
        payload.external_tools = self.external_tools()?;
        payload.tunnels = self.tunnels()?;
        payload.audit_rules = self.audit_rules()?;
        payload.config_templates = self.config_templates()?;
        payload.app_settings = Some(self.load_app_settings()?);
        Ok(payload)
    }

    /// A backup of just these parts, with the passwords that belong to them.
    pub fn payload_of(
        &self,
        tree: ConnectionTree,
        domain_credentials: Vec<DomainCredential>,
        devices: Vec<DeviceLogin>,
        commands: CommandLibrary,
    ) -> Result<crate::backup::BackupPayload> {
        let mut refs: Vec<CredentialRef> = tree
            .nodes()
            .filter_map(|n| match &n.settings().credential {
                rustremote_core::Inheritable::Value(Some(cref)) => Some(cref.clone()),
                _ => None,
            })
            .collect();
        if let rustremote_core::Inheritable::Value(Some(cref)) = &tree.defaults().credential {
            refs.push(cref.clone());
        }
        refs.extend(
            domain_credentials
                .iter()
                .map(|entry| domain_credential_ref(entry.id)),
        );
        refs.sort_by(|a, b| a.0.cmp(&b.0));
        refs.dedup();
        let mut credentials = Vec::new();
        for cref in refs {
            if let Some(secret) = self.get_credential(&cref)? {
                credentials.push(crate::backup::BackupCredential {
                    id: cref.0,
                    secret: secret.expose().to_owned(),
                });
            }
        }
        let mut device_logins = Vec::new();
        for entry in devices {
            if let Some(secret) = self.device_password(entry.id)? {
                device_logins.push(crate::backup::BackupDeviceLogin {
                    entry,
                    secret: secret.expose().to_owned(),
                });
            }
        }
        Ok(crate::backup::BackupPayload {
            tree,
            credentials,
            domain_credentials,
            device_logins,
            commands,
            smart_folders: Vec::new(),
            device_configs: Vec::new(),
            workspaces: Vec::new(),
            external_tools: Vec::new(),
            tunnels: Vec::new(),
            audit_rules: AuditRules::default(),
            config_templates: Vec::new(),
            app_settings: None,
        })
    }

    fn load_recovery(&self) -> Result<Option<RecoveryRecord>> {
        Ok(match self.get_value(RECOVERY_KV)? {
            Some(json) => Some(serde_json::from_str(&json)?),
            None => None,
        })
    }

    /// Load application preferences (defaults if never saved). Works while locked.
    pub fn load_app_settings(&self) -> Result<AppSettings> {
        let mut settings = match self.get_value("settings")? {
            Some(json) => serde_json::from_str::<AppSettings>(&json)?,
            None => AppSettings::default(),
        };
        settings.sftp.bookmarks = self.bookmarks()?;
        Ok(settings.normalized())
    }

    /// `None`: there are none, or the vault is locked.
    fn bookmarks(&self) -> Result<Option<Vec<FolderBookmark>>> {
        let stored = match self.private_value(BOOKMARKS_KV) {
            Err(StorageError::Locked) => None,
            stored => stored?,
        };
        let list: Vec<FolderBookmark> = match stored {
            Some(json) => serde_json::from_str(&json)?,
            None => Vec::new(),
        };
        Ok(Some(list).filter(|list| !list.is_empty()))
    }

    /// Application preferences of the vault file at `path`, read without
    /// creating, migrating or changing it. Defaults when there is no file.
    pub fn peek_app_settings(path: &Path) -> Result<AppSettings> {
        if !path.exists() {
            return Ok(AppSettings::default());
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self::locked(conn).load_app_settings()
    }

    /// A plaintext application value of the vault file at `path`, read like
    /// [`Self::peek_app_settings`]. `None` as well in a file without that table.
    pub fn peek_value(path: &Path, key: &str) -> Result<Option<String>> {
        if !path.exists() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let table = "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'app_kv')";
        if !conn.query_row(table, [], |row| row.get(0))? {
            return Ok(None);
        }
        Self::locked(conn).get_value(key)
    }

    /// Copy the vault file at `path` as it is, with what is only in its
    /// write-ahead log, to `copy`: a new or an empty file. Migrates nothing.
    pub fn copy_file(path: &Path, copy: &Path) -> Result<()> {
        let target = copy
            .to_str()
            .ok_or_else(|| StorageError::InvalidData("copy path is not UTF-8".into()))?;
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.execute("VACUUM INTO ?1", params![target])?;
        Ok(())
    }

    /// Persist application preferences (normalized first); returns what was stored.
    /// Works while locked, unless one that protects the connections changes.
    pub fn save_app_settings(&self, settings: AppSettings) -> Result<AppSettings> {
        let mut settings = settings.normalized();
        // They name folders of hosts, so they are stored like the hosts.
        let bookmarks = settings.sftp.bookmarks.take();
        let json = serde_json::to_string(&settings)?;
        // Unreadable ones count as changed.
        let same = self
            .load_app_settings()
            .is_ok_and(|old| seal::settings(&old) == seal::settings(&settings));
        self.atomically(|| {
            self.set_value("settings", &json)?;
            if let Some(list) = bookmarks.filter(|_| self.is_unlocked()) {
                self.set_private_value(BOOKMARKS_KV, &serde_json::to_string(&list)?)?;
            }
            if same {
                return Ok(());
            }
            self.reseal_only(Part::Rest, seal::SETTINGS)
        })?;
        settings.sftp.bookmarks = self.bookmarks()?;
        Ok(settings)
    }

    /// Read a plaintext application value (non-secret data only).
    pub fn get_value(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM app_kv WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Store a plaintext application value (non-secret data only).
    pub fn set_value(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_kv (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Clear the in-memory master key (zeroized on drop).
    pub fn lock(&mut self) {
        self.key = None;
        self.waiting = None;
    }

    /// Returns `true` if the vault is currently unlocked.
    pub fn is_unlocked(&self) -> bool {
        self.key.is_some()
    }

    /// Borrow the active master key if unlocked.
    pub fn master_key(&self) -> Option<&MasterKey> {
        self.key.as_deref()
    }

    /// Persist the entire connection tree and global defaults transactionally.
    ///
    /// A sealed vault must be unlocked.
    pub fn save_tree(&mut self, tree: &ConnectionTree) -> Result<()> {
        self.save_tree_with_credentials(tree, &[])
    }

    /// Open or close these folders, without writing the whole tree. Unknown
    /// ids and connections are left alone.
    pub fn set_expanded(&mut self, folders: &[NodeId], expanded: bool) -> Result<()> {
        if self.hosts_encrypted()? {
            return self.set_expanded_covered(folders, expanded);
        }
        let tx = self.conn.transaction()?;
        {
            let mut update = tx.prepare(
                "UPDATE nodes SET data = json_set(data, '$.expanded', json(?2)) \
                 WHERE id = ?1 AND kind = 'folder'",
            )?;
            for id in folders {
                update.execute(params![id.to_string(), expanded.to_string()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn set_expanded_covered(&self, folders: &[NodeId], expanded: bool) -> Result<()> {
        let cover = self.cover()?;
        self.atomically(|| {
            let mut read = self
                .conn
                .prepare("SELECT data FROM nodes WHERE id = ?1 AND kind = 'folder'")?;
            let mut write = self
                .conn
                .prepare("UPDATE nodes SET data = ?2 WHERE id = ?1")?;
            for id in folders {
                let id = id.to_string();
                let stored: Option<Stored> =
                    read.query_row(params![id], |row| row.get(0)).optional()?;
                let Some(stored) = stored else { continue };
                let place = cover::data_place(&id);
                let text = cover.get(&place, &stored)?;
                let mut data: serde_json::Value = serde_json::from_str(&text)?;
                data["expanded"] = expanded.into();
                write.execute(params![id, cover.put(&place, &data.to_string())?])?;
            }
            Ok(())
        })
    }

    /// Persist the tree together with new or changed credentials, all or nothing.
    /// Credentials require an unlocked vault.
    pub fn save_tree_with_credentials(
        &mut self,
        tree: &ConnectionTree,
        credentials: &[(CredentialRef, SecretString)],
    ) -> Result<()> {
        self.atomically(|| self.write_tree(tree, credentials))
    }

    /// [`Self::save_tree_with_credentials`] in a transaction that is open.
    pub(crate) fn write_tree(
        &self,
        tree: &ConnectionTree,
        credentials: &[(CredentialRef, SecretString)],
    ) -> Result<()> {
        let defaults_json = stored::to_string(tree.defaults())?;
        let cover = self.cover()?;
        let conn = &self.conn;
        for (cref, secret) in credentials {
            self.put_credential(cref, secret)?;
        }
        conn.execute("DELETE FROM nodes", [])?;
        conn.execute(
            "INSERT INTO tree_defaults (id, data) VALUES (1, ?1) \
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![cover.put(cover::DEFAULTS_PLACE, &defaults_json)?],
        )?;

        // Walk parents before children so the foreign-key constraint is satisfied.
        let mut stack: Vec<(Option<NodeId>, usize, NodeId)> = tree
            .roots()
            .iter()
            .copied()
            .enumerate()
            .rev()
            .map(|(pos, id)| (None, pos, id))
            .collect();

        while let Some((parent_id, position, node_id)) = stack.pop() {
            let node = tree
                .get(node_id)
                .ok_or_else(|| StorageError::InvalidData(format!("missing node {node_id}")))?;
            let (kind_str, data_json) = match &node.kind {
                NodeKind::Folder(folder) => {
                    let payload = FolderData {
                        settings: folder.settings.clone(),
                        expanded: folder.expanded,
                    };
                    ("folder", stored::to_string(&payload)?)
                }
                NodeKind::Connection(connection) => ("connection", stored::to_string(connection)?),
            };

            let id = node.id.0.to_string();
            let icon = node.icon.as_deref();
            let icon = icon.map(|icon| cover.put(&cover::icon_place(&id), icon));
            conn.execute(
                "INSERT INTO nodes (id, parent_id, position, name, kind, data, icon, is_favorite) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    parent_id.map(|p| p.0.to_string()),
                    position as i64,
                    cover.put(&cover::name_place(&id), &node.name)?,
                    kind_str,
                    cover.put(&cover::data_place(&id), &data_json)?,
                    icon.transpose()?,
                    node.is_favorite,
                ],
            )?;

            if let NodeKind::Folder(folder) = &node.kind {
                for (child_pos, &child_id) in folder.children.iter().enumerate().rev() {
                    stack.push((Some(node.id), child_pos, child_id));
                }
            }
        }
        let tags: BTreeMap<NodeId, &Vec<String>> = tree
            .nodes()
            .filter(|node| !node.tags.is_empty())
            .map(|node| (node.id, &node.tags))
            .collect();
        self.set_private_value(NODE_TAGS_KV, &serde_json::to_string(&tags)?)?;
        // Deleted hosts leave the recent list.
        conn.execute(
            "DELETE FROM recent_connections WHERE node_id NOT IN (SELECT id FROM nodes)",
            [],
        )?;
        self.reseal(Part::Tree)
    }

    /// Load and validate the stored connection tree and defaults.
    pub fn load_tree(&self) -> Result<ConnectionTree> {
        let cover = self.cover()?;
        let defaults: Settings = match self
            .conn
            .query_row("SELECT data FROM tree_defaults WHERE id = 1", [], |row| {
                row.get::<_, Stored>(0)
            })
            .optional()?
        {
            Some(stored) => stored::from_str(&cover.get(cover::DEFAULTS_PLACE, &stored)?)?,
            None => Settings::default(),
        };

        let mut stmt = self.conn.prepare(
            "SELECT id, parent_id, name, kind, data, icon, is_favorite FROM nodes ORDER BY parent_id, position",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Stored>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Stored>(4)?,
                row.get::<_, Option<Stored>>(5)?,
                row.get::<_, bool>(6)?,
            ))
        })?;

        let mut tags: BTreeMap<NodeId, Vec<String>> = match self.private_value(NODE_TAGS_KV)? {
            Some(json) => serde_json::from_str(&json)?,
            None => BTreeMap::new(),
        };
        let mut nodes_by_id: BTreeMap<NodeId, Node> = BTreeMap::new();
        let mut child_order: BTreeMap<Option<NodeId>, Vec<NodeId>> = BTreeMap::new();

        for row in rows {
            let (id_str, parent_str, name, kind_str, data, icon, is_favorite) = row?;
            let name = cover.get(&cover::name_place(&id_str), &name)?;
            let data_json = cover.get(&cover::data_place(&id_str), &data)?;
            let icon = icon
                .map(|icon| cover.get(&cover::icon_place(&id_str), &icon))
                .transpose()?;
            let id = parse_node_id(&id_str)?;
            let parent = match parent_str {
                Some(ref s) => Some(parse_node_id(s)?),
                None => None,
            };

            let kind = match kind_str.as_str() {
                "folder" => {
                    let payload: FolderData = stored::from_str(&data_json)?;
                    NodeKind::Folder(Folder {
                        settings: payload.settings,
                        expanded: payload.expanded,
                        children: Vec::new(),
                    })
                }
                "connection" => {
                    let conn_data: ConnData = stored::from_str(&data_json)?;
                    NodeKind::Connection(conn_data)
                }
                other => {
                    return Err(StorageError::InvalidData(format!(
                        "unknown node kind: {other}"
                    )));
                }
            };

            child_order.entry(parent).or_default().push(id);
            nodes_by_id.insert(
                id,
                Node {
                    id,
                    parent,
                    name,
                    kind,
                    icon,
                    is_favorite,
                    tags: tags.remove(&id).unwrap_or_default(),
                },
            );
        }

        let roots = child_order.remove(&None).unwrap_or_default();
        for (parent_opt, children) in child_order {
            if let Some(parent_id) = parent_opt {
                let parent_node = nodes_by_id.get_mut(&parent_id).ok_or_else(|| {
                    StorageError::InvalidData(format!("missing parent node {parent_id}"))
                })?;
                if let NodeKind::Folder(folder) = &mut parent_node.kind {
                    folder.children = children;
                } else {
                    return Err(StorageError::InvalidData(format!(
                        "node {parent_id} is not a folder"
                    )));
                }
            }
        }

        let all_nodes: Vec<Node> = nodes_by_id.into_values().collect();
        Ok(ConnectionTree::from_parts(defaults, roots, all_nodes)?)
    }

    /// Store or overwrite an encrypted credential secret (requires unlocked vault).
    pub fn put_credential(&self, cref: &CredentialRef, secret: &SecretString) -> Result<()> {
        let key = self.key()?;
        let aad = credential_aad(&cref.0);
        let blob = encrypt_secret(key, secret, &aad)?;
        let updated_at = unix_timestamp_secs();
        self.conn.execute(
            "INSERT INTO credentials (id, secret, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(id) DO UPDATE SET secret = excluded.secret, updated_at = excluded.updated_at",
            params![cref.0, blob, updated_at],
        )?;
        Ok(())
    }

    /// Retrieve and decrypt a stored credential secret (requires unlocked vault).
    pub fn get_credential(&self, cref: &CredentialRef) -> Result<Option<SecretString>> {
        let key = self.key()?;
        let blob: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = ?1",
                params![cref.0],
                |row| row.get(0),
            )
            .optional()?;
        match blob {
            Some(bytes) => {
                let aad = credential_aad(&cref.0);
                Ok(Some(decrypt_secret(key, &bytes, &aad)?))
            }
            None => Ok(None),
        }
    }

    /// Delete a stored credential reference; returns `true` if a row was removed.
    pub fn delete_credential(&self, cref: &CredentialRef) -> Result<bool> {
        let affected = self
            .conn
            .execute("DELETE FROM credentials WHERE id = ?1", params![cref.0])?;
        Ok(affected > 0)
    }

    /// Whether there is an entry with this id. Works while locked.
    fn has_credential(&self, id: &str) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM credentials WHERE id = ?1)";
        Ok(self.conn.query_row(sql, params![id], |row| row.get(0))?)
    }

    /// List all stored credential references without decrypting their secrets.
    pub fn list_credential_refs(&self) -> Result<Vec<CredentialRef>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM credentials ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut refs = Vec::new();
        for row in rows {
            let id = row?;
            if !seal::is_seal(&id) {
                refs.push(CredentialRef(id));
            }
        }
        Ok(refs)
    }

    /// Smart folders in alphabetical order.
    pub fn smart_folders(&self) -> Result<Vec<SmartFolder>> {
        Ok(match self.private_value(SMART_FOLDERS_KV)? {
            Some(json) => serde_json::from_str(&json)?,
            None => Vec::new(),
        })
    }

    /// Store the whole list of smart folders.
    pub fn set_smart_folders(&self, mut list: Vec<SmartFolder>) -> Result<()> {
        list.sort_by_cached_key(|folder| (tag_key(&folder.name), folder.id));
        self.set_private_value(SMART_FOLDERS_KV, &serde_json::to_string(&list)?)
    }

    /// Workspaces in alphabetical order.
    pub fn workspaces(&self) -> Result<Vec<Workspace>> {
        Ok(match self.private_value(WORKSPACES_KV)? {
            Some(json) => serde_json::from_str(&json)?,
            None => Vec::new(),
        })
    }

    /// Store the whole list of workspaces.
    pub fn set_workspaces(&self, mut list: Vec<Workspace>) -> Result<()> {
        list.sort_by_cached_key(|workspace| (tag_key(&workspace.name), workspace.id));
        self.set_private_value(WORKSPACES_KV, &serde_json::to_string(&list)?)
    }

    /// External tools in alphabetical order (requires unlocked vault).
    pub fn external_tools(&self) -> Result<Vec<ExternalTool>> {
        Ok(match self.get_credential(&external_tools_ref())? {
            Some(json) => serde_json::from_str(json.expose())?,
            None => Vec::new(),
        })
    }

    /// Store the whole list of external tools.
    pub fn set_external_tools(&self, mut list: Vec<ExternalTool>) -> Result<()> {
        list.sort_by_cached_key(|tool| (tag_key(&tool.name), tool.id));
        let json = SecretString::new(serde_json::to_string(&list)?);
        self.put_credential(&external_tools_ref(), &json)
    }

    /// Port forwardings in alphabetical order (requires unlocked vault).
    pub fn tunnels(&self) -> Result<Vec<Tunnel>> {
        Ok(match self.get_credential(&tunnels_ref())? {
            Some(json) => serde_json::from_str(json.expose())?,
            None => Vec::new(),
        })
    }

    /// Store the whole list of port forwardings.
    pub fn set_tunnels(&self, mut list: Vec<Tunnel>) -> Result<()> {
        list.sort_by_cached_key(|tunnel| (tag_key(&tunnel.name), tunnel.local_port, tunnel.id));
        let json = SecretString::new(serde_json::to_string(&list)?);
        self.put_credential(&tunnels_ref(), &json)
    }

    /// Rules for stored configurations (requires unlocked vault). Encrypted: a
    /// line that must not be there may name a password or a community.
    pub fn audit_rules(&self) -> Result<AuditRules> {
        Ok(match self.get_credential(&audit_rules_ref())? {
            Some(json) => serde_json::from_str(json.expose())?,
            None => AuditRules::default(),
        })
    }

    /// Store the rules for configurations.
    pub fn set_audit_rules(&self, rules: &AuditRules) -> Result<()> {
        let json = SecretString::new(serde_json::to_string(rules)?);
        self.put_credential(&audit_rules_ref(), &json)
    }

    /// Templates of device configurations in alphabetical order (requires unlocked vault).
    pub fn config_templates(&self) -> Result<Vec<ConfigTemplate>> {
        Ok(match self.get_credential(&config_templates_ref())? {
            Some(json) => serde_json::from_str(json.expose())?,
            None => Vec::new(),
        })
    }

    /// Store the whole list of templates.
    pub fn set_config_templates(&self, mut list: Vec<ConfigTemplate>) -> Result<()> {
        list.sort_by_cached_key(|template| (tag_key(&template.name), template.id));
        let json = SecretString::new(serde_json::to_string(&list)?);
        self.put_credential(&config_templates_ref(), &json)
    }

    /// Domain logins in the order they were added, without their passwords.
    pub fn domain_credentials(&self) -> Result<Vec<DomainCredential>> {
        match self.private_value(DOMAIN_CREDENTIALS_KV)? {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(Vec::new()),
        }
    }

    /// Password of a domain login (requires unlocked vault).
    pub fn domain_password(&self, id: Uuid) -> Result<Option<SecretString>> {
        self.get_credential(&domain_credential_ref(id))
    }

    /// Add or replace a domain login; `None` keeps the stored password.
    pub fn save_domain_credential(
        &mut self,
        entry: DomainCredential,
        password: Option<&SecretString>,
    ) -> Result<()> {
        let id = entry.id;
        let mut list = self.domain_credentials()?;
        match list.iter_mut().find(|e| e.id == id) {
            Some(current) => *current = entry,
            None => list.push(entry),
        }
        self.atomically(|| {
            if let Some(password) = password {
                self.put_credential(&domain_credential_ref(id), password)?;
            }
            self.set_domain_credentials(&list, id)
        })
    }

    fn set_domain_credentials(&self, list: &[DomainCredential], id: Uuid) -> Result<()> {
        let json = serde_json::to_string(list)?;
        self.atomically(|| {
            self.set_private_value(DOMAIN_CREDENTIALS_KV, &json)?;
            self.reseal_only(Part::Rest, &seal::login_item(&id.to_string()))
        })
    }

    /// Delete a domain login and its password.
    pub fn delete_domain_credential(&mut self, id: Uuid) -> Result<()> {
        let mut list = self.domain_credentials()?;
        list.retain(|entry| entry.id != id);
        self.atomically(|| {
            self.set_domain_credentials(&list, id)?;
            self.delete_credential(&domain_credential_ref(id))?;
            Ok(())
        })
    }

    /// Whether the device password list has entries (works while locked).
    pub fn has_device_logins(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM credentials WHERE id GLOB ?1)",
            params![format!("{DEVICE_ENTRY_PREFIX}*")],
            |row| row.get(0),
        )?)
    }

    /// Entries of the device password list by address, without their passwords
    /// (requires unlocked vault, unless the list is empty).
    pub fn device_logins(&self) -> Result<Vec<DeviceLogin>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, secret FROM credentials WHERE id GLOB ?1")?;
        let rows = stmt.query_map(params![format!("{DEVICE_ENTRY_PREFIX}*")], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut entries: Vec<DeviceLogin> = Vec::new();
        for row in rows {
            let (id, blob) = row?;
            let json = decrypt_secret(self.key()?, &blob, &credential_aad(&id))?;
            entries.push(serde_json::from_str(json.expose())?);
        }
        entries.sort_by_cached_key(|e| (e.address(), e.protocol, e.username.clone()));
        Ok(entries)
    }

    /// Password of an entry of the device list (requires unlocked vault).
    pub fn device_password(&self, id: Uuid) -> Result<Option<SecretString>> {
        self.get_credential(&device_password_ref(id))
    }

    /// Store and delete entries of the device password list, all or nothing.
    /// Without a password an entry keeps the stored one. Refused while the
    /// vault has no master password: anyone with the file could read the list.
    pub fn update_device_logins(
        &mut self,
        save: &[(DeviceLogin, Option<SecretString>)],
        delete: &[Uuid],
    ) -> Result<()> {
        if !save.is_empty() && self.is_passwordless()? {
            return Err(StorageError::MasterPasswordRequired);
        }
        self.key()?;
        // Undone when dropped before the commit.
        let tx = self.conn.unchecked_transaction()?;
        for id in delete {
            self.delete_credential(&device_entry_ref(*id))?;
            self.delete_credential(&device_password_ref(*id))?;
        }
        for (entry, password) in save {
            let json = SecretString::new(serde_json::to_string(entry)?);
            self.put_credential(&device_entry_ref(entry.id), &json)?;
            if let Some(password) = password {
                self.put_credential(&device_password_ref(entry.id), password)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The command vault, commands by group and name (requires unlocked vault,
    /// unless it is empty).
    pub fn command_library(&self) -> Result<CommandLibrary> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, secret FROM credentials WHERE id GLOB ?1")?;
        let rows = stmt.query_map(params![format!("{COMMAND_PREFIX}*")], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut commands: Vec<SavedCommand> = Vec::new();
        for row in rows {
            let (id, blob) = row?;
            let json = decrypt_secret(self.key()?, &blob, &credential_aad(&id))?;
            commands.push(serde_json::from_str(json.expose())?);
        }
        commands.sort_by_cached_key(|c| (c.group.to_lowercase(), c.name.to_lowercase(), c.id));
        let groups = match self.get_credential(&command_groups_ref())? {
            Some(json) => serde_json::from_str(json.expose())?,
            None => Vec::new(),
        };
        Ok(CommandLibrary { commands, groups })
    }

    /// Store and delete commands, all or nothing.
    pub fn update_commands(&mut self, save: &[SavedCommand], delete: &[Uuid]) -> Result<()> {
        self.key()?;
        // Undone when dropped before the commit.
        let tx = self.conn.unchecked_transaction()?;
        for id in delete {
            self.delete_credential(&command_ref(*id))?;
        }
        for command in save {
            let json = SecretString::new(serde_json::to_string(command)?);
            self.put_credential(&command_ref(command.id), &json)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Set the words that tie a command group to hosts; without words the
    /// group goes back to the built-in ones.
    pub fn save_command_group(&mut self, group: CommandGroup) -> Result<()> {
        let mut groups = self.command_library()?.groups;
        groups.retain(|g| g.name != group.name);
        if !group.words.is_empty() {
            groups.push(group);
            groups.sort_by_cached_key(|g| g.name.to_lowercase());
        }
        let json = SecretString::new(serde_json::to_string(&groups)?);
        self.put_credential(&command_groups_ref(), &json)
    }

    /// Move the snippets of version 0.2.3 and older into the command vault. They
    /// were stored as plain text; the old rows are deleted in the same step.
    pub fn move_old_snippets(&mut self) -> Result<usize> {
        let old = {
            let mut stmt = self
                .conn
                .prepare("SELECT data FROM snippets ORDER BY position")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut old = Vec::new();
            for row in rows {
                old.push(SavedCommand::from(serde_json::from_str::<OldSnippet>(
                    &row?,
                )?));
            }
            old
        };
        if old.is_empty() {
            return Ok(0);
        }
        self.key()?;
        let tx = self.conn.unchecked_transaction()?;
        for command in &old {
            let json = SecretString::new(serde_json::to_string(command)?);
            self.put_credential(&command_ref(command.id), &json)?;
        }
        tx.execute("DELETE FROM snippets", [])?;
        tx.commit()?;
        self.forget_old_pages();
        Ok(old.len())
    }

    /// Pinned SSH host key fingerprint (SHA-256) for `host:port`, if trusted before.
    pub fn known_host(&self, host: &str, port: u16) -> Result<Option<String>> {
        let cover = self.cover()?;
        let (host, port) = cover.known_host_row(&host.to_ascii_lowercase(), port.into())?;
        let stored: Option<Stored> = self
            .conn
            .query_row(
                "SELECT fingerprint FROM known_hosts WHERE host = ?1 AND port = ?2",
                params![host, port],
                |row| row.get(0),
            )
            .optional()?;
        stored
            .map(|stored| {
                let known = cover.get_known_host(host, port, &stored)?;
                Ok(known.fingerprint)
            })
            .transpose()
    }

    /// Trust (or replace) the SSH host key fingerprint for `host:port`.
    pub fn trust_host(&self, host: &str, port: u16, fingerprint: &str) -> Result<()> {
        if fingerprint.trim().is_empty() {
            return Err(StorageError::InvalidData(
                "empty host key fingerprint".into(),
            ));
        }
        let host = host.to_ascii_lowercase();
        let (row_host, row_port, value) = self.cover()?.put_known_host(&KnownHost {
            host: host.clone(),
            port: port.into(),
            fingerprint: fingerprint.to_owned(),
        })?;
        self.atomically(|| {
            self.conn.execute(
                "INSERT INTO known_hosts (host, port, fingerprint, added_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(host, port) DO UPDATE SET fingerprint = excluded.fingerprint, \
                 added_at = excluded.added_at",
                params![row_host, row_port, value, unix_timestamp_secs()],
            )?;
            self.reseal_only(Part::KnownHosts, &seal::known_host_item(&host, port.into()))
        })
    }

    /// Remember a successful connection to `node` (keeps the newest
    /// [`MAX_RECENT`] entries).
    pub fn record_recent(&self, node: NodeId) -> Result<()> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        self.conn.execute(
            "INSERT INTO recent_connections (node_id, connected_at) VALUES (?1, ?2) \
             ON CONFLICT(node_id) DO UPDATE SET connected_at = excluded.connected_at",
            params![node.0.to_string(), now_ms],
        )?;
        self.conn.execute(
            "DELETE FROM recent_connections WHERE node_id NOT IN (SELECT id FROM nodes) \
             OR node_id NOT IN (SELECT node_id FROM recent_connections \
             ORDER BY connected_at DESC LIMIT ?1)",
            params![MAX_RECENT as i64],
        )?;
        Ok(())
    }

    /// Recently connected nodes, newest first, with their Unix time in milliseconds.
    pub fn recent_connections(&self) -> Result<Vec<(NodeId, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.node_id, r.connected_at FROM recent_connections r \
             JOIN nodes n ON n.id = r.node_id ORDER BY r.connected_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![MAX_RECENT as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, at) = row?;
            out.push((parse_node_id(&id)?, at));
        }
        Ok(out)
    }

    /// Forget the pinned host key for `host:port`; returns `true` if one existed.
    pub fn forget_host(&self, host: &str, port: u16) -> Result<bool> {
        let host = host.to_ascii_lowercase();
        let (row_host, row_port) = self.cover()?.known_host_row(&host, port.into())?;
        self.atomically(|| {
            let affected = self.conn.execute(
                "DELETE FROM known_hosts WHERE host = ?1 AND port = ?2",
                params![row_host, row_port],
            )?;
            self.reseal_only(Part::KnownHosts, &seal::known_host_item(&host, port.into()))?;
            Ok(affected > 0)
        })
    }

    pub(crate) fn key(&self) -> Result<&MasterKey> {
        self.key.as_deref().ok_or(StorageError::Locked)
    }

    pub(crate) fn load_meta(&self) -> Result<Option<(String, Vec<u8>)>> {
        let row = self
            .conn
            .query_row(
                "SELECT kdf_params, key_verifier FROM vault_meta WHERE id = 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?;
        Ok(row)
    }
}

const RECOVERY_KV: &str = "recovery";
// Part of the stored vault format (like `credential_aad`): never change.
const RECOVERY_AAD: &[u8] = b"rustremote:recovery";
/// Crockford base32 alphabet (no I, L, O, U).
const RECOVERY_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Recovery key material stored in `app_kv` (no secret in clear).
#[derive(Serialize, Deserialize)]
struct RecoveryRecord {
    /// Argon2id parameters for deriving the recovery key from the code.
    params: KdfParams,
    /// Master key encrypted with the recovery key.
    wrapped_master: Vec<u8>,
    /// Recovery key encrypted with the master key. Only versions up to 0.3.4 read
    /// it, and they cannot use a record without it.
    wrapped_recovery: Vec<u8>,
    /// Ends with the master password it was made for; missing up to 0.3.4.
    #[serde(default)]
    one_password: bool,
}

/// 24 random Crockford base32 characters (120 bits), grouped `XXXX-XXXX-…`.
fn generate_recovery_code() -> SecretString {
    let random = MasterKey::generate();
    let mut out = String::with_capacity(29);
    for (i, byte) in random.as_bytes().iter().take(24).enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(RECOVERY_ALPHABET[usize::from(byte & 0x1f)]));
    }
    SecretString::new(out)
}

/// Uppercase, drop separators/spaces and map look-alikes (O→0, I/L→1).
fn normalize_recovery_code(raw: &str) -> SecretString {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect();
    SecretString::new(cleaned)
}

pub(crate) fn credential_aad(id: &str) -> Vec<u8> {
    format!("rustremote:credential:{id}").into_bytes()
}

fn parse_node_id(raw: &str) -> Result<NodeId> {
    let uuid = Uuid::parse_str(raw)
        .map_err(|err| StorageError::InvalidData(format!("invalid node uuid '{raw}': {err}")))?;
    Ok(NodeId(uuid))
}

pub(crate) fn unix_timestamp_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{Vault, DOMAIN_CREDENTIALS_KV};
    use crate::error::StorageError;
    use crate::migrations::{migrate, SCHEMA_VERSION};
    use rusqlite::params;
    use rusqlite::Connection;
    use rustremote_core::inherit::Inheritable;
    use rustremote_core::protocol::Protocol;
    use rustremote_core::settings::CredentialRef;
    use rustremote_core::{CommandGroup, CommandLibrary, FolderBookmark, SavedCommand};
    use rustremote_core::{
        Connection as ConnData, ConnectionTree, DeviceLogin, DomainCredential, NodeKind,
    };
    use rustremote_crypto::{CryptoError, KdfParams, MasterKey, SecretString};
    use uuid::Uuid;

    fn test_kdf_params() -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [7; 16])
    }

    fn unlocked_test_vault() -> Vault {
        let mut vault = Vault::open_in_memory().expect("open memory vault");
        vault
            .initialize_with_params(&SecretString::new("master-pw"), test_kdf_params())
            .expect("init");
        vault
    }

    /// One of 0.3.5 or older, whose hosts are plain text.
    fn old_test_vault() -> Vault {
        let vault = unlocked_test_vault();
        vault
            .write_covered(vault.master_key().unwrap(), false)
            .expect("plain");
        vault
    }

    #[test]
    fn migrations_are_idempotent() {
        let mut conn = Connection::open_in_memory().expect("open");
        migrate(&mut conn).expect("first migrate");
        migrate(&mut conn).expect("second migrate");
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .expect("version");
        assert_eq!(version, SCHEMA_VERSION);
    }

    #[test]
    fn vault_init_unlock_lock_and_key_verification() {
        let mut vault = Vault::open_in_memory().expect("open");
        assert!(!vault.is_initialized().expect("not init"));
        assert!(matches!(
            vault.unlock(&SecretString::new("pw")),
            Err(StorageError::NotInitialized)
        ));

        let pw = SecretString::new("correct-master");
        vault
            .initialize_with_params(&pw, test_kdf_params())
            .expect("init");
        assert!(vault.is_initialized().expect("init"));
        assert!(vault.is_unlocked());
        assert!(matches!(
            vault.initialize_with_params(&pw, test_kdf_params()),
            Err(StorageError::AlreadyInitialized)
        ));

        let saved_key = vault.master_key().expect("key").clone();
        vault.lock();
        assert!(!vault.is_unlocked());

        assert!(matches!(
            vault.get_credential(&CredentialRef("a".into())),
            Err(StorageError::Locked)
        ));
        assert!(matches!(
            vault.unlock(&SecretString::new("wrong")),
            Err(StorageError::WrongPassword)
        ));
        vault.unlock(&pw).expect("unlock ok");
        assert!(vault.is_unlocked());

        vault.lock();
        assert!(matches!(
            vault.unlock_with_key(MasterKey::generate()),
            Err(StorageError::WrongPassword)
        ));
        vault.unlock_with_key(saved_key).expect("unlock with key");
        assert!(vault.is_unlocked());
    }

    fn device(ip: &str, user: &str) -> DeviceLogin {
        DeviceLogin::checked(Uuid::new_v4(), ip, "", None, user).expect("valid entry")
    }

    #[test]
    fn device_logins_are_encrypted_and_follow_the_master_password() {
        let dir = std::env::temp_dir().join(format!("rr-device-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("vault.db");
        let mut vault = Vault::open(&path).expect("open");
        let pw = SecretString::new("master-pw");
        vault
            .initialize_with_params(&pw, test_kdf_params())
            .expect("init");
        let (a, b) = (
            device("192.0.2.77", "oper-user"),
            device("192.0.2.9", "root"),
        );
        let secret = |s: &str| Some(SecretString::new(s));
        vault
            .update_device_logins(
                &[
                    (a.clone(), secret("gizli-1")),
                    (b.clone(), secret("gizli-2")),
                ],
                &[],
            )
            .expect("save");
        assert_eq!(vault.device_logins().expect("list"), [b.clone(), a.clone()]);

        // Neither the passwords nor who can log in where is readable on disk.
        let on_disk = || {
            let mut bytes = Vec::new();
            for entry in std::fs::read_dir(&dir).expect("dir") {
                bytes.extend(std::fs::read(entry.expect("entry").path()).expect("file"));
            }
            bytes
        };
        let contains = |text: &str| on_disk().windows(text.len()).any(|w| w == text.as_bytes());
        assert!(contains("device-entry:"));
        for text in ["gizli-1", "oper-user", "192.0.2.77"] {
            assert!(!contains(text), "{text} is in the file");
        }

        // A new master password re-encrypts the list.
        let new = SecretString::new("new-master");
        vault
            .change_password_with_params(&pw, &new, test_kdf_params())
            .expect("change");
        vault.lock();
        assert!(matches!(vault.device_logins(), Err(StorageError::Locked)));
        vault.unlock(&new).expect("unlock");
        let read = |vault: &Vault, id| {
            let secret = vault.device_password(id).expect("read");
            secret.map(|s| s.expose().to_owned())
        };
        assert_eq!(read(&vault, a.id).as_deref(), Some("gizli-1"));

        // Saving without a password keeps it; deleting removes both parts.
        let mut renamed = a.clone();
        renamed.username = "ops".into();
        vault
            .update_device_logins(&[(renamed.clone(), None)], &[b.id])
            .expect("update");
        assert_eq!(vault.device_logins().expect("list"), [renamed]);
        assert_eq!(read(&vault, a.id).as_deref(), Some("gizli-1"));
        assert_eq!(read(&vault, b.id), None);
        assert_eq!(vault.list_credential_refs().expect("refs").len(), 2);
        drop(vault);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn device_logins_need_a_master_password() {
        let mut vault = Vault::open_in_memory().expect("open");
        assert!(vault.device_logins().expect("empty").is_empty());
        vault
            .initialize_passwordless_with_params(test_kdf_params())
            .expect("init");
        let entry = (device("192.0.2.5", "root"), Some(SecretString::new("x")));
        let refused = vault.update_device_logins(std::slice::from_ref(&entry), &[]);
        assert!(matches!(refused, Err(StorageError::MasterPasswordRequired)));
        assert!(!vault.has_device_logins().expect("none"));

        let pw = SecretString::new("master-pw");
        vault
            .set_password_from_passwordless_with_params(&pw, test_kdf_params())
            .expect("set");
        vault.update_device_logins(&[entry], &[]).expect("save");
        // Going back is only possible without the list.
        let refused = vault.remove_password_with_params(&pw, test_kdf_params());
        assert!(matches!(refused, Err(StorageError::MasterPasswordRequired)));
        assert!(!vault.is_passwordless().expect("flag"));
        let id = vault.device_logins().expect("list")[0].id;
        vault.update_device_logins(&[], &[id]).expect("delete");
        vault
            .remove_password_with_params(&pw, test_kdf_params())
            .expect("remove");
    }

    #[test]
    fn credentials_are_encrypted_and_aad_bound() {
        let vault = unlocked_test_vault();
        let ref_a = CredentialRef("cred-a".into());
        let ref_b = CredentialRef("cred-b".into());

        vault
            .put_credential(&ref_a, &SecretString::new("alpha-secret"))
            .expect("put a");
        vault
            .put_credential(&ref_b, &SecretString::new("beta-secret"))
            .expect("put b");

        assert_eq!(
            vault
                .get_credential(&ref_a)
                .expect("get a")
                .expect("present")
                .expose(),
            "alpha-secret"
        );

        // Overwrite
        vault
            .put_credential(&ref_a, &SecretString::new("alpha-v2"))
            .expect("overwrite a");
        assert_eq!(
            vault
                .get_credential(&ref_a)
                .expect("get a v2")
                .expect("present")
                .expose(),
            "alpha-v2"
        );

        // Ciphertext on disk must not contain plaintext
        let raw_a: Vec<u8> = vault
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = 'cred-a'",
                [],
                |r| r.get(0),
            )
            .expect("raw a");
        assert!(!raw_a.windows(b"alpha-v2".len()).any(|w| w == b"alpha-v2"));

        // Swapping blobs across rows must fail AAD verification
        let raw_b: Vec<u8> = vault
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = 'cred-b'",
                [],
                |r| r.get(0),
            )
            .expect("raw b");
        vault
            .conn
            .execute(
                "UPDATE credentials SET secret = ?1 WHERE id = 'cred-a'",
                [raw_b],
            )
            .expect("swap");
        assert!(matches!(
            vault.get_credential(&ref_a),
            Err(StorageError::Crypto(CryptoError::Decryption))
        ));

        assert_eq!(
            vault.list_credential_refs().expect("list"),
            vec![ref_a.clone(), ref_b]
        );
        assert!(vault.delete_credential(&ref_a).expect("delete first"));
        assert!(!vault.delete_credential(&ref_a).expect("delete second"));
    }

    #[test]
    fn tags_are_stored_beside_the_nodes() {
        let mut vault = old_test_vault();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "site").expect("folder");
        let host = tree
            .add_connection(Some(folder), "a", ConnData::default())
            .expect("host");
        let gone = tree
            .add_connection(None, "b", ConnData::default())
            .expect("host");
        tree.set_tags(folder, ["Ankara"]).expect("tags");
        tree.set_tags(host, ["proxmox"]).expect("tags");
        tree.set_tags(gone, ["x"]).expect("tags");
        vault.save_tree(&tree).expect("save");
        assert_eq!(vault.load_tree().expect("load"), tree);

        // What 0.2.4 does when it saves the tree: the rows are written anew.
        vault
            .conn
            .execute_batch(
                "CREATE TEMP TABLE old AS SELECT * FROM nodes; DELETE FROM nodes; \
                 INSERT INTO nodes SELECT * FROM old WHERE name <> 'b';",
            )
            .expect("old version");
        let mut loaded = vault.load_tree().expect("load");
        assert_eq!(
            loaded.effective_tags(host).expect("tags"),
            ["Ankara", "proxmox"]
        );
        loaded.set_tags(host, [""; 0]).expect("clear");
        vault.save_tree(&loaded).expect("save");
        let stored = vault.private_value(super::NODE_TAGS_KV).expect("kv");
        assert_eq!(stored, Some(format!("{{\"{folder}\":[\"Ankara\"]}}")));
    }

    #[test]
    fn smart_folders_are_sorted_and_part_of_a_backup() {
        let vault = unlocked_test_vault();
        assert!(vault.smart_folders().expect("none").is_empty());
        let folder = |name: &str| rustremote_core::SmartFolder {
            id: Uuid::new_v4(),
            name: name.into(),
            query: "ssh".into(),
        };
        vault
            .set_smart_folders(vec![folder("web"), folder("Ceph")])
            .expect("save");
        let payload = vault.backup_payload().expect("payload");
        let names: Vec<_> = payload.smart_folders.iter().map(|f| &f.name).collect();
        assert_eq!(names, ["Ceph", "web"]);
    }

    #[test]
    fn favorites_and_recent_connections() {
        let mut vault = unlocked_test_vault();
        let mut tree = ConnectionTree::new();
        let mut ids = Vec::new();
        for i in 0..12 {
            let conn = ConnData {
                host: format!("10.0.0.{i}"),
                ..ConnData::default()
            };
            ids.push(
                tree.add_connection(None, format!("h{i}"), conn)
                    .expect("add"),
            );
        }
        tree.get_mut(ids[3]).expect("node").is_favorite = true;
        vault.save_tree(&tree).expect("save");
        let loaded = vault.load_tree().expect("load");
        assert!(loaded.get(ids[3]).expect("fav").is_favorite);
        assert!(!loaded.get(ids[4]).expect("other").is_favorite);

        for id in &ids {
            vault.record_recent(*id).expect("record");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        vault.record_recent(ids[0]).expect("again");
        let recent: Vec<super::NodeId> = vault
            .recent_connections()
            .expect("recent")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(recent.len(), super::MAX_RECENT);
        assert_eq!(recent[0], ids[0]);
        assert_eq!(recent[1], ids[11]);

        // Deleting a host drops it from the list.
        let mut tree = vault.load_tree().expect("load");
        tree.remove(ids[11]).expect("remove");
        vault.save_tree(&tree).expect("save");
        let recent = vault.recent_connections().expect("recent");
        assert!(recent.iter().all(|(id, _)| *id != ids[11]));
        assert_eq!(recent.len(), super::MAX_RECENT - 1);
    }

    #[test]
    fn tree_round_trip_and_replace_on_save() {
        let mut vault = unlocked_test_vault();
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = Inheritable::Value(Some("default-user".into()));

        let prod = tree.add_folder(None, "Prod").expect("prod");
        if let Some(NodeKind::Folder(folder)) = tree.get_mut(prod).map(|n| &mut n.kind) {
            folder.expanded = true;
            folder.settings.auto_open_sftp = Inheritable::Value(true);
        }
        let sub = tree.add_folder(Some(prod), "EU").expect("sub");
        let mut c1 = ConnData {
            host: "10.0.1.5".into(),
            port: Some(2222),
            description: Some("primary".into()),
            ..ConnData::default()
        };
        c1.settings.protocol = Inheritable::Value(Protocol::Ssh);
        let c1_id = tree.add_connection(Some(sub), "web-01", c1).expect("c1");
        if let Some(node) = tree.get_mut(c1_id) {
            node.icon = Some("fortigate".into());
        }

        vault.save_tree(&tree).expect("save tree");
        let loaded = vault.load_tree().expect("load tree");
        assert_eq!(loaded, tree);
        assert_eq!(
            loaded.get(c1_id).and_then(|n| n.icon.as_deref()),
            Some("fortigate")
        );

        tree.remove(c1_id).expect("remove");
        vault.save_tree(&tree).expect("resave");
        let loaded_after = vault.load_tree().expect("reload");
        assert_eq!(loaded_after, tree);
        assert!(loaded_after.get(c1_id).is_none());
    }

    #[test]
    fn opening_folders_changes_nothing_else() {
        let mut vault = unlocked_test_vault();
        let mut tree = ConnectionTree::new();
        let a = tree.add_folder(None, "a").expect("folder");
        let b = tree.add_folder(Some(a), "b").expect("folder");
        let host = tree
            .add_connection(Some(b), "host", ConnData::default())
            .expect("host");
        vault.save_tree(&tree).expect("save");
        for (ids, expanded) in [(vec![a, b], true), (vec![b], false), (vec![host], true)] {
            vault.set_expanded(&ids, expanded).expect("set");
            for id in ids {
                let _ = tree.set_expanded(id, expanded);
            }
            assert_eq!(vault.load_tree().expect("load"), tree);
        }
    }

    #[test]
    fn reorder_duplicate_and_expanded_survive_reload() {
        let mut vault = unlocked_test_vault();
        let mut tree = ConnectionTree::new();
        let f = tree.add_folder(None, "Prod").expect("folder");
        let a = tree
            .add_connection(Some(f), "a", ConnData::default())
            .expect("a");
        let b = tree
            .add_connection(Some(f), "b", ConnData::default())
            .expect("b");
        tree.move_node(b, Some(f), Some(0)).expect("reorder");
        tree.set_expanded(f, true).expect("expand");
        let (copy, _) = tree.duplicate_node(f).expect("duplicate");
        tree.set_expanded(copy, false).expect("collapse copy");

        vault.save_tree(&tree).expect("save");
        let loaded = vault.load_tree().expect("load");
        assert_eq!(loaded, tree);
        assert_eq!(loaded.children(Some(f)).expect("children"), &[b, a]);
        assert_eq!(loaded.roots(), &[f, copy]);
    }

    #[test]
    fn external_tools_are_encrypted_and_part_of_a_backup() {
        let mut vault = unlocked_test_vault();
        assert!(vault.external_tools().expect("none").is_empty());
        let tool = |name: &str| rustremote_core::ExternalTool {
            id: Uuid::new_v4(),
            name: name.into(),
            program: "gizli-program".into(),
            args: "{{host}}".into(),
            console: false,
        };
        vault
            .set_external_tools(vec![tool("winbox"), tool("Ping")])
            .expect("save");
        let payload = vault.backup_payload().expect("payload");
        let names: Vec<_> = payload.external_tools.iter().map(|t| &t.name).collect();
        assert_eq!(names, ["Ping", "winbox"]);
        let blob: Vec<u8> = vault
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = 'external-tools'",
                [],
                |row| row.get(0),
            )
            .expect("row");
        assert!(!blob.windows(13).any(|w| w == b"gizli-program"));
        vault.lock();
        assert!(matches!(vault.external_tools(), Err(StorageError::Locked)));
    }

    #[test]
    fn tunnels_are_encrypted_and_part_of_a_backup() {
        let mut vault = unlocked_test_vault();
        assert!(vault.tunnels().expect("none").is_empty());
        let tunnel = |name: &str| rustremote_core::Tunnel {
            id: Uuid::new_v4(),
            name: name.into(),
            via: rustremote_core::NodeId::new(),
            host: "gizli-sunucu".into(),
            port: 5432,
            local_port: 15432,
        };
        vault
            .set_tunnels(vec![tunnel("web"), tunnel("DB")])
            .expect("save");
        let payload = vault.backup_payload().expect("payload");
        let names: Vec<_> = payload.tunnels.iter().map(|t| &t.name).collect();
        assert_eq!(names, ["DB", "web"]);
        assert_eq!(payload.counts().tunnels, 2);
        let blob: Vec<u8> = vault
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = 'tunnels'",
                [],
                |row| row.get(0),
            )
            .expect("row");
        assert!(!blob.windows(12).any(|w| w == b"gizli-sunucu"));
        vault.lock();
        assert!(matches!(vault.tunnels(), Err(StorageError::Locked)));
    }

    #[test]
    fn config_templates_are_encrypted_and_part_of_a_backup() {
        let mut vault = unlocked_test_vault();
        assert!(vault.config_templates().expect("none").is_empty());
        let template = rustremote_core::ConfigTemplate {
            id: Uuid::new_v4(),
            name: "Access".into(),
            text: "snmp-agent community read gizli-topluluk".into(),
        };
        vault
            .set_config_templates(vec![template.clone()])
            .expect("save");
        let payload = vault.backup_payload().expect("payload");
        assert_eq!(payload.config_templates, [template]);
        assert_eq!(payload.counts().config_templates, 1);
        let blob: Vec<u8> = vault
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = 'config-templates'",
                [],
                |row| row.get(0),
            )
            .expect("row");
        assert!(!blob.windows(14).any(|w| w == b"gizli-topluluk"));
        vault.lock();
        assert!(matches!(
            vault.config_templates(),
            Err(StorageError::Locked)
        ));
    }

    fn command(group: &str, name: &str, text: &str) -> SavedCommand {
        SavedCommand {
            id: Uuid::new_v4(),
            name: name.into(),
            command: text.into(),
            description: None,
            group: group.into(),
            risky: false,
        }
    }

    #[test]
    fn commands_are_encrypted_and_sorted() {
        let mut vault = unlocked_test_vault();
        assert_eq!(
            vault.command_library().expect("empty"),
            CommandLibrary::default()
        );
        let logs = command("Docker", "Logs", "docker logs gizli-kap");
        let ps = command("docker", "containers", "docker ps");
        let disk = command("", "Disk", "df -h");
        vault
            .update_commands(&[logs.clone(), disk.clone(), ps.clone()], &[])
            .expect("save");
        let list = vault.command_library().expect("list").commands;
        assert_eq!(list, [disk.clone(), ps.clone(), logs.clone()]);

        let blob: Vec<u8> = vault
            .conn
            .query_row(
                "SELECT secret FROM credentials WHERE id = ?1",
                [format!("command:{}", logs.id)],
                |row| row.get(0),
            )
            .expect("row");
        assert!(!blob.windows(9).any(|w| w == b"gizli-kap"));

        let mut renamed = ps.clone();
        renamed.name = "Zz".into();
        vault
            .update_commands(std::slice::from_ref(&renamed), &[disk.id])
            .expect("update");
        assert_eq!(
            vault.command_library().expect("list").commands,
            [logs, renamed]
        );
        vault.lock();
        assert!(matches!(vault.command_library(), Err(StorageError::Locked)));
    }

    #[test]
    fn command_groups_replace_and_reset_their_words() {
        let mut vault = unlocked_test_vault();
        let group = |words: &[&str]| CommandGroup {
            name: "Docker".into(),
            words: words.iter().map(|w| (*w).to_owned()).collect(),
        };
        vault.save_command_group(group(&["lc"])).expect("save");
        vault
            .save_command_group(group(&["lc", "anpr"]))
            .expect("replace");
        assert_eq!(
            vault.command_library().expect("list").groups,
            [group(&["lc", "anpr"])]
        );
        vault.save_command_group(group(&[])).expect("reset");
        assert!(vault.command_library().expect("list").groups.is_empty());
    }

    #[test]
    fn old_snippets_move_into_the_command_vault_once() {
        let mut vault = unlocked_test_vault();
        for (pos, (name, text)) in [("Disk", "df -h"), ("Uptime", "uptime")].iter().enumerate() {
            let id = Uuid::new_v4().to_string();
            let data = format!(
                r#"{{"id":"{id}","name":"{name}","command":"{text}","description":null,"tags":["Linux"],"protocols":[]}}"#
            );
            vault
                .conn
                .execute(
                    "INSERT INTO snippets (id, position, data) VALUES (?1, ?2, ?3)",
                    params![id, pos as i64, data],
                )
                .expect("old row");
        }
        assert_eq!(vault.move_old_snippets().expect("move"), 2);
        assert_eq!(vault.move_old_snippets().expect("again"), 0);
        let list = vault.command_library().expect("list").commands;
        let names: Vec<_> = list
            .iter()
            .map(|c| (c.group.as_str(), c.name.as_str(), c.command.as_str()))
            .collect();
        assert_eq!(
            names,
            [("Linux", "Disk", "df -h"), ("Linux", "Uptime", "uptime")]
        );
        let left: i64 = vault
            .conn
            .query_row("SELECT COUNT(*) FROM snippets", [], |row| row.get(0))
            .expect("count");
        assert_eq!(left, 0);
    }

    #[test]
    fn file_backed_vault_persists_across_reopen() {
        let base = std::env::temp_dir().join(format!("rustremote-test-{}.sqlite", Uuid::new_v4()));
        let pw = SecretString::new("file-vault-pw");
        let cref = CredentialRef("ssh-prod".into());

        let mut tree = ConnectionTree::new();
        tree.add_connection(
            None,
            "prod-01",
            ConnData {
                host: "prod.example.com".into(),
                ..ConnData::default()
            },
        )
        .expect("conn");

        {
            let mut vault = Vault::open(&base).expect("open file vault");
            vault
                .initialize_with_params(&pw, test_kdf_params())
                .expect("init");
            vault.save_tree(&tree).expect("save tree");
            vault
                .put_credential(&cref, &SecretString::new("top-secret"))
                .expect("put cred");
        }

        {
            let mut vault = Vault::open(&base).expect("reopen file vault");
            assert!(vault.is_initialized().expect("init check"));
            assert!(!vault.is_unlocked());
            assert!(matches!(vault.load_tree(), Err(StorageError::Locked)));
            vault.unlock(&pw).expect("unlock");
            assert_eq!(vault.load_tree().expect("load tree"), tree);
            assert_eq!(
                vault
                    .get_credential(&cref)
                    .expect("get cred")
                    .expect("present")
                    .expose(),
                "top-secret"
            );
        }

        for suffix in ["", "-wal", "-shm"] {
            let path = format!("{}{suffix}", base.display());
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn known_hosts_trust_replace_and_forget() {
        let vault = Vault::open_in_memory().expect("open");
        assert_eq!(vault.known_host("Srv.Example", 22).expect("query"), None);
        vault
            .trust_host("Srv.Example", 22, "SHA256:aaa")
            .expect("trust");
        assert_eq!(
            vault
                .known_host("srv.example", 22)
                .expect("query")
                .as_deref(),
            Some("SHA256:aaa")
        );
        assert_eq!(vault.known_host("srv.example", 2222).expect("query"), None);
        vault
            .trust_host("srv.example", 22, "SHA256:bbb")
            .expect("replace");
        assert_eq!(
            vault
                .known_host("srv.example", 22)
                .expect("query")
                .as_deref(),
            Some("SHA256:bbb")
        );
        assert!(vault.trust_host("srv.example", 22, " ").is_err());
        assert!(vault.forget_host("srv.example", 22).expect("forget"));
        assert!(!vault.forget_host("srv.example", 22).expect("forget again"));
    }

    #[test]
    fn app_settings_default_round_trip_and_work_while_locked() {
        let mut vault = unlocked_test_vault();
        assert_eq!(
            vault.load_app_settings().unwrap(),
            rustremote_core::AppSettings::default()
        );
        let mut s = rustremote_core::AppSettings::default();
        s.terminal.font_size = 99;
        s.security.auto_lock_minutes = 10;
        let stored = vault.save_app_settings(s).unwrap();
        assert_eq!(stored.terminal.font_size, 32);
        vault.lock();
        assert_eq!(vault.load_app_settings().unwrap(), stored);
        // Older/newer JSON shapes still load.
        vault
            .set_value("settings", r#"{"general":{"theme":"light"},"unknown":1}"#)
            .unwrap();
        let loaded = vault.load_app_settings().unwrap();
        assert_eq!(loaded.general.theme, "light");
        assert_eq!(loaded.terminal.scrollback, 5000);
    }

    #[test]
    fn bookmarks_are_stored_like_the_hosts() {
        let mut vault = unlocked_test_vault();
        let mark = |path: &str| FolderBookmark {
            host: None,
            path: path.into(),
        };
        let mut settings = vault.load_app_settings().unwrap();
        settings.sftp.bookmarks = Some(vec![mark("/srv/secret")]);
        let stored = vault.save_app_settings(settings).unwrap();
        assert_eq!(stored.sftp.bookmarks, Some(vec![mark("/srv/secret")]));
        assert_eq!(vault.load_app_settings().unwrap(), stored);
        let plain: i64 = vault
            .conn
            .query_row(
                "SELECT count(*) FROM app_kv WHERE instr(value, 'secret') > 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(plain, 0);

        // The lock screen saves settings without knowing them.
        vault.lock();
        let mut locked = vault.load_app_settings().unwrap();
        assert_eq!(locked.sftp.bookmarks, None);
        locked.sftp.show_hidden = true;
        vault.save_app_settings(locked.clone()).unwrap();
        vault.unlock(&SecretString::new("master-pw")).unwrap();
        assert_eq!(
            vault.load_app_settings().unwrap().sftp.bookmarks,
            stored.sftp.bookmarks
        );
        // Settings read before unlocking do not delete them either.
        let saved = vault.save_app_settings(locked.clone()).unwrap();
        assert_eq!(saved.sftp.bookmarks, stored.sftp.bookmarks);
        locked.sftp.bookmarks = Some(Vec::new());
        assert_eq!(
            vault.save_app_settings(locked).unwrap().sftp.bookmarks,
            None
        );
    }

    #[test]
    fn app_settings_can_be_read_beside_an_open_vault() {
        let dir = std::env::temp_dir().join(format!("rustremote-peek-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.db");
        assert_eq!(
            Vault::peek_app_settings(&path).unwrap(),
            rustremote_core::AppSettings::default()
        );
        assert!(!path.exists());

        let vault = Vault::open(&path).unwrap();
        let mut settings = rustremote_core::AppSettings::default();
        settings.general.single_instance = false;
        let stored = vault.save_app_settings(settings).unwrap();
        assert_eq!(Vault::peek_app_settings(&path).unwrap(), stored);
        drop(vault);
        assert_eq!(Vault::peek_app_settings(&path).unwrap(), stored);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Telnet was removed from the app; vaults written before still hold it.
    #[test]
    fn old_telnet_record_still_loads_and_can_be_changed() {
        let mut vault = old_test_vault();
        let mut tree = vault.load_tree().unwrap();
        let id = tree
            .add_connection(None, "old", rustremote_core::Connection::default())
            .unwrap();
        vault.save_tree(&tree).unwrap();
        let data: String = vault
            .conn
            .query_row("SELECT data FROM nodes", [], |r| r.get(0))
            .unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&data).unwrap();
        json["settings"]["protocol"] = serde_json::json!({ "value": "telnet" });
        vault
            .conn
            .execute("UPDATE nodes SET data = ?1", [json.to_string()])
            .unwrap();

        let mut tree = vault.load_tree().unwrap();
        let protocol = |tree: &ConnectionTree| tree.resolve_settings(id).unwrap().protocol;
        assert_eq!(protocol(&tree), rustremote_core::Protocol::Telnet);
        tree.get_mut(id).unwrap().settings_mut().protocol =
            rustremote_core::Inheritable::Value(rustremote_core::Protocol::Ssh);
        vault.save_tree(&tree).unwrap();
        assert_eq!(
            protocol(&vault.load_tree().unwrap()),
            rustremote_core::Protocol::Ssh
        );
    }

    #[test]
    fn a_serial_host_survives_and_does_not_lock_out_older_versions() {
        use rustremote_core::{Inheritable, Protocol, Settings};
        let mut vault = old_test_vault();
        let mut tree = vault.load_tree().unwrap();
        let folder = tree.add_folder(None, "Consoles").unwrap();
        let settings = Settings {
            protocol: Inheritable::Value(Protocol::Serial),
            ..Settings::default()
        };
        *tree.get_mut(folder).unwrap().settings_mut() = settings.clone();
        *tree.defaults_mut() = settings;
        tree.add_connection(Some(folder), "core", ConnData::default())
            .unwrap();
        vault.save_tree(&tree).unwrap();
        assert_eq!(vault.load_tree().unwrap(), tree);
        // What an older version reads: no name that it does not know.
        let mut stmt = vault
            .conn
            .prepare("SELECT data FROM nodes UNION ALL SELECT data FROM tree_defaults")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
        for data in rows.map(Result::unwrap) {
            let json: serde_json::Value = serde_json::from_str(&data).unwrap();
            let settings = json.get("settings").unwrap_or(&json);
            assert_ne!(settings["protocol"]["value"], "serial");
        }
    }

    #[test]
    fn domain_credentials_keep_the_password_encrypted() {
        let mut vault = unlocked_test_vault();
        let entry = |id, username: &str| {
            DomainCredential::checked(id, &["FIRMA".into()], username, &[]).expect("entry")
        };
        let id = Uuid::new_v4();
        let secret = SecretString::new("d0main-pw");
        vault
            .save_domain_credential(entry(id, "svc"), Some(&secret))
            .expect("add");
        let stored = vault
            .private_value(DOMAIN_CREDENTIALS_KV)
            .expect("read")
            .expect("list");
        assert!(stored.contains("FIRMA") && !stored.contains("d0main-pw"));

        // Editing without a password keeps the old one.
        vault
            .save_domain_credential(entry(id, "svc2"), None)
            .expect("edit");
        let list = vault.domain_credentials().expect("list");
        assert_eq!((list.len(), list[0].username.as_str()), (1, "svc2"));
        let password = vault.domain_password(id).expect("read").expect("password");
        assert_eq!(password.expose(), "d0main-pw");
        let backup = vault.backup_payload().expect("backup");
        assert_eq!(backup.domain_credentials, list);
        assert_eq!(backup.credentials.len(), 1);

        vault.delete_domain_credential(id).expect("delete");
        assert!(vault.domain_credentials().expect("list").is_empty());
        assert!(vault.list_credential_refs().expect("refs").is_empty());
    }

    #[test]
    fn change_password_reencrypts_credentials() {
        let mut vault = unlocked_test_vault();
        let cref = CredentialRef("conn:a".into());
        vault
            .put_credential(&cref, &SecretString::new("secret-1"))
            .unwrap();
        assert!(matches!(
            vault.change_password_with_params(
                &SecretString::new("wrong"),
                &SecretString::new("new-pw"),
                test_kdf_params()
            ),
            Err(StorageError::WrongPassword)
        ));
        vault
            .change_password_with_params(
                &SecretString::new("master-pw"),
                &SecretString::new("new-pw"),
                KdfParams::with_costs(1024, 1, 1, [9; 16]),
            )
            .unwrap();
        assert_eq!(
            vault.get_credential(&cref).unwrap().unwrap().expose(),
            "secret-1"
        );
        vault.lock();
        assert!(matches!(
            vault.unlock(&SecretString::new("master-pw")),
            Err(StorageError::WrongPassword)
        ));
        vault.unlock(&SecretString::new("new-pw")).unwrap();
        assert_eq!(
            vault.get_credential(&cref).unwrap().unwrap().expose(),
            "secret-1"
        );
    }

    #[test]
    fn recovery_key_resets_the_password_once() {
        let mut vault = unlocked_test_vault();
        let cref = CredentialRef("conn:a".into());
        vault
            .put_credential(&cref, &SecretString::new("s3cret"))
            .expect("put");
        assert!(!vault.has_recovery_key().expect("has"));
        let code = vault
            .create_recovery_key_with_params(test_kdf_params())
            .expect("create");
        assert_eq!(code.expose().len(), 29);
        assert!(vault.has_recovery_key().expect("has"));
        assert!(!vault.recovery_key_is_old().expect("old"));
        vault.lock();

        let wrong = SecretString::new("0000-0000-0000-0000-0000-0000");
        assert!(matches!(
            vault.recover_with_key_params(&wrong, &SecretString::new("x"), test_kdf_params()),
            Err(StorageError::WrongPassword)
        ));
        let typed = SecretString::new(code.expose().to_lowercase().replace('-', " "));
        vault
            .recover_with_key_params(&typed, &SecretString::new("third-pw"), test_kdf_params())
            .expect("recover");
        assert_eq!(
            vault
                .get_credential(&cref)
                .expect("get")
                .expect("some")
                .expose(),
            "s3cret"
        );
        assert!(!vault.has_recovery_key().expect("used up"));
        vault.lock();
        vault
            .unlock(&SecretString::new("third-pw"))
            .expect("unlock new");
        assert!(vault.unlock(&SecretString::new("master-pw")).is_err());
    }

    #[test]
    fn a_new_master_password_ends_the_recovery_key() {
        let mut vault = unlocked_test_vault();
        let code = vault
            .create_recovery_key_with_params(test_kdf_params())
            .expect("create");
        vault
            .change_password_with_params(
                &SecretString::new("master-pw"),
                &SecretString::new("second-pw"),
                test_kdf_params(),
            )
            .expect("change");
        assert!(!vault.has_recovery_key().expect("has"));
        vault.lock();
        assert!(matches!(
            vault.recover_with_key_params(&code, &SecretString::new("x"), test_kdf_params()),
            Err(StorageError::WrongPassword)
        ));
    }

    #[test]
    fn no_recovery_key_without_a_master_password() {
        let mut vault = unlocked_test_vault();
        vault
            .create_recovery_key_with_params(test_kdf_params())
            .expect("create");
        vault
            .remove_password_with_params(&SecretString::new("master-pw"), test_kdf_params())
            .expect("remove");
        assert!(!vault.has_recovery_key().expect("has"));
        assert!(matches!(
            vault.create_recovery_key_with_params(test_kdf_params()),
            Err(StorageError::MasterPasswordRequired)
        ));
    }

    #[test]
    fn a_recovery_key_of_an_older_version_is_named_and_still_works() {
        let mut vault = unlocked_test_vault();
        let code = vault
            .create_recovery_key_with_params(test_kdf_params())
            .expect("create");
        let mut record: serde_json::Value = serde_json::from_str(
            &vault
                .get_value(super::RECOVERY_KV)
                .expect("get")
                .expect("some"),
        )
        .expect("json");
        record.as_object_mut().expect("map").remove("one_password");
        vault
            .set_value(super::RECOVERY_KV, &record.to_string())
            .expect("set");
        assert!(vault.recovery_key_is_old().expect("old"));
        vault
            .recover_with_key_params(&code, &SecretString::new("new-pw"), test_kdf_params())
            .expect("recover");
    }

    #[test]
    fn reset_backs_up_and_wipes_vault() {
        let dir = std::env::temp_dir().join(format!("rustremote-reset-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut vault = Vault::open(dir.join("v.db")).expect("open");
        vault
            .initialize_with_params(&SecretString::new("pw"), test_kdf_params())
            .expect("init");
        let mut tree = ConnectionTree::new();
        tree.add_folder(None, "F").expect("folder");
        vault.save_tree(&tree).expect("save");
        vault
            .save_app_settings(rustremote_core::AppSettings::default())
            .expect("settings");

        let backup = dir.join("v.db.bak");
        vault.reset(&backup).expect("reset");
        assert!(!vault.is_initialized().expect("init?"));
        assert!(!vault.is_unlocked());
        assert_eq!(vault.load_tree().expect("tree").nodes().count(), 0);
        assert!(vault.get_value("settings").expect("kv").is_some());

        let mut old = Vault::open(&backup).expect("open backup");
        old.unlock(&SecretString::new("pw")).expect("unlock backup");
        assert_eq!(old.load_tree().expect("tree").nodes().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_run_without_password() {
        let mut vault = Vault::open_in_memory().expect("open");
        vault
            .initialize_passwordless_with_params(test_kdf_params())
            .expect("init");
        assert!(vault.is_passwordless().expect("flag"));
        vault.lock();
        assert!(vault.unlock_passwordless().expect("unlock"));
        assert!(vault.is_unlocked());
    }

    #[test]
    fn passwordless_mode_round_trip_keeps_credentials() {
        let mut vault = unlocked_test_vault();
        let cref = CredentialRef("c1".into());
        vault
            .put_credential(&cref, &SecretString::new("s3cret"))
            .expect("put");
        assert!(!vault.unlock_passwordless().expect("not passwordless"));
        assert!(matches!(
            vault.remove_password_with_params(&SecretString::new("wrong"), test_kdf_params()),
            Err(StorageError::WrongPassword)
        ));
        vault
            .remove_password_with_params(&SecretString::new("master-pw"), test_kdf_params())
            .expect("remove");
        assert!(vault.is_passwordless().expect("flag"));
        vault.lock();
        assert!(vault.unlock_passwordless().expect("auto unlock"));
        assert_eq!(
            vault
                .get_credential(&cref)
                .expect("get")
                .expect("some")
                .expose(),
            "s3cret"
        );
        vault
            .set_password_from_passwordless_with_params(
                &SecretString::new("new-master"),
                test_kdf_params(),
            )
            .expect("set password");
        assert!(!vault.is_passwordless().expect("flag"));
        vault.lock();
        assert!(!vault.unlock_passwordless().expect("needs password"));
        vault
            .unlock(&SecretString::new("new-master"))
            .expect("unlock");
        assert_eq!(
            vault
                .get_credential(&cref)
                .expect("get")
                .expect("some")
                .expose(),
            "s3cret"
        );
    }

    /// These texts are baked into stored vaults: changing one would make
    /// existing data unreadable.
    /// As if the program had been cut off when it wrote `condition`.
    fn cut_off(vault: &Vault, table: &str, condition: &str) {
        for event in ["INSERT", "UPDATE"] {
            vault
                .conn
                .execute_batch(&format!(
                    "CREATE TEMP TRIGGER cut_{event} BEFORE {event} ON {table} WHEN {condition} \
                     BEGIN SELECT RAISE(ABORT, 'cut off'); END;"
                ))
                .expect("trigger");
        }
    }

    fn go_on(vault: &Vault) {
        vault
            .conn
            .execute_batch("DROP TRIGGER cut_INSERT; DROP TRIGGER cut_UPDATE;")
            .expect("no trigger");
    }

    const FLAG_WRITTEN: &str = "NEW.key = 'vault.passwordless'";

    #[test]
    fn a_password_change_that_is_cut_off_leaves_the_old_way_in() {
        // Taking the password off.
        let pw = SecretString::new("the old password");
        let mut vault = Vault::open_in_memory().expect("open");
        vault
            .initialize_with_params(&pw, test_kdf_params())
            .expect("init");
        let code = vault
            .create_recovery_key_with_params(test_kdf_params())
            .expect("recovery key");
        cut_off(&vault, "app_kv", FLAG_WRITTEN);
        assert!(vault
            .remove_password_with_params(&pw, test_kdf_params())
            .is_err());
        vault.lock();
        assert!(!vault.unlock_passwordless().expect("has a password"));
        vault.unlock(&pw).expect("still opens");

        // The recovery key.
        vault.lock();
        let new = SecretString::new("a new password");
        assert!(vault
            .recover_with_key_params(&code, &new, test_kdf_params())
            .is_err());
        vault.unlock(&pw).expect("still opens");
        go_on(&vault);
        vault.lock();
        vault
            .recover_with_key_params(&code, &new, test_kdf_params())
            .expect("the code still works");

        // Setting one, and the first start.
        let mut vault = Vault::open_in_memory().expect("open");
        cut_off(&vault, "app_kv", FLAG_WRITTEN);
        assert!(vault
            .initialize_passwordless_with_params(test_kdf_params())
            .is_err());
        assert!(!vault.is_initialized().expect("as before"));
        go_on(&vault);
        vault
            .initialize_passwordless_with_params(test_kdf_params())
            .expect("init");
        cut_off(&vault, "app_kv", FLAG_WRITTEN);
        assert!(vault
            .set_password_from_passwordless_with_params(&new, test_kdf_params())
            .is_err());
        vault.lock();
        assert!(vault.unlock_passwordless().expect("still opens"));
    }

    #[test]
    fn a_vault_cut_off_by_an_older_version_opens_again() {
        let cref = CredentialRef("node:x".into());
        let secret = SecretString::new("s3cret");
        let old = SecretString::new("the old password");
        let mut vault = Vault::open_in_memory().expect("open");
        vault
            .initialize_with_params(&old, test_kdf_params())
            .expect("init");
        vault.put_credential(&cref, &secret).expect("put");
        vault
            .remove_password_with_params(&old, test_kdf_params())
            .expect("remove");
        vault.mark_passwordless(false).expect("not noted");
        vault.lock();
        assert!(!vault.unlock_passwordless().expect("asks"));
        // Whatever is typed: the vault has no password.
        vault.unlock(&old).expect("opens");
        assert!(vault.is_passwordless().expect("noted"));
        let got = vault.get_credential(&cref).expect("get").expect("there");
        assert_eq!(got.expose(), "s3cret");

        let new = SecretString::new("a new password");
        vault
            .set_password_from_passwordless_with_params(&new, test_kdf_params())
            .expect("set");
        vault.mark_passwordless(true).expect("not noted");
        vault.lock();
        assert!(!vault.unlock_passwordless().expect("asks"));
        assert!(!vault.is_passwordless().expect("noted"));
        assert!(matches!(
            vault.unlock(&old),
            Err(StorageError::WrongPassword)
        ));
        vault.unlock(&new).expect("opens");
    }

    #[test]
    fn a_domain_login_is_stored_with_its_password_or_not_at_all() {
        let mut vault = unlocked_test_vault();
        let entry = DomainCredential {
            id: Uuid::new_v4(),
            names: vec!["FIRMA".into()],
            username: "ayse".into(),
        };
        let password = SecretString::new("pw");
        cut_off(&vault, "app_kv", "NEW.key = 'domain_credentials'");
        assert!(vault
            .save_domain_credential(entry.clone(), Some(&password))
            .is_err());
        assert!(vault.domain_password(entry.id).expect("read").is_none());
        go_on(&vault);
        vault
            .save_domain_credential(entry.clone(), Some(&password))
            .expect("save");
        vault
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER cut_delete BEFORE DELETE ON credentials \
                 BEGIN SELECT RAISE(ABORT, 'cut off'); END;",
            )
            .expect("trigger");
        assert!(vault.delete_domain_credential(entry.id).is_err());
        assert_eq!(vault.domain_credentials().expect("list").len(), 1);
    }

    #[test]
    fn stored_format_constants_are_frozen() {
        assert_eq!(
            super::passwordless_secret().expose(),
            "rustremote-passwordless-mode"
        );
        assert_eq!(super::RECOVERY_AAD, b"rustremote:recovery");
        assert_eq!(super::credential_aad("x"), b"rustremote:credential:x");
    }
}
