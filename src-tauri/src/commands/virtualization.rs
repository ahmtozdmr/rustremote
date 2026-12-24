//! Import of servers, virtual machines and containers from Proxmox VE, VMware
//! vSphere and Nutanix.
//!
//! The inventory stays here between the comparison and the import, so the UI
//! only says which rows it wants.

use rustremote_core::device_passwords::{Address, LoginProtocol};
use rustremote_core::{DeviceLogin, NodeId, NodeKind, Protocol};
use rustremote_crypto::SecretString;
use rustremote_proto_ssh::ProtoSshError;
use rustremote_storage::Vault;
use rustremote_virtualization::{
    apply, compare, read, split_address, suggested_folder, Gone, Links, Login, Row, Selection,
    Server, Source, VirtualError,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::login::{node_login, page_login};
use crate::state::{with_vault, AppState};

/// `app_kv` key of [`Links`], of all systems. The name is that of the first one.
const LINKS_KEY: &str = "proxmox_links";

fn load_links(vault: &Vault) -> AppResult<Links> {
    let text = vault.get_value(LINKS_KEY)?;
    // Unreadable: hosts are recognised by name and address again.
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

/// Host part of the key under which the certificate of a server is pinned, apart
/// from its SSH key.
fn certificate_host(host: &str) -> String {
    format!("https://{host}")
}

/// Which stored login to use. Has no `Debug` on purpose.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginChoice {
    /// Entry of the device password list.
    Device {
        /// Its id.
        id: Uuid,
    },
    /// Login of the SSH host with this address.
    Host,
    /// Typed by the user.
    Typed {
        /// API token id or user.
        username: String,
        /// Its secret or password.
        secret: String,
        /// Keep it in the device password list once it has worked.
        save: bool,
    },
}

/// A stored login offered for an address.
#[derive(Debug, Serialize)]
pub struct KnownLogin {
    /// Entry of the device list; `None` = login of the SSH host.
    id: Option<Uuid>,
    username: String,
    /// It is an API token.
    token: bool,
}

/// What is known about an address.
#[derive(Debug, Serialize)]
pub struct KnownLogins {
    logins: Vec<KnownLogin>,
    /// The vault has a master password; without one nothing can be saved.
    protected: bool,
}

/// Login of the first SSH host with the address `host`, unless the device list
/// has one for its page.
fn host_login(vault: &Vault, source: Source, host: &str) -> AppResult<Option<Login>> {
    // Prism has accounts of its own; elsewhere the page and SSH share them.
    if source == Source::Nutanix {
        return Ok(None);
    }
    let tree = vault.load_tree()?;
    let address = Address::parse(host);
    for node in tree.nodes() {
        let NodeKind::Connection(own) = &node.kind else {
            continue;
        };
        let protocol = tree.resolve_settings(node.id)?.protocol;
        if Address::parse(&own.host) != address
            || !matches!(protocol, Protocol::Ssh | Protocol::Sftp)
        {
            continue;
        }
        let found = page_login(
            vault,
            &tree,
            node.id,
            node_login(vault, &tree, node.id)?,
            host,
        )?;
        let username = found.resolved.username.filter(|name| !name.is_empty());
        if let (Some(username), Some(secret)) = (username, found.password) {
            return Ok(Some(Login { username, secret }));
        }
    }
    Ok(None)
}

fn known_logins(vault: &Vault, source: Source, host: &str) -> AppResult<Vec<KnownLogin>> {
    let address = Address::parse(host).ok_or(VirtualError::BadAddress)?;
    let mut logins: Vec<KnownLogin> = vault
        .device_logins()?
        .into_iter()
        .filter(|entry| entry.is_for(&address) && !entry.username.is_empty())
        .filter(|entry| matches!(entry.protocol, None | Some(LoginProtocol::Web)))
        // Only Proxmox VE knows its tokens.
        .filter(|entry| source == Source::Proxmox || !entry.is_api_token())
        .map(|entry| KnownLogin {
            id: Some(entry.id),
            token: entry.is_api_token(),
            username: entry.username,
        })
        .collect();
    logins.sort_by_key(|login| !login.token);
    if logins.iter().all(|login| login.token) {
        if let Some(login) = host_login(vault, source, host)? {
            logins.push(KnownLogin {
                id: None,
                username: login.username,
                token: false,
            });
        }
    }
    Ok(logins)
}

/// Stored logins for a typed address, API tokens first.
#[tauri::command]
pub async fn virtual_logins(
    source: Source,
    address: String,
    state: State<'_, AppState>,
) -> AppResult<KnownLogins> {
    let (host, _) = split_address(&address, source.default_port())?;
    with_vault(state.vault_slot(), move |vault| {
        Ok(KnownLogins {
            logins: known_logins(vault, source, &host)?,
            protected: !vault.is_passwordless()?,
        })
    })
    .await
}

/// What to read. Has no `Debug` on purpose.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchRequest {
    source: Source,
    address: String,
    login: LoginChoice,
    /// Fingerprint of a certificate the user has just accepted.
    trust: Option<String>,
}

