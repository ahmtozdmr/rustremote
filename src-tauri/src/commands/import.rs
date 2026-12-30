//! mRemoteNG `confCons.xml` and CSV import.

use std::collections::HashMap;

use rustremote_core::jump::remap_jump;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{
    ConnectionTree, DeviceLogin, DomainCredential, ExternalTool, Inheritable, NodeId, NodeKind,
    Settings,
};
use rustremote_crypto::SecretString;
use rustremote_importer::{
    decode_text, export_csv, import_confcons, import_csv, ImportResult, ImportWarning, PortChoices,
    PortGroup, CSV_TEMPLATE,
};
use rustremote_storage::backup::{seal_backup, BackupPayload};
use serde::Serialize;
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::backup_file;
use crate::commands::node::OWN_CREDENTIAL_PREFIX;
use crate::commands::settings::{less_safe, restore_settings, settings_folders, SettingsRestored};
use crate::commands::tree::parse_id;
use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::folder_export::{defaults_fit_a_folder, folder_payload, own_default_logins};
use crate::state::{with_vault, AppState};

/// Largest confCons.xml we are willing to read into memory.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Summary shown to the user after an import.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// Name of the folder the imported nodes were placed in.
    pub folder: String,
    /// Imported folder count (excluding the wrapper folder).
    pub folders: usize,
    /// Imported connection count.
    pub connections: usize,
    /// Passwords saved to the vault.
    pub credentials: usize,
    /// Non-fatal warnings from the parser.
    pub warnings: Vec<ImportWarning>,
    /// Hosts that came with a port only, and what they became.
    pub by_port: Vec<PortGroup>,
    /// What became of the app settings.
    pub settings: SettingsRestored,
    /// Imported connections by their id in the file.
    #[serde(skip)]
    connection_ids: HashMap<NodeId, NodeId>,
}

/// Import result returned to the UI.
#[derive(Debug, Serialize)]
pub struct ImportOutcome {
    /// Refreshed tree.
    pub tree: TreeDto,
    /// What happened.
    pub report: ImportReport,
}

/// Import an mRemoteNG file into a new root folder named `folder_name`.
///
/// `password` is the mRemoteNG master password; `None` uses mRemoteNG's default.
/// `choices`: protocols for RAW hosts, per port.
#[tauri::command]
pub async fn import_mremoteng(
    path: String,
    password: Option<String>,
    folder_name: String,
    choices: Option<PortChoices>,
    state: State<'_, AppState>,
) -> AppResult<ImportOutcome> {
    let folder_name = match folder_name.trim() {
        "" => "mRemoteNG".to_owned(),
        name => name.to_owned(),
    };

    let parsed = parse_confcons_file(path, password, choices.unwrap_or_default()).await?;

    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let mut report = ImportReport {
            folder: folder_name.clone(),
            ..ImportReport::default()
        };

        // Re-key imported credentials into node-owned refs so the editor and
        // delete paths treat them like any other saved password.
        let refs = store_credentials(vault, &parsed, &mut report)?;

        let root = tree.add_folder(None, folder_name)?;
        graft(
            &parsed.tree,
            None,
            &mut tree,
            Some(root),
            &refs,
            &mut report,
            false,
        )?;
        report.warnings = parsed.warnings;
        report.by_port = parsed.by_port;
        vault.save_tree(&tree)?;
        Ok(ImportOutcome {
            tree: TreeDto::from_tree(&tree),
            report,
        })
    })
    .await
}

async fn parse_confcons_file(
    path: String,
    password: Option<String>,
    choices: PortChoices,
) -> AppResult<ImportResult> {
    let password = password.filter(|p| !p.is_empty()).map(Zeroizing::new);
    tokio::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&path).map_err(|err| AppError::Io(err.to_string()))?;
        if meta.len() > MAX_FILE_BYTES {
            return Err(AppError::Invalid("file is too large".into()));
        }
        let raw = std::fs::read_to_string(&path).map_err(|err| AppError::Io(err.to_string()))?;
        let xml = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let password = password.as_ref().map(|p| p.as_str());
        Ok(import_confcons(xml, password, &choices)?)
    })
    .await?
}

/// Read an mRemoteNG file and report what an import would do.
#[tauri::command]
pub async fn import_mremoteng_preview(
    path: String,
    password: Option<String>,
) -> AppResult<ImportPreview> {
    let parsed = parse_confcons_file(path, password, PortChoices::new()).await?;
    Ok(ImportPreview::of(parsed))
}

fn remap(settings: &Settings, refs: &HashMap<String, CredentialRef>) -> Settings {
    let mut out = settings.clone();
    if let Inheritable::Value(Some(cref)) = &settings.credential {
        out.credential = match refs.get(&cref.0) {
            Some(own) => Inheritable::Value(Some(own.clone())),
            // Credential failed to decrypt: fall back to inheriting.
            None => Inheritable::Inherit,
        };
    }
    out
}

