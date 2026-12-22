//! Logins for Windows domains and the rules that pick one for an RDP host.
//!
//! A login is chosen only when the host's domain is exactly one of the names
//! of an entry. Nothing is guessed: a parent or child domain, or an entry for
//! another user of the same domain, never matches.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Login for one domain. The password is kept as an encrypted credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainCredential {
    /// Unique entry identifier.
    pub id: Uuid,
    /// Names of the domain: short (NetBIOS) and DNS names. Never empty.
    pub names: Vec<String>,
    /// User name without the domain, or a full `user@domain`.
    pub username: String,
}

/// Why an entry cannot be stored.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DomainEntryError {
    /// No domain name was given.
    #[error("a domain name is required")]
    NoName,
    /// A name contains characters no domain name has.
    #[error("not a domain name: {0}")]
    BadName(String),
    /// No user name was given.
    #[error("a user name is required")]
    NoUser,
    /// Another entry already has this name.
    #[error("another entry already uses the domain {0}")]
    Taken(String),
}

/// What the domain list has for a host.
#[derive(Debug, PartialEq, Eq)]
pub enum DomainMatch<'a> {
    /// The host names no domain (e.g. only an IP address), or a local account.
    NoDomain,
    /// The host belongs to `0`, which has no entry.
    NoEntry(String),
    /// The entry is for another user than the one set for the host.
    OtherUser(&'a DomainCredential),
    /// The entry to log in with.
    Found {
        /// Matching entry.
        entry: &'a DomainCredential,
        /// Domain to log in to; `None` when the user name contains it.
        domain: Option<String>,
    },
}

