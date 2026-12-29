//! Why an RDP session could not start or ended, grouped for the user.
//!
//! Both embedded modes report the same groups: the Windows control gives its
//! own numbers, the built-in client the NTSTATUS of the server or the kind of
//! the network error. The UI has an explanation for each group.

use std::error::Error as StdError;
use std::io::ErrorKind;

use ironrdp::connector::{sspi, ConnectorError, ConnectorErrorKind};
use ironrdp::pdu::nego::FailureCode;
use ironrdp::pdu::rdp::server_error_info::ErrorInfo;
use ironrdp::pdu::rdp::server_license::ServerLicenseError;
use serde::Serialize;

use crate::embedded::SessionEnd;

/// Why a session ended or did not start. The UI has a text for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisconnectKind {
    /// The user signed out or disconnected from inside the remote desktop.
    SignedOut,
    /// Closed from this side or by the user signing out: not an error.
    Closed,
    /// The server ended the session (another sign-in, an administrator, a time limit).
    ByServer,
    /// The host name could not be resolved.
    HostNotFound,
    /// No answer within the time limit.
    Timeout,
    /// The connection was refused or could not be made.
    ConnectFailed,
    /// The server hung up while the connection was being set up, before the login.
    ClosedEarly,
    /// The login went through, but the server opens no desktop yet: it is
    /// starting, installing updates or shutting down.
    NotReady,
    /// The server sent the connection on to another server, which only
    /// Windows' own client follows.
    Redirected,
    /// An established connection broke.
    ConnectionLost,
    /// User name or password not accepted.
    LoginFailed,
    /// The login (NLA) failed and the server did not say why.
    LoginUnclear,
    /// Nobody could be asked about the account: no domain controller was
    /// reached, or the domain of the user name does not exist there.
    NoDomainController,
    /// Locked after too many attempts.
    AccountLocked,
    /// Disabled by an administrator.
    AccountDisabled,
    /// The account's end date has passed.
    AccountExpired,
    /// Sign-in hours, workstation limits or an empty password.
    AccountRestricted,
    /// The password has expired or must be changed.
    PasswordExpired,
    /// The login is right, but the account may not use Remote Desktop.
    NotAllowed,
    /// The clocks are too far apart.
    ClockSkew,
    /// The server asks for NLA and it is off or not possible.
    NlaRequired,
    /// A policy forbids sending the saved credentials.
    CredentialsRefused,
    /// Encryption, certificate or security negotiation failed.
    Security,
    /// Licensing failed.
    Licensing,
    /// This computer ran out of memory.
    OutOfMemory,
    /// Anything else; the code is shown.
    Other,
}

impl DisconnectKind {
    /// Group a `discReason` of the Windows control's `OnDisconnected` event.
    /// `extended` is its `ExtendedDisconnectReason`, 0 when the server gave none.
    pub fn from_reason(reason: i32, extended: i32) -> Self {
        let code = u32::try_from(extended).unwrap_or_default();
        match reason {
            1..=3 if SessionEnd::from_code(code) == SessionEnd::SignedOut => Self::SignedOut,
            // "Remote disconnect by user", from servers that send no code.
            2 if code == 0 => Self::SignedOut,
            1 | 2 => Self::Closed,
            3 => Self::from_error_info(code).unwrap_or(Self::ByServer),
            260 | 520 | 1288 | 1540 | 776 | 2052 => Self::HostNotFound,
            264 | 1796 => Self::Timeout,
            516 => Self::ConnectFailed,
            772 | 1028 | 2308 => Self::ConnectionLost,
            2055 | 2567 => Self::LoginFailed,
            2823 => Self::AccountDisabled,
            3079 => Self::AccountRestricted,
            3335 => Self::AccountLocked,
            3591 => Self::AccountExpired,
            3847 | 4615 => Self::PasswordExpired,
            2825 => Self::NlaRequired,
            6151 => Self::NoDomainController,
            7431 => Self::ClockSkew,
            5639 | 5895 | 8455 => Self::CredentialsRefused,
            1030 | 1286 | 1542 | 1798 | 2310 | 2566 | 2822 | 3078 | 6919 => Self::Security,
            2056 | 2312 => Self::Licensing,
            262 | 518 | 774 => Self::OutOfMemory,
            _ => Self::Other,
        }
    }

    /// From the NTSTATUS a server sends when NLA fails (MS-CSSP 2.2.1, MS-ERREF 2.3.1).
    pub fn from_status(status: u32) -> Option<Self> {
        Some(match status {
            // Unknown user, wrong password, both in one.
            0xC000_0064 | 0xC000_006A | 0xC000_006D => Self::LoginFailed,
            // Account restriction (also an empty password), hours, workstation.
            0xC000_006E..=0xC000_0070 => Self::AccountRestricted,
            0xC000_0071 | 0xC000_0224 => Self::PasswordExpired,
            0xC000_0072 => Self::AccountDisabled,
            0xC000_0193 => Self::AccountExpired,
            0xC000_0234 => Self::AccountLocked,
            // No logon servers, no such domain, domain controller not found.
            0xC000_005E | 0xC000_00DF | 0xC000_0233 => Self::NoDomainController,
            // The server's own trust in its domain is broken, Netlogon not started.
            0xC000_018A..=0xC000_018D | 0xC000_0192 => Self::NoDomainController,
            0xC000_0133 => Self::ClockSkew,
            // Logon type not granted.
            0xC000_015B => Self::NotAllowed,
            _ => return None,
        })
    }

