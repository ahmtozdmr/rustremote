//! Configurations of switches and firewalls: the command that shows one, what
//! a complete one looks like, and what changed between two.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use similar::{capture_diff_slices_deadline, Algorithm, DiffTag};

/// Device families whose configuration can be backed up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigKind {
    /// Huawei VRP.
    Huawei,
    /// Junos.
    Juniper,
    /// Cisco IOS, IOS XE, IOS XR, NX-OS and ASA.
    Cisco,
    /// FortiOS.
    Fortigate,
    /// PAN-OS.
    Paloalto,
}

/// What the answer of a device is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigState {
    /// A configuration up to its last line.
    Complete,
    /// A configuration without the line it ends with.
    NoEnd,
    /// Something else, such as an error message.
    NotConfig,
}

/// A line of a FortiOS private key, which is encrypted anew for every reading.
const KEY_BEGIN: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";
const KEY_END: &str = "-----END ENCRYPTED PRIVATE KEY-----";

impl ConfigKind {
    /// The one line that is sent. It only reads: neither the paging nor any
    /// other setting of the device or the session is changed.
    pub fn command(self) -> &'static str {
        match self {
            Self::Huawei => "display current-configuration",
            Self::Juniper => "show configuration | display set | no-more",
            Self::Cisco => "show running-config",
            Self::Fortigate => "show",
            Self::Paloalto => "show config running",
        }
    }

    /// The configuration without what the device writes around it.
    pub fn clean(self, output: &str) -> String {
        let mut lines: Vec<&str> = output.lines().map(str::trim_end).collect();
        while let Some(last) = lines.last() {
            // `{master:0}` stands above the prompt of a Junos virtual chassis.
            let role = self == Self::Juniper && last.starts_with('{') && last.ends_with('}');
            if !last.is_empty() && !role {
                break;
            }
            lines.pop();
        }
        let start = lines.iter().take_while(|line| line.is_empty()).count();
        lines[start..].join("\n")
    }

    /// Whether `text` is a configuration of this kind, and all of it.
    pub fn check(self, text: &str) -> ConfigState {
        let starts = |words: &[&str]| {
            text.lines()
                .any(|line| words.iter().any(|word| line.trim_start().starts_with(word)))
        };
        let last = text.lines().next_back().unwrap_or_default().trim();
        let (config, end) = match self {
            Self::Huawei => (starts(&["sysname ", "interface "]), last == "return"),
            // Every line stands for itself, so nothing marks the end.
            Self::Juniper => {
                let set = |line: &str| {
                    ["set ", "deactivate ", "activate ", "protect "]
                        .iter()
                        .any(|word| line.starts_with(word))
                };
                (starts(&["set "]), set(last))
            }
            Self::Cisco => {
                let config = starts(&["hostname ", "interface ", "switchname "]);
                // NX-OS writes no last line, but names its command first.
                let nexus = starts(&["!Command: show running-config"]);
                let end = last == "end" || last == ": end" || last.starts_with("Cryptochecksum");
                (config, end || nexus)
            }
            Self::Fortigate => (starts(&["config system "]), last == "end"),
            Self::Paloalto => (starts(&["deviceconfig {", "mgt-config {"]), last == "}"),
        };
        match (config, end) {
            (false, _) => ConfigState::NotConfig,
            (true, false) => ConfigState::NoEnd,
            (true, true) => ConfigState::Complete,
        }
    }

    /// What the device itself says about its last change, often with the user.
    pub fn change_note(self, text: &str) -> Option<String> {
        text.lines()
            .take(30)
            .map(|line| line.trim_start_matches(['!', ' ']))
            .find(|line| {
                line.starts_with("Last configuration change at ")
                    || line.starts_with("Last configuration was updated at ")
                    || line.starts_with("Running configuration last done at")
            })
            .map(|line| line.chars().take(200).collect())
    }

    /// Lines that are different at every reading although nobody changed anything.
    fn is_noise(self, line: &str) -> bool {
        let text = line.trim_start();
        let any = |words: &[&str]| words.iter().any(|word| text.starts_with(word));
        match self {
            Self::Huawei => any(&[
                "!Last configuration was updated at",
                "!Last configuration was saved at",
            ]),
            Self::Cisco => {
                any(&[
                    "Building configuration",
                    "Current configuration",
                    "! Last configuration change at",
                    "!! Last configuration change at",
                    "! No configuration change since",
                    "! NVRAM config last updated at",
                    "!Running configuration last done at",
                    "!Time:",
                    "ntp clock-period ",
                    ": Saved",
                    ": Written by ",
                    "Cryptochecksum",
                ]) || is_xr_date(text)
            }
            Self::Fortigate => any(&["#conf_file_ver=", "#config-version="]),
            Self::Juniper | Self::Paloalto => false,
        }
    }

    /// What counts in a comparison: line numbers (from 0) and the part of the
    /// line that says something.
    fn significant(self, text: &str) -> Vec<(usize, &str)> {
        let mut out = Vec::new();
        let mut in_key = false;
        for (at, line) in text.lines().enumerate() {
            if in_key {
                in_key = !line.contains(KEY_END);
                continue;
            }
            if line.trim().is_empty() || self.is_noise(line) {
                continue;
            }
            let mut key = line;
            if self == Self::Fortigate {
                // Encrypted anew for every reading, except the hash of an
                // administrator's password.
                if let Some((name, secret)) = line.split_once(" ENC ") {
                    if name.trim_start().starts_with("set ") && !secret.starts_with("SH2") {
                        key = name;
                    }
                }
                if let Some(at) = line.find(KEY_BEGIN) {
                    key = &line[..at];
                    in_key = !line.contains(KEY_END);
                }
            }
            out.push((at, key));
        }
        out
    }
}

