//! Full node editing: names, endpoints, inheritable settings and stored passwords.

use rustremote_core::icons::normalize_icon;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{
    Connection, ConnectionTree, Inheritable, NodeId, NodeKind, ResolvedSettings, Settings,
};
use rustremote_crypto::SecretString;
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::commands::tree::parse_id;
use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Prefix of credential refs owned by a single node (deleted with it).
pub const OWN_CREDENTIAL_PREFIX: &str = "conn:";

/// Editable view of a node.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDetail {
    /// Node id (`None` for tree defaults).
    pub id: Option<String>,
    /// Display name.
    pub name: String,
    /// Folder or connection.
    pub is_folder: bool,
    /// Connection host.
    pub host: String,
    /// Connection port override.
    pub port: Option<u16>,
    /// Free-form notes.
    pub description: String,
    /// The node's own (sparse) settings layer.
    pub settings: Settings,
    /// What every `inherit` field currently resolves to.
    pub inherited: ResolvedSettings,
    /// The node stores its own password.
    pub has_own_password: bool,
    /// Where the effective password comes from.
    pub credential_state: CredentialState,
    /// Explicit icon name (`None` = protocol default).
    pub icon: Option<String>,
}

/// Source of a node's effective password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CredentialState {
    /// Stored on the node itself.
    Own,
    /// Comes from a parent folder or the default credentials.
    Inherited,
    /// No password applies.
    None,
}

/// What to do with the node's own stored password.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum PasswordChange {
    /// Leave it untouched.
    Keep,
    /// Remove the node's own password (falls back to inheritance).
    Clear,
    /// Store a new password.
    Set {
        /// Plaintext, encrypted immediately into the vault.
        value: String,
    },
}

/// Node editor form.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInput {
    /// Display name.
    pub name: String,
    /// Host (connections only).
    #[serde(default)]
    pub host: String,
    /// Port override (connections only).
    #[serde(default)]
    pub port: Option<u16>,
    /// Notes (connections only).
    #[serde(default)]
    pub description: String,
    /// Own settings layer; `credential` is ignored and managed via `password`.
    pub settings: Settings,
    /// Password change.
    pub password: PasswordChange,
    /// Icon name; empty or unknown means protocol default.
    #[serde(default)]
    pub icon: Option<String>,
}

/// Result of creating a node.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    /// New node id.
    pub id: String,
    /// Updated tree.
    pub tree: TreeDto,
}

fn parent_resolved(tree: &ConnectionTree, parent: Option<NodeId>) -> AppResult<ResolvedSettings> {
    Ok(match parent {
        Some(p) => tree.resolve_settings(p)?,
        None => {
            let mut r = ResolvedSettings::default();
            r.apply(tree.defaults());
            r
        }
    })
}

fn own_ref(settings: &Settings) -> Option<CredentialRef> {
    match &settings.credential {
        Inheritable::Value(Some(cref)) if cref.0.starts_with(OWN_CREDENTIAL_PREFIX) => {
            Some(cref.clone())
        }
        _ => None,
    }
}

fn credential_state(
    settings: &Settings,
    inherited: &ResolvedSettings,
    defaults: &Settings,
) -> CredentialState {
    let applies = match &settings.credential {
        _ if own_ref(settings).is_some() => return CredentialState::Own,
        Inheritable::Inherit => inherited.credential.is_some(),
        // An explicit "none" (imported hosts) still falls back to the defaults.
        Inheritable::Value(_) => matches!(defaults.credential, Inheritable::Value(Some(_))),
    };
    if applies {
        CredentialState::Inherited
    } else {
        CredentialState::None
    }
}

/// Apply the form's password change to `settings`, keeping `previous` credential otherwise.
fn apply_password(
    vault: &Vault,
    previous: &Settings,
    settings: &mut Settings,
    change: &PasswordChange,
) -> AppResult<()> {
    settings.credential = previous.credential.clone();
    match change {
        PasswordChange::Keep => {}
        PasswordChange::Clear => {
            if let Some(cref) = own_ref(previous) {
                vault.delete_credential(&cref)?;
            }
            settings.credential = Inheritable::Inherit;
        }
        PasswordChange::Set { value } => {
            let cref = own_ref(previous).unwrap_or_else(|| {
                CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()))
            });
            vault.put_credential(&cref, &SecretString::new(value.clone()))?;
            settings.credential = Inheritable::Value(Some(cref));
        }
    }
    Ok(())
}

