//! Logins of single devices and the rules that pick one for a connection.
//!
//! The list replaces a spreadsheet of `ip, host, user, password` rows. A row is
//! used only when its address is exactly the address of the connection, and its
//! user name and password always go together. When several users are left the
//! caller has to ask: passwords are never tried one after another, because that
//! locks accounts.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::protocol::Protocol;

/// Longest accepted host name.
const MAX_HOST: usize = 253;

/// What a login is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginProtocol {
    /// SSH and SFTP.
    Ssh,
    /// The web interface.
    Web,
    /// Remote Desktop.
    Rdp,
    /// VNC.
    Vnc,
}

impl LoginProtocol {
    /// The kind of login a connection of `protocol` needs.
    pub fn of(protocol: Protocol) -> Option<Self> {
        match protocol {
            Protocol::Ssh | Protocol::Sftp => Some(Self::Ssh),
            Protocol::Web => Some(Self::Web),
            Protocol::Rdp => Some(Self::Rdp),
            Protocol::Vnc => Some(Self::Vnc),
            Protocol::Telnet | Protocol::Serial => None,
        }
    }

    /// Read the text of a table cell.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_lowercase().as_str() {
            "ssh" | "ssh2" | "sftp" | "cli" => Self::Ssh,
            "web" | "http" | "https" | "gui" | "webgui" | "web gui" => Self::Web,
            "rdp" | "mstsc" => Self::Rdp,
            "vnc" => Self::Vnc,
            _ => return None,
        })
    }
}

/// Address of a device in its canonical spelling.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Address {
    /// IPv4 or IPv6 address.
    Ip(IpAddr),
    /// Host name, lower case and without a trailing dot.
    Name(String),
}

impl Address {
    /// Take the address out of a host field, `host:port` or a URL.
    pub fn parse(raw: &str) -> Option<Self> {
        let mut text = raw.trim();
        if let Some((_, rest)) = text.split_once("://") {
            text = rest;
        }
        text = text.split(['/', '?', '#']).next().unwrap_or_default();
        text = text.rsplit_once('@').map_or(text, |(_, host)| host).trim();
        let port_ok = |port: &str| port.chars().all(|c| c.is_ascii_digit());
        if let Some(rest) = text.strip_prefix('[') {
            let (address, tail) = rest.split_once(']')?;
            if !tail.is_empty() && !tail.strip_prefix(':').is_some_and(port_ok) {
                return None;
            }
            return address.parse().ok().map(Self::ip);
        }
        if let Ok(ip) = text.parse() {
            return Some(Self::ip(ip));
        }
        if let Some((host, port)) = text.split_once(':') {
            if !port_ok(port) {
                return None;
            }
            text = host;
        }
        if let Ok(ip) = text.parse() {
            return Some(Self::ip(ip));
        }
        let name = text.trim_end_matches('.').to_lowercase();
        let allowed = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
        // Digits and dots only: a mistyped address, not a name.
        let broken_ip = name.chars().all(|c| c.is_ascii_digit() || c == '.');
        if name.is_empty() || broken_ip || name.len() > MAX_HOST || !name.chars().all(allowed) {
            return None;
        }
        Some(Self::Name(name))
    }

    fn ip(ip: IpAddr) -> Self {
        Self::Ip(ip.to_canonical())
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ip(ip) => ip.fmt(f),
            Self::Name(name) => f.write_str(name),
        }
    }
}

/// One login of one device. The password is kept as an encrypted credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceLogin {
    /// Unique entry identifier.
    pub id: Uuid,
    /// IP address of the device.
    pub ip: Option<IpAddr>,
    /// Host name of the device, in canonical spelling.
    pub host: Option<String>,
    /// Connections it is for; `None` = all of them.
    pub protocol: Option<LoginProtocol>,
    /// User name; empty when the device only asks for a password.
    pub username: String,
}

