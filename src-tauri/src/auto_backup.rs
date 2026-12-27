//! Automatic encrypted backups (`.rustbackup`) while the vault is unlocked.
//!
//! The backup password is its own secret: it is stored in the vault's
//! `credentials` table, encrypted with the master key like any connection
//! password, and is never written to `app_kv`, the logs or the backup itself.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use rustremote_core::app_settings::BackupFrequency;
use rustremote_core::settings::CredentialRef;
use rustremote_crypto::SecretString;
use rustremote_storage::backup::{seal_backup, BackupCounts};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::backup_file;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Only files with this prefix, a timestamp and [`FILE_EXT`] are ever pruned.
const FILE_PREFIX: &str = "rustremote-auto-";
const FILE_EXT: &str = ".rustbackup";
const STAMP_FORMAT: &str = "%Y-%m-%d_%H-%M-%S";
/// Vault credential holding the backup password. No tree node refers to it,
/// so it is not part of the backup payload.
const PASSWORD_REF: &str = "app:auto-backup";
/// `app_kv` entry with the outcome of the last runs (no secrets).
const STATE_KEY: &str = "backup.auto";
/// Stored as the error when no backup password is set; the UI translates it.
const NO_PASSWORD: &str = "no_password";
/// The same for a written backup that cannot be opened again.
const UNREADABLE: &str = "unreadable";

/// Wait after the start, so a backup does not compete with opening the app.
const START_DELAY: Duration = Duration::from_secs(60);
/// Pause between "is a backup due?" checks.
const CHECK_INTERVAL: Duration = Duration::from_secs(60);
/// Pause after a failed run (missing folder, full disk, ...).
const RETRY_INTERVAL: Duration = Duration::from_secs(30 * 60);

/// Outcome of the last runs, shown in the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupState {
    /// Unix time (seconds) of the last successful backup.
    pub last_success: Option<i64>,
    /// File written by it.
    pub last_file: Option<String>,
    /// Hosts and folders found when that file was opened again after writing;
    /// `None` for backups of versions that did not check.
    pub last_hosts: Option<usize>,
    /// See `last_hosts`.
    pub last_folders: Option<usize>,
    /// Unix time of the last failure, cleared by the next success.
    pub last_error_at: Option<i64>,
    /// Its message, `no_password` or `unreadable`.
    pub last_error: Option<String>,
}

/// Whether a new backup is due: a new local day (daily) or seven days later
/// (weekly). A last run in the future means the clock was changed: due.
pub fn is_due(last: Option<NaiveDate>, today: NaiveDate, frequency: BackupFrequency) -> bool {
    let Some(last) = last else { return true };
    let days = (today - last).num_days();
    let wanted = match frequency {
        BackupFrequency::Daily => 1,
        BackupFrequency::Weekly => 7,
    };
    days < 0 || days >= wanted
}

fn local_date(unix_secs: i64) -> Option<NaiveDate> {
    DateTime::from_timestamp(unix_secs, 0).map(|t| t.with_timezone(&Local).date_naive())
}

/// File name for a backup taken at `at`.
pub fn file_name(at: NaiveDateTime) -> String {
    format!("{FILE_PREFIX}{}{FILE_EXT}", at.format(STAMP_FORMAT))
}

/// Timestamp of a file this module wrote; `None` for every other name.
fn parse_file_name(name: &str) -> Option<NaiveDateTime> {
    let stamp = name.strip_prefix(FILE_PREFIX)?.strip_suffix(FILE_EXT)?;
    let at = NaiveDateTime::parse_from_str(stamp, STAMP_FORMAT).ok()?;
    // chrono also accepts unpadded numbers; ours are always padded.
    (file_name(at) == name).then_some(at)
}

/// Backup folder: the configured one, else `backups/` in the app data folder.
pub fn backup_dir(configured: Option<&str>, app_data: &Path) -> PathBuf {
    match configured.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => app_data.join("backups"),
    }
}

/// Write `bytes` to a temporary file in `dir` and rename it to `name`, so a
/// crash or a full disk never leaves a half-written backup under that name.
pub fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let target = dir.join(name);
    let temp = dir.join(format!("{name}.{}.tmp", uuid::Uuid::new_v4()));
    let written = (|| {
        let mut file = crate::private_files::options()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)
    })();
    if let Err(err) = written {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(target)
}

