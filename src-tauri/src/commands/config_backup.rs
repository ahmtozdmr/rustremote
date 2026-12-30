//! Backup of the configurations of switches and firewalls, and what changed.
//!
//! The UI names the device and its kind; the command comes from the core, so
//! nothing but the one reading command of that kind can be sent. The text goes
//! into the vault and not to the UI, which asks for one when it shows it. The
//! runs are in `config_daily`.

use std::time::Duration;

use rustremote_core::device_config::{diff_configs, ConfigDiff, ConfigKind, ConfigState};
use rustremote_proto_ssh::RunLimits;
use rustremote_storage::device_configs::{ConfigVersion, NewConfig, StoredConfig};
use rustremote_storage::Vault;
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

use super::bulk_run::HostResult;
use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::team::full_tree;

/// A large firewall takes a while, page by page.
pub(super) const LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(600),
    max_output: 32 * 1024 * 1024,
};
/// Lines of an answer that is no configuration, to see what the device said.
const ANSWER_LINES: usize = 8;

/// What came of one device.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceReport {
    /// `first`, `same`, `changed`; else why there is no configuration:
    /// `not_config`, `too_long`, or a state of a command on several hosts.
    pub(super) state: &'static str,
    /// The configuration that is the current one now.
    pub(super) version: Option<Uuid>,
    /// The one it was compared with.
    pub(super) before: Option<Uuid>,
    pub(super) added: usize,
    pub(super) removed: usize,
    /// The line a configuration ends with is missing.
    pub(super) cut: bool,
    /// The beginning of an answer that is no configuration, or what was asked.
    pub(super) answer: Option<String>,
    pub(super) error: Option<AppError>,
    /// Why there is no configuration, in one word; the list keeps it.
    pub(super) problem: Option<&'static str>,
    /// From connecting to the end.
    pub(super) ms: u64,
}

/// Progress of a backup.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ConfigBackupEvent {
    /// The device's turn has come.
    Started {
        /// Tree node id.
        id: String,
    },
    /// The device is finished; every device gets exactly one of these.
    Finished {
        /// Tree node id.
        id: String,
        /// What came of it.
        result: Box<DeviceReport>,
    },
}

/// The beginning of an answer, to see what the device said.
pub(super) fn first_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().take(ANSWER_LINES).collect();
    lines.join("\n").chars().take(600).collect()
}

/// Check what a device has written and store it.
fn keep(
    vault: &mut Vault,
    id: &str,
    host: &str,
    kind: ConfigKind,
    output: &str,
    now: i64,
) -> AppResult<DeviceReport> {
    if !vault.is_unlocked() {
        return Err(AppError::VaultClosed);
    }
    let text = zeroize::Zeroizing::new(kind.clean(output));
    let check = kind.check(&text);
    if check == ConfigState::NotConfig {
        return Ok(DeviceReport {
            state: "not_config",
            answer: Some(first_lines(&text)),
            ..DeviceReport::default()
        });
    }
    let node = parse_id(id)?;
    let tree = full_tree(vault)?;
    let new = NewConfig {
        node,
        name: tree.get(node).map_or(host, |node| &node.name),
        host,
        kind,
        text: &text,
    };
    let report = DeviceReport {
        cut: check == ConfigState::NoEnd,
        ..DeviceReport::default()
    };
    Ok(match vault.store_device_config(&new, now)? {
        StoredConfig::First(id) => DeviceReport {
            state: "first",
            version: Some(id),
            ..report
        },
        StoredConfig::Same(id) => DeviceReport {
            state: "same",
            version: Some(id),
            ..report
        },
        StoredConfig::Changed {
            id,
            before,
            added,
            removed,
        } => DeviceReport {
            state: "changed",
            version: Some(id),
            before: Some(before),
            added,
            removed,
            ..report
        },
    })
}