    /// From the server's Set Error Info code (MS-RDPBCGR 2.2.5.1.1), as far as
    /// it says more than that the server ended the session.
    pub fn from_error_info(code: u32) -> Option<Self> {
        match code {
            0x09 => Some(Self::NotAllowed),
            0x0A => Some(Self::CredentialsRefused),
            0x0100..=0x010A => Some(Self::Licensing),
            _ => None,
        }
    }

    /// From an error while the TCP connection was made.
    pub(crate) fn from_connect(err: &std::io::Error) -> Self {
        match err.kind() {
            ErrorKind::TimedOut => Self::Timeout,
            _ => Self::ConnectFailed,
        }
    }

    /// From an error of the RDP connection sequence. `None`: nothing known.
    pub(crate) fn from_connector(err: &ConnectorError, nla: bool) -> Option<Self> {
        match err.kind() {
            ConnectorErrorKind::Credssp(cause) => Some(Self::from_sspi(cause)),
            // The server's answer after a login it has accepted.
            ConnectorErrorKind::AccessDenied => Some(Self::NotAllowed),
            ConnectorErrorKind::Negotiation(failure) => match failure.code() {
                FailureCode::HYBRID_REQUIRED_BY_SERVER => Some(Self::NlaRequired),
                FailureCode::SSL_CERT_NOT_ON_SERVER
                | FailureCode::SSL_REQUIRED_BY_SERVER
                | FailureCode::SSL_WITH_USER_AUTH_REQUIRED_BY_SERVER => Some(Self::Security),
                _ => None,
            },
            ConnectorErrorKind::Reason(text) => {
                error_info_code(text).and_then(Self::from_error_info)
            }
            _ => Self::from_source(err, nla),
        }
    }

    /// From an error after login and licence, while the server opens the desktop.
    pub(crate) fn from_opening(err: &ConnectorError) -> Self {
        match err.kind() {
            ConnectorErrorKind::Reason(text) => match error_info_code(text) {
                Some(code) => Self::from_error_info(code).unwrap_or(match code {
                    // Drivers not ready, a system process crashed, shutdown, restart.
                    0x0F..=0x12 | 0x17..=0x1A => Self::NotReady,
                    _ => Self::Other,
                }),
                None if text.starts_with("unexpected Share Control PDU") => Self::NotReady,
                None => Self::Other,
            },
            // A message out of turn in the last step.
            ConnectorErrorKind::General => Self::NotReady,
            // Hung up. Anything else is a fault, not a matter of waiting.
            _ => match Self::from_source(err, false) {
                Some(Self::ClosedEarly) => Self::NotReady,
                other => other.unwrap_or(Self::Other),
            },
        }
    }

    fn from_sspi(err: &sspi::Error) -> Self {
        if let Some(kind) = err.nstatus.and_then(|status| Self::from_status(status.0)) {
            return kind;
        }
        match err.error_type {
            sspi::ErrorKind::LogonDenied => Self::LoginFailed,
            sspi::ErrorKind::NoAuthenticatingAuthority => Self::NoDomainController,
            sspi::ErrorKind::TimeSkew => Self::ClockSkew,
            _ => Self::LoginUnclear,
        }
    }

    fn from_source(err: &ConnectorError, nla: bool) -> Option<Self> {
        let mut cause: Option<&(dyn StdError + 'static)> = err.source();
        while let Some(err) = cause {
            if err.is::<ServerLicenseError>() {
                return Some(Self::Licensing);
            }
            if err.is::<std::io::Error>() {
                // Servers without the newer CredSSP answer a wrong login by hanging up.
                return Some(if nla {
                    Self::LoginUnclear
                } else {
                    Self::ClosedEarly
                });
            }
            cause = err.source();
        }
        None
    }

    /// Whether the tab should show an error.
    pub fn is_error(self) -> bool {
        !matches!(self, Self::Closed | Self::SignedOut)
    }
}

/// The Set Error Info code in an error of the connector, which keeps only its
/// description.
fn error_info_code(text: &str) -> Option<u32> {
    (1..=0x010A)
        .filter(|code| !matches!(ErrorInfo::from(*code), ErrorInfo::Unknown(_)))
        .find(|code| text.ends_with(&ErrorInfo::from(*code).description()))
}

#[cfg(test)]
mod tests {
    use ironrdp::connector::sspi::credssp::NStatusCode;
    use ironrdp::connector::{ConnectorErrorExt as _, NegotiationFailure};