fn clean_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("name is required".into()));
    }
    Ok(name.to_owned())
}

/// Load a node for editing.
#[tauri::command]
pub async fn node_get(id: String, state: State<'_, AppState>) -> AppResult<NodeDetail> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| node_detail(vault, id)).await
}

fn node_detail(vault: &Vault, id: NodeId) -> AppResult<NodeDetail> {
    let tree = vault.load_tree()?;
    let node = tree
        .get(id)
        .ok_or(AppError::Invalid("node not found".into()))?;
    let inherited = parent_resolved(&tree, node.parent)?;
    let (host, port, description) = match &node.kind {
        NodeKind::Connection(c) => (
            c.host.clone(),
            c.port,
            c.description.clone().unwrap_or_default(),
        ),
        NodeKind::Folder(_) => (String::new(), None, String::new()),
    };
    Ok(NodeDetail {
        id: Some(node.id.to_string()),
        name: node.name.clone(),
        is_folder: node.is_folder(),
        host,
        port,
        description,
        settings: node.settings().clone(),
        credential_state: credential_state(node.settings(), &inherited, tree.defaults()),
        inherited,
        has_own_password: own_ref(node.settings()).is_some(),
        icon: node.icon.clone(),
    })
}

/// Template for a new node under `parent` (inherited values filled in).
#[tauri::command]
pub async fn node_template(
    parent: Option<String>,
    is_folder: bool,
    state: State<'_, AppState>,
) -> AppResult<NodeDetail> {
    let parent = parent.as_deref().map(parse_id).transpose()?;
    with_vault(state.vault_slot(), move |vault| {
        let tree = vault.load_tree()?;
        let settings = Settings::default();
        let inherited = parent_resolved(&tree, parent)?;
        Ok(NodeDetail {
            id: None,
            name: String::new(),
            is_folder,
            host: String::new(),
            port: None,
            description: String::new(),
            credential_state: credential_state(&settings, &inherited, tree.defaults()),
            settings,
            inherited,
            has_own_password: false,
            icon: None,
        })
    })
    .await
}

/// Create a folder or connection from the editor form.
#[tauri::command]
pub async fn node_create(
    parent: Option<String>,
    is_folder: bool,
    input: NodeInput,
    state: State<'_, AppState>,
) -> AppResult<Created> {
    let parent = parent.as_deref().map(parse_id).transpose()?;
    let name = clean_name(&input.name)?;
    if !is_folder && input.host.trim().is_empty() {
        return Err(AppError::Invalid("host is required".into()));
    }
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let mut settings = input.settings.clone();
        apply_password(vault, &Settings::default(), &mut settings, &input.password)?;
        let id = if is_folder {
            let id = tree.add_folder(parent, name)?;
            if let Some(node) = tree.get_mut(id) {
                if let NodeKind::Folder(folder) = &mut node.kind {
                    folder.settings = settings;
                }
            }
            id
        } else {
            tree.add_connection(
                parent,
                name,
                Connection {
                    host: input.host.trim().to_owned(),
                    port: input.port,
                    description: Some(input.description.clone()).filter(|d| !d.trim().is_empty()),
                    settings,
                },
            )?
        };
        if let Some(node) = tree.get_mut(id) {
            node.icon = input.icon.as_deref().and_then(normalize_icon);
        }
        vault.save_tree(&tree)?;
        Ok(Created {
            id: id.to_string(),
            tree: TreeDto::from_tree(&tree),
        })
    })
    .await
}

/// Save the editor form for an existing node.
#[tauri::command]
pub async fn node_update(
    id: String,
    input: NodeInput,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        update_node(vault, id, input).map(|tree| TreeDto::from_tree(&tree))
    })
    .await
}

