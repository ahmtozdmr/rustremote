//! Opening the vault with Windows Hello instead of typing the master password.
//!
//! The vault key is kept a second time, encrypted with a key that only Windows
//! Hello can produce again (made by the app from a signature). That key itself
//! never reaches the file in the clear. The master password stays what opens
//! the vault: whatever happens to this record, [`Vault::unlock`] does not
//! depend on it.
//!
//! The level and the time of the last master password are bound to the encrypted
//! key, so they cannot be edited in the file. They are rules of this app, though:
//! somebody who gets Hello's approval outside of it is not held back by them.

use rusqlite::params;
use rustremote_crypto::{decrypt, encrypt, MasterKey, SecretString};
use serde::{Deserialize, Serialize};

use crate::error::{Result, StorageError};
use crate::vault::{unix_timestamp_secs, Vault};

/// Days after which the master password is asked for again.
pub const PASSWORD_EVERY_DAYS: i64 = 14;
/// Failures in a row after which only the master password opens the vault.
pub const MAX_FAILURES: u32 = 3;

/// `app_kv` key of the record. Backups and exports take their parts by name and
/// never this one: it is of no use on another computer.
pub(crate) const HELLO_KV: &str = "hello";
/// `app_kv` key of the name of the Windows key. Outlives the record, so that
/// the app can delete the key when the record is gone.
pub(crate) const HELLO_KEY_KV: &str = "hello.key";

/// How far the clock may be behind the time of the last master password.
const CLOCK_TOLERANCE_SECS: i64 = 24 * 60 * 60;

/// When Windows Hello may open the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelloLevel {
    /// Only after the master password was typed since the app was started.
    Lock,
    /// Also right after the app was started.
    Start,
}

/// Whether Windows Hello can open the vault now, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HelloState {
    /// Not turned on.
    Off,
    /// Can be used.
    Ready,
    /// [`HelloLevel::Lock`], and the app was started again.
    Restarted,
    /// The master password was not typed for [`PASSWORD_EVERY_DAYS`].
    PasswordDue,
    /// Failed [`MAX_FAILURES`] times in a row.
    Failed,
    /// Does not fit this vault or this Windows any more; must be turned on again.
    Broken,
}

/// What the app needs to ask Windows Hello for the key again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloRequest {
    /// Name of the key in Windows.
    pub key_name: String,
    /// What Windows signs.
    pub challenge: Vec<u8>,
    /// Random bytes that go into the key, encrypted by Windows for this user.
    pub user_part: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize)]
struct HelloRecord {
    #[serde(flatten)]
    request: HelloRequest,
    level: HelloLevel,
    /// When the master password was typed last (Unix seconds).
    password_at: i64,
    /// Master key encrypted with the Hello key.
    wrapped_master: Vec<u8>,
    /// Hello key encrypted with the master key, to write a new time or level.
    wrapped_hello: Vec<u8>,
    #[serde(default)]
    failures: u32,
    #[serde(default)]
    broken: bool,
}

/// Binds the encrypted keys to the rules they were stored with.
fn aad(record: &HelloRecord) -> Vec<u8> {
    format!(
        "rustremote:hello:{:?}:{}:{}",
        record.level, record.password_at, record.request.key_name
    )
    .into_bytes()
}

impl HelloRecord {
    /// Encrypt both keys anew, for a new time or level.
    fn seal(&mut self, master: &MasterKey, hello: &MasterKey) -> Result<()> {
        let aad = aad(self);
        self.wrapped_master = encrypt(hello, master.as_bytes(), &aad)?;
        self.wrapped_hello = encrypt(master, hello.as_bytes(), &aad)?;
        Ok(())
    }

    /// The Hello key, for somebody who has the master key.
    fn hello_key(&self, master: &MasterKey) -> Result<MasterKey> {
        let bytes = decrypt(master, &self.wrapped_hello, &aad(self))?;
        Ok(MasterKey::from_slice(&bytes)?)
    }

