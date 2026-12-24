//! What a switch or firewall is doing: interfaces, neighbours, routing and
//! table sizes, and what became different between two readings.
//!
//! Output differs by maker and version. A line that is not understood is not
//! dropped: it is compared as it is and handed over with the result.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::device_config::ConfigKind;

/// What is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Topic {
    /// Link and protocol of every interface.
    Interfaces,
    /// Devices seen with LLDP and CDP.
    Neighbours,
    /// BGP peers.
    Bgp,
    /// OSPF neighbours.
    Ospf,
    /// Number of routes.
    Routes,
    /// Number of learned MAC addresses.
    Macs,
}

/// The commands that are sent, one after the other. They only read.
pub fn state_commands(kind: ConfigKind) -> &'static [(Topic, &'static str)] {
    use Topic::{Bgp, Interfaces, Macs, Neighbours, Ospf, Routes};
    match kind {
        ConfigKind::Huawei => &[
            (Interfaces, "display interface brief"),
            (Neighbours, "display lldp neighbor brief"),
            (Bgp, "display bgp peer"),
            (Ospf, "display ospf peer brief"),
            (Routes, "display ip routing-table statistics"),
            (Macs, "display mac-address total-number"),
        ],
        ConfigKind::Juniper => &[
            (Interfaces, "show interfaces terse | no-more"),
            (Neighbours, "show lldp neighbors | no-more"),
            (Bgp, "show bgp summary | no-more"),
            (Ospf, "show ospf neighbor | no-more"),
            (Routes, "show route summary | no-more"),
            (
                Macs,
                "show ethernet-switching table | match entries | no-more",
            ),
        ],
        ConfigKind::Cisco => &[
            (Interfaces, "show interface status"),
            (Interfaces, "show ip interface brief"),
            (Neighbours, "show cdp neighbors detail"),
            (Neighbours, "show lldp neighbors detail"),
            (Bgp, "show ip bgp summary"),
            (Ospf, "show ip ospf neighbor"),
            (Routes, "show ip route summary"),
            (Macs, "show mac address-table count"),
        ],
        ConfigKind::Fortigate => &[
            (Interfaces, "get system interface physical"),
            (Bgp, "get router info bgp summary"),
            (Ospf, "get router info ospf neighbor"),
            (Routes, "get router info routing-table all"),
        ],
        ConfigKind::Paloalto => &[
            (Interfaces, "show interface all"),
            (Bgp, "show routing protocol bgp peer"),
            (Ospf, "show routing protocol ospf neighbor"),
            (Routes, "show routing route | match total"),
        ],
    }
}

/// One thing that was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// What it is: an interface, a neighbour, a protocol.
    pub key: String,
    /// How it is, in the words of the device.
    pub state: String,
    /// It works.
    pub good: bool,
    /// How many, where that is what counts.
    pub count: Option<u64>,
}

/// The output of one command, understood as far as possible.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    /// What was understood.
    pub rows: Vec<Row>,
    /// Lines that were not.
    pub unread: Vec<String>,
}

fn state(key: impl Into<String>, state: impl Into<String>, good: bool) -> Row {
    Row {
        key: key.into(),
        state: state.into(),
        good,
        count: None,
    }
}

fn number(key: impl Into<String>, count: u64) -> Row {
    Row {
        key: key.into(),
        state: String::new(),
        good: true,
        count: Some(count),
    }
}

/// What a line is.
enum Line {
    /// Something to compare.
    Row(Row),
    /// A heading or a detail that says nothing about the state.
    Known,
    /// Not understood.
    Unread,
}

fn is_address(word: &str) -> bool {
    word.parse::<std::net::IpAddr>().is_ok()
}

/// `10.0.0.0/24`.
fn is_network(word: &str) -> bool {
    word.split_once('/')
        .is_some_and(|(address, length)| is_address(address) && length.parse::<u8>().is_ok())
}

fn up_or_down(word: &str) -> bool {
    let word = word.trim_start_matches(['*', '#', '^', '~']);
    word.starts_with("up") || word.starts_with("down")
}

fn by_line(lines: &[&str], mut read: impl FnMut(&str, &[&str]) -> Line) -> Reading {
    let mut out = Reading::default();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() || line.trim().chars().all(|c| "-=+ ".contains(c)) {
            continue;
        }
        match read(line, &words) {
            Line::Row(row) => out.rows.push(row),
            Line::Known => {}
            Line::Unread => out.unread.push(line.trim().to_owned()),
        }
    }
    out
}

