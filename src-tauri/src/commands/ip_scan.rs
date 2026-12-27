//! IP scan: the hosts of one subnet that answer, and adding the picked ones to
//! the tree.

use std::net::Ipv4Addr;

use rustremote_core::inherit::Inheritable;
use rustremote_core::ports::parse_ports;
use rustremote_core::subnet::Subnet;
use rustremote_core::{Connection, ConnectionTree, NodeId, Settings};
use rustremote_importer::PortTarget;
use rustremote_proto_ssh::scan::{can_ping, longest, questions, scan, News};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::State;

use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Longest name of a host taken over.
const MAX_NAME: usize = 200;

/// What a scan would do, for the window before it starts. Sends nothing.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ScanPlan {
    first: Ipv4Addr,
    last: Ipv4Addr,
    count: usize,
    /// Addresses of the internet.
    public: bool,
    /// Longest time it takes.
    seconds: u64,
    /// Without it, hosts that answer only to a ping stay unseen.
    can_ping: bool,
}

/// Check what was typed: one subnet and a list of ports.
#[tauri::command]
pub fn scan_plan(range: String, ports: String) -> AppResult<ScanPlan> {
    let subnet = Subnet::parse(&range)?;
    let ports = parse_ports(&ports)?;
    let all = subnet.addresses();
    Ok(ScanPlan {
        first: all[0],
        last: all[all.len() - 1],
        count: all.len(),
        public: subnet.is_public(),
        seconds: longest(questions(all.len(), ports.len())).as_secs(),
        can_ping: can_ping(),
    })
}

/// An open port and what it stands for, when that is sure.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct OpenPort {
    port: u16,
    target: Option<PortTarget>,
}

/// News of a scan for the UI.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScanNews {
    /// Part of the questions that is done.
    Progress { percent: usize },
    /// Everything known about an address that answers.
    Host {
        address: Ipv4Addr,
        open: Vec<OpenPort>,
    },
    /// The name of such an address.
    Name { address: Ipv4Addr, name: String },
}

/// Scan one subnet; `false` when it was stopped. The hosts found so far have
/// been told by then.
#[tauri::command]
pub async fn ip_scan(
    range: String,
    ports: String,
    transfer_id: String,
    on_news: Channel<ScanNews>,
    state: State<'_, AppState>,
) -> AppResult<bool> {
    // The limit counts here, whatever the window shows.
    let subnet = Subnet::parse(&range)?;
    let ports = parse_ports(&ports)?;
    let running = state.start_transfer(transfer_id);
    let total = questions(subnet.addresses().len(), ports.len());
    let mut shown = 0;
    let send = |news| {
        let news = match news {
            News::Asked(done) => {
                let percent = done * 100 / total;
                if percent == shown {
                    return true;
                }
                shown = percent;
                ScanNews::Progress { percent }
            }
            News::Host { address, open } => ScanNews::Host {
                address,
                open: open
                    .into_iter()
                    .map(|port| OpenPort {
                        port,
                        target: PortTarget::of_port(port),
                    })
                    .collect(),
            },
            News::Name(address, name) => ScanNews::Name { address, name },
        };
        // Ends by itself when the window is gone.
        on_news.send(news).is_ok()
    };
    tokio::select! {
        biased;
        () = running.cancel.cancelled() => Ok(false),
        () = scan(subnet.addresses(), &ports, send) => Ok(true),
    }
}

/// A picked host.
#[derive(Debug, Clone, Deserialize)]
pub struct NewHost {
    address: Ipv4Addr,
    name: String,
    target: PortTarget,
    /// `None` = the usual port of the target.
    port: Option<u16>,
}

/// Where the new hosts go.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanFolder {
    /// An existing folder.
    Folder(NodeId),
    /// A new folder at the top of the tree.
    New(String),
}

/// Result of [`scan_add`].
#[derive(Debug, Serialize)]
pub struct Added {
    tree: TreeDto,
    added: usize,
    /// The folder they are in.
    folder: NodeId,
}

fn add_hosts(
    tree: &mut ConnectionTree,
    folder: &ScanFolder,
    hosts: &[NewHost],
) -> AppResult<NodeId> {
    let folder = match folder {
        ScanFolder::Folder(id) if tree.get(*id).is_some_and(|node| node.is_folder()) => *id,
        ScanFolder::New(name) if !name.trim().is_empty() => tree.add_folder(None, name.trim())?,
        _ => return Err(AppError::ScanFolder),
    };
    for host in hosts {
        let address = host.address.to_string();
        let name: String = host.name.trim().chars().take(MAX_NAME).collect();
        let protocol = host.target.protocol();
        let settings = Settings {
            protocol: Inheritable::Value(protocol),
            ..Settings::default()
        };
        let connection = Connection {
            host: host.target.host(&address, host.port),
            port: host
                .port
                .filter(|port| *port > 0 && *port != protocol.default_port()),
            description: None,
            settings,
        };
        let name = if name.is_empty() { address } else { name };
        tree.add_connection(Some(folder), name, connection)?;
    }
    Ok(folder)
}