/// Delete the oldest automatic backups in `dir` beyond `keep`. `newest` (the
/// file just written) always stays; files with any other name are not touched.
pub fn prune(dir: &Path, keep: usize, newest: &Path) -> io::Result<usize> {
    let mut old: Vec<(NaiveDateTime, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path == newest || !entry.file_type()?.is_file() {
            continue;
        }
        if let Some(at) = entry.file_name().to_str().and_then(parse_file_name) {
            old.push((at, path));
        }
    }
    old.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut removed = 0;
    for (_, path) in old.into_iter().skip(keep.saturating_sub(1)) {
        fs::remove_file(path)?;
        removed += 1;
    }
    Ok(removed)
}

/// Outcome of the last runs.
pub fn load_state(vault: &Vault) -> AppResult<BackupState> {
    Ok(vault
        .get_value(STATE_KEY)?
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

fn save_state(vault: &Vault, state: &BackupState) -> AppResult<()> {
    let json = serde_json::to_string(state).map_err(|err| AppError::Invalid(err.to_string()))?;
    Ok(vault.set_value(STATE_KEY, &json)?)
}

fn password_ref() -> CredentialRef {
    CredentialRef(PASSWORD_REF.into())
}

/// Whether a backup password is stored (works while locked).
pub fn has_password(vault: &Vault) -> AppResult<bool> {
    Ok(vault.list_credential_refs()?.contains(&password_ref()))
}

/// Store the backup password, encrypted with the vault's master key.
pub fn set_password(vault: &Vault, password: &SecretString) -> AppResult<()> {
    Ok(vault.put_credential(&password_ref(), password)?)
}

type VaultSlot = Arc<Mutex<Option<Vault>>>;

/// Write one backup into `dir` and record the outcome. With `keep`, older
/// automatic backups beyond that number are removed afterwards.
///
/// The vault is only borrowed to read from it: key derivation and file access
/// (possibly a slow network folder) run without holding its lock.
pub async fn run(
    slot: VaultSlot,
    guard: &tokio::sync::Mutex<()>,
    dir: PathBuf,
    keep: Option<usize>,
) -> AppResult<BackupState> {
    let _running = guard.lock().await;
    let result = write_backup(Arc::clone(&slot), dir, keep).await;
    let now = Local::now().timestamp();
    let failure = match &result {
        Ok(_) => None,
        // Locked in the meantime: not a failed backup, the next check retries.
        Err(AppError::VaultClosed) => return Err(AppError::VaultClosed),
        Err(AppError::PasswordRequired) => Some(NO_PASSWORD.to_owned()),
        Err(err @ AppError::BackupUnreadable(_)) => {
            tracing::warn!("{err}");
            Some(UNREADABLE.to_owned())
        }
        Err(err) => Some(err.to_string()),
    };
    if let Some(message) = &failure {
        tracing::warn!("automatic backup failed: {message}");
    }
    with_vault(slot, move |vault| {
        let mut state = load_state(vault)?;
        match result {
            Ok((path, counts)) => {
                state = BackupState {
                    last_success: Some(now),
                    last_file: Some(path.display().to_string()),
                    last_hosts: Some(counts.hosts),
                    last_folders: Some(counts.folders),
                    ..BackupState::default()
                };
            }
            Err(_) => {
                state.last_error_at = Some(now);
                state.last_error = failure;
            }
        }
        save_state(vault, &state)?;
        Ok(state)
    })
    .await
}

/// Open the new backup again. One that does not open is removed, so that it
/// never counts as one of the backups to keep.
fn check_or_remove(path: &Path, password: &SecretString, written: BackupCounts) -> AppResult<()> {
    backup_file::check(path, password, written).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })
}

async fn write_backup(
    slot: VaultSlot,
    dir: PathBuf,
    keep: Option<usize>,
) -> AppResult<(PathBuf, BackupCounts)> {
    let (payload, password) = with_vault(slot, |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        let password = vault
            .get_credential(&password_ref())?
            .ok_or(AppError::PasswordRequired)?;
        Ok((vault.backup_payload()?, password))
    })
    .await?;
    tokio::task::spawn_blocking(move || {
        let bytes = seal_backup(&payload, &password)?;
        let name = file_name(Local::now().naive_local());
        let counts = payload.counts();
        let path =
            write_atomic(&dir, &name, &bytes).map_err(|err| AppError::Io(err.to_string()))?;
        check_or_remove(&path, &password, counts)?;
        if let Some(keep) = keep {
            // The new backup is safe; failing to clean up is not a failed backup.
            if let Err(err) = prune(&dir, keep, &path) {
                tracing::warn!("old automatic backups were not removed: {err}");
            }
        }
        Ok((path, counts))
    })
    .await?
}

