//! Search and simple rules over stored configurations, without a connection.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::device_config::{parents, ConfigKind, ConfigState};
use crate::error::{CoreError, Result};

/// Lines handed over per configuration; the rest is only counted.
const MAX_HITS: usize = 50;
/// A longer list of VLANs (`2 to 4094`) lets everything through and says
/// nothing about one of them.
const WIDE_RANGE: u32 = 1_000;

/// A line that was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hit {
    /// Line number (from 1).
    pub line: usize,
    /// The line itself.
    pub text: String,
    /// Lines it is inside of, the outermost first.
    pub section: Vec<String>,
}

/// What a search found in one configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    /// The first lines that were found.
    pub hits: Vec<Hit>,
    /// Number of lines found.
    pub total: usize,
    /// The VLAN is only part of ranges that let (nearly) every VLAN through.
    pub wide: bool,
}

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Query {
    /// `vlan 120`, in every way a device writes it.
    Vlan(u32),
    /// Text in lower case, one space between words.
    Text(String),
}

fn query(text: &str) -> Option<Query> {
    let text = words(&text.to_lowercase());
    if text.is_empty() {
        return None;
    }
    let id = text.strip_prefix("vlan").map(str::trim_start);
    let id = id.and_then(|rest| {
        rest.strip_prefix("id")
            .map_or(Some(rest), |r| Some(r.trim()))
    });
    match id.map(str::parse::<u32>) {
        Some(Ok(id)) if (1..=4094).contains(&id) => Some(Query::Vlan(id)),
        _ => Some(Query::Text(text)),
    }
}

