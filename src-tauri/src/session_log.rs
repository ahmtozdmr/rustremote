//! Session logs: terminal output (never keystrokes) appended to a file. The logs
//! of a device are in a folder of its own (see [`crate::log_name`]) and begin with
//! a few lines that say what they are from. A log that starts by itself goes on in
//! a new file once one is full; [`crate::auto_logs`] keeps those from piling up.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::ZonedDateTime;
use rustremote_core::app_settings::LoggingSettings;
use rustremote_core::serial::SerialLine;
use rustremote_proto_ssh::AnsiStripper;

use crate::auto_logs::AutoIndex;
use crate::local_time;
use crate::log_name;

/// A new file begins at a line start, but after this many bytes too many
/// anywhere: raw output of a full-screen program may never end a line.
const MAX_OVER: u64 = 1024 * 1024;

/// How the output is written.
#[derive(Debug, Clone, Copy)]
pub struct LogFormat {
    /// Plain text without escape sequences.
    pub strip_ansi: bool,
    /// Date and time before every line. Plain text only: in raw output they
    /// would end up inside escape sequences and full-screen programs.
    pub timestamps: bool,
}

impl From<&LoggingSettings> for LogFormat {
    fn from(settings: &LoggingSettings) -> Self {
        Self {
            strip_ansi: settings.strip_ansi,
            timestamps: settings.strip_ansi && settings.timestamps,
        }
    }
}

/// The other end of a terminal, as its logs describe it.
#[derive(Debug, Clone)]
pub struct LogDevice {
    /// Name of the saved connection.
    pub name: Option<String>,
    /// Address as it was entered, or the serial port.
    pub host: String,
    /// How the terminal is connected.
    pub link: LogLink,
    /// Words of the language to describe it in.
    pub words: &'static LogWords,
}

/// The words of the first lines of a log.
#[derive(Debug)]
pub struct LogWords {
    title: &'static str,
    device: &'static str,
    address: &'static str,
    port: &'static str,
    user: &'static str,
    started: &'static str,
    automatically: &'static str,
    by_hand: &'static str,
    part: &'static str,
    previous: &'static str,
    next: &'static str,
}

const ENGLISH: LogWords = LogWords {
    title: "RustRemote session log",
    device: "Device",
    address: "Address",
    port: "port",
    user: "User",
    started: "Started",
    automatically: "automatically",
    by_hand: "by hand",
    part: "Part",
    previous: "Previous file",
    next: "Continued in",
};

const TURKISH: LogWords = LogWords {
    title: "RustRemote oturum kaydı",
    device: "Cihaz",
    address: "Adres",
    port: "port",
    user: "Kullanıcı",
    started: "Başlangıç",
    automatically: "otomatik",
    by_hand: "elle",
    part: "Bölüm",
    previous: "Önceki dosya",
    next: "Devamı",
};

const GERMAN: LogWords = LogWords {
    title: "RustRemote-Sitzungsprotokoll",
    device: "Gerät",
    address: "Adresse",
    port: "Port",
    user: "Benutzer",
    started: "Beginn",
    automatically: "automatisch",
    by_hand: "von Hand",
    part: "Teil",
    previous: "Vorherige Datei",
    next: "Fortsetzung in",
};

const SPANISH: LogWords = LogWords {
    title: "Registro de sesión de RustRemote",
    device: "Equipo",
    address: "Dirección",
    port: "puerto",
    user: "Usuario",
    started: "Inicio",
    automatically: "automático",
    by_hand: "manual",
    part: "Parte",
    previous: "Archivo anterior",
    next: "Continúa en",
};

const FRENCH: LogWords = LogWords {
    title: "Journal de session RustRemote",
    device: "Équipement",
    address: "Adresse",
    port: "port",
    user: "Utilisateur",
    started: "Début",
    automatically: "automatique",
    by_hand: "manuel",
    part: "Partie",
    previous: "Fichier précédent",
    next: "Suite dans",
};

const PORTUGUESE: LogWords = LogWords {
    title: "Registro de sessão do RustRemote",
    device: "Dispositivo",
    address: "Endereço",
    port: "porta",
    user: "Usuário",
    started: "Início",
    automatically: "automático",
    by_hand: "manual",
    part: "Parte",
    previous: "Arquivo anterior",
    next: "Continua em",
};

