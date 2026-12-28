//! Events of a Windows server. They come as XML from servers that allow
//! "Remote Event Log Management", else as records of the older interface, which
//! needs nothing but the port of file sharing.

use roxmltree::Document;
use serde::{Deserialize, Serialize};

/// Which log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum EventLog {
    System,
    Application,
}

impl EventLog {
    /// Name in Windows.
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Application => "Application",
        }
    }
}

/// How bad an event is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum EventLevel {
    Critical,
    Error,
    Warning,
    Information,
}

impl EventLevel {
    /// `Level` of an event; 0 ("always") and 5 ("verbose") are for information.
    fn from_level(level: u32) -> Self {
        match level {
            1 => Self::Critical,
            2 => Self::Error,
            3 => Self::Warning,
            _ => Self::Information,
        }
    }

    /// `EventType` of an old record; 16 is a failed audit.
    fn from_kind(kind: u16) -> Self {
        match kind {
            1 | 16 => Self::Error,
            2 => Self::Warning,
            _ => Self::Information,
        }
    }
}

/// What to look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct EventQuery {
    /// The log.
    pub log: EventLog,
    /// Only events that are at least this bad.
    pub least: EventLevel,
    /// Only events of the last hours.
    pub hours: Option<u32>,
}

impl EventQuery {
    /// The query for `EvtQuery`, in the XPath of Windows.
    pub fn xpath(&self) -> String {
        let worst = match self.least {
            EventLevel::Critical => Some("Level=1"),
            EventLevel::Error => Some("(Level=1 or Level=2)"),
            EventLevel::Warning => Some("(Level=1 or Level=2 or Level=3)"),
            EventLevel::Information => None,
        };
        let since = self.hours.map(|hours| {
            let ms = u64::from(hours) * 3_600_000;
            format!("TimeCreated[timediff(@SystemTime) <= {ms}]")
        });
        let parts: Vec<_> = worst.map(str::to_owned).into_iter().chain(since).collect();
        if parts.is_empty() {
            return "*".into();
        }
        format!("*[System[{}]]", parts.join(" and "))
    }

    /// Whether a record is asked for, seen at `now` (seconds since 1970).
    pub fn wants(&self, record: &Record, now: u64) -> bool {
        record.level <= self.least && !self.is_before(record, now)
    }

    /// Whether a record is too old; all before it are too.
    pub fn is_before(&self, record: &Record, now: u64) -> bool {
        let limit = self.hours.map(|hours| u64::from(hours) * 3600);
        limit.is_some_and(|limit| now.saturating_sub(u64::from(record.time)) > limit)
    }
}

/// An event out of its XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Time as Windows writes it: `2026-01-31T08:15:30.1234567Z`.
    pub time: String,
    /// How bad.
    pub level: EventLevel,
    /// Who wrote it.
    pub source: String,
    /// Number of the event, of use only together with its source.
    pub id: u32,
    /// Its data, for an event without a text.
    pub data: Vec<String>,
}

/// Read what `EvtRender` gives.
pub fn parse_event(xml: &str) -> Option<Event> {
    // Windows ends some strings with a zero, which is no XML.
    let document = Document::parse(xml.trim_end_matches('\0')).ok()?;
    let root = document.root_element();
    let child = |name: &str| root.children().find(|n| n.tag_name().name() == name);
    let system = child("System")?;
    let part = |name: &str| system.children().find(|n| n.tag_name().name() == name);
    let number = |name: &str| part(name)?.text()?.trim().parse::<u32>().ok();
    let texts = |name: &str| {
        let nodes = child(name).into_iter().flat_map(|n| n.descendants());
        let texts = nodes.filter(|n| n.is_text()).filter_map(|n| n.text());
        let texts = texts.map(str::trim).filter(|t| !t.is_empty());
        texts.map(str::to_owned).collect::<Vec<_>>()
    };
    let mut data = texts("EventData");
    data.extend(texts("UserData"));
    Some(Event {
        time: part("TimeCreated")?.attribute("SystemTime")?.to_owned(),
        level: EventLevel::from_level(number("Level").unwrap_or(0)),
        source: part("Provider")?.attribute("Name")?.to_owned(),
        id: number("EventID")?,
        data,
    })
}

/// An event of the older interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Seconds since 1970.
    pub time: u32,
    /// How bad.
    pub level: EventLevel,
    /// Who wrote it.
    pub source: String,
    /// Number of its text, with the bits for severity.
    pub message: u32,
    /// What the text leaves open.
    pub strings: Vec<String>,
}

