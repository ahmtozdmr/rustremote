//! What devices are doing before and after a change, and what they are.
//!
//! The person confirms the devices and their kind; the commands come from here
//! and only read. The answers go into the vault as they came.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use rustremote_core::device_config::ConfigKind;
use rustremote_core::device_inventory::{inventory_commands, read_inventory, Inventory};
use rustremote_core::device_state::{compare_state, read_state, state_commands, TopicDiff};
use rustremote_core::NodeId;
use rustremote_proto_ssh::RunLimits;
use rustremote_storage::device_readings::{Answer, DeviceCheck, Phase, ReadDevice};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use uuid::Uuid;

use super::bulk_run::{on_every_host, ConfirmedHost, HostResult, ModeDto};
use super::config_backup::first_lines;
use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::team::full_tree;

/// A device the person has confirmed.
#[derive(Debug, Clone, Deserialize)]
pub struct ConfirmedDevice {
    id: String,
    host: String,
    port: u16,
    username: String,
    kind: ConfigKind,
}

impl ConfirmedDevice {
    /// The device as a host of a run that types `command`.
    fn with(&self, command: String) -> ConfirmedHost {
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

/// To find a device again when its host is finished.
fn by_id(devices: Vec<ConfirmedDevice>) -> Arc<HashMap<String, ConfirmedDevice>> {
    let pairs = devices
        .into_iter()
        .map(|device| (device.id.clone(), device));
    Arc::new(pairs.collect())
}

/// For all commands of one device together.
const LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(300),
    max_output: 4 * 1024 * 1024,
};
const MAX_NAME: usize = 200;

/// What the devices are read for.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Purpose {
    /// Before a change: starts a check.
    Before {
        /// Name of the check.
        name: String,
        /// Not a new one: devices that failed are read again for this one.
        check: Option<Uuid>,
    },
    /// After the change.
    After {
        /// The check.
        check: Uuid,
    },
    /// What the devices are.
    Inventory,
}

/// Where the answers go.
#[derive(Debug, Clone, Copy)]
enum Target {
    Check(Uuid, Phase),
    Inventory,
}

impl Target {
    fn commands(self, kind: ConfigKind) -> Vec<&'static str> {
        match self {
            Self::Check(..) => state_commands(kind).iter().map(|(_, c)| *c).collect(),
            Self::Inventory => inventory_commands(kind).to_vec(),
        }
    }
}

/// What came of one device.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadReport {
    /// `read`, `partly` (some commands were answered), `not_understood` (not
    /// stored), else why there is nothing: a state of a command on several hosts.
    state: &'static str,
    /// Why it ended early, as such a state.
    ended: Option<&'static str>,
    /// Commands that were answered.
    answered: usize,
    /// Commands whose answer was understood.
    understood: usize,
    /// Commands that were to be sent.
    asked: usize,
    /// The beginning of what was not understood, or what the device asked.
    answer: Option<String>,
    error: Option<AppError>,
    /// From connecting to the end.
    ms: u64,
}

/// Progress of a run.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ReadEvent {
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
        result: Box<ReadReport>,
    },
}

/// All answers one below the other.
fn joined(answers: &[Answer]) -> String {
    let texts: Vec<&str> = answers.iter().map(|(_, text)| text.as_str()).collect();
    texts.join("\n")
}

/// How many answers were understood, and the first one that was not.
fn understood(target: Target, kind: ConfigKind, answers: &[Answer]) -> (usize, Option<String>) {
    match target {
        Target::Inventory => {
            let text = joined(answers);
            let nothing = read_inventory(kind, &text) == Inventory::default();
            let count = if nothing { 0 } else { answers.len() };
            (count, nothing.then(|| first_lines(&text)))
        }
        Target::Check(..) => {
            let mut count = 0;
            let mut odd = None;
            for ((_, text), (topic, _)) in answers.iter().zip(state_commands(kind)) {
                let read = read_state(kind, *topic, text);
                if read.rows.is_empty() && !read.unread.is_empty() {
                    odd = odd.or_else(|| Some(first_lines(text)));
                } else {
                    count += 1;
                }
            }
            (count, odd.filter(|_| count == 0))
        }
    }
}

