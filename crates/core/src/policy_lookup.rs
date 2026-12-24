//! "Which rule does this traffic hit?": the question each firewall is asked,
//! and what its answer says. The firewall only looks into its rules, no traffic
//! is sent.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Firewalls that can be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FirewallKind {
    /// FortiOS.
    Fortigate,
    /// PAN-OS.
    Paloalto,
    /// Junos on SRX.
    Juniper,
}

/// Protocol of the traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
    /// Ping and the like, without ports.
    Icmp,
}

/// The traffic in question, as typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyQuery {
    /// Source address.
    pub source: String,
    /// Any free port for most rules; Palo Alto is not told.
    pub source_port: u16,
    /// Destination address, before address translation.
    pub destination: String,
    /// Port of the service.
    pub destination_port: u16,
    /// Protocol.
    pub protocol: Transport,
    /// Interface the traffic comes in on (FortiGate), else the source zone.
    pub from: String,
    /// Destination zone; not asked by FortiGate.
    pub to: String,
    /// FortiGate VDOM, empty without VDOMs.
    pub vdom: String,
}

/// Why a question or a capture cannot be sent as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FirewallError {
    /// The source is no IP address.
    #[error("the source is not an IP address")]
    Source,
    /// The destination is no IP address.
    #[error("the destination is not an IP address")]
    Destination,
    /// One address is IPv4, the other IPv6.
    #[error("both addresses must be IPv4 or both IPv6")]
    Families,
    /// The command of this firewall is documented for IPv4 only.
    #[error("this firewall can only be asked about IPv4")]
    Ipv4Only,
    /// Port 0.
    #[error("the port must be between 1 and 65535")]
    Port,
    /// No incoming interface.
    #[error("the incoming interface is missing")]
    Interface,
    /// A zone is missing.
    #[error("both zones are needed")]
    Zones,
    /// A name with characters that mean something on a command line.
    #[error("the name of an interface, zone or VDOM has characters that are not allowed")]
    Name,
    /// The makers do not say how to ask about ICMP here.
    #[error("this firewall can only be asked about TCP and UDP")]
    TcpUdpOnly,
    /// A capture filter with characters that could end it.
    #[error("the filter has characters that are not allowed")]
    Filter,
    /// Too many packets, or none.
    #[error("the number of packets is not allowed")]
    Count,
}

/// A name for the command line. Quotes, `?` (help) and line ends could turn it
/// into something else than a name.
pub(crate) fn name(text: &str) -> Result<String, FirewallError> {
    let text = text.trim();
    let allowed = |c: char| c.is_alphanumeric() || "-_./: ".contains(c);
    if text.is_empty()
        || text.starts_with('-')
        || text.chars().count() > 63
        || !text.chars().all(allowed)
    {
        return Err(FirewallError::Name);
    }
    Ok(if text.contains(' ') {
        format!("\"{text}\"")
    } else {
        text.to_owned()
    })
}

/// `sudo` runs one command in a VDOM. Going there with `config vdom` and `edit`
/// would create the VDOM if its name is mistyped.
pub(crate) fn in_vdom(vdom: &str, command: &str) -> Result<String, FirewallError> {
    if vdom.trim().is_empty() {
        return Ok(command.to_owned());
    }
    Ok(format!("sudo {} {command}", name(vdom)?))
}