/// One space between words, none around them.
fn words(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `line` holds `text`. A number is found as a whole: `vlan 12` is not
/// in `vlan 120`, and `10.1.1.1` is neither in `10.1.1.10` nor in `110.1.1.1`.
fn holds(line: &str, text: &str) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    line.match_indices(text).any(|(at, _)| {
        let cut_before = digit(text.chars().next()) && digit(line[..at].chars().next_back());
        let cut_after =
            digit(text.chars().next_back()) && digit(line[at + text.len()..].chars().next());
        !cut_before && !cut_after
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VlanMatch {
    No,
    Wide,
    Yes,
}

/// Whether a line in lower case is about VLAN `id`.
///
/// `named` are the names this configuration gives the VLAN (Junos).
fn vlan_in(line: &str, id: u32, named: &[String]) -> VlanMatch {
    let mut found = VlanMatch::No;
    let mut listing = false;
    let mut from: Option<u32> = None;
    let mut to = false;
    for word in line
        .split(|c: char| c.is_whitespace() || ",;[]{}\"".contains(c))
        .filter(|word| !word.is_empty())
    {
        // `interface vlanif120`, `vlan120`, `irb.120`.
        let interface = ["vlanif", "vlan.", "irb.", "vlan", "bdi"]
            .iter()
            .find_map(|prefix| word.strip_prefix(prefix)?.parse::<u32>().ok());
        if interface == Some(id) {
            return VlanMatch::Yes;
        }
        if word.contains("vlan") || ["vid", "dot1q", "members", "tag", "irb"].contains(&word) {
            (listing, from, to) = (true, None, false);
            continue;
        }
        if !listing {
            continue;
        }
        if named.iter().any(|name| name == word) {
            return VlanMatch::Yes;
        }
        let range = match (from, to, word.split_once('-')) {
            _ if word == "to" => {
                to = true;
                continue;
            }
            (_, _, Some((a, b))) => a.parse().ok().zip(b.parse().ok()),
            (Some(a), true, None) => word.parse().ok().map(|b| (a, b)),
            _ => word.parse().ok().map(|n| (n, n)),
        };
        let Some((a, b)) = range else {
            // `batch`, `add`, `unit`: the numbers may follow.
            listing = ["batch", "add", "remove", "tagged", "untagged", "id", "unit"]
                .contains(&word)
                || word.starts_with("sw");
            from = None;
            continue;
        };
        (from, to) = (Some(b), false);
        if (a..=b).contains(&id) {
            if b - a < WIDE_RANGE {
                return VlanMatch::Yes;
            }
            found = VlanMatch::Wide;
        }
    }
    found
}

/// Names that Junos gives the VLAN: `set vlans OFFICE vlan-id 120`.
fn vlan_names(kind: ConfigKind, lines: &[String], id: u32) -> Vec<String> {
    if kind != ConfigKind::Juniper {
        return Vec::new();
    }
    let id = id.to_string();
    lines
        .iter()
        .filter_map(|line| {
            let mut words = line.split(' ').skip_while(|word| *word != "vlans").skip(1);
            let name = words.next()?;
            (words.next() == Some("vlan-id") && words.next() == Some(&id)).then(|| name.to_owned())
        })
        .collect()
}

fn hit(all: &[&str], at: usize) -> Hit {
    Hit {
        line: at + 1,
        text: all[at].trim().to_owned(),
        section: parents(all, at)
            .into_iter()
            .map(|line| line.trim().to_owned())
            .collect(),
    }
}

/// Look for `text` in a configuration. `None` if there is nothing to look for.
///
/// `vlan 120` also finds the ranges and interfaces it is part of.
pub fn search_config(kind: ConfigKind, config: &str, text: &str) -> Option<Found> {
    let query = query(text)?;
    let all: Vec<&str> = config.lines().collect();
    let lines: Vec<String> = all.iter().map(|line| words(&line.to_lowercase())).collect();
    let names = match &query {
        Query::Vlan(id) => vlan_names(kind, &lines, *id),
        Query::Text(_) => Vec::new(),
    };
    let mut found = Vec::new();
    let mut wide = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        match &query {
            Query::Text(text) if holds(line, text) => found.push(at),
            Query::Text(_) => {}
            Query::Vlan(id) => match vlan_in(line, *id, &names) {
                VlanMatch::Yes => found.push(at),
                VlanMatch::Wide => wide.push(at),
                VlanMatch::No => {}
            },
        }
    }
    let only_wide = found.is_empty() && !wide.is_empty();
    if only_wide {
        found = wide;
    }
    Some(Found {
        total: found.len(),
        wide: only_wide,
        hits: found
            .iter()
            .take(MAX_HITS)
            .map(|at| hit(&all, *at))
            .collect(),
    })
}

/// What one device family is checked for. A line is a pattern: word for word,
/// `*` stands for any words, inside a word for any characters. `a || b` is
/// either, `section > line` a line inside a section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulePart {
    /// Every one of these must be there.
    #[serde(default)]
    pub must: Vec<String>,
    /// None of these may be there.
    #[serde(default)]
    pub must_not: Vec<String>,
}

/// A rule for configurations; families without a part are not checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRule {
    /// Id: a word for the rules that come with the app, else a UUID.
    pub id: String,
    /// Name. Empty for the rules that come with the app: the UI has it.
    #[serde(default)]
    pub name: String,
    /// What is checked, by family.
    pub parts: BTreeMap<ConfigKind, RulePart>,
}

/// The rules of a vault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRules {
    /// Rules that come with the app and are switched off.
    #[serde(default)]
    pub off: Vec<String>,
    /// The person's own rules.
    #[serde(default)]
    pub own: Vec<AuditRule>,
}

/// Own rules, lines per list and characters per name or line, at most.
const MAX_RULES: usize = 100;
const MAX_LINES: usize = 50;
const MAX_CHARS: usize = 300;

impl AuditRules {
    /// The rules without empty lines and families; every own rule needs a name
    /// and something to look for.
    pub fn checked(self) -> Result<Self> {
        let clean = |list: Vec<String>| -> Result<Vec<String>> {
            let list: Vec<String> = list
                .iter()
                .map(|line| line.trim().to_owned())
                .filter(|line| !Pattern::new(line).0.is_empty())
                .collect();
            let fits =
                list.len() <= MAX_LINES && list.iter().all(|l| l.chars().count() <= MAX_CHARS);
            fits.then_some(list).ok_or(CoreError::InvalidAuditRule)
        };
        let mut ids = BTreeSet::new();
        let mut own = Vec::new();
        for rule in self.own {
            let name = rule.name.trim().to_owned();
            let mut parts = BTreeMap::new();
            for (kind, part) in rule.parts {
                let part = RulePart {
                    must: clean(part.must)?,
                    must_not: clean(part.must_not)?,
                };
                if part != RulePart::default() {
                    parts.insert(kind, part);
                }
            }
            let named = !name.is_empty() && name.chars().count() <= MAX_CHARS;
            if !named || parts.is_empty() || !ids.insert(rule.id.clone()) {
                return Err(CoreError::InvalidAuditRule);
            }
            own.push(AuditRule {
                id: rule.id,
                name,
                parts,
            });
        }
        let built_in = built_in_rules();
        if own.len() > MAX_RULES || built_in.iter().any(|rule| ids.contains(&rule.id)) {
            return Err(CoreError::InvalidAuditRule);
        }
        let known = |id: &String| built_in.iter().any(|rule| rule.id == *id);
        Ok(Self {
            off: self.off.into_iter().filter(known).collect(),
            own,
        })
    }