/// `name: value` in blocks that each begin with one of `heads`. Lines inside of
/// a block are known; `row` makes something of a whole block.
fn by_block<'a>(
    lines: &[&'a str],
    heads: &[&str],
    row: impl Fn(&BTreeMap<String, &'a str>) -> Option<Row>,
) -> Reading {
    let mut out = Reading::default();
    let mut block: BTreeMap<String, &str> = BTreeMap::new();
    let mut inside: Vec<String> = Vec::new();
    let finish = |block: &mut BTreeMap<_, _>, inside: &mut Vec<String>, out: &mut Reading| {
        if !block.is_empty() {
            match row(block) {
                Some(row) => out.rows.push(row),
                None => out.unread.append(inside),
            }
        }
        block.clear();
        inside.clear();
    };
    for line in lines {
        let pair = line
            .split_once(':')
            .map(|(name, value)| (name.trim().to_lowercase(), value.trim()));
        let head = pair
            .as_ref()
            .is_some_and(|(name, _)| heads.contains(&name.as_str()));
        if head {
            finish(&mut block, &mut inside, &mut out);
        }
        let rule = line.trim().chars().all(|c| "-=+* ".contains(c));
        match pair {
            Some((name, value)) if head || !block.is_empty() => {
                block.entry(name).or_insert(value);
                inside.push(line.trim().to_owned());
            }
            _ if rule => {}
            _ if !block.is_empty() => inside.push(line.trim().to_owned()),
            _ => out.unread.push(line.trim().to_owned()),
        }
    }
    finish(&mut block, &mut inside, &mut out);
    out
}

fn known(line: &str, starts: &[&str]) -> Line {
    let text = line.trim_start().to_lowercase();
    if starts.iter().any(|start| text.starts_with(start)) {
        Line::Known
    } else {
        Line::Unread
    }
}

/// `connected`, or whatever else Catalyst and Nexus switches call a port.
const CISCO_PORT: [&str; 14] = [
    "connected",
    "notconnect",
    "notconnec",
    "disabled",
    "err-disabled",
    "err-disabl",
    "inactive",
    "suspended",
    "suspnd",
    "monitoring",
    "sfpabsent",
    "xcvrabsen",
    "noopermem",
    "linkflape",
];

fn interfaces(kind: ConfigKind, lines: &[&str]) -> Reading {
    match kind {
        ConfigKind::Huawei => by_line(lines, |line, words| match words {
            ["Interface", "PHY", ..] => Line::Known,
            [name, phy, protocol, ..] if up_or_down(phy) && up_or_down(protocol) => {
                let good = phy.starts_with("up") && protocol.starts_with("up");
                Line::Row(state(*name, format!("{phy} / {protocol}"), good))
            }
            _ => known(
                line,
                &[
                    "phy:",
                    "*down:",
                    "#down:",
                    "!down:",
                    "^down:",
                    "~down:",
                    "(l):",
                    "(s):",
                    "(e):",
                    "(b):",
                    "(d):",
                    "(p):",
                    "(dl):",
                    "(lb):",
                    "(ld):",
                    "(ms):",
                    "(o):",
                    "(c):",
                    "(ed):",
                    "(sd):",
                    "inuti/oututi",
                ],
            ),
        }),
        ConfigKind::Juniper => {
            let mut read = by_line(lines, |line, words| match words {
                ["Interface", "Admin", ..] => Line::Known,
                // Further addresses of the interface above.
                _ if line.starts_with([' ', '\t']) => Line::Known,
                [name, admin, link, ..] if up_or_down(admin) && up_or_down(link) => {
                    let good = *admin == "up" && *link == "up";
                    Line::Row(state(*name, format!("{admin} / {link}"), good))
                }
                _ => Line::Unread,
            });
            // `ge-0/0/1.0` goes down with `ge-0/0/1` and says nothing new.
            let ports: BTreeMap<String, String> = read
                .rows
                .iter()
                .map(|row| (row.key.clone(), row.state.clone()))
                .collect();
            read.rows.retain(|row| {
                let port = row.key.split_once('.').map(|(port, _)| port);
                port.and_then(|port| ports.get(port)) != Some(&row.state)
            });
            read
        }
        ConfigKind::Cisco => by_line(lines, |_, words| {
            let status = words
                .iter()
                .rposition(|word| CISCO_PORT.contains(&word.to_lowercase().as_str()));
            match (words, status) {
                (["Port", ..] | ["Interface", ..] | ["IP", "Interface", ..], _) => Line::Known,
                // Name, description, status, VLAN, duplex, speed, type.
                ([name, ..], Some(at)) if at > 0 && words.len() > at + 3 => {
                    let good = words[at] == "connected";
                    // Duplex and speed only count while there is a link.
                    let text = if good {
                        format!("{} {} {}", words[at], words[at + 2], words[at + 3])
                    } else {
                        words[at].to_owned()
                    };
                    Line::Row(state(*name, text, good))
                }
                // `show ip interface brief`: name, address, OK?, method, status, protocol.
                ([name, address, "YES" | "NO", _, status @ .., protocol], _)
                    if up_or_down(protocol) && !status.is_empty() =>
                {
                    let status = status.join(" ");
                    let good = status == "up" && *protocol == "up";
                    // Without an address it is a port of the other command.
                    if *address == "unassigned" {
                        Line::Known
                    } else {
                        Line::Row(state(
                            format!("{name} ({address})"),
                            format!("{status} / {protocol}"),
                            good,
                        ))
                    }
                }
                // NX-OS: `Vlan10  10.0.0.1  protocol-up/link-up/admin-up`.
                ([name, address, status], _) if status.contains("protocol-") => {
                    let good = !status.contains("down");
                    Line::Row(state(format!("{name} ({address})"), *status, good))
                }
                _ => Line::Unread,
            }
        }),
        ConfigKind::Fortigate => {
            let mut out = Reading::default();
            let mut port: Option<String> = None;
            for line in lines.iter().map(|line| line.trim()) {
                if let Some(name) = line.strip_prefix("==[").and_then(|l| l.strip_suffix(']')) {
                    port = Some(name.to_owned());
                } else if let (Some(name), Some(status)) = (&port, line.strip_prefix("status:")) {
                    let status = status.trim();
                    out.rows.push(state(name, status, status == "up"));
                } else if let (Some(row), Some(speed)) =
                    (out.rows.last_mut(), line.strip_prefix("speed:"))
                {
                    if row.good {
                        row.state = format!("up {}", speed.trim());
                    }
                } else if port.is_none() && !line.is_empty() && !line.starts_with("==") {
                    out.unread.push(line.to_owned());
                }
            }
            out
        }
        ConfigKind::Paloalto => by_line(lines, |line, words| match words {
            ["name", "id", ..] => Line::Known,
            [name, id, link, ..] if link.matches('/').count() >= 2 && id.parse::<u32>().is_ok() => {
                Line::Row(state(*name, *link, link.contains("/up")))
            }
            // The second table: zones and addresses, which are configuration.
            [_, id, vsys, ..] if id.parse::<u32>().is_ok() && vsys.parse::<u32>().is_ok() => {
                Line::Known
            }
            _ => known(line, &["total configured", "aggregation groups"]),
        }),
    }
}

fn neighbour(local: &str, name: &str, port: &str) -> Row {
    state(format!("{local} ↔ {name}"), port, true)
}

fn neighbours(kind: ConfigKind, lines: &[&str]) -> Reading {
    match kind {
        ConfigKind::Huawei => by_line(lines, |line, words| match words {
            ["Local", ..] => Line::Known,
            [local, name @ .., port, time] if time.parse::<u32>().is_ok() && !name.is_empty() => {
                Line::Row(neighbour(local, &name.join(" "), port))
            }
            _ => known(line, &["info: no"]),
        }),
        ConfigKind::Juniper => by_line(lines, |_, words| match words {
            ["Local", "Interface", ..] => Line::Known,
            // Parent interface, chassis id, port description, name.
            [local, _, chassis, middle @ .., name] if chassis.contains([':', '.']) => {
                Line::Row(neighbour(local, name, &middle.join(" ")))
            }
            _ => Line::Unread,
        }),
        ConfigKind::Cisco => {
            let row = |block: &BTreeMap<String, &str>| {
                let get = |names: &[&str]| {
                    names
                        .iter()
                        .find_map(|name| block.get(*name).copied())
                        .filter(|text| !text.is_empty())
                };
                // CDP: `Interface: Gi1/0/1,  Port ID (outgoing port): Gi0/1`.
                if let Some((local, port)) = get(&["interface"]).and_then(|i| i.split_once(',')) {
                    let name = get(&["device id"])?;
                    let port = port.rsplit(": ").next().unwrap_or_default().trim();
                    return Some(neighbour(local.trim(), name, port));
                }
                let name = get(&["system name", "chassis id"])?;
                let port = get(&["port id"]).unwrap_or_default();
                // Old versions of IOS leave the local interface out.
                Some(match get(&["local intf", "local port id"]) {
                    Some(local) => neighbour(local, name, port),
                    None => state(name, port, true),
                })
            };
            // An LLDP block of IOS begins with the local interface, one of NX-OS
            // with the chassis.
            let starts_with = |word: &str| {
                lines
                    .iter()
                    .any(|line| line.to_lowercase().starts_with(word))
            };
            let head = if starts_with("device id:") {
                "device id"
            } else if starts_with("local intf:") {
                "local intf"
            } else {
                "chassis id"
            };
            let mut read = by_block(lines, &[head], row);
            read.unread.retain(|line| {
                let text = line.to_lowercase();
                !text.starts_with("total ")
                    && !text.starts_with("capability codes")
                    && !text.starts_with('(')
            });
            read
        }
        ConfigKind::Fortigate | ConfigKind::Paloalto => by_line(lines, |_, _| Line::Unread),
    }
}

/// Words that say that a BGP peer is not there, besides `Established`.
const BGP_STATES: [&str; 6] = ["idle", "connect", "active", "opensent", "openconfirm", "no"];

fn bgp(kind: ConfigKind, lines: &[&str]) -> Reading {
    if kind == ConfigKind::Paloalto {
        return by_block(lines, &["peer", "peer name"], |block| {
            let name = block.get("peer").or_else(|| block.get("peer name"))?;
            let name = name.split(" (id").next().unwrap_or(name);
            let status = block
                .get("peer status")
                .or_else(|| block.get("status"))
                .or_else(|| block.get("state"))?;
            // `Established, for 1173 seconds`.
            let status = status.split(',').next().unwrap_or(status).trim();
            let good = status.eq_ignore_ascii_case("established");
            Some(state(name, status, good))
        });
    }
    // `1/1/1/0`, the tables of a Junos peer, are on lines of their own.
    by_line(lines, |line, words| {
        let (Some(peer), Some(last)) = (words.first(), words.last()) else {
            return Line::Known;
        };
        if is_address(peer.trim_matches('*')) && words.len() >= 7 {
            let word = last.to_lowercase();
            if let Ok(prefixes) = last.parse::<u64>() {
                // Huawei writes the state before the number, Cisco and FortiOS
                // the number instead of the state.
                let before = words[words.len() - 2];
                let named = before.chars().all(|c| c.is_ascii_alphabetic() || c == '(');
                let text = if named { before } else { "Established" };
                let good = text.eq_ignore_ascii_case("established");
                return Line::Row(Row {
                    count: good.then_some(prefixes),
                    ..state(peer.trim_matches('*'), text, good)
                });
            }
            if word.starts_with("establ") || last.contains('/') {
                return Line::Row(state(peer.trim_matches('*'), "Established", true));
            }
            if BGP_STATES.iter().any(|s| word.starts_with(s)) || word.starts_with('(') {
                let text = if word.starts_with('(') {
                    words[words.len() - 2..].join(" ")
                } else {
                    (*last).to_owned()
                };
                return Line::Row(state(peer.trim_matches('*'), text, false));
            }
            return Line::Unread;
        }
        let heading = matches!(
            words,
            ["Peer" | "Neighbor", "V" | "AS", ..] | ["Table", "Tot", ..]
        );
        if heading || (words.len() == 2 && peer.ends_with(':') && last.contains('/')) {
            return Line::Known;
        }
        known(
            line,
            &[
                "bgp local",
                "local as",
                "total number",
                "groups:",
                "inet",
                "bgp router",
                "bgp table",
                "bgp summary",
                "vrf ",
                "bgp activity",
                "threading",
                "status codes",
                "0 bgp",
                "1 bgp",
                "network entries",
            ],
        )
        .or_known(|| {
            // Memory use of IOS (`12 network entries using 2976 bytes of memory`)
            // and the tables of Junos (`bgp.l3vpn.0  3  3  0`).
            [
                "bytes of memory",
                "BGP AS-PATH",
                "BGP community",
                "config peers",
                "path attribute",
            ]
            .iter()
            .any(|part| line.contains(part))
                || (peer.contains('.') && last.parse::<u64>().is_ok())
        })
    })
}

impl Line {
    fn or_known(self, known: impl Fn() -> bool) -> Self {
        match self {
            Self::Unread if known() => Self::Known,
            other => other,
        }
    }
}

fn ospf(kind: ConfigKind, lines: &[&str]) -> Reading {
    if kind == ConfigKind::Paloalto {
        return by_block(lines, &["neighbor address"], |block| {
            let status = block.get("status").or_else(|| block.get("state"))?;
            let good = status.eq_ignore_ascii_case("full");
            Some(state(*block.get("neighbor address")?, *status, good))
        });
    }
    // `FULL/DR` and `2WAY/DROTHER` are both as they should be: two routers that
    // are not the designated one stay at the second.
    let well = |text: &str| {
        let text = text.to_lowercase();
        text.starts_with("full") || text.starts_with("2way") || text.starts_with("2-way")
    };
    by_line(lines, |line, words| match (kind, words) {
        (_, ["Address", "Interface", ..]) => Line::Known,
        (ConfigKind::Huawei, [area, interface, id, status, ..])
            if is_address(area) && is_address(id) =>
        {
            Line::Row(state(format!("{id} ({interface})"), *status, well(status)))
        }
        (ConfigKind::Juniper, [address, interface, status, id, ..])
            if is_address(address) && is_address(id) =>
        {
            Line::Row(state(format!("{id} ({interface})"), *status, well(status)))
        }
        // Neighbour, priority, state, time, address, interface.
        (
            ConfigKind::Cisco | ConfigKind::Fortigate,
            [id, priority, status @ .., _, address, interface],
        ) if is_address(id)
            && is_address(address)
            && priority.parse::<u32>().is_ok()
            && !status.is_empty() =>
        {
            // `FULL/  -` on a point-to-point link.
            let status = status.concat();
            let good = well(&status);
            Line::Row(state(format!("{id} ({interface})"), status, good))
        }
        _ => known(
            line,
            &[
                "ospf process",
                "peer statistic",
                "area id",
                "total peer",
                "neighbor id",
                "total number",
            ],
        ),
    })
}

fn routes(kind: ConfigKind, lines: &[&str]) -> Reading {
    match kind {
        ConfigKind::Huawei => by_line(lines, |line, words| match words {
            // Protocol, total, active, added, deleted, freed.
            [name, total, active, added, ..]
                if [total, active, added]
                    .iter()
                    .all(|n| n.parse::<u64>().is_ok()) =>
            {
                Line::Row(number(*name, active.parse().unwrap_or_default()))
            }
            _ => known(line, &["proto", "routes", "summary prefixes"]),
        }),
        ConfigKind::Juniper => by_line(lines, |line, words| match words {
            // `inet.0: 12 destinations, 13 routes (12 active, 0 holddown, 0 hidden)`.
            [table, _, "destinations,", _, "routes", active, ..] => {
                match active.trim_start_matches('(').parse() {
                    Ok(active) => Line::Row(number(table.trim_end_matches(':'), active)),
                    Err(_) => Line::Unread,
                }
            }
            [_, _, "routes,", ..] => Line::Known,
            _ => known(
                line,
                &["autonomous system", "router id", "highwater", "restart"],
            )
            .or_known(|| line.contains("highwater")),
        }),
        ConfigKind::Cisco => {
            let mut vrf = String::new();
            by_line(lines, |line, words| {
                if let Some((_, name)) = line.split_once("VRF \"") {
                    vrf = format!(" ({})", name.trim_end_matches('"'));
                    return Line::Known;
                }
                match words {
                    // NX-OS: one line per protocol.
                    ["Total", "number", "of", "routes:", n] => match n.parse() {
                        Ok(n) => Line::Row(number(format!("Total{vrf}"), n)),
                        Err(_) => Line::Unread,
                    },
                    [name, ":", n, ..] if !name.starts_with('/') && n.parse::<u64>().is_ok() => {
                        Line::Row(number(
                            format!("{name}{vrf}"),
                            n.parse().unwrap_or_default(),
                        ))
                    }
                    ["internal", ..] => Line::Known,
                    // IOS: source, for some with a process, networks, subnets and
                    // two or three numbers about memory.
                    [name, rest @ ..] => {
                        let numbers: Option<Vec<u64>> =
                            rest.iter().map(|word| word.parse().ok()).collect();
                        let process = ["bgp", "ospf", "eigrp"].contains(name);
                        match numbers.as_deref() {
                            Some([id, networks, subnets, _, _, ..]) if process => {
                                Line::Row(number(format!("{name} {id}"), networks + subnets))
                            }
                            Some([networks, subnets, _, _, ..]) => {
                                Line::Row(number(*name, networks + subnets))
                            }
                            _ => known(
                                line,
                                &[
                                    "ip routing table",
                                    "route source",
                                    "ip route table",
                                    "total number",
                                    "best paths",
                                    "intra-area",
                                    "external",
                                    "level 1",
                                    "nssa",
                                    "number of routes",
                                    "removing queue",
                                ],
                            )
                            // `/8 : 1  /24: 12`, the lengths of the networks on NX-OS.
                            .or_known(|| line.contains('/') && line.contains(':')),
                        }
                    }
                    [] => Line::Known,
                }
            })
        }
        ConfigKind::Fortigate => {
            let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
            let mut read = by_line(lines, |line, words| {
                // Another way to the network of the line above.
                if words[0].starts_with('[') {
                    return Line::Known;
                }
                // `S*      0.0.0.0/0 [10/0] via 10.0.0.1, wan1`.
                if words[0].len() <= 4 && words.iter().any(|word| is_network(word)) {
                    let name = match words[0].chars().next() {
                        Some('C') => "Connected",
                        Some('S') => "Static",
                        Some('O') => "OSPF",
                        Some('B') => "BGP",
                        Some('R') => "RIP",
                        Some('i') => "IS-IS",
                        Some('V') => "VPN",
                        Some('K') => "Kernel",
                        _ => "Other",
                    };
                    *counts.entry(name).or_default() += 1;
                    return Line::Known;
                }
                known(line, &["routing table for", "codes:"]).or_known(|| line.contains(" - "))
            });
            read.rows = counts
                .into_iter()
                .map(|(name, count)| number(name, count))
                .collect();
            read
        }
        ConfigKind::Paloalto => by_line(lines, |line, words| {
            match words.last().and_then(|n| n.parse().ok()) {
                Some(n) if line.contains("total") => Line::Row(number("Total", n)),
                _ => Line::Unread,
            }
        }),
    }
}

fn macs(kind: ConfigKind, lines: &[&str]) -> Reading {
    let mut sum: Option<u64> = None;
    let mut add = |n: u64| sum = Some(sum.unwrap_or(0) + n);
    let mut read = by_line(lines, |line, words| {
        let text = line.to_lowercase();
        let last = words.last().and_then(|n| n.parse::<u64>().ok());
        match kind {
            // `Total number of MAC address : 20`.
            ConfigKind::Huawei if text.contains("total") => match last {
                Some(n) => add(n),
                None => return Line::Unread,
            },
            // `Ethernet switching table : 57 entries, 15 learned`.
            ConfigKind::Juniper if text.contains("entries") => {
                let learned = words
                    .iter()
                    .position(|word| word.starts_with("learned"))
                    .and_then(|at| words.get(at.checked_sub(1)?)?.parse().ok());
                match learned {
                    Some(n) => add(n),
                    None => return Line::Unread,
                }
            }
            ConfigKind::Cisco => match last {
                Some(n) if text.trim_start().starts_with("dynamic") && text.contains("count") => {
                    add(n);
                }
                // The sum of the lines above and the free space.
                _ if text.contains("mac") || text.contains("count") || text.contains("address") => {
                }
                _ => return Line::Unread,
            },
            _ => return Line::Unread,
        }
        Line::Known
    });
    read.rows.extend(sum.map(|n| number("MAC", n)));
    read
}

/// Understand the output of one command.
pub fn read_state(kind: ConfigKind, topic: Topic, output: &str) -> Reading {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim_end)
        // Above the prompt of a Junos virtual chassis.
        .filter(|line| {
            !(kind == ConfigKind::Juniper && line.starts_with('{') && line.ends_with('}'))
        })
        .filter(|line| !line.trim().is_empty())
        .collect();
    match topic {
        Topic::Interfaces => interfaces(kind, &lines),
        Topic::Neighbours => neighbours(kind, &lines),
        Topic::Bgp => bgp(kind, &lines),
        Topic::Ospf => ospf(kind, &lines),
        Topic::Routes => routes(kind, &lines),
        Topic::Macs => macs(kind, &lines),
    }
}