impl FirewallKind {
    /// The one line that asks `query`. It changes nothing on the firewall.
    pub fn command(self, query: &PolicyQuery) -> Result<String, FirewallError> {
        let address = |text: &str| text.trim().parse::<IpAddr>().ok();
        let source = address(&query.source).ok_or(FirewallError::Source)?;
        let target = address(&query.destination).ok_or(FirewallError::Destination)?;
        if source.is_ipv4() != target.is_ipv4() {
            return Err(FirewallError::Families);
        }
        let icmp = query.protocol == Transport::Icmp;
        let asks_source_port = self != Self::Paloalto;
        if icmp && self != Self::Paloalto {
            return Err(FirewallError::TcpUdpOnly);
        }
        if (!icmp && query.destination_port == 0) || (asks_source_port && query.source_port == 0) {
            return Err(FirewallError::Port);
        }
        let (from, to) = (query.from.trim(), query.to.trim());
        let (source_port, port) = (query.source_port, query.destination_port);
        let protocol = match query.protocol {
            Transport::Tcp => "tcp",
            Transport::Udp => "udp",
            Transport::Icmp => "icmp",
        };
        match self {
            Self::Fortigate => {
                if source.is_ipv6() {
                    return Err(FirewallError::Ipv4Only);
                }
                if from.is_empty() {
                    return Err(FirewallError::Interface);
                }
                let from = name(from)?;
                in_vdom(
                    &query.vdom,
                    &format!("diagnose firewall iprope lookup {source} {source_port} {target} {port} {protocol} {from}"),
                )
            }
            Self::Juniper => {
                if from.is_empty() || to.is_empty() {
                    return Err(FirewallError::Zones);
                }
                let (from, to) = (name(from)?, name(to)?);
                Ok(format!("show security match-policies from-zone {from} to-zone {to} source-ip {source} destination-ip {target} source-port {source_port} destination-port {port} protocol {protocol}"))
            }
            Self::Paloalto => {
                let mut command = "test security-policy-match".to_owned();
                for (word, zone) in [("from", from), ("to", to)] {
                    if !zone.is_empty() {
                        command += &format!(" {word} {}", name(zone)?);
                    }
                }
                // A port is always required; Palo Alto uses 80 for a ping as well.
                let (number, port) = match query.protocol {
                    Transport::Tcp => (6, port),
                    Transport::Udp => (17, port),
                    Transport::Icmp => (1, 80),
                };
                Ok(format!("{command} source {source} destination {target} destination-port {port} protocol {number}"))
            }
        }
    }

    /// What the firewall has said.
    pub fn read(self, output: &str) -> PolicyAnswer {
        match self {
            Self::Fortigate => read_fortigate(output),
            Self::Paloalto => read_paloalto(output),
            Self::Juniper => read_juniper(output),
        }
    }
}

/// What happens to the traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// A rule lets it through.
    Allow,
    /// A rule stops it.
    Deny,
    /// A rule matches, but the firewall does not say what it does.
    Matched,
    /// No rule matches.
    NoRule,
    /// The answer was not understood.
    Unclear,
}

/// The answer of a firewall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PolicyAnswer {
    /// What happens.
    pub verdict: Verdict,
    /// Name or number of the rule.
    pub rule: Option<String>,
    /// The action as the firewall calls it.
    pub action: Option<String>,
}

impl PolicyAnswer {
    fn without_rule(verdict: Verdict) -> Self {
        Self {
            verdict,
            rule: None,
            action: None,
        }
    }

    fn of(rule: &str, action: Option<&str>) -> Self {
        let verdict = match action {
            Some("allow" | "permit" | "permit-all") => Verdict::Allow,
            Some(
                "deny" | "deny-all" | "drop" | "reject" | "reset-client" | "reset-server"
                | "reset-both",
            ) => Verdict::Deny,
            _ => Verdict::Matched,
        };
        Self {
            verdict,
            rule: Some(rule.to_owned()),
            action: action.map(str::to_owned),
        }
    }
}

/// `<src [10.1.1.5-50000] dst [8.8.8.8-53] proto udp dev port2> matches policy id: 2`
fn read_fortigate(output: &str) -> PolicyAnswer {
    let id = output.lines().find_map(|line| {
        let (_, rest) = line.split_once("matches policy id:")?;
        rest.trim().parse::<u32>().ok()
    });
    match id {
        Some(0) => PolicyAnswer::without_rule(Verdict::NoRule),
        Some(id) => PolicyAnswer::of(&id.to_string(), None),
        None => PolicyAnswer::without_rule(Verdict::Unclear),
    }
}

