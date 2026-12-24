//! Model, serial number, software and uptime of a switch or firewall, from
//! what it says about itself. What is not found stays empty and is never guessed.

use serde::Serialize;

use crate::device_config::ConfigKind;

/// The commands that are sent, one after the other. They only read.
pub fn inventory_commands(kind: ConfigKind) -> &'static [&'static str] {
    match kind {
        // Which of the two tells the serial number depends on the model.
        ConfigKind::Huawei => &[
            "display version",
            "display esn",
            "display device manufacture-info",
            "display patch-information",
        ],
        ConfigKind::Juniper => &[
            "show version | no-more",
            "show chassis hardware | no-more",
            "show system uptime | no-more",
        ],
        ConfigKind::Cisco => &["show version", "show inventory"],
        ConfigKind::Fortigate => &[
            "get system status",
            "get system performance status",
            "get system ha status",
        ],
        ConfigKind::Paloalto => &["show system info"],
    }
}

/// One box: a stack or a cluster has several.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Unit {
    /// Its place or role, if there is more than one: `1`, `Secondary`.
    pub name: Option<String>,
    /// Model, as the device writes it.
    pub model: Option<String>,
    /// Serial number.
    pub serial: Option<String>,
}

/// What a device says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Inventory {
    /// Its own name for itself.
    pub hostname: Option<String>,
    /// Software version.
    pub version: Option<String>,
    /// Patch on top of it (Huawei).
    pub patch: Option<String>,
    /// Seconds since it was started.
    pub uptime: Option<u64>,
    /// The boxes it is made of.
    pub units: Vec<Unit>,
}

/// Seconds in `1 year, 2 weeks, 3 days`, `120 day(s)`, `10w2d 03:04`, `3:04:05`.
fn seconds(text: &str) -> Option<u64> {
    const DAY: u64 = 86_400;
    let unit = |word: &str| {
        [
            ("year", 365 * DAY),
            ("week", 7 * DAY),
            ("day", DAY),
            ("hour", 3_600),
            ("min", 60),
            ("sec", 1),
        ]
        .iter()
        .find(|(name, _)| word.starts_with(name))
        .map(|(_, secs)| *secs)
    };
    let mut sum = None;
    let mut add = |n: u64, secs: u64| {
        sum = Some(sum.unwrap_or(0_u64).saturating_add(n.saturating_mul(secs)));
    };
    let mut number = None;
    for word in text
        .split(|c: char| c.is_whitespace() || ",()".contains(c))
        .filter(|word| !word.is_empty())
    {
        if let Ok(n) = word.parse::<u64>() {
            number = Some(n);
            continue;
        }
        if let (Some(n), Some(secs)) = (number.take(), unit(&word.to_lowercase())) {
            add(n, secs);
            continue;
        }
        let clock: Option<Vec<u64>> = word.split(':').map(|part| part.parse().ok()).collect();
        match clock.as_deref() {
            Some([h, m]) => add(h.saturating_mul(60).saturating_add(*m), 60),
            Some([h, m, s]) => {
                add(h.saturating_mul(60).saturating_add(*m), 60);
                add(*s, 1);
            }
            _ => {
                // `10w2d`.
                let mut digits = String::new();
                let mut parts = Vec::new();
                for c in word.chars() {
                    let secs = match c {
                        '0'..='9' => {
                            digits.push(c);
                            continue;
                        }
                        'y' => 365 * DAY,
                        'w' => 7 * DAY,
                        'd' => DAY,
                        'h' => 3_600,
                        'm' => 60,
                        _ => {
                            parts.clear();
                            break;
                        }
                    };
                    match digits.parse::<u64>() {
                        Ok(n) => parts.push((n, secs)),
                        Err(_) => {
                            parts.clear();
                            break;
                        }
                    }
                    digits.clear();
                }
                for (n, secs) in parts {
                    add(n, secs);
                }
            }
        }
    }
    sum
}

fn filled(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches(',').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The value of the first line `name: value`, whatever the case of the name.
fn value(lines: &[&str], name: &str) -> Option<String> {
    lines.iter().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| filled(value))?
    })
}

