//! Nodes, virtual machines and containers of a cluster, with their addresses.

use std::net::IpAddr;
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::client::Client;
use crate::error::{ProxmoxError, Result};

/// Guests asked at the same time.
const PARALLEL: usize = 8;

/// What an [`Item`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A Proxmox server.
    Node,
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
    /// The QEMU guest agent is off or does not answer.
    NoAgent,
    /// The login may not ask the guest agent (`VM.GuestAgent.Audit`, before
    /// Proxmox VE 9 `VM.Monitor`).
    Denied,
    /// It answered, without a usable address.
    Unknown,
}

/// A node or guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// `node/pve1`, `qemu/101` or `lxc/201`: stays the same when a guest is
    /// renamed or moved to another node.
    pub key: String,
    /// What it is.
    pub kind: Kind,
    /// Name in Proxmox.
    pub name: String,
    /// Node it is on.
    pub node: String,
    /// Number of a guest.
    pub vmid: Option<u32>,
    /// Running, or for a node online.
    pub running: bool,
    /// Its system is Windows.
    pub windows: bool,
    /// System of a container (`debian`, …) or type of a VM (`l26`, …).
    pub os: String,
    /// Usable addresses, the most likely one first.
    pub addresses: Vec<String>,
    /// Set when `addresses` is empty.
    pub no_address: Option<NoAddress>,
    /// Tags in Proxmox.
    pub tags: Vec<String>,
}

/// What a login can see of a cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Inventory {
    /// Tells clusters apart: many are called "pve".
    pub cluster_id: String,
    /// Name of the cluster, or of a single node.
    pub name: String,
    /// Port of its web interface.
    pub port: u16,
    /// Nodes, then guests by number.
    pub items: Vec<Item>,
    /// Templates, which are left out.
    pub templates: usize,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().trim().to_owned()
}

fn flag(value: &Value) -> bool {
    value.as_u64() == Some(1) || value.as_bool() == Some(true) || value.as_str() == Some("1")
}

/// Names end up in paths of further requests.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.".contains(c))
        && !name.contains("..")
}

