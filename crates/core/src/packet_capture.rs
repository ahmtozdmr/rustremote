//! Packets of a FortiGate for Wireshark: the capture command, the packets in
//! its text, and the pcapng file made of them.

use serde::{Deserialize, Serialize};

use crate::policy_lookup::{in_vdom, name, FirewallError};

/// Most packets of one capture. Every packet is printed by the firewall's own
/// processor, so there is no way around this limit.
pub const MAX_PACKETS: u32 = 5_000;
/// Longest filter.
const MAX_FILTER: usize = 300;
/// Lines kept that are neither packets nor known messages.
const MAX_OTHER: usize = 200;

/// What to capture, as typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRequest {
    /// Interface, or `any`.
    pub interface: String,
    /// Filter in the words of tcpdump; empty = everything.
    pub filter: String,
    /// The firewall stops by itself after this many packets.
    pub count: u32,
    /// VDOM, empty without VDOMs.
    pub vdom: String,
}

impl CaptureRequest {
    /// The line that is sent: level 6 (whole frames with interface names), the
    /// number of packets, and `a` for absolute times in UTC.
    pub fn command(&self) -> Result<String, FirewallError> {
        if self.interface.trim().is_empty() {
            return Err(FirewallError::Interface);
        }
        if !(1..=MAX_PACKETS).contains(&self.count) {
            return Err(FirewallError::Count);
        }
        let filter = match self.filter.trim() {
            "" => "none",
            filter => filter,
        };
        // Between single quotes on the command line; `?` would ask for help.
        let allowed = |c: char| c.is_ascii_alphanumeric() || " .:/[]()=!<>&|+-*_".contains(c);
        if filter.len() > MAX_FILTER || !filter.chars().all(allowed) {
            return Err(FirewallError::Filter);
        }
        let (interface, count) = (name(&self.interface)?, self.count);
        in_vdom(
            &self.vdom,
            &format!("diagnose sniffer packet {interface} '{filter}' 6 {count} a"),
        )
    }
}

/// Which way a packet went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Into the firewall.
    In,
    /// Out of it.
    Out,
}

/// One captured packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Microseconds since 1970, UTC.
    pub at: u64,
    /// Interface it was seen on.
    pub interface: String,
    /// In or out, if the firewall says so.
    pub direction: Option<Direction>,
    /// The firewall's own line about it, without time and interface.
    pub summary: String,
    /// The Ethernet frame.
    pub data: Vec<u8>,
    /// Length on the wire if the packet says it was longer than `data`.
    pub length: usize,
}

/// The text of a capture, taken apart.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capture {
    /// Whole packets in the order of the text.
    pub packets: Vec<Packet>,
    /// Packets left out because lines were missing or not readable.
    pub broken: usize,
    /// What the firewall counted as lost.
    pub dropped: u64,
    /// Everything that was not understood, as it came.
    pub other: Vec<String>,
}

/// First line of the bytes of a packet, to count packets while they arrive.
pub fn starts_packet(line: &str) -> bool {
    line.starts_with("0x0000")
}

/// `0x0010<tab>4500 003c …<tab>E..<`: the offset and up to 16 bytes.
fn bytes(line: &str) -> Option<(usize, Vec<u8>)> {
    let rest = line.strip_prefix("0x")?;
    let digits = rest.find(|c: char| !c.is_ascii_hexdigit())?;
    let offset = usize::from_str_radix(&rest[..digits], 16).ok()?;
    let mut rest = rest[digits..].trim_start_matches([' ', '\t', ':']);
    let mut data = Vec::with_capacity(16);
    while data.len() < 16 {
        let digits = rest
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(rest.len());
        if !matches!(digits, 2 | 4) {
            return None;
        }
        for at in (0..digits).step_by(2) {
            data.push(u8::from_str_radix(&rest[at..at + 2], 16).ok()?);
        }
        // One space between groups; more, or a tab, before the readable part.
        match rest[digits..].strip_prefix(' ') {
            Some(next) if digits == 4 && next.starts_with(|c: char| c.is_ascii_hexdigit()) => {
                rest = next;
            }
            _ => break,
        }
    }
    Some((offset, data))
}

fn number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok())?
}

