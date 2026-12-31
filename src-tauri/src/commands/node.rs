//! Full node editing: names, endpoints, inheritable settings and stored passwords.

use rustremote_core::address::broken_ip;
use rustremote_core::colors::clean_color;
use rustremote_core::device_kind::clean_device_kind;
use rustremote_core::icons::normalize_icon;
use rustremote_core::management::clean_management;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{
    Connection, ConnectionTree, Inheritable, NodeId, NodeKind, Protocol, ResolvedSettings, Settings,
};
use rustremote_crypto::SecretString;
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::commands::tree::parse_id;
use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::login::{node_login, DomainMiss, PasswordSource, Secrecy};
use crate::state::{with_vault, AppState};
use crate::target::TypedLogin;
use crate::team::{self, full_tree, own_login};

pub use rustremote_storage::vault::OWN_CREDENTIAL_PREFIX;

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
    /// Login used when connecting: for saved RDP connections, and for others
    /// when the device password list has something for them.
    pub login: Option<LoginInfo>,
    /// Explicit icon name (`None` = protocol default).
    pub icon: Option<String>,
    /// Tags set on the node itself.
    pub tags: Vec<String>,
    /// Tags it has from the folders above.
    pub inherited_tags: Vec<String>,
}

/// Effective login shown in the editor; never contains the password.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginInfo {
    /// Effective user name.
    pub username: Option<String>,
    /// Effective domain.
    pub domain: Option<String>,
    /// Where the password comes from; `None` = there is none.
    pub source: Option<PasswordSource>,
    /// Why no domain login applies although the host names a domain.
    pub miss: Option<DomainMiss>,
    /// Users the device list has for this host when it cannot decide.
    pub choices: Vec<String>,
}

fn login_info(vault: &Vault, tree: &ConnectionTree, id: NodeId) -> AppResult<Option<LoginInfo>> {
    if tree.get(id).is_none_or(|node| node.is_folder()) {
        return Ok(None);
    }
    let login = node_login(vault, tree, id)?;
    let from_list = matches!(login.source, Some(PasswordSource::Device(_)));
    if login.resolved.protocol != Protocol::Rdp && !from_list && login.choices.is_empty() {
        return Ok(None);
    }
    Ok(Some(LoginInfo {
        username: login.resolved.username,
        domain: login.resolved.domain,
        source: login.source,
        miss: login.miss,
        choices: login.choices.into_iter().map(|e| e.username).collect(),
    }))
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
    /// Tags of the node itself; `None` leaves them as they are.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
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

pub(crate) fn parent_resolved(
    tree: &ConnectionTree,
    parent: Option<NodeId>,
) -> AppResult<ResolvedSettings> {
    Ok(match parent {
        Some(p) => tree.resolve_settings(p)?,
        None => {
            let mut r = ResolvedSettings::default();
            r.apply(tree.defaults());
            r
        }
    })
}

pub(crate) fn own_ref(settings: &Settings) -> Option<CredentialRef> {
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

/// Refuse a mistyped IP address. One that was stored `before` stays, so that the
/// rest of the host can still be changed.
pub(crate) fn check_ip(host: &str, before: Option<&str>) -> AppResult<()> {
    let host = host.trim();
    if broken_ip(host) && before != Some(host) {
        return Err(AppError::BadIp);
    }
    Ok(())
}

/// Trim the management page and refuse an address no page can have.
pub(crate) fn check_management(settings: &mut Settings) -> AppResult<()> {
    if clean_management(&mut settings.management) {
        Ok(())
    } else {
        Err(AppError::ManagementAddress)
    }
}

/// Set the management page of a host or folder; hosts take over the one of
/// their folder.
#[tauri::command]
pub async fn node_set_management(
    id: String,
    management: Inheritable<Option<String>>,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    let mut settings = Settings {
        management,
        ..Settings::default()
    };
    check_management(&mut settings)?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let node = tree
            .get_mut(id)
            .ok_or(AppError::Invalid("node not found".into()))?;
        node.settings_mut().management = settings.management;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Say what kind of device a host is, or those in a folder.
#[tauri::command]
pub async fn node_set_device_kind(
    id: String,
    mut kind: Inheritable<Option<String>>,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    clean_device_kind(&mut kind);
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let node = tree
            .get_mut(id)
            .ok_or(AppError::Invalid("node not found".into()))?;
        node.settings_mut().device_kind = kind;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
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
        login: login_info(vault, &tree, id)?,
        icon: node.icon.clone(),
        tags: node.tags.clone(),
        inherited_tags: tree.inherited_tags(id)?,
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
            login: None,
            icon: None,
            tags: Vec::new(),
            inherited_tags: match parent {
                Some(parent) => tree.effective_tags(parent)?,
                None => Vec::new(),
            },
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
    if !is_folder {
        check_ip(&input.host, None)?;
    }
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let mut settings = input.settings.clone();
        clean_color(&mut settings.color);
        check_management(&mut settings)?;
        clean_device_kind(&mut settings.device_kind);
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
        tree.set_tags(id, input.tags.unwrap_or_default())?;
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
    if let NodeKind::Connection(conn) = &current.kind {
        check_ip(&input.host, Some(&conn.host))?;
    }
    let previous = current.settings().clone();
    let mut settings = input.settings.clone();
    clean_color(&mut settings.color);
    check_management(&mut settings)?;
    clean_device_kind(&mut settings.device_kind);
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
    if let Some(tags) = input.tags {
        tree.set_tags(id, tags)?;
    }
    vault.save_tree(&tree)?;
    Ok(tree)
}

/// Store the parts of a login typed at the connect prompt as the node's own.
/// The password goes straight into the vault and is never logged.
#[tauri::command]
pub async fn node_set_login(
    id: String,
    login: TypedLogin,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let full = full_tree(vault)?;
        if full.team_host(id).is_some() {
            let own = team::OwnLogin::typed(login, own_login(vault, id)?);
            team::save_own_login(vault, &full, id, own)?;
            return Ok(TreeDto::from_tree(&vault.load_tree()?));
        }
        Ok(TreeDto::from_tree(&set_login(vault, id, login)?))
    })
    .await
}

fn set_login(vault: &mut Vault, id: NodeId, login: TypedLogin) -> AppResult<ConnectionTree> {
    let mut tree = vault.load_tree()?;
    let node = tree
        .get_mut(id)
        .ok_or(AppError::Invalid("node not found".into()))?;
    let previous = node.settings().clone();
    let mut settings = previous.clone();
    if let Some(username) = login.username {
        settings.username = Inheritable::Value(Some(username.trim().to_owned()));
    }
    if let Some(value) = login.password {
        let change = PasswordChange::Set { value };
        apply_password(vault, &previous, &mut settings, &change)?;
    }
    *node.settings_mut() = settings;
    vault.save_tree(&tree)?;
    Ok(tree)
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

/// A connection's effective password with where it comes from.
fn node_password(
    vault: &Vault,
    id: NodeId,
) -> AppResult<Option<(Zeroizing<String>, PasswordSource)>> {
    let login = full_tree(vault)?.login(vault, id)?;
    if login.secrecy == Secrecy::Hidden {
        return Err(AppError::TeamHidden);
    }
    Ok(login.password.zip(login.source))
}

/// A revealed password for the "Şifreyi Göster" dialog. Zeroized on drop.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealedPassword {
    /// Plain-text password (shown briefly, never logged).
    password: String,
    /// Where the password comes from.
    source: PasswordSource,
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
            .field("source", &self.source)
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
                password: secret.to_string(),
                source,
            }),
        )
    })
    .await
}