/// A serial number: long enough, letters and digits.
fn is_serial(word: &str) -> bool {
    word.len() >= 8
        && word.chars().all(|c| c.is_ascii_alphanumeric())
        && word.chars().any(|c| c.is_ascii_digit())
}

fn add_unit(units: &mut Vec<Unit>, unit: Unit) {
    let known = unit.serial.is_some() && units.iter().any(|u| u.serial == unit.serial);
    if !known && (unit.model.is_some() || unit.serial.is_some()) {
        units.push(unit);
    }
}

fn huawei(lines: &[&str]) -> Inventory {
    let mut out = Inventory {
        patch: value(lines, "Patch Package Version"),
        ..Inventory::default()
    };
    let mut model = None;
    let mut serials: Vec<(Option<String>, String)> = Vec::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let Some((device, uptime)) = line.split_once(" uptime is ") {
            // `HUAWEI S5720-28X-SI-AC Routing Switch uptime is 10 weeks, 2 days`.
            if model.is_none() && !device.contains(':') {
                model = device.split_whitespace().nth(1).map(str::to_owned);
                out.uptime = seconds(uptime);
            }
        } else if line.contains("software, Version") && out.version.is_none() {
            // `VRP (R) software, Version 5.170 (S5720 V200R011C10SPC600)`.
            let release = line
                .rsplit(['(', ')', ' '])
                .find(|word| word.starts_with('V') && word[1..].starts_with(char::is_numeric));
            out.version = release.map(str::to_owned);
        } else if line.to_uppercase().contains("ESN") {
            // `ESN of slot 0: 2102350000000000`.
            let Some((name, serial)) = line.rsplit_once(':') else {
                continue;
            };
            if is_serial(serial.trim()) {
                let slot = name.to_lowercase();
                let slot = slot.split("slot").nth(1).and_then(filled);
                serials.push((slot, serial.trim().to_owned()));
            }
        } else if let [slot, _, serial, date] = words.as_slice() {
            // `0     -     2102350000000000    2019-07-07`.
            if slot.parse::<u32>().is_ok() && is_serial(serial) && date.matches('-').count() == 2 {
                serials.push((Some((*slot).to_owned()), (*serial).to_owned()));
            }
        }
    }
    for (name, serial) in serials {
        let unit = Unit {
            name,
            model: model.clone(),
            serial: Some(serial),
        };
        add_unit(&mut out.units, unit);
    }
    if out.units.is_empty() {
        let unit = Unit {
            model,
            ..Unit::default()
        };
        add_unit(&mut out.units, unit);
    }
    out
}

fn juniper(lines: &[&str]) -> Inventory {
    let bracket = || {
        lines
            .iter()
            .filter(|line| line.to_uppercase().starts_with("JUNOS"))
            .find_map(|line| filled(line.split_once('[')?.1.split(']').next()?))
    };
    let mut out = Inventory {
        hostname: value(lines, "Hostname"),
        version: value(lines, "Junos").or_else(bracket),
        // `System booted: 2024-01-10 10:00:00 UTC (10w2d 03:04 ago)`.
        uptime: lines
            .iter()
            .find(|line| line.starts_with("System booted"))
            .and_then(|line| seconds(line.rsplit_once('(')?.1)),
        ..Inventory::default()
    };
    let model = value(lines, "Model");
    let mut chassis = None;
    let mut members = Vec::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["Chassis", serial, name @ ..] if is_serial(serial) && chassis.is_none() => {
                chassis = Some(((*serial).to_owned(), name.join(" ")));
            }
            // Revision, part number, serial number, description.
            ["FPC", place, "REV", _, _, serial, name @ ..]
            | ["FPC", place, _, serial, name @ ..]
                if is_serial(serial) =>
            {
                members.push(Unit {
                    name: Some((*place).to_owned()),
                    model: filled(&name.join(" ")),
                    serial: Some((*serial).to_owned()),
                });
            }
            _ => {}
        }
    }
    match chassis {
        Some((serial, name)) if name != "Virtual Chassis" => add_unit(
            &mut out.units,
            Unit {
                name: None,
                model: filled(&name).or(model),
                serial: Some(serial),
            },
        ),
        _ => {
            for member in members {
                add_unit(&mut out.units, member);
            }
            if out.units.is_empty() {
                let unit = Unit {
                    model,
                    ..Unit::default()
                };
                add_unit(&mut out.units, unit);
            }
        }
    }
    out
}

