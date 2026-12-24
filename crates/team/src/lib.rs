//! Shared host lists of a team: a signed and encrypted file format on a plain
//! file store (a synced folder, a network share or an SFTP server).
//!
//! The store is not trusted. It only has to list, read and add files; who may
//! change the list is decided by signatures, who may read it by a key that is
//! handed over outside the store. `docs/team-list.md` describes the format and
//! what it does not protect against.
//!
//! This crate knows neither the vault nor the network.

pub mod doc;
pub mod error;
pub mod invite;
pub mod keys;
pub mod record;
pub mod roster;
pub mod store;
pub mod sync;

pub use doc::{TeamDoc, TeamLogin, TeamNode, TeamNodeKind};
pub use error::{Result, TeamError};
pub use invite::Invite;
pub use keys::{PublicKey, SecretKey, SigningSeed};
pub use record::RevId;
pub use roster::{Admin, Roster, RosterPin};
pub use store::{Place, Store, StoreEntry, StoreError};
pub use sync::{Head, RefreshReport, TeamList};