impl LogWords {
    /// For a language of the UI; English for one without words here.
    pub fn of(language: Option<&str>) -> &'static Self {
        match language {
            Some("tr") => &TURKISH,
            Some("de") => &GERMAN,
            Some("es") => &SPANISH,
            Some("fr") => &FRENCH,
            Some("pt") => &PORTUGUESE,
            _ => &ENGLISH,
        }
    }
}

/// How a terminal is connected.
#[derive(Debug, Clone)]
pub enum LogLink {
    /// Over SSH.
    Ssh {
        /// The address behind the host name.
        ip: Option<IpAddr>,
        /// TCP port.
        port: u16,
        /// Login name.
        username: String,
    },
    /// Over a serial port.
    Serial(SerialLine),
}

/// What is different for a log that starts by itself.
#[derive(Debug, Clone)]
pub struct AutoLog {
    /// Its files are put on this list.
    pub index: AutoIndex,
    /// A new file begins before one gets bigger than this many bytes.
    pub max_bytes: Option<u64>,
    /// Lines after which a new file begins.
    pub max_lines: Option<u64>,
}

impl AutoLog {
    /// A log with the limits of the settings, on the list `index`.
    pub fn new(index: AutoIndex, settings: &LoggingSettings) -> Self {
        let limit = |n: u32| (n > 0).then_some(u64::from(n));
        Self {
            index,
            max_bytes: limit(settings.max_file_mb).map(|mb| mb * 1024 * 1024),
            max_lines: limit(settings.max_file_lines),
        }
    }
}

/// Marks a log as being written until it is dropped: it is not deleted.
#[derive(Debug)]
pub struct OpenLog(String);

impl OpenLog {
    /// `id` as in [`log_name::path`].
    pub fn new(id: String) -> Self {
        open_logs().push(id.clone());
        Self(id)
    }
}

impl Drop for OpenLog {
    fn drop(&mut self) {
        let mut open = open_logs();
        if let Some(at) = open.iter().position(|id| *id == self.0) {
            open.swap_remove(at);
        }
    }
}

/// Ids of the logs being written.
fn open_logs() -> MutexGuard<'static, Vec<String>> {
    static OPEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this program is writing the log `id`.
pub fn is_open(id: &str) -> bool {
    open_logs().iter().any(|open| open == id)
}

/// One file of a log.
struct Part {
    /// Which one of the session, from 1.
    number: u32,
    name: String,
    path: PathBuf,
    out: BufWriter<File>,
    bytes: u64,
    lines: u64,
    /// There is output in it.
    used: bool,
    line_start: bool,
    _open: OpenLog,
}

impl Part {
    /// Create the file after `previous`, or the first one.
    fn create(
        dir: &Path,
        device: &LogDevice,
        auto: Option<&AutoLog>,
        started: &ZonedDateTime,
        previous: Option<&Self>,
    ) -> io::Result<Self> {
        let label = log_name::label(device.name.as_deref(), &device.host);
        let folder = log_name::folder(&label);
        let number = previous.map_or(1, |part| part.number + 1);
        let since = match previous {
            Some(_) => local_time::now(),
            None => started.clone(),
        };
        let (mut copy, mut again) = (1, 3);
        let (name, path, file) = loop {
            let name = log_name::file(&since, &label, number, copy);
            let folder = dir.join(&folder);
            fs::create_dir_all(&folder)?;
            let path = folder.join(&name);
            let file = crate::private_files::options()
                .create_new(true)
                .append(true)
                .open(&path);
            match file {
                Ok(file) => break (name, path, file),
                // Two sessions to the same device in the same second.
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => copy += 1,
                // The folder was empty and has just been deleted, see `auto_logs::clean`.
                Err(err) if err.kind() == io::ErrorKind::NotFound && again > 0 => again -= 1,
                Err(err) => return Err(err),
            }
        };
        let id = format!("{folder}/{name}");
        let open = OpenLog::new(id.clone());
        if let Some(auto) = auto {
            // Not on the list it is never deleted, which is no reason not to log.
            if let Err(err) = auto.index.add(&id) {
                tracing::warn!("session log could not be put on the list: {err}");
            }
        }
        let continued = previous.map(|part| Continued {
            number,
            since,
            previous: &part.name,
        });
        let head = header(device, started, auto.is_some(), continued.as_ref());
        let mut out = BufWriter::new(file);
        out.write_all(head.as_bytes())?;
        out.flush()?;
        Ok(Self {
            number,
            name,
            path,
            out,
            bytes: head.len() as u64,
            lines: 0,
            used: false,
            line_start: true,
            _open: open,
        })
    }