/// Guests asked so far.
#[derive(Debug, Clone, Serialize)]
pub struct FetchProgress {
    done: usize,
    total: usize,
}

/// The inventory next to the tree.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    /// To be given to [`virtual_apply`].
    id: Uuid,
    /// Name of the cluster.
    name: String,
    rows: Vec<Row>,
    gone: Vec<Gone>,
    templates: usize,
    /// Folder of the last import from this cluster.
    folder: Option<NodeId>,
}

/// Keep a typed login that has worked. One with the same user is replaced.
fn save_login(vault: &mut Vault, host: &str, username: &str, secret: &str) -> AppResult<()> {
    let web = Some(LoginProtocol::Web);
    let mut entry = DeviceLogin::checked(Uuid::new_v4(), host, "", web, username)?;
    let known = vault.device_logins()?;
    if let Some(same) = known.iter().find(|known| known.key() == entry.key()) {
        entry.id = same.id;
    }
    Ok(vault.update_device_logins(&[(entry, Some(SecretString::new(secret)))], &[])?)
}

fn take_login(vault: &Vault, source: Source, host: &str, choice: LoginChoice) -> AppResult<Login> {
    match choice {
        LoginChoice::Typed {
            username, secret, ..
        } => {
            let secret = Zeroizing::new(secret);
            match username.trim().is_empty() || secret.is_empty() {
                true => Err(AppError::LoginRequired),
                false => Ok(Login { username, secret }),
            }
        }
        LoginChoice::Host => host_login(vault, source, host)?.ok_or(AppError::LoginRequired),
        LoginChoice::Device { id } => {
            let address = Address::parse(host).ok_or(VirtualError::BadAddress)?;
            // Never sent to another address than the one it is stored for.
            let entry = vault
                .device_logins()?
                .into_iter()
                .find(|entry| entry.id == id && entry.is_for(&address))
                .ok_or(AppError::LoginRequired)?;
            let secret = vault.device_password(id)?.ok_or(AppError::LoginRequired)?;
            Ok(Login {
                username: entry.username,
                secret: Zeroizing::new(secret.expose().to_owned()),
            })
        }
    }
}

/// Read the inventory of a cluster and compare it with the tree.
#[tauri::command]
pub async fn virtual_fetch(
    request: FetchRequest,
    transfer_id: String,
    on_progress: Channel<FetchProgress>,
    state: State<'_, AppState>,
) -> AppResult<Fetched> {
    let (host, port) = split_address(&request.address, request.source.default_port())?;
    let source = request.source;
    let running = state.start_transfer(transfer_id);
    let save = matches!(request.login, LoginChoice::Typed { save: true, .. });
    let (pinned, login) = {
        let (host, choice) = (host.clone(), request.login);
        with_vault(state.vault_slot(), move |vault| {
            let pinned = vault.known_host(&certificate_host(&host), port)?;
            Ok((pinned, take_login(vault, source, &host, choice)?))
        })
        .await?
    };
    let server = Server {
        host: host.clone(),
        port,
        trusted: request.trust.clone().or_else(|| pinned.clone()),
    };
    let mut progress = |done, total| {
        // The window may be gone; the caller finds out by itself.
        let _ = on_progress.send(FetchProgress { done, total });
    };
    let work = read(source, &server, &login, &mut progress);
    let inventory = tokio::select! {
        biased;
        () = running.cancel.cancelled() => return Err(ProtoSshError::Cancelled.into()),
        done = work => done,
    };
    let inventory = inventory.map_err(|err| match (err, &pinned) {
        (VirtualError::UntrustedCertificate { fingerprint }, None) => {
            AppError::CertificateUnknown {
                host: host.clone(),
                port,
                fingerprint,
            }
        }
        (VirtualError::UntrustedCertificate { fingerprint }, Some(_)) => {
            AppError::CertificateChanged {
                host: host.clone(),
                port,
                fingerprint,
            }
        }
        (err, _) => err.into(),
    })?;
    let id = Uuid::new_v4();
    let kept = inventory.clone();
    let fetched = with_vault(state.vault_slot(), move |vault| {
        if let Some(fingerprint) = request.trust {
            vault.trust_host(&certificate_host(&host), port, &fingerprint)?;
        }
        if save {
            save_login(vault, &host, &login.username, &login.secret)?;
        }
        let (tree, links) = (vault.load_tree()?, load_links(vault)?);
        let plan = compare(&tree, &links, &inventory);
        Ok(Fetched {
            id,
            folder: suggested_folder(&tree, &links, &inventory.cluster_id),
            name: inventory.name,
            rows: plan.rows,
            gone: plan.gone,
            templates: inventory.templates,
        })
    })
    .await?;
    state.set_inventory(Some((id, kept)));
    Ok(fetched)
}

