//! Which networks answer, so that a check of thousands of hosts does not wait
//! for every single host behind a VPN that is not connected.
//!
//! Of a network that has not answered lately only a few hosts are asked. When
//! none of them answers, the others are left alone for a while. No clock and no
//! network I/O in here; the caller passes the time.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use tokio::time::Instant;

/// A group of hosts that become unreachable together.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Network {
    /// The first three numbers of an IPv4 address.
    Small([u8; 3]),
    /// The first two numbers of an IPv4 address.
    Large([u8; 2]),
    /// The first 64 bits of an IPv6 address.
    V6([u16; 4]),
    /// Host names with the same ending; empty for names without a dot.
    Domain(String),
}

impl Network {
    /// Silent hosts, without one that answers, that make the network silent.
    /// One dead site must not speak for all others, so a large network needs
    /// the word of at least three small ones.
    fn scouts(&self) -> u32 {
        match self {
            Self::Large(_) => 12,
            _ => 4,
        }
    }
}

/// The networks `host` belongs to, the smallest first.
pub fn networks_of(host: &str) -> Vec<Network> {
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            let [a, b, c, _] = ip.octets();
            // This computer is not a network that can go away.
            if ip == Ipv4Addr::LOCALHOST {
                return Vec::new();
            }
            vec![Network::Small([a, b, c]), Network::Large([a, b])]
        }
        Ok(IpAddr::V6(ip)) => {
            let [a, b, c, d, ..] = ip.segments();
            vec![Network::V6([a, b, c, d])]
        }
        Err(_) => {
            let domain = host.split_once('.').map_or("", |(_, domain)| domain);
            vec![Network::Domain(domain.to_ascii_lowercase())]
        }
    }
}

/// Whether a host may be asked now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Ask it.
    Ask,
    /// Others of its network are being asked; their answers decide.
    Wait,
    /// Its network does not answer: leave it alone.
    Silent,
}

/// An answer speaks for its network for this long.
const TRUST: Duration = Duration::from_secs(60);
/// First and longest time a silent network is left alone.
const FIRST_REST: Duration = Duration::from_secs(60);
const LONGEST_REST: Duration = Duration::from_secs(300);

#[derive(Debug, Default)]
struct Record {
    answered_at: Option<Instant>,
    silent: u32,
    asking: u32,
    rest_until: Option<Instant>,
    rest: Duration,
}

/// What is known about the networks of the checked hosts.
#[derive(Debug, Default)]
pub struct Networks(HashMap<Network, Record>);

impl Networks {
    /// Whether a host of these networks may be asked. `Ask` counts it as being
    /// asked until [`Self::ended`].
    pub fn admit(&mut self, of: &[Network], now: Instant) -> Admission {
        let mut wait = false;
        for network in of {
            let Some(record) = self.0.get_mut(network) else {
                continue;
            };
            if record.rest_until.is_some_and(|until| now < until) {
                return Admission::Silent;
            }
            if record.rest_until.take().is_some() {
                // The rest is over: one host finds out whether it still holds.
                record.silent = network.scouts() - 1;
            }
            let trusted = record
                .answered_at
                .is_some_and(|at| now.duration_since(at) < TRUST);
            wait |= !trusted && record.silent + record.asking >= network.scouts();
        }
        if wait {
            return Admission::Wait;
        }
        self.asked(of);
        Admission::Ask
    }

    /// A host the user asked for is asked in any case.
    pub fn asked(&mut self, of: &[Network]) {
        for network in of {
            self.0.entry(network.clone()).or_default().asking += 1;
        }
    }

    /// Note how the check of a host ended; true = its network is silent now.
    pub fn ended(&mut self, of: &[Network], answered: bool, now: Instant) -> bool {
        let mut silent = false;
        for network in of {
            let record = self.0.entry(network.clone()).or_default();
            record.asking = record.asking.saturating_sub(1);
            if answered {
                *record = Record {
                    answered_at: Some(now),
                    asking: record.asking,
                    ..Record::default()
                };
                continue;
            }
            let trusted = record
                .answered_at
                .is_some_and(|at| now.duration_since(at) < TRUST);
            // A dead host says nothing about a network that has just answered.
            if trusted {
                continue;
            }
            record.silent = record.silent.saturating_add(1);
            if record.silent < network.scouts() {
                continue;
            }
            silent = true;
            if record.rest_until.is_none_or(|until| until <= now) {
                record.rest = (record.rest * 2).clamp(FIRST_REST, LONGEST_REST);
                record.rest_until = Some(now + record.rest);
            }
        }
        silent
    }

    /// Whether the hosts of this network are being left alone.
    pub fn is_silent(&self, network: &Network) -> bool {
        self.0.get(network).is_some_and(|r| r.rest_until.is_some())
    }

    /// The check of a host was stopped before it ended.
    pub fn stopped(&mut self, of: &[Network]) {
        for network in of {
            if let Some(record) = self.0.get_mut(network) {
                record.asking = record.asking.saturating_sub(1);
            }
        }
    }

