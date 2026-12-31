//! What an address says about the way to it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `host` is this computer itself, so that nothing crosses a network.
pub fn is_this_computer(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    let ip = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    host.eq_ignore_ascii_case("localhost")
        || ip
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

/// Whether a typed host is meant as an IP address but is none: `10.8.0.298`,
/// `10,8,0,5`, `2001:db8::g`. It can be a web address or have a port. Host names
/// stay free, no name consists of numbers and dots. Like `brokenIp` in address.ts.
pub fn broken_ip(host: &str) -> bool {
    let text = host.trim();
    let text = text.split_once("://").map_or(text, |(_, rest)| rest);
    let text = text.split(['/', '?', '#']).next().unwrap_or_default();
    let text = text.rsplit_once('@').map_or(text, |(_, host)| host);
    let broken_v6 = |ip: &str| {
        let ip = ip.split_once('%').map_or(ip, |(ip, _zone)| ip);
        ip.parse::<Ipv6Addr>().is_err()
    };
    if let Some((ip, _port)) = text.strip_prefix('[').and_then(|t| t.split_once(']')) {
        return if ip.contains(':') {
            broken_v6(ip)
        } else {
            broken_v4(ip)
        };
    }
    match text.split_once(':') {
        Some((_, rest)) if rest.contains(':') => broken_v6(text),
        Some((host, _port)) => broken_v4(host),
        None => broken_v4(text),
    }
}

fn broken_v4(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit())
        && text.contains(['.', ','])
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',') || c.is_whitespace())
        && text.trim().parse::<Ipv4Addr>().is_err()
}

#[cfg(test)]
mod tests {
    use super::{broken_ip, is_this_computer};

    #[test]
    fn mistyped_addresses_are_told_from_names() {
        for bad in [
            "10.8.0.298",
            " 256.1.1.1 ",
            "10.8.0",
            "10.8.0.5.1",
            "10.8.0.",
            "10..0.5",
            "10,8,0,5",
            "10.8.0. 5",
            "10.8.0.298:22",
            "https://10.8.0.298:8443/x",
            "https://admin@10.8.0.298",
            "2001:db8::g",
            "2001:db8::1::2",
            "[2001:db8::g]:22",
        ] {
            assert!(broken_ip(bad), "{bad}");
        }
        for good in [
            "",
            "10.8.0.29",
            " 10.8.0.29 ",
            "0.0.0.0",
            "10.8.0.29:22",
            "https://10.8.0.29:8443/a.b?x=1.2",
            "2001:db8::1",
            "::1",
            "[2001:db8::1]:22",
            "fe80::1%eth0",
            "::ffff:10.0.0.1",
            "srv",
            "srv-01.example.com",
            "10.8.0.298.example.com",
            "3com.example",
            "1e100.net",
            "https://fw.example.com:4443/login",
            "COM3",
            "/dev/ttyUSB0",
        ] {
            assert!(!broken_ip(good), "{good}");
        }
    }

    #[test]
    fn loopback_and_network_addresses_are_told_apart() {
        for here in [
            "127.0.0.1",
            "127.8.0.1",
            "::1",
            "[::1]",
            "localhost",
            "LOCALHOST.",
        ] {
            assert!(is_this_computer(here), "{here}");
        }
        for away in [
            "192.0.2.5",
            "10.0.0.1",
            "0.0.0.0",
            "fe80::1",
            "srv",
            "localhost.example.org",
            "127.0.0.1.example.org",
            "",
        ] {
            assert!(!is_this_computer(away), "{away}");
        }
    }
}
