//! The tables themselves, one function per way to write one.

use std::collections::HashMap;
use std::net::Ipv4Addr;

use super::names::{is_group_mac, is_logical, is_port, parse_mac, port_key};
use super::{same_names, ArpRow, DeviceTables, MacRow, Neighbour, NetKind, NetPart, Port, Role};

/// What all answers of one device have given so far.
#[derive(Default)]
pub(super) struct Found {
    ports: Vec<Port>,
    /// Place of a port by [`port_key`].
    places: HashMap<String, usize>,
    macs: Vec<MacRow>,
    arp: Vec<ArpRow>,
    neighbours: Vec<Neighbour>,
}

impl Found {
    fn port(&mut self, name: &str) -> &mut Port {
        let at = *self.places.entry(port_key(name)).or_insert_with(|| {
            self.ports.push(Port {
                name: name.to_owned(),
                logical: is_logical(name),
                ..Port::default()
            });
            self.ports.len() - 1
        });
        &mut self.ports[at]
    }

    fn neighbour(&mut self, new: Neighbour) {
        let key = port_key(&new.port);
        // LLDP and CDP often name the same device.
        let same = self.neighbours.iter_mut().find(|old| {
            port_key(&old.port) == key
                && (short_name(&old.device).eq_ignore_ascii_case(short_name(&new.device))
                    || (!new.address.is_empty() && old.address == new.address))
        });
        let Some(old) = same else {
            self.neighbours.push(new);
            return;
        };
        for (to, from) in [
            (&mut old.device, new.device),
            (&mut old.chassis, new.chassis),
            (&mut old.remote_port, new.remote_port),
            (&mut old.address, new.address),
        ] {
            if to.is_empty() {
                *to = from;
            }
        }
        if old.role == Role::Unknown {
            old.role = new.role;
        }
    }

    pub(super) fn finish(mut self) -> DeviceTables {
        let mut names: Vec<&mut String> = Vec::new();
        names.extend(self.macs.iter_mut().map(|row| &mut row.port));
        names.extend(self.arp.iter_mut().map(|row| &mut row.port));
        names.extend(self.neighbours.iter_mut().map(|row| &mut row.port));
        same_names(&self.ports, names);
        let groups = self.ports.clone();
        same_names(
            &groups,
            self.ports
                .iter_mut()
                .filter_map(|port| port.group.as_mut())
                .collect(),
        );
        DeviceTables {
            ports: self.ports,
            macs: self.macs,
            arp: self.arp,
            neighbours: self.neighbours,
            answers: Vec::new(),
        }
    }
}

/// `sw1` of `sw1.example.com`; an address stays whole.
fn short_name(name: &str) -> &str {
    if name.parse::<Ipv4Addr>().is_ok() {
        return name;
    }
    name.split('.').next().unwrap_or(name)
}

/// What came of a line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    /// It became a row.
    Row,
    /// A heading, a legend or a total.
    Known,
    /// Not understood.
    Unread,
}

/// `% Invalid input detected`, `Error: Unrecognized command`, `LLDP is not enabled`.
pub(super) fn is_refusal(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim().to_lowercase();
        line.starts_with('%')
            || [
                "error:",
                "unknown command",
                "unknown action",
                "syntax error",
                "invalid",
                "command fail",
                "command parse error",
                "server error",
                "permission denied",
            ]
            .iter()
            .any(|start| line.starts_with(start))
            || [
                "not enabled",
                "is disabled",
                "is not running",
                "not running",
                "unrecognized command",
                "wrong parameter",
            ]
            .iter()
            .any(|word| line.contains(word))
    })
}

/// Read one answer into `found`: how many rows it had, and the lines that were
/// not understood.
pub(super) fn read(
    kind: NetKind,
    part: NetPart,
    command: &str,
    text: &str,
    found: &mut Found,
) -> (usize, Vec<String>) {
    let detail = match part {
        NetPart::Neighbours => {
            !matches!(kind, NetKind::Juniper | NetKind::Aruba | NetKind::ArubaCx)
        }
        NetPart::Ports => kind == NetKind::Fortigate,
        _ => false,
    };
    if detail {
        return if part == NetPart::Ports {
            fortigate_ports(text, found)
        } else {
            neighbour_blocks(text, found)
        };
    }
    let mut rows = 0;
    let mut unread = Vec::new();
    let mut table = Table::default();
    for line in text.lines().map(str::trim_end) {
        if is_ruler(line) {
            table.ruler(line);
            continue;
        }
        let read = match part {
            NetPart::Macs => mac_line(kind, line, found),
            NetPart::Arp => arp_line(kind, line, found),
            NetPart::Ports => port_line(kind, line, &mut table, found),
            NetPart::Descriptions => description_line(kind, line, &mut table, found),
            NetPart::Errors if kind == NetKind::Juniper => {
                juniper_error_line(line, &mut table, found)
            }
            NetPart::Errors => error_line(command, line, &mut table, found),
            NetPart::Groups => group_line(kind, line, &mut table, found),
            NetPart::Neighbours => neighbour_line(kind, line, &mut table, found),
        };
        table.above = line.to_owned();
        match read {
            Line::Row => rows += 1,
            Line::Unread if !is_known(line) => unread.push(line.to_owned()),
            Line::Known | Line::Unread => {}
        }
    }
    (rows, unread)
}

/// What the lines above say about the ones below.
#[derive(Default)]
struct Table {
    /// The line above.
    above: String,
    /// The heading: words and where they begin.
    head: Vec<(usize, String)>,
    /// Columns drawn by dashes: from, to and the heading over them.
    columns: Vec<(usize, usize)>,
    /// The port or bundle the next lines belong to.
    current: Option<String>,
    /// Counters of a Junos port: `in` or `out`.
    direction: &'static str,
}