/// `09:36:02` or seconds, with up to six digits after the point, in microseconds.
fn clock(text: &str) -> Option<u64> {
    let (whole, part) = text.split_once('.')?;
    if part.len() > 6 {
        return None;
    }
    let micros = number(part)? * 10_u64.pow(6 - u32::try_from(part.len()).ok()?);
    let mut parts = whole.split(':');
    let seconds = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(seconds), None, ..) => number(seconds)?,
        (Some(h), Some(m), Some(s), None) => {
            let (h, m, s) = (number(h)?, number(m)?, number(s)?);
            if h > 23 || m > 59 || s > 60 {
                return None;
            }
            h * 3600 + m * 60 + s
        }
        _ => return None,
    };
    seconds.checked_mul(1_000_000)?.checked_add(micros)
}

/// Days from 1970-01-01 to `2019-08-16`.
fn days(date: &str) -> Option<u64> {
    let mut parts = date.split('-').map(number);
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some()
        || !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }
    // Counted in years that begin in March: the leap day is the last one.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let before = year * 365 + year / 4 - year / 100 + year / 400;
    Some(before + (153 * month + 2) / 5 + day - 1 - 719_468)
}

/// `2019-08-16 09:36:02.570320 wan1 -- arp who-has …` or `0.077434 wan1 in …`.
fn header(line: &str, asked: &str, start: u64) -> Option<Packet> {
    let (first, rest) = line.split_once(' ')?;
    let (at, rest) = if first.contains('-') {
        let (time, rest) = rest.split_once(' ')?;
        if !time.contains(':') {
            return None;
        }
        (days(first)? * 86_400_000_000 + clock(time)?, rest)
    } else {
        if first.contains(':') {
            return None;
        }
        (start.checked_add(clock(first)?)?, rest)
    };
    let mut packet = Packet {
        at,
        interface: asked.to_owned(),
        direction: None,
        summary: rest.trim().to_owned(),
        data: Vec::new(),
        length: 0,
    };
    // The names may contain spaces, so the direction shows where they end.
    let ways = [
        (" in ", Some(Direction::In)),
        (" out ", Some(Direction::Out)),
        (" -- ", None),
    ];
    let way = ways
        .into_iter()
        .filter_map(|(word, way)| Some((rest.find(word)?, word, way)))
        .min_by_key(|(at, ..)| *at);
    if let Some((end, word, direction)) = way {
        packet.interface = rest[..end].trim().to_owned();
        packet.direction = direction;
        packet.summary = rest[end + word.len()..].trim().to_owned();
    }
    Some(packet)
}

/// Length of the frame by what its IP header says.
fn stated_length(frame: &[u8]) -> usize {
    let word = |at: usize| match frame.get(at..at + 2) {
        Some(&[a, b]) => usize::from(u16::from_be_bytes([a, b])),
        _ => 0,
    };
    let tagged = usize::from(word(12) == 0x8100) * 4;
    match word(12 + tagged) {
        0x0800 => 14 + tagged + word(16 + tagged),
        0x86dd => 14 + tagged + 40 + word(18 + tagged),
        _ => 0,
    }
}

impl Capture {
    /// Take the text of a capture apart. `asked` is the interface of the command,
    /// `start` its time in microseconds, for firewalls that only give the time
    /// since then.
    pub fn read(text: &str, asked: &str, start: u64) -> Self {
        let mut capture = Self::default();
        let mut open: Option<(Packet, Vec<&str>, bool)> = None;
        for line in text.lines().map(str::trim_end) {
            if line.starts_with("0x") {
                if let Some((packet, lines, good)) = &mut open {
                    match bytes(line) {
                        Some((offset, data)) if offset == packet.data.len() => {
                            packet.data.extend(data);
                        }
                        _ => *good = false,
                    }
                    lines.push(line);
                    continue;
                }
            } else if let Some(packet) = header(line, asked, start) {
                capture.close(open.take());
                open = Some((packet, vec![line], true));
                continue;
            }
            if let Some((count, _)) = line.split_once(" packets dropped by kernel") {
                capture.dropped = number(count.trim()).unwrap_or(0);
                continue;
            }
            let known = line.is_empty()
                || line == "^C"
                || line.starts_with("interfaces=[")
                || line.starts_with("filters=[")
                || line.starts_with("linux cooked capture")
                || line.ends_with(" packets received by filter");
            if !known {
                capture.keep(line);
            }
        }
        capture.close(open);
        capture
    }

    fn keep(&mut self, line: &str) {
        if self.other.len() < MAX_OTHER {
            self.other.push(line.to_owned());
        }
    }

    fn close(&mut self, open: Option<(Packet, Vec<&str>, bool)>) {
        let Some((mut packet, lines, good)) = open else {
            return;
        };
        if !good || packet.data.is_empty() {
            self.broken += 1;
            lines.iter().for_each(|line| self.keep(line));
            return;
        }
        packet.length = packet.data.len().max(stated_length(&packet.data));
        self.packets.push(packet);
    }

