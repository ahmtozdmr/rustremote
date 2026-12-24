//! Live monitoring: asks chosen hosts every few seconds whether they answer.
//!
//! The pace is kept here and not in the UI, whose timers almost stop while the
//! window is minimized.

use std::time::Duration;

use rustremote_core::Protocol;
use rustremote_proto_ssh::monitor::{watch, Answer, Method, Packet, Sample, MAX_SIZE};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::State;

use super::tree::probe_address;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Most hosts watched at the same time.
const MAX_HOSTS: usize = 250;
/// Pause between the first questions of two hosts, so that not all go out at once.
const STAGGER: Duration = Duration::from_millis(15);

/// A host to watch.
#[derive(Debug, Deserialize)]
pub struct MonitorHost {
    id: String,
    protocol: Protocol,
    host: String,
    port: Option<u16>,
}

/// What a ping carries.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorPacket {
    size: u16,
    dont_fragment: bool,
}

/// One answer, or none.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSample {
    /// Id given by the UI.
    id: String,
    /// When it was asked (ms since 1970).
    at: u64,
    /// The device answered.
    ok: bool,
    /// Time until the answer; none if it only refused the connection.
    ms: Option<u32>,
    /// `ping` or `port`.
    by: &'static str,
    /// The name has no address.
    no_name: bool,
    /// The ping does not fit through a line on the way.
    too_big: bool,
}

impl MonitorSample {
    fn new(id: String, sample: Sample) -> Self {
        let time = match sample.answer {
            Answer::Yes(time) => time,
            Answer::No | Answer::TooBig | Answer::NameNotFound => None,
        };
        Self {
            id,
            at: sample.at_ms,
            ok: matches!(sample.answer, Answer::Yes(_)),
            ms: time.map(|time| u32::try_from(time.as_millis()).unwrap_or(u32::MAX)),
            by: match sample.method {
                Method::Ping => "ping",
                Method::Port => "port",
            },
            no_name: sample.answer == Answer::NameNotFound,
            too_big: sample.answer == Answer::TooBig,
        }
    }
}

/// Watch these hosts until [`monitor_stop`]. One that is watched already starts
/// again with the new pace and packet. Not async, so that starts and stops take
/// effect in their order.
#[tauri::command]
pub fn monitor_start(
    hosts: Vec<MonitorHost>,
    every_secs: u64,
    packet: MonitorPacket,
    on_sample: Channel<MonitorSample>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let every = Duration::from_secs(every_secs);
    if packet.size > MAX_SIZE {
        return Err(AppError::Invalid(format!("at most {MAX_SIZE} bytes")));
    }
    let packet = Packet {
        size: packet.size,
        dont_fragment: packet.dont_fragment,
    };
    let mut targets = Vec::with_capacity(hosts.len());
    for MonitorHost {
        id,
        protocol,
        host,
        port,
    } in hosts
    {
        let port = port.unwrap_or_else(|| protocol.default_port());
        let (host, port) = probe_address(protocol, host.trim(), port)?;
        if host.is_empty() {
            return Err(AppError::Invalid("host is required".into()));
        }
        targets.push((id, host, port));
    }
    let mut running = state.monitors();
    let new = targets
        .iter()
        .filter(|(id, ..)| !running.contains_key(id))
        .count();
    if running.len() + new > MAX_HOSTS {
        return Err(AppError::MonitorFull);
    }
    tracing::info!("live monitoring of {} hosts", targets.len());
    for (n, (id, host, port)) in targets.into_iter().enumerate() {
        let on_sample = on_sample.clone();
        let own = id.clone();
        let task = tauri::async_runtime::spawn(async move {
            tokio::time::sleep(STAGGER * u32::try_from(n).unwrap_or(0)).await;
            // Ends by itself when the window is gone.
            let send = |s| on_sample.send(MonitorSample::new(own.clone(), s)).is_ok();
            watch(&host, port, every, packet, send).await;
        });
        if let Some(old) = running.insert(id, task.inner().abort_handle()) {
            old.abort();
        }
    }
    Ok(())
}

/// Stop watching these hosts, or all without a list.
#[tauri::command]
pub fn monitor_stop(ids: Option<Vec<String>>, state: State<'_, AppState>) {
    let mut running = state.monitors();
    match ids {
        Some(ids) => {
            for task in ids.iter().filter_map(|id| running.remove(id)) {
                task.abort();
            }
        }
        None => running.drain().for_each(|(_, task)| task.abort()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_reach_the_ui_in_camel_case() {
        let sample = |answer| {
            let sample = Sample {
                at_ms: 5,
                method: Method::Port,
                answer,
            };
            serde_json::to_value(MonitorSample::new("n".into(), sample)).unwrap()
        };
        assert_eq!(
            sample(Answer::Yes(Some(Duration::from_micros(1900)))),
            serde_json::json!({"id": "n", "at": 5, "ok": true, "ms": 1, "by": "port", "noName": false, "tooBig": false})
        );
        assert_eq!(sample(Answer::Yes(None))["ms"], serde_json::Value::Null);
        assert_eq!(sample(Answer::NameNotFound)["noName"], true);
        assert_eq!(sample(Answer::No)["ok"], false);
        assert_eq!(sample(Answer::TooBig)["tooBig"], true);
    }
}