impl Table {
    fn ruler(&mut self, line: &str) {
        self.columns.clear();
        let mut from = None;
        for (at, c) in line.chars().chain([' ']).enumerate() {
            match (from, c == '-') {
                (None, true) => from = Some(at),
                (Some(start), false) => {
                    self.columns.push((start, at));
                    from = None;
                }
                _ => {}
            }
        }
    }

    /// Remember a heading; `words` has two spaces between them at least when
    /// `wide`, so that `Admin Status` stays one.
    fn heading(&mut self, line: &str, wide: bool) {
        self.head = words(line, wide)
            .into_iter()
            .map(|(at, word)| (at, word.to_owned()))
            .collect();
    }

    fn at(&self, name: &str) -> Option<usize> {
        self.head
            .iter()
            .find(|(_, word)| word == name)
            .map(|(at, _)| *at)
    }

    /// The cell under each stretch of dashes. The last one is open to the right.
    fn cells(&self, line: &str) -> Vec<String> {
        let chars: Vec<char> = line.chars().collect();
        let last = self.columns.len().saturating_sub(1);
        self.columns
            .iter()
            .enumerate()
            .map(|(n, (from, to))| {
                let to = if n == last {
                    chars.len()
                } else {
                    (*to).min(chars.len())
                };
                let cell: String = chars.get(*from..to).unwrap_or_default().iter().collect();
                cell.trim().to_owned()
            })
            .collect()
    }
}

/// Words with their place, in characters.
fn words(line: &str, wide: bool) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut start: Option<(usize, usize)> = None;
    let mut spaces = 0;
    let mut end = 0;
    for (at, (byte, c)) in line.char_indices().enumerate() {
        if c.is_whitespace() {
            spaces += 1;
            continue;
        }
        if let Some((place, from)) = start {
            if spaces >= if wide { 2 } else { 1 } {
                found.push((place, &line[from..end]));
                start = Some((at, byte));
            }
        } else {
            start = Some((at, byte));
        }
        spaces = 0;
        end = byte + c.len_utf8();
    }
    if let Some((place, from)) = start {
        found.push((place, &line[from..end]));
    }
    found
}

/// What follows the first `count` words, spaces inside it kept.
fn after(line: &str, count: usize) -> &str {
    let mut rest = line.trim_start();
    for _ in 0..count {
        rest = rest
            .find(char::is_whitespace)
            .map_or("", |at| rest[at..].trim_start());
    }
    rest.trim_end()
}

fn is_ruler(line: &str) -> bool {
    line.contains("--") && line.chars().all(|c| "-+| =".contains(c))
        || !line.is_empty() && line.chars().all(|c| c == '=' || c == '*')
}

/// Headings, legends and totals of all makers. What is missing here is only
/// shown needlessly.
fn is_known(line: &str) -> bool {
    let text = line.trim().to_lowercase();
    if text.is_empty() || text.starts_with('{') && text.ends_with('}') {
        return true;
    }
    /// First words of headings; the rest of a heading has no digits.
    const COLUMNS: &[&str] = &[
        "address",
        "ip address",
        "ipv4 address",
        "protocol",
        "interface",
        "port",
        "group",
        "local",
        "device id",
        "vlan",
        "name",
        "intf",
        "mac address",
        "mac addr",
        "status",
        "count",
        "learned",
        "aging",
        "slot",
    ];
    const STARTS: &[&str] = &[
        "total",
        "flags:",
        "codes:",
        "capability codes",
        "capability:",
        "legend",
        "status:",
        "mac address table",
        "mac flags",
        "mac entries",
        "mac-address",
        "mac age",
        "number of",
        "unicast entries",
        "multicast entries",
        "multicast mac",
        "ethernet switching table",
        "ethernet-switching table",
        "routing instance",
        "ip arp table",
        "phy:",
        "inuti/oututi",
        "brief information",
        "link:",
        "speed:",
        "duplex:",
        "type:",
        "maximum of entries",
        "default timeout",
        "status and counters",
        "* - primary entry",
        "note:",
        "context",
        "lldp remote",
        "lldp agent",
        "lldp neighbor info",
        "auto-lag",
        "vrf",
        "aggregation groups",
        "ipv4 arp",
        "state abbrev",
        "actor details",
        "partner details",
        "(r)",
        "(w)",
        "dynamic:",
        "static:",
        "l3 ",
        "hw ",
        "last clear",
        "overflow",
        "--:",
    ];
    // Something about a port or an address is never a heading, whatever it begins with.
    let data = line
        .split_whitespace()
        .map(bare)
        .enumerate()
        .any(|(at, word)| (at == 0 && is_port(word)) || is_ip(word) || parse_mac(word).is_some());
    if data {
        return false;
    }
    let columns = COLUMNS.iter().any(|start| text.starts_with(start))
        && !text
            .replace("ipv4", "ip")
            .contains(|c: char| c.is_ascii_digit());
    if columns || STARTS.iter().any(|start| text.starts_with(start)) {
        return true;
    }
    // `*down: administratively down`, `(l): loopback`, `SE - statistics enabled`.
    let legend = text.split_once(": ").is_some_and(|(mark, _)| {
        mark.len() <= 6 && (mark.starts_with(['*', '^', '#', '!', '~', '(']) || mark.len() <= 2)
    });
    // `H - Hot-standby (LACP only)`
    let mut start = text.split_whitespace();
    let letter = start
        .next()
        .is_some_and(|mark| mark.chars().count() == 1 || mark == "age")
        && matches!(start.next(), Some("-" | "--"));
    let list = text.split(',').count() > 1
        && text
            .split(',')
            .all(|part| part.trim().is_empty() || part.contains(" - ") || part.contains(" -- "));
    legend || letter || list || is_heading(&text)
}

