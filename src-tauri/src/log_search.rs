//! The session logs on disk: list them, search them, read a part of one.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use rustremote_proto_ssh::AnsiStripper;
use serde::Serialize;

use crate::log_name;

/// Characters of a long line that are returned with a search hit.
const EXCERPT: usize = 400;
/// Characters kept before the first hit when a long line is cut.
const BEFORE_HIT: usize = 80;

/// A session log file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogFile {
    /// The id of the log, see [`log_name::path`]: its file name, after the
    /// folder of the device and `/` if it is in one.
    pub name: String,
    /// Address as in the file name, see [`log_name::sanitize_host`].
    pub host: String,
    /// Local start time, `YYYY-MM-DD HH:MM:SS`.
    pub started: String,
    /// Bytes.
    pub size: u64,
    /// Name of the connection when the log was written, in logs since 0.3.1.
    pub device: Option<String>,
    /// Which file of a long session, from 1.
    pub part: u32,
    /// Started by itself: counts for the limits and may be deleted by them.
    pub auto: bool,
}

/// One line of a log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogLine {
    /// Line number, from 1.
    pub number: usize,
    /// Text without escape sequences.
    pub text: String,
    /// Start and end of every hit in `text`, in UTF-16 units as the UI counts.
    pub hits: Vec<(usize, usize)>,
}

/// The lines of one log that contain the searched text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// File name.
    pub name: String,
    /// The first matching lines.
    pub lines: Vec<LogLine>,
    /// There are more matching lines in this log.
    pub more: bool,
}

/// Result of a search.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct SearchResult {
    /// Logs with a hit, in the order asked for.
    pub files: Vec<Found>,
    /// Too many hits: the remaining logs were not searched.
    pub truncated: bool,
    /// Logs that could not be read.
    pub unreadable: Vec<String>,
}

/// A part of a log.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LogPage {
    /// Lines in the whole log.
    pub total: usize,
    /// The lines asked for.
    pub lines: Vec<LogLine>,
}

/// How much a search returns.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Matching lines per log.
    pub per_file: usize,
    /// Matching lines altogether.
    pub total: usize,
}

/// Host of a log named as up to 0.3.0, where the second log of the same second is
/// called `<host>_2`.
fn old_host<'a>(start: &str, host: &'a str, names: &HashSet<&str>) -> &'a str {
    match host.rsplit_once('_') {
        Some((first, n))
            if n.parse::<u32>().is_ok_and(|n| n >= 2)
                && names.contains(format!("{start}_{first}.log").as_str()) =>
        {
            first
        }
        _ => host,
    }
}

/// Every session log in `dir` and in the folders of the devices there, newest
/// first. A folder that is not there yet is empty. No log is marked as `auto`.
pub fn list(dir: &Path) -> io::Result<Vec<LogFile>> {
    let entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            // One that cannot be read does not hide the others.
            for entry in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                if let Ok(file) = entry.file_name().into_string() {
                    add(&mut found, dir, format!("{name}/{file}"), &entry);
                }
            }
        } else {
            add(&mut found, dir, name, &entry);
        }
    }
    let names: HashSet<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    let mut logs: Vec<_> = found
        .iter()
        .filter_map(|(id, size)| {
            let name = log_name::parse(id.rsplit('/').next()?)?;
            let (date, time) = name.start.split_once('_')?;
            let host = if name.old {
                old_host(name.start, name.host, &names)
            } else {
                name.host
            };
            Some(LogFile {
                name: id.clone(),
                host: host.to_owned(),
                started: format!("{date} {}", time.replace('-', ":")),
                size: *size,
                device: name.device.map(str::to_owned),
                part: name.part,
                auto: false,
            })
        })
        .collect();
    logs.sort_by(|a, b| {
        let key = |log: &LogFile| (log.started.clone(), log.part, log.name.clone());
        key(b).cmp(&key(a))
    });
    Ok(logs)
}

/// Add `entry` with its size if it is a session log.
fn add(found: &mut Vec<(String, u64)>, dir: &Path, id: String, entry: &fs::DirEntry) {
    if log_name::path(dir, &id).is_none() {
        return;
    }
    // Deleted in the meantime: leave it out.
    if let Ok(meta) = entry.metadata() {
        if meta.is_file() {
            found.push((id, meta.len()));
        }
    }
}

