//! Device password list: entries, and the import from Excel and CSV files.
//! Passwords go from the file or the form straight into the vault; no command
//! here returns one.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};

use rustremote_core::device_passwords::{DeviceLoginError, LoginProtocol};
use rustremote_core::DeviceLogin;
use rustremote_crypto::SecretString;
use rustremote_importer::{read_device_table, ColumnMap, DeviceTable, SkipReason};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::device_import::{plan, Hosts, Item, Status};
use crate::error::{AppError, AppResult};
use crate::secret_clipboard::copy_password;
use crate::state::{with_vault, AppState};

/// Largest file that is read.
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// An entry with the number of connections it is for.
#[derive(Debug, Serialize)]
pub struct DeviceEntry {
    #[serde(flatten)]
    login: DeviceLogin,
    /// Connections of the tree with this address and protocol.
    hosts: usize,
}

/// The list as shown in the settings.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceList {
    /// Entries without passwords.
    entries: Vec<DeviceEntry>,
    /// The vault has a master password; without one nothing can be added.
    protected: bool,
}

fn list(vault: &Vault) -> AppResult<DeviceList> {
    let hosts = Hosts::of(&vault.load_tree()?)?;
    let entries = vault.device_logins()?.into_iter().map(|login| DeviceEntry {
        hosts: hosts.count(&login),
        login,
    });
    Ok(DeviceList {
        entries: entries.collect(),
        protected: !vault.is_passwordless()?,
    })
}

/// All entries, without passwords.
#[tauri::command]
pub async fn device_logins_list(state: State<'_, AppState>) -> AppResult<DeviceList> {
    with_vault(state.vault_slot(), |vault| list(vault)).await
}

/// Entry form. Has no `Debug` on purpose.
#[derive(Deserialize)]
pub struct DeviceInput {
    /// Entry to change; `None` adds one.
    id: Option<Uuid>,
    ip: String,
    host: String,
    protocol: Option<LoginProtocol>,
    username: String,
    /// New password; `None` keeps the stored one.
    password: Option<String>,
}

fn save(vault: &mut Vault, input: DeviceInput) -> AppResult<()> {
    let password = input
        .password
        .filter(|p| !p.is_empty())
        .map(SecretString::new);
    if input.id.is_none() && password.is_none() {
        return Err(AppError::PasswordRequired);
    }
    let id = input.id.unwrap_or_else(Uuid::new_v4);
    let entry = DeviceLogin::checked(id, &input.ip, &input.host, input.protocol, &input.username)?;
    let known = vault.device_logins()?;
    if known.iter().any(|e| e.id != id && e.key() == entry.key()) {
        return Err(DeviceLoginError::Taken(entry.address().to_string()).into());
    }
    Ok(vault.update_device_logins(&[(entry, password)], &[])?)
}

/// Add or change an entry; returns the refreshed list.
#[tauri::command]
pub async fn device_login_save(
    input: DeviceInput,
    state: State<'_, AppState>,
) -> AppResult<DeviceList> {
    with_vault(state.vault_slot(), move |vault| {
        save(vault, input)?;
        list(vault)
    })
    .await
}

/// Delete entries and their passwords; returns the refreshed list.
#[tauri::command]
pub async fn device_logins_delete(
    ids: Vec<Uuid>,
    state: State<'_, AppState>,
) -> AppResult<DeviceList> {
    with_vault(state.vault_slot(), move |vault| {
        vault.update_device_logins(&[], &ids)?;
        list(vault)
    })
    .await
}

/// Copy the password of an entry to the clipboard for 30 s, without showing it.
#[tauri::command]
pub async fn device_login_copy_password(id: Uuid, state: State<'_, AppState>) -> AppResult<()> {
    let password = with_vault(state.vault_slot(), move |vault| {
        let password = vault.device_password(id)?;
        password
            .map(|p| Zeroizing::new(p.expose().to_owned()))
            .ok_or(AppError::PasswordRequired)
    })
    .await?;
    copy_password(password).await
}

/// Which column of the file holds what.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ColumnMapDto {
    ip: Option<usize>,
    host: Option<usize>,
    protocol: Option<usize>,
    username: Option<usize>,
    password: Option<usize>,
    /// Purpose of the rows without a protocol.
    all: Option<LoginProtocol>,
}

impl From<ColumnMap> for ColumnMapDto {
    fn from(m: ColumnMap) -> Self {
        Self {
            ip: m.ip,
            host: m.host,
            protocol: m.protocol,
            username: m.username,
            password: m.password,
            all: m.all,
        }
    }
}