    /// Write one line, or a piece of one.
    fn write(&mut self, line: &[u8]) -> io::Result<()> {
        self.out.write_all(line)?;
        self.bytes += line.len() as u64;
        self.used = true;
        self.line_start = line.ends_with(b"\n");
        self.lines += u64::from(self.line_start);
        Ok(())
    }

    /// Whether `next` more bytes belong in a new file.
    fn is_full(&self, auto: &AutoLog, next: usize) -> bool {
        let bytes = self.bytes + next as u64;
        let full = auto.max_bytes.is_some_and(|max| bytes > max)
            || auto.max_lines.is_some_and(|max| self.lines >= max);
        let far_over = auto
            .max_bytes
            .is_some_and(|max| self.bytes > max + MAX_OVER);
        self.used && ((full && self.line_start) || far_over)
    }
}

/// The log of a session, in one file or several.
pub struct SessionLog {
    dir: PathBuf,
    device: LogDevice,
    auto: Option<AutoLog>,
    started: ZonedDateTime,
    strip: Option<AnsiStripper>,
    timestamps: bool,
    part: Part,
}

impl SessionLog {
    /// Create the first file, in the folder of the device in `dir`.
    pub fn create(
        dir: &Path,
        device: &LogDevice,
        format: LogFormat,
        auto: Option<AutoLog>,
    ) -> io::Result<Self> {
        let started = local_time::now();
        Ok(Self {
            part: Part::create(dir, device, auto.as_ref(), &started, None)?,
            dir: dir.to_owned(),
            device: device.clone(),
            auto,
            started,
            strip: format.strip_ansi.then(AnsiStripper::new),
            timestamps: format.timestamps,
        })
    }

    /// The file being written.
    pub fn path(&self) -> &Path {
        &self.part.path
    }

    /// Append terminal output. Returns the new file if one has begun.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<Option<PathBuf>> {
        let before = self.part.number;
        match &mut self.strip {
            Some(strip) => {
                let lines = strip.feed(bytes);
                self.write_lines(&lines)?;
            }
            None => self.append(bytes)?,
        }
        self.part.out.flush()?;
        Ok((self.part.number != before).then(|| self.part.path.clone()))
    }

    /// Write the unfinished last line and close the file.
    pub fn finish(mut self) -> io::Result<()> {
        if let Some(strip) = &mut self.strip {
            let rest = strip.finish();
            self.write_lines(&rest)?;
        }
        self.part.out.flush()
    }

    /// Whole lines. Their time is that of the line end: for a typed command
    /// the moment it was sent, not the moment the prompt appeared.
    fn write_lines(&mut self, text: &[u8]) -> io::Result<()> {
        if self.timestamps {
            let stamp = local_time::now()
                .strftime("[%Y-%m-%d %H:%M:%S] ")
                .to_string();
            self.append(&stamp_lines(text, &stamp))
        } else {
            self.append(text)
        }
    }

    /// Write `text`, in as many files as the limits make of it.
    fn append(&mut self, text: &[u8]) -> io::Result<()> {
        for line in text.split_inclusive(|&b| b == b'\n') {
            if let Some(auto) = &self.auto {
                if self.part.is_full(auto, line.len()) {
                    self.next_part()?;
                }
            }
            self.part.write(line)?;
        }
        Ok(())
    }

    fn next_part(&mut self) -> io::Result<()> {
        let next = Part::create(
            &self.dir,
            &self.device,
            self.auto.as_ref(),
            &self.started,
            Some(&self.part),
        )?;
        let mut full = std::mem::replace(&mut self.part, next);
        let end = if full.line_start { "" } else { "\n" };
        let text = self.device.words.next;
        writeln!(full.out, "{end}# {text}: {}", self.part.name)?;
        full.out.flush()
    }
}

