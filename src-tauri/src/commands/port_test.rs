//! TCP port test: which of a few ports of one host accept connections.

use std::time::Duration;

use rustremote_core::address::broken_ip;
use rustremote_core::health::HealthStatus;
use rustremote_core::ports::parse_ports;
use rustremote_core::NodeId;
use rustremote_proto_ssh::health::{probe_tcp_port, TIMED_OUT};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// Windows reports a refused connection only after about 2 s of retries, so a
/// shorter limit would show closed ports as timeouts.
const TIMEOUT: Duration = Duration::from_secs(3);

/// Outcome for one port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PortState {
    /// Accepted the connection.
    Open,
    /// Refused it (or the network said it is unreachable).
    Closed,
    /// No answer, typically a firewall.
    Timeout,
}

/// One tested port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortResult {
    /// TCP port.
    pub port: u16,
    /// Outcome.
    pub state: PortState,
    /// Connect time when open.
    pub latency_ms: Option<u32>,
    /// System message when closed.
    pub reason: Option<String>,
}

fn result_for(port: u16, status: HealthStatus) -> PortResult {
    let (state, latency_ms, reason) = match status {
        HealthStatus::Up { latency_ms } => (PortState::Open, Some(latency_ms), None),
        HealthStatus::Down { reason } if reason == TIMED_OUT => (PortState::Timeout, None, None),
        HealthStatus::Down { reason } => (PortState::Closed, None, Some(reason)),
        HealthStatus::Unknown => (PortState::Timeout, None, None),
    };
    PortResult {
        port,
        state,
        latency_ms,
        reason,
    }
}

/// Test every port in `ports` (`"22, 80, 8000-8010"`) of `host` at the same time.
#[tauri::command]
pub async fn port_test(host: String, ports: String) -> AppResult<Vec<PortResult>> {
    let ports = parse_ports(&ports)?;
    let host = host.trim().trim_matches(['[', ']']).to_owned();
    if host.is_empty() {
        return Err(AppError::Invalid("host is required".into()));
    }
    if broken_ip(&host) {
        return Err(AppError::BadIp);
    }
    // One clear error for a wrong name instead of "closed" on every port.
    let resolved = tokio::net::lookup_host((host.as_str(), ports[0]))
        .await
        .map(|mut found| found.next().is_some())
        .unwrap_or(false);
    if !resolved {
        return Err(AppError::HostNotFound(host));
    }
    let mut tasks = tokio::task::JoinSet::new();
    for port in ports.clone() {
        let host = host.clone();
        tasks.spawn(async move {
            let report = probe_tcp_port(NodeId::new(), &host, port, TIMEOUT).await;
            result_for(port, report.status)
        });
    }
    let mut results = Vec::with_capacity(ports.len());
    while let Some(done) = tasks.join_next().await {
        results.push(done?);
    }
    results.sort_by_key(|r| ports.iter().position(|p| *p == r.port));
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tests_ports_in_the_typed_order() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        let unused = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = unused.local_addr().unwrap().port();
        drop(unused);
        let results = port_test(" 127.0.0.1 ".into(), format!("{closed}, {open}, {closed}"))
            .await
            .unwrap();
        assert_eq!(
            results
                .iter()
                .map(|r| (r.port, r.state))
                .collect::<Vec<_>>(),
            [(closed, PortState::Closed), (open, PortState::Open)]
        );
        assert!(results[1].latency_ms.is_some());
        assert!(port_test("127.0.0.1".into(), "0".into()).await.is_err());
        assert!(port_test(" ".into(), "22".into()).await.is_err());
    }

    #[test]
    fn timeouts_are_not_closed_ports() {
        let down = |reason: &str| HealthStatus::Down {
            reason: reason.into(),
        };
        assert_eq!(result_for(1, down(TIMED_OUT)).state, PortState::Timeout);
        assert_eq!(result_for(1, down("refused")).state, PortState::Closed);
    }
}