    fn master_key(&self, hello: &MasterKey) -> Result<MasterKey> {
        let bytes = decrypt(hello, &self.wrapped_master, &aad(self))?;
        Ok(MasterKey::from_slice(&bytes)?)
    }
}

impl Vault {
    /// Turn Windows Hello on, or on again with a new key.
    pub fn enable_hello(
        &mut self,
        password: &SecretString,
        level: HelloLevel,
        request: HelloRequest,
        hello: &MasterKey,
    ) -> Result<()> {
        if self.is_passwordless()? {
            return Err(StorageError::HelloNeedsPassword);
        }
        let master = self.check_password(password)?;
        let mut record = HelloRecord {
            request,
            level,
            password_at: unix_timestamp_secs(),
            wrapped_master: Vec::new(),
            wrapped_hello: Vec::new(),
            failures: 0,
            broken: false,
        };
        record.seal(&master, hello)?;
        self.set_value(HELLO_KEY_KV, &record.request.key_name)?;
        self.store_hello(&record)
    }

    /// Change when Windows Hello may open the vault.
    pub fn set_hello_level(&mut self, password: &SecretString, level: HelloLevel) -> Result<()> {
        let master = self.check_password(password)?;
        self.reseal_hello(&master, |record| {
            record.level = level;
            record.password_at = unix_timestamp_secs();
        })
    }

    /// Turn Windows Hello off. The key in Windows is for the app to delete, see
    /// [`Self::hello_leftover`].
    pub fn disable_hello(&mut self) -> Result<()> {
        self.conn
            .execute("DELETE FROM app_kv WHERE key = ?1", params![HELLO_KV])?;
        Ok(())
    }

    /// Whether Windows Hello can open the vault now, and the level it is set to.
    pub fn hello_state(&self) -> (HelloState, Option<HelloLevel>) {
        self.hello_state_at(unix_timestamp_secs())
    }

    fn hello_state_at(&self, now: i64) -> (HelloState, Option<HelloLevel>) {
        let record = match self.load_hello() {
            Ok(Some(record)) => record,
            Ok(None) => return (HelloState::Off, None),
            Err(_) => return (HelloState::Broken, None),
        };
        let age = now.saturating_sub(record.password_at);
        let state = if record.broken {
            HelloState::Broken
        } else if record.failures >= MAX_FAILURES {
            HelloState::Failed
        } else if !(-CLOCK_TOLERANCE_SECS..PASSWORD_EVERY_DAYS * 24 * 60 * 60).contains(&age) {
            HelloState::PasswordDue
        } else if record.level == HelloLevel::Lock && !self.password_typed {
            HelloState::Restarted
        } else {
            HelloState::Ready
        };
        (state, Some(record.level))
    }

    /// What to ask Windows Hello for; `None` unless it is [`HelloState::Ready`].
    pub fn hello_request(&self) -> Option<HelloRequest> {
        if self.hello_state().0 != HelloState::Ready {
            return None;
        }
        self.load_hello().ok().flatten().map(|r| r.request)
    }

    /// Unlock with the key made from the answer of Windows Hello. One that does
    /// not fit marks the record as broken.
    pub fn unlock_with_hello(&mut self, hello: &MasterKey) -> Result<()> {
        if self.hello_state().0 != HelloState::Ready {
            return Err(StorageError::HelloNotReady);
        }
        let mut record = self.load_hello()?.ok_or(StorageError::HelloNotReady)?;
        let opened = record
            .master_key(hello)
            .and_then(|master| self.unlock_with_key(master));
        if opened.is_err() {
            self.hello_failed(true)?;
            return Err(StorageError::HelloBroken);
        }
        if record.failures > 0 {
            record.failures = 0;
            // The vault is open; the count is not worth an error.
            let _ = self.store_hello(&record);
        }
        Ok(())
    }

    /// Windows Hello gave no key. `lost`: and never will again.
    pub fn hello_failed(&mut self, lost: bool) -> Result<()> {
        let Ok(Some(mut record)) = self.load_hello() else {
            return Ok(());
        };
        record.failures = record.failures.saturating_add(1);
        record.broken |= lost;
        self.store_hello(&record)
    }

