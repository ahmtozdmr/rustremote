//! VMware vSphere: hosts and virtual machines of a vCenter or a single ESXi.
//!
//! Uses the vSphere Web Services API (SOAP), which vCenter and ESXi of every
//! version answer. Apart from login and logout, only calls that read are sent.

use std::collections::HashMap;

use reqwest::header::{HeaderMap, CONTENT_TYPE, COOKIE};
use roxmltree::{Document, Node};
use zeroize::Zeroizing;

use crate::common::{guest_icon, rank, Inventory, Item, Kind, NoAddress, Source};
use crate::error::{Result, VirtualError};
use crate::http::{Http, Login, Server, LIST_TIMEOUT};

/// Asked when the server does not say which versions it knows.
const FALLBACK_VERSION: &str = "6.5";
/// Objects in one answer; a server may send fewer.
const PAGE: usize = 500;
/// Pages of the inventory; a server that never ends its list is given up.
const MAX_PAGES: usize = 1000;

/// What is read of each kind of object. A property the login may not read is
/// left out by the server.
const PROPERTIES: &[(&str, &[&str])] = &[
    ("Datacenter", &["name"]),
    (
        "HostSystem",
        &[
            "name",
            "runtime.connectionState",
            "hardware.systemInfo.uuid",
            "config.virtualNicManagerInfo.netConfig",
        ],
    ),
    (
        "VirtualMachine",
        &[
            "name",
            "config.instanceUuid",
            "config.template",
            "config.guestId",
            "config.guestFullName",
            "config.managedBy",
            "guest.guestFamily",
            "guest.ipAddress",
            "guest.net",
            "guest.toolsRunningStatus",
            "runtime.powerState",
            "runtime.host",
        ],
    ),
];

/// Ways through the inventory: `(name, type, property, ways to go on)`. Machines
/// are found through folders, hosts and vApps, as a login may see only one.
const WAYS: &[(&str, &str, &str, &[&str])] = &[
    (
        "folder",
        "Folder",
        "childEntity",
        &["folder", "vms", "hosts", "compute", "vapp"],
    ),
    ("vms", "Datacenter", "vmFolder", &["folder"]),
    ("hosts", "Datacenter", "hostFolder", &["folder"]),
    ("compute", "ComputeResource", "host", &["running"]),
    ("running", "HostSystem", "vm", &[]),
    ("vapp", "VirtualApp", "vm", &[]),
];

fn escape(text: &str) -> Zeroizing<String> {
    // Room for the longest escape, so that no copy of a password is left behind.
    let mut out = Zeroizing::new(String::with_capacity(text.len() * 6));
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// First child element with this name.
fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.tag_name().name() == name)
}

fn children<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(move |n| n.tag_name().name() == name)
}

/// Text of a child element, empty when there is none.
fn text(node: Node<'_, '_>, name: &str) -> String {
    child(node, name)
        .and_then(|n| n.text())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// The error of a SOAP fault.
fn fault(body: &str, status: u16) -> VirtualError {
    let Ok(document) = Document::parse(body) else {
        return VirtualError::WrongServer(status);
    };
    let named = |part: &str| {
        document
            .descendants()
            .any(|n| n.tag_name().name().starts_with(part))
    };
    if named("InvalidLogin") || named("NotAuthenticated") {
        VirtualError::LoginRefused
    } else if named("NoPermission") {
        VirtualError::Denied
    } else {
        VirtualError::WrongServer(status)
    }
}

/// A server and the version of the API to speak with it.
#[derive(Clone)]
struct Soap {
    http: Http,
    action: String,
}

impl Soap {
    /// Send one call; `inner` is the content of the SOAP body.
    async fn call(&self, inner: &str) -> Result<crate::http::Answer> {
        let mut body = Zeroizing::new(String::with_capacity(inner.len() + 400));
        body.push_str(concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/""#,
            r#" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><soapenv:Body>"#
        ));
        body.push_str(inner);
        body.push_str("</soapenv:Body></soapenv:Envelope>");
        let request = self
            .http
            .post("/sdk")
            .timeout(LIST_TIMEOUT)
            .header(CONTENT_TYPE, "text/xml; charset=utf-8")
            .header("SOAPAction", &self.action)
            .body(body.as_bytes().to_vec());
        let answer = self.http.send(request).await?;
        match answer.status {
            200 => Ok(answer),
            401 => Err(VirtualError::LoginRefused),
            403 => Err(VirtualError::Denied),
            status => Err(fault(&String::from_utf8_lossy(&answer.body), status)),
        }
    }
}