/// Store what a device has answered.
fn keep(
    vault: &mut Vault,
    device: &ConfirmedDevice,
    target: Target,
    parts: Vec<String>,
    now: i64,
) -> AppResult<ReadReport> {
    if !vault.is_unlocked() {
        return Err(AppError::VaultClosed);
    }
    let commands = target.commands(device.kind);
    let answers: Vec<Answer> = commands
        .iter()
        .map(|command| (*command).to_owned())
        .zip(parts)
        .collect();
    let (understood, answer) = understood(target, device.kind, &answers);
    let report = ReadReport {
        state: "read",
        answered: answers.len(),
        understood,
        asked: commands.len(),
        answer,
        ..ReadReport::default()
    };
    let node = parse_id(&device.id)?;
    let tree = full_tree(vault)?;
    let name = tree.get(node).map_or(&device.host, |node| &node.name);
    let read = |phase| ReadDevice {
        node_id: node,
        phase,
        taken_at: now,
        kind: device.kind,
        name: name.clone(),
        host: device.host.clone(),
    };
    match target {
        // Must not replace a good answer from before.
        Target::Inventory if understood == 0 => {
            return Ok(ReadReport {
                state: "not_understood",
                ..report
            })
        }
        Target::Inventory => vault.put_inventory(&read(Phase::Before), &answers, &tree)?,
        Target::Check(id, phase) => {
            if !vault.put_check_reading(id, &read(phase), &answers)? {
                return Err(AppError::Invalid("this check was deleted".into()));
            }
        }
    }
    Ok(report)
}

async fn report(
    device: ConfirmedDevice,
    target: Target,
    result: HostResult,
    state: &AppState,
) -> ReadReport {
    let ms = result.ms;
    let asked = target.commands(device.kind).len();
    let failed = |state, answer, error| ReadReport {
        state,
        asked,
        answer,
        error,
        ..ReadReport::default()
    };
    let ended = match result.state {
        "done" if result.truncated => Some("too_long"),
        "done" => None,
        other => Some(other),
    };
    // Half an answer would look as if the rest of the ports had gone.
    let mut parts = result.parts;
    parts.truncate(result.whole);
    let report = if parts.is_empty() {
        failed(ended.unwrap_or("too_long"), result.question, result.error)
    } else {
        let now = jiff::Timestamp::now().as_second();
        let kept = with_vault(state.vault_slot(), move |vault| {
            keep(vault, &device, target, parts, now)
        })
        .await;
        match kept {
            Ok(report) if report.state == "read" && ended.is_some() => ReadReport {
                state: "partly",
                ended,
                answer: result.question.or(report.answer),
                ..report
            },
            Ok(report) => report,
            Err(err) => failed("not_stored", None, Some(err)),
        }
    };
    ReadReport { ms, ..report }
}

/// Read the devices the person has confirmed, `parallel` at a time. Each result
/// comes as an event. Shares the one place with a command on several hosts and is
/// stopped like it. Gives the check, unless nothing was read for it.
#[tauri::command]
pub async fn device_read_start(
    purpose: Purpose,
    devices: Vec<ConfirmedDevice>,
    parallel: usize,
    on_event: Channel<ReadEvent>,
    app: AppHandle,
) -> AppResult<Option<Uuid>> {
    let state = app.state::<AppState>();
    let now = jiff::Timestamp::now().as_second();
    let target = match purpose {
        Purpose::Inventory => Target::Inventory,
        Purpose::After { check } => Target::Check(check, Phase::After),
        Purpose::Before {
            check: Some(check), ..
        } => Target::Check(check, Phase::Before),
        Purpose::Before { name, check: None } => {
            let name: String = name.trim().chars().take(MAX_NAME).collect();
            if name.is_empty() {
                return Err(AppError::Invalid("a check needs a name".into()));
            }
            let id = with_vault(state.vault_slot(), move |vault| {
                Ok(vault.add_device_check(&name, now)?)
            })
            .await?;
            Target::Check(id, Phase::Before)
        }
    };
    let hosts = devices
        .iter()
        .map(|device| device.with(target.commands(device.kind).join("\n")))
        .collect();
    tracing::info!("reading {} devices", devices.len());
    let devices = by_id(devices);
    let starts = on_event.clone();
    let started = move |id| starts.send(ReadEvent::Started { id }).is_ok();
    let for_results = app.clone();
    let finished = move |host: ConfirmedHost, result: HostResult| {
        let (app, on_event) = (for_results.clone(), on_event.clone());
        let device = devices.get(&host.id).cloned();
        async move {
            let Some(device) = device else { return };
            let id = device.id.clone();
            let state = app.state::<AppState>();
            let result = Box::new(report(device, target, result, &state).await);
            let _ = on_event.send(ReadEvent::Finished { id, result });
        }
    };
    let ran = on_every_host(hosts, parallel, LIMITS, &app, started, finished).await;
    let Target::Check(id, phase) = target else {
        return ran.map(|()| None);
    };
    let kept = phase == Phase::After
        || with_vault(state.vault_slot(), move |vault| {
            let checks = vault.device_checks()?;
            let kept = checks.iter().any(|c| c.id == id && !c.devices.is_empty());
            if !kept {
                vault.delete_device_check(id)?;
            }
            Ok(kept)
        })
        .await
        // Locked meanwhile: whatever was read is there.
        .unwrap_or(true);
    ran.map(|()| kept.then_some(id))
}