/// A second line of a heading: nothing but words that stand in headings.
fn is_heading(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "name",
        "address",
        "flags",
        "interface",
        "index",
        "id",
        "vlan",
        "vsi",
        "si",
        "mac",
        "mac-tunnel",
        "type",
        "port",
        "ports",
        "age",
        "state",
        "status",
        "vlan/cevlan",
        "logical",
        "nh",
        "rtr",
        "active",
        "svlbnh",
        "vens",
        "source",
        "(mb/s)",
        "vni",
        "learned",
        "aging",
        "time",
        "bcast",
        "limit",
        "ctrl",
        "|",
        "flow",
        "mdi",
        "mode",
        "intrusion",
        "alert",
        "enabled",
        "rx",
        "tx",
        "errors",
        "drops",
        "bytes",
        "frames",
        "cevlan",
        "pevlan",
        "protocol",
        "admin",
        "link",
        "last",
        "move",
        "moves",
        "key",
        "pri",
        "system",
        "aggr",
        "forwarding",
        "channel",
        "port-channel",
        "member",
        "(hh:mm:ss)",
        "(sec)",
        "(min)",
    ];
    text.split_whitespace().all(|word| WORDS.contains(&word))
}

fn number(word: &str) -> Option<u64> {
    word.replace(',', "").parse().ok()
}

fn is_ip(word: &str) -> bool {
    word.parse::<Ipv4Addr>().is_ok()
}

/// `10` of `10/-/-`; `-` is none.
fn vlan_of(word: &str) -> String {
    let first = word.split('/').next().unwrap_or(word);
    if first == "-" || first == "--" || first == "N/A" {
        String::new()
    } else {
        first.to_owned()
    }
}

/// Places in a MAC table that are no port but the device itself.
fn is_inside(word: &str) -> bool {
    let word = word.to_lowercase();
    [
        "cpu",
        "router",
        "switch",
        "drop",
        "self",
        "vtep",
        "all-members",
    ]
    .contains(&word.as_str())
        || word.starts_with("sup-")
        || word.starts_with("peer-link")
        || word.starts_with("nve")
}

/// `Gi1/0/1` of `[Gi1/0/1]`, `Gi1/0/1,` and `sup-eth1(R)`.
fn bare(word: &str) -> &str {
    let word = word.trim_matches(['[', ']', ',', ';']);
    word.split_once('(').map_or(word, |(name, _)| name)
}

fn mac_line(kind: NetKind, line: &str, found: &mut Found) -> Line {
    // `vPC Peer-Link` is one name.
    let line = line.replace("vPC Peer-Link", "Peer-Link");
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let Some((at, mac)) = tokens
        .iter()
        .enumerate()
        .find_map(|(at, word)| Some((at, parse_mac(word)?)))
    else {
        // Junos lists where a VLAN is flooded: `v10  *  Flood  -  All-members`.
        let flood = tokens.contains(&"Flood");
        return if flood { Line::Known } else { Line::Unread };
    };
    let rest = &tokens[at + 1..];
    let (vlan, port) = match kind {
        NetKind::Aruba => (rest.get(1), rest.first()),
        _ => {
            let port = rest
                .iter()
                .find(|word| is_port(bare(word)))
                .or_else(|| rest.iter().find(|word| is_inside(bare(word))));
            let before = matches!(
                kind,
                NetKind::Cisco | NetKind::Nexus | NetKind::Arista | NetKind::Juniper
            );
            (
                if before {
                    tokens[..at].last()
                } else {
                    rest.first()
                },
                port,
            )
        }
    };
    let Some(port) = port else {
        return Line::Unread;
    };
    if is_group_mac(&mac) {
        return Line::Known;
    }
    let port = bare(port);
    found.macs.push(MacRow {
        mac,
        vlan: vlan.map(|word| vlan_of(word)).unwrap_or_default(),
        own: is_inside(port) && !port.eq_ignore_ascii_case("peer-link"),
        port: port.to_owned(),
    });
    Line::Row
}

fn arp_line(kind: NetKind, line: &str, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let Some(ip) = tokens.iter().position(|word| is_ip(word)) else {
        // Huawei writes the VLAN of an entry below it: `10/-`.
        let vlan = matches!(tokens.as_slice(), [one] if one.contains('/') && one.chars().all(|c| c.is_ascii_digit() || "/-".contains(c)));
        return if vlan { Line::Known } else { Line::Unread };
    };
    let Some((at, mac)) = tokens
        .iter()
        .enumerate()
        .find_map(|(at, word)| Some((at, parse_mac(word)?)))
    else {
        // Asked for, but nobody answered.
        let open = line.to_lowercase();
        return if open.contains("incomplete")
            || open.contains("(incomplete)")
            || open.contains("failed")
        {
            Line::Known
        } else {
            Line::Unread
        };
    };
    let rest = &tokens[at.max(ip) + 1..];
    let named = rest.iter().find(|word| is_port(bare(word)));
    let port = match kind {
        // Any name is possible there.
        NetKind::Fortigate | NetKind::Aruba => rest.last(),
        NetKind::Paloalto => tokens.first(),
        _ => named,
    };
    let own = match kind {
        NetKind::Huawei => rest.contains(&"I"),
        NetKind::Cisco => at > ip && tokens[ip + 1..at].contains(&"-"),
        _ => false,
    };
    if mac == "000000000000" || is_group_mac(&mac) {
        return Line::Known;
    }
    found.arp.push(ArpRow {
        ip: tokens[ip].to_owned(),
        mac,
        port: port.map(|word| bare(word).to_owned()).unwrap_or_default(),
        own,
    });
    Line::Row
}

