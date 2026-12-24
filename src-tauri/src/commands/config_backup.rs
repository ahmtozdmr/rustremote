//! Backup of the configurations of switches and firewalls, and what changed.
//!
//! The person confirms the devices and their kind; the command comes from here,
//! so nothing but the one reading command of that kind can be sent. The text
//! goes into the vault and not to the UI, which asks for one when it shows it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rustremote_core::device_config::{diff_configs, ConfigDiff, ConfigKind, ConfigState};
use rustremote_proto_ssh::RunLimits;
use rustremote_storage::device_configs::{ConfigVersion, NewConfig, StoredConfig};
use rustremote_storage::{StorageError, Vault};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use uuid::Uuid;

use super::bulk_run::{on_every_host, ConfirmedHost, HostResult, ModeDto};
use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::team::full_tree;

/// A large firewall takes a while, page by page.
const LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(600),
    max_output: 32 * 1024 * 1024,
};
/// Lines of an answer that is no configuration, to see what the device said.
const ANSWER_LINES: usize = 8;

/// A device the person has confirmed.
#[derive(Debug, Clone, Deserialize)]
pub struct ConfirmedDevice {
    pub(super) id: String,
    pub(super) host: String,
    port: u16,
    username: String,
    pub(super) kind: ConfigKind,
}

impl ConfirmedDevice {
    /// The device as a host of a run that types `command`.
    pub(super) fn with(&self, command: String) -> ConfirmedHost {
        ConfirmedHost {
            id: self.id.clone(),
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            command,
            mode: ModeDto::Shell,
        }
    }
}

/// What came of one device.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceReport {
    /// `first`, `same`, `changed`; else why there is no configuration:
    /// `not_config`, `too_long`, or a state of a command on several hosts.
    state: &'static str,
    /// The configuration that is the current one now.
    version: Option<Uuid>,
    /// The one it was compared with.
    before: Option<Uuid>,
    added: usize,
    removed: usize,
    /// The line a configuration ends with is missing.
    cut: bool,
    /// The beginning of an answer that is no configuration, or what was asked.
    answer: Option<String>,
    error: Option<AppError>,
    /// From connecting to the end.
    ms: u64,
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

/// To find a device again when its host is finished.
pub(super) fn by_id(devices: Vec<ConfirmedDevice>) -> Arc<HashMap<String, ConfirmedDevice>> {
    let pairs = devices
        .into_iter()
        .map(|device| (device.id.clone(), device));
    Arc::new(pairs.collect())
}

/// The beginning of an answer, to see what the device said.
pub(super) fn first_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().take(ANSWER_LINES).collect();
    lines.join("\n").chars().take(600).collect()
}

/// Check what a device has written and store it.
fn keep(
    vault: &mut Vault,
    device: &ConfirmedDevice,
    output: &str,
    now: i64,
) -> AppResult<DeviceReport> {
    if !vault.is_unlocked() {
        return Err(AppError::VaultClosed);
    }
    let text = zeroize::Zeroizing::new(device.kind.clean(output));
    let check = device.kind.check(&text);
    if check == ConfigState::NotConfig {
        return Ok(DeviceReport {
            state: "not_config",
            answer: Some(first_lines(&text)),
            ..DeviceReport::default()
        });
    }
    let node = parse_id(&device.id)?;
    let tree = full_tree(vault)?;
    let new = NewConfig {
        node,
        name: tree.get(node).map_or(&device.host, |node| &node.name),
        host: &device.host,
        kind: device.kind,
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

async fn report(device: ConfirmedDevice, result: HostResult, state: &AppState) -> DeviceReport {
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
        let now = chrono::Utc::now().timestamp();
        with_vault(state.vault_slot(), move |vault| {
            keep(vault, &device, &output, now)
        })
        .await
        .unwrap_or_else(|err| failed("not_stored", None, Some(err)))
    };
    DeviceReport { ms, ..report }
}

/// Read the configuration of the devices the person has confirmed, `parallel` at
/// a time, and store what changed. Each result comes as an event. Stopped like a
/// command on several hosts, with which it shares the one place.
#[tauri::command]
pub async fn config_backup_start(
    devices: Vec<ConfirmedDevice>,
    parallel: usize,
    on_event: Channel<ConfigBackupEvent>,
    app: AppHandle,
) -> AppResult<()> {
    let state = app.state::<AppState>();
    with_vault(state.vault_slot(), |vault| {
        // Said before anything is sent, not once per device after it.
        if vault.is_passwordless()? {
            return Err(StorageError::MasterPasswordRequired.into());
        }
        Ok(())
    })
    .await?;
    let hosts = devices
        .iter()
        .map(|device| device.with(device.kind.command().to_owned()))
        .collect();
    tracing::info!("backing up the configuration of {} devices", devices.len());
    let devices = by_id(devices);
    let starts = on_event.clone();
    let started = move |id| starts.send(ConfigBackupEvent::Started { id }).is_ok();
    let for_results = app.clone();
    let finished = move |host: ConfirmedHost, result: HostResult| {
        let (app, on_event) = (for_results.clone(), on_event.clone());
        let device = devices.get(&host.id).cloned();
        async move {
            let Some(device) = device else { return };
            let id = device.id.clone();
            let result = Box::new(report(device, result, &app.state::<AppState>()).await);
            let _ = on_event.send(ConfigBackupEvent::Finished { id, result });
        }
    };
    on_every_host(hosts, parallel, LIMITS, &app, started, finished).await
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
        let device = ConfirmedDevice {
            id: id.to_string(),
            host: "10.0.0.1".into(),
            port: 22,
            username: "ops".into(),
            kind: ConfigKind::Juniper,
        };
        let refused = keep(&mut vault, &device, "error: permission denied\n", 1).unwrap();
        assert_eq!(refused.state, "not_config");
        assert_eq!(refused.answer.as_deref(), Some("error: permission denied"));
        assert!(!vault.has_device_configs().unwrap());

        let text = "set version 20.4\nset system host-name omurga\n\n{master:0}";
        assert_eq!(keep(&mut vault, &device, text, 2).unwrap().state, "first");
        assert_eq!(keep(&mut vault, &device, text, 3).unwrap().state, "same");
        let text = text.replace("20.4", "21.4");
        let changed = keep(&mut vault, &device, &text, 4).unwrap();
        assert_eq!(
            (changed.state, changed.added, changed.removed),
            ("changed", 1, 1)
        );
        let list = vault.device_configs().unwrap();
        assert_eq!((list.len(), list[0].meta.name.as_str()), (2, "omurga"));
        assert_eq!(list[0].node_id, id);

        vault.lock();
        assert!(matches!(
            keep(&mut vault, &device, &text, 5),
            Err(AppError::VaultClosed)
        ));
    }
}
