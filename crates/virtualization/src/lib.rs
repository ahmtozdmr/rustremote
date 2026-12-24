//! Read-only access to virtualization systems (Proxmox VE, VMware vSphere,
//! Nutanix) and the comparison of their inventory with the connection tree.
//!
//! Nothing is ever changed on the server. What ends up in the tree is decided by
//! the caller: see [`compare`] and [`apply`].

mod common;
mod error;
mod http;
mod nutanix;
mod plan;
mod proxmox;
mod vmware;

pub use common::{Inventory, Item, Kind, NoAddress, Source};
pub use error::{Result, VirtualError};
pub use http::{split_address, Login, Server};
pub use plan::{
    apply, compare, suggested_folder, Add, Applied, Folders, Gone, Link, Links, Plan, Row,
    Selection, Status, Target, Update,
};

/// Log in and read what the login can see. `progress` gets the number of
/// requests done and of all, when that takes one for every guest.
pub async fn read(
    source: Source,
    server: &Server,
    login: &Login,
    progress: &mut (dyn FnMut(usize, usize) + Send),
) -> Result<Inventory> {
    match source {
        Source::Proxmox => proxmox::read(server, login, progress).await,
        Source::Vmware => vmware::read(server, login).await,
        Source::Nutanix => nutanix::read(server, login).await,
    }
}
