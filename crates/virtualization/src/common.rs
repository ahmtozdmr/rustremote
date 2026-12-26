//! What every system gives: servers and guests with their addresses.

use std::cmp::Reverse;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What an [`Item`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A server that runs guests.
    Node,
    /// Controller VM of Nutanix, one on every server.
    Controller,
    /// Virtual machine.
    Vm,
    /// LXC container.
    Container,
}

/// Why a guest has no address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoAddress {
    /// It is not running and has no fixed address in its configuration.
    Stopped,
    /// The guest agent (QEMU, VMware Tools) is off or does not answer.
    NoAgent,
    /// The login may not ask the guest agent (`VM.GuestAgent.Audit`, before
    /// Proxmox VE 9 `VM.Monitor`).
    Denied,
    /// Datacenter Manager does not know it; the cluster itself has to be asked.
    Cluster,
    /// It answered, without a usable address.
    Unknown,
}

/// A node or guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// `node/pve1`, `qemu/101`, `vm/<uuid>`: stays the same when a guest is
    /// renamed or moved to another node.
    pub key: String,
    /// What it is.
    pub kind: Kind,
    /// Its name there.
    pub name: String,
    /// Node it is on.
    pub node: String,
    /// Number of a guest in Proxmox VE.
    pub vmid: Option<u32>,
    /// Running, or for a node online.
    pub running: bool,
    /// Its system is Windows.
    pub windows: bool,
    /// Icon from [`rustremote_core::icons::ICONS`].
    pub icon: &'static str,
    /// Note of the connection made from it.
    pub description: String,
    /// Its management page, see [`rustremote_core::management`].
    pub management: Option<String>,
    /// Usable addresses, the most likely one first.
    pub addresses: Vec<String>,
    /// Set when `addresses` is empty.
    pub no_address: Option<NoAddress>,
    /// Its tags there.
    pub tags: Vec<String>,
}

/// What a login can see of a cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    /// Tells clusters apart: many are called "pve".
    pub cluster_id: String,
    /// Name of the cluster, or of a single node.
    pub name: String,
    /// Servers, then guests by number and name.
    pub items: Vec<Item>,
    /// Templates, which are left out.
    pub templates: usize,
}

/// Which system is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Proxmox VE.
    Proxmox,
    /// Proxmox Datacenter Manager with all its clusters, see
    /// [`Datacenter`](crate::Datacenter).
    ProxmoxDatacenter,
    /// vCenter or a single ESXi host.
    Vmware,
    /// Nutanix Prism Central or Prism Element.
    Nutanix,
}

impl Source {
    /// Port of its web interface and API.
    pub fn default_port(self) -> u16 {
        match self {
            Self::Proxmox => 8006,
            Self::ProxmoxDatacenter => 8443,
            Self::Vmware => 443,
            Self::Nutanix => 9440,
        }
    }
}

impl Item {
    /// Order in the inventory.
    pub(crate) fn order(&self) -> impl Ord + '_ {
        let guest = matches!(self.kind, Kind::Vm | Kind::Container);
        (guest, self.vmid, self.name.to_lowercase(), &self.key)
    }
}

/// Icon of a guest whose system is described by `os`.
pub(crate) fn guest_icon(windows: bool, os: &str) -> &'static str {
    let os = os.to_lowercase();
    match () {
        () if windows => "windows",
        () if os.contains("debian") => "debian",
        () if os.contains("ubuntu") => "ubuntu",
        () => "linux",
    }
}

pub(crate) fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().trim().to_owned()
}

/// Address without its prefix length, if another machine can connect to it.
pub(crate) fn usable(text: &str) -> Option<IpAddr> {
    let ip: IpAddr = text.split('/').next()?.trim().parse().ok()?;
    let bad = ip.is_loopback() || ip.is_unspecified() || ip.is_multicast();
    let link_local = match ip {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unicast_link_local(),
    };
    (!bad && !link_local).then_some(ip)
}

/// Interfaces a guest makes for its own containers.
fn is_virtual(interface: &str) -> bool {
    let name = interface.to_lowercase();
    [
        "docker",
        "br-",
        "veth",
        "virbr",
        "cni",
        "flannel",
        "cali",
        "podman",
        "lxc",
        "kube",
        "tailscale",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

/// How many leading bits two addresses share; 0 for different families.
fn shared_bits(a: IpAddr, b: Option<IpAddr>) -> u32 {
    match (a, b) {
        (IpAddr::V4(a), Some(IpAddr::V4(b))) => (u32::from(a) ^ u32::from(b)).leading_zeros(),
        (IpAddr::V6(a), Some(IpAddr::V6(b))) => (u128::from(a) ^ u128::from(b)).leading_zeros(),
        _ => 0,
    }
}

/// `(interface, address)` pairs in the order to offer them: IPv4 first, those
/// close to the node's own address before others.
pub(crate) fn rank(found: Vec<(String, String)>, node: Option<IpAddr>) -> Vec<String> {
    let mut list: Vec<(bool, IpAddr)> = found
        .iter()
        .filter_map(|(interface, address)| Some((is_virtual(interface), usable(address)?)))
        .collect();
    if list.iter().any(|(inside, _)| !inside) {
        list.retain(|(inside, _)| !inside);
    }
    list.sort_by_key(|(_, ip)| (ip.is_ipv6(), Reverse(shared_bits(*ip, node))));
    let mut out: Vec<String> = Vec::new();
    for (_, ip) in list {
        let ip = ip.to_string();
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect()
    }

    #[test]
    fn the_address_near_the_node_comes_first() {
        let found = pairs(&[
            ("lo", "127.0.0.1"),
            ("docker0", "172.17.0.1"),
            ("eth0", "fe80::1"),
            ("eth0", "2001:db8::9"),
            ("eth0", "192.168.7.3"),
            ("eth1", "10.9.0.11/24"),
            ("eth1", "10.9.0.11"),
        ]);
        let near = "10.9.0.1".parse().ok();
        assert_eq!(
            rank(found, near),
            ["10.9.0.11", "192.168.7.3", "2001:db8::9"]
        );
        // Nothing else: better than none.
        assert_eq!(
            rank(pairs(&[("docker0", "172.17.0.1")]), None),
            ["172.17.0.1"]
        );
        assert!(rank(pairs(&[("eth0", "169.254.1.1"), ("eth0", "dhcp")]), None).is_empty());
    }
}