/// `"Allow Out; index: 2" {`, then one line per property. No rule: a sentence on
/// old versions, nothing at all on newer ones.
fn read_paloalto(output: &str) -> PolicyAnswer {
    let output = output.trim();
    if output.is_empty() || output.eq_ignore_ascii_case("no rule matched") {
        return PolicyAnswer::without_rule(Verdict::NoRule);
    }
    let mut lines = output.lines().map(str::trim);
    let rule = lines.find_map(|line| line.strip_suffix('{'));
    let Some(rule) = rule else {
        return PolicyAnswer::without_rule(Verdict::Unclear);
    };
    let rule = rule.trim().trim_matches('"');
    let rule = rule.split("; index:").next().unwrap_or(rule);
    let action = lines
        .take_while(|line| !line.ends_with('{') && *line != "}")
        .find_map(|line| line.strip_prefix("action "))
        .map(|action| action.trim_end_matches(';').trim_matches('"'));
    PolicyAnswer::of(rule, action)
}

/// `Policy: p1, action-type: permit, State: enabled, Index: 4`
fn read_juniper(output: &str) -> PolicyAnswer {
    let found = output.lines().find_map(|line| {
        let (rule, rest) = line
            .trim()
            .strip_prefix("Policy: ")?
            .split_once(", action-type: ")?;
        Some((rule, rest.split(',').next().unwrap_or(rest).trim()))
    });
    match found {
        Some((rule, action)) => PolicyAnswer::of(rule, Some(action)),
        None => PolicyAnswer::without_rule(Verdict::Unclear),
    }
}

/// A rule of a FortiGate as its stored configuration has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredRule {
    /// Name, if it has one.
    pub name: Option<String>,
    /// `accept`, `deny`, …
    pub action: String,
    /// It is switched off.
    pub disabled: bool,
    /// The rule itself, without the lines around it.
    pub lines: Vec<String>,
}

/// Look policy `id` up in the output of `show`. `None` if it is not there or
/// not clear which VDOM is meant.
pub fn fortigate_rule(config: &str, vdom: &str, id: &str) -> Option<StoredRule> {
    // Open `config` blocks, each with its open `edit`.
    let mut open: Vec<(&str, Option<&str>)> = Vec::new();
    let mut in_text = false;
    let mut found: Vec<Vec<String>> = Vec::new();
    for line in config.lines() {
        let quotes = line.matches('"').count() - line.matches("\\\"").count();
        // Inside a text of several lines, such as a certificate.
        let was_text = in_text;
        in_text ^= quotes % 2 == 1;
        if was_text {
            continue;
        }
        let word = line.trim();
        if let Some(block) = word.strip_prefix("config ") {
            open.push((block, None));
        } else if word == "end" {
            open.pop();
        } else if let Some(entry) = word.strip_prefix("edit ") {
            let entry = entry.trim_matches('"');
            if let Some(block) = open.last_mut() {
                block.1 = Some(entry);
            }
            if is_rule(&open, vdom, id) {
                found.push(Vec::new());
            }
        } else if word == "next" {
            if let Some(block) = open.last_mut() {
                block.1 = None;
            }
        } else if is_rule(&open, vdom, id) {
            if let Some(rule) = found.last_mut() {
                rule.push(word.to_owned());
            }
        }
    }
    // The same number in several VDOMs: which one was asked is not known.
    let [lines] = <[Vec<String>; 1]>::try_from(found).ok()?;
    let value = |key: &str| {
        let line = lines
            .iter()
            .find_map(|line| line.strip_prefix("set ")?.strip_prefix(key));
        line.map(|value| value.trim().trim_matches('"').to_owned())
    };
    Some(StoredRule {
        name: value("name "),
        // `show` leaves out what is not changed, and a new rule denies.
        action: value("action ").unwrap_or_else(|| "deny".into()),
        disabled: value("status ").as_deref() == Some("disable"),
        lines,
    })
}

