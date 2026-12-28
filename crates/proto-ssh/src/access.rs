//! Permissions and owner of files on the server.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, StatusCode};
use serde::{Deserialize, Serialize};

use crate::error::{ProtoSshError, Result};
use crate::sftp::{open_error, CancelFlag, SftpClient, MODE_BITS};

/// Read, write and execute of owner, group and others.
const RWX: u32 = 0o777;
const EXECUTE: u32 = 0o111;
/// More files in a folder than this are not changed one by one.
const MAX_ENTRIES: usize = 100_000;
/// Folders of the system itself: one wrong click would leave a server that
/// nobody can log in to.
const SYSTEM: [&str; 13] = [
    "/", "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/run", "/sbin", "/sys",
    "/usr", "/var",
];

/// A user or a group of the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Account {
    /// Its number.
    pub id: u32,
    /// Its name.
    pub name: String,
}

/// Who may do what with one file or folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryAccess {
    /// Its real path.
    pub path: String,
    /// Whether it is a folder.
    pub is_dir: bool,
    /// Permission bits with setuid, setgid and sticky; not every server tells.
    pub mode: Option<u32>,
    /// Number of the owner.
    pub uid: Option<u32>,
    /// Number of the group.
    pub gid: Option<u32>,
}

/// The access of some files and the names that belong to the numbers.
#[derive(Debug, Clone, Serialize)]
pub struct AccessInfo {
    /// One per path, links followed.
    pub entries: Vec<EntryAccess>,
    /// Local users of the server; those of a directory service are not listed.
    pub users: Vec<Account>,
    /// Local groups of the server.
    pub groups: Vec<Account>,
}

/// What to change. Bits in neither mask stay as they are.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessChange {
    /// Permission bits to give.
    pub set: u32,
    /// Permission bits to take away.
    pub clear: u32,
    /// Name or number of the new owner.
    pub owner: Option<String>,
    /// Name or number of the new group.
    pub group: Option<String>,
    /// Everything in the folders too. A file gets the right to execute only if
    /// someone may execute it already, as `X` of `chmod` does.
    pub recursive: bool,
}

/// What came of a change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AccessResult {
    /// Files and folders that are as wanted now.
    pub done: usize,
    /// Those that could not be read or changed.
    pub failed: usize,
    /// The first of them.
    pub first: Option<String>,
    /// The server's reason for it.
    pub reason: Option<String>,
    /// Whether a missing right was the reason; `sudo` may help then.
    pub denied: bool,
}

impl AccessResult {
    fn fail(&mut self, path: &str, err: &ProtoSshError) {
        self.failed += 1;
        self.denied |= matches!(err, ProtoSshError::PermissionDenied);
        if self.first.is_none() {
            self.first = Some(path.to_owned());
            self.reason = Some(err.to_string());
        }
    }
}

/// Usable as a name in `chown`: it takes `user:group` as one word.
fn check_account(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains(|c: char| c == ':' || c.is_control())
}

impl AccessChange {
    /// Refuse what must not reach the server.
    pub(crate) fn check(&self, paths: &[&str]) -> Result<()> {
        if (self.set | self.clear) & !MODE_BITS != 0 || self.set & self.clear != 0 {
            return Err(ProtoSshError::InvalidConfig("permission bits"));
        }
        for (name, unknown) in [
            (&self.owner, ProtoSshError::UnknownUser as fn(String) -> _),
            (&self.group, ProtoSshError::UnknownGroup as fn(String) -> _),
        ] {
            if let Some(name) = name.as_ref().filter(|name| !check_account(name)) {
                return Err(unknown(name.clone()));
            }
        }
        for path in paths {
            // Absolute and plain: `/etc/.` and `//etc` are `/etc`.
            let plain = path.starts_with('/')
                && !path.contains(['\0', '\n', '\r'])
                && (*path == "/"
                    || path[1..]
                        .split('/')
                        .all(|part| !matches!(part, "" | "." | "..")));
            if !plain {
                return Err(ProtoSshError::InvalidFileName);
            }
            if self.recursive && SYSTEM.contains(path) {
                return Err(ProtoSshError::SystemFolder);
            }
        }
        Ok(())
    }

    /// The new permission bits.
    fn apply(&self, mode: u32, is_dir: bool) -> u32 {
        let (mut set, mut clear) = (self.set, self.clear);
        if self.recursive {
            // As `mode_text`: setuid and its kin never go to a whole tree.
            set &= RWX;
            clear &= RWX;
            if !is_dir && mode & EXECUTE == 0 {
                set &= !EXECUTE;
            }
        }
        (mode & MODE_BITS & !clear) | set
    }

