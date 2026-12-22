//! Async TCP port reachability probes producing [`HealthReport`] results.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustremote_core::health::{HealthCheckConfig, HealthCheckKind, HealthReport, HealthStatus};
use rustremote_core::NodeId;
use tokio::net::TcpStream;

/// Reason reported when a probe got no answer in time.
pub const TIMED_OUT: &str = "connection timed out";

/// Probe whether `(host, port)` accepts a TCP connection within `timeout`.
pub async fn probe_tcp_port(
    node_id: NodeId,
    host: &str,
    port: u16,
    timeout: Duration,
) -> HealthReport {
    let start = Instant::now();
    let status = match tokio::time::timeout(timeout, TcpStream::connect((host, port))).await {
        Ok(Ok(_stream)) => {
            let latency_ms = start.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
            HealthStatus::Up { latency_ms }
        }
        Ok(Err(err)) => HealthStatus::Down {
            reason: err.to_string(),
        },
        Err(_) => HealthStatus::Down {
            reason: TIMED_OUT.into(),
        },
    };

    HealthReport {
        node_id,
        status,
        checked_at_unix_ms: now_unix_ms(),
    }
}

/// Execute the configured health check strategy for a node.
pub async fn probe_node(
    node_id: NodeId,
    host: &str,
    port: u16,
    cfg: &HealthCheckConfig,
) -> HealthReport {
    match cfg.kind {
        HealthCheckKind::Disabled => HealthReport {
            node_id,
            status: HealthStatus::Unknown,
            checked_at_unix_ms: now_unix_ms(),
        },
        HealthCheckKind::TcpPort => {
            probe_tcp_port(
                node_id,
                host,
                port,
                Duration::from_millis(u64::from(cfg.timeout_ms)),
            )
            .await
        }
        HealthCheckKind::Icmp => HealthReport {
            node_id,
            status: HealthStatus::Down {
                reason: "ICMP probe requires elevated privileges; use TcpPort".into(),
            },
            checked_at_unix_ms: now_unix_ms(),
        },
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{probe_node, probe_tcp_port};
    use rustremote_core::health::{HealthCheckConfig, HealthCheckKind, HealthStatus};
    use rustremote_core::NodeId;
    use std::time::Duration;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn tcp_probe_reports_up_for_listener_and_down_for_closed_port() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let node_id = NodeId::new();

        let up = probe_tcp_port(node_id, "127.0.0.1", port, Duration::from_secs(2)).await;
        assert_eq!(up.node_id, node_id);
        assert!(matches!(up.status, HealthStatus::Up { .. }));

        drop(listener);

        let down = probe_tcp_port(node_id, "127.0.0.1", port, Duration::from_secs(2)).await;
        assert!(matches!(down.status, HealthStatus::Down { .. }));
    }

    #[tokio::test]
    async fn disabled_probe_returns_unknown() {
        let cfg = HealthCheckConfig {
            kind: HealthCheckKind::Disabled,
            ..HealthCheckConfig::default()
        };
        let report = probe_node(NodeId::new(), "127.0.0.1", 22, &cfg).await;
        assert_eq!(report.status, HealthStatus::Unknown);
    }
}
