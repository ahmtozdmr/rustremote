//! Read-only access to a Proxmox VE cluster and the comparison of its
//! inventory with the connection tree.
//!
//! Only `GET` requests are sent, except for the login with a password. What
//! ends up in the tree is decided by the caller: see [`compare`] and [`apply`].

mod client;
mod error;
mod inventory;
mod plan;

pub use client::{split_address, Client, Login, Server, DEFAULT_PORT};
pub use error::{ProxmoxError, Result};
pub use inventory::{fetch, Inventory, Item, Kind, NoAddress};
pub use plan::{
    apply, compare, suggested_folder, Add, Applied, Folders, Gone, Link, Links, Plan, Row,
    Selection, Status, Target, Update,
};
