//! Errors of the team list. They never carry keys or list content.

use thiserror::Error;

use crate::store::StoreError;

/// Why a file, an invitation or a change was refused.
#[derive(Debug, Error)]
pub enum TeamError {
    /// Not a file of this format, or cut off.
    #[error("not a team list file")]
    NotAFile,
    /// The file belongs to another list.
    #[error("the file belongs to another team list")]
    OtherTeam,
    /// The signature is missing, wrong, or of somebody who is no administrator.
    #[error("the file is not signed by an administrator of the list")]
    BadSignature,
    /// The content cannot be opened with the key of this list.
    #[error("the file cannot be decrypted with the key of this list")]
    WrongKey,
    /// The content is signed but makes no sense.
    #[error("the content of the file is damaged: {0}")]
    BadContent(String),
    /// Written by a newer version of the program.
    #[error("the list needs a newer version of RustRemote")]
    Newer,
    /// The administrators named in the file contradict the known ones.
    #[error("the file names other administrators than the ones known so far")]
    OtherAdmins,
    /// The code does not open the invitation.
    #[error("the code does not open this invitation")]
    WrongCode,
    /// There is no list in the folder.
    #[error("there is no team list in this folder")]
    NoList,
    /// Nothing in the folder can be used.
    #[error("no file in the folder could be used")]
    NothingUsable,
    /// Only an administrator can do this.
    #[error("only an administrator of the list can do this")]
    NotAdmin,
    /// Somebody else has changed the same folder or host in the meantime.
    #[error("\"{0}\" was changed by somebody else in the meantime")]
    Changed(String),
    /// The folder or host is not in the list.
    #[error("this is not in the list any more")]
    Gone,
    /// The person may not use the shared login.
    #[error("no access to this shared login")]
    NoAccess,
    /// Something else in the list still needs it.
    #[error("this is still in use")]
    InUse,
    /// A user of a domain is personal.
    #[error("a domain account cannot be a shared login")]
    DomainUser,
    /// The last administrator cannot be removed.
    #[error("a list needs at least one administrator")]
    LastAdmin,
    /// The spare key was removed from the list.
    #[error("the spare key is not in the list any more")]
    SpareGone,
    /// The folder or server could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Encryption failed.
    #[error(transparent)]
    Crypto(#[from] rustremote_crypto::CryptoError),
}

impl From<serde_json::Error> for TeamError {
    fn from(err: serde_json::Error) -> Self {
        // The text of the error can quote the content; the place is enough.
        Self::BadContent(format!("line {}, column {}", err.line(), err.column()))
    }
}

/// Result alias of this crate.
pub type Result<T> = std::result::Result<T, TeamError>;