    /// The rules that are checked: those of the app that are on, then the own ones.
    pub fn active(&self) -> Vec<AuditRule> {
        built_in_rules()
            .into_iter()
            .filter(|rule| !self.off.contains(&rule.id))
            .chain(self.own.iter().cloned())
            .collect()
    }
}

/// Why a configuration does not follow a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Finding {
    /// A line is there that must not be.
    Present {
        /// The line.
        hit: Hit,
    },
    /// Nothing fits this pattern.
    Missing {
        /// The pattern.
        pattern: String,
    },
}

/// What came of one rule for one configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    /// The configuration follows the rule. Never said of half a configuration.
    pub ok: bool,
    /// The rest of the configuration is missing, so this is not certain.
    pub unsure: bool,
    /// What is wrong, as far as it was looked for.
    pub findings: Vec<Finding>,
}

/// Words of a line that a rule looks at: without quotes and the `;` of PAN-OS.
fn rule_words(line: &str) -> Vec<String> {
    line.split_whitespace()
        .map(|word| word.trim_end_matches(';').trim_matches('"').to_lowercase())
        .filter(|word| !word.is_empty())
        .collect()
}

/// `*` inside a word: any characters.
fn word_fits(pattern: &str, word: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else {
        return pattern == word;
    };
    let Some(mut left) = word.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let last = parts.pop().unwrap_or_default();
    for part in parts {
        match left.find(part) {
            Some(at) => left = &left[at + part.len()..],
            None => return false,
        }
    }
    left.ends_with(last)
}

/// `*` as a word: any number of words, also none.
fn fits(pattern: &[String], line: &[String]) -> bool {
    // Where in the pattern a reading of the line so far can be.
    let open = |mut at: usize, places: &mut Vec<usize>| loop {
        if !places.contains(&at) {
            places.push(at);
        }
        if pattern.get(at).is_none_or(|word| word != "*") {
            break;
        }
        at += 1;
    };
    let mut places = Vec::new();
    open(0, &mut places);
    for word in line {
        let mut next = Vec::new();
        for at in places {
            match pattern.get(at) {
                Some(p) if p == "*" => open(at, &mut next),
                Some(p) if word_fits(p, word) => open(at + 1, &mut next),
                _ => {}
            }
        }
        places = next;
    }
    places.contains(&pattern.len())
}

/// A pattern of a rule: either of several, each inside of its sections.
struct Pattern(Vec<Vec<Vec<String>>>);

impl Pattern {
    fn new(text: &str) -> Self {
        Self(
            text.split("||")
                .map(|one| one.split(" > ").map(rule_words).collect::<Vec<_>>())
                .filter(|path| path.iter().all(|part| !part.is_empty()))
                .collect(),
        )
    }

    fn first(&self, all: &[&str], lines: &[Vec<String>]) -> Option<usize> {
        let fits_at = |path: &[Vec<String>], at: usize| {
            let Some((line, sections)) = path.split_last() else {
                return false;
            };
            if !fits(line, &lines[at]) {
                return false;
            }
            let mut around = parents(all, at).into_iter();
            sections
                .iter()
                .all(|section| around.any(|line| fits(section, &rule_words(&line))))
        };
        (0..lines.len()).find(|at| self.0.iter().any(|path| fits_at(path, *at)))
    }
}