    /// Packets whose end is missing, by their own length.
    pub fn cut(&self) -> usize {
        let cut = |packet: &&Packet| packet.length > packet.data.len();
        self.packets.iter().filter(cut).count()
    }

    /// Interfaces packets were seen on, in the order of the capture.
    pub fn interfaces(&self) -> Vec<&str> {
        let mut found: Vec<&str> = Vec::new();
        for packet in &self.packets {
            if !found.contains(&packet.interface.as_str()) {
                found.push(&packet.interface);
            }
        }
        found
    }

    /// A pcapng file: every interface with its name, every packet with its way.
    pub fn pcapng(&self) -> Vec<u8> {
        let mut file = Vec::new();
        let mut section = Vec::new();
        section.extend(0x1A2B_3C4D_u32.to_le_bytes());
        section.extend(1_u16.to_le_bytes());
        section.extend(0_u16.to_le_bytes());
        // The length of the section is not given.
        section.extend(u64::MAX.to_le_bytes());
        option(&mut section, 4, b"RustRemote");
        option(&mut section, 0, b"");
        block(&mut file, 0x0A0D_0D0A, &section);

        let interfaces = self.interfaces();
        for name in &interfaces {
            let mut body = Vec::new();
            // Link type 1: Ethernet. No limit for the length of a packet.
            body.extend(1_u32.to_le_bytes());
            body.extend(0_u32.to_le_bytes());
            option(&mut body, 2, name.as_bytes());
            option(&mut body, 0, b"");
            block(&mut file, 1, &body);
        }
        for packet in &self.packets {
            let interface = interfaces.iter().position(|name| *name == packet.interface);
            let mut body = Vec::with_capacity(packet.data.len() + 40);
            let mut number = |value: u64| {
                #[allow(clippy::cast_possible_truncation)]
                body.extend((value as u32).to_le_bytes());
            };
            number(interface.unwrap_or(0) as u64);
            number(packet.at >> 32);
            number(packet.at & u64::from(u32::MAX));
            number(packet.data.len() as u64);
            number(packet.length as u64);
            padded(&mut body, &packet.data);
            if let Some(direction) = packet.direction {
                let way: u32 = match direction {
                    Direction::In => 1,
                    Direction::Out => 2,
                };
                option(&mut body, 2, &way.to_le_bytes());
                option(&mut body, 0, b"");
            }
            block(&mut file, 6, &body);
        }
        file
    }
}

fn padded(out: &mut Vec<u8>, data: &[u8]) {
    out.extend(data);
    out.resize(out.len() + data.len().next_multiple_of(4) - data.len(), 0);
}

fn option(out: &mut Vec<u8>, code: u16, value: &[u8]) {
    // Names on a command line are far shorter.
    let value = &value[..value.len().min(1_000)];
    out.extend(code.to_le_bytes());
    #[allow(clippy::cast_possible_truncation)]
    out.extend((value.len() as u16).to_le_bytes());
    padded(out, value);
}