    /// The change for `chmod`, such as `u+rw,g-w`; empty for none.
    pub(crate) fn mode_text(&self) -> String {
        let mut parts = Vec::new();
        for (who, shift, special) in [('u', 6, 0o4000), ('g', 3, 0o2000), ('o', 0, 0)] {
            for (sign, bits) in [('+', self.set), ('-', self.clear)] {
                let mut letters = String::new();
                for (bit, letter) in [(4, 'r'), (2, 'w'), (1, 'x')] {
                    if bits >> shift & bit != 0 {
                        let all = self.recursive && letter == 'x' && sign == '+';
                        letters.push(if all { 'X' } else { letter });
                    }
                }
                if !self.recursive && bits & special != 0 {
                    letters.push('s');
                }
                if !letters.is_empty() {
                    parts.push(format!("{who}{sign}{letters}"));
                }
            }
        }
        if !self.recursive {
            for (sign, bits) in [('+', self.set), ('-', self.clear)] {
                if bits & 0o1000 != 0 {
                    parts.push(format!("{sign}t"));
                }
            }
        }
        parts.join(",")
    }

    /// The change for `chown`, such as `www-data:www-data`; empty for none.
    pub(crate) fn owner_text(&self) -> String {
        let owner = self.owner.as_deref().unwrap_or_default();
        match &self.group {
            Some(group) => format!("{owner}:{group}"),
            None => owner.to_owned(),
        }
    }
}