/// Newest version of the API in the list a server publishes without a login.
fn newest_version(xml: &str) -> Option<String> {
    let document = Document::parse(xml).ok()?;
    let mut spaces = document
        .descendants()
        .filter(|n| n.tag_name().name() == "namespace");
    let own = spaces.find(|n| text(*n, "name") == "urn:vim25")?;
    let version = text(own, "version");
    let plain = |v: &str| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
    plain(&version).then_some(version)
}

/// What a server says about itself before the login.
#[derive(Debug, PartialEq, Eq)]
struct Service {
    vcenter: bool,
    instance: String,
    root: String,
    collector: String,
    sessions: String,
}

fn parse_service(xml: &str) -> Option<Service> {
    let document = Document::parse(xml).ok()?;
    let content = document
        .descendants()
        .find(|n| n.tag_name().name() == "returnval")?;
    let about = child(content, "about")?;
    let service = Service {
        vcenter: text(about, "apiType") == "VirtualCenter",
        instance: text(about, "instanceUuid"),
        root: text(content, "rootFolder"),
        collector: text(content, "propertyCollector"),
        sessions: text(content, "sessionManager"),
    };
    let known = [&service.root, &service.collector, &service.sessions];
    known.iter().all(|id| !id.is_empty()).then_some(service)
}

/// Ends the session when the work is over or given up; the server keeps only so
/// many of them.
struct Session {
    soap: Soap,
    service: Service,
}

impl Drop for Session {
    fn drop(&mut self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let soap = self.soap.clone();
        let call = format!(
            r#"<Logout xmlns="urn:vim25"><_this type="SessionManager">{}</_this></Logout>"#,
            escape(&self.service.sessions).as_str()
        );
        runtime.spawn(async move {
            // An idle session ends by itself after a while.
            let _ = soap.call(&call).await;
        });
    }
}

impl Session {
    async fn open(server: &Server, login: &Login) -> Result<Self> {
        let http = Http::new(server)?;
        let versions = http.send(http.get("/sdk/vimServiceVersions.xml")).await?;
        let version = newest_version(&String::from_utf8_lossy(&versions.body));
        let mut soap = Soap {
            http,
            action: format!(
                "urn:vim25/{}",
                version.as_deref().unwrap_or(FALLBACK_VERSION)
            ),
        };
        let answer = soap
            .call(concat!(
                r#"<RetrieveServiceContent xmlns="urn:vim25">"#,
                r#"<_this type="ServiceInstance">ServiceInstance</_this></RetrieveServiceContent>"#
            ))
            .await?;
        // Nothing secret goes to a server that is not vSphere.
        let service = parse_service(&String::from_utf8_lossy(&answer.body))
            .ok_or(VirtualError::WrongServer(answer.status))?;
        let call = Zeroizing::new(format!(
            concat!(
                r#"<Login xmlns="urn:vim25"><_this type="SessionManager">{}</_this>"#,
                "<userName>{}</userName><password>{}</password></Login>"
            ),
            escape(&service.sessions).as_str(),
            escape(login.username.trim()).as_str(),
            escape(&login.secret).as_str()
        ));
        let answer = soap.call(&call).await?;
        let cookie = answer.cookie.ok_or(VirtualError::WrongServer(200))?;
        soap.http
            .set_headers(HeaderMap::from_iter([(COOKIE, cookie)]))?;
        Ok(Self { soap, service })
    }

    /// Every object below the root folder with its [`PROPERTIES`].
    async fn objects(&self) -> Result<Vec<Object>> {
        let collector = escape(&self.service.collector);
        let this = format!(
            r#"<_this type="PropertyCollector">{}</_this>"#,
            collector.as_str()
        );
        let mut call = format!(
            r#"<RetrievePropertiesEx xmlns="urn:vim25">{this}{}<options><maxObjects>{PAGE}</maxObjects></options></RetrievePropertiesEx>"#,
            filter(&self.service.root)
        );
        let mut objects = Vec::new();
        for _ in 0..MAX_PAGES {
            let answer = self.soap.call(&call).await?;
            let body = String::from_utf8_lossy(&answer.body);
            let Some(token) = parse_objects(&body, &mut objects)? else {
                return Ok(objects);
            };
            call = format!(
                concat!(
                    r#"<ContinueRetrievePropertiesEx xmlns="urn:vim25">"#,
                    "{}<token>{}</token></ContinueRetrievePropertiesEx>"
                ),
                this,
                escape(&token).as_str()
            );
        }
        Err(VirtualError::WrongServer(200))
    }
}