/// `Thu Dec 24 03:08:10.123 UTC`, the first line of IOS XR.
fn is_xr_date(line: &str) -> bool {
    let mut words = line.split(' ');
    let day = words.next().unwrap_or_default();
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].contains(&day)
        && words
            .nth(2)
            .is_some_and(|time| time.split(':').count() == 3)
}

/// Whether nobody changed anything between two configurations.
pub fn same_config(kind: ConfigKind, old: &str, new: &str) -> bool {
    let keys = |text| kind.significant(text).into_iter().map(|(_, key)| key);
    keys(old).eq(keys(new))
}

/// What a line of a difference is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineChange {
    /// In both.
    Same,
    /// Only in the old configuration.
    Removed,
    /// Only in the new configuration.
    Added,
}

/// One line of a difference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    /// Where it is.
    pub change: LineChange,
    /// Line number (from 1) in the old configuration.
    pub old: Option<usize>,
    /// Line number (from 1) in the new configuration.
    pub new: Option<usize>,
    /// The line itself.
    pub text: String,
}

/// Changes close to each other, with some lines around them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffPart {
    /// Lines the part is inside of, the outermost first: `interface Vlanif10`.
    pub section: Vec<String>,
    /// The lines in order.
    pub lines: Vec<DiffLine>,
}

/// What changed from one configuration to another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ConfigDiff {
    /// Lines that are new.
    pub added: usize,
    /// Lines that are gone.
    pub removed: usize,
    /// The changes; not all of them if `cut` is set.
    pub parts: Vec<DiffPart>,
    /// There were too many changes to show.
    pub cut: bool,
}

/// Lines shown around a change.
const CONTEXT: usize = 3;
/// Lines of a difference at most; nobody reads more, and the window has to draw them.
const MAX_LINES: usize = 5_000;
/// After this time the rest is compared more roughly.
const DIFF_TIME: Duration = Duration::from_secs(2);

/// Compare two configurations of the same device.
pub fn diff_configs(kind: ConfigKind, old: &str, new: &str) -> ConfigDiff {
    let (old_keys, new_keys) = (kind.significant(old), kind.significant(new));
    let (old_all, new_all): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let slices = |keys: &[(usize, &str)]| keys.iter().map(|(_, k)| (*k).to_owned()).collect();
    let (a, b): (Vec<String>, Vec<String>) = (slices(&old_keys), slices(&new_keys));
    let deadline = Instant::now().checked_add(DIFF_TIME);
    let ops = capture_diff_slices_deadline(Algorithm::Patience, &a, &b, deadline);

    let mut lines = Vec::new();
    for op in ops {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            for (o, n) in old_range.zip(new_range) {
                let (o, n) = (old_keys[o].0, new_keys[n].0);
                lines.push(DiffLine {
                    change: LineChange::Same,
                    old: Some(o + 1),
                    new: Some(n + 1),
                    text: new_all[n].to_owned(),
                });
            }
            continue;
        }
        lines.extend(old_range.map(|o| old_keys[o].0).map(|o| DiffLine {
            change: LineChange::Removed,
            old: Some(o + 1),
            new: None,
            text: old_all[o].to_owned(),
        }));
        lines.extend(new_range.map(|n| new_keys[n].0).map(|n| DiffLine {
            change: LineChange::Added,
            old: None,
            new: Some(n + 1),
            text: new_all[n].to_owned(),
        }));
    }
    let count = |change| lines.iter().filter(|line| line.change == change).count();
    let mut diff = ConfigDiff {
        added: count(LineChange::Added),
        removed: count(LineChange::Removed),
        ..ConfigDiff::default()
    };

    let mut shown = 0;
    let mut at = 0;
    while let Some(first) = lines[at..].iter().position(is_change).map(|n| at + n) {
        // The part ends where the next change is too far away to share lines.
        let mut last = first;
        for (n, line) in lines.iter().enumerate().skip(first) {
            if n > last + 2 * CONTEXT {
                break;
            }
            if is_change(line) {
                last = n;
            }
        }
        let from = first.saturating_sub(CONTEXT).max(at);
        let to = (last + CONTEXT + 1).min(lines.len());
        if shown + (to - from) > MAX_LINES {
            diff.cut = true;
            // The beginning of one huge change is better than nothing.
            if shown == 0 {
                let part = &lines[from..(from + MAX_LINES).min(to)];
                diff.parts
                    .push(part_of(part, first - from, &old_all, &new_all));
            }
            break;
        }
        shown += to - from;
        diff.parts
            .push(part_of(&lines[from..to], first - from, &old_all, &new_all));
        at = to;
    }
    diff
}

