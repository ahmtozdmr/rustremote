//! Proxmox Datacenter Manager: the Proxmox VE clusters it manages, in one go.
//!
//! It knows nodes, guests and their configuration, but it does not pass on
//! questions to the guest agent. Addresses that are not configured come from the
//! clusters themselves, see [`Datacenter::read`]. Only `GET` requests are sent,
//! except for the login with a password.

use std::sync::Arc;

use reqwest::header::{HeaderMap, AUTHORIZATION, CONTENT_TYPE, COOKIE};
use rustremote_core::device_passwords::is_api_token;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use zeroize::Zeroizing;

use crate::common::{guest_icon, rank, text, usable, Inventory, Item, Kind, NoAddress, Source};
use crate::error::{Result, VirtualError};
use crate::http::{encode, secret_header, split_address, Http, Login, Server};
use crate::proxmox;

/// Clusters read at the same time.
const CLUSTERS: usize = 4;
/// Requests to Datacenter Manager at the same time; each one goes on to a cluster.
const PARALLEL: usize = 8;

/// A way into a cluster that Datacenter Manager uses itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Address or name.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Certificate it is expected to have, as `AB:CD:…`.
    pub fingerprint: Option<String>,
}

/// Why a cluster was not read itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// Datacenter Manager could not read it.
    NotListed,
    /// There is no login for it.
    NoLogin,
    /// It refused the login.
    Refused,
    /// The account asks for a second factor.
    SecondFactor,
    /// The login may not read the inventory.
    Denied,
    /// Its certificate is not the expected one.
    Certificate,
    /// Another cluster answers there.
    OtherCluster,
    /// No connection from this computer.
    Unreachable,
}

impl From<&VirtualError> for Problem {
    fn from(err: &VirtualError) -> Self {
        match err {
            VirtualError::LoginRefused => Self::Refused,
            VirtualError::SecondFactor => Self::SecondFactor,
            VirtualError::Denied => Self::Denied,
            VirtualError::UntrustedCertificate { .. } => Self::Certificate,
            VirtualError::OtherCluster => Self::OtherCluster,
            _ => Self::Unreachable,
        }
    }
}

/// One cluster, or a single node, of a Datacenter Manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cluster {
    /// Its name in Datacenter Manager, unique there.
    pub name: String,
    /// Stands for the cluster as long as it was not read itself.
    pub listed_id: String,
    /// What is known. [`Inventory::cluster_id`] is `listed_id` until the
    /// cluster was read itself.
    pub inventory: Inventory,
    /// Where it can be reached.
    pub endpoints: Vec<Endpoint>,
    /// `None` once it was read itself.
    pub problem: Option<Problem>,
}

impl Cluster {
    /// Read the cluster itself with the first of `ways` that can be reached.
    /// Returns which one that was. What only Datacenter Manager sees stays.
    pub async fn read(
        &mut self,
        ways: &[(Server, Login)],
        progress: &mut (dyn FnMut(usize, usize) + Send),
    ) -> Result<usize> {
        let mut lost = VirtualError::LoginRefused;
        for (at, (server, login)) in ways.iter().enumerate() {
            match proxmox::read(server, login, progress).await {
                Ok(inventory) if self.is_same(&inventory) => {
                    self.merge(inventory);
                    return Ok(at);
                }
                Ok(_) => {
                    self.problem = Some(Problem::OtherCluster);
                    return Err(VirtualError::OtherCluster);
                }
                // Another node may answer. A refused login is not tried again.
                Err(err @ VirtualError::Unreachable(_)) => lost = err,
                Err(err) => {
                    self.problem = Some((&err).into());
                    return Err(err);
                }
            }
        }
        self.problem = Some((&lost).into());
        Err(lost)
    }

    /// Whether something in `own` is listed here too. Without anything to
    /// compare it is taken for the same.
    fn is_same(&self, own: &Inventory) -> bool {
        let (listed, own) = (&self.inventory.items, &own.items);
        let mut pairs = own.iter().flat_map(|a| listed.iter().map(move |b| (a, b)));
        listed.is_empty()
            || own.is_empty()
            || pairs.any(|(a, b)| a.key == b.key && a.name == b.name)
    }