/// Copy the children of `src_parent` in `src` under `dst_parent` in `dst`.
///
/// With `merge`, a source folder whose name matches an existing folder under
/// the same destination parent is merged into it instead of duplicated.
fn graft(
    src: &ConnectionTree,
    src_parent: Option<NodeId>,
    dst: &mut ConnectionTree,
    dst_parent: Option<NodeId>,
    refs: &HashMap<String, CredentialRef>,
    report: &mut ImportReport,
    merge: bool,
) -> AppResult<()> {
    for child in src.children(src_parent)?.to_vec() {
        let Some(node) = src.get(child) else {
            continue;
        };
        match &node.kind {
            NodeKind::Folder(folder) => {
                let existing = if merge {
                    dst.children(dst_parent)?.iter().copied().find(|id| {
                        dst.get(*id)
                            .is_some_and(|n| n.is_folder() && n.name == node.name)
                    })
                } else {
                    None
                };
                let id = match existing {
                    Some(id) => id,
                    None => {
                        let id = dst.add_folder(dst_parent, node.name.clone())?;
                        if let Some(new_node) = dst.get_mut(id) {
                            new_node.icon = node.icon.clone();
                            new_node.tags = node.tags.clone();
                            if let NodeKind::Folder(new) = &mut new_node.kind {
                                new.settings = remap(&folder.settings, refs);
                                new.expanded = folder.expanded;
                            }
                        }
                        report.folders += 1;
                        id
                    }
                };
                graft(src, Some(child), dst, Some(id), refs, report, merge)?;
            }
            NodeKind::Connection(conn) => {
                let mut conn = conn.clone();
                conn.settings = remap(&conn.settings, refs);
                let id = dst.add_connection(dst_parent, node.name.clone(), conn)?;
                if let Some(new_node) = dst.get_mut(id) {
                    new_node.icon = node.icon.clone();
                    new_node.tags = node.tags.clone();
                }
                report.connections += 1;
                report.connection_ids.insert(child, id);
            }
        }
    }
    Ok(())
}

/// Hosts below `root` that came with their jump server go through the copy here.
/// A jump server that was not in the file stays named: a host must not connect
/// directly because it is missing.
fn lead_to_copies(tree: &mut ConnectionTree, root: NodeId, report: &ImportReport) -> AppResult<()> {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Ok(children) = tree.children(Some(id)) {
            stack.extend(children);
        }
        if let Some(node) = tree.get_mut(id) {
            remap_jump(node.settings_mut(), |old| {
                report.connection_ids.get(&old).copied()
            });
        }
    }
    Ok(())
}

/// Store imported passwords under node-owned refs; returns the old→new map.
fn store_credentials(
    vault: &mut rustremote_storage::Vault,
    parsed: &ImportResult,
    report: &mut ImportReport,
) -> AppResult<HashMap<String, CredentialRef>> {
    let mut refs: HashMap<String, CredentialRef> = HashMap::new();
    for cred in &parsed.credentials {
        let own = CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()));
        vault.put_credential(&own, &SecretString::new(cred.secret.as_str()))?;
        refs.insert(cred.credential.0.clone(), own);
        report.credentials += 1;
    }
    Ok(refs)
}

fn read_text(path: &str) -> AppResult<String> {
    let meta = std::fs::metadata(path).map_err(|err| AppError::Io(err.to_string()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(AppError::Invalid("file is too large".into()));
    }
    let bytes = std::fs::read(path).map_err(|err| AppError::Io(err.to_string()))?;
    Ok(decode_text(&Zeroizing::new(bytes)))
}

/// Dry-run summary of a file (nothing is written).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    /// Folders the file would create (before merging with existing ones).
    pub folders: usize,
    /// Connections the file would create.
    pub connections: usize,
    /// Rows carrying a password.
    pub credentials: usize,
    /// Non-fatal warnings from the parser.
    pub warnings: Vec<ImportWarning>,
    /// Hosts that come with a port only, and what they would become.
    pub by_port: Vec<PortGroup>,
}

impl ImportPreview {
    fn of(parsed: ImportResult) -> Self {
        let folders = parsed.tree.nodes().filter(|n| n.is_folder()).count();
        Self {
            folders,
            connections: parsed.tree.nodes().count() - folders,
            credentials: parsed.credentials.len(),
            warnings: parsed.warnings,
            by_port: parsed.by_port,
        }
    }
}

fn parse_csv_file(path: &str, choices: &PortChoices) -> AppResult<ImportResult> {
    let text = Zeroizing::new(read_text(path)?);
    Ok(import_csv(&text, choices)?)
}

/// Parse a CSV file and report what an import would do.
#[tauri::command]
pub async fn import_csv_preview(path: String) -> AppResult<ImportPreview> {
    tokio::task::spawn_blocking(move || {
        let parsed = parse_csv_file(&path, &PortChoices::new())?;
        Ok(ImportPreview::of(parsed))
    })
    .await?
}

/// Import a CSV file at the tree root, merging folders with matching names.
/// `choices`: protocols for rows with a port only, per port.
#[tauri::command]
pub async fn import_csv_file(
    path: String,
    choices: Option<PortChoices>,
    state: State<'_, AppState>,
) -> AppResult<ImportOutcome> {
    let choices = choices.unwrap_or_default();
    let parsed = tokio::task::spawn_blocking(move || parse_csv_file(&path, &choices)).await??;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let mut report = ImportReport {
            folder: String::new(),
            ..ImportReport::default()
        };
        let refs = store_credentials(vault, &parsed, &mut report)?;
        graft(
            &parsed.tree,
            None,
            &mut tree,
            None,
            &refs,
            &mut report,
            true,
        )?;
        report.warnings = parsed.warnings;
        report.by_port = parsed.by_port;
        vault.save_tree(&tree)?;
        Ok(ImportOutcome {
            tree: TreeDto::from_tree(&tree),
            report,
        })
    })
    .await
}

