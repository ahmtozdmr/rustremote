//! The samples were written after the makers' manuals, not taken from devices.
//! Real ones (without secrets) belong here as soon as there are any.

use super::*;

fn sample(kind: NetKind) -> &'static str {
    match kind {
        NetKind::Huawei => include_str!("samples/huawei.txt"),
        NetKind::Juniper => include_str!("samples/juniper.txt"),
        NetKind::Cisco => include_str!("samples/cisco.txt"),
        NetKind::Nexus => include_str!("samples/nexus.txt"),
        NetKind::Arista => include_str!("samples/arista.txt"),
        NetKind::Comware => include_str!("samples/comware.txt"),
        NetKind::Aruba => include_str!("samples/aruba.txt"),
        NetKind::ArubaCx => include_str!("samples/arubacx.txt"),
        NetKind::Fortigate => include_str!("samples/fortigate.txt"),
        NetKind::Paloalto => include_str!("samples/paloalto.txt"),
    }
}

/// The samples of all commands of `scope`.
fn read(kind: NetKind, scope: NetScope) -> DeviceTables {
    // On Windows the files may have been checked out with `\r\n`.
    let all = format!("\n{}", sample(kind).replace("\r\n", "\n"));
    let texts: Vec<String> = kind
        .reads(scope)
        .iter()
        .map(|(_, command)| {
            let from = all
                .split_once(&format!("\n### {command}\n"))
                .unwrap_or_else(|| panic!("no sample of {command}"))
                .1;
            from.split("\n### ").next().unwrap().to_owned()
        })
        .collect();
    read_tables(kind, scope, &texts, true)
}

fn port<'a>(tables: &'a DeviceTables, name: &str) -> &'a Port {
    tables
        .ports
        .iter()
        .find(|port| port.name == name)
        .unwrap_or_else(|| panic!("{name} is not in {:#?}", tables.ports))
}

fn unread(tables: &DeviceTables) -> Vec<&str> {
    let lines = tables.answers.iter().flat_map(|answer| &answer.unread);
    lines.map(String::as_str).collect()
}

#[test]
fn only_reading_commands_of_one_line_are_sent() {
    for kind in NetKind::ALL {
        for scope in [NetScope::Ports, NetScope::Where] {
            for (_, command) in kind.reads(scope) {
                let first = command.split(' ').next().unwrap();
                assert!(["show", "display", "get"].contains(&first), "{command}");
                assert!(!command.contains(['\n', '\r', ';', '>']), "{command}");
            }
        }
    }
}

/// The one computer of all samples is found on its port, and nothing but what
/// is strange on purpose stays unread.
#[test]
fn every_maker_says_where_the_computer_is() {
    for (kind, name, vlan) in [
        (NetKind::Huawei, "GigabitEthernet0/0/4", "10"),
        (NetKind::Cisco, "Gi1/0/1", "10"),
        (NetKind::Nexus, "Peer-Link", "10"),
        (NetKind::Arista, "Et1", "10"),
        (NetKind::Comware, "GE1/0/1", "10"),
        (NetKind::Aruba, "1", "10"),
        (NetKind::ArubaCx, "1/1/1", "10"),
    ] {
        let tables = read(kind, NetScope::Where);
        let row = tables.macs.iter().find(|row| row.mac == "001122334455");
        let row = row.unwrap_or_else(|| panic!("{kind:?} {:#?}", tables.macs));
        assert_eq!(
            (row.port.as_str(), row.vlan.as_str(), row.own),
            (name, vlan, false),
            "{kind:?}"
        );
    }
    for kind in NetKind::ALL {
        for scope in [NetScope::Where, NetScope::Ports] {
            let tables = read(kind, scope);
            let strange: &[&str] = match kind {
                NetKind::Huawei => &["GigabitEthernet0/0/99       strange line of a newer version"],
                NetKind::Cisco => &[
                    "Chassis id: 0011.2233.9999",
                    "Port id: eth0",
                    "System Name: eski-ios",
                    "Enabled Capabilities: S",
                    "Total entries displayed: 2",
                ],
                _ => &[],
            };
            assert_eq!(unread(&tables), strange, "{kind:?}");
            assert!(
                tables
                    .answers
                    .iter()
                    .all(|a| a.state == AnswerState::Read && a.rows > 0),
                "{:#?}",
                tables.answers
            );
        }
    }
}

