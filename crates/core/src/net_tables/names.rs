//! Names of ports and MAC addresses, which every maker writes in its own way.

/// Short name of each kind of port, and how it is written.
const CLASSES: &[(&str, &[&str])] = &[
    ("fe", &["fastethernet", "fa", "fe-"]),
    ("ge", &["gigabitethernet", "gige", "gig", "gi", "ge", "ge-"]),
    (
        "2.5ge",
        &["twogigabitethernet", "tw", "2.5ge", "mge", "mge-"],
    ),
    ("5ge", &["fivegigabitethernet", "fi", "5ge"]),
    (
        "10ge",
        &[
            "ten-gigabitethernet",
            "tengigabitethernet",
            "xgigabitethernet",
            "xge",
            "ten",
            "te",
            "10ge",
            "xe-",
        ],
    ),
    (
        "25ge",
        &["twentyfivegige", "twentyfivegigabitethernet", "twe", "25ge"],
    ),
    (
        "40ge",
        &[
            "fortygigabitethernet",
            "fortygige",
            "fgige",
            "fge",
            "fo",
            "40ge",
        ],
    ),
    ("50ge", &["fiftygige", "50ge"]),
    (
        "100ge",
        &[
            "hundredgige",
            "hundredgigabitethernet",
            "hge",
            "hu",
            "100ge",
        ],
    ),
    ("400ge", &["fourhundredgige", "400ge"]),
    ("ethernet", &["ethernet", "eth", "et", "et-"]),
    (
        "bundle",
        &[
            "port-channel",
            "po",
            "eth-trunk",
            "bridge-aggregation",
            "bagg",
            "ae",
            "lag",
            "trk",
        ],
    ),
    ("port", &["port", "a", "b", "c", "d", "e", "f"]),
];

/// Interfaces nothing can be plugged into.
const LOGICAL: &[&str] = &[
    "vlanif",
    "vlan-interface",
    "vlan",
    "vl",
    "irb",
    "loopback",
    "inloopback",
    "lo",
    "null",
    "nve",
    "vxlan",
    "vx",
    "tunnel",
    "tu",
    "vtep",
    "virtual-template",
    "register-tunnel",
    // Internal ones of Junos.
    "bme",
    "cbp",
    "demux",
    "dsc",
    "esi",
    "gre",
    "gr-",
    "ip-",
    "ipip",
    "jsrv",
    "lc-",
    "lsi",
    "lt-",
    "mtun",
    "pfe-",
    "pfh-",
    "pimd",
    "pime",
    "pip",
    "pp",
    "ppd",
    "ppe",
    "rbeb",
    "sp-",
    "st",
    "tap",
    "vt-",
    "vtep",
    "vcp-",
    "fti",
    "ud-",
    "mt-",
];

/// Ports for the management of the device only.
const MANAGEMENT: &[&str] = &[
    "meth",
    "mgmt",
    "ma",
    "management",
    "me",
    "vme",
    "em",
    "fxp",
    "m-gigabitethernet",
    "oobm",
    "ha",
    "modem",
    "npu",
    "sit",
    "async",
    "cellular",
    "cellular-",
];

/// `ge-0/0/1.0` as `ge-` and `0/0/1.0`; the prefix of `10GE1/0/1` is `10ge`.
fn split(name: &str) -> (String, &str) {
    let digits = name.len() - name.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let after = &name[digits..];
    let speed =
        digits > 0 && (after.to_ascii_lowercase().starts_with("ge") || after.starts_with(".5GE"));
    let from = if speed {
        after.find(['e', 'E']).map_or(0, |at| digits + at + 1)
    } else if digits > 0 {
        0
    } else {
        name.find(|c: char| c.is_ascii_digit())
            .unwrap_or(name.len())
    };
    // `irb.10` and `vlan.10`: the dot belongs to neither.
    let prefix = name[..from].trim_end_matches('.').to_ascii_lowercase();
    (prefix, &name[from..])
}

/// Units of a Junos port are not told apart: nobody plugs into a unit.
fn without_unit<'a>(prefix: &str, rest: &'a str) -> &'a str {
    let junos = prefix.ends_with('-') || prefix == "ae";
    match rest.split_once('.') {
        Some((port, _)) if junos => port,
        _ => rest,
    }
}

/// The same for every way to write the port: `Gi1/0/1` and `GigabitEthernet1/0/1`.
/// Only good for comparing ports of one device.
pub fn port_key(name: &str) -> String {
    let name = name.trim();
    let (prefix, rest) = split(name);
    let rest = without_unit(&prefix, rest).trim_start();
    let class = CLASSES
        .iter()
        .find(|(_, words)| words.contains(&prefix.trim_end()))
        .map_or(prefix.trim_end(), |(class, _)| class);
    format!("{class}{}", rest.to_ascii_lowercase())
}

/// Digits and what stands between them: `1/0/24`, `0/0/1.0`, `1/1:2`.
fn is_number(rest: &str) -> bool {
    rest.starts_with(|c: char| c.is_ascii_digit())
        && rest.ends_with(|c: char| c.is_ascii_digit())
        && rest
            .chars()
            .all(|c| c.is_ascii_digit() || "/.:-".contains(c))
}

