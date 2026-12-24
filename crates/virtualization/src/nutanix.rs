//! Nutanix: servers, controller VMs and virtual machines.
//!
//! Three interfaces are in use, and which one a server has depends on what it is
//! and on its version: Prism Central has the v4 API since 2024.3 and v3 before,
//! Prism Element (a single cluster) has v2. The newest is tried first. Only
//! requests that read are sent; the lists of v3 are `POST` requests by design.

use std::collections::HashMap;

use reqwest::header::CONTENT_TYPE;
use rustremote_core::device_passwords::Address;
use serde_json::{json, Value};

use crate::common::{guest_icon, rank, text, Inventory, Item, Kind, NoAddress, Source};
use crate::error::{Result, VirtualError};
use crate::http::{Http, Login, Server, LIST_TIMEOUT};

const V2: &str = "/PrismGateway/services/rest/v2.0";
const V3: &str = "/api/nutanix/v3";
/// Largest page of v4.
const V4_PAGE: usize = 100;
const V3_PAGE: usize = 500;
/// A server that never ends its list is given up.
const MAX_PAGES: usize = 1000;

struct Prism<'a> {
    http: Http,
    login: &'a Login,
}

impl Prism<'_> {
    async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value> {
        let user = self.login.username.trim();
        let request = request
            .basic_auth(user, Some(self.login.secret.as_str()))
            .timeout(LIST_TIMEOUT);
        self.http.json(request).await
    }

    /// Every entry of a v4 list.
    async fn v4(&self, path: &str) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        for page in 0..MAX_PAGES {
            let path = format!("/api/{path}?$page={page}&$limit={V4_PAGE}");
            let mut answer = self.json(self.http.get(&path)).await?;
            let total = answer["metadata"]["totalAvailableResults"].as_u64();
            let entries = match answer["data"].take() {
                Value::Array(entries) => entries,
                // An empty list comes without data.
                Value::Null if answer["metadata"].is_object() => Vec::new(),
                _ => return Err(VirtualError::WrongServer(200)),
            };
            let last = entries.len() < V4_PAGE;
            all.extend(entries);
            if last || total.is_some_and(|total| all.len() as u64 >= total) {
                return Ok(all);
            }
        }
        Err(VirtualError::WrongServer(200))
    }

    /// Every entry of a v3 list.
    async fn v3(&self, kind: &str) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        for _ in 0..MAX_PAGES {
            let body = json!({"kind": kind, "length": V3_PAGE, "offset": all.len()});
            let request = self
                .http
                .post(&format!("{V3}/{kind}s/list"))
                .header(CONTENT_TYPE, "application/json")
                .body(body.to_string());
            let entries = entities(self.json(request).await?)?;
            let last = entries.len() < V3_PAGE;
            all.extend(entries);
            if last {
                return Ok(all);
            }
        }
        Err(VirtualError::WrongServer(200))
    }

    async fn v2(&self, path: &str) -> Result<Vec<Value>> {
        entities(self.json(self.http.get(&format!("{V2}{path}"))).await?)
    }
}

fn entities(mut answer: Value) -> Result<Vec<Value>> {
    match answer["entities"].take() {
        Value::Array(entries) => Ok(entries),
        _ => Err(VirtualError::WrongServer(200)),
    }
}

/// Every text in `value` that is stored under one of `keys`, at any depth.
fn collect(value: &Value, keys: &[&str], out: &mut Vec<(String, String)>) {
    match value {
        Value::Array(list) => list.iter().for_each(|entry| collect(entry, keys, out)),
        Value::Object(map) => {
            for (key, entry) in map {
                match entry {
                    Value::String(text) if keys.contains(&key.as_str()) => {
                        out.push((String::new(), text.clone()));
                    }
                    Value::Array(list) if keys.contains(&key.as_str()) => out.extend(
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(|text| (String::new(), text.to_owned())),
                    ),
                    entry => collect(entry, keys, out),
                }
            }
        }
        _ => {}
    }
}