fn port_line(kind: NetKind, line: &str, table: &mut Table, found: &mut Found) -> Line {
    match kind {
        NetKind::Huawei => huawei_port(line, table, found),
        NetKind::Juniper => juniper_port(line, found),
        NetKind::Cisco | NetKind::Nexus | NetKind::Arista => cisco_port(line, table, found),
        NetKind::Comware => comware_port(line, table, found),
        NetKind::Aruba => aruba_port(line, found),
        NetKind::ArubaCx => aruba_cx_port(line, found),
        NetKind::Paloalto => paloalto_port(line, table, found),
        NetKind::Fortigate => Line::Unread,
    }
}

/// `GigabitEthernet0/0/1  up  up  0.01%  0.01%  0  0`, members of a trunk below
/// it and further in.
fn huawei_port(line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let [name, phy, protocol, _, _, errors_in, errors_out] = tokens.as_slice() else {
        return Line::Unread;
    };
    let (Some(errors_in), Some(errors_out)) = (number(errors_in), number(errors_out)) else {
        return Line::Unread;
    };
    let member = line.starts_with(' ');
    if !member {
        table.current = port_key(name)
            .starts_with("bundle")
            .then(|| (*name).to_owned());
    }
    let port = found.port(name);
    let state = phy.trim_end_matches(|c: char| c == ')' || c.is_ascii_lowercase());
    port.up = Some(phy.starts_with("up"));
    // `*down` was switched off by somebody.
    port.enabled = Some(!phy.starts_with('*'));
    port.status = if phy == protocol || state == "*" {
        (*phy).to_owned()
    } else {
        format!("{phy} / {protocol}")
    };
    if member {
        port.group.clone_from(&table.current);
    }
    port.errors.extend(
        [("inErrors", errors_in), ("outErrors", errors_out)]
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .map(|(name, count)| (name.to_owned(), count)),
    );
    Line::Row
}

/// `ge-0/0/22.0  up  up  aenet  --> ae0.0`.
fn juniper_port(line: &str, found: &mut Found) -> Line {
    if line.starts_with(' ') {
        // More addresses of the interface above.
        return Line::Known;
    }
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let [name, admin @ ("up" | "down"), link @ ("up" | "down"), rest @ ..] = tokens.as_slice()
    else {
        return Line::Unread;
    };
    let group = rest
        .iter()
        .position(|word| *word == "-->")
        .and_then(|at| rest.get(at + 1));
    let unit = name.contains('.') && port_key(name) != name.to_lowercase();
    let port = found.port(name);
    if let (Some(group), true) = (group, rest.contains(&"aenet")) {
        port.group = Some(group.split('.').next().unwrap_or(group).to_owned());
    }
    if let Some(address) = rest
        .iter()
        .find(|word| word.split('/').next().is_some_and(is_ip))
    {
        (*address).clone_into(&mut port.note);
    }
    // A unit says nothing about the port itself, which has a line of its own.
    if !unit || port.up.is_none() {
        port.enabled = Some(*admin == "up");
        port.up = Some(*link == "up");
        port.status = if admin == link {
            (*link).to_owned()
        } else {
            format!("{admin} / {link}")
        };
        port.logical |= !is_port(name);
    }
    Line::Row
}

/// `Gi1/0/1   kat 1   connected   10   a-full a-1000 10/100/1000BaseTX`. The
/// name may be cut and hold spaces, so the heading says where the state begins.
fn cisco_port(line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens = words(line, false);
    if tokens.first().is_some_and(|(_, word)| *word == "Port") {
        table.heading(line, false);
        return Line::Known;
    }
    let (Some(from), Some(name)) = (table.at("Status"), table.at("Name")) else {
        return Line::Unread;
    };
    let Some((_, port)) = tokens.first().filter(|(_, word)| is_port(word)) else {
        return Line::Unread;
    };
    let mut tail = tokens
        .iter()
        .filter(|(at, _)| *at >= from)
        .map(|(_, word)| *word);
    // A name that reaches into the next column: nothing here can be trusted.
    let crossed = tokens
        .iter()
        .any(|(at, word)| *at < from && at + word.chars().count() > from);
    let Some(status) = tail.next().filter(|_| !crossed) else {
        return Line::Unread;
    };
    let mut vlan = tail.next().unwrap_or_default();
    let mut group = None;
    if vlan == "in" {
        // Arista: `in Po1`.
        group = tail.next();
        vlan = "";
    }
    let duplex = tail.next().unwrap_or_default();
    let speed = tail.next().unwrap_or_default();
    let text: String = line.chars().skip(name).take(from - name).collect();
    let port = found.port(port);
    port.up = Some(status == "connected");
    port.enabled = Some(status != "disabled");
    status.clone_into(&mut port.status);
    vlan.clone_into(&mut port.vlan);
    port.speed = [speed, duplex]
        .into_iter()
        .filter(|word| !word.is_empty() && *word != "auto")
        .collect::<Vec<_>>()
        .join(" ");
    text.trim()
        .trim_matches('-')
        .trim()
        .clone_into(&mut port.description);
    if let Some(group) = group {
        port.group = Some(group.to_owned());
    }
    Line::Row
}