    use super::DisconnectKind::{self, *};
    use super::*;

    #[test]
    fn disconnect_reasons_are_grouped() {
        for (reason, kind) in [
            (1, Closed),
            (3, ByServer),
            (260, HostNotFound),
            (264, Timeout),
            (516, ConnectFailed),
            (2308, ConnectionLost),
            (2055, LoginFailed),
            (2567, LoginFailed),
            (2823, AccountDisabled),
            (3079, AccountRestricted),
            (3335, AccountLocked),
            (3591, AccountExpired),
            (3847, PasswordExpired),
            (4615, PasswordExpired),
            (2825, NlaRequired),
            // "your Windows domain controller cannot be contacted to perform NLA"
            (6151, NoDomainController),
            (7431, ClockSkew),
            (8455, CredentialsRefused),
            (1798, Security),
            (2056, Licensing),
            (262, OutOfMemory),
            (0, Other),
            (-1, Other),
            (99_999, Other),
        ] {
            assert_eq!(DisconnectKind::from_reason(reason, 0), kind, "{reason}");
        }
        for (reason, extended, kind) in [
            (2, 0, SignedOut),
            (2, 12, SignedOut),
            (3, 11, SignedOut),
            (3, 2, SignedOut),
            // Another connection, an administrator, a restart.
            (3, 5, ByServer),
            (3, 1, ByServer),
            (3, 26, ByServer),
            (3, 9, NotAllowed),
            (3, 0x0101, Licensing),
            (2, 5, Closed),
            // A code left over from before does not hide a broken connection.
            (2308, 12, ConnectionLost),
            (3, -1, ByServer),
        ] {
            let found = DisconnectKind::from_reason(reason, extended);
            assert_eq!(found, kind, "{reason}/{extended}");
        }
        assert!(!SignedOut.is_error());
        assert!(!Closed.is_error());
        assert!(ByServer.is_error() && Other.is_error());
    }

    fn of(err: &ConnectorError) -> Option<DisconnectKind> {
        DisconnectKind::from_connector(err, true)
    }

    #[test]
    fn the_servers_status_decides_a_failed_login() {
        for (status, kind) in [
            (0xC000_006D, LoginFailed),
            (0xC000_005E, NoDomainController),
            (0xC000_018D, NoDomainController),
            (0xC000_0071, PasswordExpired),
            (0xC000_0224, PasswordExpired),
            (0xC000_0234, AccountLocked),
            (0xC000_0072, AccountDisabled),
            (0xC000_0193, AccountExpired),
            (0xC000_006E, AccountRestricted),
            (0xC000_015B, NotAllowed),
            (0xC000_0133, ClockSkew),
            // Not one we know.
            (0xC000_0001, LoginUnclear),
        ] {
            let cause = sspi::Error::new_with_nstatus(
                sspi::ErrorKind::InvalidToken,
                "CredSSP server returned an error status",
                NStatusCode(status),
            );
            let err = ConnectorError::new("CredSSP", ConnectorErrorKind::Credssp(cause));
            assert_eq!(of(&err), Some(kind), "{status:#x}");
        }
        let denied = ConnectorError::new("CredSSP", ConnectorErrorKind::AccessDenied);
        assert_eq!(of(&denied), Some(NotAllowed));
    }

    #[test]
    fn other_connector_errors_are_grouped() {
        let nego = |code| {
            ConnectorError::new(
                "negotiation failure",
                ConnectorErrorKind::Negotiation(NegotiationFailure::from(code)),
            )
        };
        assert_eq!(
            of(&nego(FailureCode::HYBRID_REQUIRED_BY_SERVER)),
            Some(NlaRequired)
        );
        assert_eq!(
            of(&nego(FailureCode::SSL_REQUIRED_BY_SERVER)),
            Some(Security)
        );
        assert_eq!(of(&nego(FailureCode::INCONSISTENT_FLAGS)), None);

        let info = |code: u32| {
            let text = format!(
                "server returned error info: {}",
                ErrorInfo::from(code).description()
            );
            ConnectorError::reason("ServerSetErrorInfo", text)
        };
        assert_eq!(of(&info(0x09)), Some(NotAllowed));
        assert_eq!(of(&info(0x0101)), Some(Licensing));
        assert_eq!(of(&info(0x05)), None);

        let closed = ConnectorError::custom(
            "read frame by hint",
            std::io::Error::from(ErrorKind::UnexpectedEof),
        );
        assert_eq!(of(&closed), Some(LoginUnclear));
        assert_eq!(
            DisconnectKind::from_connector(&closed, false),
            Some(ClosedEarly)
        );
        let license = ConnectorError::custom(
            "LicensingErrorMessage",
            ServerLicenseError::UnexpectedLicenseMessage,
        );
        assert_eq!(of(&license), Some(Licensing));
        assert_eq!(of(&ConnectorError::general("x")), None);
    }
}
