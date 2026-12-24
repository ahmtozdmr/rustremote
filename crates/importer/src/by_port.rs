//! Protocols for hosts whose file names none RustRemote has: a RAW connection
//! of mRemoteNG, or a CSV row with a port and no protocol.
//!
//! A known port decides. For the others the person chooses, once per port:
//! asking per host would not work in a list of thousands.

use std::collections::BTreeMap;

use rustremote_core::protocol::Protocol;
use serde::{Deserialize, Serialize};

/// What a host with only a port becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortTarget {
    /// SSH terminal; also what an undecided port becomes.
    Ssh,
    /// Remote desktop.
    Rdp,
    /// VNC.
    Vnc,
    /// Web page over `http://`.
    Http,
    /// Web page over `https://`.
    Https,
}

/// The person's choice per port; 0 stands for hosts without a port.
pub type PortChoices = BTreeMap<u16, PortTarget>;

/// The hosts of one port that came without a usable protocol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PortGroup {
    /// Port, or 0 when the file has none either.
    pub port: u16,
    /// What these hosts become.
    pub target: PortTarget,
    /// The port says what it is; otherwise the person should choose.
    pub known: bool,
    /// How many hosts.
    pub hosts: usize,
    /// Names of the first few, to recognise them.
    pub names: Vec<String>,
}

/// Names kept per group.
const NAMES: usize = 5;

/// Collects the groups while a file is read.
pub(crate) struct ByPort<'a> {
    choices: &'a PortChoices,
    groups: BTreeMap<u16, PortGroup>,
}

impl<'a> ByPort<'a> {
    pub(crate) fn new(choices: &'a PortChoices) -> Self {
        Self {
            choices,
            groups: BTreeMap::new(),
        }
    }

    /// Decide for the host `name` and count it.
    pub(crate) fn decide(&mut self, port: Option<u16>, name: &str) -> PortTarget {
        let port = port.unwrap_or(0);
        let group = self.groups.entry(port).or_insert_with(|| {
            let known = PortTarget::of_port(port);
            PortGroup {
                port,
                target: (self.choices.get(&port).copied())
                    .or(known)
                    .unwrap_or(PortTarget::Ssh),
                known: known.is_some(),
                hosts: 0,
                names: Vec::new(),
            }
        });
        group.hosts += 1;
        if group.names.len() < NAMES {
            group.names.push(name.to_owned());
        }
        group.target
    }

    /// Undecided ports first, then by number of hosts.
    pub(crate) fn finish(self) -> Vec<PortGroup> {
        let mut groups: Vec<_> = self.groups.into_values().collect();
        groups.sort_by_key(|g| (g.known, std::cmp::Reverse(g.hosts)));
        groups
    }
}

impl PortTarget {
    /// What a well-known port says; `None` when it says nothing sure. Port 23
    /// is left open on purpose: Telnet cannot be connected.
    fn of_port(port: u16) -> Option<Self> {
        Some(match port {
            22 => Self::Ssh,
            3389 => Self::Rdp,
            5900..=5909 => Self::Vnc,
            80 | 8080 => Self::Http,
            // The others: Proxmox VE and Backup, Nutanix Prism, vCenter, firewalls.
            443 | 4443 | 8006 | 8007 | 8443 | 9440 | 9443 | 10443 => Self::Https,
            _ => return None,
        })
    }

    /// Protocol of the host.
    pub(crate) fn protocol(self) -> Protocol {
        match self {
            Self::Ssh => Protocol::Ssh,
            Self::Rdp => Protocol::Rdp,
            Self::Vnc => Protocol::Vnc,
            Self::Http | Self::Https => Protocol::Web,
        }
    }

    /// Address of the host: a web page needs its scheme and port in it.
    pub(crate) fn host(self, host: &str, port: Option<u16>) -> String {
        let (scheme, default_port) = match self {
            Self::Http => ("http", 80),
            Self::Https => ("https", 443),
            _ => return host.to_owned(),
        };
        if host.is_empty() || host.contains("://") {
            return host.to_owned();
        }
        let bare_v6 = host.parse::<std::net::Ipv6Addr>().is_ok();
        let host = if bare_v6 {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        web_url(scheme, &host, port, default_port)
    }
}

/// `scheme://host`, with the port unless it is the usual one.
pub(crate) fn web_url(scheme: &str, host: &str, port: Option<u16>, default_port: u16) -> String {
    match port {
        Some(p) if p != default_port => format!("{scheme}://{host}:{p}"),
        _ => format!("{scheme}://{host}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ports_decide_and_the_rest_waits_for_the_person() {
        for (port, target) in [
            (22, Some(PortTarget::Ssh)),
            (3389, Some(PortTarget::Rdp)),
            (5901, Some(PortTarget::Vnc)),
            (80, Some(PortTarget::Http)),
            (8443, Some(PortTarget::Https)),
            (23, None),
            (4001, None),
            (0, None),
        ] {
            assert_eq!(PortTarget::of_port(port), target, "{port}");
        }
    }

    #[test]
    fn a_choice_wins_and_thousands_of_hosts_stay_one_group_per_port() {
        let choices = PortChoices::from([(4001, PortTarget::Rdp), (22, PortTarget::Https)]);
        let mut ports = ByPort::new(&choices);
        for i in 0..5000 {
            assert_eq!(ports.decide(Some(22), &format!("h{i}")), PortTarget::Https);
        }
        assert_eq!(ports.decide(Some(4001), "console"), PortTarget::Rdp);
        assert_eq!(ports.decide(Some(4002), "other"), PortTarget::Ssh);
        let groups = ports.finish();
        let short: Vec<_> = (groups.iter())
            .map(|g| (g.port, g.hosts, g.known, g.names.len()))
            .collect();
        assert_eq!(
            short,
            [
                (4001, 1, false, 1),
                (4002, 1, false, 1),
                (22, 5000, true, 5)
            ]
        );
    }

    #[test]
    fn a_web_page_gets_scheme_and_port() {
        for (target, host, port, url) in [
            (
                PortTarget::Https,
                "10.0.0.1",
                Some(8443),
                "https://10.0.0.1:8443",
            ),
            (PortTarget::Http, "10.0.0.1", Some(80), "http://10.0.0.1"),
            (
                PortTarget::Https,
                "2001:db8::5",
                Some(8006),
                "https://[2001:db8::5]:8006",
            ),
            (PortTarget::Https, "http://pve", Some(8006), "http://pve"),
            (PortTarget::Https, "", Some(8006), ""),
            (PortTarget::Ssh, "10.0.0.1", Some(8443), "10.0.0.1"),
        ] {
            assert_eq!(target.host(host, port), url);
        }
    }
}
