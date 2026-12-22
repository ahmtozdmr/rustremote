//! OS keyring abstraction with Windows Credential Manager and in-memory backends.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use zeroize::Zeroizing;

use crate::error::{CryptoError, Result};
use crate::secret::MasterKey;

/// Default service identifier used for OS keyring entries.
pub const KEYRING_SERVICE: &str = "RustRemote";

/// Default account name for storing the unlocked master key.
pub const MASTER_KEY_ACCOUNT: &str = "master-key";

/// Abstraction over secret storage backends (OS keyring or in-memory test mock).
pub trait KeyringStore: Send + Sync {
    /// Store or overwrite `secret` under `account`.
    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<()>;

    /// Fetch the secret stored under `account`, or `None` if absent.
    fn get_secret(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>>;

    /// Delete the secret stored under `account` (missing entries succeed).
    fn delete_secret(&self, account: &str) -> Result<()>;
}

/// Thread-safe in-memory [`KeyringStore`] for headless WSL development and tests.
#[derive(Default)]
pub struct MemoryKeyring {
    entries: Mutex<HashMap<String, Zeroizing<Vec<u8>>>>,
}

impl MemoryKeyring {
    /// Create an empty in-memory keyring.
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemoryKeyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.entries.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("MemoryKeyring")
            .field("entries", &count)
            .finish()
    }
}

impl KeyringStore for MemoryKeyring {
    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<()> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| CryptoError::Keyring("keyring lock poisoned".into()))?;
        map.insert(account.to_string(), Zeroizing::new(secret.to_vec()));
        Ok(())
    }

    fn get_secret(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let map = self
            .entries
            .lock()
            .map_err(|_| CryptoError::Keyring("keyring lock poisoned".into()))?;
        Ok(map.get(account).cloned())
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        let mut map = self
            .entries
            .lock()
            .map_err(|_| CryptoError::Keyring("keyring lock poisoned".into()))?;
        map.remove(account);
        Ok(())
    }
}

/// Production [`KeyringStore`] backed by Windows Credential Manager.
#[cfg(windows)]
#[derive(Debug, Clone)]
pub struct WindowsKeyring {
    service: String,
}

#[cfg(windows)]
impl WindowsKeyring {
    /// Create a Windows Credential Manager store scoped to `service`.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

#[cfg(windows)]
impl Default for WindowsKeyring {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE)
    }
}

#[cfg(windows)]
impl KeyringStore for WindowsKeyring {
    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<()> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|err| CryptoError::Keyring(err.to_string()))?;
        entry
            .set_secret(secret)
            .map_err(|err| CryptoError::Keyring(err.to_string()))
    }

    fn get_secret(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|err| CryptoError::Keyring(err.to_string()))?;
        match entry.get_secret() {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(CryptoError::Keyring(err.to_string())),
        }
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        let entry = keyring::Entry::new(&self.service, account)
            .map_err(|err| CryptoError::Keyring(err.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(CryptoError::Keyring(err.to_string())),
        }
    }
}

/// Persist the master key in `store` under [`MASTER_KEY_ACCOUNT`].
pub fn store_master_key(store: &dyn KeyringStore, key: &MasterKey) -> Result<()> {
    store.set_secret(MASTER_KEY_ACCOUNT, key.as_bytes())
}

/// Load the master key from `store`, validating exact 32-byte length.
pub fn load_master_key(store: &dyn KeyringStore) -> Result<Option<MasterKey>> {
    match store.get_secret(MASTER_KEY_ACCOUNT)? {
        Some(bytes) => Ok(Some(MasterKey::from_slice(&bytes)?)),
        None => Ok(None),
    }
}

/// Delete the stored master key from `store`.
pub fn clear_master_key(store: &dyn KeyringStore) -> Result<()> {
    store.delete_secret(MASTER_KEY_ACCOUNT)
}

#[cfg(test)]
mod tests {
    use super::{
        clear_master_key, load_master_key, store_master_key, KeyringStore, MemoryKeyring,
        MASTER_KEY_ACCOUNT,
    };
    use crate::error::CryptoError;
    use crate::secret::MasterKey;

    #[test]
    fn memory_keyring_crud_and_missing_delete() {
        let store = MemoryKeyring::new();
        assert!(store.get_secret("missing").expect("get").is_none());
        store.delete_secret("missing").expect("delete missing ok");

        store.set_secret("acct", b"secret-bytes").expect("set");
        let got = store.get_secret("acct").expect("get").expect("present");
        assert_eq!(got.as_slice(), b"secret-bytes");

        store.delete_secret("acct").expect("delete");
        assert!(store.get_secret("acct").expect("get").is_none());
    }

    #[test]
    fn master_key_helpers_round_trip_and_validate_length() {
        let store = MemoryKeyring::new();
        let key = MasterKey::generate();

        store_master_key(&store, &key).expect("store");
        let loaded = load_master_key(&store).expect("load").expect("present");
        assert_eq!(loaded.as_bytes(), key.as_bytes());

        clear_master_key(&store).expect("clear");
        assert!(load_master_key(&store).expect("load after clear").is_none());

        store
            .set_secret(MASTER_KEY_ACCOUNT, &[0u8; 10])
            .expect("store junk");
        let err = load_master_key(&store).expect_err("wrong length must fail");
        assert!(matches!(
            err,
            CryptoError::InvalidKeyLength {
                expected: 32,
                actual: 10
            }
        ));
    }
}
