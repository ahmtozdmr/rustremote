//! Limits for the session logs that start by themselves. The oldest of them are
//! deleted once there are too many. Only logs in the [`AutoIndex`] of this
//! installation are ever deleted: not those started by hand, not those of
//! colleagues in a shared folder, not those written by 0.3.0 and older.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use rustremote_core::app_settings::LoggingSettings;
use serde::Serialize;

use crate::auto_backup::write_atomic;
use crate::{log_name, session_log};

/// The list of the logs this installation started by itself, one id per line,
/// in the app data folder. A log that is not on it is never deleted.
#[derive(Debug, Clone)]
pub struct AutoIndex {
    file: PathBuf,
}

/// The list is read and written by one thread at a time.
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How much is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of all automatic logs together.
    pub total: Option<u64>,
    /// Time since the last output in a log.
    pub age: Option<Duration>,
}

impl From<&LoggingSettings> for Limits {
    fn from(settings: &LoggingSettings) -> Self {
        let limit = |n: u32| (n > 0).then_some(u64::from(n));
        Self {
            total: limit(settings.max_total_mb).map(|mb| mb * 1024 * 1024),
            age: limit(settings.keep_days).map(|days| Duration::from_secs(days * 86_400)),
        }
    }
}

/// The automatic logs there are, and those the limits do not leave room for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Number of automatic logs.
    pub files: usize,
    /// Their size.
    pub bytes: u64,
    /// How many of them go.
    pub old_files: usize,
    /// The size of those.
    pub old_bytes: u64,
}

impl AutoIndex {
    /// The list in the app data folder `data`.
    pub fn new(data: &Path) -> Self {
        Self {
            file: data.join("auto-logs.txt"),
        }
    }

    /// Put the log `id` on the list.
    pub fn add(&self, id: &str) -> io::Result<()> {
        let _lock = lock();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)?;
        file.write_all(format!("{id}\n").as_bytes())
    }

    /// Ids on the list; an empty one if there is none.
    pub fn ids(&self) -> io::Result<HashSet<String>> {
        let _lock = lock();
        self.read()
    }

    fn read(&self) -> io::Result<HashSet<String>> {
        match fs::read_to_string(&self.file) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(HashSet::new()),
            text => Ok(text?.lines().map(str::to_owned).collect()),
        }
    }

    /// Take the logs `gone` off the list.
    fn remove(&self, gone: &HashSet<String>) -> io::Result<()> {
        if gone.is_empty() {
            return Ok(());
        }
        let _lock = lock();
        let mut ids = self.read()?;
        ids.retain(|id| !gone.contains(id));
        let mut lines: Vec<_> = ids.into_iter().map(|id| id + "\n").collect();
        lines.sort();
        let (Some(dir), Some(name)) = (
            self.file.parent(),
            self.file.file_name().and_then(|name| name.to_str()),
        ) else {
            return Ok(());
        };
        write_atomic(dir, name, lines.concat().as_bytes()).map(|_| ())
    }
}

/// An automatic log on disk.
struct Log {
    id: String,
    path: PathBuf,
    size: u64,
    /// Last output.
    modified: SystemTime,
}

/// What is there and what of it is too much.
#[derive(Default)]
struct Plan {
    usage: Usage,
    old: Vec<Log>,
    /// On the list but not there any more.
    gone: HashSet<String>,
}

fn plan(dir: &Path, index: &AutoIndex, limits: Limits) -> io::Result<Plan> {
    let mut plan = Plan::default();
    // On a drive that is not there right now, or before the first log.
    if !dir.is_dir() {
        return Ok(plan);
    }
    let mut logs = Vec::new();
    for id in index.ids()? {
        let Some(path) = log_name::path(dir, &id) else {
            plan.gone.insert(id);
            continue;
        };
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => logs.push(Log {
                id,
                path,
                size: meta.len(),
                modified: meta.modified()?,
            }),
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("a session log could not be looked at: {err}");
            }
            _ => {
                plan.gone.insert(id);
            }
        }
    }
    logs.sort_by(|a, b| (a.modified, &a.id).cmp(&(b.modified, &b.id)));
    plan.usage.files = logs.len();
    plan.usage.bytes = logs.iter().map(|log| log.size).sum();
    let now = SystemTime::now();
    for log in logs {
        // A time in the future is not old.
        let age = now.duration_since(log.modified).unwrap_or_default();
        let left = plan.usage.bytes - plan.usage.old_bytes;
        let too_much = limits.total.is_some_and(|total| left > total)
            || limits.age.is_some_and(|limit| age > limit);
        if too_much && !session_log::is_open(&log.id) {
            plan.usage.old_files += 1;
            plan.usage.old_bytes += log.size;
            plan.old.push(log);
        }
    }
    Ok(plan)
}

/// What there is in `dir`, and what [`clean`] would delete.
pub fn usage(dir: &Path, index: &AutoIndex, limits: Limits) -> io::Result<Usage> {
    Ok(plan(dir, index, limits)?.usage)
}