/// Two tables: routed ports with an address, switched ones with a VLAN.
fn comware_port(line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.first() == Some(&"Interface") {
        table.heading(line, false);
        return Line::Known;
    }
    let [name, link @ ("UP" | "DOWN" | "ADM" | "Stby"), ..] = tokens.as_slice() else {
        return Line::Unread;
    };
    let switched = table.at("PVID").is_some();
    if table.head.is_empty() || (switched && tokens.len() < 6) {
        return Line::Unread;
    }
    let port = found.port(name);
    port.up = Some(*link == "UP");
    port.enabled = Some(*link != "ADM");
    (*link).clone_into(&mut port.status);
    if switched {
        port.speed = format!("{} {}", tokens[2], tokens[3]);
        port.vlan = match tokens[4] {
            "T" => format!("trunk {}", tokens[5]),
            "H" => format!("hybrid {}", tokens[5]),
            _ => tokens[5].to_owned(),
        };
        after(line, 6).clone_into(&mut port.description);
    } else {
        let address = tokens.get(3).copied().unwrap_or_default();
        let has = is_ip(address) || address.starts_with('-');
        if is_ip(address) {
            address.clone_into(&mut port.note);
        }
        after(line, if has { 4 } else { 3 }).clone_into(&mut port.description);
    }
    Line::Row
}

/// `1   100/1000T | No   Yes   Up   1000FDx   MDIX  off  0`.
fn aruba_port(line: &str, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line
        .split_whitespace()
        .filter(|word| *word != "|")
        .collect();
    let state = tokens
        .windows(3)
        .position(|three| matches!(three, ["Yes" | "No", "Yes" | "No", "Up" | "Down"]));
    let (Some(at), Some(name)) = (state, tokens.first()) else {
        return Line::Unread;
    };
    if at == 0 {
        return Line::Unread;
    }
    // `25-Trk1` is port 25 in the trunk Trk1.
    let (name, group) = name
        .split_once("-Trk")
        .map_or((*name, None), |(port, trunk)| {
            (port, Some(format!("Trk{trunk}")))
        });
    let port = found.port(name.trim_end_matches('*'));
    port.enabled = Some(tokens[at + 1] == "Yes");
    port.up = Some(tokens[at + 2] == "Up");
    tokens[at + 2].clone_into(&mut port.status);
    tokens
        .get(at + 3)
        .copied()
        .unwrap_or_default()
        .clone_into(&mut port.speed);
    port.group = group;
    Line::Row
}

/// `1/1/1  1  access  1GbT  yes  down  Waiting for link  --  kat 1`.
fn aruba_cx_port(line: &str, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let state = tokens
        .windows(2)
        .position(|two| matches!(two, ["yes" | "no", "up" | "down"]));
    let (Some(at), Some(name)) = (state, tokens.first()) else {
        return Line::Unread;
    };
    if at < 2 {
        return Line::Unread;
    }
    let speed = tokens[at + 2..]
        .iter()
        .position(|word| *word == "--" || number(word).is_some())
        .map(|n| at + 2 + n);
    let port = found.port(name);
    port.enabled = Some(tokens[at] == "yes");
    port.up = Some(tokens[at + 1] == "up");
    let reason = tokens[at + 2..speed.unwrap_or(tokens.len())].join(" ");
    port.status = [tokens[at + 1], &reason].join(" ").trim().to_owned();
    if tokens[1] != "--" {
        port.vlan = if tokens[2] == "trunk" {
            format!("trunk {}", tokens[1])
        } else {
            tokens[1].to_owned()
        };
    }
    if let Some(at) = speed {
        if tokens[at] != "--" {
            tokens[at].clone_into(&mut port.speed);
        }
        let text = after(line, at + 1);
        if text != "--" {
            text.clone_into(&mut port.description);
        }
    }
    Line::Row
}

/// A table of the ports, then one of the interfaces with zone and address.
fn paloalto_port(line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.first() == Some(&"name") {
        table.heading(line, false);
        return Line::Known;
    }
    if table.at("zone").is_some() {
        let (Some(name), Some(at)) = (tokens.first(), table.at("zone")) else {
            return Line::Unread;
        };
        if tokens.len() < 4 {
            return Line::Unread;
        }
        let zone: String = line
            .chars()
            .skip(at)
            .take_while(|c| !c.is_whitespace())
            .collect();
        let address = tokens
            .iter()
            .find(|word| word.split('/').next().is_some_and(is_ip));
        let port = found.port(name);
        port.logical |= name.contains('.');
        port.note = [zone.as_str(), address.copied().unwrap_or_default()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        return Line::Row;
    }
    let [name, _, state, ..] = tokens.as_slice() else {
        return Line::Unread;
    };
    let parts: Vec<&str> = state.split('/').collect();
    let [speed, duplex, link] = parts.as_slice() else {
        return Line::Unread;
    };
    let port = found.port(name);
    port.up = Some(*link == "up");
    (*link).clone_into(&mut port.status);
    if *speed != "ukn" && *speed != "[n" {
        port.speed = format!("{speed} {duplex}");
    }
    Line::Row
}

/// Blocks: `==[port1]`, then `status: up`, `speed: 1000Mbps (Duplex: full)`.
fn fortigate_ports(text: &str, found: &mut Found) -> (usize, Vec<String>) {
    let mut rows = 0;
    let mut unread = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line
            .strip_prefix("==")
            .map(|rest| rest.trim().trim_matches(['[', ']']))
        {
            // `== [onboard]` is a heading over the ports.
            if line.starts_with("==[") {
                rows += 1;
                found.port(name);
                current = Some(name.to_owned());
            }
            continue;
        }
        let entry = line
            .split_once(':')
            .map(|(key, value)| (key.trim(), value.trim()));
        let (Some(name), Some((key, value))) = (&current, entry) else {
            if !is_known(line) {
                unread.push(line.to_owned());
            }
            continue;
        };
        let port = found.port(name);
        match key {
            "status" => {
                port.up = Some(value.starts_with("up"));
                value.clone_into(&mut port.status);
            }
            "speed" if !value.starts_with("n/a") => value.clone_into(&mut port.speed),
            "ip" => {
                let address = value.split_whitespace().next().unwrap_or_default();
                if address != "0.0.0.0" {
                    value.clone_into(&mut port.note);
                }
            }
            _ => {}
        }
    }
    (rows, unread)
}