#[test]
fn every_gateway_knows_the_mac_address() {
    for kind in NetKind::ALL {
        let tables = read(kind, NetScope::Where);
        let ip = if kind == NetKind::Juniper {
            "10.0.10.1"
        } else {
            "10.0.10.17"
        };
        let row = tables.arp.iter().find(|row| row.ip == ip).unwrap();
        let mac = if kind == NetKind::Juniper {
            "00e0fc000001"
        } else {
            "001122334455"
        };
        assert_eq!((row.mac.as_str(), row.own), (mac, false), "{kind:?}");
        assert!(!row.port.is_empty(), "{kind:?}");
        assert!(tables
            .arp
            .iter()
            .all(|row| row.ip != "10.0.10.18" && row.ip != "10.0.10.99"));
    }
    let own = |kind| {
        let tables = read(kind, NetScope::Where);
        tables
            .arp
            .into_iter()
            .find(|row| row.ip == "10.0.10.1")
            .unwrap()
            .own
    };
    assert!(own(NetKind::Huawei) && own(NetKind::Cisco));
}

/// The switch above is the neighbour of all of them, also behind a bundle.
#[test]
fn neighbours_and_bundles() {
    for (kind, name, group, remote, address) in [
        (
            NetKind::Huawei,
            "GigabitEthernet0/0/23",
            "Eth-Trunk1",
            "GigabitEthernet1/0/5",
            "10.0.0.1",
        ),
        (NetKind::Juniper, "ge-0/0/22", "ae0", "to kat2 sw", ""),
        (
            NetKind::Cisco,
            "Te1/1/1",
            "Po1",
            "TwentyFiveGigE1/0/7",
            "10.0.0.1",
        ),
        (NetKind::Arista, "Et49/1", "Po1", "Ethernet6/25", "10.0.0.1"),
        (
            NetKind::Comware,
            "GE1/0/23",
            "BAGG1",
            "Ten-GigabitEthernet1/0/25",
            "10.0.0.1",
        ),
        (NetKind::Aruba, "25", "Trk1", "Gi1/0/9", ""),
        (NetKind::ArubaCx, "1/1/49", "lag1", "1/1/7", ""),
    ] {
        let tables = read(kind, NetScope::Ports);
        let all: Vec<_> = tables
            .neighbours
            .iter()
            .filter(|n| n.device.starts_with("sw-omurga"))
            .collect();
        let [one] = all.as_slice() else {
            panic!("{kind:?} {all:#?}")
        };
        assert_eq!(
            (
                one.port.as_str(),
                one.remote_port.as_str(),
                one.address.as_str(),
                one.chassis.as_str()
            ),
            (name, remote, address, "00e0fc000001"),
            "{kind:?}"
        );
        assert_eq!(
            port(&tables, name).group.as_deref(),
            Some(group),
            "{kind:?}"
        );
        // The MAC table names the bundle the same way.
        assert!(
            tables.macs.iter().any(|row| row.port == group),
            "{kind:?} {:#?}",
            tables.macs
        );
    }
    let role = |kind, device: &str| {
        let tables = read(kind, NetScope::Ports);
        tables
            .neighbours
            .iter()
            .find(|n| n.device == device)
            .unwrap()
            .role
    };
    assert_eq!(role(NetKind::Huawei, "sw-omurga"), Role::Network);
    assert_eq!(role(NetKind::Huawei, "SIP-T46S"), Role::Phone);
    assert_eq!(role(NetKind::Cisco, "ap-kat3"), Role::Ap);
    assert_eq!(role(NetKind::Nexus, "n9k-2"), Role::Network);
    let nexus = read(NetKind::Nexus, NetScope::Ports);
    assert_eq!(nexus.neighbours[1].port, "Eth1/1");
    let juniper = read(NetKind::Juniper, NetScope::Ports);
    assert_eq!(
        (
            juniper.neighbours[1].device.as_str(),
            juniper.neighbours[1].remote_port.as_str()
        ),
        ("NPI112233", "")
    );
}