/// Address without its prefix length, if another machine can connect to it.
fn usable(text: &str) -> Option<IpAddr> {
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
fn rank(found: Vec<(String, String)>, node: Option<IpAddr>) -> Vec<String> {
    let mut list: Vec<(bool, IpAddr)> = found
        .iter()
        .filter_map(|(interface, address)| Some((is_virtual(interface), usable(address)?)))
        .collect();
    if list.iter().any(|(inside, _)| !inside) {
        list.retain(|(inside, _)| !inside);
    }
    list.sort_by_key(|(_, ip)| (ip.is_ipv6(), std::cmp::Reverse(shared_bits(*ip, node))));
    let mut out: Vec<String> = Vec::new();
    for (_, ip) in list {
        let ip = ip.to_string();
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

/// Fixed addresses in a configuration: `net0` of a container, `ipconfig0` of a
/// machine set up by cloud-init.
fn configured(config: &Value, prefix: &str) -> Vec<(String, String)> {
    let Some(map) = config.as_object() else {
        return Vec::new();
    };
    let numbered = |key: &str| {
        key.strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    map.iter()
        .filter(|(key, _)| numbered(key))
        .filter_map(|(_, value)| value.as_str())
        .flat_map(|value| value.split(','))
        .filter_map(|part| part.split_once('='))
        .filter(|(name, _)| matches!(*name, "ip" | "ip6"))
        .map(|(_, address)| (String::new(), address.to_owned()))
        .collect()
}

/// The answer of the guest agent.
fn from_agent(data: &Value) -> Vec<(String, String)> {
    let interfaces = data["result"].as_array().into_iter().flatten();
    interfaces
        .flat_map(|interface| {
            let name = text(interface, "name");
            let addresses = interface["ip-addresses"].as_array().into_iter().flatten();
            addresses.map(move |ip| (name.clone(), text(ip, "ip-address")))
        })
        .collect()
}

/// The interfaces of a running container.
fn from_container(data: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for interface in data.as_array().into_iter().flatten() {
        let name = text(interface, "name");
        for key in ["inet", "inet6"] {
            for address in text(interface, key).split_whitespace() {
                out.push((name.clone(), address.to_owned()));
            }
        }
    }
    out
}

/// `agent` of a VM: `1`, `enabled=1,…` or `1,fstrim_cloned_disks=1`.
fn agent_on(config: &Value) -> bool {
    let value = &config["agent"];
    flag(value)
        || value
            .as_str()
            .unwrap_or_default()
            .split(',')
            .any(|part| matches!(part.trim(), "1" | "enabled=1"))
}

fn is_windows(os: &str) -> bool {
    ["win", "w2k", "wxp", "wvista"]
        .iter()
        .any(|prefix| os.starts_with(prefix))
}

/// Addresses of a node's own network, the interface with the default route first.
fn from_node(data: &Value) -> Vec<(String, String)> {
    let mut list: Vec<&Value> = data.as_array().into_iter().flatten().collect();
    list.sort_by_key(|entry| entry["gateway"].as_str().is_none());
    let pairs = list.into_iter().flat_map(|entry| {
        ["address", "address6"].map(|key| (text(entry, "iface"), text(entry, key)))
    });
    pairs.collect()
}

/// Ask for what the resource list does not have.
async fn complete(client: &Client, item: &mut Item, node: Option<IpAddr>) {
    if item.kind == Kind::Node {
        // The address in the cluster status may be one of a separate network
        // for the cluster, which cannot be reached from here.
        let network = client.get(&format!("/nodes/{}/network", item.node)).await;
        let mut found = rank(from_node(&network.unwrap_or_default()), node);
        found.retain(|address| !item.addresses.contains(address));
        found.append(&mut item.addresses);
        item.no_address = found.is_empty().then_some(NoAddress::Unknown);
        item.addresses = found;
        return;
    }
    let kind = if item.kind == Kind::Vm { "qemu" } else { "lxc" };
    let Some(vmid) = item.vmid else { return };
    let path = format!("/nodes/{}/{kind}/{vmid}", item.node);
    let config = client
        .get(&format!("{path}/config"))
        .await
        .unwrap_or_default();
    item.os = text(&config, "ostype");
    item.windows = is_windows(&item.os);
    let mut why = if item.running {
        NoAddress::Unknown
    } else {
        NoAddress::Stopped
    };
    if item.kind == Kind::Container {
        item.addresses = rank(configured(&config, "net"), node);
        if item.addresses.is_empty() && item.running {
            match client.get(&format!("{path}/interfaces")).await {
                Ok(data) => item.addresses = rank(from_container(&data), node),
                Err(ProxmoxError::Denied) => why = NoAddress::Denied,
                Err(_) => {}
            }
        }
    } else {
        // A login that may not read the configuration may still ask the agent.
        if item.running && (agent_on(&config) || config.is_null()) {
            match client
                .get(&format!("{path}/agent/network-get-interfaces"))
                .await
            {
                Ok(data) => item.addresses = rank(from_agent(&data), node),
                Err(ProxmoxError::Denied) => why = NoAddress::Denied,
                Err(_) => why = NoAddress::NoAgent,
            }
        } else if item.running {
            why = NoAddress::NoAgent;
        }
        if item.addresses.is_empty() {
            item.addresses = rank(configured(&config, "ipconfig"), node);
        }
    }
    item.no_address = item.addresses.is_empty().then_some(why);
}

/// Nodes and guests of the resource list, and the number of templates.
fn parse_resources(data: &Value) -> (Vec<Item>, usize) {
    let mut templates = 0;
    let mut items = Vec::new();
    for entry in data.as_array().into_iter().flatten() {
        let kind = match entry["type"].as_str() {
            Some("node") => Kind::Node,
            Some("qemu") => Kind::Vm,
            Some("lxc") => Kind::Container,
            _ => continue,
        };
        if flag(&entry["template"]) {
            templates += 1;
            continue;
        }
        let node = text(entry, "node");
        let vmid = entry["vmid"].as_u64().and_then(|id| u32::try_from(id).ok());
        if !plain(&node) || (kind != Kind::Node && vmid.is_none()) {
            continue;
        }
        let (key, fallback) = match (kind, vmid) {
            (Kind::Vm, Some(id)) => (format!("qemu/{id}"), format!("VM {id}")),
            (Kind::Container, Some(id)) => (format!("lxc/{id}"), format!("CT {id}")),
            _ => (format!("node/{node}"), node.clone()),
        };
        let name = Some(text(entry, "name")).filter(|name| !name.is_empty() && kind != Kind::Node);
        let status = entry["status"].as_str().unwrap_or_default();
        items.push(Item {
            key,
            kind,
            name: name.unwrap_or(fallback),
            node,
            vmid: vmid.filter(|_| kind != Kind::Node),
            running: matches!(status, "running" | "online"),
            windows: false,
            os: String::new(),
            addresses: Vec::new(),
            no_address: Some(NoAddress::Unknown),
            tags: text(entry, "tags")
                .split([';', ',', ' '])
                .filter(|tag| !tag.is_empty())
                .map(str::to_owned)
                .collect(),
        });
    }
    items.sort_by(|a, b| {
        (a.kind != Kind::Node, a.vmid, &a.name).cmp(&(b.kind != Kind::Node, b.vmid, &b.name))
    });
    (items, templates)
}

/// Read the inventory. A guest that cannot be asked is listed without an
/// address. `progress` gets the number of requests done and of all.
pub async fn fetch(client: &Client, mut progress: impl FnMut(usize, usize)) -> Result<Inventory> {
    let (mut items, templates) = parse_resources(&client.get("/cluster/resources").await?);
    // Needs Sys.Audit on "/"; a login for some machines only lacks it.
    let status = client.get("/cluster/status").await.unwrap_or_default();
    let status: Vec<Value> = status.as_array().cloned().unwrap_or_default();
    let nodes: Vec<&Value> = status.iter().filter(|e| e["type"] == "node").collect();
    let single = items.iter().filter(|item| item.kind == Kind::Node).count() == 1;
    // The node that was asked is reachable under the address used.
    let (mut asked, mut settled) = (None, None);
    for item in items.iter_mut().filter(|item| item.kind == Kind::Node) {
        let known = nodes.iter().find(|node| text(node, "name") == item.name);
        let local = single || known.is_some_and(|node| flag(&node["local"]));
        if local {
            asked = Some(item.node.clone());
            settled = Some(item.key.clone());
        }
        // The address that works from here comes first.
        item.addresses = local.then(|| client.host.clone()).into_iter().collect();
        let ip = known
            .and_then(|node| usable(&text(node, "ip")))
            .map(|ip| ip.to_string());
        if let Some(ip) = ip.filter(|ip| !item.addresses.contains(ip)) {
            item.addresses.push(ip);
        }
        item.no_address = item.addresses.is_empty().then_some(NoAddress::Unknown);
    }
    let cluster = status
        .iter()
        .find(|e| e["type"] == "cluster")
        .map(|e| text(e, "name"));
    let first = items
        .iter()
        .find(|item| item.kind == Kind::Node && item.running);
    let node = asked.or_else(|| first.map(|item| item.node.clone()));
    let name = cluster
        .filter(|name| !name.is_empty())
        .or_else(|| node.clone())
        .unwrap_or_else(|| client.host.clone());
    let cluster_id = match &node {
        Some(node) => root_certificate(client, node).await,
        None => None,
    };

    let near = client.host.parse().ok();
    let ask = |item: &Item| {
        item.kind != Kind::Node || (item.running && settled.as_ref() != Some(&item.key))
    };
    let total = items.iter().filter(|item| ask(item)).count();
    let limit = Arc::new(Semaphore::new(PARALLEL));
    let mut running = JoinSet::new();
    let (mut done, mut out) = (0, Vec::with_capacity(items.len()));
    progress(0, total);
    for mut item in items {
        if !ask(&item) {
            out.push(item);
            continue;
        }
        let (client, limit) = (client.clone(), Arc::clone(&limit));
        running.spawn(async move {
            // Never closed.
            let _permit = limit.acquire().await;
            complete(&client, &mut item, near).await;
            item
        });
    }
    // Dropping the set, when the caller gives up, stops the open requests.
    while let Some(item) = running.join_next().await {
        done += 1;
        progress(done, total);
        out.push(item.map_err(|_| ProxmoxError::Cancelled)?);
    }
    out.sort_by(|a, b| {
        (a.kind != Kind::Node, a.vmid, &a.name).cmp(&(b.kind != Kind::Node, b.vmid, &b.name))
    });
    Ok(Inventory {
        cluster_id: cluster_id.unwrap_or_else(|| format!("{}:{}", client.host, client.port)),
        name,
        port: client.port,
        items: out,
        templates,
    })
}

/// Fingerprint of the cluster's own certificate authority, which every login
/// may read and every node shares.
async fn root_certificate(client: &Client, node: &str) -> Option<String> {
    let list = client
        .get(&format!("/nodes/{node}/certificates/info"))
        .await
        .ok()?;
    let root = list
        .as_array()?
        .iter()
        .find(|c| c["filename"] == "pve-root-ca.pem")?;
    Some(text(root, "fingerprint")).filter(|fingerprint| !fingerprint.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    #[test]
    fn configurations_are_read() {
        let ct =
            json!({"net0": "name=eth0,bridge=vmbr0,ip=10.0.0.5/24,ip6=auto", "netx": "ip=1.1.1.1"});
        assert_eq!(rank(configured(&ct, "net"), None), ["10.0.0.5"]);
        let vm = json!({"ipconfig0": "ip=10.0.0.6/24,gw=10.0.0.1", "net0": "virtio=AA"});
        assert_eq!(rank(configured(&vm, "ipconfig"), None), ["10.0.0.6"]);
        for (value, on) in [
            (json!("1"), true),
            (json!(1), true),
            (json!("enabled=1,type=virtio"), true),
            (json!("0"), false),
            (json!("enabled=0"), false),
            (Value::Null, false),
        ] {
            assert_eq!(agent_on(&json!({"agent": value})), on);
        }
        assert!(is_windows("win11") && is_windows("w2k19") && !is_windows("l26"));
    }

    #[test]
    fn resources_become_items() {
        let (items, templates) = parse_resources(&json!([
            {"type": "qemu", "vmid": 101, "name": "web", "node": "pve1", "status": "running", "tags": "a;b", "template": 0},
            {"type": "lxc", "vmid": 100, "node": "pve1", "status": "stopped"},
            {"type": "qemu", "vmid": 900, "name": "t", "node": "pve1", "template": 1},
            {"type": "qemu", "vmid": 9, "name": "x", "node": "../../etc"},
            {"type": "storage", "node": "pve1"},
            {"type": "node", "node": "pve1", "status": "online"}
        ]));
        let keys: Vec<_> = items
            .iter()
            .map(|i| (i.key.as_str(), i.name.as_str(), i.running))
            .collect();
        assert_eq!(
            keys,
            [
                ("node/pve1", "pve1", true),
                ("lxc/100", "CT 100", false),
                ("qemu/101", "web", true)
            ]
        );
        assert_eq!(
            (templates, items[2].tags.as_slice()),
            (1, ["a".to_owned(), "b".to_owned()].as_slice())
        );
    }
}