    fn merge(&mut self, own: Inventory) {
        let listed = std::mem::replace(&mut self.inventory, own);
        let items = &mut self.inventory.items;
        for old in listed.items {
            match items.iter_mut().find(|item| item.key == old.key) {
                None => items.push(old),
                Some(item) if item.addresses.is_empty() && !old.addresses.is_empty() => {
                    item.addresses = old.addresses;
                    item.no_address = None;
                }
                Some(_) => {}
            }
        }
        items.sort_by(|a, b| a.order().cmp(&b.order()));
        self.inventory.templates = self.inventory.templates.max(listed.templates);
        self.problem = None;
    }

    /// Running guests whose address only the cluster itself can tell.
    pub fn unknown(&self) -> usize {
        let items = self.inventory.items.iter();
        items
            .filter(|item| item.no_address == Some(NoAddress::Cluster))
            .count()
    }
}

#[derive(Clone)]
struct Client {
    http: Http,
}

impl Client {
    async fn connect(server: &Server, login: &Login) -> Result<Self> {
        let mut client = Self {
            http: Http::new(server)?,
        };
        let username = login.username.trim();
        let mut headers = HeaderMap::new();
        if is_api_token(username) {
            let value = Zeroizing::new(format!("PDMAPIToken={username}:{}", login.secret.trim()));
            headers.insert(AUTHORIZATION, secret_header(&value)?);
        } else {
            headers.insert(COOKIE, client.ticket(username, &login.secret).await?);
        }
        client.http.set_headers(headers)?;
        client.get("/version").await?;
        Ok(client)
    }

    /// The cookie of a new session.
    async fn ticket(&self, username: &str, password: &str) -> Result<reqwest::header::HeaderValue> {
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
        let answer = self.http.send(request).await?;
        match answer.status {
            200 => {}
            401 | 403 => return Err(VirtualError::LoginRefused),
            status => return Err(VirtualError::WrongServer(status)),
        }
        let json: Value =
            serde_json::from_slice(&answer.body).map_err(|_| VirtualError::WrongServer(200))?;
        // Only the first half of a login with two factors is in the answer; a
        // whole ticket comes as a cookie.
        let ticket = json["data"]["ticket"].as_str().unwrap_or_default();
        if ticket.starts_with("PDM:!tfa!") {
            return Err(VirtualError::SecondFactor);
        }
        match answer.cookie {
            Some(cookie) => Ok(cookie),
            None if !ticket.is_empty() => {
                let value = Zeroizing::new(format!("PDMAuthCookie={}", encode(ticket).as_str()));
                secret_header(&value)
            }
            None => Err(VirtualError::WrongServer(200)),
        }
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let request = self.http.get(&format!("/api2/json{path}"));
        let mut json = self.http.json(request).await?;
        match json.get_mut("data") {
            Some(data) => Ok(data.take()),
            None => Err(VirtualError::WrongServer(200)),
        }
    }
}

/// A Datacenter Manager after the login, with the clusters it lists.
pub struct Datacenter {
    client: Client,
    /// The clusters; their guests have no addresses yet.
    pub clusters: Vec<Cluster>,
}

/// Id of a Datacenter Manager in [`crate::Links`].
pub fn datacenter_id(host: &str, port: u16) -> String {
    format!("pdm:{host}:{port}")
}