/// Write the sample CSV template to `path`.
#[tauri::command]
pub async fn csv_template_save(path: String) -> AppResult<()> {
    tokio::task::spawn_blocking(move || {
        // UTF-8 BOM so Excel opens Turkish characters correctly.
        let body = format!("\u{feff}{CSV_TEMPLATE}");
        std::fs::write(&path, body).map_err(|err| AppError::Io(err.to_string()))
    })
    .await?
}

/// Export the connections as CSV in the import format, all or those in
/// `folder`. Passwords are only written when `include_passwords` is set (plain
/// text!).
#[tauri::command]
pub async fn export_csv_file(
    path: String,
    include_passwords: bool,
    folder: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<usize> {
    let folder = folder.as_deref().map(parse_id).transpose()?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        if let Some(id) = folder {
            tree = tree.branch(id)?;
        }
        let lookup = |cref: &CredentialRef| {
            vault
                .get_credential(cref)
                .ok()
                .flatten()
                .map(|s| Zeroizing::new(s.expose().to_owned()))
        };
        let text = export_csv(&tree, include_passwords, &lookup)?;
        crate::private_files::write(&path, text.as_bytes())
            .map_err(|err| AppError::Io(err.to_string()))?;
        Ok(tree.nodes().filter(|n| !n.is_folder()).count())
    })
    .await
}

pub(crate) fn backup_password(password: String) -> AppResult<SecretString> {
    let secret = SecretString::new(password);
    if secret.expose().chars().count() < 8 {
        return Err(AppError::Invalid(
            "backup password must be at least 8 characters".into(),
        ));
    }
    Ok(secret)
}

/// Write an encrypted `.rustbackup` (tree, inherited settings, icons,
/// credentials): of everything, or of `folder` and what its hosts need.
#[tauri::command]
pub async fn backup_export(
    path: String,
    password: String,
    folder: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<usize> {
    let secret = backup_password(password)?;
    let folder = folder.as_deref().map(parse_id).transpose()?;
    let (path, secret, counts) = with_vault(state.vault_slot(), move |vault| {
        let payload = match folder {
            Some(id) => folder_payload(vault, id)?,
            None => vault.backup_payload()?,
        };
        let bytes = seal_backup(&payload, &secret)?;
        crate::private_files::write(&path, bytes).map_err(|err| AppError::Io(err.to_string()))?;
        Ok((path, secret, payload.counts()))
    })
    .await?;
    tokio::task::spawn_blocking(move || {
        backup_file::check(std::path::Path::new(&path), &secret, counts)?;
        Ok(counts.hosts)
    })
    .await?
}

/// Restore a `.rustbackup` into a new root folder (nothing existing is
/// overwritten). The backup's tree defaults become those of an empty vault, else
/// that folder's settings, with the default login where it changes no host's.
/// `settings`: take over its app settings too, with `lower_security` also what
/// is less safe than here. `tools`: add its external tools. Both only after the
/// person has seen them, see [`backup_look`].
/// `label`: the word for a backup in the language of the UI, for the folder.
#[tauri::command]
pub async fn backup_import(
    path: String,
    password: String,
    settings: bool,
    lower_security: bool,
    tools: bool,
    label: String,
    state: State<'_, AppState>,
) -> AppResult<ImportOutcome> {
    let secret = SecretString::new(password);
    let folder_name = format!(
        "{label} - {}",
        std::path::Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    let read = move || -> AppResult<(BackupPayload, Vec<String>)> {
        let payload = backup_file::read(std::path::Path::new(&path), &secret)?;
        // Not with the vault in hand: a network folder can take its time.
        let folders = payload.app_settings.iter().flat_map(settings_folders);
        let missing = folders.filter(|dir| !std::path::Path::new(dir).is_dir());
        let missing = missing.cloned().collect();
        Ok((payload, missing))
    };
    let (payload, missing) = tokio::task::spawn_blocking(read).await??;

    with_vault(state.vault_slot(), move |vault| {
        let mut report = restore_backup(vault, &payload, folder_name)?;
        if settings {
            let saved = payload.app_settings.as_ref();
            report.settings = restore_settings(vault, saved, &missing, lower_security)?;
        }
        if tools {
            super::tool::restore(vault, &payload.external_tools)?;
        }
        Ok(ImportOutcome {
            tree: TreeDto::from_tree(&vault.load_tree()?),
            report,
        })
    })
    .await
}

/// What a restore would do beyond adding hosts; the person decides about it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupNotes {
    /// Programs that would be added to the menu of the hosts.
    pub tools: Vec<ExternalTool>,
    /// Security settings that would be less safe than now.
    pub less_safe: Vec<&'static str>,
}

/// Open a `.rustbackup` and say what its restore would do beyond adding hosts.
#[tauri::command]
pub async fn backup_look(
    path: String,
    password: String,
    settings: bool,
    state: State<'_, AppState>,
) -> AppResult<BackupNotes> {
    let secret = SecretString::new(password);
    let read = move || backup_file::read(std::path::Path::new(&path), &secret);
    let payload = tokio::task::spawn_blocking(read).await??;
    with_vault(state.vault_slot(), move |vault| {
        let here = vault.load_app_settings()?.security;
        let saved = payload.app_settings.filter(|_| settings);
        Ok(BackupNotes {
            tools: super::tool::missing(vault, &payload.external_tools)?,
            less_safe: saved.map_or(Vec::new(), |saved| less_safe(&here, &saved.security)),
        })
    })
    .await
}

/// What happens to the tree defaults of a backup. As defaults they come after
/// the domain list, as settings of a folder before it, so a folder is only the
/// way out when the defaults here are different.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BackupDefaults {
    /// Nothing is set up here: take them over.
    TakeOver,
    /// They are the same here already.
    Same,
    /// Hosts that are here must not get another login: keep them in the folder,
    /// and the login with the hosts that use it if a folder would change others.
    Folder,
}