fn clean(name: &str) -> &str {
    name.trim().trim_end_matches(['.', '\\']).trim_start()
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn filled(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Split `DOMAIN\user` or `user@domain` into the domain and the user.
fn split_user(user: &str) -> (Option<&str>, &str) {
    if let Some((domain, name)) = user.split_once('\\') {
        return (Some(domain.trim()), name.trim());
    }
    match user.rsplit_once('@') {
        Some((name, domain)) => (Some(domain.trim()), name.trim()),
        None => (None, user),
    }
}

/// `firma.local` for `srv1.firma.local`; `None` for addresses and bare names.
fn host_domain(host: &str) -> Option<&str> {
    let host = host.trim().trim_end_matches('.');
    if host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok() {
        return None;
    }
    host.split_once('.')
        .map(|(_, domain)| domain)
        .filter(|domain| !domain.is_empty())
}

impl DomainCredential {
    /// Clean up an entry typed by the user and check it against `others`.
    pub fn checked(
        id: Uuid,
        names: &[String],
        username: &str,
        others: &[DomainCredential],
    ) -> Result<Self, DomainEntryError> {
        let mut unique: Vec<String> = Vec::new();
        for name in names.iter().map(|n| clean(n)).filter(|n| !n.is_empty()) {
            if name.contains(|c: char| c.is_whitespace() || "\\/@:,;".contains(c)) {
                return Err(DomainEntryError::BadName(name.to_owned()));
            }
            if others.iter().any(|o| o.id != id && o.has_name(name)) {
                return Err(DomainEntryError::Taken(name.to_owned()));
            }
            if !unique.iter().any(|n| same(n, name)) {
                unique.push(name.to_owned());
            }
        }
        if unique.is_empty() {
            return Err(DomainEntryError::NoName);
        }
        let username = username.trim();
        let username = username
            .split_once('\\')
            .map_or(username, |(_, user)| user.trim());
        if username.is_empty() {
            return Err(DomainEntryError::NoUser);
        }
        Ok(Self {
            id,
            names: unique,
            username: username.to_owned(),
        })
    }

    /// Whether `name` is one of the names of this domain.
    pub fn has_name(&self, name: &str) -> bool {
        self.names.iter().any(|n| same(n, clean(name)))
    }

    /// First name, for display.
    pub fn title(&self) -> &str {
        self.names.first().map_or("", String::as_str)
    }
}

/// Look up the login for a host.
///
/// The domain comes from the `domain` field, else from the user name
/// (`DOMAIN\user`, `user@domain`), else from the end of the host name. The
/// first one present decides, also when it has no entry.
pub fn find_domain_credential<'a>(
    entries: &'a [DomainCredential],
    domain: Option<&str>,
    username: Option<&str>,
    host: &str,
) -> DomainMatch<'a> {
    let field = filled(domain);
    let (in_user, user) = match filled(username) {
        Some(user) => {
            let (domain, user) = split_user(user);
            (filled(domain), filled(Some(user)))
        }
        None => (None, None),
    };
    // `.` is the remote computer itself: a local account.
    if field == Some(".") || in_user == Some(".") {
        return DomainMatch::NoDomain;
    }
    let named = field.or(in_user);
    let Some(wanted) = named.or_else(|| host_domain(host)) else {
        return DomainMatch::NoDomain;
    };
    let Some(entry) = entries.iter().find(|e| e.has_name(wanted)) else {
        return DomainMatch::NoEntry(clean(wanted).to_owned());
    };
    let other_domain = in_user.is_some_and(|d| !entry.has_name(d));
    let other_user = user.is_some_and(|u| !same(u, split_user(&entry.username).1));
    if other_domain || other_user {
        return DomainMatch::OtherUser(entry);
    }
    let domain = if entry.username.contains('@') {
        None
    } else {
        Some(named.map_or_else(|| entry.title().to_owned(), |d| clean(d).to_owned()))
    };
    DomainMatch::Found { entry, domain }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(names: &[&str], username: &str) -> DomainCredential {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        DomainCredential::checked(Uuid::new_v4(), &names, username, &[]).unwrap()
    }

    fn list() -> Vec<DomainCredential> {
        vec![
            entry(&["FIRMA", "firma.local"], "svc-rdp"),
            entry(&["SUBE", "sube.firma.local"], "admin"),
            entry(&["bulut.example"], "ops@bulut.example"),
        ]
    }

    /// Title and domain of the found entry, or what else came out.
    fn find(domain: &str, user: &str, host: &str) -> String {
        let list = list();
        match find_domain_credential(&list, Some(domain), Some(user), host) {
            DomainMatch::NoDomain => "no domain".into(),
            DomainMatch::NoEntry(d) => format!("no entry {d}"),
            DomainMatch::OtherUser(e) => format!("other user {}", e.title()),
            DomainMatch::Found { entry, domain } => {
                format!("{} {}", entry.title(), domain.as_deref().unwrap_or("-"))
            }
        }
    }

    #[test]
    fn the_domain_field_then_the_user_then_the_host_name_decide() {
        assert_eq!(find("firma", "", "192.0.2.10"), "FIRMA firma");
        assert_eq!(find("FIRMA.LOCAL.", "", "srv"), "FIRMA FIRMA.LOCAL");
        assert_eq!(find("", "SUBE\\admin", "srv.firma.local"), "SUBE SUBE");
        assert_eq!(
            find("", "Admin@sube.firma.local", "x"),
            "SUBE sube.firma.local"
        );
        assert_eq!(find("", "", "srv1.Firma.local"), "FIRMA FIRMA");
        assert_eq!(find("SUBE", "", "srv1.firma.local"), "SUBE SUBE");
        // The user name already contains the domain.
        assert_eq!(find("", "", "vm.bulut.example"), "bulut.example -");
    }

    #[test]
    fn nothing_is_guessed() {
        assert_eq!(find("", "", "192.0.2.10"), "no domain");
        assert_eq!(find("", "", "[2001:db8::1]"), "no domain");
        assert_eq!(find("", "", "srv1"), "no domain");
        // Neither a parent nor a child domain counts.
        assert_eq!(
            find("", "", "srv.ankara.firma.local"),
            "no entry ankara.firma.local"
        );
        assert_eq!(
            find("", "", "srv.otherfirma.local"),
            "no entry otherfirma.local"
        );
        // A named domain without an entry is not replaced by the host name's.
        assert_eq!(find("BASKA", "", "srv1.firma.local"), "no entry BASKA");
        // Another user of the domain, or contradicting domains.
        assert_eq!(find("FIRMA", "ayse", "srv"), "other user FIRMA");
        assert_eq!(find("FIRMA", "SUBE\\svc-rdp", "srv"), "other user FIRMA");
        assert_eq!(find("FIRMA", "firma.local\\SVC-RDP", "srv"), "FIRMA FIRMA");
        // Local accounts.
        assert_eq!(find("", ".\\administrator", "srv.firma.local"), "no domain");
        assert_eq!(find(".", "", "srv.firma.local"), "no domain");
    }

    #[test]
    fn entries_are_cleaned_and_names_are_unique() {
        let names = |n: &[&str]| n.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let id = Uuid::new_v4();
        let others = list();
        let e = DomainCredential::checked(
            id,
            &names(&[" YENI\\ ", "yeni", "", "yeni.local."]),
            "YENI\\svc ",
            &others,
        )
        .unwrap();
        assert_eq!(e.names, ["YENI", "yeni.local"]);
        assert_eq!(e.username, "svc");
        let err = |n: &[&str], user: &str| {
            DomainCredential::checked(id, &names(n), user, &others).unwrap_err()
        };
        assert_eq!(
            err(&["x", "FIRMA.Local"], "a"),
            DomainEntryError::Taken("FIRMA.Local".into())
        );
        assert_eq!(err(&[" "], "a"), DomainEntryError::NoName);
        assert_eq!(err(&["a b"], "a"), DomainEntryError::BadName("a b".into()));
        assert_eq!(err(&["x"], "X\\"), DomainEntryError::NoUser);
        // Saving an entry again does not collide with itself.
        assert!(DomainCredential::checked(others[0].id, &others[0].names, "b", &others).is_ok());
    }
}