fn update_node(vault: &mut Vault, id: NodeId, input: NodeInput) -> AppResult<ConnectionTree> {
    let name = clean_name(&input.name)?;
    let mut tree = vault.load_tree()?;
    let current = tree
        .get(id)
        .ok_or(AppError::Invalid("node not found".into()))?;
    // Checked before the password change below touches the vault.
    if !current.is_folder() && input.host.trim().is_empty() {
        return Err(AppError::Invalid("host is required".into()));
    }
    let previous = current.settings().clone();
    let mut settings = input.settings.clone();
    apply_password(vault, &previous, &mut settings, &input.password)?;
    let node = tree
        .get_mut(id)
        .ok_or(AppError::Invalid("node not found".into()))?;
    node.name = name;
    node.icon = input.icon.as_deref().and_then(normalize_icon);
    match &mut node.kind {
        NodeKind::Folder(folder) => folder.settings = settings,
        NodeKind::Connection(conn) => {
            conn.host = input.host.trim().to_owned();
            conn.port = input.port;
            conn.description = Some(input.description.clone()).filter(|d| !d.trim().is_empty());
            conn.settings = settings;
        }
    }
    vault.save_tree(&tree)?;
    Ok(tree)
}

/// Store a password as the node's own (e.g. typed at the connect prompt).
/// The plaintext goes straight into the vault and is never logged.
#[tauri::command]
pub async fn node_set_password(
    id: String,
    password: String,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    let change = PasswordChange::Set { value: password };
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let node = tree
            .get_mut(id)
            .ok_or(AppError::Invalid("node not found".into()))?;
        let previous = node.settings().clone();
        let mut settings = previous.clone();
        apply_password(vault, &previous, &mut settings, &change)?;
        *node.settings_mut() = settings;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Set (`Some`) or remove (`None`) the default password that hosts without
/// their own password use. Stored encrypted in the vault, never logged.
#[tauri::command]
pub async fn defaults_set_password(
    password: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let change = match password {
        Some(value) if !value.is_empty() => PasswordChange::Set { value },
        _ => PasswordChange::Clear,
    };
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let previous = tree.defaults().clone();
        let mut settings = previous.clone();
        apply_password(vault, &previous, &mut settings, &change)?;
        *tree.defaults_mut() = settings;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Tree-wide default settings (the root of the inheritance chain).
#[tauri::command]
pub async fn defaults_get(state: State<'_, AppState>) -> AppResult<Settings> {
    with_vault(state.vault_slot(), |vault| {
        Ok(vault.load_tree()?.defaults().clone())
    })
    .await
}

/// Replace tree-wide default settings.
#[tauri::command]
pub async fn defaults_set(settings: Settings, state: State<'_, AppState>) -> AppResult<TreeDto> {
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let mut settings = settings;
        settings.credential = tree.defaults().credential.clone();
        *tree.defaults_mut() = settings;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Where a connection's effective password comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PasswordSource {
    credential: CredentialRef,
    /// `None` when set on the connection itself; otherwise the folder name,
    /// or `None` inside `Some` for the tree defaults.
    inherited_from: Option<Option<String>>,
}

/// Find the credential a connection uses: its own, else the nearest folder
/// (then the tree defaults) that sets one. `None` when no password applies.
fn password_source(tree: &ConnectionTree, id: NodeId) -> AppResult<Option<PasswordSource>> {
    let node = tree
        .get(id)
        .ok_or(AppError::Invalid("node not found".into()))?;
    if node.is_folder() {
        return Err(AppError::Invalid("node is a folder".into()));
    }
    let pick = |settings: &Settings| match &settings.credential {
        Inheritable::Value(cref) => Some(cref.clone()),
        Inheritable::Inherit => None,
    };
    if let Some(cref) = pick(node.settings()) {
        return Ok(cref.map(|credential| PasswordSource {
            credential,
            inherited_from: None,
        }));
    }
    for folder_id in tree.ancestors(id)?.into_iter().rev() {
        let Some(folder) = tree.get(folder_id) else {
            continue;
        };
        if let Some(cref) = pick(folder.settings()) {
            return Ok(cref.map(|credential| PasswordSource {
                credential,
                inherited_from: Some(Some(folder.name.clone())),
            }));
        }
    }
    Ok(pick(tree.defaults())
        .flatten()
        .map(|credential| PasswordSource {
            credential,
            inherited_from: Some(None),
        }))
}

/// Decrypt a connection's effective password with where it comes from.
fn node_password(vault: &Vault, id: NodeId) -> AppResult<Option<(SecretString, PasswordSource)>> {
    let tree = vault.load_tree()?;
    let Some(source) = password_source(&tree, id)? else {
        return Ok(None);
    };
    Ok(vault
        .get_credential(&source.credential)?
        .filter(|secret| !secret.expose().is_empty())
        .map(|secret| (secret, source)))
}

/// A revealed password for the "Şifreyi Göster" dialog. Zeroized on drop.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealedPassword {
    /// Plain-text password (shown briefly, never logged).
    password: String,
    /// The password comes from a folder or the tree defaults.
    is_inherited: bool,
    /// Folder it is inherited from (`None` for tree defaults or own).
    inherited_from: Option<String>,
}

impl Drop for RevealedPassword {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.password);
    }
}