/// Folder and retention when a backup is due right now, else `None`.
async fn due_now(slot: VaultSlot, app_data: PathBuf) -> AppResult<Option<(PathBuf, usize)>> {
    with_vault(slot, move |vault| {
        if !vault.is_unlocked() {
            return Ok(None);
        }
        let settings = vault.load_app_settings()?.backup;
        if !settings.enabled {
            return Ok(None);
        }
        let last = load_state(vault)?.last_success.and_then(local_date);
        if !is_due(last, Local::now().date_naive(), settings.frequency) {
            return Ok(None);
        }
        let keep = usize::try_from(settings.keep).unwrap_or(usize::MAX);
        Ok(Some((backup_dir(settings.dir.as_deref(), &app_data), keep)))
    })
    .await
}

/// Start the background check. Errors are logged and never stop the app.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(START_DELAY).await;
        loop {
            tokio::time::sleep(tick(&app).await).await;
        }
    });
}

/// One check; returns how long to wait for the next one.
async fn tick(app: &AppHandle) -> Duration {
    let Ok(app_data) = app.path().app_data_dir() else {
        return RETRY_INTERVAL;
    };
    let state = app.state::<AppState>();
    let slot = state.vault_slot();
    // An unopened vault is an error here too: just look again later.
    let Ok(Some((dir, keep))) = due_now(Arc::clone(&slot), app_data).await else {
        return CHECK_INTERVAL;
    };
    match run(slot, state.backup_guard(), dir, Some(keep)).await {
        Ok(outcome) if outcome.last_error.is_none() => CHECK_INTERVAL,
        _ => RETRY_INTERVAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_crypto::KdfParams;
    use rustremote_storage::backup::open_backup;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, STAMP_FORMAT).unwrap()
    }

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("rustremote-backup-{}", uuid::Uuid::new_v4()))
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn due_dates() {
        use BackupFrequency::{Daily, Weekly};
        let today = day("2026-03-01");
        assert!(is_due(None, today, Daily));
        assert!(is_due(None, today, Weekly));
        assert!(!is_due(Some(today), today, Daily));
        assert!(is_due(Some(day("2026-02-28")), today, Daily));
        assert!(!is_due(Some(day("2026-02-23")), today, Weekly));
        assert!(is_due(Some(day("2026-02-22")), today, Weekly));
        // Clock set back after the last backup.
        assert!(is_due(Some(day("2027-01-01")), today, Weekly));
    }

    #[test]
    fn only_own_file_names_are_recognized() {
        let name = file_name(at("2026-01-02_03-04-05"));
        assert_eq!(name, "rustremote-auto-2026-01-02_03-04-05.rustbackup");
        assert_eq!(parse_file_name(&name), Some(at("2026-01-02_03-04-05")));
        for other in [
            "rustremote.rustbackup",
            "rustremote-auto-.rustbackup",
            "rustremote-auto-2026-01-02.rustbackup",
            "rustremote-auto-2026-1-2_3-4-5.rustbackup",
            "rustremote-auto-2026-01-02_03-04-05 (1).rustbackup",
            "rustremote-auto-2026-01-02_03-04-05.rustbackup.bak",
            "my-rustremote-auto-2026-01-02_03-04-05.rustbackup",
        ] {
            assert_eq!(parse_file_name(other), None, "{other}");
        }
    }

    #[test]
    fn prune_keeps_the_newest_and_foreign_files() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).unwrap();
        let mut newest = PathBuf::new();
        for d in 1..=5 {
            newest = dir.join(file_name(at(&format!("2026-01-0{d}_10-00-00"))));
            fs::write(&newest, b"x").unwrap();
        }
        fs::write(dir.join("rustremote.rustbackup"), b"mine").unwrap();
        fs::write(dir.join("notes.txt"), b"mine").unwrap();
        // A folder that happens to match is left alone as well.
        fs::create_dir(dir.join(file_name(at("2020-01-01_00-00-00")))).unwrap();

        assert_eq!(prune(&dir, 2, &newest).unwrap(), 3);
        assert_eq!(
            names(&dir),
            [
                "notes.txt",
                "rustremote-auto-2020-01-01_00-00-00.rustbackup",
                "rustremote-auto-2026-01-04_10-00-00.rustbackup",
                "rustremote-auto-2026-01-05_10-00-00.rustbackup",
                "rustremote.rustbackup",
            ]
        );
        assert_eq!(prune(&dir, 2, &newest).unwrap(), 0);
        // The file just written stays even if its stamp is the oldest.
        let first = dir.join(file_name(at("2025-01-01_00-00-00")));
        fs::write(&first, b"x").unwrap();
        prune(&dir, 1, &first).unwrap();
        assert!(first.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn atomic_write_leaves_no_partial_files() {
        let dir = temp_dir().join("nested");
        let path = write_atomic(&dir, "a.rustbackup", b"one").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one");
        assert_eq!(names(&dir), ["a.rustbackup"]);

        // The rename fails (the target is a folder): the temp file is removed.
        fs::create_dir(dir.join("b.rustbackup")).unwrap();
        fs::write(dir.join("b.rustbackup/keep"), b"").unwrap();
        assert!(write_atomic(&dir, "b.rustbackup", b"two").is_err());
        assert_eq!(names(&dir), ["a.rustbackup", "b.rustbackup"]);

        // A folder that cannot be created is an error, not a panic.
        assert!(write_atomic(&path.join("sub"), "c", b"x").is_err());
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn default_dir_is_backups_under_app_data() {
        let base = Path::new("/data");
        assert_eq!(backup_dir(None, base), base.join("backups"));
        assert_eq!(backup_dir(Some(" "), base), base.join("backups"));
        assert_eq!(backup_dir(Some("/x"), base), PathBuf::from("/x"));
    }

    #[test]
    fn a_backup_that_does_not_open_is_removed_and_the_older_one_stays() {
        let dir = temp_dir();
        let older = write_atomic(&dir, &file_name(at("2026-01-01_10-00-00")), b"old").unwrap();
        let new = write_atomic(&dir, &file_name(at("2026-01-02_10-00-00")), b"RRBAC").unwrap();
        let result = check_or_remove(&new, &SecretString::new("x"), BackupCounts::default());
        assert!(matches!(result, Err(AppError::BackupUnreadable(_))));
        assert!(older.exists() && !new.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn run_writes_an_openable_backup_and_records_failures() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(
                &SecretString::new("master-password"),
                KdfParams::with_costs(1024, 1, 1, [7; 16]),
            )
            .unwrap();
        let mut tree = vault.load_tree().unwrap();
        tree.add_folder(None, "Production").unwrap();
        vault.save_tree(&tree).unwrap();
        let slot = Arc::new(Mutex::new(Some(vault)));
        let guard = tokio::sync::Mutex::new(());
        let dir = temp_dir();

        // No password yet: nothing is written, the reason is kept.
        let out = run(Arc::clone(&slot), &guard, dir.clone(), Some(5))
            .await
            .unwrap();
        assert_eq!(out.last_error.as_deref(), Some(NO_PASSWORD));
        assert!(out.last_success.is_none() && !dir.exists());

        let secret = SecretString::new("backup-password");
        with_vault(Arc::clone(&slot), move |v| set_password(v, &secret))
            .await
            .unwrap();
        let out = run(Arc::clone(&slot), &guard, dir.clone(), Some(5))
            .await
            .unwrap();
        assert_eq!((&out.last_error, out.last_error_at), (&None, None));
        assert_eq!((out.last_hosts, out.last_folders), (Some(0), Some(1)));
        let bytes = fs::read(out.last_file.unwrap()).unwrap();
        let back = open_backup(&bytes, &SecretString::new("backup-password")).unwrap();
        assert_eq!(back.tree, tree);
        // The backup password is not in the backup, nor in plain app values.
        assert!(back.credentials.is_empty());
        with_vault(Arc::clone(&slot), |v| {
            assert!(!v.get_value(STATE_KEY)?.unwrap().contains("backup-password"));
            v.lock();
            Ok(())
        })
        .await
        .unwrap();

        // Locked: refused.
        let out = run(Arc::clone(&slot), &guard, dir.clone(), Some(5)).await;
        assert!(matches!(out, Err(AppError::VaultClosed)));
        assert_eq!(names(&dir).len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