/// Delete the automatic logs in `dir` that are beyond the limits, the oldest
/// first, but none that is being written. Returns what was there before and how
/// much of it was deleted.
pub fn clean(dir: &Path, index: &AutoIndex, limits: Limits) -> io::Result<Usage> {
    let Plan {
        mut usage,
        old,
        mut gone,
    } = plan(dir, index, limits)?;
    for log in old {
        match fs::remove_file(&log.path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("an old session log could not be deleted: {err}");
                usage.old_files -= 1;
                usage.old_bytes -= log.size;
                continue;
            }
            _ => {}
        }
        // Works only for an empty folder.
        if let Some(folder) = log.path.parent().filter(|folder| *folder != dir) {
            let _ = fs::remove_dir(folder);
        }
        gone.insert(log.id);
    }
    index.remove(&gone)?;
    Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        root: PathBuf,
        logs: PathBuf,
        index: AutoIndex,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("rustremote-auto-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let logs = root.join("logs");
            fs::create_dir_all(&logs).unwrap();
            Self {
                index: AutoIndex::new(&root),
                root,
                logs,
            }
        }

        /// A log of 100 bytes in the folder `sw`, last written `days` ago.
        fn log(&self, day: u32, days: u64, auto: bool) -> String {
            let id = format!("sw (h)/2026-12-{day:02}_10-00-00 sw (h).log");
            let path = log_name::path(&self.logs, &id).unwrap();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, [b'x'; 100]).unwrap();
            let time = SystemTime::now() - Duration::from_secs(days * 86_400);
            OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
            if auto {
                self.index.add(&id).unwrap();
            }
            id
        }

        fn there(&self, id: &str) -> bool {
            log_name::path(&self.logs, id).unwrap().exists()
        }

        fn clean(&self, total: Option<u64>, days: Option<u64>) -> Usage {
            let age = days.map(|d| Duration::from_secs(d * 86_400));
            let limits = Limits { total, age };
            let expected = usage(&self.logs, &self.index, limits).unwrap();
            let done = clean(&self.logs, &self.index, limits).unwrap();
            assert_eq!(done, expected, "the settings announce what is deleted");
            done
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_oldest_automatic_logs_go_first() {
        let f = Fixture::new("total");
        // Written in another order than they are named: the last output counts.
        let (a, b, c) = (f.log(1, 1, true), f.log(2, 3, true), f.log(3, 2, true));
        let done = f.clean(Some(250), None);
        assert_eq!((done.files, done.bytes), (3, 300));
        assert_eq!((done.old_files, done.old_bytes), (1, 100));
        assert_eq!((f.there(&a), f.there(&b), f.there(&c)), (true, false, true));
        assert_eq!(f.index.ids().unwrap(), HashSet::from([a, c]));
    }

    #[test]
    fn logs_started_by_hand_are_neither_counted_nor_deleted() {
        let f = Fixture::new("hand");
        let hand = f.log(1, 400, false);
        let auto = f.log(2, 1, true);
        let done = f.clean(Some(100), Some(30));
        assert_eq!((done.files, done.old_files), (1, 0));
        assert!(f.there(&hand) && f.there(&auto));
    }

    #[test]
    fn logs_older_than_the_limit_go() {
        let f = Fixture::new("age");
        let (old, new) = (f.log(1, 31, true), f.log(2, 29, true));
        assert_eq!(f.clean(None, Some(30)).old_files, 1);
        assert!(!f.there(&old) && f.there(&new));
    }

    #[test]
    fn without_limits_everything_stays() {
        let f = Fixture::new("none");
        let old = f.log(1, 4000, true);
        assert_eq!(f.clean(None, None).old_files, 0);
        assert!(f.there(&old));
    }

    #[test]
    fn zero_in_the_settings_is_no_limit() {
        let limits = |max_total_mb, keep_days| {
            Limits::from(&LoggingSettings {
                max_total_mb,
                keep_days,
                ..LoggingSettings::default()
            })
        };
        assert_eq!(limits(0, 0), Limits::default());
        let some = limits(2, 3);
        assert_eq!(some.total, Some(2 * 1024 * 1024));
        assert_eq!(some.age, Some(Duration::from_secs(3 * 86_400)));
    }

    #[test]
    fn a_log_that_is_being_written_stays() {
        let f = Fixture::new("open");
        // An id of its own: the other tests run at the same time.
        let (open, closed) = (f.log(28, 9, true), f.log(2, 1, true));
        let _open = session_log::OpenLog::new(open.clone());
        let done = f.clean(Some(100), Some(5));
        assert_eq!(done.old_files, 1);
        assert!(f.there(&open) && !f.there(&closed));
    }

    #[test]
    fn a_folder_goes_with_its_last_log() {
        let f = Fixture::new("folder");
        f.log(1, 1, true);
        f.clean(Some(0), None);
        assert!(!f.logs.join("sw (h)").exists() && f.logs.exists());
    }

    #[test]
    fn a_wrong_line_in_the_list_deletes_nothing() {
        let f = Fixture::new("line");
        fs::write(f.root.join("precious.log"), "x").unwrap();
        fs::write(f.logs.join("app.log"), "x").unwrap();
        for id in ["../precious.log", "app.log", "sw (h)", ".", ""] {
            f.index.add(id).unwrap();
        }
        assert_eq!(f.clean(Some(0), Some(0)), Usage::default());
        assert!(f.root.join("precious.log").exists() && f.logs.join("app.log").exists());
    }

    #[test]
    fn nothing_is_forgotten_while_the_folder_is_away() {
        let f = Fixture::new("away");
        let id = f.log(1, 1, true);
        let away = f.root.join("away");
        fs::rename(&f.logs, &away).unwrap();
        assert_eq!(f.clean(Some(0), None), Usage::default());
        fs::rename(&away, &f.logs).unwrap();
        assert_eq!(f.index.ids().unwrap(), HashSet::from([id]));
    }
}
