//! First start of a beta: a copy of the vault, made before the beta opens it.
//!
//! A beta may store something in a way the stable version before it cannot
//! read. With the copy, going back stays possible.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use rustremote_core::update::Version;
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// `app_kv` entry: version of the app that opened the vault last. Stable
/// versions write it too, so a beta notices that it was replaced in between.
/// `Vault::reset` keeps it.
const LAST_VERSION_KEY: &str = "app.last_version";
/// `app_kv` entry: what the person has to be told, until they have seen it.
const NOTICE_KEY: &str = "beta.notice";
const PREFIX: &str = "rustremote-before-";
const EXTENSION: &str = ".db";
/// Copies kept.
const KEEP: usize = 2;
/// Age at which a copy goes: it still opens with the master password of its day,
/// and host names can be read in it if the vault was not encrypted yet.
const KEEP_TIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Shown once at the first start of a beta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BetaNotice {
    /// The beta.
    version: String,
    /// Path of the copy; `None` if it could not be made.
    copy: Option<String>,
}

/// Call before [`Vault::open`], which may already change the file.
pub fn before_open(dir: &Path, database: &Path, version: &str) -> Option<BetaNotice> {
    let beta = Version::parse(version).is_some_and(Version::is_beta);
    let last = Vault::peek_value(database, LAST_VERSION_KEY).unwrap_or_else(|err| {
        tracing::warn!("last version not readable: {err}");
        None
    });
    let notice = (beta && database.exists() && last.as_deref() != Some(version)).then(|| {
        let copy = dir.join(format!("{PREFIX}{version}{EXTENSION}"));
        let made = copy_vault(database, &copy);
        if let Err(err) = &made {
            tracing::warn!("the vault was not copied before {version}: {err}");
        }
        BetaNotice {
            version: version.to_owned(),
            copy: made.is_ok().then(|| copy.display().to_string()),
        }
    });
    if let Err(err) = prune(dir, SystemTime::now()) {
        tracing::warn!("old copies of the vault not removed: {err}");
    }
    notice
}

/// Call after [`Vault::open`] with the answer of [`before_open`].
pub fn after_open(vault: &Vault, version: &str, notice: Option<&BetaNotice>) -> AppResult<()> {
    if let Some(notice) = notice {
        vault.set_value(
            NOTICE_KEY,
            &serde_json::to_string(notice).unwrap_or_default(),
        )?;
        if notice.copy.is_none() {
            // Tried again at the next start.
            return Ok(());
        }
    }
    if vault.get_value(LAST_VERSION_KEY)?.as_deref() != Some(version) {
        vault.set_value(LAST_VERSION_KEY, version)?;
    }
    Ok(())
}

/// What is still to be told about the running version.
pub fn notice(vault: &Vault, version: &str) -> AppResult<Option<BetaNotice>> {
    Ok(vault
        .get_value(NOTICE_KEY)?
        .and_then(|text| serde_json::from_str::<BetaNotice>(&text).ok())
        .filter(|notice| notice.version == version))
}

/// The person has seen it.
pub fn notice_seen(vault: &Vault) -> AppResult<()> {
    Ok(vault.set_value(NOTICE_KEY, "")?)
}

/// A crash or a full disk leaves no half copy under the final name.
fn copy_vault(database: &Path, copy: &Path) -> AppResult<()> {
    let io = |err: io::Error| AppError::Io(err.to_string());
    let temp = copy.with_extension("tmp");
    let _ = fs::remove_file(&temp);
    let made = (|| {
        crate::private_files::write(&temp, b"").map_err(io)?;
        Vault::copy_file(database, &temp)?;
        fs::rename(&temp, copy).map_err(io)
    })();
    if made.is_err() {
        let _ = fs::remove_file(&temp);
    }
    made
}

