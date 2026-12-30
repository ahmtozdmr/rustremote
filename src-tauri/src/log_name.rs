//! Names of the session logs on disk: a folder per device, and in it
//! `YYYY-MM-DD_HH-MM-SS <name> (<address>).log`. Up to 0.3.0 all logs were in
//! one folder as `YYYY-MM-DD_HH-MM-SS_<address>.log`; those are still read.

use std::path::{Path, PathBuf};

use jiff::ZonedDateTime;

/// Bytes of a device name kept in file names. With the longest address and all
/// else a file name stays below the 255 bytes that file systems allow.
const MAX_NAME: usize = 64;
/// Characters of an address kept in file names.
const MAX_HOST: usize = 64;

/// What the name of a log file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogName<'a> {
    /// Local start time as in the name, `YYYY-MM-DD_HH-MM-SS`.
    pub start: &'a str,
    /// Name of the connection, see [`clean_name`].
    pub device: Option<&'a str>,
    /// Address, see [`sanitize_host`].
    pub host: &'a str,
    /// Which file of a long session, from 1.
    pub part: u32,
    /// Named as up to 0.3.0.
    pub old: bool,
}

/// Address safe for a file name: anything but letters, digits, `.`, `-`
/// and `_` becomes `_`.
pub fn sanitize_host(host: &str) -> String {
    let s: String = host
        .trim()
        .chars()
        .map(|c| if is_host_char(c) { c } else { '_' })
        .take(MAX_HOST)
        .collect();
    if s.is_empty() {
        "host".into()
    } else {
        s
    }
}

fn is_host_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')
}

/// Name of a connection safe for a file name on every system. `None` if
/// nothing is left of it.
pub fn clean_name(name: &str) -> Option<String> {
    let mut clean = String::new();
    for c in name.trim().chars() {
        let c = if is_name_char(c) { c } else { '_' };
        if clean.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        clean.push(c);
    }
    let clean = clean.trim_end();
    (!clean.is_empty()).then(|| clean.to_owned())
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || " ._-+()[]&#,'=@".contains(c)
}

/// How the logs of a device are called: `name (address)`, or the address alone.
/// The same as `logLabel` in `ui/src/sessionLogs.ts`.
pub fn label(name: Option<&str>, host: &str) -> String {
    let host = sanitize_host(host);
    match name.and_then(clean_name).filter(|name| *name != host) {
        Some(name) => format!("{name} ({host})"),
        None => host,
    }
}

/// Folder for the logs of a device with this [`label`].
pub fn folder(label: &str) -> String {
    // Windows drops dots and spaces at the end, and keeps some names for devices,
    // also with an extension.
    let name = label.trim_end_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let port = |prefix: &str| {
        stem.get(..3)
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
            && stem.len() == 4
            && stem.ends_with(|c: char| c.is_ascii_digit())
    };
    if name.is_empty() {
        "host".into()
    } else if ["con", "prn", "aux", "nul"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || port("com")
        || port("lpt")
    {
        format!("_{name}")
    } else {
        name.into()
    }
}

/// Name of a log file. `copy` tells files of the same device and second apart, from 1.
pub fn file(start: &ZonedDateTime, label: &str, part: u32, copy: u32) -> String {
    let mut name = format!("{} {label}", start.strftime("%Y-%m-%d_%H-%M-%S"));
    if part > 1 {
        name.push_str(&format!(" p{part}"));
    }
    if copy > 1 {
        name.push_str(&format!(" ~{copy}"));
    }
    name.push_str(".log");
    name
}

/// `None` for any name that is not one of a session log.
pub fn parse(file: &str) -> Option<LogName<'_>> {
    let (start, rest) = file.strip_suffix(".log")?.split_at_checked(19)?;
    let is_start = start.bytes().enumerate().all(|(at, b)| match at {
        4 | 7 | 13 | 16 => b == b'-',
        10 => b == b'_',
        _ => b.is_ascii_digit(),
    });
    if !is_start {
        return None;
    }
    let is_host = |host: &str| !host.is_empty() && host.chars().all(is_host_char);
    if let Some(host) = rest.strip_prefix('_') {
        return is_host(host).then_some(LogName {
            start,
            device: None,
            host,
            part: 1,
            old: true,
        });
    }
    let rest = rest.strip_prefix(' ')?;
    let (rest, _) = split_number(rest, " ~");
    let (rest, part) = split_number(rest, " p");
    let (device, host) = match rest
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
    {
        Some((device, host)) => (Some(device), host),
        None => (None, rest),
    };
    let is_device = |device: &str| !device.is_empty() && device.chars().all(is_name_char);
    (is_host(host) && device.is_none_or(is_device)).then_some(LogName {
        start,
        device,
        host,
        part: part.unwrap_or(1),
        old: false,
    })
}

/// `text` without `mark` and the number from 2 at its end, and the number.
fn split_number<'a>(text: &'a str, mark: &str) -> (&'a str, Option<u32>) {
    text.rsplit_once(mark)
        .filter(|(_, number)| number.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|(rest, number)| Some((rest, number.parse().ok().filter(|n| *n > 1)?)))
        .map_or((text, None), |(rest, number)| (rest, Some(number)))
}

