//! Servers are recognised by what they showed the first time: SSH by their host
//! key, RDP by their certificate. Both are pinned per address in the vault.

use rustremote_storage::Vault;

use crate::error::{AppError, AppResult};

/// What a server proves its identity with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    /// SSH host key.
    SshKey,
    /// Certificate of an RDP server that no trusted authority vouches for.
    RdpCertificate,
}

impl Identity {
    /// Name of `host` in the vault's list, which holds both kinds. No SSH host
    /// can be called `rdp:...`.
    fn entry(self, host: &str) -> String {
        match self {
            Self::SshKey => host.to_owned(),
            Self::RdpCertificate => format!("rdp:{}", host.trim()),
        }
    }

    /// Fingerprint pinned for `host:port`, if any.
    pub fn pinned(self, vault: &Vault, host: &str, port: u16) -> AppResult<Option<String>> {
        Ok(vault.known_host(&self.entry(host), port)?)
    }

    /// Pin (or replace) the fingerprint of `host:port`.
    pub fn pin(self, vault: &Vault, host: &str, port: u16, fingerprint: &str) -> AppResult<()> {
        Ok(vault.trust_host(&self.entry(host), port, fingerprint)?)
    }

    /// What to ask about a server that shows `fingerprint`: whether to trust it
    /// for the first time, or although it is another one than before.
    pub fn question(
        self,
        vault: &Vault,
        host: String,
        port: u16,
        fingerprint: String,
    ) -> AppResult<AppError> {
        let changed = self
            .pinned(vault, &host, port)?
            .is_some_and(|known| known != fingerprint);
        Ok(match (self, changed) {
            (Self::SshKey, true) => AppError::HostKeyChanged {
                host,
                port,
                fingerprint,
            },
            (Self::SshKey, false) => AppError::HostKeyUnknown {
                host,
                port,
                fingerprint,
            },
            (Self::RdpCertificate, true) => AppError::RdpCertificateChanged {
                host,
                port,
                fingerprint,
            },
            (Self::RdpCertificate, false) => AppError::RdpCertificateUnknown {
                host,
                port,
                fingerprint,
            },
        })
    }
}

/// Decide about the key of an SSH host whose connection was refused because no
/// key (or another one) is pinned: tell the UI to ask, or pin a new one if the
/// settings say so.
pub fn accept_host_key(
    vault: &Vault,
    host: String,
    port: u16,
    fingerprint: String,
) -> AppResult<()> {
    match Identity::SshKey.question(vault, host, port, fingerprint)? {
        AppError::HostKeyUnknown {
            host,
            port,
            fingerprint,
        } if !vault.load_app_settings()?.security.ask_new_host_keys => {
            Identity::SshKey.pin(vault, &host, port, &fingerprint)
        }
        question => Err(question),
    }
}

#[cfg(test)]
mod tests {
    use super::Identity::{RdpCertificate, SshKey};
    use crate::error::AppError;
    use rustremote_storage::Vault;

    fn accept(vault: &Vault, fingerprint: &str) -> Result<(), AppError> {
        super::accept_host_key(vault, "srv".into(), 22, fingerprint.into())
    }

    #[test]
    fn a_new_key_is_asked_about_and_a_changed_one_too() {
        let vault = Vault::open_in_memory().unwrap();
        let err = accept(&vault, "SHA256:one").unwrap_err();
        assert!(matches!(err, AppError::HostKeyUnknown { .. }));
        assert_eq!(SshKey.pinned(&vault, "srv", 22).unwrap(), None);
        SshKey.pin(&vault, "srv", 22, "SHA256:one").unwrap();
        let err = accept(&vault, "SHA256:two").unwrap_err();
        assert!(matches!(err, AppError::HostKeyChanged { .. }));
    }

    #[test]
    fn without_the_question_a_new_key_is_pinned_and_a_changed_one_refused() {
        let vault = Vault::open_in_memory().unwrap();
        let mut settings = vault.load_app_settings().unwrap();
        settings.security.ask_new_host_keys = false;
        vault.save_app_settings(settings).unwrap();
        accept(&vault, "SHA256:one").unwrap();
        let err = accept(&vault, "SHA256:two").unwrap_err();
        assert!(matches!(err, AppError::HostKeyChanged { .. }));
        let pinned = SshKey.pinned(&vault, "SRV", 22).unwrap();
        assert_eq!(pinned.as_deref(), Some("SHA256:one"));
    }

    #[test]
    fn a_host_key_and_a_certificate_of_one_address_are_kept_apart() {
        let vault = Vault::open_in_memory().unwrap();
        SshKey.pin(&vault, "srv", 22, "SHA256:key").unwrap();
        let ask = |shown: &str| {
            RdpCertificate
                .question(&vault, "srv".into(), 22, shown.into())
                .unwrap()
        };
        let new = ask("SHA256:cert");
        assert!(matches!(new, AppError::RdpCertificateUnknown { .. }));
        RdpCertificate
            .pin(&vault, "srv", 22, "SHA256:cert")
            .unwrap();
        let other = ask("SHA256:other");
        assert!(matches!(other, AppError::RdpCertificateChanged { .. }));
        let pinned = SshKey.pinned(&vault, "srv", 22).unwrap();
        assert_eq!(pinned.as_deref(), Some("SHA256:key"));
    }
}