/// An address of v4: `{"ipv4": {"value": …}}`.
fn v4_address(value: &Value) -> String {
    let ip = |kind: &str| text(&value[kind], "value");
    match ip("ipv4") {
        found if found.is_empty() => ip("ipv6"),
        found => found,
    }
}

/// A machine as every version tells it.
struct Guest {
    id: String,
    name: String,
    on: bool,
    /// Name of its server.
    host: String,
    /// Its system, often unknown.
    os: String,
    found: Vec<(String, String)>,
}

/// A server with its controller VM.
struct Host {
    id: String,
    name: String,
    cluster: String,
    address: String,
    controller: String,
}

struct Found {
    /// Id and name of Prism Central or of the cluster.
    id: String,
    name: String,
    hosts: Vec<Host>,
    guests: Vec<Guest>,
}

/// Nutanix rarely knows the system of a machine; then its name decides.
fn is_windows(os: &str, name: &str) -> bool {
    let by_name = || {
        let name = name.to_lowercase();
        let mut words = name.split(|c: char| !c.is_ascii_alphabetic());
        words.any(|word| matches!(word, "win" | "windows" | "w2k"))
    };
    match os.is_empty() {
        true => by_name(),
        false => os.to_lowercase().contains("windows"),
    }
}

fn v4_guest(entry: &Value, hosts: &HashMap<String, String>) -> Guest {
    let mut found = Vec::new();
    for nic in entry["nics"].as_array().into_iter().flatten() {
        // The second name is that of newer versions.
        for info in ["networkInfo", "nicNetworkInfo"] {
            collect(&nic[info], &["value"], &mut found);
        }
    }
    let tools = &entry["guestTools"];
    let os = [
        text(tools, "guestOsVersion"),
        text(&tools["guestInfo"], "guestOsFullName"),
        text(entry, "guestOsName"),
    ];
    Guest {
        id: text(entry, "extId"),
        name: text(entry, "name"),
        on: text(entry, "powerState") == "ON",
        host: hosts
            .get(&text(&entry["host"], "extId"))
            .cloned()
            .unwrap_or_default(),
        os: os.into_iter().find(|os| !os.is_empty()).unwrap_or_default(),
        found,
    }
}

fn v4_host(entry: &Value) -> Host {
    Host {
        id: text(entry, "extId"),
        name: text(entry, "hostName"),
        cluster: text(&entry["cluster"], "name"),
        address: v4_address(&entry["hypervisor"]["externalAddress"]),
        controller: v4_address(&entry["controllerVm"]["externalAddress"]),
    }
}

fn v3_guest(entry: &Value) -> Guest {
    let status = &entry["status"];
    let resources = &status["resources"];
    let mut found = Vec::new();
    for nic in resources["nic_list"].as_array().into_iter().flatten() {
        collect(&nic["ip_endpoint_list"], &["ip"], &mut found);
    }
    Guest {
        id: text(&entry["metadata"], "uuid"),
        name: text(status, "name"),
        on: text(resources, "power_state") == "ON",
        host: text(&resources["host_reference"], "name"),
        os: text(
            &resources["guest_tools"]["nutanix_guest_tools"],
            "guest_os_version",
        ),
        found,
    }
}

fn v3_host(entry: &Value) -> Host {
    let status = &entry["status"];
    let resources = &status["resources"];
    Host {
        id: text(&entry["metadata"], "uuid"),
        name: text(status, "name"),
        cluster: text(&status["cluster_reference"], "name"),
        address: text(&resources["hypervisor"], "ip"),
        controller: text(&resources["controller_vm"], "ip"),
    }
}

fn v2_guest(entry: &Value, hosts: &HashMap<String, String>) -> Guest {
    let mut found = Vec::new();
    let keys = ["ip_address", "ip_addresses", "requested_ip_address"];
    collect(&entry["vm_nics"], &keys, &mut found);
    Guest {
        id: text(entry, "uuid"),
        name: text(entry, "name"),
        on: text(entry, "power_state").eq_ignore_ascii_case("on"),
        host: hosts
            .get(&text(entry, "host_uuid"))
            .cloned()
            .unwrap_or_default(),
        os: String::new(),
        found,
    }
}