/// Store what the device `id` has written, or say why there is nothing to store.
pub(super) async fn report(
    id: String,
    host: String,
    kind: ConfigKind,
    result: HostResult,
    state: &AppState,
) -> DeviceReport {
    let failed = |state, answer, error| DeviceReport {
        state,
        answer,
        error,
        ..DeviceReport::default()
    };
    let ms = result.ms;
    let report = if result.state != "done" {
        failed(result.state, result.question, result.error)
    } else if result.truncated {
        failed("too_long", None, None)
    } else {
        let output = zeroize::Zeroizing::new(result.text);
        let now = jiff::Timestamp::now().as_second();
        with_vault(state.vault_slot(), move |vault| {
            keep(vault, &id, &host, kind, &output, now)
        })
        .await
        .unwrap_or_else(|err| failed("not_stored", None, Some(err)))
    };
    DeviceReport { ms, ..report }
}

/// Every stored configuration without its text, the newest first.
#[tauri::command]
pub async fn config_backup_list(state: State<'_, AppState>) -> AppResult<Vec<ConfigVersion>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.device_configs()?)).await
}

pub(super) fn text_of(vault: &Vault, id: Uuid) -> AppResult<zeroize::Zeroizing<String>> {
    vault
        .device_config_text(id)?
        .ok_or_else(|| AppError::Invalid("this configuration was deleted".into()))
}

/// Text of one configuration.
#[tauri::command]
pub async fn config_backup_text(id: Uuid, state: State<'_, AppState>) -> AppResult<String> {
    with_vault(state.vault_slot(), move |vault| {
        Ok(text_of(vault, id)?.to_string())
    })
    .await
}

/// What changed from one configuration to another.
#[tauri::command]
pub async fn config_backup_diff(
    old: Uuid,
    new: Uuid,
    state: State<'_, AppState>,
) -> AppResult<ConfigDiff> {
    let (kind, old, new) = with_vault(state.vault_slot(), move |vault| {
        let kind = vault
            .device_configs()?
            .into_iter()
            .find(|version| version.id == new)
            .map(|version| version.meta.kind)
            .ok_or_else(|| AppError::Invalid("this configuration was deleted".into()))?;
        Ok((kind, text_of(vault, old)?, text_of(vault, new)?))
    })
    .await?;
    // Without the vault: two large ones take a moment.
    Ok(tokio::task::spawn_blocking(move || diff_configs(kind, &old, &new)).await?)
}

/// Delete stored configurations.
#[tauri::command]
pub async fn config_backup_delete(ids: Vec<Uuid>, state: State<'_, AppState>) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        Ok(vault.delete_device_configs(&ids)?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection, ConnectionTree};
    use rustremote_crypto::SecretString;

    use super::*;

    #[test]
    fn an_answer_is_stored_or_shown() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = ConnectionTree::new();
        let id = tree
            .add_connection(None, "omurga", Connection::default())
            .unwrap();
        vault.save_tree(&tree).unwrap();
        let (node, kind) = (id.to_string(), ConfigKind::Juniper);
        let keep = |vault: &mut Vault, text: &str, now| {
            super::keep(vault, &node, "10.0.0.1", kind, text, now)
        };
        let refused = keep(&mut vault, "error: permission denied\n", 1).unwrap();
        assert_eq!(refused.state, "not_config");
        assert_eq!(refused.answer.as_deref(), Some("error: permission denied"));
        assert!(!vault.has_device_configs().unwrap());

        let text = "set version 20.4\nset system host-name omurga\n\n{master:0}";
        assert_eq!(keep(&mut vault, text, 2).unwrap().state, "first");
        assert_eq!(keep(&mut vault, text, 3).unwrap().state, "same");
        let text = text.replace("20.4", "21.4");
        let changed = keep(&mut vault, &text, 4).unwrap();
        assert_eq!(
            (changed.state, changed.added, changed.removed),
            ("changed", 1, 1)
        );
        let list = vault.device_configs().unwrap();
        assert_eq!((list.len(), list[0].meta.name.as_str()), (2, "omurga"));
        assert_eq!(list[0].node_id, id);

        vault.lock();
        assert!(matches!(
            keep(&mut vault, &text, 5),
            Err(AppError::VaultClosed)
        ));
    }
}