/// Names and numbers of `/etc/passwd` or `/etc/group`, by name.
fn accounts(text: &[u8]) -> Vec<Account> {
    let mut list: Vec<Account> = String::from_utf8_lossy(text)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(':');
            let name = parts.next().filter(|name| check_account(name))?;
            let id = parts.nth(1)?.parse().ok()?;
            Some(Account {
                id,
                name: name.to_owned(),
            })
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The number for a name or number typed by the person.
fn number(typed: &str, list: &[Account]) -> Option<u32> {
    let known = list.iter().find(|account| account.name == typed);
    known.map_or_else(|| typed.parse().ok(), |account| Some(account.id))
}

struct Found {
    path: String,
    is_dir: bool,
    now: FileAttributes,
}

impl SftpClient {
    /// An account file of the server; empty where there is none.
    async fn accounts(&self, path: &str) -> Vec<Account> {
        let text = self.read_small_file(path).await;
        text.map(|text| accounts(&text)).unwrap_or_default()
    }

    /// Permissions and owners of `paths`; links are followed, and the answer names
    /// the files they lead to. Those are the paths to change.
    pub async fn access(&self, paths: &[&str]) -> Result<AccessInfo> {
        let mut entries = Vec::with_capacity(paths.len());
        for path in paths {
            let path = self.canonicalize(path).await?;
            let meta = self
                .session
                .metadata(path.as_str())
                .await
                .map_err(|err| open_error(err, ProtoSshError::PermissionDenied))?;
            entries.push(EntryAccess {
                path,
                is_dir: meta.is_dir(),
                mode: meta.permissions.map(|mode| mode & MODE_BITS),
                uid: meta.uid,
                gid: meta.gid,
            });
        }
        let (users, groups) =
            tokio::join!(self.accounts("/etc/passwd"), self.accounts("/etc/group"));
        Ok(AccessInfo {
            entries,
            users,
            groups,
        })
    }

    /// Change permissions and owner with the rights of the login.
    ///
    /// A file that cannot be changed does not stop the others. `on_progress` gets
    /// how many are through and how many there are.
    pub async fn set_access<F>(
        &self,
        paths: &[&str],
        change: &AccessChange,
        cancel: &CancelFlag,
        on_progress: F,
    ) -> Result<AccessResult>
    where
        F: FnMut(usize, usize),
    {
        change.check(paths)?;
        cancel
            .guard(self.change_all(paths, change, on_progress))
            .await
    }

    async fn change_all<F>(
        &self,
        paths: &[&str],
        change: &AccessChange,
        on_progress: F,
    ) -> Result<AccessResult>
    where
        F: FnMut(usize, usize),
    {
        // Before anything is changed: an unknown name is a slip of the pen.
        let uid = match &change.owner {
            Some(name) => Some(
                number(name, &self.accounts("/etc/passwd").await)
                    .ok_or_else(|| ProtoSshError::UnknownUser(name.clone()))?,
            ),
            None => None,
        };
        let gid = match &change.group {
            Some(name) => Some(
                number(name, &self.accounts("/etc/group").await)
                    .ok_or_else(|| ProtoSshError::UnknownGroup(name.clone()))?,
            ),
            None => None,
        };

        let mut result = AccessResult::default();
        let mut found = self.collect(paths, change.recursive, &mut result).await?;
        // What is inside comes before its folder, which may be closed by the change.
        found.reverse();
        let (dirs, files): (Vec<_>, Vec<_>) = found.into_iter().partition(|entry| entry.is_dir);
        let total = result.failed + dirs.len() + files.len();
        let state = Mutex::new((files.iter(), result, on_progress));
        let lock = || state.lock().unwrap_or_else(PoisonError::into_inner);
        let note = |entry: &Found, changed: Result<()>| {
            let mut state = lock();
            let (_, result, on_progress) = &mut *state;
            match changed {
                Ok(()) => result.done += 1,
                Err(ProtoSshError::Disconnected) => return Err(ProtoSshError::Disconnected),
                Err(err) => result.fail(&entry.path, &err),
            }
            on_progress(result.done + result.failed, total);
            Ok(())
        };
        let worker = || async {
            loop {
                let next = lock().0.next();
                let Some(entry) = next else {
                    return Ok::<(), ProtoSshError>(());
                };
                note(entry, self.change_one(entry, change, uid, gid).await)?;
            }
        };
        // Each change is a round trip, so several are on their way at a time.
        tokio::try_join!(
            worker(),
            worker(),
            worker(),
            worker(),
            worker(),
            worker(),
            worker(),
            worker()
        )?;
        for entry in &dirs {
            note(entry, self.change_one(entry, change, uid, gid).await)?;
        }
        let (_, result, _) = state.into_inner().unwrap_or_else(PoisonError::into_inner);
        Ok(result)
    }

    /// The chosen files and, if wanted, all that is in the chosen folders.
    /// Links inside are left alone, they may lead anywhere.
    async fn collect(
        &self,
        paths: &[&str],
        recursive: bool,
        result: &mut AccessResult,
    ) -> Result<Vec<Found>> {
        let mut found: Vec<Found> = Vec::new();
        // By path: a folder may be chosen together with something in it.
        let mut seen: HashSet<String> = HashSet::new();
        for path in paths {
            match self.session.metadata(*path).await {
                Ok(now) => {
                    if seen.insert((*path).to_owned()) {
                        found.push(Found {
                            path: (*path).to_owned(),
                            is_dir: now.is_dir(),
                            now,
                        });
                    }
                }
                Err(err) => match open_error(err, ProtoSshError::PermissionDenied) {
                    ProtoSshError::Disconnected => return Err(ProtoSshError::Disconnected),
                    err => result.fail(path, &err),
                },
            }
        }
        let mut at = 0;
        while recursive && at < found.len() {
            let folder = &found[at];
            at += 1;
            if !folder.is_dir {
                continue;
            }
            let dir = folder.path.clone();
            let list = match self.session.read_dir(dir.as_str()).await {
                Ok(list) => list,
                Err(err) => match open_error(err, ProtoSshError::PermissionDenied) {
                    ProtoSshError::Disconnected => return Err(ProtoSshError::Disconnected),
                    err => {
                        result.fail(&dir, &err);
                        continue;
                    }
                },
            };
            for item in list {
                let name = item.file_name();
                let now = item.metadata();
                if name == "." || name == ".." || now.is_symlink() {
                    continue;
                }
                let path = crate::sftp::join_remote_path(&dir, &name);
                if seen.insert(path.clone()) {
                    found.push(Found {
                        path,
                        is_dir: now.is_dir(),
                        now,
                    });
                }
            }
            if found.len() > MAX_ENTRIES {
                return Err(ProtoSshError::TooManyFiles);
            }
        }
        Ok(found)
    }

    async fn change_one(
        &self,
        entry: &Found,
        change: &AccessChange,
        uid: Option<u32>,
        gid: Option<u32>,
    ) -> Result<()> {
        let refused = |err| match &err {
            SftpError::Status(status) if status.status_code == StatusCode::Failure => {
                // Some servers have no other word for it.
                ProtoSshError::Sftp(err.to_string())
            }
            _ => open_error(err, ProtoSshError::PermissionDenied),
        };
        let now = &entry.now;
        let moves = |new: Option<u32>, old: Option<u32>| new.is_some() && new != old;
        // First: it takes setuid and setgid away.
        if moves(uid, now.uid) || moves(gid, now.gid) {
            let (Some(owner), Some(group)) = (uid.or(now.uid), gid.or(now.gid)) else {
                return Err(ProtoSshError::Sftp(
                    "the server does not tell the owner".into(),
                ));
            };
            let mut attrs = FileAttributes::empty();
            attrs.uid = Some(owner);
            attrs.gid = Some(group);
            self.session
                .set_metadata(entry.path.as_str(), attrs)
                .await
                .map_err(refused)?;
        }
        if change.set | change.clear == 0 {
            return Ok(());
        }
        let Some(mode) = now.permissions else {
            return Err(ProtoSshError::Sftp(
                "the server does not tell the permissions".into(),
            ));
        };
        let new = change.apply(mode, entry.is_dir);
        if new == mode & MODE_BITS {
            return Ok(());
        }
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(new);
        self.session
            .set_metadata(entry.path.as_str(), attrs)
            .await
            .map_err(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::{accounts, number, AccessChange};
    use crate::error::ProtoSshError;

    fn change(set: u32, clear: u32, recursive: bool) -> AccessChange {
        AccessChange {
            set,
            clear,
            recursive,
            ..AccessChange::default()
        }
    }

    #[test]
    fn only_the_wanted_bits_change() {
        assert_eq!(change(0o020, 0o007, false).apply(0o100_645, false), 0o660);
        assert_eq!(change(0o4000, 0, false).apply(0o755, false), 0o4755);
        let all = change(0o755, 0o022, true);
        assert_eq!(all.apply(0o600, false), 0o644);
        assert_eq!(all.apply(0o700, false), 0o755);
        assert_eq!(all.apply(0o700, true), 0o755);
        // Special bits stay as they are in a whole tree.
        assert_eq!(change(0, 0o2000, true).apply(0o2755, true), 0o2755);
    }

    #[test]
    fn the_text_for_chmod_says_the_same() {
        assert_eq!(
            change(0o644, 0o022, false).mode_text(),
            "u+rw,g+r,g-w,o+r,o-w"
        );
        assert_eq!(change(0o755, 0, true).mode_text(), "u+rwX,g+rX,o+rX");
        assert_eq!(change(0, 0o111, true).mode_text(), "u-x,g-x,o-x");
        assert_eq!(change(0o5000, 0o2000, false).mode_text(), "u+s,g-s,+t");
        assert_eq!(change(0o7000, 0, true).mode_text(), "");
        let mut owner = change(0, 0, false);
        assert_eq!(owner.owner_text(), "");
        owner.group = Some("www-data".into());
        assert_eq!(owner.owner_text(), ":www-data");
        owner.owner = Some("ada".into());
        assert_eq!(owner.owner_text(), "ada:www-data");
    }

    #[test]
    fn risky_changes_are_refused() {
        let all = change(0o700, 0, true);
        for path in ["/", "/etc", "/usr"] {
            assert!(matches!(
                all.check(&[path]),
                Err(ProtoSshError::SystemFolder)
            ));
            change(0o700, 0, false).check(&[path]).unwrap();
        }
        all.check(&["/etc/nginx", "/srv"]).unwrap();
        for path in ["etc", "/etc/", "//etc", "/srv/../etc", "/a\nb", ""] {
            assert!(all.check(&[path]).is_err(), "{path}");
        }
        assert!(change(1, 1, false).check(&["/a"]).is_err());
        assert!(change(0o10_000, 0, false).check(&["/a"]).is_err());
        for name in ["", "-R", "a:b", "a\nb"] {
            let mut owner = change(0, 0, false);
            owner.owner = Some(name.into());
            assert!(matches!(
                owner.check(&["/a"]),
                Err(ProtoSshError::UnknownUser(_))
            ));
        }
    }

    #[test]
    fn finds_the_number_of_a_name() {
        let list =
            accounts(b"root:x:0:0:root:/root:/bin/bash\nbroken\nada:x:1000:1000::/home/ada:\n");
        assert_eq!(list.len(), 2);
        assert_eq!(number("ada", &list), Some(1000));
        assert_eq!(number("33", &list), Some(33));
        assert_eq!(number("bob", &list), None);
    }
}