/// The filter for [`PROPERTIES`], reached over [`WAYS`].
fn filter(root: &str) -> String {
    let mut out = String::from("<specSet>");
    for (kind, paths) in PROPERTIES {
        out.push_str(&format!("<propSet><type>{kind}</type>"));
        for path in *paths {
            out.push_str(&format!("<pathSet>{path}</pathSet>"));
        }
        out.push_str("</propSet>");
    }
    out.push_str(&format!(
        r#"<objectSet><obj type="Folder">{}</obj>"#,
        escape(root).as_str()
    ));
    for (name, kind, path, next) in WAYS {
        out.push_str(&format!(
            concat!(
                r#"<selectSet xsi:type="TraversalSpec"><name>{}</name>"#,
                "<type>{}</type><path>{}</path><skip>false</skip>"
            ),
            name, kind, path
        ));
        for name in *next {
            out.push_str(&format!("<selectSet><name>{name}</name></selectSet>"));
        }
        out.push_str("</selectSet>");
    }
    out.push_str("</objectSet></specSet>");
    out
}

/// A network interface: name of its network, addresses.
type Nic = (String, Vec<String>);

/// An object of the inventory with the properties the server gave.
#[derive(Debug, Default, PartialEq, Eq)]
struct Object {
    kind: String,
    id: String,
    /// Plain values by path.
    values: HashMap<String, String>,
    /// `guest.net` of a machine, or the management interfaces of a host.
    nics: Vec<Nic>,
}

impl Object {
    fn get(&self, path: &str) -> &str {
        self.values.get(path).map_or("", String::as_str)
    }
}

/// `guest.net`: interfaces of a machine as VMware Tools report them.
fn guest_nics(value: Node<'_, '_>) -> Vec<Nic> {
    children(value, "GuestNicInfo")
        .map(|nic| {
            let ips = children(nic, "ipAddress")
                .filter_map(|ip| ip.text())
                .map(|ip| ip.trim().to_owned())
                .collect();
            // Without a virtual card it was made inside, such as by Docker.
            let network = match text(nic, "deviceConfigId").as_str() {
                "-1" => "docker".to_owned(),
                _ => String::new(),
            };
            (network, ips)
        })
        .collect()
}

/// Addresses of the interfaces a host is managed over.
fn management_nics(value: Node<'_, '_>) -> Vec<Nic> {
    let mut out = Vec::new();
    for config in children(value, "VirtualNicManagerNetConfig") {
        if text(config, "nicType") != "management" {
            continue;
        }
        let selected: Vec<&str> = children(config, "selectedVnic")
            .filter_map(|n| n.text())
            .collect();
        for vnic in children(config, "candidateVnic") {
            let key = text(vnic, "key");
            let ip = child(vnic, "spec")
                .and_then(|spec| child(spec, "ip"))
                .map(|ip| text(ip, "ipAddress"));
            if let Some(ip) = ip.filter(|_| selected.contains(&key.as_str())) {
                out.push((String::new(), vec![ip]));
            }
        }
    }
    out
}

/// Add the objects of one page; returns the token of the next one.
fn parse_objects(xml: &str, objects: &mut Vec<Object>) -> Result<Option<String>> {
    let document = Document::parse(xml).map_err(|_| VirtualError::WrongServer(200))?;
    // Nothing at all is an empty answer, not a wrong one.
    let Some(page) = document
        .descendants()
        .find(|n| n.tag_name().name() == "returnval")
    else {
        return Ok(None);
    };
    for entry in children(page, "objects") {
        let Some(obj) = child(entry, "obj") else {
            continue;
        };
        let mut object = Object {
            kind: obj.attribute("type").unwrap_or_default().to_owned(),
            id: obj.text().unwrap_or_default().to_owned(),
            ..Object::default()
        };
        for property in children(entry, "propSet") {
            let Some(value) = child(property, "val") else {
                continue;
            };
            let path = text(property, "name");
            match path.as_str() {
                "guest.net" => object.nics = guest_nics(value),
                "config.virtualNicManagerInfo.netConfig" => object.nics = management_nics(value),
                "config.managedBy" => {
                    object.values.insert(path, text(value, "extensionKey"));
                }
                _ => {
                    let text = value.text().unwrap_or_default().trim().to_owned();
                    object.values.insert(path, text);
                }
            }
        }
        objects.push(object);
    }
    Ok(Some(text(page, "token")).filter(|token| !token.is_empty()))
}