fn block(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    #[allow(clippy::cast_possible_truncation)]
    let length = (body.len() as u32 + 12).to_le_bytes();
    out.extend(kind.to_le_bytes());
    out.extend(length);
    out.extend(body);
    out.extend(length);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first packet has the layout of Fortinet's own example.
    const TEXT: &str = "interfaces=[any]\nfilters=[none]\n\
        2019-08-16 09:36:02.570320 wan1 in arp who-has 10.109.16.163 tell 10.109.16.54\n\
        linux cooked capture, packet type: 0x1, link layer address type: 0x1, protocol type: 0x806\n\
        0x0000\t ffff ffff ffff e81c ba7e 1dd4 0806 0001\t.........~......\n\
        0x0010\t 0800 0604 0001 e81c ba7e 1dd4 0a6d 1036\t.........~...m.6\n\
        0x0020\t 0000 0000 0000 0a6d 10a3               \t.......m..\n\
        \n\
        2019-08-16 09:36:03.5 ic ag out 10.1.1.5.50000 -> 10.1.1.9.53: udp 1\n\
        0x0000   0009 0f09 0001 0009 0f09 0002 0800 4500  ..............E.\n\
        0x0010   001d 0000 4000 4011 0000 0a01 0105 0a01  ....@.@.........\n\
        0x0020   0109 c350 0035 0009 0000 61              ...P.5....a\n\
        2 packets received by filter\n3 packets dropped by kernel\n";

    #[test]
    fn the_command_has_every_limit() {
        let request = CaptureRequest {
            interface: "any".into(),
            filter: "host 10.1.1.5 and (port 443 or icmp)".into(),
            count: 500,
            vdom: String::new(),
        };
        assert_eq!(
            request.command().unwrap(),
            "diagnose sniffer packet any 'host 10.1.1.5 and (port 443 or icmp)' 6 500 a"
        );
        let vdom = CaptureRequest {
            filter: " ".into(),
            vdom: "root".into(),
            ..request.clone()
        };
        assert_eq!(
            vdom.command().unwrap(),
            "sudo root diagnose sniffer packet any 'none' 6 500 a"
        );
        for count in [0, MAX_PACKETS + 1] {
            let bad = CaptureRequest {
                count,
                ..request.clone()
            };
            assert_eq!(bad.command(), Err(FirewallError::Count));
        }
        for filter in ["port 1' 6 0", "port 1\nexit", "host ?", "\"a\"", "a\\"] {
            let bad = CaptureRequest {
                filter: filter.into(),
                ..request.clone()
            };
            assert_eq!(bad.command(), Err(FirewallError::Filter), "{filter}");
        }
        let bad = CaptureRequest {
            interface: "any 'none' 6".into(),
            ..request
        };
        assert_eq!(bad.command(), Err(FirewallError::Name));
    }

    #[test]
    fn packets_are_read_with_time_interface_and_direction() {
        let capture = Capture::read(TEXT, "any", 0);
        assert_eq!((capture.packets.len(), capture.broken), (2, 0));
        assert_eq!((capture.dropped, capture.cut()), (3, 0));
        assert!(capture.other.is_empty(), "{:?}", capture.other);
        let [arp, dns] = &capture.packets[..] else {
            panic!()
        };
        // date -u -d '2019-08-16 09:36:02' +%s
        assert_eq!(arp.at, 1_565_948_162_570_320);
        assert_eq!(dns.at, 1_565_948_163_500_000);
        assert_eq!(
            (arp.interface.as_str(), arp.direction, arp.data.len()),
            ("wan1", Some(Direction::In), 42)
        );
        assert_eq!(arp.data[40..], [0x10, 0xa3]);
        assert_eq!(
            (dns.interface.as_str(), dns.direction, dns.data.len()),
            ("ic ag", Some(Direction::Out), 43)
        );
        assert_eq!(dns.summary, "10.1.1.5.50000 -> 10.1.1.9.53: udp 1");
        assert_eq!(dns.data.last(), Some(&0x61));
    }

    #[test]
    fn times_since_the_start_count_from_it() {
        let text = "0.077434 wan1 -- arp who-has\n0x0000 ffff ffff\n";
        let capture = Capture::read(text, "wan1", 5_000_000);
        assert_eq!(capture.packets[0].at, 5_077_434);
        assert_eq!(capture.packets[0].direction, None);
        for (date, count) in [
            ("1970-01-01", 0),
            ("2000-02-29", 11_016),
            ("2026-12-24", 20_811),
        ] {
            assert_eq!(days(date), Some(count), "{date}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_counted_and_shown() {
        let missing = TEXT.replace("0x0010\t", "0x0030\t");
        let capture = Capture::read(&missing, "any", 0);
        assert_eq!((capture.packets.len(), capture.broken), (1, 1));
        assert!(capture.other[0].contains("arp who-has"));

        // Stopped in the middle of the last packet.
        let half = &TEXT[..TEXT.find("0x0020   ").unwrap()];
        let capture = Capture::read(half, "any", 0);
        assert_eq!((capture.packets.len(), capture.cut()), (2, 1));
        assert_eq!(capture.packets[1].length, 43);

        let refused = "command parse error before 'sniffer'\nCommand fail. Return code -61";
        let capture = Capture::read(refused, "any", 0);
        assert_eq!((capture.packets.len(), capture.other.len()), (0, 2));
    }

    #[test]
    fn the_file_has_whole_blocks() {
        let capture = Capture::read(TEXT, "any", 0);
        let file = capture.pcapng();
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        let (mut at, mut kinds) = (0, Vec::new());
        while at < file.len() {
            let length = word(at + 4) as usize;
            assert_eq!(length % 4, 0);
            assert_eq!(word(at + length - 4) as usize, length);
            kinds.push(word(at));
            at += length;
        }
        assert_eq!(kinds, [0x0A0D_0D0A, 1, 1, 6, 6]);
        assert_eq!(at, file.len());
    }
}