/// Why an entry cannot be stored.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DeviceLoginError {
    /// Neither an IP address nor a host name was given.
    #[error("an IP address or a host name is required")]
    NoAddress,
    /// The text is no IP address or host name. Left out of the message, which is
    /// logged: a password may have been typed into the wrong field.
    #[error("not an IP address or host name")]
    BadAddress(String),
    /// The address already has this user for the same connections.
    #[error("the list already has this user for {0}")]
    Taken(String),
}

/// What makes an entry unique: address, purpose and user.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LoginKey {
    address: Address,
    protocol: Option<LoginProtocol>,
    username: String,
}

impl DeviceLogin {
    /// Clean up an entry and check its addresses. An address typed in the wrong
    /// one of the two fields is moved to the right one.
    pub fn checked(
        id: Uuid,
        ip: &str,
        host: &str,
        protocol: Option<LoginProtocol>,
        username: &str,
    ) -> Result<Self, DeviceLoginError> {
        let mut entry = Self {
            id,
            ip: None,
            host: None,
            protocol,
            username: username.trim().to_owned(),
        };
        for text in [ip, host]
            .map(str::trim)
            .into_iter()
            .filter(|t| !t.is_empty())
        {
            let bad = || DeviceLoginError::BadAddress(text.to_owned());
            match Address::parse(text).ok_or_else(bad)? {
                Address::Ip(ip) if entry.ip.is_none_or(|known| known == ip) => entry.ip = Some(ip),
                Address::Name(name) if entry.host.is_none() => entry.host = Some(name),
                // Two different addresses: which one is right is not guessed.
                _ => return Err(bad()),
            }
        }
        if entry.ip.is_none() && entry.host.is_none() {
            return Err(DeviceLoginError::NoAddress);
        }
        Ok(entry)
    }

    /// The address that identifies the device: its IP, else its name.
    pub fn address(&self) -> Address {
        match (&self.ip, &self.host) {
            (Some(ip), _) => Address::Ip(*ip),
            (None, host) => Address::Name(host.clone().unwrap_or_default()),
        }
    }

    /// See [`LoginKey`].
    pub fn key(&self) -> LoginKey {
        LoginKey {
            address: self.address(),
            protocol: self.protocol,
            username: self.username.clone(),
        }
    }

    /// The user name is a Proxmox API token (`user@realm!name`) and the password
    /// its secret. Nobody can log in to a terminal or a page with it.
    pub fn is_api_token(&self) -> bool {
        is_api_token(&self.username)
    }

    /// Whether the entry is for the device at `address`.
    pub fn is_for(&self, address: &Address) -> bool {
        match address {
            Address::Ip(ip) => self.ip == Some(*ip),
            Address::Name(name) => self.host.as_deref() == Some(name),
        }
    }
}

/// Whether `username` is the id of a Proxmox API token, `user@realm!name`.
pub fn is_api_token(username: &str) -> bool {
    let part =
        |s: &str| !s.is_empty() && !s.contains(['!', '@']) && !s.contains(char::is_whitespace);
    username
        .trim()
        .split_once('!')
        .is_some_and(|(user, token)| {
            part(token)
                && user
                    .rsplit_once('@')
                    .is_some_and(|(name, realm)| !name.is_empty() && part(realm))
        })
}