/// Something that is different after the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// What it is.
    pub key: String,
    /// How it was; `None` if it was not there.
    pub before: Option<String>,
    /// How it is; `None` if it is gone.
    pub after: Option<String>,
    /// It worked before and does not now.
    pub worse: bool,
}

/// How far a command could be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Compared {
    /// Both readings were understood.
    Read,
    /// Nothing was understood in either; the lines are compared as they are.
    Lines,
    /// One of the readings is missing.
    Missing,
}

/// The comparison for one command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TopicDiff {
    /// What it is about.
    pub topic: Topic,
    /// What was sent.
    pub command: String,
    /// How far it could be compared.
    pub compared: Compared,
    /// Number of things that were understood, before and after.
    pub rows: (usize, usize),
    /// What is different, the worst first.
    pub changes: Vec<Change>,
    /// Lines that were not understood and are only in one of the readings.
    pub gone: Vec<String>,
    /// The same, only after the change.
    pub new: Vec<String>,
}

/// A loss of a tenth is worth a look; below that tables just breathe.
fn far_less(before: u64, after: u64) -> bool {
    before > 0 && before.saturating_sub(after).saturating_mul(10) >= before
}

fn show(row: &Row) -> String {
    match row.count {
        Some(n) if row.state.is_empty() => n.to_string(),
        Some(n) => format!("{} ({n})", row.state),
        None => row.state.clone(),
    }
}