/// Of a file that is not the first of its session.
struct Continued<'a> {
    /// Which one, from 2.
    number: u32,
    since: ZonedDateTime,
    /// Name of the file before.
    previous: &'a str,
}

/// The first lines of a log.
fn header(
    device: &LogDevice,
    started: &ZonedDateTime,
    auto: bool,
    part: Option<&Continued<'_>>,
) -> String {
    let words = device.words;
    let time = |time: &ZonedDateTime| time.strftime("%Y-%m-%d %H:%M:%S %:z").to_string();
    let mut lines = vec![words.title.to_owned()];
    let mut add = |name: &str, value: &str| lines.push(format!("{name}: {value}"));
    if let Some(name) = &device.name {
        add(words.device, name);
    }
    let host = &device.host;
    match &device.link {
        LogLink::Ssh { ip, port, username } => {
            let of_port = words.port;
            let address = match ip {
                Some(ip) if host.parse() != Ok(*ip) => format!("{host} ({ip}), {of_port} {port}"),
                _ => format!("{host}, {of_port} {port}"),
            };
            add(words.address, &address);
            add(words.user, username);
        }
        LogLink::Serial(line) => add("Port", &format!("{host}, {line}")),
    }
    let by = if auto {
        words.automatically
    } else {
        words.by_hand
    };
    add(words.started, &format!("{}, {by}", time(started)));
    if let Some(part) = part {
        add(
            words.part,
            &format!("{}, {}", part.number, time(&part.since)),
        );
        add(words.previous, part.previous);
    }
    let mut text = String::new();
    for line in lines {
        text.push_str("# ");
        // Names come from imports and shared lists too.
        text.extend(line.chars().map(|c| if c.is_control() { ' ' } else { c }));
        text.push('\n');
    }
    text.push('\n');
    text
}

/// Put `stamp` before every line of `text`.
fn stamp_lines(text: &[u8], stamp: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + stamp.len());
    for line in text.split_inclusive(|&b| b == b'\n') {
        out.extend_from_slice(stamp.as_bytes());
        out.extend_from_slice(line);
    }
    out
}

/// Logging of one terminal, switched on and off while it runs.
pub struct TerminalLog {
    device: LogDevice,
    state: Mutex<LogState>,
}

enum LogState {
    Off,
    On(Box<SessionLog>),
    /// The terminal is closed; nothing can be logged any more.
    Ended,
}

impl TerminalLog {
    /// Logging starts switched off.
    pub fn new(device: LogDevice) -> Self {
        Self {
            device,
            state: Mutex::new(LogState::Off),
        }
    }

    fn state(&self) -> MutexGuard<'_, LogState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Log from now on, to a new file in `dir`; with `auto` because the settings
    /// say so. Returns the file being written, or `None` if the terminal is
    /// already closed.
    pub fn start(
        &self,
        dir: &Path,
        format: LogFormat,
        auto: Option<AutoLog>,
    ) -> io::Result<Option<PathBuf>> {
        let mut state = self.state();
        match &*state {
            LogState::Ended => Ok(None),
            LogState::On(log) => Ok(Some(log.path().to_owned())),
            LogState::Off => {
                let log = SessionLog::create(dir, &self.device, format, auto)?;
                let path = log.path().to_owned();
                *state = LogState::On(Box::new(log));
                Ok(Some(path))
            }
        }
    }

