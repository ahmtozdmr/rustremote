//! Proxmox VE: nodes, virtual machines and containers of a cluster.
//!
//! Only `GET` requests are sent, except for the login with a password.

use std::net::IpAddr;
use std::sync::Arc;

use reqwest::header::{HeaderMap, AUTHORIZATION, CONTENT_TYPE, COOKIE};
use rustremote_core::device_passwords::is_api_token;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use zeroize::Zeroizing;

use crate::common::{guest_icon, rank, text, usable, Inventory, Item, Kind, NoAddress, Source};
use crate::error::{Result, VirtualError};
use crate::http::{encode, secret_header, Http, Login, Server};

/// Guests asked at the same time.
const PARALLEL: usize = 8;

/// A client that is logged in.
#[derive(Clone)]
struct Client {
    http: Http,
}

impl Client {
    /// Connect and log in.
    async fn connect(server: &Server, login: &Login) -> Result<Self> {
        let mut client = Self {
            http: Http::new(server)?,
        };
        let username = login.username.trim();
        let mut headers = HeaderMap::new();
        if is_api_token(username) {
            let value = Zeroizing::new(format!("PVEAPIToken={username}={}", login.secret.trim()));
            headers.insert(AUTHORIZATION, secret_header(&value)?);
        } else {
            let cookie = encode(&client.ticket(username, &login.secret).await?);
            let value = Zeroizing::new(format!("PVEAuthCookie={}", cookie.as_str()));
            headers.insert(COOKIE, secret_header(&value)?);
        }
        client.http.set_headers(headers)?;
        client.get("/version").await?;
        Ok(client)
    }

    async fn ticket(&self, username: &str, password: &str) -> Result<Zeroizing<String>> {
        let realm = if username.contains('@') { "" } else { "@pam" };
        let body = Zeroizing::new(format!(
            "username={}&password={}",
            encode(&format!("{username}{realm}")).as_str(),
            encode(password).as_str()
        ));
        let request = self
            .http
            .post("/api2/json/access/ticket")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body.as_bytes().to_vec());
        let data = self.http.json(request).await?["data"].take();
        let ticket = data["ticket"].as_str().ok_or(VirtualError::LoginRefused)?;
        if ticket.starts_with("PVE:!tfa!") || !data["NeedTFA"].is_null() {
            return Err(VirtualError::SecondFactor);
        }
        Ok(Zeroizing::new(ticket.to_owned()))
    }

    /// The `data` of a `GET` request; `path` starts with `/`.
    async fn get(&self, path: &str) -> Result<Value> {
        let request = self.http.get(&format!("/api2/json{path}"));
        let mut json = self.http.json(request).await?;
        match json.get_mut("data") {
            Some(data) => Ok(data.take()),
            None => Err(VirtualError::WrongServer(200)),
        }
    }
}

fn flag(value: &Value) -> bool {
    value.as_u64() == Some(1) || value.as_bool() == Some(true) || value.as_str() == Some("1")
}

/// Names end up in paths of further requests.
pub(crate) fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.".contains(c))
        && !name.contains("..")
}

/// Fixed addresses in a configuration: `net0` of a container, `ipconfig0` of a
/// machine set up by cloud-init.
pub(crate) fn configured(config: &Value, prefix: &str) -> Vec<(String, String)> {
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

pub(crate) fn is_windows(os: &str) -> bool {
    ["win", "w2k", "wxp", "wvista"]
        .iter()
        .any(|prefix| os.starts_with(prefix))
}

/// Addresses of a node's own network, the interface with the default route first.
pub(crate) fn from_node(data: &Value) -> Vec<(String, String)> {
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
    let os = text(&config, "ostype");
    item.windows = is_windows(&os);
    item.icon = guest_icon(item.windows, &os);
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
                Err(VirtualError::Denied) => why = NoAddress::Denied,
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
                Err(VirtualError::Denied) => why = NoAddress::Denied,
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
pub(crate) fn parse_resources(data: &Value) -> (Vec<Item>, usize) {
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
            icon: "proxmox",
            description: String::new(),
            management: None,
            addresses: Vec::new(),
            no_address: Some(NoAddress::Unknown),
            tags: text(entry, "tags")
                .split([';', ',', ' '])
                .filter(|tag| !tag.is_empty())
                .map(str::to_owned)
                .collect(),
        });
    }
    items.sort_by(|a, b| a.order().cmp(&b.order()));
    (items, templates)
}

/// Read the inventory. A guest that cannot be asked is listed without an
/// address.
pub(crate) async fn read(
    server: &Server,
    login: &Login,
    progress: &mut (dyn FnMut(usize, usize) + Send),
) -> Result<Inventory> {
    let client = &Client::connect(server, login).await?;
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
        item.addresses = local
            .then(|| client.http.host.clone())
            .into_iter()
            .collect();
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
        .unwrap_or_else(|| client.http.host.clone());
    let cluster_id = match &node {
        Some(node) => root_certificate(client, node).await,
        None => None,
    };

    let near = client.http.ip();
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
        out.push(item.map_err(|_| VirtualError::Cancelled)?);
    }
    for item in &mut out {
        let what = match (item.kind, item.vmid) {
            (Kind::Vm, Some(id)) => format!("VM {id}"),
            (Kind::Container, Some(id)) => format!("CT {id}"),
            _ => "VE".to_owned(),
        };
        item.description = format!("Proxmox {what} ({name})");
        if item.kind == Kind::Node {
            let known = client.http.port == Source::Proxmox.default_port();
            item.management = Some(match known {
                true => "proxmox".to_owned(),
                false => format!(":{}", client.http.port),
            });
        }
    }
    out.sort_by(|a, b| a.order().cmp(&b.order()));
    Ok(Inventory {
        cluster_id: cluster_id
            .unwrap_or_else(|| format!("{}:{}", client.http.host, client.http.port)),
        name,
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