fn description_line(kind: NetKind, line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let Some(name) = tokens.first() else {
        return Line::Known;
    };
    if kind == NetKind::Aruba {
        let cells = table.cells(line);
        if table.columns.is_empty() || cells[0].is_empty() {
            return Line::Unread;
        }
        let name = cells[0].split('-').next().unwrap_or_default().to_owned();
        found.port(&name).description = cells.last().cloned().unwrap_or_default();
        return Line::Row;
    }
    // Two tables on NX-OS: ports with type and speed, the rest without.
    if ["Interface", "Port"].contains(name) && tokens.contains(&"Description") {
        table.heading(line, false);
        return Line::Known;
    }
    if !is_port(name) && !(kind == NetKind::Juniper && tokens.len() > 2) {
        return Line::Unread;
    }
    let before = match (kind, table.head.len()) {
        (NetKind::Nexus, columns @ 2..) => columns - 1,
        // `admin down   down`
        (NetKind::Cisco | NetKind::Arista, _) if tokens.get(1) == Some(&"admin") => 4,
        _ => 3,
    };
    if tokens.len() < before {
        return Line::Unread;
    }
    let text = after(line, before);
    if text != "--" && !text.is_empty() {
        let port = found.port(name);
        // The unit of a Junos port may have one of its own.
        if port.description.is_empty() || !is_logical(name) {
            text.clone_into(&mut port.description);
        }
    }
    Line::Row
}

/// A table of counters: `Port  Align-Err  FCS-Err ...`. It may start again with
/// other counters.
fn error_line(command: &str, line: &str, table: &mut Table, found: &mut Found) -> Line {
    // `Err (pkts)` is one heading, `Errors Rx` too.
    let line = line
        .replace(" (", "(")
        .replace("Errors Rx", "Errors-Rx")
        .replace("Drops Tx", "Drops-Tx");
    let tokens: Vec<&str> = line
        .split_whitespace()
        .filter(|word| *word != "|")
        .collect();
    let Some(name) = tokens.first() else {
        return Line::Known;
    };
    if ["Port", "Interface"].contains(name) {
        table.head = tokens.iter().map(|word| (0, (*word).to_owned())).collect();
        return Line::Known;
    }
    // The heading of ArubaOS-Switch has two words over some columns.
    let aruba = table.at("Errors-Rx").is_some();
    let fits = if aruba {
        tokens.len() >= 5
    } else {
        tokens.len() == table.head.len()
    };
    if !fits || !(is_port(name) || aruba) {
        return Line::Unread;
    }
    let counters: Vec<(String, &str)> = if aruba {
        vec![
            ("Errors Rx".into(), tokens[3]),
            ("Drops Tx".into(), tokens[4]),
        ]
    } else {
        table
            .head
            .iter()
            .skip(1)
            .map(|(_, name)| name.clone())
            .zip(tokens[1..].iter().copied())
            .collect()
    };
    let comware = command.starts_with("display counters");
    let direction = if command.contains("inbound") {
        "in"
    } else {
        "out"
    };
    let mut errors = Vec::new();
    for (name, value) in counters {
        let Some(count) = number(value) else {
            if value.starts_with('-') || value == "overflow" {
                continue;
            }
            return Line::Unread;
        };
        // The other columns there count all packets.
        if count > 0 && (!comware || name.starts_with("Err")) {
            errors.push((
                if comware {
                    format!("{direction} {name}")
                } else {
                    name
                },
                count,
            ));
        }
    }
    let name = name.split("-Trk").next().unwrap_or(name);
    found.port(name).errors.extend(errors);
    Line::Row
}

/// The lines about errors and speed out of the long description of each port.
fn juniper_error_line(line: &str, table: &mut Table, found: &mut Found) -> Line {
    let text = line.trim();
    if let Some(rest) = text.strip_prefix("Physical interface: ") {
        let name = rest.split([',', ' ']).next().unwrap_or_default();
        table.current = Some(name.to_owned());
        table.direction = "";
        return Line::Row;
    }
    let Some(name) = table.current.clone() else {
        return Line::Unread;
    };
    let value = |key: &str| {
        text.split(',')
            .find_map(|part| part.trim().strip_prefix(key))
            .map(str::trim)
    };
    if text.starts_with("Input errors") {
        table.direction = "in";
    } else if text.starts_with("Output errors") {
        table.direction = "out";
    } else if text.contains("Errors: ") && !table.direction.is_empty() {
        for key in ["Errors: ", "Framing errors: "] {
            if let Some(count) = value(key).and_then(number).filter(|count| *count > 0) {
                let label = format!("{} {}", table.direction, key.trim_end_matches(": "));
                found.port(&name).errors.push((label, count));
            }
        }
        table.direction = "";
    } else if let Some(speed) = value("Speed: ").filter(|_| table.direction.is_empty()) {
        let port = found.port(&name);
        if port.speed.is_empty() && !["Unspecified", "Unlimited"].contains(&speed) {
            speed.clone_into(&mut port.speed);
        }
    }
    Line::Known
}