fn compare_rows(before: &[Row], after: &[Row]) -> Vec<Change> {
    let by_key = |rows: &[Row]| -> BTreeMap<String, Row> {
        rows.iter().map(|r| (r.key.clone(), r.clone())).collect()
    };
    let (old, new) = (by_key(before), by_key(after));
    let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    let mut changes: Vec<Change> = keys
        .into_iter()
        .filter_map(|key| {
            let (a, b) = (old.get(key), new.get(key));
            let worse = match (a, b) {
                (Some(a), Some(b)) if a.state == b.state && a.count == b.count => return None,
                (Some(a), Some(b)) => {
                    let less = a.count.zip(b.count).is_some_and(|(x, y)| far_less(x, y));
                    (a.good && !b.good) || less
                }
                (Some(a), None) => a.good,
                _ => false,
            };
            Some(Change {
                key: key.clone(),
                before: a.map(show),
                after: b.map(show),
                worse,
            })
        })
        .collect();
    changes.sort_by_key(|change| !change.worse);
    changes
}

/// Compare the output of one command from before and after a change.
pub fn compare_state(
    kind: ConfigKind,
    topic: Topic,
    command: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> TopicDiff {
    let mut diff = TopicDiff {
        topic,
        command: command.to_owned(),
        compared: Compared::Missing,
        rows: (0, 0),
        changes: Vec::new(),
        gone: Vec::new(),
        new: Vec::new(),
    };
    let read = |text: Option<&str>| text.map(|text| read_state(kind, topic, text));
    let (before, after) = (read(before), read(after));
    diff.rows = (
        before.as_ref().map_or(0, |r| r.rows.len()),
        after.as_ref().map_or(0, |r| r.rows.len()),
    );
    let (Some(before), Some(after)) = (before, after) else {
        return diff;
    };
    diff.compared = if diff.rows == (0, 0) {
        Compared::Lines
    } else {
        Compared::Read
    };
    diff.changes = compare_rows(&before.rows, &after.rows);
    let only = |a: &[String], b: &[String]| -> Vec<String> {
        a.iter().filter(|line| !b.contains(line)).cloned().collect()
    };
    diff.gone = only(&before.unread, &after.unread);
    diff.new = only(&after.unread, &before.unread);
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConfigKind::{Cisco, Fortigate, Huawei, Juniper, Paloalto};

    /// `key = state (count)`, `!` in front of what does not work.
    fn read(kind: ConfigKind, topic: Topic, output: &str) -> Vec<String> {
        let reading = read_state(kind, topic, output);
        assert_eq!(reading.unread, Vec::<String>::new(), "{kind:?} {topic:?}");
        let text = |row: &Row| {
            let bad = if row.good { "" } else { "!" };
            format!("{bad}{} = {}", row.key, show(row))
        };
        reading.rows.iter().map(text).collect()
    }

    #[test]
    fn only_reading_commands_are_sent() {
        for kind in [Huawei, Juniper, Cisco, Fortigate, Paloalto] {
            for (_, command) in state_commands(kind) {
                let first = command.split(' ').next().unwrap();
                assert!(["display", "show", "get"].contains(&first), "{command}");
                assert!(!command.contains(['\n', '\r', ';']), "{command}");
                for part in command.split('|').skip(1) {
                    let part = part.trim();
                    assert!(part == "no-more" || part.starts_with("match "), "{command}");
                }
            }
        }
    }

    #[test]
    fn interfaces_of_every_maker() {
        let huawei = "PHY: Physical\n*down: administratively down\n(l): loopback\n(s): spoofing\nInUti/OutUti: input utility/output utility\nInterface                   PHY   Protocol  InUti OutUti   inErrors  outErrors\nEth-Trunk1                  up    up        0.01%  0.01%          0          0\n  GigabitEthernet0/0/23     up    up        0.01%  0.01%          0          0\nGigabitEthernet0/0/1        *down down         0%     0%          0          0\nNULL0                       up    up(s)        0%     0%          0          0";
        assert_eq!(
            read(Huawei, Topic::Interfaces, huawei),
            [
                "Eth-Trunk1 = up / up",
                "GigabitEthernet0/0/23 = up / up",
                "!GigabitEthernet0/0/1 = *down / down",
                "NULL0 = up / up(s)",
            ]
        );
        let juniper = "Interface               Admin Link Proto    Local                 Remote\nge-0/0/0                up    up\nge-0/0/0.0              up    up   eth-switch\nge-0/0/1                up    down\nge-0/0/1.0              up    down eth-switch\nirb                     up    up\nirb.10                  up    down inet     10.0.10.1/24\n                                   inet6    fe80::1/64\n{master:0}";
        assert_eq!(
            read(Juniper, Topic::Interfaces, juniper),
            [
                "ge-0/0/0 = up / up",
                "!ge-0/0/1 = up / down",
                "irb = up / up",
                "!irb.10 = up / down",
            ]
        );
        let cisco = "Port      Name               Status       Vlan       Duplex  Speed Type\nGi1/0/1   to connected AP    connected    trunk      a-full a-1000 10/100/1000BaseTX\nGi1/0/2                      notconnect   10           auto   auto 10/100/1000BaseTX\nGi1/0/3   yazici kat 2       err-disabled 10           auto   auto 10/100/1000BaseTX\nTe1/1/1                      connected    routed       full    10G SFP-10GBase-SR";
        assert_eq!(
            read(Cisco, Topic::Interfaces, cisco),
            [
                "Gi1/0/1 = connected a-full a-1000",
                "!Gi1/0/2 = notconnect",
                "!Gi1/0/3 = err-disabled",
                "Te1/1/1 = connected full 10G",
            ]
        );
        let layer3 = "Interface              IP-Address      OK? Method Status                Protocol\nVlan1                  unassigned      YES NVRAM  administratively down down\nVlan10                 10.0.10.1       YES NVRAM  up                    up\nVlan20                 10.0.20.1       YES NVRAM  administratively down down";
        assert_eq!(
            read(Cisco, Topic::Interfaces, layer3),
            [
                "Vlan10 (10.0.10.1) = up / up",
                "!Vlan20 (10.0.20.1) = administratively down / down",
            ]
        );
        let nexus = "IP Interface Status for VRF \"default\"(1)\nInterface            IP Address      Interface Status\nVlan10               10.0.10.1       protocol-up/link-up/admin-up\nVlan20               10.0.20.1       protocol-down/link-down/admin-up";
        assert_eq!(
            read(Cisco, Topic::Interfaces, nexus),
            [
                "Vlan10 (10.0.10.1) = protocol-up/link-up/admin-up",
                "!Vlan20 (10.0.20.1) = protocol-down/link-down/admin-up",
            ]
        );
        let fortigate = "== [onboard]\n\t==[port1]\n\t\tmode: static\n\t\tip: 10.0.0.1 255.255.255.0\n\t\tipv6: ::/0\n\t\tstatus: up\n\t\tspeed: 1000Mbps (Duplex: full)\n\t==[port2]\n\t\tmode: static\n\t\tip: 0.0.0.0 0.0.0.0\n\t\tstatus: down\n\t\tspeed: n/a";
        assert_eq!(
            read(Fortigate, Topic::Interfaces, fortigate),
            ["port1 = up 1000Mbps (Duplex: full)", "!port2 = down"]
        );
        let paloalto = "total configured hardware interfaces: 2\n\nname                    id    speed/duplex/state            mac address\n--------------------------------------------------------------------------------\nethernet1/1             16    1000/full/up                  b4:0c:25:00:00:10\nethernet1/2             17    ukn/ukn/down(autoneg)         b4:0c:25:00:00:11\n\naggregation groups: 0\n\ntotal configured logical interfaces: 1\n\nname                id    vsys zone             forwarding               tag    address\n------------------- ----- ---- ---------------- ------------------------ ------ ------------------\nethernet1/1         16    1    untrust          vr:default               0      203.0.113.1/24";
        assert_eq!(
            read(Paloalto, Topic::Interfaces, paloalto),
            [
                "ethernet1/1 = 1000/full/up",
                "!ethernet1/2 = ukn/ukn/down(autoneg)",
            ]
        );
    }

    #[test]
    fn neighbours_of_every_maker() {
        let huawei = "Local Intf   Neighbor Dev             Neighbor Intf             Exptime(s)\nGE0/0/1      sw kat 2                 GE0/0/24                  103";
        assert_eq!(
            read(Huawei, Topic::Neighbours, huawei),
            ["GE0/0/1 ↔ sw kat 2 = GE0/0/24"]
        );
        let juniper = "Local Interface    Parent Interface    Chassis Id          Port info          System Name\nge-0/0/23          -                   00:11:22:33:44:55   ge-0/0/1 uplink    sw-omurga\nxe-0/1/0           ae0                 00:11:22:33:44:66   xe-0/0/0           sw-dc";
        assert_eq!(
            read(Juniper, Topic::Neighbours, juniper),
            [
                "ge-0/0/23 ↔ sw-omurga = ge-0/0/1 uplink",
                "xe-0/1/0 ↔ sw-dc = xe-0/0/0",
            ]
        );
        let cdp = "-------------------------\nDevice ID: SW2.example\nEntry address(es): \n  IP address: 10.0.0.2\nPlatform: cisco WS-C2960X-48TS-L,  Capabilities: Switch IGMP \nInterface: GigabitEthernet1/0/49,  Port ID (outgoing port): GigabitEthernet0/1\nHoldtime : 142 sec\n\nVersion :\nCisco IOS Software\n\nadvertisement version: 2\n-------------------------\nDevice ID: SW3\nInterface: GigabitEthernet1/0/50,  Port ID (outgoing port): GigabitEthernet0/2\nHoldtime : 150 sec\n\nTotal cdp entries displayed : 2";
        assert_eq!(
            read(Cisco, Topic::Neighbours, cdp),
            [
                "GigabitEthernet1/0/49 ↔ SW2.example = GigabitEthernet0/1",
                "GigabitEthernet1/0/50 ↔ SW3 = GigabitEthernet0/2",
            ]
        );
        let lldp = "------------------------------------------------\nLocal Intf: Gi1/0/1\nChassis id: 0011.2233.4455\nPort id: 0011.2233.4455\nPort Description: LAN\nSystem Name: AP-KAT1\n\nSystem Description: \nRuckus\n\nTime remaining: 102 seconds\n------------------------------------------------\nLocal Intf: Gi1/0/2\nChassis id: 0011.2233.4466\nPort id: port-001\nSystem Name - not advertised\n\nTotal entries displayed: 2";
        assert_eq!(
            read(Cisco, Topic::Neighbours, lldp),
            [
                "Gi1/0/1 ↔ AP-KAT1 = 0011.2233.4455",
                "Gi1/0/2 ↔ 0011.2233.4466 = port-001",
            ]
        );
        let nexus = "Capability codes:\n  (R) Router, (B) Bridge, (T) Telephone, (C) DOCSIS Cable Device\n\nChassis id: 0011.2233.4455\nPort id: Ethernet1/5\nLocal Port id: Eth1/49\nSystem Name: nx2\nTime remaining: 100 seconds";
        assert_eq!(
            read(Cisco, Topic::Neighbours, nexus),
            ["Eth1/49 ↔ nx2 = Ethernet1/5"]
        );
    }

    #[test]
    fn bgp_and_ospf_of_every_maker() {
        let huawei = " BGP local router ID : 10.1.1.1\n Local AS number : 65001\n Total number of peers : 2                 Peers in established state : 1\n\n  Peer            V          AS  MsgRcvd  MsgSent  OutQ  Up/Down       State PrefRcv\n\n  10.1.1.2        4       65002       10       12     0 00:05:23 Established       3\n  10.1.1.3        4       65003        0        0     0 00:10:00      Active       0";
        assert_eq!(
            read(Huawei, Topic::Bgp, huawei),
            ["10.1.1.2 = Established (3)", "!10.1.1.3 = Active"]
        );
        let juniper = "Threading mode: BGP I/O\nGroups: 1 Peers: 3 Down peers: 1\nTable          Tot Paths  Act Paths Suppressed    History Damp State    Pending\ninet.0               \n                       3          3          0          0          0          0\nPeer                     AS      InPkt     OutPkt    OutQ   Flaps Last Up/Dwn State|#Active/Received/Accepted/Damped...\n10.0.0.2              65002       1023       1040       0       0     7:50:12 Establ\n  inet.0: 3/3/3/0\n10.0.0.3              65003          0          0       0       0     1:12:00 Active\n10.0.0.4              65004          9          9       0       0     1:12:00 1/2/2/0              0/0/0/0";
        let read_juniper = read_state(Juniper, Topic::Bgp, juniper);
        assert_eq!(read_juniper.rows.len(), 3);
        assert_eq!(
            read_juniper.rows.iter().map(|r| r.good).collect::<Vec<_>>(),
            [true, false, true]
        );
        let cisco = "BGP router identifier 10.0.0.1, local AS number 65001\nBGP table version is 5, main routing table version 5\n4 network entries using 992 bytes of memory\nBGP activity 4/0 prefixes, 4/0 paths, scan interval 60 secs\n\nNeighbor        V           AS MsgRcvd MsgSent   TblVer  InQ OutQ Up/Down  State/PfxRcd\n10.0.0.2        4        65002     100     100        5    0    0 01:02:03        4\n10.0.0.3        4        65003       0       0        1    0    0 never    Idle (Admin)\n*10.0.0.9       4        65009      10      10        5    0    0 1d02h           0";
        assert_eq!(
            read(Cisco, Topic::Bgp, cisco),
            [
                "10.0.0.2 = Established (4)",
                "!10.0.0.3 = Idle (Admin)",
                "10.0.0.9 = Established (0)",
            ]
        );
        assert_eq!(
            read(Fortigate, Topic::Bgp, "VRF 0 BGP router identifier 10.0.0.1, local AS number 65001\nBGP table version is 5\n2 BGP AS-PATH entries\n0 BGP community entries\n\nNeighbor V AS MsgRcvd MsgSent TblVer InQ OutQ Up/Down State/PfxRcd\n10.0.0.2 4 65002 10 11 5 0 0 01:02:03 4\n\nTotal number of neighbors 1"),
            ["10.0.0.2 = Established (4)"]
        );
        let paloalto = "  ==========\n  Peer:                         ISP-A (id 1)\n  virtual router:               default\n  Peer status:                  Established, for 12345 seconds\n  ==========\n  Peer:                         ISP-B (id 2)\n  Peer status:                  Active, for 10 seconds";
        assert_eq!(
            read(Paloalto, Topic::Bgp, paloalto),
            ["ISP-A = Established", "!ISP-B = Active"]
        );

        let huawei = "\t OSPF Process 1 with Router ID 10.1.1.1\n\t\t  Peer Statistic Information\n ----------------------------------------------------------------------------\n Area Id          Interface                        Neighbor id      State\n 0.0.0.0          Vlanif10                         10.1.1.2         Full\n 0.0.0.0          Vlanif20                         10.1.1.3         ExStart\n ----------------------------------------------------------------------------\n Total Peer(s):     2";
        assert_eq!(
            read(Huawei, Topic::Ospf, huawei),
            [
                "10.1.1.2 (Vlanif10) = Full",
                "!10.1.1.3 (Vlanif20) = ExStart"
            ]
        );
        let juniper = "Address          Interface              State           ID               Pri  Dead\n10.1.1.2         ge-0/0/1.0             Full            10.0.0.2         128    35";
        assert_eq!(
            read(Juniper, Topic::Ospf, juniper),
            ["10.0.0.2 (ge-0/0/1.0) = Full"]
        );
        let cisco = "Neighbor ID     Pri   State           Dead Time   Address         Interface\n10.0.0.2          1   FULL/DR         00:00:33    10.1.1.2        Vlan10\n10.0.0.3          0   FULL/  -        00:00:33    10.1.2.2        Tunnel1\n10.0.0.4          1   2WAY/DROTHER    00:00:33    10.1.1.4        Vlan10\n10.0.0.5          1   INIT/DROTHER    00:00:33    10.1.1.5        Vlan10";
        assert_eq!(
            read(Cisco, Topic::Ospf, cisco),
            [
                "10.0.0.2 (Vlan10) = FULL/DR",
                "10.0.0.3 (Tunnel1) = FULL/-",
                "10.0.0.4 (Vlan10) = 2WAY/DROTHER",
                "!10.0.0.5 (Vlan10) = INIT/DROTHER",
            ]
        );
        assert_eq!(
            read(Fortigate, Topic::Ospf, "OSPF process 0, VRF 0:\nNeighbor ID     Pri   State           Dead Time   Address         Interface\n10.0.0.2          1   Full/DR         00:00:35    10.1.1.2        port1"),
            ["10.0.0.2 (port1) = Full/DR"]
        );
        let paloalto = "  Options: 0x80:reserved, O:Opaq-LSA capability\n  virtual router:                default\n  neighbor address:              10.1.1.2\n  type:                          dynamic\n  status:                        full";
        let reading = read_state(Paloalto, Topic::Ospf, paloalto);
        assert_eq!((reading.rows.len(), reading.rows[0].good), (1, true));
    }

    #[test]
    fn table_sizes_of_every_maker() {
        let huawei = "Summary Prefixes : 9\nProto      total      active     added      deleted    freed\n           routes     routes     routes     routes     routes\nDIRECT     6          6          6          0          0\nSTATIC     3          2          3          0          0\nTotal      9          8          9          0          0";
        assert_eq!(
            read(Huawei, Topic::Routes, huawei),
            ["DIRECT = 6", "STATIC = 2", "Total = 8"]
        );
        let juniper = "Autonomous system number: 65001\nRouter ID: 10.0.0.1\n\ninet.0: 12 destinations, 13 routes (12 active, 0 holddown, 0 hidden)\n              Direct:      3 routes,      3 active\n              Static:      9 routes,      9 active";
        assert_eq!(read(Juniper, Topic::Routes, juniper), ["inet.0 = 12"]);
        let cisco = "IP routing table name is default (0x0)\nIP routing table maximum-paths is 32\nRoute Source    Networks    Subnets     Replicates  Overhead    Memory (bytes)\nconnected       0           12          0           1152        3456\nstatic          1           3           0           384         1152\nbgp 65001       2           4           0           576         1728\n  External: 6 Internal: 0 Local: 0\ninternal        5                                               2340\nTotal           8           19          0           2112        8676";
        assert_eq!(
            read(Cisco, Topic::Routes, cisco),
            [
                "connected = 12",
                "static = 4",
                "bgp 65001 = 6",
                "Total = 27"
            ]
        );
        let nexus = "IP Route Table for VRF \"default\"\nTotal number of routes: 19\nTotal number of paths:  21\n\nBest paths per protocol:      Backup paths per protocol:\n  am             : 5            None\n  static         : 2\n\nNumber of routes per mask-length:\n  /0 : 1       /24: 7";
        assert_eq!(
            read(Cisco, Topic::Routes, nexus),
            [
                "Total (default) = 19",
                "am (default) = 5",
                "static (default) = 2"
            ]
        );
        let fortigate = "Codes: K - kernel, C - connected, S - static, R - RIP, B - BGP\n       O - OSPF, IA - OSPF inter area\n       * - candidate default\n\nRouting table for VRF=0\nS*      0.0.0.0/0 [10/0] via 10.0.0.1, wan1, [1/0]\n                  [10/0] via 10.0.1.1, wan2, [1/0]\nC       10.0.0.0/24 is directly connected, wan1\nO E2    10.9.0.0/16 [110/10] via 10.0.0.9, port1, 01:02:03\nO       10.8.0.0/16 [110/10] via 10.0.0.9, port1, 01:02:03";
        assert_eq!(
            read(Fortigate, Topic::Routes, fortigate),
            ["Connected = 1", "OSPF = 2", "Static = 1"]
        );
        assert_eq!(
            read(Paloalto, Topic::Routes, "total routes shown: 35"),
            ["Total = 35"]
        );
        assert_eq!(
            read(Huawei, Topic::Macs, "Total number of MAC address : 20"),
            ["MAC = 20"]
        );
        assert_eq!(
            read(
                Juniper,
                Topic::Macs,
                "Ethernet switching table : 57 entries, 15 learned"
            ),
            ["MAC = 15"]
        );
        let cisco = "Mac Entries for Vlan 10:\n---------------------------\nDynamic Address Count  : 12\nStatic  Address Count  : 0\nTotal Mac Addresses    : 12\n\nMac Entries for Vlan 20:\n---------------------------\nDynamic Address Count  : 3\nTotal Mac Addresses    : 3\n\nTotal Mac Address Space Available: 7974";
        assert_eq!(read(Cisco, Topic::Macs, cisco), ["MAC = 15"]);
    }

    fn compare(topic: Topic, before: &str, after: &str) -> TopicDiff {
        compare_state(Huawei, topic, "x", Some(before), Some(after))
    }

    #[test]
    fn only_differences_are_shown_and_the_worst_first() {
        let line = |name: &str, phy: &str| format!("{name}  {phy}  {phy}  0%  0%  0  0\n");
        let before = [
            line("GE0/0/1", "up"),
            line("GE0/0/2", "up"),
            line("GE0/0/3", "down"),
            line("GE0/0/4", "down"),
        ]
        .concat();
        let after = [
            line("GE0/0/1", "down"),
            line("GE0/0/2", "up"),
            line("GE0/0/3", "up"),
            line("GE0/0/5", "up"),
        ]
        .concat();
        let diff = compare(Topic::Interfaces, &before, &after);
        let text = |c: &Change| {
            let or = |t: &Option<String>| t.clone().unwrap_or("-".into());
            format!(
                "{} {}: {} > {}",
                if c.worse { "!" } else { " " },
                c.key,
                or(&c.before),
                or(&c.after)
            )
        };
        assert_eq!(
            diff.changes.iter().map(text).collect::<Vec<_>>(),
            [
                "! GE0/0/1: up / up > down / down",
                "  GE0/0/3: down / down > up / up",
                "  GE0/0/4: down / down > -",
                "  GE0/0/5: - > up / up",
            ]
        );
        assert_eq!((diff.compared, diff.rows), (Compared::Read, (4, 4)));
        assert!(compare(Topic::Interfaces, &before, &before)
            .changes
            .is_empty());
    }

    #[test]
    fn a_table_that_shrinks_by_a_tenth_is_worse() {
        let macs = |n: u32| format!("Total number of MAC address : {n}");
        let worse = |a, b| compare(Topic::Macs, &macs(a), &macs(b)).changes[0].worse;
        assert!(worse(300, 270) && worse(5, 0));
        assert!(!worse(300, 280) && !worse(300, 400) && !worse(0, 5));
    }

    #[test]
    fn what_is_not_understood_is_compared_as_it_is() {
        let diff = compare(
            Topic::Bgp,
            "Info: a new kind of answer\nPeer X is fine",
            "Info: a new kind of answer\nPeer X is gone",
        );
        assert_eq!(diff.compared, Compared::Lines);
        assert_eq!(diff.gone, ["Peer X is fine"]);
        assert_eq!(diff.new, ["Peer X is gone"]);
        let diff = compare(
            Topic::Ospf,
            "Kom\u{15f}u A iyi\nayn\u{131}",
            "ayn\u{131}\nKom\u{15f}u A yok",
        );
        assert_eq!(diff.compared, Compared::Lines);
        assert_eq!(diff.gone, ["Kom\u{15f}u A iyi"]);
        assert_eq!(diff.new, ["Kom\u{15f}u A yok"]);
        // Everything gone after the change is a loss, not an unreadable answer.
        let peer =
            "  10.1.1.2        4       65002       10       12     0 00:05:23 Established       3";
        let diff = compare(Topic::Bgp, peer, "Info: The BGP process does not exist.");
        assert!(diff.changes[0].worse && diff.changes[0].after.is_none());
        assert_eq!(diff.new, ["Info: The BGP process does not exist."]);
    }

    #[test]
    fn a_missing_reading_is_never_called_equal() {
        let diff = compare_state(Huawei, Topic::Macs, "x", Some("Total : 5"), None);
        assert_eq!((diff.compared, diff.rows), (Compared::Missing, (1, 0)));
        assert!(diff.changes.is_empty());
    }
}