/// The kind each device was read as the last time, by node.
#[tauri::command]
pub async fn device_kinds(state: State<'_, AppState>) -> AppResult<HashMap<NodeId, ConfigKind>> {
    with_vault(state.vault_slot(), kinds).await
}

fn kinds(vault: &mut Vault) -> AppResult<HashMap<NodeId, ConfigKind>> {
    let mut all: Vec<(i64, NodeId, ConfigKind)> = Vec::new();
    for version in vault.device_configs()? {
        all.push((version.meta.checked_at, version.node_id, version.meta.kind));
    }
    let checks = vault.device_checks()?.into_iter().flat_map(|c| c.devices);
    for device in vault.inventory()?.into_iter().chain(checks) {
        all.push((device.taken_at, device.node_id, device.kind));
    }
    all.sort_by_key(|(at, ..)| *at);
    Ok(all
        .into_iter()
        .map(|(_, node, kind)| (node, kind))
        .collect())
}

/// The checks, the newest first.
#[tauri::command]
pub async fn device_check_list(state: State<'_, AppState>) -> AppResult<Vec<DeviceCheck>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.device_checks()?)).await
}

/// One device before and after a change.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compared {
    node_id: NodeId,
    name: String,
    host: String,
    kind: ConfigKind,
    /// When it was read, in Unix seconds.
    before: Option<i64>,
    after: Option<i64>,
    /// Every command of its kind.
    topics: Vec<TopicDiff>,
}

fn compared(vault: &Vault, id: Uuid) -> AppResult<Vec<Compared>> {
    let checks = vault.device_checks()?;
    let check = checks
        .into_iter()
        .find(|check| check.id == id)
        .ok_or_else(|| AppError::Invalid("this check was deleted".into()))?;
    let mut phases: BTreeMap<NodeId, Vec<ReadDevice>> = BTreeMap::new();
    for device in check.devices {
        phases.entry(device.node_id).or_default().push(device);
    }
    let mut all = Vec::new();
    for (node_id, devices) in phases {
        // Those of before come first and say what kind it is.
        let Some(first) = devices.first() else {
            continue;
        };
        let at = |phase| {
            devices
                .iter()
                .find(|d| d.phase == phase)
                .map(|d| d.taken_at)
        };
        let answers = |phase| -> AppResult<HashMap<String, String>> {
            let answers = vault.check_answers(id, node_id, phase)?;
            Ok(answers.unwrap_or_default().into_iter().collect())
        };
        let (before, after) = (answers(Phase::Before)?, answers(Phase::After)?);
        let topics = state_commands(first.kind)
            .iter()
            .map(|(topic, command)| {
                let of = |all: &HashMap<String, String>| all.get(*command).cloned();
                compare_state(
                    first.kind,
                    *topic,
                    command,
                    of(&before).as_deref(),
                    of(&after).as_deref(),
                )
            })
            .collect();
        all.push(Compared {
            node_id,
            name: first.name.clone(),
            host: first.host.clone(),
            kind: first.kind,
            before: at(Phase::Before),
            after: at(Phase::After),
            topics,
        });
    }
    Ok(all)
}

/// What is different after a change, device by device.
#[tauri::command]
pub async fn device_check_compare(
    id: Uuid,
    state: State<'_, AppState>,
) -> AppResult<Vec<Compared>> {
    with_vault(state.vault_slot(), move |vault| compared(vault, id)).await
}

/// What a device wrote for a check, as it came.
#[derive(Debug, Serialize)]
pub struct CheckOutput {
    before: Vec<Answer>,
    after: Vec<Answer>,
}

/// The commands and answers of one device, before and after.
#[tauri::command]
pub async fn device_check_output(
    id: Uuid,
    node: NodeId,
    state: State<'_, AppState>,
) -> AppResult<CheckOutput> {
    with_vault(state.vault_slot(), move |vault| {
        let of = |phase| vault.check_answers(id, node, phase);
        Ok(CheckOutput {
            before: of(Phase::Before)?.unwrap_or_default(),
            after: of(Phase::After)?.unwrap_or_default(),
        })
    })
    .await
}

/// Delete a check.
#[tauri::command]
pub async fn device_check_delete(id: Uuid, state: State<'_, AppState>) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.delete_device_check(id)?)
    })
    .await
}

/// A device of the inventory.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Known {
    #[serde(flatten)]
    device: ReadDevice,
    #[serde(flatten)]
    inventory: Inventory,
}

fn inventory(vault: &Vault) -> AppResult<Vec<Known>> {
    let tree = full_tree(vault)?;
    let mut all = Vec::new();
    for device in vault.inventory()? {
        if tree.get(device.node_id).is_none() {
            continue;
        }
        let answers = vault.inventory_answers(device.node_id)?.unwrap_or_default();
        all.push(Known {
            inventory: read_inventory(device.kind, &joined(&answers)),
            device,
        });
    }
    Ok(all)
}