/// Path of the log `id` in `dir`; an error for anything that is not a log there.
fn log_path(dir: &Path, id: &str) -> io::Result<PathBuf> {
    log_name::path(dir, id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a session log"))
}

/// Call `line` with the number and text of every line until it returns `false`.
/// Logs written with escape sequences are read as plain text as well.
fn each_line(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    mut line: impl FnMut(usize, &str) -> bool,
) -> io::Result<()> {
    let mut input = BufReader::with_capacity(64 * 1024, File::open(path)?);
    let mut strip = AnsiStripper::new();
    let mut number = 0;
    loop {
        if cancelled() {
            return Ok(());
        }
        let chunk = input.fill_buf()?;
        let read = chunk.len();
        let text = if read == 0 {
            strip.finish()
        } else {
            strip.feed(chunk)
        };
        input.consume(read);
        for bytes in text.split_inclusive(|&b| b == b'\n') {
            number += 1;
            let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
            if !line(number, &String::from_utf8_lossy(bytes)) {
                return Ok(());
            }
        }
        if read == 0 {
            return Ok(());
        }
    }
}

/// Lower case without Turkish accents, one character for one; İ, I, ı and i are
/// the same (as `fold` in `ui/src/search.ts`).
fn fold_char(c: char) -> char {
    match c {
        'a'..='z' | ' '..='@' => c,
        'I' | 'İ' | 'ı' => 'i',
        'A'..='Z' => c.to_ascii_lowercase(),
        'ş' | 'Ş' => 's',
        'ğ' | 'Ğ' => 'g',
        'ç' | 'Ç' => 'c',
        'ö' | 'Ö' => 'o',
        'ü' | 'Ü' | 'û' | 'Û' => 'u',
        'â' | 'Â' => 'a',
        'î' | 'Î' => 'i',
        _ => {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) => l,
                _ => c,
            }
        }
    }
}

fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Where the folded `query` is in `text`: start and end, counted in characters.
fn find(text: &str, query: &str) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    let folded = fold(text);
    let length = query.chars().count();
    let (mut byte, mut chars) = (0, 0);
    folded
        .match_indices(query)
        .map(|(at, _)| {
            chars += folded[byte..at].chars().count();
            byte = at;
            (chars, chars + length)
        })
        .collect()
}

/// A line for the UI. `cut` shortens a long one to the part around its first hit.
fn to_line(number: usize, text: &str, hits: &[(usize, usize)], cut: bool) -> LogLine {
    let chars: Vec<char> = text.chars().collect();
    let first = hits.first().map_or(0, |hit| hit.0);
    let (from, to) = if cut && chars.len() > EXCERPT {
        let from = first.saturating_sub(BEFORE_HIT);
        (from, (from + EXCERPT).min(chars.len()))
    } else {
        (0, chars.len())
    };
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    // Position of every kept character in UTF-16 units.
    let mut units = out.encode_utf16().count();
    let mut at = Vec::with_capacity(to - from + 1);
    for &c in &chars[from..to] {
        at.push(units);
        units += c.len_utf16();
        out.push(c);
    }
    at.push(units);
    if to < chars.len() {
        out.push('…');
    }
    LogLine {
        number,
        text: out,
        hits: hits
            .iter()
            .filter(|(start, _)| *start < to)
            .map(|&(start, end)| (at[start - from], at[end.min(to) - from]))
            .collect(),
    }
}