fn v2_host(entry: &Value) -> Host {
    Host {
        id: text(entry, "uuid"),
        name: text(entry, "name"),
        cluster: String::new(),
        address: text(entry, "hypervisor_address"),
        controller: text(entry, "service_vmexternal_ip"),
    }
}

fn names(hosts: &[Host]) -> HashMap<String, String> {
    let pairs = hosts.iter().map(|h| (h.id.clone(), h.name.clone()));
    pairs.collect()
}

/// Id and name of the entry that is Prism Central itself.
fn central(clusters: &[Value], is_central: impl Fn(&Value) -> bool) -> Option<&Value> {
    clusters.iter().find(|cluster| is_central(cluster))
}

async fn from_v4(prism: &Prism<'_>, vms: Vec<Value>) -> Found {
    // A login for some machines only may lack the right for the rest.
    let hosts = prism.v4("clustermgmt/v4.0/config/hosts").await;
    let hosts: Vec<Host> = hosts.unwrap_or_default().iter().map(v4_host).collect();
    let clusters = prism.v4("clustermgmt/v4.0/config/clusters").await;
    let clusters = clusters.unwrap_or_default();
    // Clusters that run ESXi have their machines in a list of their own.
    let others = prism.v4("vmm/v4.0/esxi/config/vms").await;
    let vms = vms.into_iter().chain(others.unwrap_or_default());
    let known = names(&hosts);
    let own = central(&clusters, |cluster| {
        let kinds = cluster["config"]["clusterFunction"].as_array();
        kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == "PRISM_CENTRAL"))
    });
    Found {
        id: own.map(|own| text(own, "extId")).unwrap_or_default(),
        name: own.map(|own| text(own, "name")).unwrap_or_default(),
        guests: vms.map(|entry| v4_guest(&entry, &known)).collect(),
        hosts,
    }
}

async fn from_v3(prism: &Prism<'_>, vms: Vec<Value>) -> Found {
    let hosts = prism.v3("host").await.unwrap_or_default();
    let clusters = prism.v3("cluster").await.unwrap_or_default();
    let own = central(&clusters, |cluster| {
        let services = cluster["status"]["resources"]["config"]["service_list"].as_array();
        services.is_some_and(|list| list.iter().any(|service| service == "PRISM_CENTRAL"))
    });
    Found {
        id: own
            .map(|own| text(&own["metadata"], "uuid"))
            .unwrap_or_default(),
        name: own
            .map(|own| text(&own["status"], "name"))
            .unwrap_or_default(),
        hosts: hosts.iter().map(v3_host).collect(),
        guests: vms.iter().map(v3_guest).collect(),
    }
}

async fn from_v2(prism: &Prism<'_>, vms: Vec<Value>) -> Found {
    let hosts = prism.v2("/hosts/").await.unwrap_or_default();
    let hosts: Vec<Host> = hosts.iter().map(v2_host).collect();
    let cluster = prism.json(prism.http.get(&format!("{V2}/cluster/"))).await;
    let cluster = cluster.unwrap_or_default();
    let known = names(&hosts);
    Found {
        id: text(&cluster, "uuid"),
        name: text(&cluster, "name"),
        guests: vms.iter().map(|entry| v2_guest(entry, &known)).collect(),
        hosts,
    }
}

