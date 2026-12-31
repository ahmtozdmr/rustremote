//! Rules for opening Windows shares (`\\host\c$`): cleaning of host and share
//! names, login names to try, order of attempts and meaning of Windows errors.

use std::net::Ipv6Addr;

use crate::address::broken_ip;

/// `NO_ERROR`
pub const NO_ERROR: u32 = 0;
/// `ERROR_ALREADY_ASSIGNED`: the connection is there already.
pub const ERROR_ALREADY_ASSIGNED: u32 = 85;
/// `ERROR_SESSION_CREDENTIAL_CONFLICT`: connected to this server as another user.
pub const ERROR_SESSION_CREDENTIAL_CONFLICT: u32 = 1219;
/// `ERROR_LOGON_FAILURE`
pub const ERROR_LOGON_FAILURE: u32 = 1326;
/// `ERROR_ACCOUNT_DISABLED`
pub const ERROR_ACCOUNT_DISABLED: u32 = 1331;

/// Longest share name Windows accepts.
const MAX_SHARE: usize = 80;
const MAX_HOST: usize = 253;

/// Why a share could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SmbError {
    /// The address cannot be used in a UNC path.
    #[error("not a host name or address for a Windows share")]
    BadHost,
    /// The share name has characters Windows does not allow.
    #[error("not a valid share name")]
    BadShare,
    /// The TCP check failed, so Windows was not asked at all.
    #[error("TCP port 445 (SMB) of {host} cannot be reached: {reason}")]
    PortClosed {
        /// Tested host.
        host: String,
        /// Reason of the failed connection.
        reason: String,
    },
    /// Switched off in the settings.
    #[error("Windows shares are switched off in the settings")]
    Off,
    /// Encryption is required, and the connection has none.
    #[error("{target}: the connection is not encrypted")]
    NotEncrypted {
        /// UNC path.
        target: String,
    },
    /// Encryption is required, and Windows could not connect with it.
    #[error("{target}: no encrypted connection, Windows error {code}. {system}")]
    EncryptionFailed {
        /// UNC path.
        target: String,
        /// Win32 error code.
        code: u32,
        /// Text of the system for this code; may be empty.
        system: String,
    },
    /// Encryption is asked for share by share, so all shares at once cannot be opened.
    #[error("encryption is required: open one share, not all of them")]
    OneShare,
    /// Not in a share that was opened for copying.
    #[error("{0} is not in an open share")]
    NotOpen(String),
    /// The file would replace itself.
    #[error("source and target are the same file")]
    SameFile,
    /// Windows refused the connection.
    #[error("{target}: Windows error {code}. {system}")]
    Failed {
        /// What the code means for the user.
        failure: SmbFailure,
        /// UNC path.
        target: String,
        /// Win32 error code.
        code: u32,
        /// Text of the system for this code; may be empty.
        system: String,
    },
}

/// Meaning of a Win32 error code of `WNetAddConnection2W`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmbFailure {
    /// Wrong user name or password.
    Logon,
    /// The account is disabled, locked, expired or restricted.
    Account,
    /// Connected to this server as another user.
    Conflict,
    /// No permission for the share.
    Denied,
    /// No permission for an administrative share (`C$`, `ADMIN$`).
    DeniedAdmin,
    /// The server has no such share.
    NotFound,
    /// The server only speaks SMB 1.
    Smb1,
    /// Anything else.
    Other,
}

impl SmbFailure {
    /// Classify `code`, returned for `share`.
    pub fn from_code(code: u32, share: &Share) -> Self {
        match code {
            86 | ERROR_LOGON_FAILURE | 2202 => Self::Logon,
            1327..=1330 | ERROR_ACCOUNT_DISABLED | 1385 | 1793 | 1907 | 1909 => Self::Account,
            ERROR_SESSION_CREDENTIAL_CONFLICT => Self::Conflict,
            5 if share.is_admin() => Self::DeniedAdmin,
            5 => Self::Denied,
            53 | 67 => Self::NotFound,
            384 => Self::Smb1,
            _ => Self::Other,
        }
    }
}