    /// Append output if logging is on. Returns the new file if one has begun.
    /// An error switches logging off.
    pub fn write(&self, bytes: &[u8]) -> io::Result<Option<PathBuf>> {
        let mut state = self.state();
        let LogState::On(log) = &mut *state else {
            return Ok(None);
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::serial::SerialFlow;
    use std::collections::HashSet;

    const PLAIN: LogFormat = LogFormat {
        strip_ansi: true,
        timestamps: false,
    };
    const RAW: LogFormat = LogFormat {
        strip_ansi: false,
        timestamps: false,
    };

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rustremote-log-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn index(&self) -> AutoIndex {
            AutoIndex::new(&self.0)
        }

        /// Write `pieces` to an automatic log, and return the output in each of
        /// its files.
        fn split(
            &self,
            format: LogFormat,
            max_bytes: Option<u64>,
            max_lines: Option<u64>,
            pieces: &[&[u8]],
        ) -> Vec<String> {
            let auto = AutoLog {
                index: self.index(),
                max_bytes,
                max_lines,
            };
            let mut log = SessionLog::create(&self.0, &device(), format, Some(auto)).unwrap();
            for piece in pieces {
                log.write(piece).unwrap();
            }
            let last = log.path().to_owned();
            log.finish().unwrap();
            let files = self.files();
            assert_eq!(files.last(), Some(&last));
            files.iter().map(|path| output(path)).collect()
        }

        /// The automatic logs, first part first.
        fn files(&self) -> Vec<PathBuf> {
            let ids = self.index().ids().unwrap();
            let mut files: Vec<_> = ids
                .iter()
                .map(|id| log_name::path(&self.0, id).unwrap())
                .collect();
            files.sort_by_key(|path| log_name::parse(name(path)).unwrap().part);
            files
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn device() -> LogDevice {
        LogDevice {
            name: Some("core sw".into()),
            host: "sw1".into(),
            link: LogLink::Ssh {
                ip: Some([10, 0, 0, 1].into()),
                port: 22,
                username: "oper".into(),
            },
            words: LogWords::of(None),
        }
    }

    fn name(path: &Path) -> &str {
        path.file_name().unwrap().to_str().unwrap()
    }

    /// What a log contains beside its own remarks.
    fn output(path: &Path) -> String {
        let text = fs::read_to_string(path).unwrap();
        let (head, output) = text.split_once("\n\n").unwrap();
        assert!(head.lines().all(|line| line.starts_with("# ")), "{head}");
        match output.rsplit_once("# Continued in: ") {
            Some((output, _)) => output.to_owned(),
            None => output.to_owned(),
        }
    }

    #[test]
    fn writes_plain_text_in_the_folder_of_the_device() {
        let dir = Dir::new("plain");
        let mut log = SessionLog::create(&dir.0, &device(), PLAIN, None).unwrap();
        let path = log.path().to_owned();
        log.write(b"\x1b[32mok\x1b[0m\r\nprompt$ ").unwrap();
        log.finish().unwrap();
        assert_eq!(path.parent().unwrap(), dir.0.join("core sw (sw1)"));
        assert!(
            name(&path).ends_with(" core sw (sw1).log"),
            "{}",
            path.display()
        );
        assert_eq!(output(&path), "ok\nprompt$ \n");
    }

    #[test]
    fn logs_of_the_same_second_are_separate_files() {
        let dir = Dir::new("second");
        let logs: Vec<_> = (0..4)
            .map(|_| SessionLog::create(&dir.0, &device(), PLAIN, None).unwrap())
            .collect();
        let names: HashSet<_> = logs.iter().map(|log| name(log.path())).collect();
        assert_eq!(names.len(), 4);
        assert!(names.iter().all(|name| log_name::parse(name).is_some()));
    }

    #[test]
    fn a_log_begins_with_what_it_is_from() {
        let at = |s| {
            let zone = jiff::tz::TimeZone::fixed(jiff::tz::offset(3));
            let at = jiff::civil::date(2026, 12, 24).at(9, 5, s, 0);
            at.to_zoned_datetime(zone).unwrap()
        };
        let zone = "+03:00";
        assert_eq!(
            header(&device(), &at(0), false, None),
            format!(
                "# RustRemote session log\n\
                 # Device: core sw\n\
                 # Address: sw1 (10.0.0.1), port 22\n\
                 # User: oper\n\
                 # Started: 2026-12-24 09:05:00 {zone}, by hand\n\n"
            )
        );
        let turkish = LogDevice {
            host: "10.0.0.1".into(),
            words: LogWords::of(Some("tr")),
            ..device()
        };
        let part = Continued {
            number: 2,
            since: at(9),
            previous: "a.log",
        };
        assert_eq!(
            header(&turkish, &at(0), true, Some(&part)),
            format!(
                "# RustRemote oturum kaydı\n\
                 # Cihaz: core sw\n\
                 # Adres: 10.0.0.1, port 22\n\
                 # Kullanıcı: oper\n\
                 # Başlangıç: 2026-12-24 09:05:00 {zone}, otomatik\n\
                 # Bölüm: 2, 2026-12-24 09:05:09 {zone}\n\
                 # Önceki dosya: a.log\n\n"
            )
        );
        let serial = LogDevice {
            name: Some("line\none".into()),
            host: "COM3".into(),
            link: LogLink::Serial(SerialLine {
                flow: SerialFlow::Hardware,
                ..SerialLine::default()
            }),
            words: LogWords::of(None),
        };
        assert_eq!(
            header(&serial, &at(0), true, None),
            format!(
                "# RustRemote session log\n\
                 # Device: line one\n\
                 # Port: COM3, 9600 8N1 RTS/CTS\n\
                 # Started: 2026-12-24 09:05:00 {zone}, automatically\n\n"
            )
        );
        let unnamed = LogDevice {
            name: None,
            ..device()
        };
        assert!(!header(&unnamed, &at(0), false, None).contains("Device"));
    }

    #[test]
    fn a_full_file_goes_on_in_a_new_one() {
        let dir = Dir::new("parts");
        let pieces: &[&[u8]] = &[b"1\n2\n3\n4\n5", b"\n6\n", b"7\n8"];
        assert_eq!(
            dir.split(PLAIN, None, Some(2), pieces),
            ["1\n2\n", "3\n4\n", "5\n6\n", "7\n8\n"]
        );
        let files = dir.files();
        let text = |n: usize| fs::read_to_string(&files[n]).unwrap();
        assert!(text(1).contains(&format!("# Previous file: {}\n", name(&files[0]))));
        assert!(text(1).ends_with(&format!("# Continued in: {}\n", name(&files[2]))));
        assert!(!text(3).contains("Continued"));
    }

    #[test]
    fn a_new_file_is_reported() {
        let dir = Dir::new("report");
        let auto = AutoLog {
            index: dir.index(),
            max_bytes: None,
            max_lines: Some(2),
        };
        let mut log = SessionLog::create(&dir.0, &device(), PLAIN, Some(auto)).unwrap();
        assert_eq!(log.write(b"1\r\n2\r\n").unwrap(), None);
        let next = log.write(b"3\r\n").unwrap();
        assert_eq!(next.as_deref(), Some(log.path()));
    }

    #[test]
    fn files_do_not_get_bigger_than_allowed() {
        let dir = Dir::new("bytes");
        let line = [b"x".repeat(99), b"\n".to_vec()].concat();
        let lines = line.repeat(30);
        let files = dir.split(PLAIN, Some(1000), None, &[&lines[..1550], &lines[1550..]]);
        assert_eq!(files.concat().len(), 3000, "nothing is lost");
        assert!(files.len() >= 4, "{}", files.len());
        for file in dir.files() {
            let text = fs::read_to_string(file).unwrap();
            let end = text.find("# Continued in").unwrap_or(text.len());
            assert!(end <= 1000, "{end}");
        }
    }

    #[test]
    fn a_line_longer_than_a_file_is_not_split() {
        let dir = Dir::new("long");
        let long = "x".repeat(3000) + "\n";
        assert_eq!(
            dir.split(PLAIN, Some(1000), None, &[long.as_bytes(), b"y\n"]),
            [long.as_str(), "y\n"]
        );
    }

    #[test]
    fn raw_output_is_split_between_lines_only() {
        let dir = Dir::new("raw");
        assert_eq!(
            dir.split(RAW, None, Some(1), &[b"\x1b[1ma", b"b\r\n\x1b[", b"0mc"]),
            ["\x1b[1mab\r\n", "\x1b[0mc"]
        );
        let endless = "x".repeat(700_000);
        let dir = Dir::new("endless");
        let files = dir.split(RAW, Some(1000), None, &[endless.as_bytes(); 3]);
        assert_eq!(
            files
                .iter()
                .map(|text| text.trim_end().len())
                .collect::<Vec<_>>(),
            [1_400_000, 700_000]
        );
    }

    #[test]
    fn the_settings_say_when_a_file_is_full() {
        let dir = Dir::new("settings");
        let limits = |max_file_mb, max_file_lines| {
            let settings = LoggingSettings {
                max_file_mb,
                max_file_lines,
                ..LoggingSettings::default()
            };
            let auto = AutoLog::new(dir.index(), &settings);
            (auto.max_bytes, auto.max_lines)
        };
        assert_eq!(limits(0, 0), (None, None));
        assert_eq!(limits(2, 5000), (Some(2 * 1024 * 1024), Some(5000)));
    }

    #[test]
    fn a_log_started_by_hand_is_one_file_and_not_on_the_list() {
        let dir = Dir::new("hand");
        let mut log = SessionLog::create(&dir.0, &device(), PLAIN, None).unwrap();
        assert_eq!(log.write(&b"line\n".repeat(200_000)).unwrap(), None);
        assert!(dir.index().ids().unwrap().is_empty());
    }

    #[test]
    fn a_log_is_open_until_it_is_finished() {
        let dir = Dir::new("open");
        // A name of its own: the other tests write logs of the same second.
        let device = LogDevice {
            name: Some("open sw".into()),
            ..device()
        };
        let log = SessionLog::create(&dir.0, &device, PLAIN, None).unwrap();
        let id = format!("open sw (sw1)/{}", name(log.path()));
        assert!(is_open(&id));
        log.finish().unwrap();
        assert!(!is_open(&id));
    }

    #[test]
    fn every_line_gets_the_stamp() {
        let stamped = |text: &str| String::from_utf8(stamp_lines(text.as_bytes(), "[t] ")).unwrap();
        assert_eq!(stamped("a\n\nb\n"), "[t] a\n[t] \n[t] b\n");
        assert_eq!(stamped(""), "");
    }

    #[test]
    fn lines_are_stamped_once_even_if_they_arrive_in_pieces() {
        let dir = Dir::new("stamp");
        let format = LogFormat {
            strip_ansi: true,
            timestamps: true,
        };
        let mut log = SessionLog::create(&dir.0, &device(), format, None).unwrap();
        for piece in ["sw1# sh", "ow ver\r", "\nJunos\r\nsw1# "] {
            log.write(piece.as_bytes()).unwrap();
        }
        let path = log.path().to_owned();
        log.finish().unwrap();
        let text = output(&path);
        let lines: Vec<_> = text
            .lines()
            .map(|line| {
                let (stamp, rest) = line.split_at(22);
                jiff::civil::DateTime::strptime("[%Y-%m-%d %H:%M:%S] ", stamp).unwrap();
                rest
            })
            .collect();
        assert_eq!(lines, ["sw1# show ver", "Junos", "sw1# "]);
    }

    #[test]
    fn raw_logs_get_no_timestamps() {
        let settings = LoggingSettings {
            strip_ansi: false,
            timestamps: true,
            ..LoggingSettings::default()
        };
        assert!(!LogFormat::from(&settings).timestamps);
    }

    #[test]
    fn logging_can_be_switched_while_the_terminal_runs() {
        let dir = Dir::new("switch");
        let log = TerminalLog::new(device());
        log.write(b"before\r\n").unwrap();
        assert!(!dir.0.exists(), "nothing is written while logging is off");

        let start = || log.start(&dir.0, PLAIN, None).unwrap();
        let first = start().unwrap();
        assert_eq!(start().unwrap(), first);
        log.write(b"one\r\n").unwrap();
        log.stop().unwrap();
        log.write(b"between\r\n").unwrap();
        let second = start().unwrap();
        log.write(b"two\r\n").unwrap();
        log.end().unwrap();
        assert_eq!(output(&first), "one\n");
        assert_eq!(output(&second), "two\n");

        assert_eq!(start(), None);
        log.stop().unwrap();
        assert_eq!(start(), None);
        assert_eq!(fs::read_dir(first.parent().unwrap()).unwrap().count(), 2);
    }

    #[test]
    fn default_dir_is_logs_under_app_data() {
        let base = Path::new("/data");
        assert_eq!(log_dir(None, base), base.join("logs"));
        assert_eq!(log_dir(Some(" "), base), base.join("logs"));
        assert_eq!(log_dir(Some("/x"), base), PathBuf::from("/x"));
    }
}
