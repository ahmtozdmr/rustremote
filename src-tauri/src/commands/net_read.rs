//! Tables of switches and firewalls: ports, neighbours, MAC and ARP tables.
//!
//! The person confirms the devices and their kind; the commands come from
//! [`rustremote_core::net_tables`], so nothing but its reading ones can be
//! sent. What the devices say is only kept by the UI, and only in memory.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rustremote_core::net_tables::{read_tables, DeviceTables, NetKind, NetScope};
use rustremote_proto_ssh::RunLimits;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::AppHandle;

use super::bulk_run::{on_every_host, ConfirmedHost, HostResult, ModeDto};
use crate::error::{AppError, AppResult};

/// For all commands of a device together. A core switch has long tables.
const LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(300),
    max_output: 16 * 1024 * 1024,
};

/// What one kind of device is sent.
#[derive(Debug, Serialize)]
pub struct KindCommands {
    kind: NetKind,
    /// To see the ports of a device.
    ports: Vec<&'static str>,
    /// To find out where something is plugged in.
    #[serde(rename = "where")]
    places: Vec<&'static str>,
}

/// The commands of every kind, to show them before anything is sent.
#[tauri::command]
pub fn net_read_commands() -> Vec<KindCommands> {
    let lines = |kind: NetKind, scope| {
        kind.reads(scope)
            .into_iter()
            .map(|(_, line)| line)
            .collect()
    };
    NetKind::ALL
        .into_iter()
        .map(|kind| KindCommands {
            kind,
            ports: lines(kind, NetScope::Ports),
            places: lines(kind, NetScope::Where),
        })
        .collect()
}

/// A device the person has confirmed.
#[derive(Debug, Clone, Deserialize)]
pub struct ConfirmedDevice {
    id: String,
    host: String,
    port: u16,
    username: String,
    kind: NetKind,
}

/// What came of one device.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetReport {
    /// As for a command on several hosts; `done` may still hold refused commands.
    state: &'static str,
    /// The output was too long, the rest is missing.
    truncated: bool,
    /// What the device asked instead of answering.
    question: Option<String>,
    error: Option<AppError>,
    /// The name the device has given itself.
    device: Option<String>,
    /// `None` if it was not reached.
    tables: Option<DeviceTables>,
    /// From connecting to the end.
    ms: u64,
}

/// Progress of a reading.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum NetReadEvent {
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
        result: Box<NetReport>,
    },
}

fn report(kind: NetKind, scope: NetScope, result: HostResult) -> NetReport {
    let ended = result.state == "done" && !result.truncated;
    let tables = (!result.parts.is_empty()).then(|| read_tables(kind, scope, &result.parts, ended));
    NetReport {
        state: result.state,
        truncated: result.truncated,
        question: result.question,
        error: result.error,
        device: result.device,
        tables,
        ms: result.ms,
    }
}

/// Read the tables of the devices the person has confirmed, `parallel` at a
/// time. Each result comes as an event. Stopped like a command on several hosts,
/// with which it shares the one place.
#[tauri::command]
pub async fn net_read_start(
    devices: Vec<ConfirmedDevice>,
    scope: NetScope,
    parallel: usize,
    on_event: Channel<NetReadEvent>,
    app: AppHandle,
) -> AppResult<()> {
    let hosts = devices
        .iter()
        .map(|device| ConfirmedHost {
            id: device.id.clone(),
            host: device.host.clone(),
            port: device.port,
            username: device.username.clone(),
            command: device
                .kind
                .reads(scope)
                .iter()
                .map(|(_, line)| *line)
                .collect::<Vec<_>>()
                .join("\n"),
            mode: ModeDto::Shell,
        })
        .collect();
    tracing::info!("reading the tables of {} devices", devices.len());
    let kinds: HashMap<String, NetKind> = devices.into_iter().map(|d| (d.id, d.kind)).collect();
    let kinds = Arc::new(kinds);
    let starts = on_event.clone();
    let started = move |id| starts.send(NetReadEvent::Started { id }).is_ok();
    let finished = move |host: ConfirmedHost, result: HostResult| {
        let (on_event, kinds) = (on_event.clone(), kinds.clone());
        async move {
            let Some(kind) = kinds.get(&host.id).copied() else {
                return;
            };
            // A long table takes a moment.
            let read = tokio::task::spawn_blocking(move || report(kind, scope, result)).await;
            let result = Box::new(read.unwrap_or_else(|err| NetReport {
                state: "error",
                truncated: false,
                question: None,
                error: Some(AppError::Io(err.to_string())),
                device: None,
                tables: None,
                ms: 0,
            }));
            let _ = on_event.send(NetReadEvent::Finished {
                id: host.id,
                result,
            });
        }
    };
    on_every_host(hosts, parallel, LIMITS, &app, started, finished).await
}