/// `1   Po1(SU)   LACP   Gi1/0/1(P)  Gi1/0/2(P)`; more members may follow below.
fn group_line(kind: NetKind, line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    match kind {
        NetKind::Comware => {
            if let [name] = tokens.as_slice() {
                if let Some(name) = name.strip_suffix(':').filter(|name| is_port(name)) {
                    table.current = Some(name.to_owned());
                    return Line::Known;
                }
            }
            let Some((key, value)) = line.split_once(':') else {
                return Line::Unread;
            };
            if key.trim().eq_ignore_ascii_case("aggregate interface") {
                let Some(name) = &table.current else {
                    return Line::Unread;
                };
                found.port(name).group = Some(value.trim().to_owned());
                return Line::Row;
            }
            Line::Known
        }
        NetKind::ArubaCx => match tokens.as_slice() {
            [name, group, ..] if is_port(name) && group.starts_with("lag") => {
                found.port(name).group = Some((*group).to_owned());
                Line::Row
            }
            _ => Line::Unread,
        },
        _ => {
            let mut members = tokens
                .iter()
                .map(|word| bare(word))
                .filter(|word| is_port(word))
                .peekable();
            let Some(first) = members.peek() else {
                return Line::Unread;
            };
            if port_key(first).starts_with("bundle") {
                table.current = Some((*first).to_owned());
                members.next();
            }
            let Some(group) = table.current.clone() else {
                return Line::Unread;
            };
            for name in members {
                found.port(name).group = Some(group.clone());
            }
            Line::Row
        }
    }
}

/// Neighbours as a table.
fn neighbour_line(kind: NetKind, line: &str, table: &mut Table, found: &mut Found) -> Line {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let mac_or = |text: &str| parse_mac(text).unwrap_or_else(|| text.to_owned());
    match kind {
        NetKind::Juniper => {
            if line.trim_start().starts_with("Local Interface") {
                table.heading(line, true);
                return Line::Known;
            }
            let [port, parent, chassis, ..] = tokens.as_slice() else {
                return Line::Unread;
            };
            if !is_port(port) {
                return Line::Unread;
            }
            // Port info and system name may hold spaces; without one of them
            // the heading says which it is.
            let cells = words(line, true);
            let rest: Vec<&(usize, &str)> = cells.iter().skip(3).collect();
            let name_at = table.at("System Name").unwrap_or(usize::MAX);
            let (remote, device) = match rest.as_slice() {
                [(_, remote), (_, device)] => (*remote, *device),
                [(at, text)] if *at + 1 >= name_at => ("", *text),
                [(_, text)] => (*text, ""),
                _ => return Line::Unread,
            };
            if is_port(parent) {
                found.port(port).group = Some((*parent).to_owned());
            }
            found.neighbour(Neighbour {
                port: (*port).to_owned(),
                device: device.to_owned(),
                chassis: mac_or(chassis),
                remote_port: remote.to_owned(),
                ..Neighbour::default()
            });
            Line::Row
        }
        NetKind::ArubaCx => {
            let [port, chassis, remote, rest @ ..] = tokens.as_slice() else {
                return Line::Unread;
            };
            // After the time to live comes the name.
            let ttl = rest.iter().rposition(|word| number(word).is_some());
            let (true, Some(ttl)) = (is_port(port), ttl) else {
                return Line::Unread;
            };
            found.neighbour(Neighbour {
                port: (*port).to_owned(),
                device: rest[ttl + 1..].join(" "),
                chassis: mac_or(chassis),
                remote_port: (*remote).to_owned(),
                ..Neighbour::default()
            });
            Line::Row
        }
        _ => {
            let cells = table.cells(line);
            let [port, chassis, remote, _, device] = cells.as_slice() else {
                return Line::Unread;
            };
            if port.is_empty() || port == "LocalPort" {
                return Line::Unread;
            }
            // `00 11 22 33 44 55`
            let chassis = parse_mac(&chassis.replace(' ', ":")).unwrap_or_else(|| chassis.clone());
            found.neighbour(Neighbour {
                port: port.clone(),
                device: device.clone(),
                chassis,
                remote_port: remote.clone(),
                ..Neighbour::default()
            });
            Line::Row
        }
    }
}

/// A neighbour while its lines are read.
#[derive(Default)]
struct Block {
    new: Neighbour,
    lines: Vec<String>,
}

impl Block {
    fn close(self, found: &mut Found, unread: &mut Vec<String>) -> usize {
        let Self { new, lines } = self;
        if new.port.is_empty() || (new.device.is_empty() && new.chassis.is_empty()) {
            unread.extend(lines);
            return 0;
        }
        found.neighbour(new);
        1
    }
}

