//! The addresses of an IP scan as typed: one subnet, never more than 256
//! addresses. Anything larger is refused here, before a single packet is sent.

use std::net::Ipv4Addr;

/// Shortest prefix that may be scanned.
const MIN_PREFIX: u32 = 24;

/// Why a text cannot be scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SubnetError {
    /// Not an address, a subnet or a range.
    #[error("not an IPv4 address, subnet or range")]
    Invalid,
    /// More than one subnet of 256 addresses.
    #[error("only one subnet of at most 256 addresses can be scanned")]
    TooLarge,
    /// Multicast, broadcast and the like: no host has such an address.
    #[error("hosts do not have such addresses")]
    NoHosts,
}

/// The addresses to scan, in ascending order; all of them share the first
/// three numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subnet {
    addresses: Vec<Ipv4Addr>,
}

impl Subnet {
    /// Read `10.1.2.x`, `10.1.2.*`, `10.1.2`, `10.1.2.0/24`,
    /// `10.1.2.0 255.255.255.0`, `10.1.2.20-60`, `10.1.2.20-10.1.2.60` or
    /// `10.1.2.3`. The network and broadcast address of a subnet are left out.
    pub fn parse(text: &str) -> Result<Self, SubnetError> {
        let text = text.trim();
        let (first, last) = if let Some((address, prefix)) = text.split_once('/') {
            let prefix = number(prefix.trim(), 32)?;
            block(address_of(address.trim())?, prefix)?
        } else if let Some((from, to)) = text.split_once('-') {
            range(address_of(from.trim())?, to.trim())?
        } else if let Some((address, mask)) = text.split_once(char::is_whitespace) {
            let mask = address_of(mask.trim())?.to_bits();
            let prefix = mask.leading_ones();
            if prefix + mask.trailing_zeros() != 32 {
                return Err(SubnetError::Invalid);
            }
            block(address_of(address)?, prefix)?
        } else {
            wildcard(text)?
        };
        // A range that holds a whole subnet is that subnet.
        let (first, last) = match (first & 0xff, last & 0xff) {
            (0, 0xff) => (first + 1, last - 1),
            _ => (first, last),
        };
        if [first, last].map(Ipv4Addr::from_bits).iter().any(no_host) {
            return Err(SubnetError::NoHosts);
        }
        Ok(Self {
            addresses: (first..=last).map(Ipv4Addr::from_bits).collect(),
        })
    }

    /// Every address, at least one and at most 254.
    pub fn addresses(&self) -> &[Ipv4Addr] {
        &self.addresses
    }

    /// Addresses of the internet and not of a private network.
    pub fn is_public(&self) -> bool {
        let ip = self.addresses[0];
        // 100.64.0.0/10 is for the networks of providers, some VPNs use it.
        let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
        !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || shared)
    }
}

fn no_host(ip: &Ipv4Addr) -> bool {
    // From 224.0.0.0 on: multicast, reserved, broadcast.
    ip.octets()[0] == 0 || ip.octets()[0] >= 224
}

fn number(text: &str, max: u32) -> Result<u32, SubnetError> {
    // `parse` alone would accept `+24`.
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(SubnetError::Invalid);
    }
    text.parse()
        .ok()
        .filter(|n| *n <= max)
        .ok_or(SubnetError::Invalid)
}

fn address_of(text: &str) -> Result<Ipv4Addr, SubnetError> {
    text.parse().map_err(|_| SubnetError::Invalid)
}

/// First and last address of `address/prefix` without network and broadcast.
fn block(address: Ipv4Addr, prefix: u32) -> Result<(u32, u32), SubnetError> {
    if prefix < MIN_PREFIX {
        return Err(SubnetError::TooLarge);
    }
    let size = 1u32 << (32 - prefix);
    let first = address.to_bits() & !(size - 1);
    let edge = u32::from(size > 2);
    // Without the edges first: 255.255.255.255 is the last number there is.
    Ok((first + edge, first + (size - 1) - edge))
}

fn range(from: Ipv4Addr, to: &str) -> Result<(u32, u32), SubnetError> {
    let first = from.to_bits();
    let last = if to.contains('.') {
        address_of(to)?.to_bits()
    } else {
        (first & !0xff) | number(to, 255)?
    };
    if last < first {
        return Err(SubnetError::Invalid);
    }
    if first >> 8 != last >> 8 {
        return Err(SubnetError::TooLarge);
    }
    Ok((first, last))
}

