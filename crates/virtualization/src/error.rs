//! Errors of the clients. None of them contains a secret.

use thiserror::Error;

/// Why the inventory could not be read or taken over.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VirtualError {
    /// The text is no address.
    #[error("not an address")]
    BadAddress,
    /// The server has a certificate that neither the operating system nor the
    /// user trusts. Nothing was sent to it.
    #[error("the certificate of the server is not trusted")]
    UntrustedCertificate {
        /// SHA-256 as Proxmox and vCenter show it, `AB:CD:…`.
        fingerprint: String,
    },
    /// No connection.
    #[error("the server cannot be reached: {0}")]
    Unreachable(String),
    /// User, password or token are wrong.
    #[error("the server refused the login")]
    LoginRefused,
    /// The account has two-factor authentication, which needs a person.
    #[error("the account asks for a second factor; use an API token")]
    SecondFactor,
    /// The login lacks a privilege.
    #[error("the login may not read this")]
    Denied,
    /// Something answered, but not the API that was expected.
    #[error("the server does not answer like the chosen system (HTTP {0})")]
    WrongServer(u16),
    /// It is another cluster than the one that was meant.
    #[error("this is another cluster")]
    OtherCluster,
    /// The folder for the new connections does not exist or has no name.
    #[error("the folder for the new hosts is missing")]
    NoFolder,
    /// The connection tree refused a change.
    #[error("the connection tree could not be changed: {0}")]
    Tree(String),
    /// The caller stopped the work.
    #[error("cancelled")]
    Cancelled,
}

/// Result alias of this crate.
pub type Result<T> = std::result::Result<T, VirtualError>;
