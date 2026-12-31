//! The way to a host, router by router, shown in the app itself.

use rustremote_core::address::broken_ip;
use rustremote_core::Protocol;
use rustremote_proto_ssh::trace::{trace, End, Event, Failure};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::State;

use super::tree::probe_address;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// News of a trace for the UI.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraceNews {
    /// What is traced: the host without the rest of a web address, and its IP.
    Address { host: String, address: String },
    /// One answer, or none.
    Answer {
        hop: u8,
        question: u8,
        from: Option<String>,
        ms: Option<f64>,
        last: bool,
    },
    /// The name of an address.
    Name { address: String, name: String },
    /// All answers are in: `reached`, `blocked` or `lost`.
    End { how: &'static str },
    /// There is no trace: `no_name`, `only_ipv6` or `cannot_ping`.
    Failed { why: &'static str },
}

impl TraceNews {
    fn new(host: &str, event: Event) -> Self {
        match event {
            Event::Address(address) => Self::Address {
                host: host.to_owned(),
                address: address.to_string(),
            },
            Event::Answer {
                hop,
                question,
                from,
                time,
                last,
            } => Self::Answer {
                hop,
                question,
                from: from.map(|ip| ip.to_string()),
                ms: time.map(|time| time.as_secs_f64() * 1000.0),
                last,
            },
            Event::Name(address, name) => Self::Name {
                address: address.to_string(),
                name,
            },
            Event::End(end) => Self::End {
                how: match end {
                    End::Reached => "reached",
                    End::Blocked => "blocked",
                    End::Lost => "lost",
                },
            },
            Event::Failed(why) => Self::Failed {
                why: match why {
                    Failure::NameNotFound => "no_name",
                    Failure::OnlyIpv6 => "only_ipv6",
                    Failure::CannotPing => "cannot_ping",
                },
            },
        }
    }
}

/// Trace the way to a host. There is one trace at a time: a new one ends the
/// one before. Not async, so that starts and stops take effect in their order.
#[tauri::command]
pub fn trace_start(
    protocol: Protocol,
    host: String,
    on_news: Channel<TraceNews>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    if broken_ip(&host) {
        return Err(AppError::BadIp);
    }
    let (host, _) = probe_address(protocol, host.trim(), protocol.default_port())?;
    if host.is_empty() {
        return Err(AppError::Invalid("host is required".into()));
    }
    let task = tauri::async_runtime::spawn(async move {
        // Ends by itself when the window is gone.
        let send = |event| on_news.send(TraceNews::new(&host, event)).is_ok();
        trace(&host, send).await;
    });
    state.set_trace(Some(task.inner().abort_handle()));
    Ok(())
}

/// Stop the running trace.
#[tauri::command]
pub fn trace_stop(state: State<'_, AppState>) {
    state.set_trace(None);
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::time::Duration;

    use super::*;

    #[test]
    fn news_reach_the_ui_as_it_reads_them() {
        let json = |event| serde_json::to_value(TraceNews::new("fw", event)).unwrap();
        let ip = Ipv4Addr::new(192, 0, 2, 1);
        assert_eq!(
            json(Event::Address(ip)),
            serde_json::json!({"kind": "address", "host": "fw", "address": "192.0.2.1"})
        );
        assert_eq!(
            json(Event::Answer {
                hop: 2,
                question: 1,
                from: Some(ip),
                time: Some(Duration::from_micros(1500)),
                last: true,
            }),
            serde_json::json!({"kind": "answer", "hop": 2, "question": 1, "from": "192.0.2.1", "ms": 1.5, "last": true})
        );
        assert_eq!(
            json(Event::Name(ip, "gw".into())),
            serde_json::json!({"kind": "name", "address": "192.0.2.1", "name": "gw"})
        );
        assert_eq!(json(Event::End(End::Lost))["how"], "lost");
        assert_eq!(json(Event::Failed(Failure::OnlyIpv6))["why"], "only_ipv6");
    }
}
