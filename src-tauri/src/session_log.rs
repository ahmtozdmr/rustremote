//! SSH session logs: terminal output (never keystrokes) appended to a file.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rustremote_proto_ssh::AnsiStripper;

/// An open session log file.
pub struct SessionLog {
    path: PathBuf,
    out: BufWriter<File>,
    strip: Option<AnsiStripper>,
}

impl SessionLog {
    /// Create `<dir>/YYYY-MM-DD_HH-mm-ss_<host>.log` (the folder is created if needed).
    pub fn create(dir: &Path, host: &str, strip_ansi: bool) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
        let base = format!("{stamp}_{}", sanitize_host(host));
        // Two sessions to the same host in the same second get a suffix.
        let mut path = dir.join(format!("{base}.log"));
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{base}_{n}.log"));
            n += 1;
        }
        let file = fs::OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)?;
        Ok(Self {
            path,
            out: BufWriter::new(file),
            strip: strip_ansi.then(AnsiStripper::new),
        })
    }

    /// Append terminal output.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.strip {
            Some(strip) => {
                let text = strip.feed(bytes);
                if text.is_empty() {
                    return Ok(());
                }
                self.out.write_all(&text)?;
            }
            None => self.out.write_all(bytes)?,
        }
        self.out.flush()
    }

    /// Write the unfinished last line and close the file.
    pub fn finish(mut self) -> io::Result<()> {
        if let Some(strip) = &mut self.strip {
            let rest = strip.finish();
            self.out.write_all(&rest)?;
        }
        self.out.flush()
    }
}

/// Logging of one terminal, switched on and off while it runs.
pub struct TerminalLog {
    host: String,
    state: Mutex<LogState>,
}

enum LogState {
    Off,
    On(SessionLog),
    /// The terminal is closed; nothing can be logged any more.
    Ended,
}

impl TerminalLog {
    /// Logging starts switched off.
    pub fn new(host: String) -> Self {
        Self {
            host,
            state: Mutex::new(LogState::Off),
        }
    }

    fn state(&self) -> MutexGuard<'_, LogState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Log from now on, to a new file in `dir`. Returns the file being written,
    /// or `None` if the terminal is already closed.
    pub fn start(&self, dir: &Path, strip_ansi: bool) -> io::Result<Option<PathBuf>> {
        let mut state = self.state();
        match &*state {
            LogState::Ended => Ok(None),
            LogState::On(log) => Ok(Some(log.path.clone())),
            LogState::Off => {
                let log = SessionLog::create(dir, &self.host, strip_ansi)?;
                let path = log.path.clone();
                *state = LogState::On(log);
                Ok(Some(path))
            }
        }
    }

    /// Append output if logging is on. An error switches logging off.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut state = self.state();
        let LogState::On(log) = &mut *state else {
            return Ok(());
        };
        let result = log.write(bytes);
        if result.is_err() {
            *state = LogState::Off;
        }
        result
    }

    /// Close the file; logging can be started again.
    pub fn stop(&self) -> io::Result<()> {
        let mut state = self.state();
        if !matches!(*state, LogState::On(_)) {
            return Ok(());
        }
        finish(std::mem::replace(&mut *state, LogState::Off))
    }

    /// Close the file for good, when the terminal has closed.
    pub fn end(&self) -> io::Result<()> {
        finish(std::mem::replace(&mut *self.state(), LogState::Ended))
    }
}

fn finish(state: LogState) -> io::Result<()> {
    match state {
        LogState::On(log) => log.finish(),
        LogState::Off | LogState::Ended => Ok(()),
    }
}

/// Folder for session logs: the configured one, else `logs/` in the app data
/// folder (which is `data/` next to the exe in portable mode).
pub fn log_dir(configured: Option<&str>, app_data: &Path) -> PathBuf {
    match configured.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => app_data.join("logs"),
    }
}

/// Host name safe for a file name: anything but letters, digits, `.`, `-`
/// and `_` becomes `_`.
pub fn sanitize_host(host: &str) -> String {
    let s: String = host
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if s.is_empty() {
        "host".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_hosts() {
        assert_eq!(sanitize_host("srv-01.corp.local"), "srv-01.corp.local");
        assert_eq!(sanitize_host("fe80::1%eth0"), "fe80__1_eth0");
        assert_eq!(sanitize_host("../x/y"), ".._x_y");
        assert_eq!(sanitize_host("  "), "host");
    }

    #[test]
    fn writes_plain_text_log() {
        let dir = std::env::temp_dir().join(format!("rustremote-log-test-{}", std::process::id()));
        let mut log = SessionLog::create(&dir, "10.0.0.1", true).unwrap();
        log.write(b"\x1b[32mok\x1b[0m\r\nprompt$ ").unwrap();
        log.finish().unwrap();
        let entries: Vec<_> = fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1);
        let name = entries[0].file_name().to_string_lossy().into_owned();
        assert!(name.ends_with("_10.0.0.1.log"), "{name}");
        assert_eq!(
            fs::read_to_string(entries[0].path()).unwrap(),
            "ok\nprompt$ \n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn logging_can_be_switched_while_the_terminal_runs() {
        let dir =
            std::env::temp_dir().join(format!("rustremote-log-switch-{}", std::process::id()));
        let log = TerminalLog::new("sw1".into());
        log.write(b"before\r\n").unwrap();
        assert!(!dir.exists(), "nothing is written while logging is off");

        let first = log.start(&dir, true).unwrap().unwrap();
        assert_eq!(log.start(&dir, true).unwrap().unwrap(), first);
        log.write(b"one\r\n").unwrap();
        log.stop().unwrap();
        log.write(b"between\r\n").unwrap();
        let second = log.start(&dir, true).unwrap().unwrap();
        log.write(b"two\r\n").unwrap();
        log.end().unwrap();
        assert_eq!(fs::read_to_string(&first).unwrap(), "one\n");
        assert_eq!(fs::read_to_string(&second).unwrap(), "two\n");

        assert_eq!(log.start(&dir, true).unwrap(), None);
        log.stop().unwrap();
        assert_eq!(log.start(&dir, true).unwrap(), None);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_dir_is_logs_under_app_data() {
        let base = Path::new("/data");
        assert_eq!(log_dir(None, base), base.join("logs"));
        assert_eq!(log_dir(Some(" "), base), base.join("logs"));
        assert_eq!(log_dir(Some("/x"), base), PathBuf::from("/x"));
    }
}