/// Copy a connection's password to the OS clipboard from Rust (it never
/// reaches the UI) and clear it after 30 s if it is still there. Returns
/// whether the password is inherited; `None` when there is no password.
#[tauri::command]
pub async fn copy_node_password(id: String, state: State<'_, AppState>) -> AppResult<Option<bool>> {
    let id = parse_id(&id)?;
    let found = with_vault(state.vault_slot(), move |vault| node_password(vault, id)).await?;
    let Some((password, source)) = found else {
        return Ok(None);
    };
    crate::secret_clipboard::copy_password(password).await?;
    Ok(Some(source != PasswordSource::Own))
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
    fn a_mistyped_ip_is_refused_but_a_stored_one_stays() {
        let refused = |host, before| matches!(check_ip(host, before), Err(AppError::BadIp));
        assert!(refused("10.8.0.298", None));
        assert!(refused(" 10.8.0.298 ", Some("10.8.0.29")));
        assert!(refused("10.8.0.299", Some("10.8.0.298")));
        assert!(!refused(" 10.8.0.298 ", Some("10.8.0.298")));
        assert!(!refused("10.8.0.29", Some("10.8.0.298")));
        assert!(!refused("srv.example", None));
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
                    tags: None,
                },
            )
        };
        let effective = |vault: &Vault| {
            let (secret, _) = node_password(vault, host).unwrap().unwrap();
            secret.to_string()
        };
        let state = |vault: &Vault| node_detail(vault, host).unwrap().credential_state;

        // Only the user name was asked for: the inherited password stays.
        let typed = |username: Option<&str>, password: Option<&str>| TypedLogin {
            username: username.map(Into::into),
            password: password.map(Into::into),
            device: None,
        };
        set_login(&mut vault, host, typed(Some(" alice "), None)).unwrap();
        assert_eq!(state(&vault), CredentialState::Inherited);
        assert_eq!(effective(&vault), "folder-pw");
        set_login(&mut vault, host, typed(None, Some("typed-pw"))).unwrap();
        assert_eq!(effective(&vault), "typed-pw");
        let tree = vault.load_tree().unwrap();
        let login = node_login(&vault, &tree, host).unwrap();
        assert_eq!(login.resolved.username.as_deref(), Some("alice"));
        save(&mut vault, "192.0.2.10", PasswordChange::Clear).unwrap();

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
}