/// Every device of the tree that was read for the inventory.
#[tauri::command]
pub async fn inventory_list(state: State<'_, AppState>) -> AppResult<Vec<Known>> {
    with_vault(state.vault_slot(), |vault| inventory(vault)).await
}

/// What a device wrote for the inventory, as it came.
#[tauri::command]
pub async fn inventory_output(node: NodeId, state: State<'_, AppState>) -> AppResult<Vec<Answer>> {
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.inventory_answers(node)?.unwrap_or_default())
    })
    .await
}

/// Take devices out of the inventory.
#[tauri::command]
pub async fn inventory_delete(nodes: Vec<NodeId>, state: State<'_, AppState>) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.delete_inventory(&nodes)?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use rustremote_core::device_state::{Compared as How, Topic};
    use rustremote_core::{Connection, ConnectionTree};
    use rustremote_crypto::SecretString;

    use super::*;

    fn vault() -> (Vault, ConfirmedDevice, NodeId) {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = ConnectionTree::new();
        let id = tree
            .add_connection(None, "omurga", Connection::default())
            .unwrap();
        vault.save_tree(&tree).unwrap();
        let device = serde_json::from_value(serde_json::json!({
            "id": id.to_string(), "host": "10.0.0.1", "port": 22,
            "username": "ops", "kind": "huawei",
        }));
        (vault, device.unwrap(), id)
    }

    fn parts(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn a_change_is_compared_command_by_command() {
        let (mut vault, device, id) = vault();
        let check = vault.add_device_check("gece", 1).unwrap();
        let ports = |two: &str| {
            format!("Interface   PHY   Protocol  InUti OutUti   inErrors  outErrors\nGE0/0/1   up    up   0%  0%  0  0\nGE0/0/2   {two}    {two}   0%  0%  0  0")
        };
        let before = Target::Check(check, Phase::Before);
        let up = parts(&[&ports("up"), "garip satir"]);
        let report = keep(&mut vault, &device, before, up, 2).unwrap();
        assert_eq!(
            (
                report.state,
                report.answered,
                report.understood,
                report.asked
            ),
            ("read", 2, 1, 6)
        );
        assert_eq!(report.answer, None, "one was understood");
        let after = Target::Check(check, Phase::After);
        keep(&mut vault, &device, after, parts(&[&ports("down")]), 3).unwrap();

        let [found] = compared(&vault, check).unwrap().try_into().unwrap();
        assert_eq!((found.before, found.after), (Some(2), Some(3)));
        assert_eq!(found.topics.len(), 6);
        assert_eq!(found.topics[0].topic, Topic::Interfaces);
        assert_eq!(found.topics[0].compared, How::Read);
        assert_eq!(found.topics[0].changes.len(), 1);
        assert!(found.topics[0].changes[0].worse);
        // Not read again: never said to be the same.
        assert_eq!(found.topics[1].compared, How::Missing);

        assert_eq!(kinds(&mut vault).unwrap()[&id], ConfigKind::Huawei);
        vault.delete_device_check(check).unwrap();
        assert!(compared(&vault, check).is_err());
        assert!(keep(&mut vault, &device, after, parts(&["x"]), 4).is_err());
    }

    #[test]
    fn an_answer_nobody_understands_does_not_replace_the_inventory() {
        let (mut vault, device, id) = vault();
        let error = "Error: Unrecognized command found at '^' position.";
        let mut read =
            |text: &str| keep(&mut vault, &device, Target::Inventory, parts(&[text]), 2).unwrap();
        let report = read(error);
        assert_eq!(report.state, "not_understood");
        assert_eq!(report.answer.as_deref(), Some(error));
        let version = "VRP (R) software, Version 5.170 (S5720 V200R011C10SPC600)\nHUAWEI S5720-28X-SI-AC Routing Switch uptime is 2 days";
        assert_eq!(read(version).state, "read");
        assert_eq!(read(error).state, "not_understood");
        let [known] = inventory(&vault).unwrap().try_into().unwrap();
        assert_eq!(
            (known.device.node_id, known.device.name.as_str()),
            (id, "omurga")
        );
        assert_eq!(
            known.inventory.version.as_deref(),
            Some("V200R011C10SPC600")
        );
        assert_eq!(known.inventory.uptime, Some(2 * 86_400));

        vault.save_tree(&ConnectionTree::new()).unwrap();
        assert!(inventory(&vault).unwrap().is_empty());
        vault.lock();
        assert!(matches!(
            keep(&mut vault, &device, Target::Inventory, parts(&[version]), 5),
            Err(AppError::VaultClosed)
        ));
    }
}
