//! What an address says about the way to it.

use std::net::IpAddr;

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

#[cfg(test)]
mod tests {
    use super::is_this_computer;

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