/// Check one configuration. `None` if the rule says nothing about its family.
pub fn audit_config(kind: ConfigKind, config: &str, rule: &AuditRule) -> Option<Verdict> {
    let part = rule.parts.get(&kind)?;
    let wanted = |list: &[String]| -> Vec<(String, Pattern)> {
        list.iter()
            .map(|text| (text.trim().to_owned(), Pattern::new(text)))
            .filter(|(_, pattern)| !pattern.0.is_empty())
            .collect()
    };
    let (must, must_not) = (wanted(&part.must), wanted(&part.must_not));
    if must.is_empty() && must_not.is_empty() {
        return None;
    }
    let all: Vec<&str> = config.lines().collect();
    let lines: Vec<Vec<String>> = all.iter().map(|line| rule_words(line)).collect();
    let mut findings = Vec::new();
    let mut certain = false;
    for (_, pattern) in &must_not {
        if let Some(at) = pattern.first(&all, &lines) {
            findings.push(Finding::Present { hit: hit(&all, at) });
            certain = true;
        }
    }
    for (text, pattern) in &must {
        if pattern.first(&all, &lines).is_none() {
            findings.push(Finding::Missing {
                pattern: text.clone(),
            });
        }
    }
    let whole = kind.check(config) == ConfigState::Complete;
    Some(Verdict {
        ok: findings.is_empty() && whole,
        unsure: !whole && !certain,
        findings,
    })
}