#[test]
fn ports_with_state_description_and_errors() {
    use NetKind::*;
    type Row = (
        NetKind,
        &'static str,
        Option<bool>,
        Option<bool>,
        &'static str,
        &'static str,
        &'static str,
    );
    let rows: &[Row] = &[
        (
            Huawei,
            "GigabitEthernet0/0/1",
            Some(true),
            Some(true),
            "up",
            "",
            "kat 1  oda 12",
        ),
        (
            Huawei,
            "GigabitEthernet0/0/2",
            Some(true),
            Some(false),
            "down",
            "",
            "",
        ),
        (
            Huawei,
            "GigabitEthernet0/0/3",
            Some(false),
            Some(false),
            "*down",
            "",
            "iptal",
        ),
        (
            Juniper,
            "ge-0/0/0",
            Some(true),
            Some(true),
            "up",
            "",
            "kat 2 yazici",
        ),
        (
            Juniper,
            "ge-0/0/1",
            Some(true),
            Some(false),
            "up / down",
            "",
            "",
        ),
        (
            Juniper,
            "ge-0/0/2",
            Some(false),
            Some(false),
            "down",
            "",
            "",
        ),
        (
            Juniper,
            "ge-0/0/22",
            Some(true),
            Some(true),
            "up",
            "",
            "omurga  2",
        ),
        (
            Cisco,
            "Gi1/0/1",
            Some(true),
            Some(true),
            "connected",
            "10",
            "kat 3 toplanti odasi sol priz",
        ),
        (
            Cisco,
            "Gi1/0/3",
            Some(false),
            Some(false),
            "disabled",
            "1",
            "bos",
        ),
        (
            Cisco,
            "Gi1/0/4",
            Some(true),
            Some(false),
            "err-disabled",
            "10",
            "",
        ),
        (
            Cisco,
            "Te1/1/2",
            Some(true),
            Some(true),
            "connected",
            "trunk",
            "",
        ),
        (
            Nexus,
            "Eth1/1",
            Some(true),
            Some(true),
            "connected",
            "10",
            "sunucu 1 uzun aciklama",
        ),
        (
            Nexus,
            "Eth1/2",
            Some(true),
            Some(false),
            "xcvrAbsen",
            "1",
            "",
        ),
        (
            Nexus,
            "Po10",
            Some(true),
            Some(true),
            "connected",
            "trunk",
            "vpc peer link",
        ),
        (
            Arista,
            "Et1",
            Some(true),
            Some(true),
            "connected",
            "10",
            "kat 5 sag",
        ),
        (
            Arista,
            "Et49/1",
            Some(true),
            Some(true),
            "connected",
            "",
            "omurga",
        ),
        (
            Comware,
            "GE1/0/1",
            Some(true),
            Some(true),
            "UP",
            "10",
            "kat 4 oda 2",
        ),
        (Comware, "GE1/0/2", Some(false), Some(false), "ADM", "1", ""),
        (
            Comware,
            "BAGG1",
            Some(true),
            Some(true),
            "UP",
            "trunk 1",
            "omurga",
        ),
        (Aruba, "1", Some(true), Some(true), "Up", "", "kat 6 yazici"),
        (Aruba, "2", Some(false), Some(false), "Down", "", ""),
        (
            ArubaCx,
            "1/1/1",
            Some(true),
            Some(true),
            "up",
            "10",
            "kat 7",
        ),
        (
            ArubaCx,
            "1/1/2",
            Some(true),
            Some(false),
            "down Waiting for link",
            "1",
            "",
        ),
        (
            ArubaCx,
            "1/1/49",
            Some(true),
            Some(true),
            "up",
            "trunk 1",
            "",
        ),
        (Fortigate, "port1", None, Some(true), "up", "", ""),
        (
            Paloalto,
            "ethernet1/2",
            None,
            Some(false),
            "down(autoneg)",
            "",
            "",
        ),
    ];
    for (kind, name, enabled, up, status, vlan, description) in rows {
        let tables = read(*kind, NetScope::Ports);
        let port = port(&tables, name);
        assert_eq!(
            (
                port.enabled,
                port.up,
                port.status.as_str(),
                port.vlan.as_str(),
                port.description.as_str(),
                port.logical
            ),
            (*enabled, *up, *status, *vlan, *description, false),
            "{kind:?} {name}"
        );
    }
    for (kind, name, errors) in [
        (
            Huawei,
            "GigabitEthernet0/0/4",
            &[("inErrors", 1532), ("outErrors", 2)][..],
        ),
        (Huawei, "GigabitEthernet0/0/1", &[]),
        (
            Juniper,
            "ge-0/0/0",
            &[("in Errors", 12), ("in Framing errors", 12)],
        ),
        (
            Cisco,
            "Gi1/0/1",
            &[("FCS-Err", 31), ("Rcv-Err", 31), ("Late-Col", 4)],
        ),
        (Cisco, "Gi1/0/2", &[]),
        (Nexus, "Eth1/1", &[("FCS-Err", 7), ("Rcv-Err", 7)]),
        (Arista, "Et1", &[("Symbol", 3), ("Rx", 3)]),
        (Comware, "GE1/0/1", &[("in Err(pkts)", 5)]),
        (Aruba, "1", &[("Errors Rx", 14)]),
    ] {
        let tables = read(kind, NetScope::Ports);
        let found: Vec<(&str, u64)> = port(&tables, name)
            .errors
            .iter()
            .map(|(n, c)| (n.as_str(), *c))
            .collect();
        assert_eq!(found, errors, "{kind:?} {name}");
    }
    let speed = |kind, name| port(&read(kind, NetScope::Ports), name).speed.clone();
    assert_eq!(speed(Cisco, "Gi1/0/1"), "a-1000 a-full");
    assert_eq!(speed(Juniper, "ge-0/0/0"), "1000mbps");
    assert_eq!(
        port(&read(Paloalto, NetScope::Ports), "ethernet1/1").note,
        "trust · 10.0.98.1/24"
    );
    assert!(port(&read(Juniper, NetScope::Ports), "irb.10").logical);
}