impl Record {
    /// Number of the event as people know it.
    pub fn id(&self) -> u32 {
        self.message & 0xffff
    }
}

/// Size of an `EVENTLOGRECORD` without its texts.
const HEAD: usize = 56;
/// `Reserved` of every record.
const SIGN: &[u8] = b"LfLe";

/// The records in what `ReadEventLog` gives. A broken one ends the list.
pub fn parse_records(mut bytes: &[u8]) -> Vec<Record> {
    let mut found = Vec::new();
    while let Some((record, rest)) = parse_record(bytes) {
        found.push(record);
        bytes = rest;
    }
    found
}

fn parse_record(bytes: &[u8]) -> Option<(Record, &[u8])> {
    let length = number(bytes, 0)? as usize;
    if length < HEAD || bytes.get(4..8)? != SIGN {
        return None;
    }
    let (record, rest) = bytes.split_at_checked(length)?;
    let kinds = number(record, 24)?;
    let (kind, count) = (kinds as u16, kinds >> 16);
    let mut at = number(record, 36)? as usize;
    let mut strings = Vec::new();
    for _ in 0..count {
        let Some((text, next)) = text_at(record, at) else {
            break;
        };
        strings.push(text);
        at = next;
    }
    let record = Record {
        time: number(record, 12)?,
        level: EventLevel::from_kind(kind),
        source: text_at(record, HEAD)?.0,
        message: number(record, 20)?,
        strings,
    };
    Some((record, rest))
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

/// The text at `at`, which ends with a zero, and where the next one starts.
fn text_at(bytes: &[u8], at: usize) -> Option<(String, usize)> {
    let units = bytes.get(at..)?.as_chunks::<2>().0.iter();
    let units = units.map(|two| u16::from_le_bytes(*two));
    let text: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
    let next = at + (text.len() + 1) * 2;
    Some((String::from_utf16_lossy(&text), next))
}

/// Put `strings` into the text of a message file: `%1`, `%2!s!`, `%n`. Not left
/// to Windows, which reads memory that is not there when one is missing.
pub fn fill_message(template: &str, strings: &[String]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let digits = rest.bytes().take(2).take_while(u8::is_ascii_digit).count();
        let number: usize = rest[..digits].parse().unwrap_or(0);
        if number > 0 {
            rest = &rest[digits..];
            // A format such as `!s!` belongs to it.
            if let Some((format, after)) = rest.strip_prefix('!').and_then(|r| r.split_once('!')) {
                if format.len() < 12 && !format.contains(char::is_whitespace) {
                    rest = after;
                }
            }
            match strings.get(number - 1) {
                Some(text) => out.push_str(text),
                None => out.push_str(&format!("%{number}")),
            }
            continue;
        }
        let Some(sign) = rest.chars().next() else {
            break;
        };
        rest = &rest[sign.len_utf8()..];
        match sign {
            // Ends the text without a new line.
            '0' => return out.trim_end().to_owned(),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => {}
            'b' => out.push(' '),
            other => out.push(other),
        }
    }
    out.push_str(rest);
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r"<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Service Control Manager' Guid='{555908d1-a6d7-4695-8e1e-26931d2012f4}' EventSourceName='Service Control Manager'/><EventID Qualifiers='49152'>7031</EventID><Version>0</Version><Level>2</Level><Task>0</Task><Opcode>0</Opcode><Keywords>0x8080000000000000</Keywords><TimeCreated SystemTime='2026-01-31T08:15:30.1234567Z'/><EventRecordID>9001</EventRecordID><Correlation/><Execution ProcessID='620' ThreadID='4'/><Channel>System</Channel><Computer>srv01</Computer><Security/></System><EventData><Data Name='param1'>Print Spooler</Data><Data Name='param2'>1</Data><Data Name='param3'></Data></EventData></Event>";

    #[test]
    fn an_event_is_read_from_its_xml() {
        let event = parse_event(&format!("{XML}\0")).unwrap();
        assert_eq!(event.source, "Service Control Manager");
        assert_eq!(event.id, 7031);
        assert_eq!(event.level, EventLevel::Error);
        assert_eq!(event.time, "2026-01-31T08:15:30.1234567Z");
        assert_eq!(event.data, ["Print Spooler", "1"]);
        // Without a level, with data of its own kind.
        let own = XML
            .replace("<Level>2</Level>", "")
            .replace("EventData", "UserData");
        let event = parse_event(&own).unwrap();
        assert_eq!(event.level, EventLevel::Information);
        assert_eq!(event.data.len(), 2);
        assert_eq!(parse_event("<Event/>"), None);
        assert_eq!(parse_event("no xml"), None);
    }

    fn query(least: EventLevel, hours: Option<u32>) -> EventQuery {
        EventQuery {
            log: EventLog::System,
            least,
            hours,
        }
    }

    #[test]
    fn the_question_is_put_in_the_words_of_windows() {
        assert_eq!(query(EventLevel::Information, None).xpath(), "*");
        assert_eq!(
            query(EventLevel::Warning, Some(24)).xpath(),
            "*[System[(Level=1 or Level=2 or Level=3) and TimeCreated[timediff(@SystemTime) <= 86400000]]]"
        );
        assert_eq!(
            query(EventLevel::Critical, None).xpath(),
            "*[System[Level=1]]"
        );
    }

    fn bytes_of(time: u32, kind: u16, id: u32, source: &str, strings: &[&str]) -> Vec<u8> {
        let wide = |text: &str| -> Vec<u8> {
            let units = text.encode_utf16().chain([0]);
            units.flat_map(u16::to_le_bytes).collect()
        };
        let mut tail = [wide(source), wide("SRV01")].concat();
        let offset = HEAD + tail.len();
        tail.extend(strings.iter().flat_map(|s| wide(s)));
        while tail.len() % 4 != 0 {
            tail.push(0);
        }
        let length = (HEAD + tail.len() + 4) as u32;
        let mut out = Vec::new();
        for number in [
            length,
            u32::from_le_bytes(*b"LfLe"),
            7,
            time,
            time,
            id,
            u32::from(kind) | (strings.len() as u32) << 16,
            0,
            0,
            offset as u32,
            0,
            0,
            0,
            0,
        ] {
            out.extend(number.to_le_bytes());
        }
        out.extend(tail);
        out.extend(length.to_le_bytes());
        out
    }

    #[test]
    fn old_records_are_read_one_after_the_other() {
        let mut bytes = bytes_of(
            1000,
            1,
            0xC000_1B77,
            "Service Control Manager",
            &["Yazıcı", "1"],
        );
        bytes.extend(bytes_of(900, 4, 0x4000_0001, "EventLog", &[]));
        let records = parse_records(&bytes);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id(), 7031);
        assert_eq!(records[0].source, "Service Control Manager");
        assert_eq!(records[0].strings, ["Yazıcı", "1"]);
        assert_eq!(records[0].level, EventLevel::Error);
        assert_eq!(records[1].time, 900);
        assert_eq!(records[1].level, EventLevel::Information);
    }

    #[test]
    fn broken_records_do_no_harm() {
        let good = bytes_of(1000, 1, 7, "A", &["x", "y"]);
        for end in 0..good.len() {
            assert!(parse_records(&good[..end]).is_empty());
        }
        for at in 0..good.len() {
            for value in [0, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[at] = value;
                let _ = parse_records(&bad);
            }
        }
    }

    #[test]
    fn old_records_are_chosen_like_the_new_ones() {
        let records = |time, kind| parse_records(&bytes_of(time, kind, 7, "A", &[])).remove(0);
        let day = query(EventLevel::Warning, Some(24));
        let now = 1_000_000;
        assert!(day.wants(&records(1_000_000 - 3600, 2), now));
        assert!(!day.wants(&records(1_000_000 - 3600, 4), now));
        assert!(!day.wants(&records(1_000_000 - 90_000, 1), now));
        // The clock of the server may be ahead.
        assert!(day.wants(&records(1_000_500, 1), now));
        assert!(query(EventLevel::Information, None).wants(&records(1, 4), now));
    }

    #[test]
    fn texts_are_filled_in() {
        let two = ["Yazıcı".to_owned(), "100%".to_owned()];
        let fill = |text| fill_message(text, &two);
        assert_eq!(
            fill("The %1 service: %2.%n\r\n"),
            "The Yazıcı service: 100%."
        );
        assert_eq!(fill("%1!s! and %2!d!"), "Yazıcı and 100%");
        assert_eq!(fill("%1! Really! "), "Yazıcı! Really!");
        assert_eq!(
            fill("%3 is missing, 5%% done%0 x"),
            "%3 is missing, 5% done"
        );
        assert_eq!(fill("ends with %"), "ends with");
        assert_eq!(fill("%ı %10"), "ı %10");
    }
}