impl From<ColumnMapDto> for ColumnMap {
    fn from(m: ColumnMapDto) -> Self {
        Self {
            ip: m.ip,
            host: m.host,
            protocol: m.protocol,
            username: m.username,
            password: m.password,
            all: m.all,
        }
    }
}

/// A column offered for mapping. Its cells are not shown: any may be a password.
#[derive(Debug, Serialize)]
pub struct ColumnDto {
    index: usize,
    letter: String,
    title: Option<String>,
    filled: usize,
}

/// What is known about a file before its columns are mapped.
#[derive(Debug, Serialize)]
pub struct DeviceFile {
    /// Sheets of an Excel file.
    sheets: Vec<String>,
    /// The sheet that was read.
    sheet: Option<String>,
    columns: Vec<ColumnDto>,
    suggested: ColumnMapDto,
    /// Rows below the header.
    rows: usize,
    /// Changes with the content of the file.
    stamp: String,
}

/// What to import from which file.
#[derive(Debug, Deserialize)]
pub struct ImportRequest {
    path: String,
    sheet: Option<String>,
    map: ColumnMapDto,
    /// Protocols picked for single rows, by row number.
    protocols: HashMap<usize, LoginProtocol>,
    /// From [`DeviceFile`]: the file must still be the same.
    stamp: String,
}

/// A row that cannot be imported.
#[derive(Debug, Serialize)]
pub struct Skipped {
    line: usize,
    reason: &'static str,
}

/// What the import would do.
#[derive(Debug, Serialize)]
pub struct DevicePreview {
    items: Vec<Item>,
    skipped: Vec<Skipped>,
    /// Entries of the list that are not in the file.
    missing: Vec<DeviceLogin>,
    /// Connections of the tree, and how many find a login in the list then.
    connections: usize,
    covered: usize,
}

/// Outcome of an import.
#[derive(Debug, Serialize)]
pub struct DeviceImported {
    added: usize,
    changed: usize,
    removed: usize,
    list: DeviceList,
}

fn reason(reason: SkipReason) -> &'static str {
    match reason {
        SkipReason::NoAddress => "no_address",
        SkipReason::BadAddress => "bad_address",
        SkipReason::NoPassword => "no_password",
        SkipReason::UnknownProtocol => "unknown_protocol",
        SkipReason::Unusable => "unusable",
    }
}

/// Read the file; the second value changes with its content.
fn read_file(path: &str, sheet: Option<&str>) -> AppResult<(DeviceTable, String)> {
    let io = |err: std::io::Error| AppError::Io(err.to_string());
    if std::fs::metadata(path).map_err(io)?.len() > MAX_FILE_BYTES {
        return Err(AppError::Invalid("file is too large".into()));
    }
    let bytes = Zeroizing::new(std::fs::read(path).map_err(io)?);
    let mut hasher = DefaultHasher::new();
    hasher.write(&bytes);
    let stamp = format!("{:016x}", hasher.finish());
    Ok((read_device_table(&bytes, sheet)?, stamp))
}

fn file_info(path: &str, sheet: Option<&str>) -> AppResult<DeviceFile> {
    let (table, stamp) = read_file(path, sheet)?;
    let columns = table
        .columns()
        .into_iter()
        .map(|(index, column)| ColumnDto {
            index,
            letter: column.letter,
            title: column.title,
            filled: column.filled,
        });
    Ok(DeviceFile {
        columns: columns.collect(),
        suggested: table.suggested().into(),
        rows: table.len(),
        stamp,
        sheets: table.sheets,
        sheet: table.sheet,
    })
}

/// The rows a request selects.
fn requested(request: &ImportRequest) -> AppResult<rustremote_importer::DeviceRows> {
    let (table, stamp) = read_file(&request.path, request.sheet.as_deref())?;
    if stamp != request.stamp {
        return Err(AppError::FileChanged);
    }
    Ok(table.logins(&request.map.into()))
}

fn preview(vault: &Vault, request: &ImportRequest) -> AppResult<DevicePreview> {
    let mut rows = requested(request)?;
    let skipped = std::mem::take(&mut rows.skipped);
    let tree = vault.load_tree()?;
    let plan = plan(vault, &tree, rows, &request.protocols)?;
    Ok(DevicePreview {
        items: plan.items,
        skipped: skipped
            .into_iter()
            .map(|(line, why)| Skipped {
                line,
                reason: reason(why),
            })
            .collect(),
        missing: plan.missing,
        connections: tree.nodes().filter(|n| !n.is_folder()).count(),
        covered: plan.covered,
    })
}