fn inventory(http: &Http, found: Found) -> Inventory {
    // Prism Central is called "Unnamed" until somebody gives it a name.
    let name = match found.name.as_str() {
        "" | "Unnamed" => http.host.clone(),
        name => name.to_owned(),
    };
    let address = |text: &str| -> Vec<String> {
        let parsed = Address::parse(text).map(|address| address.to_string());
        parsed.into_iter().collect()
    };
    let prism = match http.port == Source::Nutanix.default_port() {
        true => "prism".to_owned(),
        false => format!(":{}/console/", http.port),
    };
    let mut items = Vec::new();
    for host in &found.hosts {
        let place = if host.cluster.is_empty() {
            &name
        } else {
            &host.cluster
        };
        let label = if host.name.is_empty() {
            &host.address
        } else {
            &host.name
        };
        let parts = [
            (Kind::Node, "host", label.clone(), &host.address, "host"),
            (
                Kind::Controller,
                "cvm",
                format!("{label} CVM"),
                &host.controller,
                "CVM",
            ),
        ];
        for (kind, prefix, name, ip, what) in parts {
            let addresses = address(ip);
            // Something without an address or a name is no server yet.
            if addresses.is_empty() || host.id.is_empty() {
                continue;
            }
            items.push(Item {
                key: format!("{prefix}/{}", host.id),
                kind,
                name,
                node: place.clone(),
                vmid: None,
                running: true,
                windows: false,
                icon: "nutanix",
                description: format!("Nutanix {what} ({place})"),
                // Prism runs in the controller VMs, not on the servers.
                management: (kind == Kind::Controller).then(|| prism.clone()),
                addresses,
                no_address: None,
                tags: Vec::new(),
            });
        }
    }
    for guest in found.guests {
        if guest.id.is_empty() || guest.name.is_empty() {
            continue;
        }
        let windows = is_windows(&guest.os, &guest.name);
        let addresses = rank(guest.found, http.ip());
        let why = match guest.on {
            true => NoAddress::Unknown,
            false => NoAddress::Stopped,
        };
        items.push(Item {
            key: format!("vm/{}", guest.id),
            kind: Kind::Vm,
            name: guest.name,
            node: guest.host,
            vmid: None,
            running: guest.on,
            windows,
            icon: guest_icon(windows, &guest.os),
            description: format!("Nutanix VM ({name})"),
            management: None,
            no_address: addresses.is_empty().then_some(why),
            addresses,
            tags: Vec::new(),
        });
    }
    items.sort_by(|a, b| a.order().cmp(&b.order()));
    items.dedup_by(|a, b| a.key == b.key);
    Inventory {
        cluster_id: match found.id.as_str() {
            "" => format!("nutanix:{}:{}", http.host, http.port),
            id => format!("nutanix:{id}"),
        },
        name,
        items,
        templates: 0,
    }
}

