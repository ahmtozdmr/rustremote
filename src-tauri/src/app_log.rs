//! Persistent diagnostics log: `<app data>/logs/app.log`, rotated by size.
//!
//! Everything written here passes [`redact`], and other crates are capped at
//! `info`: their debug output can hold protocol data such as clipboard text.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// Default levels; `RUSTREMOTE_LOG` or `RUST_LOG` replace them.
/// The sound libraries (`ironrdp_rdpsnd`, `ironrdp_rdpsnd_native`) are off:
/// without a sound device they log every block, 20 lines a second. The RDP crate
/// reports such trouble once.
const DEFAULT_FILTER: &str = "warn,rustremote=info,ironrdp_rdpsnd=off";
const FILE_NAME: &str = "app.log";
/// Size at which `app.log` becomes `app.log.1`.
const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Files kept in total of each log: `app.log`, `app.log.1`, `app.log.2`.
const MAX_FILES: usize = 3;
/// How much of the file end is read for [`tail`].
const TAIL_BYTES: u64 = 256 * 1024;

static LOG: OnceLock<Mutex<RotatingFile>> = OnceLock::new();

/// Append-only file that rotates before it would grow past its limit.
pub(crate) struct RotatingFile {
    dir: PathBuf,
    name: &'static str,
    max_bytes: u64,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    pub(crate) fn new(dir: PathBuf, name: &'static str, max_bytes: u64) -> Self {
        Self {
            dir,
            name,
            max_bytes,
            file: None,
            size: 0,
        }
    }

    fn path(&self, n: usize) -> PathBuf {
        match n {
            0 => self.dir.join(self.name),
            n => self.dir.join(format!("{}.{n}", self.name)),
        }
    }

    pub(crate) fn append(&mut self, text: &str) -> io::Result<()> {
        if self.file.is_none() {
            fs::create_dir_all(&self.dir)?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.path(0))?;
            self.size = file.metadata()?.len();
            self.file = Some(file);
        }
        if self.size > 0 && self.size + text.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        if let Some(file) = &mut self.file {
            file.write_all(text.as_bytes())?;
            self.size += text.len() as u64;
        }
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        for n in (1..MAX_FILES).rev() {
            // Missing files are normal; `rename` replaces the oldest one.
            let _ = fs::rename(self.path(n - 1), self.path(n));
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(0))?;
        self.size = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }
}

/// Hands each log event to the shared file; errors are ignored (logging must
/// never break the app).
struct FileWriter;

impl Write for FileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        append(&String::from_utf8_lossy(buf));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for FileWriter {
    type Writer = FileWriter;

    fn make_writer(&'a self) -> Self::Writer {
        FileWriter
    }
}

/// The error output, with the same values masked: on Linux it can end up in the
/// system journal.
struct Redacted<W>(W);

impl<W: Write> Write for Redacted<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .write_all(redact(&String::from_utf8_lossy(buf)).as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn append(text: &str) {
    if let Some(log) = LOG.get() {
        let mut log = log.lock().unwrap_or_else(|p| p.into_inner());
        let _ = log.append(&redact(text));
    }
}

const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3f %:z";

struct LocalTime;

impl FormatTime for LocalTime {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", crate::local_time::now().strftime(TIME_FORMAT))
    }
}

/// Per-user data folder, the same one Tauri resolves for `app_data_dir`.
/// Needed before Tauri starts, so that start-up failures are logged too.
pub fn default_data_dir(identifier: &str) -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|dir| dir.join(identifier))
}