/// Whether the word is the name of a port or interface. A bare number is not:
/// only the column says that it is one.
pub(super) fn is_port(word: &str) -> bool {
    let (prefix, rest) = split(word);
    if prefix.is_empty() {
        return rest.contains('/') && is_number(rest);
    }
    let known = |list: &[&str]| list.contains(&prefix.as_str());
    let class = CLASSES.iter().any(|(_, words)| known(words));
    (class && is_number(rest))
        || ((known(LOGICAL) || known(MANAGEMENT))
            && (is_number(rest) || (rest.is_empty() && prefix != "vlan")))
}

/// Whether nothing can be plugged into the port.
pub(super) fn is_logical(name: &str) -> bool {
    let (prefix, rest) = split(name);
    // The unit of a Junos port is no port of its own.
    let unit = without_unit(&prefix, rest) != rest;
    unit || LOGICAL.contains(&prefix.as_str())
}

/// Twelve lower-case digits from any way to write a MAC address.
pub fn parse_mac(word: &str) -> Option<String> {
    let groups: Vec<&str> = word.split([':', '-', '.']).collect();
    let size = match groups.len() {
        1 | 6 => 12 / groups.len(),
        // `aabb.ccdd.eeff` and `aabbcc-ddeeff`.
        3 => 4,
        2 => 6,
        _ => return None,
    };
    let fits = |group: &&str| {
        // Some leave out a zero in front: `0:4:f2:aa:bb:cc`.
        let short = size == 2 && group.len() == 1;
        (group.len() == size || short) && group.chars().all(|c| c.is_ascii_hexdigit())
    };
    if !groups.iter().all(fits) {
        return None;
    }
    let mac: String = groups
        .iter()
        .map(|group| format!("{group:0>size$}"))
        .collect();
    Some(mac.to_ascii_lowercase())
}

/// Multicast and broadcast belong to nobody.
pub(super) fn is_group_mac(mac: &str) -> bool {
    u8::from_str_radix(&mac[..2], 16).is_ok_and(|first| first & 1 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_port_has_one_key() {
        for names in [
            &["GigabitEthernet1/0/1", "Gi1/0/1", "GE1/0/1", "gi1/0/1"][..],
            &["XGigabitEthernet0/0/1", "XGE0/0/1", "10GE0/0/1"],
            &["Ten-GigabitEthernet1/0/1", "XGE1/0/1", "Te1/0/1"],
            &["Port-channel1", "Po1", "port-channel1"],
            &["Bridge-Aggregation12", "BAGG12"],
            &["Ethernet1/1", "Eth1/1"],
            &["ge-0/0/1", "ge-0/0/1.0"],
            &["TwentyFiveGigE1/0/1", "Twe1/0/1"],
            &["GigabitEthernet 0/1", "Gi0/1"],
        ] {
            for name in names {
                assert_eq!(port_key(name), port_key(names[0]), "{name}");
            }
        }
        for (a, b) in [
            ("Gi1/0/1", "Gi1/0/11"),
            ("Gi1/0/1", "Te1/0/1"),
            ("Vlan1", "Vlan10"),
            ("irb.10", "irb.20"),
            ("Gi0/0.10", "Gi0/0.20"),
            ("1", "11"),
        ] {
            assert_ne!(port_key(a), port_key(b));
        }
    }

    #[test]
    fn ports_are_told_from_other_words() {
        for name in [
            "GE0/0/1",
            "10GE1/0/1",
            "Eth-Trunk1",
            "Vlanif10",
            "xe-0/1/0.0",
            "ae0",
            "irb.10",
            "Eth1/49/1",
            "Po10",
            "1/1/24",
            "BAGG1",
            "port3",
            "ethernet1/1",
            "MEth0/0/1",
            "mgmt0",
        ] {
            assert!(is_port(name), "{name}");
        }
        for word in [
            "10",
            "dynamic",
            "DYNAMIC",
            "CPU",
            "Router",
            "aabb.ccdd.eeff",
            "10.0.0.1",
            "a-full",
            "D-0",
            "-",
            "Learned",
            "1000",
            "00:11:22:33:44:55",
            "default",
        ] {
            assert!(!is_port(word), "{word}");
        }
        assert!(is_logical("Vlanif10") && is_logical("irb.10") && is_logical("ge-0/0/1.0"));
        assert!(!is_logical("ge-0/0/1") && !is_logical("Po1") && !is_logical("mgmt0"));
    }

    #[test]
    fn mac_addresses_are_read_in_every_writing() {
        for text in [
            "00:1a:2B:3c:4d:5e",
            "001a.2b3c.4d5e",
            "001a-2b3c-4d5e",
            "00-1A-2B-3C-4D-5E",
            "001a2b-3c4d5e",
            "001a2b3c4d5e",
            "0:1a:2b:3c:4d:5e",
        ] {
            assert_eq!(parse_mac(text).as_deref(), Some("001a2b3c4d5e"), "{text}");
        }
        for text in [
            "",
            "10.0.0.1",
            "001a.2b3c",
            "00:1a:2b",
            "gg1a.2b3c.4d5e",
            "2026-12-24",
        ] {
            assert_eq!(parse_mac(text), None, "{text}");
        }
        assert!(is_group_mac("0100ccccccc") && is_group_mac("ffffffffffff"));
        assert!(!is_group_mac("001a2b3c4d5e"));
    }
}