fn is_rule(open: &[(&str, Option<&str>)], vdom: &str, id: &str) -> bool {
    let vdom = vdom.trim();
    match open {
        [("firewall policy", Some(entry))] => *entry == id && vdom.is_empty(),
        [("vdom", Some(at)), ("firewall policy", Some(entry))] => {
            *entry == id && (vdom.is_empty() || vdom == *at)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> PolicyQuery {
        PolicyQuery {
            source: " 10.1.1.5".into(),
            source_port: 50000,
            destination: "192.0.2.9 ".into(),
            destination_port: 443,
            protocol: Transport::Tcp,
            from: "port2".into(),
            to: "untrust".into(),
            vdom: String::new(),
        }
    }

    #[test]
    fn each_firewall_is_asked_in_its_own_words() {
        assert_eq!(
            FirewallKind::Fortigate.command(&query()).unwrap(),
            "diagnose firewall iprope lookup 10.1.1.5 50000 192.0.2.9 443 tcp port2"
        );
        let vdom = PolicyQuery {
            vdom: "musteri".into(),
            ..query()
        };
        assert_eq!(
            FirewallKind::Fortigate.command(&vdom).unwrap(),
            "sudo musteri diagnose firewall iprope lookup 10.1.1.5 50000 192.0.2.9 443 tcp port2"
        );
        assert_eq!(
            FirewallKind::Paloalto.command(&query()).unwrap(),
            "test security-policy-match from port2 to untrust source 10.1.1.5 destination 192.0.2.9 destination-port 443 protocol 6"
        );
        assert_eq!(
            FirewallKind::Juniper.command(&query()).unwrap(),
            "show security match-policies from-zone port2 to-zone untrust source-ip 10.1.1.5 destination-ip 192.0.2.9 source-port 50000 destination-port 443 protocol tcp"
        );
        let ping = PolicyQuery {
            protocol: Transport::Icmp,
            destination_port: 0,
            from: "L3 Trust".into(),
            to: String::new(),
            ..query()
        };
        assert_eq!(
            FirewallKind::Paloalto.command(&ping).unwrap(),
            "test security-policy-match from \"L3 Trust\" source 10.1.1.5 destination 192.0.2.9 destination-port 80 protocol 1"
        );
    }

    #[test]
    fn nothing_but_the_question_gets_through() {
        use FirewallError as E;
        use FirewallKind::{Fortigate, Juniper, Paloalto};
        let with = |change: fn(&mut PolicyQuery)| {
            let mut query = query();
            change(&mut query);
            query
        };
        for (kind, query, error) in [
            (
                Fortigate,
                with(|q| q.source = "10.1.1.0/24".into()),
                E::Source,
            ),
            (
                Paloalto,
                with(|q| q.destination = "web01".into()),
                E::Destination,
            ),
            (
                Paloalto,
                with(|q| q.destination = "2001:db8::1".into()),
                E::Families,
            ),
            (
                Fortigate,
                with(|q| {
                    q.source = "2001:db8::2".into();
                    q.destination = "2001:db8::1".into();
                }),
                E::Ipv4Only,
            ),
            (Fortigate, with(|q| q.destination_port = 0), E::Port),
            (Juniper, with(|q| q.source_port = 0), E::Port),
            (Fortigate, with(|q| q.from.clear()), E::Interface),
            (Juniper, with(|q| q.to.clear()), E::Zones),
            (
                Juniper,
                with(|q| q.protocol = Transport::Icmp),
                E::TcpUdpOnly,
            ),
            (Fortigate, with(|q| q.from = "port2?".into()), E::Name),
            (Fortigate, with(|q| q.vdom = "a\nreboot".into()), E::Name),
            (Paloalto, with(|q| q.to = "a\" b".into()), E::Name),
            (Juniper, with(|q| q.from = "a | save x".into()), E::Name),
        ] {
            assert_eq!(kind.command(&query), Err(error), "{query:?}");
        }
    }

    #[test]
    fn answers_are_read() {
        let read = |kind: FirewallKind, text: &str| {
            let answer = kind.read(text);
            (answer.verdict, answer.rule, answer.action)
        };
        let some = |text: &str| Some(text.to_owned());
        use FirewallKind::{Fortigate, Juniper, Paloalto};
        let forti =
            "<src [10.1.1.5-50000] dst [192.0.2.9-443] proto tcp dev port2> matches policy id: ";
        assert_eq!(
            read(Fortigate, &format!("{forti}12")),
            (Verdict::Matched, some("12"), None)
        );
        assert_eq!(
            read(Fortigate, &format!("{forti}0")),
            (Verdict::NoRule, None, None)
        );
        for text in ["", "command parse error before 'firewall'"] {
            assert_eq!(read(Fortigate, text).0, Verdict::Unclear);
        }
        assert_eq!(
            read(
                Paloalto,
                "\n\"Allow Trust Out; index: 2\" {\n\tfrom trust;\n\tto untrust;\n\taction allow;\n\tterminal yes;\n}\n"
            ),
            (Verdict::Allow, some("Allow Trust Out"), some("allow"))
        );
        assert_eq!(
            read(Paloalto, "Trust.Untrust {\n  action deny;\n}"),
            (Verdict::Deny, some("Trust.Untrust"), some("deny"))
        );
        for text in ["", "\n", "No rule matched"] {
            assert_eq!(read(Paloalto, text).0, Verdict::NoRule);
        }
        assert_eq!(read(Paloalto, "Invalid syntax.").0, Verdict::Unclear);
        assert_eq!(
            read(
                Juniper,
                "node0:\nPolicy: p1, action-type: permit, State: enabled, Index: 4\n  Sequence number: 1"
            ),
            (Verdict::Allow, some("p1"), some("permit"))
        );
        assert_eq!(
            read(
                Juniper,
                "Policy: kapali, action-type: reject, State: enabled, Index: 5"
            )
            .0,
            Verdict::Deny
        );
        assert_eq!(
            read(Juniper, "syntax error, expecting <command>.").0,
            Verdict::Unclear
        );
    }

    #[test]
    fn a_rule_is_found_in_a_stored_configuration() {
        let rules = "config firewall policy\n    edit 7\n        set name \"web\"\n        set action accept\n        set comments \"iki\nend\nsatir\"\n        set status disable\n    next\n    edit 8\n        set name \"kapali\"\n    next\nend\n";
        let plain = format!("config system global\n    set alias \"x\"\nend\n{rules}");
        let rule = fortigate_rule(&plain, "", "7").unwrap();
        assert_eq!(
            (rule.name.as_deref(), rule.action.as_str(), rule.disabled),
            (Some("web"), "accept", true)
        );
        assert_eq!(rule.lines.len(), 4);
        assert_eq!(fortigate_rule(&plain, "", "8").unwrap().action, "deny");
        assert_eq!(fortigate_rule(&plain, "", "9"), None);
        // Without VDOMs in the text, the one asked about is not in it.
        assert_eq!(fortigate_rule(&plain, "musteri", "7"), None);

        let vdoms = format!(
            "config vdom\nedit root\nnext\nedit musteri\nnext\nend\nconfig vdom\nedit root\n{rules}end\nconfig vdom\nedit musteri\n{}end\n",
            rules.replace("web", "musteri-web").replace("edit 8", "edit 9")
        );
        let name = |vdom, id| fortigate_rule(&vdoms, vdom, id).and_then(|rule| rule.name);
        assert_eq!(name("musteri", "7").as_deref(), Some("musteri-web"));
        assert_eq!(name("root", "7").as_deref(), Some("web"));
        assert_eq!(name("", "7"), None, "it is in both");
        assert_eq!(name("", "9").as_deref(), Some("kapali"));
    }
}