/// A host in the two spellings needed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmbHost {
    /// For the TCP check.
    pub address: String,
    /// For UNC paths; differs for IPv6, where `:` is not allowed.
    pub unc: String,
}

impl SmbHost {
    /// Take the host out of an address, a `host:port` or a URL.
    pub fn parse(raw: &str) -> Result<Self, SmbError> {
        let mut text = raw.trim();
        if let Some((_, rest)) = text.split_once("://") {
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            text = &rest[..end];
            text = text.rsplit_once('@').map_or(text, |(_, host)| host);
        } else if let Some((host, _path)) = text.split_once('/') {
            text = host;
        }
        let port_ok = |port: &str| port.chars().all(|c| c.is_ascii_digit());
        if let Some(rest) = text.strip_prefix('[') {
            let (address, tail) = rest.split_once(']').ok_or(SmbError::BadHost)?;
            if !tail.is_empty() && !tail.strip_prefix(':').is_some_and(port_ok) {
                return Err(SmbError::BadHost);
            }
            return Self::ipv6(address).ok_or(SmbError::BadHost);
        }
        if let Some(host) = Self::ipv6(text) {
            return Ok(host);
        }
        if let Some((host, port)) = text.split_once(':') {
            if !port_ok(port) {
                return Err(SmbError::BadHost);
            }
            text = host;
        }
        // A list of what is allowed: it also keeps out `.` and `?` (device
        // paths) and `@` (WebDAV: `\\host@SSL\share`).
        let allowed = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
        if text.is_empty()
            || text.len() > MAX_HOST
            || text.starts_with(['.', '-'])
            || text.contains("..")
            || !text.chars().all(allowed)
            || broken_ip(text)
        {
            return Err(SmbError::BadHost);
        }
        Ok(Self {
            address: text.to_owned(),
            unc: text.to_owned(),
        })
    }

    fn ipv6(text: &str) -> Option<Self> {
        let (address, zone) = match text.split_once('%') {
            Some((address, zone)) => (address, Some(zone)),
            None => (text, None),
        };
        address.parse::<Ipv6Addr>().ok()?;
        if zone.is_some_and(|z| z.is_empty() || !z.chars().all(|c| c.is_ascii_alphanumeric())) {
            return None;
        }
        // Notation Windows defines for UNC paths, resolved without DNS.
        let name = text.replace(':', "-").replace('%', "s");
        Some(Self {
            address: text.to_owned(),
            unc: format!("{name}.ipv6-literal.net"),
        })
    }
}

/// What to open on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Share {
    /// The list of all shares (`\\host`).
    Root,
    /// One share.
    Named(String),
}

impl Share {
    /// Check a share name; empty or `ROOT` stands for all shares.
    pub fn parse(raw: &str) -> Result<Self, SmbError> {
        let name = raw.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("ROOT") {
            return Ok(Self::Root);
        }
        let forbidden = |c: char| c.is_control() || "\\/\"'[]:|<>+=;,*?".contains(c);
        if name == "."
            || name.contains("..")
            || name.chars().count() > MAX_SHARE
            || name.chars().any(forbidden)
        {
            return Err(SmbError::BadShare);
        }
        Ok(Self::Named(name.to_owned()))
    }

    /// Whether only administrators may open it (`C$`, `ADMIN$`).
    fn is_admin(&self) -> bool {
        matches!(self, Self::Named(name) if name.ends_with('$'))
    }

    /// Path to log in to. Listing the shares needs a login to `IPC$`.
    pub fn login_path(&self, host: &SmbHost) -> String {
        match self {
            Self::Root => format!(r"\\{}\IPC$", host.unc),
            Self::Named(name) => format!(r"\\{}\{name}", host.unc),
        }
    }