/// Remove all but the newest copies, and those that are too old.
fn prune(dir: &Path, now: SystemTime) -> io::Result<()> {
    let mut copies: Vec<(SystemTime, PathBuf)> = Vec::new();
    let entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name().to_str().is_some_and(is_copy) {
            copies.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    copies.sort_by_key(|(made, _)| std::cmp::Reverse(*made));
    for (index, (made, path)) in copies.iter().enumerate() {
        // A date in the future means that the clock was changed: not old.
        let old = now.duration_since(*made).is_ok_and(|age| age > KEEP_TIME);
        if index >= KEEP || old {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Only files this module named are ever removed.
fn is_copy(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(EXTENSION))
        .and_then(Version::parse)
        .is_some_and(Version::is_beta)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("rr-beta-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn database(&self) -> PathBuf {
            self.0.join("rustremote.db")
        }

        /// A start of the app; the person writes `text` into the vault.
        fn start(&self, version: &str, text: &str) -> Option<BetaNotice> {
            let notice = before_open(&self.0, &self.database(), version);
            let vault = Vault::open(self.database()).unwrap();
            after_open(&vault, version, notice.as_ref()).unwrap();
            vault.set_value("text", text).unwrap();
            notice
        }

        fn text_in(&self, copy: &BetaNotice) -> Option<String> {
            Vault::peek_value(Path::new(copy.copy.as_ref().unwrap()), "text").unwrap()
        }

        fn copies(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.starts_with(PREFIX))
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_beta_copies_the_vault_once_before_it_opens_it() {
        let folder = Folder::new();
        assert_eq!(folder.start("0.3.6", "stable"), None);
        let first = folder.start("0.3.7-beta.1", "beta").unwrap();
        assert_eq!(folder.text_in(&first).as_deref(), Some("stable"));
        assert_eq!(folder.start("0.3.7-beta.1", "more"), None);
        assert_eq!(folder.text_in(&first).as_deref(), Some("stable"));
        // Back to the stable version and to the same beta again.
        assert_eq!(folder.start("0.3.6", "back"), None);
        let again = folder.start("0.3.7-beta.1", "beta").unwrap();
        assert_eq!(folder.text_in(&again).as_deref(), Some("back"));
        assert_eq!(folder.copies(), ["rustremote-before-0.3.7-beta.1.db"]);
    }

    #[test]
    fn a_new_vault_needs_no_copy() {
        let folder = Folder::new();
        assert_eq!(folder.start("0.3.7-beta.1", "new"), None);
        assert!(folder.copies().is_empty());
        // One used by a version that did not write its number does.
        let vault = Vault::open(folder.database()).unwrap();
        vault.set_value(LAST_VERSION_KEY, "").unwrap();
        drop(vault);
        assert!(folder.start("0.3.7-beta.1", "old").is_some());
    }

    #[test]
    fn without_a_copy_the_app_still_opens_and_says_so() {
        let folder = Folder::new();
        folder.start("0.3.6", "stable");
        // A folder of that name is in the way.
        let blocked = folder.0.join("rustremote-before-0.3.7-beta.1.db");
        fs::create_dir_all(blocked.join("x")).unwrap();
        let notice = folder.start("0.3.7-beta.1", "beta").unwrap();
        assert_eq!(notice.copy, None);
        fs::remove_dir_all(&blocked).unwrap();
        assert!(folder.start("0.3.7-beta.1", "beta").unwrap().copy.is_some());
    }

    #[test]
    fn the_notice_stays_until_it_was_seen() {
        let folder = Folder::new();
        folder.start("0.3.6", "stable");
        let told = folder.start("0.3.7-beta.1", "beta");
        let vault = Vault::open(folder.database()).unwrap();
        assert_eq!(notice(&vault, "0.3.7-beta.1").unwrap(), told);
        assert_eq!(notice(&vault, "0.3.7").unwrap(), None);
        notice_seen(&vault).unwrap();
        assert_eq!(notice(&vault, "0.3.7-beta.1").unwrap(), None);
    }

    #[test]
    fn only_own_copies_are_removed() {
        let folder = Folder::new();
        for (name, days) in [
            ("rustremote-before-0.3.7-beta.1.db", 9),
            ("rustremote-before-0.3.7-beta.2.db", 8),
            ("rustremote-before-0.3.7-beta.10.db", 7),
            ("rustremote-before-mine.db", 90),
            ("rustremote.db.bak", 90),
        ] {
            let file = fs::File::create(folder.0.join(name)).unwrap();
            let age = Duration::from_secs(days * 24 * 60 * 60);
            file.set_modified(SystemTime::now() - age).unwrap();
        }
        prune(&folder.0, SystemTime::now()).unwrap();
        assert_eq!(
            folder.copies(),
            [
                "rustremote-before-0.3.7-beta.10.db",
                "rustremote-before-0.3.7-beta.2.db",
                "rustremote-before-mine.db"
            ]
        );
        prune(&folder.0, SystemTime::now() + KEEP_TIME).unwrap();
        assert_eq!(folder.copies(), ["rustremote-before-mine.db"]);
        assert!(folder.0.join("rustremote.db.bak").exists());
    }
}