fn cisco(lines: &[&str]) -> Inventory {
    let mut out = Inventory {
        hostname: value(lines, "Device name"),
        ..Inventory::default()
    };
    // `PID: WS-C2960X-48TS-L , VID: V02 , SN: FOC1234A0AB`.
    let field = |line: &str, name: &str| -> Option<String> {
        let rest = line.split_once(name)?.1;
        filled(rest.split(',').next()?)
    };
    let mut all = Vec::new();
    let mut place = String::new();
    for line in lines {
        let version = line
            .split_once(", Version ")
            .or_else(|| line.split_once("NXOS: version "))
            .or_else(|| line.split_once("system:    version "))
            .or_else(|| line.split_once("Appliance Software Version "));
        if let (Some((_, rest)), None) = (version, &out.version) {
            out.version = rest.split([',', ' ']).next().and_then(filled);
        }
        if out.uptime.is_none() {
            // `SW1 uptime is 1 year, 2 weeks`, `Kernel uptime is 120 day(s)`,
            // `asa1 up 12 days 3 hours`.
            if let Some((name, uptime)) = line.split_once(" uptime is ") {
                if name != "Kernel" && out.hostname.is_none() {
                    out.hostname = filled(name);
                }
                out.uptime = seconds(uptime);
            } else if let [name, "up", rest @ ..] =
                line.split_whitespace().collect::<Vec<_>>().as_slice()
            {
                let uptime = seconds(&rest.join(" "));
                if uptime.is_some() {
                    out.uptime = uptime;
                    out.hostname = out.hostname.or_else(|| filled(name));
                }
            }
        }
        if let Some(name) = field(line, "NAME: ") {
            place = name.trim_matches('"').to_owned();
        } else if line.starts_with("PID:") {
            let unit = Unit {
                name: Some(place.clone()),
                model: field(line, "PID:"),
                serial: field(line, "SN:"),
            };
            all.push(unit);
        }
    }
    // Members of a stack are called `1` or `Switch 1`; power supplies and optics
    // are listed as well and are no devices.
    let box_name = |name: &str| {
        let name = name.to_lowercase();
        let rest = name.strip_prefix("switch").unwrap_or(&name).trim();
        name.starts_with("chassis")
            || (!rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
    };
    let mut boxes: Vec<Unit> = all
        .iter()
        .filter(|unit| unit.name.as_deref().is_some_and(box_name))
        .cloned()
        .collect();
    if boxes.is_empty() {
        boxes.extend(all.into_iter().next());
    }
    for unit in boxes {
        add_unit(&mut out.units, unit);
    }
    if out.units.is_empty() {
        let serial = [
            "System serial number",
            "Serial Number",
            "Processor Board ID",
        ]
        .iter()
        .find_map(|name| value(lines, name))
        .or_else(|| {
            let line = lines.iter().find(|line| {
                line.to_lowercase()
                    .trim_start()
                    .starts_with("processor board id")
            })?;
            line.split_whitespace().nth(3).map(str::to_owned)
        });
        let model = value(lines, "Model number").or_else(|| {
            let hardware = value(lines, "Hardware")?;
            filled(hardware.split(',').next()?)
        });
        let unit = Unit {
            name: None,
            model,
            serial,
        };
        add_unit(&mut out.units, unit);
    }
    if let [unit] = out.units.as_mut_slice() {
        unit.name = None;
    }
    out
}

fn fortigate(lines: &[&str]) -> Inventory {
    // `FortiGate-100F v7.2.5,build1517,230608 (GA.F)`.
    let line = value(lines, "Version").unwrap_or_default();
    let mut words = line.split_whitespace();
    let model = words.next().map(str::to_owned);
    let version = words
        .next()
        .and_then(|word| filled(word.split(',').next()?.trim_start_matches('v')));
    let mut out = Inventory {
        hostname: value(lines, "Hostname"),
        version,
        patch: None,
        uptime: value(lines, "Uptime").as_deref().and_then(seconds),
        units: Vec::new(),
    };
    let unit = Unit {
        name: None,
        model: model.clone(),
        serial: value(lines, "Serial-Number"),
    };
    add_unit(&mut out.units, unit);
    // The other members of the cluster are of the same model.
    for line in lines {
        let role = ["Primary", "Secondary", "Master", "Slave"]
            .into_iter()
            .find(|role| line.starts_with(role));
        let serial = line
            .split(|c: char| !c.is_ascii_alphanumeric())
            .find(|word| word.len() == 16 && word.starts_with('F') && is_serial(word));
        let (Some(role), Some(serial)) = (role, serial) else {
            continue;
        };
        match out
            .units
            .iter_mut()
            .find(|unit| unit.serial.as_deref() == Some(serial))
        {
            Some(unit) => unit.name = Some(role.to_owned()),
            None => out.units.push(Unit {
                name: Some(role.to_owned()),
                model: model.clone(),
                serial: Some(serial.to_owned()),
            }),
        }
    }
    out
}

fn paloalto(lines: &[&str]) -> Inventory {
    let mut out = Inventory {
        hostname: value(lines, "hostname"),
        version: value(lines, "sw-version"),
        patch: None,
        uptime: value(lines, "uptime").as_deref().and_then(seconds),
        units: Vec::new(),
    };
    let unit = Unit {
        name: None,
        model: value(lines, "model"),
        serial: value(lines, "serial"),
    };
    add_unit(&mut out.units, unit);
    out
}

/// Read what the device has written after [`inventory_commands`], all together.
pub fn read_inventory(kind: ConfigKind, output: &str) -> Inventory {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    match kind {
        ConfigKind::Huawei => huawei(&lines),
        ConfigKind::Juniper => juniper(&lines),
        ConfigKind::Cisco => cisco(&lines),
        ConfigKind::Fortigate => fortigate(&lines),
        ConfigKind::Paloalto => paloalto(&lines),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConfigKind::{Cisco, Fortigate, Huawei, Juniper, Paloalto};

    const HOUR: u64 = 3_600;
    const DAY: u64 = 24 * HOUR;

    /// Name, version, uptime, then `place model serial` of every box.
    fn read(kind: ConfigKind, output: &str) -> (String, String, Option<u64>, Vec<String>) {
        let found = read_inventory(kind, output);
        let or = |text: &Option<String>| text.clone().unwrap_or("-".into());
        let units = found
            .units
            .iter()
            .map(|u| format!("{} {} {}", or(&u.name), or(&u.model), or(&u.serial)))
            .collect();
        (or(&found.hostname), or(&found.version), found.uptime, units)
    }

    #[test]
    fn only_reading_commands_are_sent() {
        for kind in [Huawei, Juniper, Cisco, Fortigate, Paloalto] {
            for command in inventory_commands(kind) {
                let first = command.split(' ').next().unwrap();
                assert!(["display", "show", "get"].contains(&first), "{command}");
                assert!(!command.contains(['\n', '\r', ';']), "{command}");
            }
        }
    }

    #[test]
    fn uptimes_are_written_in_many_ways() {
        for (text, secs) in [
            (
                "1 year, 2 weeks, 3 days, 4 hours, 5 minutes",
                (365 + 14 + 3) * DAY + 4 * HOUR + 300,
            ),
            (
                "120 day(s), 3 hour(s), 4 minute(s), 5 second(s)",
                120 * DAY + 3 * HOUR + 245,
            ),
            ("10w2d 03:04 ago)", 72 * DAY + 3 * HOUR + 240),
            ("10 days, 3:04:05", 10 * DAY + 3 * HOUR + 245),
            ("03:04 ago)", 3 * HOUR + 240),
        ] {
            assert_eq!(seconds(text), Some(secs), "{text}");
        }
        assert_eq!(seconds("a long time"), None);
        assert_eq!(seconds("99999999999999999999 days"), None);
    }

    #[test]
    fn a_huawei_stack() {
        let text = "Huawei Versatile Routing Platform Software\nVRP (R) software, Version 5.170 (S5720 V200R011C10SPC600)\nCopyright (C) 2000-2018 HUAWEI TECH Co., Ltd.\nHUAWEI S5720-28X-SI-AC Routing Switch uptime is 10 weeks, 2 days, 3 hours, 12 minutes\n\nES5D2T28S002 0(Master)  : uptime is 10 weeks, 2 days, 3 hours, 11 minutes\n               ^\nError: Unrecognized command found at '^' position.\nSlot  Sub  Serial-number          Manu-date\n- - - - - - - - - - - - - - - - - - - - - -\n0     -    2102350ORNEK0001       2018-07-07\n1     -    2102350ORNEK0002       2018-07-08\nPatch Package Name   :flash:/s5720.pat\nPatch Package Version:V200R011SPH013";
        assert_eq!(
            read(Huawei, text),
            (
                "-".into(),
                "V200R011C10SPC600".into(),
                Some(72 * DAY + 3 * HOUR + 12 * 60),
                vec![
                    "0 S5720-28X-SI-AC 2102350ORNEK0001".into(),
                    "1 S5720-28X-SI-AC 2102350ORNEK0002".into(),
                ]
            )
        );
        let found = read_inventory(Huawei, text);
        assert_eq!(found.patch.as_deref(), Some("V200R011SPH013"));
        // The same box from both commands is one box.
        let both = "HUAWEI CE6857-48S6CQ-EI uptime is 5 days\nESN of slot 1: 2102350ORNEK0003\n1     -    2102350ORNEK0003       2018-07-07";
        assert_eq!(
            read(Huawei, both).3,
            ["1 CE6857-48S6CQ-EI 2102350ORNEK0003"]
        );
        let none = "HUAWEI S2700 Routing Switch uptime is 5 days";
        assert_eq!(read(Huawei, none).3, ["- S2700 -"]);
    }

    #[test]
    fn a_juniper_alone_and_as_a_virtual_chassis() {
        let alone = "Hostname: sw1\nModel: ex3400-48p\nJunos: 20.4R3.8\nJUNOS OS Kernel 64-bit [20210101]\nHardware inventory:\nItem             Version  Part number  Serial number     Description\nChassis                                NW0000000001      EX3400-48P\nFPC 0            REV 10   650-059881   NW0000000001      EX3400-48P\n  CPU                     BUILTIN      BUILTIN           FPC CPU\nCurrent time: 2026-12-24 08:00:00 +03\nSystem booted: 2026-10-13 04:56:00 +03 (10w2d 03:04 ago)";
        assert_eq!(
            read(Juniper, alone),
            (
                "sw1".into(),
                "20.4R3.8".into(),
                Some(72 * DAY + 3 * HOUR + 240),
                vec!["- EX3400-48P NW0000000001".into()]
            )
        );
        let several = "fpc0:\n--------------------------------------------------------------------------\nHostname: vc1\nModel: ex4300-48t\nJUNOS EX  Software Suite [18.1R3-S6.1]\nChassis                                PE0000000001      Virtual Chassis\nFPC 0            REV 10   650-044931   PE0000000001      EX4300-48T\nFPC 1            REV 10   650-044931   PE0000000002      EX4300-48T";
        let (name, version, _, units) = read(Juniper, several);
        assert_eq!((name.as_str(), version.as_str()), ("vc1", "18.1R3-S6.1"));
        assert_eq!(
            units,
            ["0 EX4300-48T PE0000000001", "1 EX4300-48T PE0000000002"]
        );
    }

    #[test]
    fn cisco_ios_nexus_and_asa() {
        let ios = "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)\nROM: Bootstrap program is C2960X boot loader\nSW1 uptime is 1 year, 2 weeks, 3 days\ncisco WS-C2960X-48TS-L (APM86XXX) processor (revision V02) with 524288K bytes of memory.\nProcessor board ID FOC0000A001\nNAME: \"1\", DESCR: \"WS-C2960X-48TS-L\"\nPID: WS-C2960X-48TS-L  , VID: V02  , SN: FOC0000A001\nNAME: \"2\", DESCR: \"WS-C2960X-48TS-L\"\nPID: WS-C2960X-48TS-L  , VID: V02  , SN: FOC0000A002\nNAME: \"GigabitEthernet1/0/49\", DESCR: \"1000BaseLX SFP\"\nPID: GLC-LH-SMD          , VID: V01  , SN: AVD0000A003";
        assert_eq!(
            read(Cisco, ios),
            (
                "SW1".into(),
                "15.2(7)E4".into(),
                Some((365 + 17) * DAY),
                vec![
                    "1 WS-C2960X-48TS-L FOC0000A001".into(),
                    "2 WS-C2960X-48TS-L FOC0000A002".into(),
                ]
            )
        );
        let xe = "Cisco IOS XE Software, Version 17.09.04a\nCisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_IOSXE), Version 17.9.4a, RELEASE SOFTWARE (fc3)\nSW9 uptime is 5 weeks\nNAME: \"c93xx Stack\", DESCR: \"c93xx Stack\"\nPID: C9300-48P         , VID: V02  , SN: FCW0000A001\nNAME: \"Switch 1\", DESCR: \"C9300-48P\"\nPID: C9300-48P         , VID: V02  , SN: FCW0000A001\nNAME: \"Switch 1 - Power Supply A\", DESCR: \"Switch 1 - Power Supply A\"\nPID: PWR-C1-715WAC     , VID: V01  , SN: ART0000A002";
        let (_, version, _, units) = read(Cisco, xe);
        assert_eq!(version, "17.09.04a");
        assert_eq!(units, ["- C9300-48P FCW0000A001"]);
        let nexus = "  NXOS: version 9.3(5)\n  cisco Nexus9000 C93180YC-EX chassis\n  Processor Board ID FDO0000A001\n  Device name: nx1\nKernel uptime is 120 day(s), 3 hour(s), 4 minute(s), 5 second(s)\nNAME: \"Chassis\",  DESCR: \"Nexus9000 C93180YC-EX chassis\"\nPID: N9K-C93180YC-EX     ,  VID: V02 ,  SN: FDO0000A001";
        assert_eq!(
            read(Cisco, nexus),
            (
                "nx1".into(),
                "9.3(5)".into(),
                Some(120 * DAY + 3 * HOUR + 245),
                vec!["- N9K-C93180YC-EX FDO0000A001".into()]
            )
        );
        let asa = "Cisco Adaptive Security Appliance Software Version 9.16(4)\nasa1 up 12 days 3 hours\nHardware:   ASA5516, 8192 MB RAM, CPU Atom C2000 series 2416 MHz\nSerial Number: JAD0000A001";
        assert_eq!(
            read(Cisco, asa),
            (
                "asa1".into(),
                "9.16(4)".into(),
                Some(12 * DAY + 3 * HOUR),
                vec!["- ASA5516 JAD0000A001".into()]
            )
        );
    }

    #[test]
    fn a_fortigate_cluster_and_a_palo_alto() {
        let text = "Version: FortiGate-100F v7.2.5,build1517,230608 (GA.F)\nSerial-Number: FG100FORNEK00001\nHostname: FW1\nCurrent HA mode: a-p, primary\nUptime: 94 days,  14 hours,  3 minutes\nPrimary     : FW1             , FG100FORNEK00001, HA cluster index = 0\nSecondary   : FW2             , FG100FORNEK00002, HA cluster index = 1\nPrimary: FG100FORNEK00001, HA operating index = 0";
        assert_eq!(
            read(Fortigate, text),
            (
                "FW1".into(),
                "7.2.5".into(),
                Some(94 * DAY + 14 * HOUR + 180),
                vec![
                    "Primary FortiGate-100F FG100FORNEK00001".into(),
                    "Secondary FortiGate-100F FG100FORNEK00002".into(),
                ]
            )
        );
        let text = "hostname: PA1\nip-address: 10.0.0.1\nuptime: 10 days, 3:04:05\nfamily: 3200\nmodel: PA-3220\nserial: 000000000001\nsw-version: 10.1.6-h3";
        assert_eq!(
            read(Paloalto, text),
            (
                "PA1".into(),
                "10.1.6-h3".into(),
                Some(10 * DAY + 3 * HOUR + 245),
                vec!["- PA-3220 000000000001".into()]
            )
        );
    }

    #[test]
    fn what_is_not_there_stays_empty() {
        for kind in [Huawei, Juniper, Cisco, Fortigate, Paloalto] {
            let error =
                "Error: Unrecognized command found at '^' position.\n% Invalid input detected";
            assert_eq!(
                read_inventory(kind, error),
                Inventory::default(),
                "{kind:?}"
            );
            assert_eq!(read_inventory(kind, ""), Inventory::default());
        }
    }
}
