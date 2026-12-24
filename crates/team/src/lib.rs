//! Shared host lists of a team: a signed and encrypted file format on a plain
//! file store (a synced folder, a network share or an SFTP server).
//!
//! The store is not trusted. It only has to list, read and add files; who may
//! change the list is decided by signatures, who may read it by a key that is
//! handed over outside the store. `docs/team-list.md` describes the format and
//! what it does not protect against.
//!
//! This crate knows neither the vault nor the network.

pub mod coded;
pub mod doc;
pub mod edit;
pub mod error;
pub mod invite;
pub mod keys;
pub mod merge;
pub mod record;
pub mod request;
pub mod roster;
pub mod shared;
pub mod spare;
pub mod store;
pub mod sync;
pub mod usage;

pub use doc::{
    Conflict, Decision, Member, Policy, TeamDoc, TeamLogin, TeamNode, TeamNodeKind, Trashed,
};
pub use edit::{Edit, Happened};
pub use error::{Result, TeamError};
pub use invite::Invite;
pub use keys::{PublicKey, SecretKey, SigningSeed};
pub use record::RevId;
pub use request::{Received, Request, Wish};
pub use roster::{Admin, Roster, RosterPin};
pub use shared::{Group, Keys, SealCard, SealSeed, SharedForm, SharedLogin};
pub use spare::Spare;
pub use store::{Place, Store, StoreEntry, StoreError};
pub use sync::{Head, Past, RefreshReport, TeamList};
pub use usage::Use;