    /// Ask again at once, for a check the user started.
    pub fn forget_silence(&mut self) {
        for record in self.0.values_mut() {
            record.silent = 0;
            record.rest_until = None;
            record.rest = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Ask `host`; when it may be asked, it ends as `answers` says.
    fn check(nets: &mut Networks, host: &str, answers: bool, now: Instant) -> Admission {
        let of = networks_of(host);
        let admission = nets.admit(&of, now);
        if admission == Admission::Ask {
            nets.ended(&of, answers, now);
        }
        admission
    }

    #[test]
    fn hosts_are_grouped_by_address_and_domain() {
        assert_eq!(
            networks_of("10.1.2.3"),
            [Network::Small([10, 1, 2]), Network::Large([10, 1])]
        );
        assert_eq!(networks_of("[fe80::1]"), networks_of("fe80::2"));
        assert_eq!(networks_of("a.Example.com"), networks_of("b.example.com"));
        assert_ne!(networks_of("nas"), networks_of("nas.example.com"));
        assert_eq!(networks_of("127.0.0.1"), []);
    }

    #[test]
    fn a_silent_network_is_left_alone_after_four_hosts() {
        let (mut nets, now) = (Networks::default(), Instant::now());
        for i in 1..=4 {
            assert_eq!(
                check(&mut nets, &format!("10.1.2.{i}"), false, now),
                Admission::Ask
            );
        }
        assert_eq!(check(&mut nets, "10.1.2.5", false, now), Admission::Silent);
        // Its neighbour has not been asked yet.
        assert_eq!(check(&mut nets, "10.1.3.1", false, now), Admission::Ask);
    }

    #[test]
    fn hosts_wait_while_the_first_ones_are_asked() {
        let (mut nets, now) = (Networks::default(), Instant::now());
        let of = networks_of("10.1.2.1");
        for _ in 0..4 {
            assert_eq!(nets.admit(&of, now), Admission::Ask);
        }
        assert_eq!(nets.admit(&of, now), Admission::Wait);
        nets.stopped(&of);
        assert_eq!(nets.admit(&of, now), Admission::Ask);
        assert_eq!(nets.admit(&of, now), Admission::Wait);
        nets.ended(&of, true, now);
        assert_eq!(nets.admit(&of, now), Admission::Ask);
    }

    #[test]
    fn a_large_network_is_silent_when_several_small_ones_are() {
        let (mut nets, now) = (Networks::default(), Instant::now());
        for i in 1..=12 {
            assert_eq!(
                check(&mut nets, &format!("10.1.{i}.1"), false, now),
                Admission::Ask
            );
        }
        assert_eq!(check(&mut nets, "10.1.99.1", false, now), Admission::Silent);
        assert_eq!(check(&mut nets, "10.2.1.1", false, now), Admission::Ask);
    }

    #[test]
    fn a_silent_network_is_tried_with_one_host_after_growing_rests() {
        let (mut nets, start) = (Networks::default(), Instant::now());
        for i in 1..=4 {
            check(&mut nets, &format!("10.1.2.{i}"), false, start);
        }
        let mut now = start;
        for rest in [60, 120, 240, 300, 300] {
            assert_eq!(
                check(&mut nets, "10.1.2.9", false, now + secs(rest - 1)),
                Admission::Silent
            );
            now += secs(rest);
            assert_eq!(check(&mut nets, "10.1.2.9", false, now), Admission::Ask);
            assert_eq!(check(&mut nets, "10.1.2.8", false, now), Admission::Silent);
        }
    }

    #[test]
    fn one_answer_opens_the_network() {
        let (mut nets, now) = (Networks::default(), Instant::now());
        for i in 1..=4 {
            check(&mut nets, &format!("10.1.2.{i}"), false, now);
        }
        // A click asks the host in any case.
        let of = networks_of("10.1.2.7");
        nets.asked(&of);
        assert!(!nets.ended(&of, true, now));
        // Dead hosts do not close a network that has just answered.
        for i in 10..40 {
            assert_eq!(
                check(&mut nets, &format!("10.1.2.{i}"), false, now),
                Admission::Ask
            );
        }
        // Later its silence counts again.
        for _ in 0..4 {
            check(&mut nets, "10.1.2.1", false, now + secs(61));
        }
        assert_eq!(
            check(&mut nets, "10.1.2.1", false, now + secs(61)),
            Admission::Silent
        );
    }

    #[test]
    fn a_check_the_user_starts_asks_again() {
        let (mut nets, now) = (Networks::default(), Instant::now());
        for i in 1..=4 {
            check(&mut nets, &format!("10.1.2.{i}"), false, now);
        }
        nets.forget_silence();
        assert_eq!(check(&mut nets, "10.1.2.5", false, now), Admission::Ask);
    }
}