/// One address, or a subnet with `x` or `*` in place of its last number.
fn wildcard(text: &str) -> Result<(u32, u32), SubnetError> {
    let any = |part: &str| matches!(part, "x" | "X" | "*");
    let parts: Vec<&str> = text.split('.').collect();
    let fixed = parts.iter().take_while(|part| !any(part)).count();
    // Numbers first, wildcards only behind them.
    if parts.len() > 4 || !parts[fixed..].iter().all(|part| any(part)) {
        return Err(SubnetError::Invalid);
    }
    let mut octets = [0u8; 4];
    for (octet, part) in octets.iter_mut().zip(&parts[..fixed]) {
        *octet = number(part, 255)? as u8;
    }
    let address = Ipv4Addr::from(octets);
    match (fixed, parts.len()) {
        (4, _) => address_of(text).map(|ip| (ip.to_bits(), ip.to_bits())),
        (3, _) => block(address, 24),
        // `10.x`, `10.1.*.*`; a lone `10` or `10.1` is a typo.
        (_, len) if len > fixed => Err(SubnetError::TooLarge),
        _ => Err(SubnetError::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(text: &str) -> Result<(String, String, usize), SubnetError> {
        Subnet::parse(text).map(|net| {
            let all = net.addresses();
            (
                all[0].to_string(),
                all[all.len() - 1].to_string(),
                all.len(),
            )
        })
    }

    fn is(text: &str, first: &str, last: &str, count: usize) {
        assert_eq!(
            ends(text),
            Ok((first.into(), last.into(), count)),
            "{text:?}"
        );
    }

    #[test]
    fn one_subnet_in_every_spelling() {
        for text in [
            "192.168.1.x",
            " 192.168.1.* ",
            "192.168.1.X",
            "192.168.1",
            "192.168.1.0/24",
            "192.168.1.77 / 24",
            "192.168.1.0 255.255.255.0",
            "192.168.1.0-255",
            "192.168.1.0 - 192.168.1.255",
        ] {
            is(text, "192.168.1.1", "192.168.1.254", 254);
        }
    }

    #[test]
    fn smaller_pieces() {
        is("10.0.5.130/26", "10.0.5.129", "10.0.5.190", 62);
        is("10.0.5.4/31", "10.0.5.4", "10.0.5.5", 2);
        is("10.0.5.4/32", "10.0.5.4", "10.0.5.4", 1);
        is("10.0.5.20-60", "10.0.5.20", "10.0.5.60", 41);
        is("10.0.5.20-10.0.5.20", "10.0.5.20", "10.0.5.20", 1);
        is("10.0.5.9", "10.0.5.9", "10.0.5.9", 1);
        // Not the whole network 10: only this address.
        is("10.0.0.0", "10.0.0.0", "10.0.0.0", 1);
    }

    #[test]
    fn more_than_one_subnet_is_refused() {
        for text in [
            "10.0.0.0/8",
            "192.168.0.0/16",
            "192.168.100.0/23",
            "0.0.0.0/0",
            "10.0.0.0 255.0.0.0",
            "10.x",
            "192.168.x.x",
            "10.*.*.*",
            "x.x.x.x",
            "10.0.0.200-10.0.1.10",
            "10.0.0.0-10.255.255.255",
        ] {
            assert_eq!(ends(text), Err(SubnetError::TooLarge), "{text:?}");
        }
    }

    #[test]
    fn everything_else_is_no_subnet() {
        for text in [
            "",
            "x",
            "10",
            "10.1",
            "10.1.2.",
            "10.1.2.3.4",
            "10.1.2.256",
            "10.x.2.3",
            "10.1.x.3",
            "10.1.2.0/33",
            "10.1.2.0/+24",
            "10.1.2.0/",
            "10.1.2.0/24/24",
            "10.1.2.60-20",
            "10.1.2.20-256",
            "10.1.2.20-",
            "10.1.2.0 255.0.255.0",
            "10.1.2.x-20",
            "srv-1",
            "2001:db8::/120",
        ] {
            let found = ends(text);
            // A lone wildcard stands for every network there is.
            let expected = if text == "x" {
                SubnetError::TooLarge
            } else {
                SubnetError::Invalid
            };
            assert_eq!(found, Err(expected), "{text:?}");
        }
    }

    #[test]
    fn addresses_without_hosts() {
        for text in [
            "224.0.0.x",
            "255.255.255.255",
            "255.255.255.0/24",
            "0.0.0.0",
        ] {
            assert_eq!(ends(text), Err(SubnetError::NoHosts), "{text:?}");
        }
    }

    #[test]
    fn private_and_public() {
        let public = |text| Subnet::parse(text).unwrap().is_public();
        for text in [
            "10.1.2.x",
            "172.31.0.x",
            "192.168.1.x",
            "127.0.0.x",
            "100.64.1.x",
        ] {
            assert!(!public(text), "{text}");
        }
        for text in ["172.32.0.x", "100.128.1.x", "8.8.8.8", "192.0.2.x"] {
            assert!(public(text), "{text}");
        }
    }
}