#[test]
fn a_refusal_and_a_cut_answer_are_no_empty_tables() {
    let texts: Vec<String> = [
        "\nPort      Name               Status       Vlan       Duplex  Speed Type\nGi0/1                        connected    1          a-full  a-100 10/100BaseTX\nGi0/2     a name that runs into the statusconnected 1 a-full a-100 x",
        "                 ^\n% Invalid input detected at '^' marker.\n",
        "",
        "% CDP is not enabled",
        "Vlan    Mac Address       Type        Ports\n  10    0011.2233.4455    DYNAMIC     Gi0/1",
    ]
    .map(str::to_owned)
    .to_vec();
    let tables = read_tables(NetKind::Cisco, NetScope::Where, &texts, false);
    let states: Vec<AnswerState> = tables.answers.iter().map(|a| a.state).collect();
    use AnswerState::{Cut, Read, Refused};
    assert_eq!(states, [Read, Refused, Read, Refused, Cut, Cut, Cut]);
    // Not guessed, but shown.
    assert_eq!(
        unread(&tables)[0],
        "Gi0/2     a name that runs into the statusconnected 1 a-full a-100 x"
    );
    assert_eq!(tables.ports.len(), 1);
    assert!(tables.answers[1].raw.contains("% Invalid input"));
}

#[test]
fn too_many_unread_lines_are_counted() {
    let text = "what is this\n".repeat(UNREAD_MAX + 5);
    let tables = read_tables(NetKind::Huawei, NetScope::Where, &[text], true);
    let answer = &tables.answers[0];
    assert_eq!(
        (answer.unread.len(), answer.unread_total),
        (UNREAD_MAX, UNREAD_MAX + 5)
    );
}