/// The rules that come with the app. They only look at what a device writes
/// down: many leave out settings that are at their default.
pub fn built_in_rules() -> Vec<AuditRule> {
    use ConfigKind::{Cisco, Fortigate, Huawei, Juniper, Paloalto};
    let rule = |id: &str, parts: &[(ConfigKind, &[&str], &[&str])]| AuditRule {
        id: id.to_owned(),
        name: String::new(),
        parts: parts
            .iter()
            .map(|(kind, must, must_not)| {
                let own = |list: &[&str]| list.iter().map(|line| (*line).to_owned()).collect();
                let part = RulePart {
                    must: own(must),
                    must_not: own(must_not),
                };
                (*kind, part)
            })
            .collect(),
    };
    vec![
        rule(
            "telnet",
            &[
                (
                    Huawei,
                    &[],
                    &[
                        "telnet server enable",
                        "telnet ipv6 server enable",
                        "protocol inbound telnet",
                        "protocol inbound all",
                    ],
                ),
                (Juniper, &[], &["set system services telnet *"]),
                (
                    Cisco,
                    // Old versions let Telnet in when nothing is written down.
                    // NX-OS and ASA have no such line.
                    &["transport input ssh * || transport input none || !command: show running-config * || asa version *"],
                    &[
                        "transport input all",
                        "transport input * telnet *",
                        "feature telnet",
                        "telnet *.*.*.* *",
                    ],
                ),
                (Fortigate, &[], &["set allowaccess * telnet *"]),
                (Paloalto, &[], &["disable-telnet no", "telnet yes"]),
            ],
        ),
        rule(
            "http",
            &[
                (Huawei, &[], &["http server enable"]),
                (Juniper, &[], &["set system services web-management http *"]),
                (Cisco, &[], &["ip http server", "feature http-server"]),
                (Fortigate, &[], &["set allowaccess * http *"]),
                (Paloalto, &[], &["disable-http no", "http yes"]),
            ],
        ),
        rule(
            "snmp",
            &[
                (
                    Huawei,
                    &[],
                    &["snmp-agent community * public *", "snmp-agent community * private *"],
                ),
                (
                    Juniper,
                    &[],
                    &["set snmp community public *", "set snmp community private *"],
                ),
                (
                    Cisco,
                    &[],
                    &["snmp-server community public *", "snmp-server community private *"],
                ),
                (
                    Fortigate,
                    &[],
                    &[
                        "config system snmp community > set name public",
                        "config system snmp community > set name private",
                    ],
                ),
                (
                    Paloalto,
                    &[],
                    &["snmp-community-string public", "snmp-community-string private"],
                ),
            ],
        ),
        rule(
            "ntp",
            &[
                (
                    Huawei,
                    &["ntp-service unicast-server * || ntp unicast-server * || ntp-service unicast-peer * || sntp server *"],
                    &[],
                ),
                (Juniper, &["set system ntp server *"], &[]),
                (Cisco, &["ntp server * || ntp peer * || sntp server *"], &[]),
                // On by default, so only the opposite is written down.
                (Fortigate, &[], &["set ntpsync disable"]),
                (Paloalto, &["ntp-server-address *"], &[]),
            ],
        ),
        rule(
            "syslog",
            &[
                (Huawei, &["info-center loghost *"], &[]),
                (Juniper, &["set system syslog host *"], &[]),
                (
                    Cisco,
                    &["logging host * || logging server * || logging *.*.*.* *"],
                    &[],
                ),
                (
                    Fortigate,
                    &["config log syslogd* setting > set status enable || config log fortianalyzer* setting > set status enable"],
                    &[],
                ),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConfigKind::{Cisco, Fortigate, Huawei, Juniper, Paloalto};

    fn lines(kind: ConfigKind, config: &str, text: &str) -> Vec<usize> {
        let found = search_config(kind, config, text).unwrap();
        assert_eq!(found.total, found.hits.len());
        found.hits.iter().map(|hit| hit.line).collect()
    }

    #[test]
    fn numbers_are_found_as_a_whole() {
        let config = "interface Gi1/0/1\n ip address 10.1.1.1 255.255.255.0\ninterface Gi1/0/10\n ip address 10.1.1.10 255.255.255.0\n ip helper-address 110.1.1.1";
        assert_eq!(lines(Cisco, config, "10.1.1.1"), [2]);
        assert_eq!(lines(Cisco, config, "GI1/0/1"), [1]);
        assert_eq!(lines(Cisco, config, "  ip   address "), [2, 4]);
        assert_eq!(lines(Cisco, config, "10.1.1."), [2, 4]);
        assert!(search_config(Cisco, config, "  ").is_none());
        let hit = &search_config(Cisco, config, "10.1.1.10").unwrap().hits[0];
        assert_eq!(hit.section, ["interface Gi1/0/10"]);
        assert_eq!(hit.text, "ip address 10.1.1.10 255.255.255.0");
    }

    #[test]
    fn a_vlan_is_found_in_ranges_and_interfaces() {
        for (kind, line) in [
            (Huawei, "vlan batch 10 20 100 to 130"),
            (Huawei, "vlan 120"),
            (Huawei, " port default vlan 120"),
            (Huawei, " port trunk allow-pass vlan 10 100 to 130 200"),
            (Huawei, " port hybrid tagged vlan 5 120"),
            (Huawei, "interface Vlanif120"),
            (Huawei, " dot1q termination vid 120"),
            (Cisco, "vlan 10,20,100-130"),
            (Cisco, " switchport access vlan 120"),
            (Cisco, " switchport trunk allowed vlan add 120,130"),
            (Cisco, "interface Vlan120"),
            (Cisco, " encapsulation dot1Q 120"),
            (Juniper, "set vlans OFFICE vlan-id 120"),
            (
                Juniper,
                "set interfaces ge-0/0/1 unit 0 family ethernet-switching vlan members 100-130",
            ),
            (Juniper, "set vlans OFFICE l3-interface irb.120"),
            (
                Juniper,
                "set interfaces irb unit 120 family inet address 10.0.0.1/24",
            ),
            (Fortigate, "        set vlanid 120"),
            (Paloalto, "              tag 120;"),
        ] {
            let found = search_config(kind, line, "VLAN 120").unwrap();
            assert_eq!((found.total, found.wide), (1, false), "{line}");
        }
        for (kind, line) in [
            (Huawei, "vlan batch 10 20 1200"),
            (Huawei, " port trunk allow-pass vlan 10 121 to 130"),
            (Huawei, "interface GigabitEthernet0/0/120"),
            (Cisco, " switchport trunk allowed vlan 10-119,121"),
            (Cisco, "ntp server 10.0.0.120"),
            (Cisco, " spanning-tree vlan 10 priority 120"),
            (Juniper, "set interfaces ge-0/0/1 unit 120 family inet"),
        ] {
            let found = search_config(kind, line, "vlan 120").unwrap();
            assert_eq!(found.total, 0, "{line}");
        }
    }

    #[test]
    fn a_trunk_for_every_vlan_is_no_proof() {
        let all = "interface Gi1/0/1\n switchport trunk allowed vlan 2-4094";
        let found = search_config(Cisco, all, "vlan 120").unwrap();
        assert_eq!((found.total, found.wide), (1, true));
        // Next to a real one it is not even shown.
        let both = format!("vlan 120\n name kat\n{all}");
        let found = search_config(Cisco, &both, "vlan120").unwrap();
        assert_eq!((found.total, found.wide, found.hits[0].line), (1, false, 1));
    }

    #[test]
    fn junos_names_a_vlan_where_it_uses_it() {
        let config = "set interfaces ge-0/0/1 unit 0 family ethernet-switching vlan members OFFICE\nset interfaces ge-0/0/2 unit 0 family ethernet-switching vlan members GUEST\nset vlans OFFICE vlan-id 120\nset vlans GUEST vlan-id 130";
        assert_eq!(lines(Juniper, config, "vlan 120"), [1, 3]);
    }

    #[test]
    fn many_lines_are_counted_but_not_all_handed_over() {
        let config = "logging host 10.0.0.1\n".repeat(80);
        let found = search_config(Cisco, &config, "logging").unwrap();
        assert_eq!((found.total, found.hits.len()), (80, MAX_HITS));
    }

    fn one(kind: ConfigKind, must: &[&str], must_not: &[&str]) -> AuditRule {
        let own = |list: &[&str]| list.iter().map(|line| (*line).to_owned()).collect();
        let part = RulePart {
            must: own(must),
            must_not: own(must_not),
        };
        AuditRule {
            id: "x".into(),
            name: "x".into(),
            parts: BTreeMap::from([(kind, part)]),
        }
    }

    #[test]
    fn a_pattern_fits_word_for_word() {
        let fit = |pattern: &str, line: &str| fits(&rule_words(pattern), &rule_words(line));
        assert!(fit("ntp server *", " ntp server 10.0.0.1 prefer"));
        assert!(fit("set allowaccess * http *", "set allowaccess ping http"));
        assert!(!fit(
            "set allowaccess * http *",
            "set allowaccess ping https"
        ));
        assert!(fit("logging *.*.*.* *", "logging 10.0.0.1"));
        assert!(!fit("logging *.*.*.* *", "logging buffered 4096"));
        assert!(fit("set name public", "set name \"public\""));
        assert!(fit("disable-telnet yes", "disable-telnet yes;"));
        // Only the whole line counts: `undo` turns the meaning around.
        assert!(!fit("telnet server enable", "undo telnet server enable"));
        assert!(!fit("ntp server *", "no ntp server 10.0.0.1"));
        assert!(word_fits("a*b*c", "aXbXc") && !word_fits("a*b*c", "aXc"));
        assert!(word_fits("*", "") && !word_fits("ab*b", "ab"));
    }

    #[test]
    fn a_rule_says_what_is_wrong_and_where() {
        let config = "hostname sw1\nline vty 0 4\n transport input telnet ssh\nend";
        let rule = one(
            Cisco,
            &["ntp server * || sntp server *", "hostname *"],
            &["line vty * > transport input * telnet *"],
        );
        let verdict = audit_config(Cisco, config, &rule).unwrap();
        assert!(!verdict.ok && !verdict.unsure);
        assert_eq!(
            verdict.findings,
            [
                Finding::Present {
                    hit: Hit {
                        line: 3,
                        text: "transport input telnet ssh".into(),
                        section: vec!["line vty 0 4".into()],
                    }
                },
                Finding::Missing {
                    pattern: "ntp server * || sntp server *".into()
                }
            ]
        );
        let good = "hostname sw1\nntp server 10.0.0.1\nline vty 0 4\n transport input ssh\nend";
        assert!(audit_config(Cisco, good, &rule).unwrap().ok);
        assert!(audit_config(Huawei, good, &rule).is_none());
        assert!(audit_config(Cisco, good, &one(Cisco, &[" "], &["||"])).is_none());
    }

    #[test]
    fn half_a_configuration_never_passes() {
        let rule = one(Cisco, &["ntp server *"], &["feature telnet"]);
        let half = "hostname sw1\ninterface Gi1/0/1";
        let verdict = audit_config(Cisco, half, &rule).unwrap();
        assert!(!verdict.ok && verdict.unsure);
        let half = format!("{half}\nntp server 10.0.0.1");
        let verdict = audit_config(Cisco, &half, &rule).unwrap();
        assert!(!verdict.ok && verdict.unsure && verdict.findings.is_empty());
        // What is there is there.
        let verdict = audit_config(Cisco, "hostname sw1\nfeature telnet", &rule).unwrap();
        assert!(!verdict.ok && !verdict.unsure);
    }

    #[test]
    fn the_rules_that_come_with_the_app_tell_good_from_bad() {
        let good = [
            (Huawei, "sysname sw1\nundo telnet server enable\nundo http server enable\nntp-service unicast-server 10.0.0.1\ninfo-center loghost 10.0.0.2\nsnmp-agent community read cipher %^%#abc%^%#\nuser-interface vty 0 4\n protocol inbound ssh\nreturn"),
            (Juniper, "set system host-name sw1\nset system services ssh\nset system services web-management https system-generated-certificate\nset system syslog host 10.0.0.2 any notice\nset system ntp server 10.0.0.1\nset snmp community ornek authorization read-only"),
            (Cisco, "hostname sw1\nno ip http server\nip http secure-server\nlogging host 10.0.0.2\nntp server 10.0.0.1\nsnmp-server community ornek RO\nline vty 0 4\n transport input ssh\nend"),
            (Fortigate, "config system interface\n    edit \"port1\"\n        set allowaccess ping https ssh\n    next\nend\nconfig system snmp community\n    edit 1\n        set name \"ornek\"\n    next\nend\nconfig log syslogd setting\n    set status enable\nend"),
            (Paloalto, "deviceconfig {\n  system {\n    service {\n      disable-telnet yes;\n      disable-http yes;\n    }\n    ntp-servers {\n      primary-ntp-server {\n        ntp-server-address 10.0.0.1;\n      }\n    }\n  }\n}"),
        ];
        let bad = [
            (Huawei, "sysname sw1\ntelnet server enable\nhttp server enable\nsnmp-agent community read public\nreturn"),
            (Juniper, "set system services telnet\nset system services web-management http interface me0.0\nset snmp community public authorization read-only"),
            (Cisco, "hostname sw1\nip http server\nsnmp-server community public RO\nline vty 0 4\n login\nend"),
            (Fortigate, "config system interface\n    edit \"port1\"\n        set allowaccess ping https ssh http telnet\n    next\nend\nconfig system snmp community\n    edit 1\n        set name \"public\"\n    next\nend\nconfig system ntp\n    set ntpsync disable\nend"),
            (Paloalto, "deviceconfig {\n  system {\n    snmp-setting {\n      snmp-community-string public;\n    }\n    service {\n      disable-telnet no;\n      disable-http no;\n    }\n  }\n}"),
        ];
        let rules = built_in_rules();
        for (configs, ok) in [(&good, true), (&bad, false)] {
            for (kind, config) in configs {
                for rule in &rules {
                    if let Some(verdict) = audit_config(*kind, config, rule) {
                        assert_eq!(verdict.ok, ok, "{kind:?} {}: {verdict:?}", rule.id);
                    }
                }
            }
        }
        // Nothing was written with a mistake that makes it disappear.
        for rule in &rules {
            for part in rule.parts.values() {
                for text in part.must.iter().chain(&part.must_not) {
                    assert_eq!(
                        Pattern::new(text).0.len(),
                        text.split("||").count(),
                        "{text}"
                    );
                }
            }
        }
    }

    #[test]
    fn own_rules_are_cleaned_and_come_after_the_built_in_ones() {
        let mut rule = one(Cisco, &["  ntp server * ", " ", "||"], &[]);
        rule.name = " Saat ".into();
        rule.parts.insert(Huawei, RulePart::default());
        let rules = AuditRules {
            off: vec!["http".into(), "gone".into()],
            own: vec![rule.clone()],
        };
        let checked = rules.clone().checked().unwrap();
        assert_eq!(checked.off, ["http"]);
        assert_eq!(checked.own[0].name, "Saat");
        assert_eq!(checked.own[0].parts.len(), 1);
        assert_eq!(checked.own[0].parts[&Cisco].must, ["ntp server *"]);
        let ids: Vec<String> = checked.active().into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["telnet", "snmp", "ntp", "syslog", &rule.id]);

        let with = |own: Vec<AuditRule>| AuditRules {
            off: Vec::new(),
            own,
        };
        let nameless = AuditRule {
            name: " ".into(),
            ..rule.clone()
        };
        assert!(with(vec![nameless]).checked().is_err());
        assert!(with(vec![rule.clone(), rule.clone()]).checked().is_err());
        let empty = one(Cisco, &[" "], &["||"]);
        assert!(with(vec![AuditRule {
            name: "x".into(),
            ..empty
        }])
        .checked()
        .is_err());
    }
}