/// What the list has for a connection.
#[derive(Debug, PartialEq, Eq)]
pub enum DeviceMatch<'a> {
    /// No entry for this address and protocol.
    None,
    /// The entry to log in with.
    Found(&'a DeviceLogin),
    /// Several users and none is set on the connection: the person chooses.
    Choose(Vec<&'a DeviceLogin>),
    /// Only entries for other users than the one set on the connection.
    OtherUser(Vec<&'a DeviceLogin>),
}

/// Look up the login for a connection to `host`.
///
/// The address must be equal; a short name never stands for a full one, and a
/// name never for an address. Entries for the connection's protocol hide those
/// for all protocols. `username` is the user set on the connection or one of
/// its folders.
pub fn find_device_login<'a>(
    entries: &'a [DeviceLogin],
    host: &str,
    protocol: Protocol,
    username: Option<&str>,
) -> DeviceMatch<'a> {
    let (Some(address), Some(wanted)) = (Address::parse(host), LoginProtocol::of(protocol)) else {
        return DeviceMatch::None;
    };
    let of_device: Vec<_> = entries
        .iter()
        .filter(|e| e.is_for(&address) && !e.is_api_token())
        .collect();
    let with = |protocol: Option<LoginProtocol>| -> Vec<&DeviceLogin> {
        let same = of_device.iter().filter(|e| e.protocol == protocol);
        same.copied().collect()
    };
    let mut found = with(Some(wanted));
    if found.is_empty() {
        found = with(None);
    }
    if found.is_empty() {
        return DeviceMatch::None;
    }
    if let Some(user) = username.map(str::trim).filter(|u| !u.is_empty()) {
        // An entry without a user is the password of whoever logs in.
        let exact = |e: &&&DeviceLogin| e.username == user;
        let same = |e: &&&DeviceLogin| e.username.to_lowercase() == user.to_lowercase();
        let any = |e: &&&DeviceLogin| e.username.is_empty();
        let hit = found
            .iter()
            .find(exact)
            .or_else(|| found.iter().find(same))
            .or_else(|| found.iter().find(any));
        return match hit {
            Some(entry) => DeviceMatch::Found(entry),
            None => DeviceMatch::OtherUser(found),
        };
    }
    match found.as_slice() {
        [entry] => DeviceMatch::Found(entry),
        _ => DeviceMatch::Choose(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ip: &str, host: &str, protocol: Option<LoginProtocol>, user: &str) -> DeviceLogin {
        DeviceLogin::checked(Uuid::new_v4(), ip, host, protocol, user).unwrap()
    }

    fn find(list: &[DeviceLogin], host: &str, protocol: Protocol, user: &str) -> String {
        let users = |l: Vec<&DeviceLogin>| {
            let names: Vec<_> = l.iter().map(|e| e.username.as_str()).collect();
            names.join(",")
        };
        match find_device_login(list, host, protocol, Some(user)) {
            DeviceMatch::None => "-".into(),
            DeviceMatch::Found(e) => e.username.clone(),
            DeviceMatch::Choose(l) => format!("choose {}", users(l)),
            DeviceMatch::OtherUser(l) => format!("other {}", users(l)),
        }
    }

    #[test]
    fn addresses_are_compared_in_one_spelling() {
        let ip = |s: &str| Some(Address::Ip(s.parse().unwrap()));
        let name = |s: &str| Some(Address::Name(s.into()));
        assert_eq!(Address::parse(" 192.0.2.5 "), ip("192.0.2.5"));
        assert_eq!(Address::parse("192.0.2.5:8006"), ip("192.0.2.5"));
        assert_eq!(
            Address::parse("https://192.0.2.5:8006/#v1"),
            ip("192.0.2.5")
        );
        assert_eq!(
            Address::parse("https://a:b@fw.example/login"),
            name("fw.example")
        );
        assert_eq!(Address::parse("[2001:DB8::1]:22"), ip("2001:db8::1"));
        assert_eq!(Address::parse("2001:db8:0::1"), ip("2001:db8::1"));
        assert_eq!(Address::parse("::ffff:192.0.2.5"), ip("192.0.2.5"));
        assert_eq!(
            Address::parse("PVE-01.Example.com."),
            name("pve-01.example.com")
        );
        for bad in [
            "",
            "  ",
            "192.0.2",
            "192.0.2.300",
            "a b",
            "x:y",
            "[::1",
            "a\\b",
        ] {
            assert_eq!(Address::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn entries_are_cleaned() {
        let e = entry("", "192.0.2.5", None, " root ");
        assert_eq!((e.ip.is_some(), e.host.as_deref()), (true, None));
        assert_eq!(e.username, "root");
        let e = entry("PVE1", "", None, "");
        assert_eq!((e.ip, e.host.as_deref()), (None, Some("pve1")));
        let bad = |ip: &str, host: &str| {
            DeviceLogin::checked(Uuid::new_v4(), ip, host, None, "x").unwrap_err()
        };
        assert_eq!(bad(" ", ""), DeviceLoginError::NoAddress);
        assert_eq!(
            bad("192.0.2.x y", ""),
            DeviceLoginError::BadAddress("192.0.2.x y".into())
        );
        assert_eq!(
            bad("192.0.2.1", "192.0.2.2"),
            DeviceLoginError::BadAddress("192.0.2.2".into())
        );
    }

    #[test]
    fn only_the_exact_address_matches() {
        let list = [
            entry("192.0.2.5", "pve1", None, "root"),
            entry("", "fw.example", None, "admin"),
        ];
        assert_eq!(find(&list, "192.0.2.5", Protocol::Ssh, ""), "root");
        assert_eq!(
            find(&list, "https://192.0.2.5:8006", Protocol::Web, ""),
            "root"
        );
        assert_eq!(find(&list, "PVE1", Protocol::Ssh, ""), "root");
        assert_eq!(find(&list, "fw.example", Protocol::Ssh, ""), "admin");
        for other in [
            "192.0.2.50",
            "192.0.2.6",
            "pve1.example",
            "pve",
            "fw",
            "x.fw.example",
        ] {
            assert_eq!(find(&list, other, Protocol::Ssh, ""), "-", "{other}");
        }
        assert_eq!(find(&list, "192.0.2.5", Protocol::Telnet, ""), "-");
    }

    #[test]
    fn the_row_of_the_protocol_wins() {
        use LoginProtocol::{Ssh, Web};
        let list = [
            entry("192.0.2.5", "", Some(Ssh), "root"),
            entry("192.0.2.5", "", Some(Web), "root@pam"),
            entry("192.0.2.5", "", None, "admin"),
        ];
        assert_eq!(find(&list, "192.0.2.5", Protocol::Ssh, ""), "root");
        assert_eq!(find(&list, "192.0.2.5", Protocol::Sftp, ""), "root");
        assert_eq!(find(&list, "192.0.2.5", Protocol::Web, ""), "root@pam");
        assert_eq!(find(&list, "192.0.2.5", Protocol::Rdp, ""), "admin");
        assert_eq!(find(&list[1..2], "192.0.2.5", Protocol::Ssh, ""), "-");
    }

    #[test]
    fn api_tokens_are_no_logins() {
        for token in ["monitor@pve!rustremote", "a@corp@ldap!t1"] {
            assert!(is_api_token(token), "{token}");
        }
        for user in ["root@pam", "admin!", "a!b", "oper", "a@b!c d", "@pve!x"] {
            assert!(!is_api_token(user), "{user}");
        }
        let list = [
            entry("192.0.2.5", "", None, "root"),
            entry("192.0.2.5", "", Some(LoginProtocol::Web), "monitor@pve!x"),
        ];
        assert_eq!(find(&list, "192.0.2.5", Protocol::Web, ""), "root");
    }

    #[test]
    fn several_users_are_never_guessed() {
        let list = [
            entry("192.0.2.5", "", None, "root"),
            entry("192.0.2.5", "", None, "oper"),
        ];
        let of = |user: &str| find(&list, "192.0.2.5", Protocol::Ssh, user);
        assert_eq!(of(""), "choose root,oper");
        assert_eq!(of("OPER"), "oper");
        assert_eq!(of("ayse"), "other root,oper");
        // A password without a user belongs to the user of the connection.
        let only = [entry("192.0.2.5", "", None, "")];
        assert_eq!(find(&only, "192.0.2.5", Protocol::Vnc, "ayse"), "");
    }
}