/// Start logging to stderr and `<data_dir>/logs/app.log`, and log panics.
/// Log lines carry event names only, never credentials or clipboard text.
pub fn init(data_dir: Option<PathBuf>, requested: Option<&str>) {
    if let Some(dir) = data_dir {
        let _ = LOG.set(Mutex::new(RotatingFile::new(
            dir.join("logs"),
            FILE_NAME,
            MAX_BYTES,
        )));
    }
    let filter = |default: &str| {
        requested
            .and_then(|f| EnvFilter::try_new(f).ok())
            .unwrap_or_else(|| EnvFilter::new(default))
    };
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(|| Redacted(io::stderr()))
        .with_filter(filter("warn"));
    let file = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_timer(LocalTime)
        .with_writer(FileWriter)
        .with_filter(tracing_subscriber::filter::filter_fn(|meta| {
            allowed_in_file(meta.target(), *meta.level())
        }))
        .with_filter(filter(DEFAULT_FILTER));
    let installed = tracing_subscriber::registry()
        .with(stderr)
        .with(file)
        .try_init()
        .is_ok();
    if let Some(f) = requested {
        eprintln!(
            "[rustremote] log filter: {f} ({})",
            if installed {
                "active"
            } else {
                "logger already installed"
            }
        );
    }

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let now = crate::local_time::now().strftime(TIME_FORMAT);
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed").to_owned();
        append(&format!("{now} PANIC thread '{name}': {info}\n"));
        default_hook(info);
    }));
}

/// Our own crates may log at any level; everything else stops at `info`.
fn allowed_in_file(target: &str, level: tracing::Level) -> bool {
    target.starts_with("rustremote") || level <= tracing::Level::INFO
}

/// Folder holding `app.log`.
pub fn dir() -> Option<PathBuf> {
    let log = LOG.get()?.lock().unwrap_or_else(|p| p.into_inner());
    Some(log.dir.clone())
}

/// The last `lines` lines of `app.log`, redacted again.
pub fn tail(lines: usize) -> io::Result<String> {
    match dir() {
        Some(dir) => tail_of(&dir.join(FILE_NAME), lines),
        None => Ok(String::new()),
    }
}

fn tail_of(path: &Path, lines: usize) -> io::Result<String> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(err) => return Err(err),
    };
    let start = file.metadata()?.len().saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut all: Vec<&str> = text.lines().collect();
    if start > 0 && !all.is_empty() {
        all.remove(0); // Cut in the middle.
    }
    let keep = all.len().saturating_sub(lines);
    Ok(redact(&all[keep..].join("\n")))
}

/// Words whose value must never reach the log (`password=...`, `"token": "..."`).
const SECRET_WORDS: [&str; 21] = [
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "parola",
    "passwort",
    "kennwort",
    "contraseña",
    "mot de passe",
    "senha",
    "sifre",
    "şifre",
    // Only ASCII letters are lowered for the search.
    "Şifre",
    "api_key",
    "apikey",
    "cookie",
    "secret",
    "token",
    "authorization",
    "private_key",
    "master_key",
];
const MASK: &str = "***";

/// Mask values that follow a secret-looking word, and passwords in URLs. A
/// safety net: messages are not supposed to contain them in the first place.
pub fn redact(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| redact_urls(&redact_words(line)))
        .collect()
}

fn redact_words(line: &str) -> String {
    // ASCII lowering keeps byte offsets.
    let lower = line.to_ascii_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < line.len() {
        let next = SECRET_WORDS
            .iter()
            .filter_map(|w| lower[at..].find(w).map(|i| at + i + w.len()))
            .min();
        let Some(end) = next else { break };
        out.push_str(&line[at..end]);
        at = end;
        if let Some((from, to)) = value_after(&line[end..]) {
            out.push_str(&line[end..end + from]);
            out.push_str(MASK);
            at = end + to;
        }
    }
    out.push_str(&line[at..]);
    out
}