/// Add the picked hosts to a folder.
#[tauri::command]
pub async fn scan_add(
    folder: ScanFolder,
    hosts: Vec<NewHost>,
    state: State<'_, AppState>,
) -> AppResult<Added> {
    if hosts.is_empty() {
        return Err(AppError::Invalid("no host was picked".into()));
    }
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let folder = add_hosts(&mut tree, &folder, &hosts)?;
        vault.save_tree(&tree)?;
        Ok(Added {
            tree: TreeDto::from_tree(&tree),
            added: hosts.len(),
            folder,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{NodeKind, Protocol};

    #[test]
    fn a_large_network_is_refused_before_anything_is_sent() {
        let plan = |range: &str| scan_plan(range.into(), "22, 443".into());
        let one = plan("192.168.1.x").unwrap();
        assert_eq!((one.count, one.public), (254, false));
        assert_eq!(one.last.to_string(), "192.168.1.254");
        assert!((10..60).contains(&one.seconds), "{}", one.seconds);
        for range in ["10.0.0.0/8", "192.168.0.0/16", "192.168.x.x"] {
            let err = plan(range).unwrap_err();
            assert_eq!(
                serde_json::to_value(err).unwrap()["code"],
                "scan_too_large",
                "{range}"
            );
        }
    }

    #[test]
    fn picked_hosts_become_connections() {
        let mut tree = ConnectionTree::new();
        let host = |last, name: &str, target, port| NewHost {
            address: Ipv4Addr::new(10, 0, 5, last),
            name: name.into(),
            target,
            port,
        };
        let hosts = [
            host(1, " srv1 ", PortTarget::Ssh, Some(22)),
            host(2, "", PortTarget::Rdp, None),
            host(3, "pve", PortTarget::Https, Some(8006)),
            host(4, "sw", PortTarget::Ssh, Some(2222)),
            host(5, "web", PortTarget::Http, Some(80)),
        ];
        let folder = add_hosts(&mut tree, &ScanFolder::New(" 10.0.5.x ".into()), &hosts).unwrap();
        assert_eq!(tree.get(folder).unwrap().name, "10.0.5.x");
        let made: Vec<_> = tree
            .children(Some(folder))
            .unwrap()
            .iter()
            .map(|id| {
                let node = tree.get(*id).unwrap();
                let NodeKind::Connection(own) = &node.kind else {
                    panic!("a folder")
                };
                let protocol = tree.resolve_settings(*id).unwrap().protocol;
                (node.name.as_str(), own.host.as_str(), own.port, protocol)
            })
            .collect();
        assert_eq!(
            made,
            [
                ("srv1", "10.0.5.1", None, Protocol::Ssh),
                ("10.0.5.2", "10.0.5.2", None, Protocol::Rdp),
                ("pve", "https://10.0.5.3:8006", Some(8006), Protocol::Web),
                ("sw", "10.0.5.4", Some(2222), Protocol::Ssh),
                ("web", "http://10.0.5.5", Some(80), Protocol::Web),
            ]
        );
        // Into the same folder again; an unknown or nameless one is refused.
        assert_eq!(
            add_hosts(&mut tree, &ScanFolder::Folder(folder), &hosts[..1]).unwrap(),
            folder
        );
        for bad in [
            ScanFolder::New(" ".into()),
            ScanFolder::Folder(NodeId::new()),
        ] {
            assert!(add_hosts(&mut tree, &bad, &hosts).is_err());
        }
    }

    #[test]
    fn news_reach_the_ui_as_it_reads_them() {
        let news = ScanNews::Host {
            address: Ipv4Addr::new(10, 0, 5, 1),
            open: vec![
                OpenPort {
                    port: 22,
                    target: Some(PortTarget::Ssh),
                },
                OpenPort {
                    port: 445,
                    target: None,
                },
            ],
        };
        assert_eq!(
            serde_json::to_value(news).unwrap(),
            serde_json::json!({"kind": "host", "address": "10.0.5.1", "open": [{"port": 22, "target": "ssh"}, {"port": 445, "target": null}]})
        );
    }
}