/// Read the inventory with the newest interface the server has.
///
/// A refused login ends the search at once: more tries with a wrong password
/// could lock the account.
pub(crate) async fn read(server: &Server, login: &Login) -> Result<Inventory> {
    let prism = Prism {
        http: Http::new(server)?,
        login,
    };
    let missing = |err: &VirtualError| matches!(err, VirtualError::WrongServer(_));
    let found = match prism.v4("vmm/v4.0/ahv/config/vms").await {
        Ok(vms) => from_v4(&prism, vms).await,
        Err(err) if !missing(&err) => return Err(err),
        Err(_) => {
            let vms = "/vms/?include_vm_nic_config=true&include_vm_disk_config=false";
            match prism.v2(vms).await {
                Ok(vms) if !vms.is_empty() => from_v2(&prism, vms).await,
                Err(err) if !missing(&err) => return Err(err),
                // An older Prism Central, or a cluster without machines.
                v2 => match (prism.v3("vm").await, v2) {
                    (Ok(vms), Err(_)) => from_v3(&prism, vms).await,
                    (Ok(vms), Ok(_)) if !vms.is_empty() => from_v3(&prism, vms).await,
                    (_, Ok(none)) => from_v2(&prism, none).await,
                    (Err(err), Err(_)) => return Err(err),
                },
            }
        }
    };
    Ok(inventory(&prism.http, found))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http() -> Http {
        Http::new(&Server {
            host: "10.0.0.1".into(),
            port: 9440,
            trusted: None,
        })
        .unwrap()
    }

    fn brief(item: &Item) -> (&str, &str, &[String]) {
        (&item.key, &item.name, &item.addresses)
    }

    #[test]
    fn machines_of_every_version() {
        let hosts = HashMap::from([("h1".to_owned(), "ahv-1".to_owned())]);
        let ip = |ip: &str| json!({"value": ip, "prefixLength": 32});
        let v4 = v4_guest(
            &json!({"extId": "u1", "name": "web", "powerState": "ON", "host": {"extId": "h1"}, "nics": [
                {"networkInfo": {"subnet": {"extId": "s"}, "ipv4Info": {"learnedIpAddresses": [ip("10.0.0.9")]}}},
                {"nicNetworkInfo": {"ipv4Config": {"ipAddress": ip("10.0.1.9")}}}
            ], "guestTools": {"guestOsVersion": "linux:64:Ubuntu-22.04"}}),
            &hosts,
        );
        let v3 = v3_guest(
            &json!({"metadata": {"uuid": "u1"}, "status": {"name": "web", "resources": {
                "power_state": "ON", "host_reference": {"name": "ahv-1"},
                "nic_list": [{"ip_endpoint_list": [{"ip": "10.0.0.9", "type": "LEARNED"}, {"ip": "10.0.1.9"}]}],
                "guest_tools": {"nutanix_guest_tools": {"guest_os_version": "linux:64:Ubuntu-22.04"}}
            }}}),
        );
        let v2 = v2_guest(
            &json!({"uuid": "u1", "name": "web", "power_state": "on", "host_uuid": "h1", "vm_nics": [
                {"ip_address": "10.0.0.9", "mac_address": "50:6b:8d:00:00:01"}, {"ip_addresses": ["10.0.1.9"]}
            ]}),
            &hosts,
        );
        for guest in [&v4, &v3, &v2] {
            let ips: Vec<_> = guest.found.iter().map(|(_, ip)| ip.as_str()).collect();
            assert_eq!(ips, ["10.0.0.9", "10.0.1.9"]);
            assert_eq!((guest.id.as_str(), guest.name.as_str()), ("u1", "web"));
            assert_eq!((guest.on, guest.host.as_str()), (true, "ahv-1"));
        }
        assert_eq!(v4.os, v3.os);
    }

    #[test]
    fn servers_and_controllers_are_listed() {
        let hosts = vec![
            v4_host(
                &json!({"extId": "h1", "hostName": "ahv-1", "cluster": {"name": "site-a"},
                "hypervisor": {"externalAddress": {"ipv4": {"value": "10.0.0.31"}}},
                "controllerVm": {"externalAddress": {"ipv4": {"value": "10.0.0.41"}}}}),
            ),
            // Prism Central lists itself without a hypervisor.
            v4_host(&json!({"extId": "pc", "hostName": "pc", "controllerVm": {}})),
        ];
        let off = v2_guest(
            &json!({"uuid": "u2", "name": "WIN-DC01", "power_state": "off", "vm_nics": []}),
            &HashMap::new(),
        );
        let found = Found {
            id: "c-1".into(),
            name: "Unnamed".into(),
            hosts,
            guests: vec![off],
        };
        let found = inventory(&http(), found);
        assert_eq!(
            (found.cluster_id.as_str(), found.name.as_str()),
            ("nutanix:c-1", "10.0.0.1")
        );
        let all: Vec<_> = found.items.iter().map(brief).collect();
        assert_eq!(
            all,
            [
                ("host/h1", "ahv-1", ["10.0.0.31".to_owned()].as_slice()),
                ("cvm/h1", "ahv-1 CVM", ["10.0.0.41".to_owned()].as_slice()),
                ("vm/u2", "WIN-DC01", [].as_slice()),
            ]
        );
        assert_eq!(found.items[1].management.as_deref(), Some("prism"));
        assert_eq!(found.items[0].description, "Nutanix host (site-a)");
        assert_eq!(
            (found.items[2].windows, found.items[2].no_address),
            (true, Some(NoAddress::Stopped))
        );
    }

    #[test]
    fn windows_is_guessed_from_the_name_only_without_a_system() {
        assert!(is_windows("", "win-sql01") && is_windows("windows:64:Windows Server", "x"));
        assert!(!is_windows("", "darwin") && !is_windows("linux:64:Ubuntu", "win-sql01"));
    }
}