    /// Path for File Explorer.
    pub fn explorer_path(&self, host: &SmbHost) -> String {
        match self {
            Self::Root => format!(r"\\{}", host.unc),
            Self::Named(_) => self.login_path(host),
        }
    }
}

/// The share a UNC path is in: `\\\\host\\share`. None for `\\\\host` alone and
/// for any other path; `..` is not followed but refused.
pub fn share_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(r"\\")?;
    let mut parts = rest.split('\\');
    let (host, share) = (parts.next()?, parts.next()?);
    if host.is_empty()
        || matches!(host, "." | "?")
        || Share::parse(share).ok()? == Share::Root
        || path.contains('/')
        || parts.any(|part| part == "..")
    {
        return None;
    }
    Some(&path[..2 + host.len() + 1 + share.len()])
}

/// Login names to try, in this order.
///
/// A name without a domain means an account of the server first. The plain
/// name, which Windows may complete with this computer's domain, comes second.
pub fn login_names(host: &SmbHost, domain: Option<&str>, username: &str) -> Vec<String> {
    let user = username.trim();
    let domain = domain.map(str::trim).filter(|d| !d.is_empty());
    let local = |name: &str| format!(r"{}\{}", host.unc, name.trim());
    // `.` would be this computer, not the server.
    if let Some(name) = user.strip_prefix(r".\") {
        return vec![local(name)];
    }
    match domain {
        Some(".") => vec![local(user)],
        // user@domain already names its domain.
        Some(_) if user.contains('@') => vec![user.to_owned()],
        // As in RDP, the domain field wins over the one in the user name.
        Some(domain) => {
            let name = user.split_once('\\').map_or(user, |(_, name)| name);
            vec![format!(r"{domain}\{name}")]
        }
        None if user.contains(['\\', '@']) => vec![user.to_owned()],
        None => vec![local(user), user.to_owned()],
    }
}