/// Result of [`virtual_apply`].
#[derive(Debug, Serialize)]
pub struct Imported {
    tree: TreeDto,
    added: usize,
    updated: usize,
}

/// Take the picked rows of the inventory `id` over into the tree.
#[tauri::command]
pub async fn virtual_apply(
    id: Uuid,
    selection: Selection,
    state: State<'_, AppState>,
) -> AppResult<Imported> {
    let inventory = state
        .inventory(id)
        .ok_or_else(|| AppError::Invalid("the inventory is no longer there".into()))?;
    with_vault(state.vault_slot(), move |vault| {
        let (mut tree, mut links) = (vault.load_tree()?, load_links(vault)?);
        let done = apply(&mut tree, &mut links, &inventory, &selection)?;
        let text = serde_json::to_string(&links).map_err(|_| AppError::Join)?;
        vault.save_tree(&tree)?;
        vault.set_value(LINKS_KEY, &text)?;
        Ok(Imported {
            tree: TreeDto::from_tree(&tree),
            added: done.added,
            updated: done.updated,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{Connection, Inheritable, Settings};
    use rustremote_crypto::KdfParams;

    const HOST: &str = "10.0.0.1";

    fn vault() -> Vault {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(
                &SecretString::new("master-1"),
                KdfParams::with_costs(1024, 1, 1, [7; 16]),
            )
            .unwrap();
        vault
    }

    fn names(vault: &Vault) -> Vec<(String, bool)> {
        let known = known_logins(vault, Source::Proxmox, HOST).unwrap();
        known.into_iter().map(|l| (l.username, l.token)).collect()
    }

    #[test]
    fn a_typed_token_is_saved_once_and_offered_first() {
        let mut vault = vault();
        save_login(&mut vault, HOST, "root@pam", "pw").unwrap();
        save_login(&mut vault, HOST, "monitor@pve!rr", "old").unwrap();
        save_login(&mut vault, HOST, "monitor@pve!rr", "new").unwrap();
        assert_eq!(
            names(&vault),
            [("monitor@pve!rr".into(), true), ("root@pam".into(), false)]
        );
        assert!(known_logins(&vault, Source::Vmware, HOST)
            .unwrap()
            .iter()
            .all(|l| !l.token));
        let id = known_logins(&vault, Source::Proxmox, HOST).unwrap()[0]
            .id
            .unwrap();
        let login = take_login(&vault, Source::Proxmox, HOST, LoginChoice::Device { id }).unwrap();
        assert_eq!(login.secret.as_str(), "new");
        // Not for another server.
        assert!(take_login(
            &vault,
            Source::Proxmox,
            "10.0.0.2",
            LoginChoice::Device { id }
        )
        .is_err());
    }

    #[test]
    fn the_ssh_login_of_the_host_is_offered() {
        let mut vault = vault();
        assert!(names(&vault).is_empty());
        let cref = rustremote_core::settings::CredentialRef("c".into());
        vault
            .put_credential(&cref, &SecretString::new("pw"))
            .unwrap();
        let mut tree = vault.load_tree().unwrap();
        let settings = Settings {
            username: Inheritable::Value(Some("root".into())),
            credential: Inheritable::Value(Some(cref)),
            ..Settings::default()
        };
        let host = Connection {
            host: HOST.into(),
            settings,
            ..Connection::default()
        };
        tree.add_connection(None, "pve1", host).unwrap();
        vault.save_tree(&tree).unwrap();
        assert_eq!(names(&vault), [("root".into(), false)]);
        let login = take_login(&vault, Source::Proxmox, HOST, LoginChoice::Host).unwrap();
        assert_eq!(
            (login.username.as_str(), login.secret.as_str()),
            ("root", "pw")
        );
        assert!(take_login(&vault, Source::Proxmox, "10.0.0.2", LoginChoice::Host).is_err());
        assert!(take_login(&vault, Source::Vmware, HOST, LoginChoice::Host).is_ok());
        assert!(take_login(&vault, Source::Nutanix, HOST, LoginChoice::Host).is_err());
    }
}