fn plan_defaults(
    vault: &rustremote_storage::Vault,
    tree: &ConnectionTree,
    payload: &BackupPayload,
) -> AppResult<BackupDefaults> {
    let (here, saved) = (tree.defaults(), payload.tree.defaults());
    if *here == Settings::default() && tree.nodes().all(|n| n.is_folder()) {
        return Ok(BackupDefaults::TakeOver);
    }
    let password_here = match &here.credential {
        Inheritable::Value(Some(cref)) => vault.get_credential(cref)?,
        _ => None,
    };
    let password_saved = match &saved.credential {
        Inheritable::Value(Some(cref)) => payload.credentials.iter().find(|c| c.id == cref.0),
        _ => None,
    };
    // The references differ in every vault; the passwords behind them count.
    let without_reference = |settings: &Settings| Settings {
        credential: Inheritable::Inherit,
        ..settings.clone()
    };
    let same = without_reference(here) == without_reference(saved)
        && password_here.as_ref().map(|s| s.expose()) == password_saved.map(|c| c.secret.as_str());
    Ok(if same {
        BackupDefaults::Same
    } else {
        BackupDefaults::Folder
    })
}

/// Graft a decrypted backup into `vault` under a new root folder.
pub(crate) fn restore_backup(
    vault: &mut rustremote_storage::Vault,
    payload: &BackupPayload,
    folder_name: String,
) -> AppResult<ImportReport> {
    let mut tree = vault.load_tree()?;
    let plan = plan_defaults(vault, &tree, payload)?;
    let mut report = ImportReport {
        folder: folder_name.clone(),
        ..ImportReport::default()
    };
    // Domain logins are shared by all hosts; one that exists here is kept.
    for entry in &payload.domain_credentials {
        let existing = vault.domain_credentials()?;
        let checked =
            DomainCredential::checked(Uuid::new_v4(), &entry.names, &entry.username, &existing);
        if let (Ok(new), Some(password)) = (checked, payload.domain_password(entry.id)) {
            vault.save_domain_credential(new, Some(&SecretString::new(password)))?;
            report.credentials += 1;
        }
    }
    restore_device_logins(vault, payload, &mut report)?;
    let left_out = super::command::restore(vault, &payload.commands)?;
    if left_out > 0 {
        report
            .warnings
            .push(ImportWarning::new("commands_left_out").count(left_out));
    }
    super::smart_folder::restore(vault, &payload.smart_folders)?;
    super::config_audit::restore(vault, &payload.audit_rules)?;
    super::config_template::restore(vault, &payload.config_templates)?;
    let mut restored = payload.tree.clone();
    let mut own_logins = Vec::new();
    let to_hosts = plan == BackupDefaults::Folder && !defaults_fit_a_folder(payload)?;
    if to_hosts {
        own_logins = own_default_logins(payload, &mut restored)?;
    }
    let used_by_node = |id: &str| {
        restored.nodes().any(
            |n| matches!(&n.settings().credential, Inheritable::Value(Some(cref)) if cref.0 == id),
        )
    };
    let mut refs: HashMap<String, CredentialRef> = HashMap::new();
    for cred in payload.credentials.iter().chain(&own_logins) {
        let is_default = matches!(
            &payload.tree.defaults().credential,
            Inheritable::Value(Some(cref)) if cref.0 == cred.id
        );
        let default_kept = plan != BackupDefaults::Same && !to_hosts;
        if payload.is_domain_password(cred)
            || (is_default && !default_kept && !used_by_node(&cred.id))
        {
            continue;
        }
        let own = CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()));
        vault.put_credential(&own, &SecretString::new(cred.secret.as_str()))?;
        refs.insert(cred.id.clone(), own);
        report.credentials += 1;
    }
    let root = tree.add_folder(None, folder_name.clone())?;
    let defaults = remap(restored.defaults(), &refs);
    match plan {
        BackupDefaults::TakeOver => *tree.defaults_mut() = defaults,
        BackupDefaults::Same => {}
        BackupDefaults::Folder => {
            if let Some(NodeKind::Folder(folder)) = tree.get_mut(root).map(|n| &mut n.kind) {
                folder.settings = defaults;
            }
        }
    }
    graft(
        &restored,
        None,
        &mut tree,
        Some(root),
        &refs,
        &mut report,
        false,
    )?;
    lead_to_copies(&mut tree, root, &report)?;
    vault.save_tree(&tree)?;
    if vault.is_passwordless()? && !payload.device_configs.is_empty() {
        report
            .warnings
            .push(ImportWarning::new("configs_need_password").count(payload.device_configs.len()));
    } else {
        vault.restore_device_configs(&payload.device_configs, |id| {
            report.connection_ids.get(&id).copied()
        })?;
    }
    super::workspace::restore(vault, &payload.workspaces, &restored, &tree, root)?;
    super::tunnel::restore(vault, &payload.tunnels, &restored, &tree, root)?;
    Ok(report)
}