/// Connect with the first of `names` that works; returns the last error code.
///
/// `connect` tries one name. `release` closes idle connections to the server
/// and is called once, on the first credential conflict. The next name is only
/// tried when the account does not exist or is disabled, or when the server is
/// already connected: that session may belong to the next name, and Windows
/// decides this without asking the server.
pub fn connect_first<N>(
    names: &[N],
    mut connect: impl FnMut(&N) -> u32,
    mut release: impl FnMut(),
) -> u32 {
    let mut released = false;
    let mut code = NO_ERROR;
    for name in names {
        code = connect(name);
        if code == ERROR_SESSION_CREDENTIAL_CONFLICT && !released {
            released = true;
            release();
            code = connect(name);
        }
        match code {
            NO_ERROR | ERROR_ALREADY_ASSIGNED => return NO_ERROR,
            ERROR_LOGON_FAILURE | ERROR_ACCOUNT_DISABLED | ERROR_SESSION_CREDENTIAL_CONFLICT => {}
            _ => return code,
        }
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(raw: &str) -> SmbHost {
        SmbHost::parse(raw).unwrap()
    }

    #[test]
    fn host_is_taken_out_of_addresses_and_urls() {
        for (raw, expected) in [
            ("srv01", "srv01"),
            (" 192.0.2.7 ", "192.0.2.7"),
            ("srv_1.firma.local:3389", "srv_1.firma.local"),
            ("https://srv.firma.local:8443/login?x=1", "srv.firma.local"),
            ("https://admin:p%40w@srv.firma.local", "srv.firma.local"),
            ("srv/yol", "srv"),
            ("sunucuğ", "sunucuğ"),
        ] {
            assert_eq!(host(raw).unc, expected, "{raw}");
            assert_eq!(host(raw).address, expected, "{raw}");
        }
    }

    #[test]
    fn ipv6_gets_the_unc_spelling() {
        for raw in [
            "2001:db8::1",
            "[2001:db8::1]:3389",
            "https://[2001:db8::1]/",
        ] {
            assert_eq!(host(raw).address, "2001:db8::1");
            assert_eq!(host(raw).unc, "2001-db8--1.ipv6-literal.net");
        }
        assert_eq!(host("fe80::1%3").unc, "fe80--1s3.ipv6-literal.net");
    }

    #[test]
    fn unsafe_hosts_are_refused() {
        for raw in [
            "",
            "  ",
            "https://",
            "a b",
            r"\\srv",
            r"srv\c$",
            r"https://srv\c$",
            "//srv",
            "srv\"",
            "srv'",
            "srv\nx",
            "srv\0",
            ".",
            "?",
            "..",
            "a..b",
            "-srv",
            "srv@SSL",
            "srv,/root",
            "srv:abc",
            "[2001:db8::1",
            "[2001:db8::1]x",
            "[srv]",
            "fe80::1%",
        ] {
            assert_eq!(SmbHost::parse(raw), Err(SmbError::BadHost), "{raw:?}");
        }
        assert!(SmbHost::parse(&"a".repeat(254)).is_err());
    }

    #[test]
    fn share_names_and_paths() {
        let h = host("srv");
        for raw in ["", "  ", "ROOT", "root"] {
            let share = Share::parse(raw).unwrap();
            assert_eq!(share, Share::Root);
            assert_eq!(share.login_path(&h), r"\\srv\IPC$");
            assert_eq!(share.explorer_path(&h), r"\\srv");
        }
        for raw in ["c$", "d$", "ADMIN$", "Logs", "Ortak Dosyalar", "v1.2"] {
            let share = Share::parse(raw).unwrap();
            assert_eq!(share.login_path(&h), format!(r"\\srv\{raw}"));
            assert_eq!(share.explorer_path(&h), format!(r"\\srv\{raw}"));
        }
    }

    #[test]
    fn unsafe_share_names_are_refused() {
        for raw in [
            r"c$\Windows",
            "c$/Windows",
            r"\\srv\c$",
            "..",
            "a..b",
            ".",
            "a\"b",
            "a'b",
            "a\nb",
            "a\0",
            "a,/select",
            "c:",
            "a*",
            "a?",
            "a|b",
            "a<b",
        ] {
            assert_eq!(Share::parse(raw), Err(SmbError::BadShare), "{raw:?}");
        }
        assert!(Share::parse(&"a".repeat(80)).is_ok());
        assert!(Share::parse(&"a".repeat(81)).is_err());
    }

    #[test]
    fn the_share_is_taken_out_of_a_path() {
        for (path, share) in [
            (r"\\srv\c$", Some(r"\\srv\c$")),
            (r"\\srv\c$\", Some(r"\\srv\c$")),
            (
                r"\\srv\Ortak Dosyalar\a\b.txt",
                Some(r"\\srv\Ortak Dosyalar"),
            ),
            (r"\\srv\c$\a..b", Some(r"\\srv\c$")),
            (r"\\srv", None),
            (r"\\srv\", None),
            (r"\\srv\c$\..\d$", None),
            (r"\\srv\c$\a/../b", None),
            (r"\\?\C:\x", None),
            (r"\\.\pipe\x", None),
            (r"C:\Windows", None),
            ("/etc/passwd", None),
            ("", None),
        ] {
            assert_eq!(share_of(path), share, "{path}");
        }
    }

    #[test]
    fn login_names_follow_the_domain_rules() {
        let names = |domain: Option<&str>, user: &str| login_names(&host("srv"), domain, user);
        assert_eq!(names(Some("FIRMA"), "ali"), [r"FIRMA\ali"]);
        assert_eq!(names(Some(" FIRMA "), " ali "), [r"FIRMA\ali"]);
        assert_eq!(names(Some("FIRMA"), r"SUBE\ali"), [r"FIRMA\ali"]);
        assert_eq!(names(Some("FIRMA"), "ali@firma.local"), ["ali@firma.local"]);
        // Accounts of the server, never of this computer.
        assert_eq!(names(None, r".\Administrator"), [r"srv\Administrator"]);
        assert_eq!(names(Some("FIRMA"), r".\yerel"), [r"srv\yerel"]);
        assert_eq!(names(Some("."), "yerel"), [r"srv\yerel"]);
        assert_eq!(names(None, r"FIRMA\ali"), [r"FIRMA\ali"]);
        assert_eq!(names(None, "ali@firma.local"), ["ali@firma.local"]);
        assert_eq!(names(None, "ali"), [r"srv\ali", "ali"]);
        assert_eq!(names(Some("  "), "ali"), [r"srv\ali", "ali"]);
    }

    /// Runs `connect_first` on scripted answers; returns the result and the calls.
    fn attempts(names: &[&str], answers: &[u32]) -> (u32, String) {
        let calls = std::cell::RefCell::new(Vec::new());
        let mut answers = answers.iter();
        let code = connect_first(
            names,
            |name| {
                calls.borrow_mut().push((*name).to_owned());
                *answers.next().unwrap()
            },
            || calls.borrow_mut().push("release".into()),
        );
        assert!(answers.next().is_none(), "fewer attempts than expected");
        (code, calls.into_inner().join(" "))
    }

    #[test]
    fn second_name_only_after_an_unknown_or_disabled_account() {
        let two = ["h", "plain"];
        let ok = |calls: &str| (NO_ERROR, calls.to_owned());
        assert_eq!(attempts(&two, &[0]), ok("h"));
        assert_eq!(attempts(&two, &[85]), ok("h"));
        assert_eq!(attempts(&two, &[1326, 0]), ok("h plain"));
        assert_eq!(attempts(&two, &[1331, 0]), ok("h plain"));
        assert_eq!(attempts(&two, &[1326, 1326]), (1326, "h plain".into()));
        // A locked account, a missing share or no permission: no second try.
        for code in [5, 53, 67, 1909] {
            assert_eq!(attempts(&two, &[code]), (code, "h".into()));
        }
        assert_eq!(attempts(&["one"], &[1326]), (1326, "one".into()));
    }

    #[test]
    fn a_conflict_releases_idle_connections_once() {
        let ok = |calls: &str| (NO_ERROR, calls.to_owned());
        assert_eq!(attempts(&["a"], &[1219, 0]), ok("a release a"));
        assert_eq!(
            attempts(&["a"], &[1219, 1219]),
            (1219, "a release a".into())
        );
        // The open session belongs to the plain name (second click on a share).
        assert_eq!(
            attempts(&["h", "plain"], &[1219, 1219, 0]),
            ok("h release h plain")
        );
        assert_eq!(
            attempts(&["h", "plain"], &[1326, 1219, 1219]),
            (1219, "h plain release plain".into())
        );
    }

    #[test]
    fn codes_have_a_meaning() {
        let admin = Share::parse("c$").unwrap();
        let plain = Share::parse("Logs").unwrap();
        let of = SmbFailure::from_code;
        assert_eq!(of(1326, &admin), SmbFailure::Logon);
        assert_eq!(of(1331, &admin), SmbFailure::Account);
        assert_eq!(of(1909, &admin), SmbFailure::Account);
        assert_eq!(of(1219, &admin), SmbFailure::Conflict);
        assert_eq!(of(5, &admin), SmbFailure::DeniedAdmin);
        assert_eq!(of(5, &plain), SmbFailure::Denied);
        assert_eq!(of(5, &Share::Root), SmbFailure::Denied);
        assert_eq!(of(53, &admin), SmbFailure::NotFound);
        assert_eq!(of(67, &admin), SmbFailure::NotFound);
        assert_eq!(of(384, &admin), SmbFailure::Smb1);
        assert_eq!(of(59, &admin), SmbFailure::Other);
    }
}
