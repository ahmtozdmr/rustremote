//! Management pages of SSH hosts: the web interface of Proxmox, iDRAC, ESXi and
//! others, opened from the host itself.
//!
//! A host or folder stores one text ([`crate::Settings::management`]): the id of
//! a known [`Page`], or an address of its own, as a port (`8443`), a port and
//! path (`:8443/admin`) or a whole address (`https://192.0.2.9`).

use std::net::IpAddr;

use crate::device_passwords::Address;
use crate::inherit::Inheritable;

/// Longest stored address.
const MAX_CHARS: usize = 300;

/// A known management page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// Stored id; must stay the same across releases.
    pub id: &'static str,
    /// TCP port.
    pub port: u16,
    /// Path of the login page.
    pub path: &'static str,
}

/// Every page the UI offers, in its order (`management.ts` has the same list).
pub const PAGES: &[Page] = &[
    page("proxmox", 8006, "/"),
    page("proxmox_backup", 8007, "/"),
    page("proxmox_datacenter", 8443, "/"),
    page("bmc", 443, "/"),
    page("vmware", 443, "/ui/"),
    page("prism", 9440, "/console/"),
    page("fortigate", 443, "/"),
    page("paloalto", 443, "/"),
];

const fn page(id: &'static str, port: u16, path: &'static str) -> Page {
    Page { id, port, path }
}

/// The text to store; `None` when it is neither a known page nor an address.
pub fn normalize_management(raw: &str) -> Option<String> {
    let text = raw.trim();
    if PAGES.iter().any(|page| page.id == text) {
        return Some(text.to_owned());
    }
    // Any host will do for the check.
    page_url("192.0.2.1", text).map(|_| text.to_owned())
}

/// Clean the field of a settings layer; `false` when the address is unusable.
#[must_use]
pub fn clean_management(field: &mut Inheritable<Option<String>>) -> bool {
    let Inheritable::Value(Some(raw)) = field else {
        return true;
    };
    if raw.trim().is_empty() {
        *field = Inheritable::Value(None);
        return true;
    }
    match normalize_management(raw) {
        Some(text) => {
            *field = Inheritable::Value(Some(text));
            true
        }
        None => false,
    }
}

/// Address of the management page `stored` of `host`, always http or https.
pub fn page_url(host: &str, stored: &str) -> Option<String> {
    let text = stored.trim();
    let allowed = |c: char| !c.is_whitespace() && !c.is_control() && c != '\\';
    if text.is_empty() || text.len() > MAX_CHARS || !text.chars().all(allowed) {
        return None;
    }
    if let Some(page) = PAGES.iter().find(|page| page.id == text) {
        return join(host, page.port, page.path);
    }
    if let Some((scheme, rest)) = text.split_once("://") {
        // A login in the address would show up in the tab and the log.
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let ok = matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
            && !authority.contains('@')
            && Address::parse(authority).is_some();
        return ok.then(|| text.to_owned());
    }
    if text.starts_with('/') {
        return join(host, 443, text);
    }
    let own = text.strip_prefix(':').unwrap_or(text);
    let (port, path) = own.split_at(own.find('/').unwrap_or(own.len()));
    if let Ok(port) = port.parse::<u16>() {
        return join(host, (port > 0).then_some(port)?, path);
    }
    // Another host, without a scheme.
    let address = text.split(['/', '?', '#']).next().unwrap_or_default();
    if address.contains('@') {
        return None;
    }
    Address::parse(address).map(|_| format!("https://{text}"))
}

fn join(host: &str, port: u16, path: &str) -> Option<String> {
    let host = match Address::parse(host)? {
        Address::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
        address => address.to_string(),
    };
    let path = if path.is_empty() { "/" } else { path };
    Some(if port == 443 {
        format!("https://{host}{path}")
    } else {
        format!("https://{host}:{port}{path}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_pages() {
        for (stored, url) in [
            ("proxmox", "https://192.0.2.5:8006/"),
            ("prism", "https://192.0.2.5:9440/console/"),
            ("vmware", "https://192.0.2.5/ui/"),
            ("bmc", "https://192.0.2.5/"),
            ("8443", "https://192.0.2.5:8443/"),
            (":8443/admin", "https://192.0.2.5:8443/admin"),
            ("/admin", "https://192.0.2.5/admin"),
            ("https://192.0.2.9/x", "https://192.0.2.9/x"),
            ("http://bmc.example:81", "http://bmc.example:81"),
            ("bmc.example", "https://bmc.example"),
            ("192.0.2.9:444/login", "https://192.0.2.9:444/login"),
        ] {
            assert_eq!(page_url("192.0.2.5", stored).as_deref(), Some(url));
        }
        assert_eq!(
            page_url("2001:db8::5", "proxmox").as_deref(),
            Some("https://[2001:db8::5]:8006/")
        );
        assert_eq!(
            page_url("PVE1.example", "proxmox").as_deref(),
            Some("https://pve1.example:8006/")
        );
        assert_eq!(page_url("", "proxmox"), None);
    }

    #[test]
    fn unusable_addresses_are_refused() {
        for bad in [
            "",
            "0",
            "99999",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https://root:pw@192.0.2.1",
            "root@192.0.2.1",
            "a b",
            "192.0.2.1\\x",
        ] {
            assert_eq!(normalize_management(bad), None, "{bad}");
        }
        let mut field = Inheritable::Value(Some(" 8443 ".into()));
        assert!(clean_management(&mut field));
        assert_eq!(field, Inheritable::Value(Some("8443".into())));
        let mut field = Inheritable::Value(Some(" ".into()));
        assert!(clean_management(&mut field));
        assert_eq!(field, Inheritable::Value(None));
        assert!(!clean_management(&mut Inheritable::Value(Some(
            "a b".into()
        ))));
        assert!(clean_management(&mut Inheritable::Inherit));
    }
}
