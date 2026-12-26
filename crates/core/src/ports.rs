//! Parsing of user-typed TCP port lists (`22, 80, 8000-8010`).

use std::ops::RangeInclusive;

/// Most ports accepted in one list.
pub const MAX_PORTS: usize = 64;

/// Why a port list was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PortListError {
    /// Nothing was typed.
    #[error("no port was given")]
    Empty,
    /// Entries that are neither a number from 1 to 65535 nor a range of them.
    #[error("not a port (1-65535): {0}")]
    Invalid(String),
    /// More than [`MAX_PORTS`] different ports.
    #[error("too many ports (at most {MAX_PORTS})")]
    TooMany,
}

/// One port, from 1 to 65535.
fn parse_port(text: &str) -> Option<u16> {
    // `parse` alone would accept `+22`.
    text.chars()
        .all(|c| c.is_ascii_digit())
        .then(|| text.parse::<u16>().ok())
        .flatten()
        .filter(|port| *port > 0)
}

/// `8000-8010` with both ends, or a single port as a range of one.
fn parse_range(text: &str) -> Option<RangeInclusive<u16>> {
    let (first, last) = text.split_once('-').unwrap_or((text, text));
    let (first, last) = (parse_port(first)?, parse_port(last)?);
    (first <= last).then_some(first..=last)
}

/// Parse ports and ranges (`8000-8010`) separated by commas, semicolons or
/// spaces. Repeated ports are dropped, the typed order is kept.
pub fn parse_ports(text: &str) -> Result<Vec<u16>, PortListError> {
    let mut ports = Vec::new();
    let mut invalid = Vec::new();
    let mut too_many = false;
    for part in text
        .split(|c: char| matches!(c, ',' | ';') || c.is_whitespace())
        .filter(|p| !p.is_empty())
    {
        let Some(range) = parse_range(part) else {
            invalid.push(part.chars().take(20).collect::<String>());
            continue;
        };
        for port in range {
            if ports.contains(&port) {
                continue;
            }
            // `1-65535` is not written out first.
            if ports.len() == MAX_PORTS {
                too_many = true;
                break;
            }
            ports.push(port);
        }
    }
    if !invalid.is_empty() {
        invalid.truncate(5);
        return Err(PortListError::Invalid(invalid.join(", ")));
    }
    if ports.is_empty() {
        return Err(PortListError::Empty);
    }
    if too_many {
        return Err(PortListError::TooMany);
    }
    Ok(ports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_single_and_multiple_ports_and_drops_repeats() {
        assert_eq!(parse_ports("22"), Ok(vec![22]));
        assert_eq!(
            parse_ports(" 22, 80,443 ;3389 22,,80 "),
            Ok(vec![22, 80, 443, 3389])
        );
        assert_eq!(parse_ports("1 65535"), Ok(vec![1, 65535]));
    }

    #[test]
    fn refuses_empty_out_of_range_and_text() {
        assert_eq!(parse_ports(" , "), Err(PortListError::Empty));
        for bad in ["0", "65536", "-1", "+22", "abc", "22a", "99999999999"] {
            assert_eq!(
                parse_ports(&format!("80, {bad}")),
                Err(PortListError::Invalid(bad.into())),
                "{bad}"
            );
        }
        assert_eq!(
            parse_ports("x, 80, 70000"),
            Err(PortListError::Invalid("x, 70000".into()))
        );
    }

    #[test]
    fn accepts_ranges_among_single_ports() {
        assert_eq!(
            parse_ports("22, 8000-8003 443,8002-8004"),
            Ok(vec![22, 8000, 8001, 8002, 8003, 443, 8004])
        );
        assert_eq!(parse_ports("80-80"), Ok(vec![80]));
        assert_eq!(parse_ports("65534-65535"), Ok(vec![65534, 65535]));
        for bad in [
            "8010-8000",
            "80-",
            "-80",
            "1-2-3",
            "0-5",
            "80-65536",
            "a-b",
            "-",
        ] {
            assert_eq!(
                parse_ports(bad),
                Err(PortListError::Invalid(bad.into())),
                "{bad}"
            );
        }
        assert_eq!(parse_ports("1-64").map(|p| p.len()), Ok(MAX_PORTS));
        assert_eq!(parse_ports("1-65"), Err(PortListError::TooMany));
        assert_eq!(parse_ports("1-65535"), Err(PortListError::TooMany));
        assert_eq!(parse_ports("1-64, 1-64"), Ok((1..=64).collect()));
    }

    #[test]
    fn limits_the_number_of_different_ports() {
        let list = |n: usize| (1..=n).map(|p| p.to_string()).collect::<Vec<_>>().join(",");
        assert_eq!(
            parse_ports(&list(MAX_PORTS)).map(|p| p.len()),
            Ok(MAX_PORTS)
        );
        assert_eq!(
            parse_ports(&list(MAX_PORTS + 1)),
            Err(PortListError::TooMany)
        );
    }
}