impl std::fmt::Debug for RevealedPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RevealedPassword")
            .field("password", &"<redacted>")
            .field("is_inherited", &self.is_inherited)
            .finish()
    }
}

/// Return a connection's own or inherited password (vault must be unlocked).
/// `None` when no password applies. The password is never logged.
#[tauri::command]
pub async fn reveal_node_password(
    id: String,
    state: State<'_, AppState>,
) -> AppResult<Option<RevealedPassword>> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        Ok(
            node_password(vault, id)?.map(|(secret, source)| RevealedPassword {
                password: secret.expose().to_owned(),
                is_inherited: source.inherited_from.is_some(),
                inherited_from: source.inherited_from.flatten(),
            }),
        )
    })
    .await
}

/// How long a copied password stays on the clipboard.
const PASSWORD_CLIPBOARD_SECS: u64 = 30;

/// Copy a connection's password to the OS clipboard from Rust (it never
/// reaches the UI) and clear it after 30 s if it is still there. Returns
/// whether the password is inherited; `None` when there is no password.
#[tauri::command]
pub async fn copy_node_password(id: String, state: State<'_, AppState>) -> AppResult<Option<bool>> {
    let id = parse_id(&id)?;
    let found = with_vault(state.vault_slot(), move |vault| node_password(vault, id)).await?;
    let Some((secret, source)) = found else {
        return Ok(None);
    };
    let password = zeroize::Zeroizing::new(secret.expose().to_owned());
    drop(secret);
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A dedicated thread owns the clipboard for the whole window (X11/Wayland
    // drop the selection with its owner) and clears it afterwards.
    std::thread::Builder::new()
        .name("rustremote-pw-clip".into())
        .spawn(move || {
            let mut clipboard = match arboard::Clipboard::new() {
                Ok(c) => c,
                Err(err) => {
                    let _ = tx.send(Err(AppError::Io(err.to_string())));
                    return;
                }
            };
            if let Err(err) = clipboard.set_text(password.as_str()) {
                let _ = tx.send(Err(AppError::Io(err.to_string())));
                return;
            }
            let _ = tx.send(Ok(()));
            std::thread::sleep(std::time::Duration::from_secs(PASSWORD_CLIPBOARD_SECS));
            let still_ours = clipboard
                .get_text()
                .map(|current| zeroize::Zeroizing::new(current).as_str() == password.as_str())
                .unwrap_or(false);
            if still_ours {
                let _ = clipboard.clear();
            }
        })
        .map_err(|err| AppError::Io(err.to_string()))?;
    rx.await.map_err(|_| AppError::Join)??;
    Ok(Some(source.inherited_from.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_cred(name: &str) -> Settings {
        Settings {
            credential: Inheritable::Value(Some(CredentialRef(name.into()))),
            ..Settings::default()
        }
    }

    #[test]
    fn saving_a_password_makes_it_the_nodes_own_and_clearing_inherits_again() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = vault.load_tree().unwrap();
        let folder = tree.add_folder(None, "Production").unwrap();
        *tree.get_mut(folder).unwrap().settings_mut() = with_cred("conn:folder");
        let host = tree
            .add_connection(
                Some(folder),
                "web1",
                Connection {
                    host: "192.0.2.10".into(),
                    ..Connection::default()
                },
            )
            .unwrap();
        vault
            .put_credential(
                &CredentialRef("conn:folder".into()),
                &SecretString::new("folder-pw"),
            )
            .unwrap();
        vault.save_tree(&tree).unwrap();
        let save = |vault: &mut Vault, host_name: &str, password: PasswordChange| {
            let detail = node_detail(vault, host).unwrap();
            update_node(
                vault,
                host,
                NodeInput {
                    name: detail.name,
                    host: host_name.into(),
                    port: None,
                    description: String::new(),
                    settings: detail.settings,
                    password,
                    icon: None,
                },
            )
        };
        let effective = |vault: &Vault| {
            let (secret, _) = node_password(vault, host).unwrap().unwrap();
            secret.expose().to_owned()
        };
        let state = |vault: &Vault| node_detail(vault, host).unwrap().credential_state;

        assert_eq!(state(&vault), CredentialState::Inherited);
        let set = |value: &str| PasswordChange::Set {
            value: value.into(),
        };
        save(&mut vault, "192.0.2.10", set("own-pw")).unwrap();
        assert_eq!(state(&vault), CredentialState::Own);
        assert_eq!(effective(&vault), "own-pw");
        // Saving something else keeps it.
        save(&mut vault, "192.0.2.11", PasswordChange::Keep).unwrap();
        assert_eq!(state(&vault), CredentialState::Own);
        assert_eq!(effective(&vault), "own-pw");
        // A refused save must not lose the stored password.
        assert!(save(&mut vault, " ", PasswordChange::Clear).is_err());
        assert_eq!(effective(&vault), "own-pw");

        save(&mut vault, "192.0.2.10", PasswordChange::Clear).unwrap();
        assert_eq!(state(&vault), CredentialState::Inherited);
        assert_eq!(effective(&vault), "folder-pw");
        assert_eq!(
            vault.list_credential_refs().unwrap(),
            vec![CredentialRef("conn:folder".into())]
        );
    }

    #[test]
    fn password_source_prefers_own_then_nearest_folder_then_defaults() {
        let mut tree = ConnectionTree::new();
        let top = tree.add_folder(None, "Production").unwrap();
        let sub = tree.add_folder(Some(top), "Firewall").unwrap();
        *tree.get_mut(top).unwrap().settings_mut() = with_cred("folder:production");
        let own = tree
            .add_connection(
                Some(sub),
                "fw1",
                Connection {
                    host: "10.0.0.1".into(),
                    settings: with_cred("conn:fw1"),
                    ..Connection::default()
                },
            )
            .unwrap();
        let inherits = tree
            .add_connection(Some(sub), "fw2", Connection::default())
            .unwrap();
        let root_conn = tree
            .add_connection(None, "solo", Connection::default())
            .unwrap();

        let s = password_source(&tree, own).unwrap().unwrap();
        assert_eq!(s.credential.0, "conn:fw1");
        assert_eq!(s.inherited_from, None);

        let s = password_source(&tree, inherits).unwrap().unwrap();
        assert_eq!(s.credential.0, "folder:production");
        assert_eq!(s.inherited_from, Some(Some("Production".into())));

        assert_eq!(password_source(&tree, root_conn).unwrap(), None);
        *tree.defaults_mut() = with_cred("defaults");
        let s = password_source(&tree, root_conn).unwrap().unwrap();
        assert_eq!(s.inherited_from, Some(None));

        // An explicit "no password" on the folder stops inheritance.
        tree.get_mut(sub).unwrap().settings_mut().credential = Inheritable::Value(None);
        assert_eq!(password_source(&tree, inherits).unwrap(), None);
        assert!(password_source(&tree, top).is_err());
    }
}