/// Byte range of the value in `": value"`, `=value` or `": "value"`.
fn value_after(rest: &str) -> Option<(usize, usize)> {
    let is_space = |c: char| c == ' ' || c == '\t';
    let mut s = rest.trim_start_matches(['"', '\'', '\\']);
    s = s.trim_start_matches(is_space);
    s = s.strip_prefix([':', '='])?.trim_start_matches(is_space);
    // `Authorization: Bearer abc`
    for scheme in ["Bearer ", "bearer ", "Basic ", "basic "] {
        s = s.strip_prefix(scheme).unwrap_or(s);
    }
    let from = rest.len() - s.len();
    let quote = s.chars().next().filter(|c| matches!(c, '"' | '\''));
    let len = match quote {
        Some(q) => {
            let mut escaped = false;
            s.char_indices()
                .skip(1)
                .find(|&(_, c)| {
                    let end = c == q && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                })
                .map_or(s.trim_end().len(), |(i, c)| i + c.len_utf8())
        }
        None => s
            .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '}' | ')'))
            .unwrap_or(s.len()),
    };
    (len > 0).then_some((from, from + len))
}

/// `scheme://user:password@host` -> `scheme://***@host`.
fn redact_urls(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '?' | '#'))
            .unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(at) => {
                out.push_str(MASK);
                rest = &tail[at..];
            }
            None => rest = tail,
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("rustremote-applog-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn rotates_by_size_and_keeps_three_files() {
        let dir = temp_dir();
        let mut log = RotatingFile::new(dir.clone(), FILE_NAME, 20);
        for n in 0..10 {
            log.append(&format!("line number {n}\n")).unwrap();
        }
        let mut names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["app.log", "app.log.1", "app.log.2"]);
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(read("app.log"), "line number 9\n");
        assert_eq!(read("app.log.2"), "line number 7\n");
        // Reopening appends.
        let mut again = RotatingFile::new(dir.clone(), FILE_NAME, 1000);
        again.append("more\n").unwrap();
        assert_eq!(read("app.log"), "line number 9\nmore\n");
        // Not every Windows deletes a folder with open files.
        drop((log, again));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tail_returns_the_last_lines_redacted() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        assert_eq!(tail_of(&path, 5).unwrap(), "");
        let text: String = (0..300).map(|n| format!("row {n}\n")).collect();
        fs::write(&path, format!("{text}password=hunter2 end\n")).unwrap();
        let tail = tail_of(&path, 100).unwrap();
        assert_eq!(tail.lines().count(), 100);
        assert!(tail.starts_with("row 201\n"));
        assert!(tail.ends_with("password=*** end"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_error_output_is_masked_too() {
        let mut out = Vec::new();
        Redacted(&mut out)
            .write_all("Şifre: gizli, api_key=k1 cookie: c1\n".as_bytes())
            .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Şifre: ***, api_key=*** cookie: ***\n"
        );
    }

    #[test]
    fn redacts_secret_values_and_url_logins() {
        for (input, expected) in [
            ("password=abc next", "password=*** next"),
            (
                r#"{"password":"a\"b c","x":1}"#,
                r#"{"password":***,"x":1}"#,
            ),
            ("Parola: gizli, host", "Parola: ***, host"),
            ("Contraseña: x1, host", "Contraseña: ***, host"),
            ("Mot de passe : x1", "Mot de passe : ***"),
            ("Authorization: Bearer abc.def", "Authorization: Bearer ***"),
            ("https://u:p@host/x ok", "https://***@host/x ok"),
            ("wrong password for host", "wrong password for host"),
            ("ssh://host:22 a@b", "ssh://host:22 a@b"),
            ("şifre ğ token = 'x y' z", "şifre ğ token = *** z"),
        ] {
            assert_eq!(redact(input), expected);
        }
    }

    #[test]
    fn other_crates_are_capped_at_info_and_filters_parse() {
        use tracing::Level;
        assert!(allowed_in_file(
            "rustremote_proto_rdp::clipboard",
            Level::TRACE
        ));
        assert!(allowed_in_file("ironrdp_cliprdr", Level::INFO));
        assert!(!allowed_in_file("ironrdp_cliprdr", Level::DEBUG));
        assert!(EnvFilter::try_new(DEFAULT_FILTER).is_ok());
    }
}