/// Path of the log `id` in the log folder `dir`: a file name, or the name of a
/// folder in `dir`, `/` and a file name. `None` for everything else, so that an
/// id never leads out of `dir`.
pub fn path(dir: &Path, id: &str) -> Option<PathBuf> {
    let (folder, file) = match id.split_once('/') {
        Some((folder, file)) => (Some(folder), file),
        None => (None, id),
    };
    parse(file)?;
    let Some(folder) = folder else {
        return Some(dir.join(file));
    };
    let plain = !folder.is_empty()
        && !folder.ends_with(['.', ' '])
        && !folder.contains(|c: char| matches!(c, '/' | '\\' | ':') || c.is_control());
    plain.then(|| dir.join(folder).join(file))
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

    // The same cases are in ui/tests/sessionLogs.test.ts.
    #[test]
    fn a_device_is_called_by_name_and_address() {
        for (name, host, expected) in [
            (
                Some("Çekirdek SW-1"),
                "10.0.0.1",
                "Çekirdek SW-1 (10.0.0.1)",
            ),
            (Some(" a/b:c*?\"<>|\\\n "), "h", "a_b_c_______ (h)"),
            (Some("kat 2 (yedek)"), "COM3", "kat 2 (yedek) (COM3)"),
            (Some("😀"), "h", "_ (h)"),
            (Some("  "), "10.0.0.1", "10.0.0.1"),
            (Some("10.0.0.1"), "10.0.0.1", "10.0.0.1"),
            (None, "fe80::1", "fe80__1"),
        ] {
            assert_eq!(label(name, host), expected);
        }
        let long = format!("x{}", "ş".repeat(80));
        assert_eq!(label(Some(&long), "h"), format!("{} (h)", &long[..63]));
    }

    #[test]
    fn folders_are_valid_on_windows() {
        for (label, expected) in [
            ("sw (10.0.0.1)", "sw (10.0.0.1)"),
            ("COM3", "_COM3"),
            ("nul.corp.local", "_nul.corp.local"),
            ("com3 (COM3)", "com3 (COM3)"),
            ("srv.corp.", "srv.corp"),
            ("..", "host"),
        ] {
            assert_eq!(folder(label), expected);
        }
    }

    #[test]
    fn names_are_read_back() {
        let start = jiff::civil::date(2026, 12, 24)
            .at(9, 5, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap();
        for (name, host) in [
            (Some("sw"), "10.0.0.1"),
            (Some("a (b) p2"), "COM3"),
            (None, "fe80::1"),
        ] {
            for (part, copy) in [(1, 1), (3, 1), (1, 2), (12, 4)] {
                let file = file(&start, &label(name, host), part, copy);
                let read = parse(&file).unwrap_or_else(|| panic!("{file}"));
                assert_eq!(read.start, "2026-12-24_09-05-00");
                assert_eq!(read.device, name, "{file}");
                assert_eq!(read.host, sanitize_host(host));
                assert_eq!((read.part, read.old), (part, false), "{file}");
            }
        }
        assert_eq!(
            file(&start, "sw (h)", 2, 1),
            "2026-12-24_09-05-00 sw (h) p2.log"
        );
    }

    #[test]
    fn names_up_to_0_3_0_are_read() {
        let read = parse("2026-12-24_10-00-00_sw_core.log").unwrap();
        assert_eq!(
            read,
            LogName {
                start: "2026-12-24_10-00-00",
                device: None,
                host: "sw_core",
                part: 1,
                old: true,
            }
        );
    }

    #[test]
    fn other_files_are_no_logs() {
        for name in [
            "app.log",
            "2026-12-24_notes.log",
            "2026-12-24_10-00-00_.log",
            "2026-12-24_10-00-00_sw core.log",
            "2026-12-24_10-00-00 .log",
            "2026-12-24_10-00-00 sw (h.log",
            "2026-12-24_10-00-00 sw (h) x.log",
            "2026-12-24_10-00-00 sw (h) p0.log",
            "2026-12-24_10-00-00 a/b (h).log",
            "2026-12-24_10-00-00 ..\\x (h).log",
            "2026-12-24_10-00-00 sw (h).txt",
            "2026-12-24_10-00-0ş sw (h).log",
        ] {
            assert_eq!(parse(name), None, "{name}");
        }
    }

    #[test]
    fn an_id_stays_in_the_log_folder() {
        let dir = Path::new("logs");
        let old = "2026-12-24_10-00-00_sw.log";
        let new = "2026-12-24_10-00-00 sw (h).log";
        assert_eq!(path(dir, old), Some(dir.join(old)));
        assert_eq!(
            path(dir, &format!("sw (h)/{new}")),
            Some(dir.join("sw (h)").join(new))
        );
        for id in [
            "",
            "app.log",
            "sw (h)/app.log",
            &format!("../{new}"),
            &format!("./{new}"),
            &format!(".. /{new}"),
            &format!("/{new}"),
            &format!("a/b/{new}"),
            &format!("a\\b/{new}"),
            &format!("C:/{new}"),
        ] {
            assert_eq!(path(dir, id), None, "{id}");
        }
    }
}