fn is_change(line: &DiffLine) -> bool {
    line.change != LineChange::Same
}

fn part_of(lines: &[DiffLine], first: usize, old: &[&str], new: &[&str]) -> DiffPart {
    let line = &lines[first];
    let (all, at) = match (line.new, line.old) {
        (Some(at), _) => (new, at),
        (None, Some(at)) => (old, at),
        (None, None) => (new, 1),
    };
    let mut section = parents(all, at - 1);
    // What can be read right below needs no heading.
    section.retain(|parent| !lines[..first].iter().any(|line| line.text == *parent));
    DiffPart {
        section: section
            .into_iter()
            .map(|line| line.trim().to_owned())
            .collect(),
        lines: lines.to_vec(),
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines that `at` is inside of, by how far they are indented.
pub(crate) fn parents(lines: &[&str], at: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut level = lines.get(at).map_or(0, |line| indent(line));
    for line in lines[..at.min(lines.len())].iter().rev() {
        if level == 0 {
            break;
        }
        if !line.trim().is_empty() && indent(line) < level {
            level = indent(line);
            found.push((*line).to_owned());
        }
    }
    found.reverse();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const VRP: &str = "!Software Version V200R019C00SPC500\n!Last configuration was updated at 2026-12-23 10:00:00+03:00 by ops\n#\nsysname sw1\n#\ninterface Vlanif10\n description kat 1\n ip address 10.0.0.1 255.255.255.0\n#\nreturn";

    #[test]
    fn only_reading_commands_of_one_line_are_sent() {
        for kind in [
            ConfigKind::Huawei,
            ConfigKind::Juniper,
            ConfigKind::Cisco,
            ConfigKind::Fortigate,
            ConfigKind::Paloalto,
        ] {
            let command = kind.command();
            assert!(
                command.starts_with("show") || command.starts_with("display "),
                "{command}"
            );
            assert!(!command.contains(['\n', '\r', ';', '>']), "{command}");
        }
    }

    #[test]
    fn a_configuration_is_told_from_an_error_and_from_half_of_one() {
        use ConfigKind::*;
        use ConfigState::*;
        for (kind, text, state) in [
            (Huawei, VRP, Complete),
            (Huawei, "sysname sw1\n#\ninterface Vlanif1", NoEnd),
            (
                Huawei,
                "Error: Unrecognized command found at '^' position.",
                NotConfig,
            ),
            (
                Juniper,
                "set version 20.4R3\nset system host-name sw1",
                Complete,
            ),
            (Juniper, "error: permission denied", NotConfig),
            (
                Cisco,
                "Building configuration...\n\nhostname sw1\n!\nend",
                Complete,
            ),
            (Cisco, "hostname sw1\ninterface Gi1/0/1", NoEnd),
            (
                Cisco,
                "!Command: show running-config\nhostname n9k\nline vty",
                Complete,
            ),
            (
                Cisco,
                "        ^\n% Invalid input detected at '^' marker.",
                NotConfig,
            ),
            (
                Fortigate,
                "config system global\n    set hostname \"fg\"\nend",
                Complete,
            ),
            (Fortigate, "Unknown action 0", NotConfig),
            (
                Paloalto,
                "config {\n  deviceconfig {\n    system {\n    }\n  }\n}",
                Complete,
            ),
            (Paloalto, "  deviceconfig {\n    system {", NoEnd),
            (Paloalto, "", NotConfig),
        ] {
            assert_eq!(kind.check(text), state, "{kind:?} {text}");
        }
    }

    #[test]
    fn what_stands_around_a_configuration_goes() {
        let text = "\n\nset version 20.4R3\nset system host-name sw1  \n\n{master:0}\n";
        assert_eq!(
            ConfigKind::Juniper.clean(text),
            "set version 20.4R3\nset system host-name sw1"
        );
        assert_eq!(ConfigKind::Paloalto.clean("a {\n}\n"), "a {\n}");
    }

    #[test]
    fn a_new_reading_alone_is_no_change() {
        let later = VRP.replace("10:00:00+03:00 by ops", "11:30:00+03:00 by admin");
        assert!(same_config(ConfigKind::Huawei, VRP, &later));
        assert!(!same_config(
            ConfigKind::Huawei,
            VRP,
            &VRP.replace("kat 1", "kat 2")
        ));
        assert_eq!(
            ConfigKind::Huawei.change_note(&later).as_deref(),
            Some("Last configuration was updated at 2026-12-23 11:30:00+03:00 by admin")
        );

        let fortigate = |secret: &str, key: &str, admin: &str| {
            format!("config system admin\n    edit \"admin\"\n        set password ENC SH2{admin}\n    next\nend\nconfig vpn certificate local\n    edit \"x\"\n        set password ENC {secret}\n        set private-key \"-----BEGIN ENCRYPTED PRIVATE KEY-----\n{key}\n-----END ENCRYPTED PRIVATE KEY-----\"\n    next\nend")
        };
        let old = fortigate("aaa=", "k1\nk2", "one");
        assert!(same_config(
            ConfigKind::Fortigate,
            &old,
            &fortigate("bbb=", "k3\nk4\nk5", "one")
        ));
        let changed = diff_configs(ConfigKind::Fortigate, &old, &fortigate("bbb=", "k3", "two"));
        assert_eq!((changed.added, changed.removed), (1, 1));

        assert!(same_config(
            ConfigKind::Cisco,
            "Thu Dec 24 03:08:10.123 UTC\nhostname r1\nend",
            "Fri Dec 25 04:00:00.001 UTC\nhostname r1\nend"
        ));
    }

    #[test]
    fn a_difference_says_where_it_is() {
        let old = VRP.replace(
            " ip address",
            " mtu 1500\n arp a\n arp b\n arp c\n ip address",
        );
        let new = old.replace("255.255.255.0", "255.255.254.0");
        let diff = diff_configs(ConfigKind::Huawei, &old, &new);
        assert_eq!((diff.added, diff.removed, diff.cut), (1, 1, false));
        let [part] = diff.parts.as_slice() else {
            panic!("{diff:?}")
        };
        assert_eq!(part.section, ["interface Vlanif10"]);
        let marks: Vec<_> = part
            .lines
            .iter()
            .map(|l| (l.change, l.old, l.new))
            .collect();
        assert_eq!(
            marks,
            [
                (LineChange::Same, Some(9), Some(9)),
                (LineChange::Same, Some(10), Some(10)),
                (LineChange::Same, Some(11), Some(11)),
                (LineChange::Removed, Some(12), None),
                (LineChange::Added, None, Some(12)),
                (LineChange::Same, Some(13), Some(13)),
                (LineChange::Same, Some(14), Some(14)),
            ]
        );
    }

    #[test]
    fn sections_are_nested_and_a_visible_one_is_not_repeated() {
        let old = "config firewall policy\n    edit 5\n        set name \"a\"\n        set action accept\n    next\nend";
        let new = old.replace("accept", "deny");
        let diff = diff_configs(ConfigKind::Fortigate, old, &new);
        assert!(diff.parts[0].section.is_empty(), "{diff:?}");
        let old = old.replace(
            "        set action",
            "        set a 1\n        set b 1\n        set action",
        );
        let diff = diff_configs(ConfigKind::Fortigate, &old, &old.replace("accept", "deny"));
        assert_eq!(diff.parts[0].section, ["config firewall policy", "edit 5"]);
    }

    #[test]
    fn far_changes_are_separate_and_too_many_are_cut() {
        let lines = |mark: &str| -> String {
            (0..100)
                .map(|n| match n {
                    10 | 60 => format!("set a {n} {mark}\n"),
                    _ => format!("set a {n}\n"),
                })
                .collect()
        };
        let diff = diff_configs(ConfigKind::Juniper, &lines("x"), &lines("y"));
        assert_eq!((diff.parts.len(), diff.added), (2, 2));
        let all: String = (0..9_000).map(|n| format!("set b {n}\n")).collect();
        let diff = diff_configs(ConfigKind::Juniper, "", &all);
        assert_eq!((diff.added, diff.cut), (9_000, true));
        assert_eq!(diff.parts[0].lines.len(), MAX_LINES);
        let none = diff_configs(ConfigKind::Juniper, &all, &all);
        assert_eq!(none, ConfigDiff::default());
    }
}
