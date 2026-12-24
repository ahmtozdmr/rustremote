//! What switches and firewalls say about their ports: the commands that show
//! it, and their answers as tables.
//!
//! Every maker and nearly every version writes these tables a little
//! differently. A line that is not understood is therefore never dropped: it
//! comes back in [`Answer::unread`], and the beginning of the answer in
//! [`Answer::raw`]. The formats were written down from the makers' manuals and
//! have to prove themselves on real devices.

mod names;
mod parse;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub use names::{parse_mac, port_key};

/// Device families whose tables can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetKind {
    /// Huawei VRP.
    Huawei,
    /// Junos.
    Juniper,
    /// Cisco IOS and IOS XE.
    Cisco,
    /// Cisco NX-OS.
    Nexus,
    /// Arista EOS.
    Arista,
    /// HPE and H3C Comware.
    Comware,
    /// ArubaOS-Switch, formerly ProCurve.
    Aruba,
    /// Aruba AOS-CX.
    ArubaCx,
    /// FortiOS.
    Fortigate,
    /// PAN-OS.
    Paloalto,
}

/// What the tables are read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetScope {
    /// The ports of a device: state, errors, neighbours.
    Ports,
    /// Where a device is plugged in: ARP and MAC tables, neighbours.
    Where,
}

/// What one command shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetPart {
    /// Ports and their state.
    Ports,
    /// Descriptions of the ports.
    Descriptions,
    /// Error counters.
    Errors,
    /// Which ports are bundled into one.
    Groups,
    /// LLDP and CDP neighbours.
    Neighbours,
    /// MAC addresses by port.
    Macs,
    /// MAC addresses by IP address.
    Arp,
}

impl NetKind {
    /// All of them, in the order they are offered.
    pub const ALL: [Self; 10] = [
        Self::Huawei,
        Self::Juniper,
        Self::Cisco,
        Self::Nexus,
        Self::Fortigate,
        Self::Paloalto,
        Self::Arista,
        Self::Comware,
        Self::Aruba,
        Self::ArubaCx,
    ];

    /// Every command of this kind. They only read.
    fn commands(self) -> &'static [(NetPart, &'static str)] {
        use NetPart::{Arp, Descriptions, Errors, Groups, Macs, Neighbours, Ports};
        match self {
            // The brief table also has the errors and the members of a trunk.
            Self::Huawei => &[
                (Ports, "display interface brief"),
                (Descriptions, "display interface description"),
                (Neighbours, "display lldp neighbor"),
                (Macs, "display mac-address"),
                (Arp, "display arp"),
            ],
            Self::Juniper => &[
                (Ports, "show interfaces terse | no-more"),
                (Descriptions, "show interfaces descriptions | no-more"),
                (
                    Errors,
                    "show interfaces extensive | match \"Physical interface|Speed|errors\" | no-more",
                ),
                (Neighbours, "show lldp neighbors | no-more"),
                (Macs, "show ethernet-switching table | no-more"),
                (Arp, "show arp no-resolve | no-more"),
            ],
            Self::Cisco => &[
                (Ports, "show interfaces status"),
                (Descriptions, "show interfaces description"),
                (Errors, "show interfaces counters errors"),
                (Groups, "show etherchannel summary"),
                (Neighbours, "show cdp neighbors detail"),
                (Neighbours, "show lldp neighbors detail"),
                (Macs, "show mac address-table"),
                (Arp, "show ip arp"),
            ],
            Self::Nexus => &[
                (Ports, "show interface status"),
                (Descriptions, "show interface description"),
                (Errors, "show interface counters errors"),
                (Groups, "show port-channel summary"),
                (Neighbours, "show cdp neighbors detail"),
                (Neighbours, "show lldp neighbors detail"),
                (Macs, "show mac address-table"),
                (Arp, "show ip arp vrf all"),
            ],
            Self::Arista => &[
                (Ports, "show interfaces status"),
                (Descriptions, "show interfaces description"),
                (Errors, "show interfaces counters errors"),
                (Neighbours, "show lldp neighbors detail"),
                (Macs, "show mac address-table"),
                (Arp, "show ip arp vrf all"),
            ],
            Self::Comware => &[
                (Ports, "display interface brief"),
                (Errors, "display counters inbound interface"),
                (Errors, "display counters outbound interface"),
                (Groups, "display link-aggregation member-port"),
                (Neighbours, "display lldp neighbor-information verbose"),
                (Macs, "display mac-address"),
                (Arp, "display arp"),
            ],
            Self::Aruba => &[
                (Ports, "show interfaces brief"),
                (Descriptions, "show name"),
                (Errors, "show interfaces"),
                (Neighbours, "show lldp info remote-device"),
                (Macs, "show mac-address"),
                (Arp, "show arp"),
            ],
            Self::ArubaCx => &[
                (Ports, "show interface brief"),
                (Groups, "show lacp interfaces"),
                (Neighbours, "show lldp neighbor-info"),
                (Macs, "show mac-address-table"),
                (Arp, "show arp all-vrfs"),
            ],
            Self::Fortigate => &[
                (Ports, "get system interface physical"),
                (Arp, "get system arp"),
            ],
            Self::Paloalto => &[(Ports, "show interface all"), (Arp, "show arp all")],
        }
    }

    /// The lines that are sent for `scope`, one after the other.
    pub fn reads(self, scope: NetScope) -> Vec<(NetPart, &'static str)> {
        let skipped = match scope {
            NetScope::Ports => NetPart::Arp,
            NetScope::Where => NetPart::Errors,
        };
        self.commands()
            .iter()
            .copied()
            .filter(|(part, _)| *part != skipped)
            .collect()
    }
}