    /// Name of the Windows key made last, also when its record is gone.
    pub fn hello_key_name(&self) -> Option<String> {
        self.get_value(HELLO_KEY_KV).ok().flatten()
    }

    /// Name of a Windows key that belongs to no record any more.
    pub fn hello_leftover(&self) -> Option<String> {
        match self.get_value(HELLO_KV) {
            Ok(None) => self.hello_key_name(),
            _ => None,
        }
    }

    /// The Windows key of [`Self::hello_leftover`] is deleted.
    pub fn forget_hello_key(&mut self) -> Result<()> {
        self.conn
            .execute("DELETE FROM app_kv WHERE key = ?1", params![HELLO_KEY_KV])?;
        Ok(())
    }

    /// The master password was typed: the days start again and failures are
    /// forgotten. Never an error, because the password alone opens the vault.
    pub(crate) fn hello_password_typed(&self, master: &MasterKey) {
        let _ = self.reseal_hello(master, |record| {
            record.password_at = unix_timestamp_secs();
            record.failures = 0;
        });
    }

    fn reseal_hello(
        &self,
        master: &MasterKey,
        change: impl FnOnce(&mut HelloRecord),
    ) -> Result<()> {
        let mut record = self.load_hello()?.ok_or(StorageError::HelloNotReady)?;
        if record.broken {
            return Err(StorageError::HelloBroken);
        }
        match record.hello_key(master) {
            Ok(hello) => {
                change(&mut record);
                record.seal(master, &hello)?;
            }
            // Edited, or left from before a change of the master password.
            Err(_) => record.broken = true,
        }
        self.store_hello(&record)?;
        if record.broken {
            return Err(StorageError::HelloBroken);
        }
        Ok(())
    }

    fn load_hello(&self) -> Result<Option<HelloRecord>> {
        Ok(match self.get_value(HELLO_KV)? {
            Some(json) => Some(serde_json::from_str(&json)?),
            None => None,
        })
    }

    fn store_hello(&self, record: &HelloRecord) -> Result<()> {
        self.set_value(HELLO_KV, &serde_json::to_string(record)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::settings::CredentialRef;
    use rustremote_crypto::KdfParams;

    const DAY: i64 = 24 * 60 * 60;

    fn params() -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [7; 16])
    }

    fn pw(text: &str) -> SecretString {
        SecretString::new(text)
    }

    fn request() -> HelloRequest {
        HelloRequest {
            key_name: "RustRemote-test".into(),
            challenge: vec![1; 32],
            user_part: vec![2; 32],
        }
    }

    fn secret_ref() -> CredentialRef {
        CredentialRef("conn:a".into())
    }