/// An entry of its resource list as Proxmox VE itself writes it.
fn as_in_ve(mut entry: Value) -> Value {
    let kind = text(&entry, "type");
    entry["type"] = json!(kind.strip_prefix("pve-").unwrap_or_default());
    let tags: Vec<&str> = entry["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    entry["tags"] = json!(tags.join(";"));
    entry
}

/// `10.0.0.1,fingerprint=AB:CD:…`, also written with `hostname=`.
fn endpoint(entry: &Value) -> Option<Endpoint> {
    let line = entry.as_str()?;
    let (mut host, mut fingerprint) = (None, None);
    for part in line.split(',') {
        match part.split_once('=') {
            None => host = Some(part),
            Some(("hostname", name)) => host = Some(name),
            Some(("fingerprint", print)) => fingerprint = Some(print.trim().to_uppercase()),
            Some(_) => {}
        }
    }
    let (host, port) = split_address(host?, Source::Proxmox.default_port()).ok()?;
    Some(Endpoint {
        host,
        port,
        fingerprint,
    })
}

/// The clusters of the resource list, by name.
fn clusters(resources: Value, remotes: &Value, id: &str) -> Vec<Cluster> {
    let Value::Array(resources) = resources else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for mut entry in resources {
        let name = text(&entry, "remote");
        let list = remotes.as_array().into_iter().flatten();
        let remote = list.into_iter().find(|remote| text(remote, "id") == name);
        // Backup servers have no guests.
        if !proxmox::plain(&name) || remote.is_some_and(|remote| text(remote, "type") == "pbs") {
            continue;
        }
        let failed = !text(&entry, "error").is_empty();
        let listed = match entry["resources"].take() {
            Value::Array(list) => list,
            _ => Vec::new(),
        };
        // Without the list of remotes the entries tell what it is.
        let backup = |entry: &Value| text(entry, "type").starts_with("pbs-");
        if listed.iter().any(backup) {
            continue;
        }
        let listed: Vec<Value> = listed.into_iter().map(as_in_ve).collect();
        let (items, templates) = proxmox::parse_resources(&Value::Array(listed));
        let endpoints = remote
            .and_then(|remote| remote["nodes"].as_array())
            .into_iter()
            .flatten()
            .filter_map(endpoint)
            .collect();
        let listed_id = format!("{id}/{name}");
        out.push(Cluster {
            inventory: Inventory {
                cluster_id: listed_id.clone(),
                name: name.clone(),
                items,
                templates,
            },
            listed_id,
            name,
            endpoints,
            problem: Some(match failed {
                true => Problem::NotListed,
                false => Problem::NoLogin,
            }),
        });
    }
    out.sort_by_key(|cluster| cluster.name.to_lowercase());
    out
}

/// Fill in what Datacenter Manager can tell about one node or guest.
async fn complete(
    client: &Client,
    remote: &str,
    item: &mut Item,
    status: &Value,
    near: Option<std::net::IpAddr>,
) {
    let base = format!("/pve/remotes/{remote}");
    if item.kind == Kind::Node {
        let network = match item.running {
            true => {
                let path = format!("{base}/nodes/{}/network", item.node);
                client.get(&path).await.unwrap_or_default()
            }
            false => Value::Null,
        };
        let mut found = rank(proxmox::from_node(&network), near);
        let known = status.as_array().into_iter().flatten();
        let own = known
            .filter(|entry| entry["type"] == "node" && text(entry, "name") == item.name)
            .find_map(|entry| usable(&text(entry, "ip")));
        if let Some(ip) = own.map(|ip| ip.to_string()) {
            if !found.contains(&ip) {
                found.push(ip);
            }
        }
        item.no_address = found.is_empty().then_some(NoAddress::Unknown);
        item.addresses = found;
        item.management = Some("proxmox".to_owned());
        item.description = format!("Proxmox VE ({remote})");
        return;
    }
    let Some(vmid) = item.vmid else { return };
    let (kind, prefix, what) = match item.kind {
        Kind::Vm => ("qemu", "ipconfig", "VM"),
        _ => ("lxc", "net", "CT"),
    };
    let path = format!(
        "{base}/{kind}/{vmid}/config?state=active&node={}",
        item.node
    );
    let config = client.get(&path).await.unwrap_or_default();
    let os = text(&config, "ostype");
    item.windows = proxmox::is_windows(&os);
    item.icon = guest_icon(item.windows, &os);
    item.description = format!("Proxmox {what} {vmid} ({remote})");
    item.addresses = rank(proxmox::configured(&config, prefix), near);
    item.no_address = item.addresses.is_empty().then_some(match item.running {
        true => NoAddress::Cluster,
        false => NoAddress::Stopped,
    });
}

/// What a part of the work reports: `(cluster, done, total)`.
type Report = mpsc::UnboundedSender<(usize, usize, usize)>;

/// Fill in the items the cluster itself has said nothing about.
async fn details(
    client: &Client,
    limit: &Arc<Semaphore>,
    cluster: &mut Cluster,
    progress: &mut (dyn FnMut(usize, usize) + Send),
) {
    let items = std::mem::take(&mut cluster.inventory.items);
    // The description is written together with the rest.
    let (known, open): (Vec<Item>, Vec<Item>) = items
        .into_iter()
        .partition(|item| !item.description.is_empty());
    cluster.inventory.items = known;
    if open.is_empty() {
        return;
    }
    let path = format!("/pve/remotes/{}/cluster-status", cluster.name);
    // Needs the right to see the whole cluster.
    let status = Arc::new(client.get(&path).await.unwrap_or_default());
    let near = cluster.endpoints.first().and_then(|e| e.host.parse().ok());
    let total = open.len();
    progress(0, total);
    let mut running = JoinSet::new();
    for mut item in open {
        let (client, limit) = (client.clone(), Arc::clone(limit));
        let (remote, status) = (cluster.name.clone(), Arc::clone(&status));
        running.spawn(async move {
            // Never closed.
            let _permit = limit.acquire().await;
            complete(&client, &remote, &mut item, &status, near).await;
            item
        });
    }
    let items = &mut cluster.inventory.items;
    let mut done = 0;
    while let Some(item) = running.join_next().await {
        items.extend(item.ok());
        done += 1;
        progress(done, total);
    }
    let mut nodes = items.iter_mut().filter(|item| item.kind == Kind::Node);
    // A single node is where Datacenter Manager connects to.
    if let (Some(node), None, Some(first)) = (nodes.next(), nodes.next(), cluster.endpoints.first())
    {
        if node.addresses.is_empty() {
            node.addresses = vec![first.host.clone()];
            node.no_address = None;
        }
    }
    items.sort_by(|a, b| a.order().cmp(&b.order()));
}

impl Datacenter {
    /// Log in and list the clusters.
    pub async fn open(server: &Server, login: &Login) -> Result<Self> {
        let client = Client::connect(server, login).await?;
        let resources = client.get("/resources/list").await?;
        let remotes = client.get("/remotes/remote").await.unwrap_or_default();
        let id = datacenter_id(&server.host, server.port);
        Ok(Self {
            clusters: clusters(resources, &remotes, &id),
            client,
        })
    }

    /// Read every cluster: itself where `ways` has a login for it, else what
    /// Datacenter Manager knows. One that fails does not stop the others.
    /// `ways` belongs to [`Self::clusters`], in the same order.
    pub async fn read(
        self,
        ways: Vec<Vec<(Server, Login)>>,
        progress: &mut (dyn FnMut(usize, usize) + Send),
    ) -> Result<Vec<Cluster>> {
        let (report, mut reports): (Report, _) = mpsc::unbounded_channel();
        let clusters_at_once = Arc::new(Semaphore::new(CLUSTERS));
        let requests = Arc::new(Semaphore::new(PARALLEL));
        let count = self.clusters.len();
        let mut running = JoinSet::new();
        let ways = ways.into_iter().chain(std::iter::repeat_with(Vec::new));
        for (at, (mut cluster, ways)) in self.clusters.into_iter().zip(ways).enumerate() {
            let (client, report) = (self.client.clone(), report.clone());
            let (at_once, requests) = (Arc::clone(&clusters_at_once), Arc::clone(&requests));
            running.spawn(async move {
                let _permit = at_once.acquire().await;
                let mut progress = |done, total| {
                    let _ = report.send((at, done, total));
                };
                if !ways.is_empty() {
                    // Why it failed is kept in the cluster.
                    let _ = cluster.read(&ways, &mut progress).await;
                }
                details(&client, &requests, &mut cluster, &mut progress).await;
                (at, cluster)
            });
        }
        drop(report);
        let mut parts = vec![(0, 0); count];
        while let Some((at, done, total)) = reports.recv().await {
            parts[at] = (done, total);
            progress(
                parts.iter().map(|part| part.0).sum(),
                parts.iter().map(|part| part.1).sum(),
            );
        }
        let mut out = Vec::with_capacity(count);
        while let Some(cluster) = running.join_next().await {
            out.push(cluster.map_err(|_| VirtualError::Cancelled)?);
        }
        out.sort_by_key(|(at, _)| *at);
        Ok(out.into_iter().map(|(_, cluster)| cluster).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed() -> Vec<Cluster> {
        let resources = json!([
            {"remote": "site-b", "resources": [
                {"type": "pve-node", "id": "remote/site-b/node/pve9", "node": "pve9", "status": "online"},
                {"type": "pve-qemu", "id": "remote/site-b/guest/101", "vmid": 101, "name": "web",
                 "node": "pve9", "status": "running", "template": false, "tags": ["prod", "dmz"]},
                {"type": "pve-lxc", "id": "remote/site-b/guest/200", "vmid": 200, "name": "dns",
                 "node": "pve9", "status": "stopped", "template": false},
                {"type": "pve-qemu", "id": "remote/site-b/guest/900", "vmid": 900, "name": "tmpl",
                 "node": "pve9", "status": "stopped", "template": true},
                {"type": "pve-storage", "id": "remote/site-b/storage/pve9/local", "node": "pve9"}
            ]},
            {"remote": "backup", "resources": [{"type": "pbs-node", "name": "pbs1"}]},
            {"remote": "archive", "error": "timeout"},
            {"remote": "site-a", "error": "no route to host"}
        ]);
        let remotes = json!([
            {"id": "site-a", "type": "pve", "nodes": ["pve1.example"]},
            {"id": "archive", "type": "pbs", "nodes": ["10.0.0.7"]},
            {"id": "site-b", "type": "pve", "nodes": ["hostname=10.0.0.9:443,fingerprint=ab:cd", "10.0.0.10"]}
        ]);
        clusters(resources, &remotes, "pdm:10.0.0.1:8443")
    }

    #[test]
    fn clusters_are_listed_without_backup_servers() {
        let found = listed();
        let names: Vec<_> = found.iter().map(|c| (c.name.as_str(), c.problem)).collect();
        assert_eq!(
            names,
            [
                ("site-a", Some(Problem::NotListed)),
                ("site-b", Some(Problem::NoLogin))
            ]
        );
        let own = &found[1];
        assert_eq!(own.listed_id, "pdm:10.0.0.1:8443/site-b");
        assert_eq!(own.inventory.templates, 1);
        let keys: Vec<_> = own.inventory.items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, ["node/pve9", "qemu/101", "lxc/200"]);
        assert_eq!(own.inventory.items[1].tags, ["prod", "dmz"]);
        assert_eq!(
            own.endpoints,
            [
                Endpoint {
                    host: "10.0.0.9".into(),
                    port: 443,
                    fingerprint: Some("AB:CD".into())
                },
                Endpoint {
                    host: "10.0.0.10".into(),
                    port: 8006,
                    fingerprint: None
                }
            ]
        );
    }

    #[test]
    fn what_the_cluster_says_wins_and_nothing_is_lost() {
        let mut cluster = listed().remove(1);
        cluster.inventory.items[2].addresses = vec!["10.0.0.20".into()];
        cluster.inventory.items[1].no_address = Some(NoAddress::Cluster);
        assert_eq!(cluster.unknown(), 1);
        let mut own = cluster.inventory.clone();
        own.cluster_id = "AA:BB".into();
        // This login does not see the node.
        own.items.remove(0);
        own.items[0].addresses = vec!["10.0.0.11".into()];
        own.items[0].no_address = None;
        own.items[1].addresses.clear();
        cluster.merge(own);
        let brief: Vec<_> = cluster
            .inventory
            .items
            .iter()
            .map(|item| (item.key.as_str(), item.addresses.join(" ")))
            .collect();
        assert_eq!(
            brief,
            [
                ("node/pve9", String::new()),
                ("qemu/101", "10.0.0.11".into()),
                ("lxc/200", "10.0.0.20".into())
            ]
        );
        assert_eq!(cluster.inventory.cluster_id, "AA:BB");
        assert_eq!((cluster.problem, cluster.unknown()), (None, 0));
        let mut other = cluster.inventory.clone();
        assert!(cluster.is_same(&other));
        other
            .items
            .iter_mut()
            .for_each(|item| item.name.push_str("-b"));
        assert!(!cluster.is_same(&other));
    }
}