fn apply(vault: &mut Vault, request: &ImportRequest, remove: bool) -> AppResult<DeviceImported> {
    let plan = plan(
        vault,
        &vault.load_tree()?,
        requested(request)?,
        &request.protocols,
    )?;
    let missing: Vec<Uuid> = plan.missing.iter().map(|e| e.id).collect();
    let delete = if remove { missing.as_slice() } else { &[] };
    vault.update_device_logins(&plan.save, delete)?;
    let count = |status| plan.items.iter().filter(|i| i.status == status).count();
    Ok(DeviceImported {
        added: count(Status::New),
        changed: count(Status::Changed),
        removed: delete.len(),
        list: list(vault)?,
    })
}

/// Sheets and columns of a file. Shows header texts only, never cells.
#[tauri::command]
pub async fn device_import_read(path: String, sheet: Option<String>) -> AppResult<DeviceFile> {
    tokio::task::spawn_blocking(move || file_info(&path, sheet.as_deref())).await?
}

/// What an import would change. Nothing is written.
#[tauri::command]
pub async fn device_import_preview(
    request: ImportRequest,
    state: State<'_, AppState>,
) -> AppResult<DevicePreview> {
    with_vault(state.vault_slot(), move |vault| preview(vault, &request)).await
}

/// Import the file, all or nothing. `remove_missing` also deletes the entries
/// that are not in it.
#[tauri::command]
pub async fn device_import_apply(
    request: ImportRequest,
    remove_missing: bool,
    state: State<'_, AppState>,
) -> AppResult<DeviceImported> {
    with_vault(state.vault_slot(), move |vault| {
        apply(vault, &request, remove_missing)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> Vault {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        vault
    }

    fn input(id: Option<Uuid>, ip: &str, user: &str, password: Option<&str>) -> DeviceInput {
        DeviceInput {
            id,
            ip: ip.into(),
            host: String::new(),
            protocol: None,
            username: user.into(),
            password: password.map(Into::into),
        }
    }

    #[test]
    fn entries_are_checked_when_saved() {
        let mut vault = vault();
        assert!(matches!(
            save(&mut vault, input(None, "192.0.2.5", "root", None)),
            Err(AppError::PasswordRequired)
        ));
        save(&mut vault, input(None, "192.0.2.5", "root", Some("a"))).unwrap();
        assert!(matches!(
            save(&mut vault, input(None, "192.0.2.5", "root", Some("b"))),
            Err(AppError::DeviceEntry(DeviceLoginError::Taken(_)))
        ));
        let id = vault.device_logins().unwrap()[0].id;
        save(&mut vault, input(Some(id), "192.0.2.5", "oper", None)).unwrap();
        assert_eq!(vault.device_logins().unwrap()[0].username, "oper");
        assert_eq!(vault.device_password(id).unwrap().unwrap().expose(), "a");
    }

    #[test]
    fn a_file_is_imported_without_showing_its_passwords() {
        let mut vault = vault();
        save(&mut vault, input(None, "192.0.2.9", "old", Some("x"))).unwrap();
        let path = std::env::temp_dir().join(format!("rr-devices-{}.csv", Uuid::new_v4()));
        std::fs::write(
            &path,
            "IP;Kullanıcı;Şifre\n192.0.2.5;root;gizli-1\n192.0.2.6;root;\n",
        )
        .unwrap();
        let path = path.to_str().unwrap().to_owned();
        let file = file_info(&path, None).unwrap();
        let mut request = ImportRequest {
            path: path.clone(),
            sheet: None,
            map: file.suggested,
            protocols: HashMap::new(),
            stamp: file.stamp.clone(),
        };
        let shown = preview(&vault, &request).unwrap();
        let json = serde_json::to_string(&(&file, &shown)).unwrap();
        assert!(json.contains("no_password") && !json.contains("gizli"));
        assert_eq!(vault.device_logins().unwrap().len(), 1);

        let done = apply(&mut vault, &request, true).unwrap();
        assert_eq!((done.added, done.changed, done.removed), (1, 0, 1));
        let json = serde_json::to_string(&done).unwrap();
        assert!(json.contains("192.0.2.5") && !json.contains("gizli"));

        // Another content than the one shown in the preview.
        std::fs::write(&path, "IP;Kullanıcı;Şifre\n192.0.2.5;root;other\n").unwrap();
        let changed = apply(&mut vault, &request, false);
        assert!(matches!(changed, Err(AppError::FileChanged)));
        request.stamp = file_info(&path, None).unwrap().stamp;
        assert_eq!(apply(&mut vault, &request, false).unwrap().changed, 1);
        std::fs::remove_file(&path).unwrap();
    }
}