/// vSphere writes these characters of a name as `%2f`, `%5c` and `%25`.
fn plain_name(name: &str) -> String {
    name.replace("%2f", "/")
        .replace("%2F", "/")
        .replace("%5c", "\\")
        .replace("%5C", "\\")
        .replace("%25", "%")
}

fn host_item(object: &Object, asked: Option<&Http>, http: &Http) -> Item {
    let name = plain_name(object.get("name"));
    let nics = object.nics.iter();
    let nics = nics.flat_map(|(net, ips)| ips.iter().map(|ip| (net.clone(), ip.clone())));
    let mut addresses: Vec<String> = asked.map(|http| http.host.clone()).into_iter().collect();
    for address in rank(nics.collect(), http.ip()) {
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    // The name a host was added to vCenter with is an address that works.
    if name.contains(['.', ':']) && !addresses.contains(&name) {
        addresses.push(name.clone());
    }
    let port = http.port;
    Item {
        key: format!("host/{}", object.id),
        kind: Kind::Node,
        node: name.clone(),
        name,
        vmid: None,
        running: object.get("runtime.connectionState") != "disconnected"
            && object.get("runtime.connectionState") != "notResponding",
        windows: false,
        icon: "vmware",
        description: String::new(),
        management: Some(match asked {
            Some(_) if port != Source::Vmware.default_port() => format!(":{port}/ui/"),
            _ => "vmware".to_owned(),
        }),
        no_address: addresses.is_empty().then_some(NoAddress::Unknown),
        addresses,
        tags: Vec::new(),
    }
}

fn guest_item(object: &Object, hosts: &HashMap<&str, &str>, http: &Http) -> Item {
    let running = object.get("runtime.powerState") == "poweredOn";
    let full_name = object.get("config.guestFullName");
    let windows = object.get("guest.guestFamily") == "windowsGuest"
        || object.get("config.guestId").starts_with("win");
    let mut found = vec![(String::new(), object.get("guest.ipAddress").to_owned())];
    let own = object.nics.iter();
    found.extend(own.flat_map(|(net, ips)| ips.iter().map(|ip| (net.clone(), ip.clone()))));
    // The one VMware picks may be that of a bridge inside the machine.
    let inside = |ip: &String| {
        let mut nics = object.nics.iter();
        nics.any(|(net, ips)| !net.is_empty() && ips.contains(ip))
    };
    if inside(&found[0].1) {
        found.remove(0);
    }
    let addresses = rank(found, http.ip());
    let why = match (running, object.get("guest.toolsRunningStatus")) {
        (false, _) => NoAddress::Stopped,
        (true, "guestToolsRunning") => NoAddress::Unknown,
        (true, _) => NoAddress::NoAgent,
    };
    let uuid = object.get("config.instanceUuid");
    Item {
        // Stays the same when the machine moves or vCenter is rebuilt.
        key: format!("vm/{}", if uuid.is_empty() { &object.id } else { uuid }),
        kind: Kind::Vm,
        name: plain_name(object.get("name")),
        node: plain_name(hosts.get(object.get("runtime.host")).unwrap_or(&"")),
        vmid: None,
        running,
        windows,
        icon: guest_icon(windows, full_name),
        description: String::new(),
        management: None,
        no_address: addresses.is_empty().then_some(why),
        addresses,
        tags: Vec::new(),
    }
}

fn inventory(service: &Service, http: &Http, mut objects: Vec<Object>) -> Inventory {
    // An object reached over two ways may be listed twice.
    objects.sort_by(|a, b| (&a.kind, &a.id).cmp(&(&b.kind, &b.id)));
    objects.dedup_by(|a, b| a.kind == b.kind && a.id == b.id);
    let of = |kind: &'static str| objects.iter().filter(move |o| o.kind == kind);
    let hosts: HashMap<&str, &str> = of("HostSystem")
        .map(|host| (host.id.as_str(), host.get("name")))
        .collect();
    let mut items: Vec<Item> = of("HostSystem")
        .map(|host| host_item(host, (!service.vcenter).then_some(http), http))
        .collect();
    let mut templates = 0;
    for machine in of("VirtualMachine") {
        if machine.get("config.template") == "true" {
            templates += 1;
        } else if machine.get("config.managedBy") != "com.vmware.vim.eam" {
            // The others are helpers vSphere runs for itself (vCLS).
            items.push(guest_item(machine, &hosts, http));
        }
    }
    items.retain(|item| !item.name.is_empty());
    items.sort_by(|a, b| a.order().cmp(&b.order()));

    let datacenters: Vec<&Object> = of("Datacenter").collect();
    let first_host = of("HostSystem").next();
    let name = match (service.vcenter, datacenters.as_slice()) {
        (true, [only]) => plain_name(only.get("name")),
        (true, _) => String::new(),
        (false, _) => first_host.map_or_else(String::new, |h| plain_name(h.get("name"))),
    };
    let name = if name.is_empty() {
        http.host.clone()
    } else {
        name
    };
    for item in &mut items {
        let what = if item.kind == Kind::Node {
            "ESXi"
        } else {
            "VM"
        };
        item.description = format!("VMware {what} ({name})");
    }
    let id = match service.vcenter {
        true => service.instance.as_str(),
        // A single host has no id of its own but that of its hardware.
        false => first_host.map_or("", |host| host.get("hardware.systemInfo.uuid")),
    };
    Inventory {
        cluster_id: match id {
            "" => format!("vmware:{}:{}", http.host, http.port),
            id => format!("vmware:{id}"),
        },
        name,
        items,
        templates,
    }
}

/// Read the inventory in one session.
pub(crate) async fn read(server: &Server, login: &Login) -> Result<Inventory> {
    let session = Session::open(server, login).await?;
    let objects = session.objects().await?;
    Ok(inventory(&session.service, &session.soap.http, objects))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http() -> Http {
        Http::new(&Server {
            host: "10.0.0.1".into(),
            port: 443,
            trusted: None,
        })
        .unwrap()
    }

    fn page(objects: &str) -> String {
        format!(
            r#"<e:Envelope xmlns:e="http://schemas.xmlsoap.org/soap/envelope/" ><e:Body>
            <RetrievePropertiesExResponse xmlns="urn:vim25"><returnval>{objects}</returnval></RetrievePropertiesExResponse></e:Body></e:Envelope>"#
        )
    }

    fn object(kind: &str, id: &str, properties: &[(&str, &str)]) -> String {
        let properties: String = properties
            .iter()
            .map(|(name, val)| format!("<propSet><name>{name}</name><val>{val}</val></propSet>"))
            .collect();
        format!(r#"<objects><obj type="{kind}">{id}</obj>{properties}</objects>"#)
    }

    fn vcenter() -> Service {
        Service {
            vcenter: true,
            instance: "i-1".into(),
            root: "group-d1".into(),
            collector: "pc".into(),
            sessions: "sm".into(),
        }
    }

    #[test]
    fn an_inventory_is_read() {
        let nic = |id: &str, ips: &str| {
            format!("<GuestNicInfo><network>LAN</network>{ips}<deviceConfigId>{id}</deviceConfigId></GuestNicInfo>")
        };
        let net = nic(
            "4000",
            "<ipAddress>10.0.0.21</ipAddress><ipAddress>fe80::1</ipAddress>",
        ) + &nic("-1", "<ipAddress>172.17.0.1</ipAddress>");
        let vnic = |key: &str, ip: &str| {
            format!("<candidateVnic><device>x</device><key>{key}</key><spec><ip><ipAddress>{ip}</ipAddress></ip></spec></candidateVnic>")
        };
        let management = format!(
            "<VirtualNicManagerNetConfig><nicType>vmotion</nicType>{}<selectedVnic>v</selectedVnic></VirtualNicManagerNetConfig><VirtualNicManagerNetConfig><nicType>management</nicType>{}{}<selectedVnic>a</selectedVnic></VirtualNicManagerNetConfig>",
            vnic("v", "192.168.9.9"), vnic("a", "10.0.0.5"), vnic("b", "192.168.1.5"),
        );
        let machine = |id: &str, more: &[(&str, &str)]| {
            let uuid = format!("u-{id}");
            let mut all = vec![
                ("config.instanceUuid", uuid.as_str()),
                ("runtime.host", "host-9"),
            ];
            all.extend(more);
            object("VirtualMachine", id, &all)
        };
        let xml = page(
            &[
                object("Datacenter", "dc-1", &[("name", "Ankara%2fDC")]),
                object(
                    "HostSystem",
                    "host-9",
                    &[
                        ("name", "esx1.example"),
                        ("runtime.connectionState", "connected"),
                        ("config.virtualNicManagerInfo.netConfig", &management),
                    ],
                ),
                machine(
                    "vm-1",
                    &[
                        ("name", "web&amp;1"),
                        ("runtime.powerState", "poweredOn"),
                        ("guest.ipAddress", "172.17.0.1"),
                        ("guest.net", &net),
                        ("config.guestFullName", "Ubuntu Linux (64-bit)"),
                    ],
                ),
                machine(
                    "vm-2",
                    &[
                        ("name", "dc"),
                        ("runtime.powerState", "poweredOn"),
                        ("config.guestId", "windows2019srv_64Guest"),
                        ("guest.toolsRunningStatus", "guestToolsNotRunning"),
                    ],
                ),
                machine(
                    "vm-3",
                    &[("name", "off"), ("runtime.powerState", "poweredOff")],
                ),
                machine("vm-4", &[("name", "golden"), ("config.template", "true")]),
                machine(
                    "vm-5",
                    &[
                        ("name", "vCLS"),
                        (
                            "config.managedBy",
                            "<extensionKey>com.vmware.vim.eam</extensionKey>",
                        ),
                    ],
                ),
                machine(
                    "vm-3",
                    &[("name", "off"), ("runtime.powerState", "poweredOff")],
                ),
            ]
            .concat(),
        );
        let mut objects = Vec::new();
        assert_eq!(parse_objects(&xml, &mut objects), Ok(None));
        let found = inventory(&vcenter(), &http(), objects);
        assert_eq!(
            (
                found.cluster_id.as_str(),
                found.name.as_str(),
                found.templates
            ),
            ("vmware:i-1", "Ankara/DC", 1)
        );
        let names: Vec<_> = found.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["esx1.example", "dc", "off", "web&1"]);
        let [host, dc, off, web] = found.items.as_slice() else {
            panic!("{names:?}");
        };
        assert_eq!(host.addresses, ["10.0.0.5", "esx1.example"]);
        assert_eq!(host.management.as_deref(), Some("vmware"));
        assert_eq!(web.addresses, ["10.0.0.21"]);
        assert_eq!(
            (web.icon, web.node.as_str(), web.key.as_str()),
            ("ubuntu", "esx1.example", "vm/u-vm-1")
        );
        assert_eq!(
            (dc.windows, dc.no_address),
            (true, Some(NoAddress::NoAgent))
        );
        assert_eq!(
            (off.running, off.no_address),
            (false, Some(NoAddress::Stopped))
        );
    }

    #[test]
    fn pages_go_on_and_faults_are_told_apart() {
        let mut objects = Vec::new();
        let first = page(&(String::from("<token>7</token>") + &object("Datacenter", "d", &[])));
        assert_eq!(parse_objects(&first, &mut objects), Ok(Some("7".into())));
        assert_eq!(objects.len(), 1);
        assert!(parse_objects("<html>", &mut objects).is_err());
        let sent = |name: &str| fault(&format!("<a><detail><{name}/></detail></a>"), 500);
        assert_eq!(sent("InvalidLoginFault"), VirtualError::LoginRefused);
        assert_eq!(sent("NoPermissionFault"), VirtualError::Denied);
        assert_eq!(sent("Other"), VirtualError::WrongServer(500));
        assert_eq!(fault("no xml", 502), VirtualError::WrongServer(502));
    }

    #[test]
    fn the_newest_version_is_spoken() {
        let list = "<namespaces><namespace><name>urn:other</name><version>9</version></namespace><namespace><name>urn:vim25</name><version>8.0.3.0</version><priorVersions><version>7.0</version></priorVersions></namespace></namespaces>";
        assert_eq!(newest_version(list).as_deref(), Some("8.0.3.0"));
        assert_eq!(newest_version("<html></html>"), None);
        assert_eq!(newest_version(&list.replace("8.0.3.0", "8\r\nX: y")), None);
    }

    #[test]
    fn passwords_are_escaped() {
        assert_eq!(escape(r#"a<b&"c>"#).as_str(), "a&lt;b&amp;&quot;c&gt;");
        assert_eq!(plain_name("a%2fb%25"), "a/b%");
    }
}
