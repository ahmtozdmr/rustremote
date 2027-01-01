//! What was done to services of servers: `<app data>/logs/services.log`, one
//! line for each finished action, rotated by size.
//!
//! A file of its own, so that other messages do not push these lines out. It is
//! not encrypted: it names servers and accounts, never a password.

use std::sync::{Mutex, OnceLock};

use crate::app_log::{self, RotatingFile};

/// Two older files of this size are kept. Room for thousands of actions.
const MAX_BYTES: u64 = 1024 * 1024;

static LOG: OnceLock<Mutex<RotatingFile>> = OnceLock::new();

/// An action on a service that is finished, or has failed.
pub struct ServiceRecord<'a> {
    /// `windows` or `linux`.
    pub system: &'static str,
    /// `start`, `stop` or `restart`.
    pub action: &'static str,
    /// Short name of the service.
    pub service: &'a str,
    /// Services that were stopped or restarted with it.
    pub with: &'a [String],
    /// Address of the server.
    pub host: &'a str,
    /// Account used on the server.
    pub account: &'a str,
    /// `None`: it worked. Else the error, short.
    pub problem: Option<&'a str>,
}

/// Write it down. A failure is only told to the app log: the action is done.
pub fn record(what: &ServiceRecord<'_>) {
    let Some(dir) = app_log::dir() else { return };
    let log = LOG.get_or_init(|| Mutex::new(RotatingFile::new(dir, "services.log", MAX_BYTES)));
    let time = crate::local_time::now().strftime("%Y-%m-%d %H:%M:%S %:z");
    let line = format!("{time} {}\n", line(what));
    let mut log = log.lock().unwrap_or_else(|p| p.into_inner());
    if let Err(err) = log.append(&line) {
        tracing::warn!("services.log could not be written: {err}");
    }
}

fn line(what: &ServiceRecord<'_>) -> String {
    let ServiceRecord { system, action, .. } = what;
    let mut line = format!("{system} {action} service={}", quoted(what.service));
    if !what.with.is_empty() {
        line += &format!(" with={}", quoted(&what.with.join(", ")));
    }
    line += &format!(" host={}", quoted(what.host));
    line += &format!(" account={}", quoted(what.account));
    match what.problem {
        None => line += " result=ok",
        Some(problem) => line += &format!(" result=failed error={}", quoted(problem)),
    }
    app_log::redact(&line)
}

/// Names come from servers: none may end the line or its field.
fn quoted(text: &str) -> String {
    let clean = |c: char| match c {
        '"' => '\'',
        c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => ' ',
        c => c,
    };
    format!("\"{}\"", text.chars().map(clean).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_who_did_what_where() {
        let with = ["Fax".to_owned(), "PrintNotify".to_owned()];
        let mut what = ServiceRecord {
            system: "windows",
            action: "restart",
            service: "Spooler",
            with: &with,
            host: "192.0.2.5",
            account: r"FIRMA\ops",
            problem: None,
        };
        assert_eq!(
            line(&what),
            r#"windows restart service="Spooler" with="Fax, PrintNotify" host="192.0.2.5" account="FIRMA\ops" result=ok"#
        );
        what.with = &[];
        what.problem = Some("Windows error 5");
        // A name cannot add a line or a field.
        what.service = "a\" result=ok\r\nwindows stop";
        assert_eq!(
            line(&what),
            r#"windows restart service="a' result=ok  windows stop" host="192.0.2.5" account="FIRMA\ops" result=failed error="Windows error 5""#
        );
    }
}