/// Neighbours with a line for everything they say, as Cisco, Arista, Huawei and
/// Comware write them. What a neighbour says about itself runs over any number
/// of lines, so inside a block only the needed ones are looked at.
fn neighbour_blocks(text: &str, found: &mut Found) -> (usize, Vec<String>) {
    let mut rows = 0;
    let mut unread = Vec::new();
    let mut header = String::new();
    let mut block: Option<Block> = None;
    for line in text.lines().map(str::trim_end) {
        let trimmed = line.trim().trim_start_matches("- ").trim();
        let mut start = None;
        if let Some(port) = port_heading(trimmed) {
            rows += block.take().map_or(0, |old| old.close(found, &mut unread));
            header = port;
            continue;
        }
        let (key, value) = trimmed
            .split_once(':')
            .map(|(key, value)| (key.trim().to_lowercase(), value.trim().trim_matches('"')))
            .unwrap_or_default();
        let first = match key.as_str() {
            "device id" | "local intf" | "neighbor index" | "lldp neighbor index" => true,
            // Begins an entry where nothing else does (NX-OS, older IOS).
            "chassis id" => block.as_ref().is_none_or(|b| !b.new.chassis.is_empty()),
            _ => false,
        };
        if first {
            start = Some(Block::default());
        } else if let Some(rest) = trimmed
            .strip_prefix("Neighbor ")
            .filter(|rest| rest.contains("/\""))
        {
            // Arista: `Neighbor 001c.7300.1506/"Ethernet6/25", age 8 seconds`
            let mut new = Block::default();
            if let Some((chassis, _)) = rest.split_once('/') {
                new.new.chassis = parse_mac(chassis).unwrap_or_default();
            }
            start = Some(new);
        }
        if let Some(mut new) = start {
            rows += block.take().map_or(0, |old| old.close(found, &mut unread));
            new.new.port.clone_from(&header);
            block = Some(new);
        }
        let Some(open) = &mut block else {
            if !is_known(line) && !is_ruler(line) {
                unread.push(line.to_owned());
            }
            continue;
        };
        if !trimmed.is_empty() && !is_ruler(line) {
            open.lines.push(line.to_owned());
        }
        entry(&mut open.new, &key, value, trimmed);
    }
    rows += block.map_or(0, |old| old.close(found, &mut unread));
    (rows, unread)
}

/// The line that names the port of the entries below it.
fn port_heading(line: &str) -> Option<String> {
    let name = if let Some(at) = line.find(" has ").filter(|_| line.contains("neighbor(s)")) {
        &line[..at]
    } else if let Some(rest) = line.strip_prefix("LLDP neighbor-information of port ") {
        rest.split_once('[')?.1.split(']').next()?
    } else {
        let rest = line.strip_prefix("Interface ")?;
        rest.split_once(" detected ")?.0
    };
    Some(name.trim().to_owned())
}

fn set(field: &mut String, value: &str) {
    if field.is_empty()
        && !["not advertised", "null", "--", "-", "n/a"].contains(&value.to_lowercase().as_str())
    {
        value.clone_into(field);
    }
}

fn entry(new: &mut Neighbour, key: &str, value: &str, line: &str) {
    match key {
        "device id" | "system name" | "sysname" => {
            // NX-OS adds the serial number: `sw1(FOC1234X0AB)`.
            set(
                &mut new.device,
                value.split('(').next().unwrap_or(value).trim(),
            );
        }
        "chassis id" | "chassisid/subtype" | "chassis id/subtype" => {
            let id = value.split('/').next().unwrap_or(value).trim();
            set(
                &mut new.chassis,
                &parse_mac(id).unwrap_or_else(|| id.to_owned()),
            );
        }
        "port id" => set(&mut new.remote_port, value),
        "portid/subtype" | "port id/subtype" => {
            // `GigabitEthernet1/0/2/Interface name`
            let id = value.rsplit_once('/').map_or(value, |(id, _)| id);
            set(&mut new.remote_port, id.trim());
        }
        "local intf" | "local port id" => {
            new.port.clear();
            set(&mut new.port, value);
        }
        "interface" if line.contains("Port ID") => {
            new.port.clear();
            set(
                &mut new.port,
                value.split(',').next().unwrap_or(value).trim(),
            );
            set(
                &mut new.remote_port,
                line.rsplit(':').next().unwrap_or_default().trim(),
            );
        }
        "ip"
        | "ip address"
        | "ipv4 address"
        | "management address"
        | "management address value" => {
            let word = value.split([' ', '(', ',']).next().unwrap_or(value);
            if is_ip(word) {
                set(&mut new.address, word);
            }
        }
        "enabled capabilities" | "system capabilities enabled" => {
            let role = role_of(value);
            if role != Role::Unknown {
                new.role = role;
            }
        }
        "platform" => {
            // `Platform: cisco WS-C3750X-48P,  Capabilities: Router Switch IGMP`
            let model = value.split(',').next().unwrap_or_default().to_lowercase();
            new.role = if model.contains("air-") || model.contains("c91") && model.contains("ax") {
                Role::Ap
            } else {
                role_of(line.rsplit("Capabilities:").next().unwrap_or_default())
            };
        }
        "system capabilities" | "capabilities" if new.role == Role::Unknown => {
            new.role = role_of(value)
        }
        _ => {}
    }
}

/// Letters on IOS (`B,R`), words elsewhere. An access point and a telephone are
/// a bridge as well.
fn role_of(text: &str) -> Role {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty())
        .collect();
    let any = |wanted: &[&str]| words.iter().any(|word| wanted.contains(word));
    if any(&["t", "telephone", "phone"]) {
        Role::Phone
    } else if any(&[
        "w",
        "wlan",
        "wlanaccesspoint",
        "wlan-access-point",
        "trans-bridge",
        "access",
    ]) {
        Role::Ap
    } else if any(&["b", "r", "bridge", "router", "switch"]) {
        Role::Network
    } else if any(&["s", "station", "host", "stationonly", "o", "other"]) {
        Role::Station
    } else {
        Role::Unknown
    }
}