/// Add the device passwords of a backup. Entries that exist here are kept.
fn restore_device_logins(
    vault: &mut rustremote_storage::Vault,
    payload: &BackupPayload,
    report: &mut ImportReport,
) -> AppResult<()> {
    if payload.device_logins.is_empty() {
        return Ok(());
    }
    if vault.is_passwordless()? {
        report
            .warnings
            .push(ImportWarning::new("logins_need_password").count(payload.device_logins.len()));
        return Ok(());
    }
    let known: Vec<_> = vault.device_logins()?.iter().map(|e| e.key()).collect();
    let new: Vec<_> = payload
        .device_logins
        .iter()
        .filter(|saved| !known.contains(&saved.entry.key()))
        .map(|saved| {
            let entry = DeviceLogin {
                id: Uuid::new_v4(),
                ..saved.entry.clone()
            };
            (entry, Some(SecretString::new(saved.secret.as_str())))
        })
        .collect();
    vault.update_device_logins(&new, &[])?;
    report.credentials += new.len();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::Connection;

    #[test]
    fn graft_copies_structure_and_remaps_credentials() {
        let mut src = ConnectionTree::new();
        let f = src.add_folder(None, "Prod").unwrap();
        let settings = Settings {
            credential: Inheritable::Value(Some(CredentialRef("import-1".into()))),
            ..Settings::default()
        };
        src.add_connection(
            Some(f),
            "web01",
            Connection {
                host: "10.0.0.1".into(),
                settings,
                ..Connection::default()
            },
        )
        .unwrap();
        let lost = Settings {
            credential: Inheritable::Value(Some(CredentialRef("import-2".into()))),
            ..Settings::default()
        };
        src.add_connection(
            None,
            "orphan",
            Connection {
                host: "10.0.0.2".into(),
                settings: lost,
                ..Connection::default()
            },
        )
        .unwrap();

        let mut refs = HashMap::new();
        refs.insert("import-1".to_owned(), CredentialRef("conn:x".into()));
        let mut dst = ConnectionTree::new();
        let root = dst.add_folder(None, "mRemoteNG").unwrap();
        let mut report = ImportReport::default();
        graft(&src, None, &mut dst, Some(root), &refs, &mut report, false).unwrap();

        assert_eq!(report.folders, 1);
        assert_eq!(report.connections, 2);
        let creds: Vec<_> = dst
            .nodes()
            .filter(|n| !n.is_folder())
            .map(|n| (n.name.clone(), n.settings().credential.clone()))
            .collect();
        assert!(creds.contains(&(
            "web01".into(),
            Inheritable::Value(Some(CredentialRef("conn:x".into())))
        )));
        assert!(creds.contains(&("orphan".into(), Inheritable::Inherit)));
    }

    #[test]
    fn imported_hosts_go_through_the_imported_jump_server() {
        let mut src = ConnectionTree::new();
        let site = src.add_folder(None, "Site").unwrap();
        let gate = src
            .add_connection(Some(site), "gate", Connection::default())
            .unwrap();
        let elsewhere = NodeId::new();
        let mut far = Connection::default();
        far.settings.jump = Inheritable::Value(Some(elsewhere));
        src.add_connection(Some(site), "far", far).unwrap();
        src.get_mut(site).unwrap().settings_mut().jump = Inheritable::Value(Some(gate));

        let mut dst = ConnectionTree::new();
        let root = dst.add_folder(None, "Import").unwrap();
        let mut report = ImportReport::default();
        let none = HashMap::new();
        graft(&src, None, &mut dst, Some(root), &none, &mut report, false).unwrap();
        lead_to_copies(&mut dst, root, &report).unwrap();

        let copy = |name: &str| dst.nodes().find(|n| n.name == name).unwrap();
        assert_ne!(copy("gate").id, gate);
        let via = |name: &str| copy(name).settings().jump.clone();
        assert_eq!(via("Site"), Inheritable::Value(Some(copy("gate").id)));
        // Not in the file: named, so connecting says so and never goes directly.
        assert_eq!(via("far"), Inheritable::Value(Some(elsewhere)));
    }

    #[test]
    fn csv_graft_merges_existing_folders_and_keeps_icons() {
        let parsed = import_csv(
            "name,folder,protocol,host,icon\nfw,Production/Network,web,https://x,fortigate\nsw,Production,ssh,10.0.0.2,\n",
            &PortChoices::new(),
        )
        .unwrap();
        let mut dst = ConnectionTree::new();
        let production = dst.add_folder(None, "Production").unwrap();
        let mut report = ImportReport::default();
        graft(
            &parsed.tree,
            None,
            &mut dst,
            None,
            &HashMap::new(),
            &mut report,
            true,
        )
        .unwrap();

        assert_eq!(dst.roots().len(), 1, "Production reused");
        assert_eq!(report.folders, 1, "only Network created");
        assert_eq!(report.connections, 2);
        let fw = dst.nodes().find(|n| n.name == "fw").unwrap();
        assert_eq!(fw.icon.as_deref(), Some("fortigate"));
        let sw = dst.nodes().find(|n| n.name == "sw").unwrap();
        assert_eq!(sw.parent, Some(production));
        assert_eq!(sw.icon.as_deref(), Some("ssh"));
    }

    /// A default login that became a folder's would go before the domain list,
    /// and RDP hosts would be refused after moving to another vault.
    #[test]
    fn a_restored_host_logs_in_as_before() {
        use rustremote_crypto::KdfParams;
        use rustremote_storage::Vault;

        fn vault() -> Vault {
            let mut vault = Vault::open_in_memory().unwrap();
            let params = KdfParams::with_costs(1024, 1, 1, [5; 16]);
            vault
                .initialize_with_params(&SecretString::new("pw"), params)
                .unwrap();
            vault
        }
        fn login(vault: &Vault) -> (Option<String>, String) {
            let tree = vault.load_tree().unwrap();
            let host = tree.nodes().filter(|n| n.name == "srv").last().unwrap();
            let login = crate::login::node_login(vault, &tree, host.id).unwrap();
            let password = login.password.map(|p| p.to_string());
            (login.resolved.username, password.unwrap_or_default())
        }
        fn host(tree: &mut ConnectionTree) {
            let connection = Connection {
                host: "srv.firma.local".into(),
                settings: Settings {
                    protocol: Inheritable::Value(rustremote_core::Protocol::Rdp),
                    ..Settings::default()
                },
                ..Connection::default()
            };
            tree.add_connection(None, "srv", connection).unwrap();
        }

        let mut src = vault();
        let cref = CredentialRef("own:defaults".into());
        src.put_credential(&cref, &SecretString::new("default-pw"))
            .unwrap();
        let entry = DomainCredential::checked(
            Uuid::new_v4(),
            &["FIRMA".into(), "firma.local".into()],
            "svc",
            &[],
        )
        .unwrap();
        src.save_domain_credential(entry, Some(&SecretString::new("firma-pw")))
            .unwrap();
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = Inheritable::Value(Some("root".into()));
        tree.defaults_mut().credential = Inheritable::Value(Some(cref));
        host(&mut tree);
        src.save_tree(&tree).unwrap();
        let expected = (Some("svc".to_owned()), "firma-pw".to_owned());
        assert_eq!(login(&src), expected);
        let payload = src.backup_payload().unwrap();

        // An empty vault takes over the defaults, also for a second restore.
        let mut dst = vault();
        for _ in 0..2 {
            let report = restore_backup(&mut dst, &payload, "Yedek".into()).unwrap();
            assert_eq!(login(&dst), expected);
            assert!(report.warnings.is_empty());
        }
        let secret = |vault: &Vault| {
            let tree = vault.load_tree().unwrap();
            let Inheritable::Value(Some(cref)) = &tree.defaults().credential else {
                return None;
            };
            let secret = vault.get_credential(cref).unwrap();
            secret.map(|s| s.expose().to_owned())
        };
        assert_eq!(secret(&dst).as_deref(), Some("default-pw"));

        // Hosts that are here already never get a default login they did not have.
        let mut used = vault();
        let mut tree = ConnectionTree::new();
        host(&mut tree);
        used.save_tree(&tree).unwrap();
        let report = restore_backup(&mut used, &payload, "Yedek".into()).unwrap();
        assert_eq!(secret(&used), None);
        assert_eq!(login(&used), expected);
        assert!(report.warnings.is_empty());
    }

    #[test]
    fn backup_export_import_round_trip() {
        use rustremote_crypto::KdfParams;
        use rustremote_storage::backup::{open_backup, seal_backup_with_params};
        use rustremote_storage::Vault;

        let params = || KdfParams::with_costs(1024, 1, 1, [5; 16]);
        let mut src = Vault::open_in_memory().unwrap();
        src.initialize_with_params(&SecretString::new("pw-src"), params())
            .unwrap();
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = Inheritable::Value(Some("admin".into()));
        let production = tree.add_folder(None, "Production").unwrap();
        let cref = CredentialRef("conn:fw".into());
        src.put_credential(&cref, &SecretString::new("s3cret"))
            .unwrap();
        let fw = tree
            .add_connection(
                Some(production),
                "fw",
                Connection {
                    host: "10.0.0.1".into(),
                    settings: Settings {
                        credential: Inheritable::Value(Some(cref)),
                        ..Settings::default()
                    },
                    ..Connection::default()
                },
            )
            .unwrap();
        tree.get_mut(fw).unwrap().icon = Some("fortigate".into());
        src.save_tree(&tree).unwrap();
        for (name, secret) in [("FIRMA", "firma-pw"), ("SUBE", "sube-pw")] {
            let entry =
                DomainCredential::checked(Uuid::new_v4(), &[name.into()], "svc", &[]).unwrap();
            src.save_domain_credential(entry, Some(&SecretString::new(secret)))
                .unwrap();
        }

        let device = |ip: &str, secret: &str| {
            let entry = DeviceLogin::checked(Uuid::new_v4(), ip, "", None, "root").unwrap();
            (entry, Some(SecretString::new(secret)))
        };
        src.update_device_logins(&[device("192.0.2.5", "d5"), device("192.0.2.6", "d6")], &[])
            .unwrap();

        let pw = SecretString::new("backup-pass");
        let bytes = seal_backup_with_params(&src.backup_payload().unwrap(), &pw, params()).unwrap();
        let payload = open_backup(&bytes, &pw).unwrap();

        let mut dst = Vault::open_in_memory().unwrap();
        dst.initialize_with_params(&SecretString::new("pw-dst"), params())
            .unwrap();
        let own = DomainCredential::checked(Uuid::new_v4(), &["sube".into()], "me", &[]).unwrap();
        dst.save_domain_credential(own, Some(&SecretString::new("kept")))
            .unwrap();
        dst.update_device_logins(&[device("192.0.2.6", "kept")], &[])
            .unwrap();
        let report = restore_backup(&mut dst, &payload, "Yedek - test".into()).unwrap();
        assert_eq!(
            (report.folders, report.connections, report.credentials),
            (1, 1, 3)
        );
        let devices: Vec<_> = dst
            .device_logins()
            .unwrap()
            .iter()
            .map(|e| {
                let secret = dst.device_password(e.id).unwrap().unwrap();
                (e.address().to_string(), secret.expose().to_owned())
            })
            .collect();
        let pair = |ip: &str, secret: &str| (ip.to_owned(), secret.to_owned());
        assert_eq!(
            devices,
            [pair("192.0.2.5", "d5"), pair("192.0.2.6", "kept")]
        );
        let domains = dst.domain_credentials().unwrap();
        let secrets: Vec<_> = domains
            .iter()
            .map(|e| {
                let secret = dst.domain_password(e.id).unwrap().unwrap();
                (e.title(), secret.expose().to_owned())
            })
            .collect();
        assert_eq!(
            secrets,
            [
                ("sube", "kept".to_owned()),
                ("FIRMA", "firma-pw".to_owned())
            ]
        );
        // The domain passwords are not copied a second time.
        let refs = dst.list_credential_refs().unwrap();
        let others = refs.iter().filter(|r| !r.0.starts_with("device"));
        assert_eq!(others.count(), 3);

        // Without a master password the device passwords stay in the backup.
        let mut open = Vault::open_in_memory().unwrap();
        open.initialize_passwordless_with_params(params()).unwrap();
        let report = restore_backup(&mut open, &payload, "Yedek".into()).unwrap();
        assert_eq!((report.credentials, report.warnings.len()), (3, 1));
        assert!(!open.has_device_logins().unwrap());

        let restored = dst.load_tree().unwrap();
        let node = restored.nodes().find(|n| n.name == "fw").unwrap();
        assert_eq!(node.icon.as_deref(), Some("fortigate"));
        let resolved = restored.resolve_settings(node.id).unwrap();
        assert_eq!(
            resolved.username.as_deref(),
            Some("admin"),
            "defaults kept via wrapper folder"
        );
        let secret = dst
            .get_credential(&resolved.credential.unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(secret.expose(), "s3cret");
    }

    #[test]
    fn a_backup_brings_tags_and_smart_folders_back() {
        let open = || {
            let mut vault = rustremote_storage::Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            vault
        };
        let mut from = open();
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "site").unwrap();
        let host = tree
            .add_connection(Some(site), "pve1", Connection::default())
            .unwrap();
        tree.set_tags(site, ["Ankara"]).unwrap();
        tree.set_tags(host, ["proxmox"]).unwrap();
        from.save_tree(&tree).unwrap();
        let folder = rustremote_core::SmartFolder {
            id: Uuid::new_v4(),
            name: "PVE".into(),
            query: "#proxmox".into(),
        };
        from.set_smart_folders(vec![folder.clone()]).unwrap();
        let tool = rustremote_core::ExternalTool {
            id: Uuid::new_v4(),
            name: "Ping".into(),
            program: "ping".into(),
            args: "{{host}}".into(),
            console: true,
        };
        from.set_external_tools(vec![tool.clone()]).unwrap();
        let template = rustremote_core::ConfigTemplate {
            id: Uuid::new_v4(),
            name: "Access".into(),
            text: "sysname {{ad}}".into(),
        };
        from.set_config_templates(vec![template.clone()]).unwrap();

        let mut to = open();
        let payload = from.backup_payload().unwrap();
        for name in ["first", "second"] {
            restore_backup(&mut to, &payload, name.into()).unwrap();
        }
        // Programs only come along when the person has agreed to them.
        assert!(to.external_tools().unwrap().is_empty());
        let tools = &payload.external_tools;
        assert_eq!(
            crate::commands::tool::missing(&to, tools).unwrap(),
            std::slice::from_ref(&tool)
        );
        for _ in 0..2 {
            crate::commands::tool::restore(&to, tools).unwrap();
        }
        assert!(crate::commands::tool::missing(&to, tools)
            .unwrap()
            .is_empty());
        assert_eq!(to.smart_folders().unwrap(), [folder], "once");
        assert_eq!(to.external_tools().unwrap(), [tool], "once");
        assert_eq!(to.config_templates().unwrap(), [template], "once");
        let tree = to.load_tree().unwrap();
        let tags: Vec<_> = tree
            .nodes()
            .filter(|n| !n.is_folder())
            .map(|n| tree.effective_tags(n.id).unwrap())
            .collect();
        assert_eq!(tags, [["Ankara", "proxmox"], ["Ankara", "proxmox"]]);

        let part = folder_payload(&from, site).unwrap();
        assert_eq!(part.tree.effective_tags(host).unwrap().len(), 2);
        assert!(part.smart_folders.is_empty());
        assert!(part.external_tools.is_empty());
        assert!(part.config_templates.is_empty());
    }

    #[test]
    fn a_backup_brings_device_configurations_to_the_restored_host() {
        use rustremote_core::device_config::ConfigKind;
        use rustremote_storage::device_configs::NewConfig;

        let open = || {
            let mut vault = rustremote_storage::Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            vault
        };
        let mut from = open();
        let mut tree = ConnectionTree::new();
        let switch = tree
            .add_connection(None, "sw1", Connection::default())
            .unwrap();
        from.save_tree(&tree).unwrap();
        let text = "#\nsysname sw1\n#\nreturn";
        let config = NewConfig {
            node: switch,
            name: "sw1",
            host: "10.0.0.1",
            kind: ConfigKind::Huawei,
            text,
        };
        from.store_device_config(&config, 1).unwrap();
        let payload = from.backup_payload().unwrap();

        let mut to = open();
        let report = restore_backup(&mut to, &payload, "backup".into()).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let restored = to.device_configs().unwrap();
        assert_eq!(restored.len(), 1);
        let node = restored[0].node_id;
        assert_ne!(node, switch, "a restored host is a new one");
        assert_eq!(to.load_tree().unwrap().get(node).unwrap().name, "sw1");
        let stored = to.device_config_text(restored[0].id).unwrap().unwrap();
        assert_eq!(stored.as_str(), text);

        let mut open_to_all = rustremote_storage::Vault::open_in_memory().unwrap();
        open_to_all.initialize_passwordless().unwrap();
        let report = restore_backup(&mut open_to_all, &payload, "backup".into()).unwrap();
        assert_eq!(report.warnings.len(), 1);
        assert!(!open_to_all.has_device_configs().unwrap());
    }

    #[test]
    fn a_restored_tunnel_leads_through_the_restored_host() {
        use rustremote_core::Tunnel;
        let open = || {
            let mut vault = rustremote_storage::Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            vault
        };
        let mut from = open();
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "site").unwrap();
        let host = tree
            .add_connection(Some(site), "gate", Connection::default())
            .unwrap();
        from.save_tree(&tree).unwrap();
        let tunnel = |name: &str, via| Tunnel {
            id: Uuid::new_v4(),
            name: name.into(),
            via,
            host: "127.0.0.1".into(),
            port: 5432,
            local_port: 15432,
        };
        from.set_tunnels(vec![tunnel("db", host), tunnel("old", NodeId::new())])
            .unwrap();

        let mut to = open();
        let payload = from.backup_payload().unwrap();
        for name in ["first", "second"] {
            restore_backup(&mut to, &payload, name.into()).unwrap();
        }
        let list = to.tunnels().unwrap();
        assert_eq!(list.len(), 1, "once, and none without its host");
        assert_ne!(list[0].via, host);
        let tree = to.load_tree().unwrap();
        assert_eq!(tree.get(list[0].via).unwrap().name, "gate");
        assert!(folder_payload(&from, site).unwrap().tunnels.is_empty());
    }

    #[test]
    fn a_restored_workspace_opens_the_restored_hosts() {
        use rustremote_core::workspace::{LayoutSplit, LayoutTab, SplitDirection};
        use rustremote_core::{Layout, Workspace};
        let open = || {
            let mut vault = rustremote_storage::Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            vault
        };
        let mut from = open();
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "site").unwrap();
        let mut host = |parent, name: &str| {
            tree.add_connection(parent, name, Connection::default())
                .unwrap()
        };
        let hosts = [
            host(None, "a"),
            host(Some(site), "b"),
            host(Some(site), "c"),
        ];
        from.save_tree(&tree).unwrap();
        let workspace = |name: &str, nodes: &[NodeId]| Workspace {
            id: Uuid::new_v4(),
            name: name.into(),
            layout: Layout {
                tabs: nodes
                    .iter()
                    .map(|node| LayoutTab {
                        node: *node,
                        management: false,
                        sftp: false,
                    })
                    .collect(),
                splits: vec![LayoutSplit {
                    first: 1,
                    second: 2,
                    direction: SplitDirection::Column,
                    ratio: 0.3,
                }],
                active: Some(2),
            },
        };
        let deleted = NodeId::new();
        from.set_workspaces(vec![
            workspace("morning", &[deleted, hosts[2], hosts[0]]),
            workspace("old", &[deleted]),
        ])
        .unwrap();

        let mut to = open();
        let payload = from.backup_payload().unwrap();
        for name in ["first", "second"] {
            restore_backup(&mut to, &payload, name.into()).unwrap();
        }
        let list = to.workspaces().unwrap();
        assert_eq!(list.len(), 1, "once, and none without hosts");
        let tree = to.load_tree().unwrap();
        let layout = &list[0].layout;
        let names: Vec<_> = layout
            .tabs
            .iter()
            .map(|tab| tree.get(tab.node).unwrap().name.as_str())
            .collect();
        assert_eq!(names, ["c", "a"]);
        assert_eq!((layout.splits[0].first, layout.splits[0].second), (0, 1));
        assert_eq!(layout.active, Some(1));
        assert!(folder_payload(&from, site).unwrap().workspaces.is_empty());
    }
}