/// Lines containing `query` in the logs `names`, ignoring case and Turkish accents.
/// Stops early once `cancelled` says so.
pub fn search(
    dir: &Path,
    names: &[String],
    query: &str,
    limits: Limits,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<SearchResult> {
    let paths = names
        .iter()
        .map(|name| log_path(dir, name))
        .collect::<io::Result<Vec<_>>>()?;
    let mut result = SearchResult::default();
    let query = fold(query.trim());
    if query.is_empty() {
        return Ok(result);
    }
    let mut left = limits.total;
    for (name, path) in names.iter().zip(paths) {
        if cancelled() {
            break;
        }
        if left == 0 {
            result.truncated = true;
            break;
        }
        let most = limits.per_file.min(left);
        let mut found = Found {
            name: name.clone(),
            lines: Vec::new(),
            more: false,
        };
        let read = each_line(&path, cancelled, |number, text| {
            let hits = find(text, &query);
            if hits.is_empty() {
                return true;
            }
            if found.lines.len() == most {
                found.more = true;
                return false;
            }
            found.lines.push(to_line(number, text, &hits, true));
            true
        });
        if let Err(err) = read {
            tracing::warn!("a session log could not be searched: {err}");
            result.unreadable.push(name.clone());
        }
        if !found.lines.is_empty() {
            left -= found.lines.len();
            result.files.push(found);
        }
    }
    Ok(result)
}

/// `count` lines of a log starting with line `from`, with the hits of `query`.
pub fn read(dir: &Path, name: &str, from: usize, count: usize, query: &str) -> io::Result<LogPage> {
    let path = log_path(dir, name)?;
    let query = fold(query.trim());
    let mut page = LogPage {
        total: 0,
        lines: Vec::new(),
    };
    each_line(&path, &|| false, |number, text| {
        page.total = number;
        if number >= from && page.lines.len() < count {
            page.lines
                .push(to_line(number, text, &find(text, &query), false));
        }
        true
    })?;
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        per_file: 100,
        total: 1000,
    };

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "rustremote-log-search-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            for (file, text) in files {
                fs::write(dir.join(file), text).unwrap();
            }
            Self(dir)
        }

        fn search(&self, names: &[&str], query: &str, limits: Limits) -> SearchResult {
            let names: Vec<_> = names.iter().map(|n| (*n).to_owned()).collect();
            search(&self.0, &names, query, limits, &|| false).unwrap()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const A: &str = "2026-12-23_09-00-00_10.0.0.1.log";
    const B: &str = "2026-12-24_10-00-00_sw_core.log";

    #[test]
    fn lists_only_session_logs_newest_first() {
        let dir = Dir::new(
            "list",
            &[
                (A, "abc"),
                (B, ""),
                ("app.log", "x"),
                ("2026-12-24_notes.log", "x"),
                ("2026-12-24_10-00-00_sw core.log", "x"),
                ("2026-12-24_10-00-00_.log", "x"),
            ],
        );
        fs::create_dir(dir.0.join("2026-12-24_11-00-00_folder.log")).unwrap();
        let logs = list(&dir.0).unwrap();
        assert_eq!(logs.len(), 2, "{logs:?}");
        assert_eq!((logs[0].host.as_str(), logs[0].size), ("sw_core", 0));
        assert_eq!(
            logs[1],
            LogFile {
                name: A.into(),
                host: "10.0.0.1".into(),
                started: "2026-12-23 09:00:00".into(),
                size: 3,
                device: None,
                part: 1,
                auto: false,
            }
        );
        assert_eq!(list(&dir.0.join("missing")).unwrap(), []);
    }

    #[test]
    fn the_second_log_of_a_second_belongs_to_the_same_host() {
        let dir = Dir::new(
            "suffix",
            &[
                ("2026-12-24_10-00-00_sw.log", ""),
                ("2026-12-24_10-00-00_sw_2.log", ""),
                // No first log beside it: a host that is called so.
                ("2026-12-24_10-00-01_rack_2.log", ""),
            ],
        );
        let mut hosts: Vec<_> = list(&dir.0).unwrap().into_iter().map(|l| l.host).collect();
        hosts.sort();
        assert_eq!(hosts, ["rack_2", "sw", "sw"]);
    }

    #[test]
    fn logs_in_the_folders_of_the_devices_are_listed_too() {
        let dir = Dir::new("folders", &[(A, "abc"), (B, "")]);
        let folder = dir.0.join("sw (10.0.0.1)");
        fs::create_dir(&folder).unwrap();
        for (file, text) in [
            ("2026-12-24_09-00-00 sw (10.0.0.1).log", "one\n"),
            ("2026-12-24_09-00-00 sw (10.0.0.1) p2.log", "two\n"),
            ("notes.log", "one\n"),
        ] {
            fs::write(folder.join(file), text).unwrap();
        }
        fs::create_dir(folder.join("deeper")).unwrap();
        fs::write(
            folder
                .join("deeper")
                .join("2026-12-24_09-00-00 sw (10.0.0.1).log"),
            "",
        )
        .unwrap();
        let logs = list(&dir.0).unwrap();
        let names: Vec<_> = logs.iter().map(|l| l.name.as_str()).collect();
        let first = "sw (10.0.0.1)/2026-12-24_09-00-00 sw (10.0.0.1).log";
        let second = "sw (10.0.0.1)/2026-12-24_09-00-00 sw (10.0.0.1) p2.log";
        assert_eq!(names, [B, second, first, A]);
        assert_eq!(logs[2].device.as_deref(), Some("sw"));
        assert_eq!((logs[2].host.as_str(), logs[1].part), ("10.0.0.1", 2));
        assert_eq!(logs[3].device, None);

        let found = dir.search(&[second, first, A], "o", LIMITS);
        assert_eq!(found.files.len(), 2);
        assert_eq!(read(&dir.0, second, 1, 5, "").unwrap().lines[0].text, "two");
    }

    #[test]
    fn finds_text_in_any_case_and_with_turkish_letters() {
        let dir = Dir::new(
            "find",
            &[
                (A, "bir\n😀 IŞIK ışık\nLink DOWN\n"),
                (B, "\x1b[31mlink\x1b[0m down\nx"),
            ],
        );
        let result = dir.search(&[B, A], "Link Down", LIMITS);
        assert_eq!(result.files.len(), 2);
        assert_eq!(result.files[0].name, B);
        assert_eq!(result.files[0].lines[0].text, "link down");
        assert_eq!(result.files[1].lines[0].number, 3);

        // The emoji is two UTF-16 units.
        let result = dir.search(&[A, B], "isik", LIMITS);
        assert_eq!(result.files.len(), 1);
        assert_eq!(result.files[0].lines[0].hits, [(3, 7), (8, 12)]);

        // The unfinished last line counts too; an empty search finds nothing.
        assert_eq!(dir.search(&[B], "x", LIMITS).files[0].lines[0].number, 2);
        assert_eq!(dir.search(&[A, B], "  ", LIMITS), SearchResult::default());
    }

    #[test]
    fn search_is_limited_and_says_so() {
        let dir = Dir::new("limit", &[(A, "a\na\na\n"), (B, "a\na\n")]);
        let limits = |per_file, total| Limits { per_file, total };
        let result = dir.search(&[A, B], "a", limits(2, 100));
        let counts: Vec<_> = result
            .files
            .iter()
            .map(|f| (f.lines.len(), f.more))
            .collect();
        assert_eq!(counts, [(2, true), (2, false)]);
        assert!(!result.truncated);

        let result = dir.search(&[A, B], "a", limits(100, 3));
        assert_eq!(result.files.len(), 1);
        assert!(result.truncated);
    }

    #[test]
    fn long_lines_are_cut_around_the_hit() {
        let long = format!("{}needle{}", "x".repeat(5000), "y".repeat(5000));
        let dir = Dir::new("long", &[(A, &long)]);
        let result = dir.search(&[A], "needle", LIMITS);
        let line = &result.files[0].lines[0];
        assert!(line.text.chars().count() <= EXCERPT + 2);
        let (start, end) = line.hits[0];
        let units: Vec<u16> = line.text.encode_utf16().collect();
        assert_eq!(String::from_utf16(&units[start..end]).unwrap(), "needle");
        assert!(line.text.starts_with('…') && line.text.ends_with('…'));
    }

    #[test]
    fn names_outside_the_folder_are_refused_and_missing_logs_reported() {
        let dir = Dir::new("names", &[(A, "a"), ("app.log", "a")]);
        for name in ["app.log", "../x", "2026-12-24_10-00-00_../../x.log", ""] {
            assert!(read(&dir.0, name, 1, 10, "").is_err(), "{name}");
            assert!(search(&dir.0, &[name.to_owned()], "a", LIMITS, &|| false).is_err());
        }
        let result = dir.search(&[B, A], "a", LIMITS);
        assert_eq!(result.unreadable, [B]);
        assert_eq!(result.files.len(), 1);
    }

    #[test]
    fn a_cancelled_search_stops() {
        let dir = Dir::new("cancel", &[(A, "a\n")]);
        let result = search(&dir.0, &[A.to_owned()], "a", LIMITS, &|| true).unwrap();
        assert_eq!(result.files, []);
    }

    #[test]
    fn reads_a_part_with_the_hits() {
        let dir = Dir::new("read", &[(A, "one\ntwo\nthree\nfour\n")]);
        let page = read(&dir.0, A, 2, 2, "T").unwrap();
        assert_eq!(page.total, 4);
        let lines: Vec<_> = page
            .lines
            .iter()
            .map(|l| (l.number, l.text.as_str()))
            .collect();
        assert_eq!(lines, [(2, "two"), (3, "three")]);
        assert_eq!(page.lines[1].hits, [(0, 1)]);
        assert_eq!(read(&dir.0, A, 9, 2, "").unwrap().lines, []);
    }
}