    /// An unlocked vault with one password in it and Hello turned on.
    fn vault_with(level: HelloLevel) -> (Vault, MasterKey) {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&pw("master-pw"), params())
            .unwrap();
        vault.put_credential(&secret_ref(), &pw("s3cret")).unwrap();
        let hello = MasterKey::generate();
        vault
            .enable_hello(&pw("master-pw"), level, request(), &hello)
            .unwrap();
        (vault, hello)
    }

    fn state(vault: &Vault) -> HelloState {
        vault.hello_state().0
    }

    fn assert_password_opens(vault: &mut Vault) {
        vault.lock();
        vault.unlock(&pw("master-pw")).unwrap();
        let secret = vault.get_credential(&secret_ref()).unwrap().unwrap();
        assert_eq!(secret.expose(), "s3cret");
    }

    /// The app was started again: same file, nothing in memory.
    fn restart(vault: Vault) -> Vault {
        let mut fresh = Vault::open_in_memory().unwrap();
        fresh.conn = vault.conn;
        fresh
    }

    fn edit_record(vault: &Vault, change: impl FnOnce(&mut serde_json::Value)) {
        let mut record =
            serde_json::from_str(&vault.get_value(HELLO_KV).unwrap().unwrap()).unwrap();
        change(&mut record);
        vault.set_value(HELLO_KV, &record.to_string()).unwrap();
    }

    #[test]
    fn hello_opens_the_locked_vault() {
        let (mut vault, hello) = vault_with(HelloLevel::Lock);
        vault.lock();
        assert_eq!(state(&vault), HelloState::Ready);
        assert_eq!(vault.hello_request(), Some(request()));
        vault.unlock_with_hello(&hello).unwrap();
        let secret = vault.get_credential(&secret_ref()).unwrap().unwrap();
        assert_eq!(secret.expose(), "s3cret");
    }

    #[test]
    fn a_wrong_hello_key_opens_nothing_and_the_password_still_does() {
        let (mut vault, _) = vault_with(HelloLevel::Lock);
        vault.lock();
        assert!(matches!(
            vault.unlock_with_hello(&MasterKey::generate()),
            Err(StorageError::HelloBroken)
        ));
        assert!(!vault.is_unlocked());
        assert_eq!(state(&vault), HelloState::Broken);
        assert_eq!(vault.hello_request(), None);
        assert_password_opens(&mut vault);
        // Typing the password does not repair it.
        assert_eq!(state(&vault), HelloState::Broken);
    }

    #[test]
    fn the_password_opens_the_vault_whatever_the_record_holds() {
        for junk in ["", "{", "null", "[]", "{\"key_name\":\"x\"}", "\u{0}"] {
            let (mut vault, hello) = vault_with(HelloLevel::Start);
            vault.set_value(HELLO_KV, junk).unwrap();
            vault.lock();
            assert_eq!(state(&vault), HelloState::Broken, "{junk:?}");
            assert!(vault.unlock_with_hello(&hello).is_err());
            assert!(!vault.is_unlocked());
            assert_password_opens(&mut vault);
        }
        for field in ["wrapped_master", "wrapped_hello", "challenge", "user_part"] {
            let (mut vault, _) = vault_with(HelloLevel::Start);
            edit_record(&vault, |record| {
                record[field] = serde_json::json!([1, 2, 3])
            });
            assert_password_opens(&mut vault);
        }
    }

    #[test]
    fn the_password_opens_the_vault_when_the_record_cannot_be_written() {
        let (mut vault, _) = vault_with(HelloLevel::Start);
        vault.conn.pragma_update(None, "query_only", "ON").unwrap();
        assert_password_opens(&mut vault);
    }

    #[test]
    fn hello_can_be_turned_on_again_over_a_broken_record() {
        let (mut vault, _) = vault_with(HelloLevel::Start);
        vault.set_value(HELLO_KV, "{").unwrap();
        let hello = MasterKey::generate();
        vault
            .enable_hello(&pw("master-pw"), HelloLevel::Start, request(), &hello)
            .unwrap();
        vault.lock();
        vault.unlock_with_hello(&hello).unwrap();
    }

    #[test]
    fn turning_it_on_needs_the_master_password() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&pw("master-pw"), params())
            .unwrap();
        let key = MasterKey::generate();
        assert!(matches!(
            vault.enable_hello(&pw("wrong"), HelloLevel::Start, request(), &key),
            Err(StorageError::WrongPassword)
        ));
        assert_eq!(state(&vault), HelloState::Off);
    }

    #[test]
    fn a_vault_without_master_password_gets_no_hello() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize_passwordless_with_params(params()).unwrap();
        // Even with the built-in secret, which is in the source code.
        assert!(matches!(
            vault.enable_hello(
                &pw("rustremote-passwordless-mode"),
                HelloLevel::Start,
                request(),
                &MasterKey::generate()
            ),
            Err(StorageError::HelloNeedsPassword)
        ));
    }

    #[test]
    fn after_a_restart_the_lock_level_wants_the_password_once() {
        let (vault, hello) = vault_with(HelloLevel::Lock);
        let mut vault = restart(vault);
        assert_eq!(state(&vault), HelloState::Restarted);
        assert!(vault.unlock_with_hello(&hello).is_err());
        assert!(!vault.is_unlocked());
        assert_password_opens(&mut vault);
        vault.lock();
        vault.unlock_with_hello(&hello).unwrap();
    }

    #[test]
    fn the_start_level_opens_after_a_restart() {
        let (vault, hello) = vault_with(HelloLevel::Start);
        let mut vault = restart(vault);
        assert_eq!(state(&vault), HelloState::Ready);
        vault.unlock_with_hello(&hello).unwrap();
    }

    #[test]
    fn the_password_is_due_after_fourteen_days_or_when_the_clock_goes_back() {
        let (vault, _) = vault_with(HelloLevel::Start);
        let now = unix_timestamp_secs();
        let at = |time| vault.hello_state_at(time).0;
        assert_eq!(at(now + 13 * DAY), HelloState::Ready);
        assert_eq!(at(now + 14 * DAY + 60), HelloState::PasswordDue);
        assert_eq!(at(now - 60), HelloState::Ready);
        assert_eq!(at(now - 2 * DAY), HelloState::PasswordDue);
    }

    #[test]
    fn typing_the_password_starts_the_fourteen_days_again_and_hello_does_not() {
        let (mut vault, hello) = vault_with(HelloLevel::Start);
        let old = unix_timestamp_secs() - 10 * DAY;
        let master = vault.check_password(&pw("master-pw")).unwrap();
        vault
            .reseal_hello(&master, |record| record.password_at = old)
            .unwrap();
        vault.lock();
        vault.unlock_with_hello(&hello).unwrap();
        let due = old + 14 * DAY + 60;
        assert_eq!(vault.hello_state_at(due).0, HelloState::PasswordDue);
        assert_password_opens(&mut vault);
        assert_eq!(vault.hello_state_at(due).0, HelloState::Ready);
        vault.lock();
        vault.unlock_with_hello(&hello).unwrap();
    }

    #[test]
    fn time_and_level_cannot_be_edited_in_the_file() {
        let (vault, hello) = vault_with(HelloLevel::Lock);
        let mut vault = restart(vault);
        edit_record(&vault, |record| record["level"] = "start".into());
        assert!(matches!(
            vault.unlock_with_hello(&hello),
            Err(StorageError::HelloBroken)
        ));
        assert!(!vault.is_unlocked());

        let (mut vault, hello) = vault_with(HelloLevel::Start);
        vault.lock();
        edit_record(&vault, |record| {
            record["password_at"] = (unix_timestamp_secs() - DAY).into();
        });
        assert!(vault.unlock_with_hello(&hello).is_err());
        assert!(!vault.is_unlocked());
    }

    #[test]
    fn three_failures_in_a_row_leave_only_the_password() {
        let (mut vault, hello) = vault_with(HelloLevel::Lock);
        vault.lock();
        vault.hello_failed(false).unwrap();
        vault.hello_failed(false).unwrap();
        assert_eq!(state(&vault), HelloState::Ready);
        // A success in between starts the count again.
        vault.unlock_with_hello(&hello).unwrap();
        vault.lock();
        for _ in 0..3 {
            vault.hello_failed(false).unwrap();
        }
        assert_eq!(state(&vault), HelloState::Failed);
        assert!(vault.unlock_with_hello(&hello).is_err());
        assert!(!vault.is_unlocked());
        assert_password_opens(&mut vault);
        assert_eq!(state(&vault), HelloState::Ready);
    }

    #[test]
    fn a_lost_windows_key_is_broken_at_once() {
        let (mut vault, _) = vault_with(HelloLevel::Start);
        vault.lock();
        vault.hello_failed(true).unwrap();
        assert_eq!(state(&vault), HelloState::Broken);
        assert_password_opens(&mut vault);
    }

    #[test]
    fn a_new_master_password_turns_hello_off() {
        let (mut vault, hello) = vault_with(HelloLevel::Start);
        vault
            .change_password_with_params(&pw("master-pw"), &pw("second-pw"), params())
            .unwrap();
        assert_eq!(state(&vault), HelloState::Off);
        assert!(vault.get_value(HELLO_KV).unwrap().is_none());
        vault.lock();
        assert!(vault.unlock_with_hello(&hello).is_err());
        assert_eq!(vault.hello_leftover().as_deref(), Some("RustRemote-test"));
        vault.forget_hello_key().unwrap();
        assert_eq!(vault.hello_leftover(), None);
    }

    #[test]
    fn a_record_from_before_a_password_change_opens_nothing() {
        // Version 0.3.0 changes the password without knowing the record.
        let (mut vault, hello) = vault_with(HelloLevel::Start);
        let old = vault.get_value(HELLO_KV).unwrap().unwrap();
        vault
            .change_password_with_params(&pw("master-pw"), &pw("second-pw"), params())
            .unwrap();
        vault.set_value(HELLO_KV, &old).unwrap();
        vault.lock();
        assert!(matches!(
            vault.unlock_with_hello(&hello),
            Err(StorageError::HelloBroken)
        ));
        assert!(!vault.is_unlocked());
        vault.unlock(&pw("second-pw")).unwrap();
        assert_eq!(state(&vault), HelloState::Broken);
    }

    #[test]
    fn the_level_changes_with_the_master_password() {
        let (mut vault, hello) = vault_with(HelloLevel::Lock);
        assert!(matches!(
            vault.set_hello_level(&pw("wrong"), HelloLevel::Start),
            Err(StorageError::WrongPassword)
        ));
        vault
            .set_hello_level(&pw("master-pw"), HelloLevel::Start)
            .unwrap();
        let mut vault = restart(vault);
        assert_eq!(
            vault.hello_state(),
            (HelloState::Ready, Some(HelloLevel::Start))
        );
        vault.unlock_with_hello(&hello).unwrap();
    }

    #[test]
    fn turned_off_it_leaves_only_the_name_of_the_windows_key() {
        let (mut vault, hello) = vault_with(HelloLevel::Start);
        assert_eq!(vault.hello_leftover(), None);
        vault.disable_hello().unwrap();
        assert_eq!(vault.hello_state(), (HelloState::Off, None));
        assert_eq!(vault.hello_leftover().as_deref(), Some("RustRemote-test"));
        vault.lock();
        assert!(vault.unlock_with_hello(&hello).is_err());
        assert_password_opens(&mut vault);
    }

    #[test]
    fn neither_backups_nor_the_copy_made_by_a_reset_hold_the_record() {
        let (vault, _) = vault_with(HelloLevel::Start);
        let payload = serde_json::to_string(&vault.backup_payload().unwrap()).unwrap();
        assert!(!payload.contains("wrapped_master") && !payload.contains("RustRemote-test"));

        let dir = std::env::temp_dir().join(format!("rustremote-hello-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut vault = Vault::open(dir.join("v.db")).unwrap();
        vault
            .initialize_with_params(&pw("master-pw"), params())
            .unwrap();
        vault
            .enable_hello(
                &pw("master-pw"),
                HelloLevel::Start,
                request(),
                &MasterKey::generate(),
            )
            .unwrap();
        vault.reset(&dir.join("v.db.bak")).unwrap();
        assert_eq!(vault.hello_leftover().as_deref(), Some("RustRemote-test"));
        drop(vault);
        let mut copy = Vault::open(dir.join("v.db.bak")).unwrap();
        assert_eq!(state(&copy), HelloState::Off);
        copy.unlock(&pw("master-pw")).unwrap();
        drop(copy);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_recovery_code_needs_the_master_password() {
        let (vault, hello) = vault_with(HelloLevel::Start);
        let mut vault = restart(vault);
        vault.unlock_with_hello(&hello).unwrap();
        assert!(matches!(
            vault.check_password(&pw("wrong")),
            Err(StorageError::WrongPassword)
        ));
        vault.check_password(&pw("master-pw")).unwrap();
    }
}