/// A port of a device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    /// As the device writes it.
    pub name: String,
    /// VLAN interface, loopback and the like: nothing can be plugged in.
    pub logical: bool,
    /// Switched on by the administrator; `None` if the device does not say.
    pub enabled: Option<bool>,
    /// Something is connected; `None` if the device does not say.
    pub up: Option<bool>,
    /// The state in the device's own words.
    pub status: String,
    /// Access VLAN, or a word like `trunk`.
    pub vlan: String,
    /// Speed as the device writes it.
    pub speed: String,
    /// What the administrator wrote about it.
    pub description: String,
    /// The bundle this port is a member of.
    pub group: Option<String>,
    /// Counters above zero, by the device's own names.
    pub errors: Vec<(String, u64)>,
    /// Address or zone.
    pub note: String,
}

/// A MAC address and the port it was seen on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MacRow {
    /// Twelve lower-case digits.
    pub mac: String,
    /// VLAN number or name.
    pub vlan: String,
    /// Where it was seen.
    pub port: String,
    /// It belongs to the device itself.
    pub own: bool,
}

/// An IP address and the MAC address behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArpRow {
    /// IPv4 address.
    pub ip: String,
    /// Twelve lower-case digits.
    pub mac: String,
    /// Mostly a VLAN interface.
    pub port: String,
    /// It belongs to the device itself.
    pub own: bool,
}

/// What a neighbour says it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Switch, router or firewall.
    Network,
    /// Wireless access point.
    Ap,
    /// Telephone.
    Phone,
    /// Something else, such as a server.
    Station,
    /// It does not say.
    #[default]
    Unknown,
}

/// A device on the other end of a port, by LLDP or CDP.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Neighbour {
    /// Port of the device that was read.
    pub port: String,
    /// Name of the neighbour.
    pub device: String,
    /// Its chassis, mostly a MAC address (twelve lower-case digits then).
    pub chassis: String,
    /// Its port.
    pub remote_port: String,
    /// Its management address.
    pub address: String,
    /// What it is.
    pub role: Role,
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AnswerState {
    /// Read as a table, perhaps an empty one.
    Read,
    /// The device refused it or has the function switched off.
    Refused,
    /// Cut off, or the device never got the command.
    Cut,
}

/// The answer to one command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// What it shows.
    pub part: NetPart,
    /// The line that was sent.
    pub command: String,
    /// How it ended.
    pub state: AnswerState,
    /// Lines (or blocks) that became a row.
    pub rows: usize,
    /// Lines that were not understood, the first [`UNREAD_MAX`].
    pub unread: Vec<String>,
    /// How many there were.
    pub unread_total: usize,
    /// The beginning of the answer as it came.
    pub raw: String,
}

/// Everything a device said.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeviceTables {
    /// Its ports in its own order.
    pub ports: Vec<Port>,
    /// MAC addresses by port, without group addresses.
    pub macs: Vec<MacRow>,
    /// MAC addresses by IP address.
    pub arp: Vec<ArpRow>,
    /// Devices on the other end.
    pub neighbours: Vec<Neighbour>,
    /// One per command.
    pub answers: Vec<Answer>,
}

/// Lines kept of what was not understood.
pub const UNREAD_MAX: usize = 300;
/// Lines of an answer that are kept as they came.
const RAW_LINES: usize = 200;

/// Read the answers to [`NetKind::reads`]. `texts` has one text per command;
/// a missing one was not reached. `ended`: the last text is complete.
pub fn read_tables(kind: NetKind, scope: NetScope, texts: &[String], ended: bool) -> DeviceTables {
    let mut found = parse::Found::default();
    let mut answers = Vec::new();
    for (at, (part, command)) in kind.reads(scope).into_iter().enumerate() {
        let Some(text) = texts.get(at) else {
            answers.push(Answer {
                part,
                command: command.into(),
                state: AnswerState::Cut,
                rows: 0,
                unread: Vec::new(),
                unread_total: 0,
                raw: String::new(),
            });
            continue;
        };
        let (rows, mut unread) = parse::read(kind, part, command, text, &mut found);
        let state = if !ended && at + 1 == texts.len() {
            AnswerState::Cut
        } else if rows == 0 && parse::is_refusal(text) {
            // Shown as the device's answer, not as lines nobody understood.
            unread.clear();
            AnswerState::Refused
        } else {
            AnswerState::Read
        };
        let unread_total = unread.len();
        unread.truncate(UNREAD_MAX);
        answers.push(Answer {
            part,
            command: command.into(),
            state,
            rows,
            unread,
            unread_total,
            raw: text.lines().take(RAW_LINES).collect::<Vec<_>>().join("\n"),
        });
    }
    let mut tables = found.finish();
    tables.answers = answers;
    tables
}

/// The same port has a short and a long name; everything uses the one of the
/// port list then.
fn same_names(ports: &[Port], names: Vec<&mut String>) {
    let known: HashMap<String, &str> = ports
        .iter()
        .map(|port| (port_key(&port.name), port.name.as_str()))
        .collect();
    for name in names {
        if let Some(known) = known.get(&port_key(name)) {
            if name != known {
                (*known).clone_into(name);
            }
        }
    }
}

#[cfg(test)]
mod tests;
