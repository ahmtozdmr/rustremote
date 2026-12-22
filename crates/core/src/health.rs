//! Pure health-check configuration and reporting types (no clock or network I/O).

use serde::{Deserialize, Serialize};

use crate::NodeId;

/// Probe strategy used to monitor host reachability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthCheckKind {
    /// Health checking is disabled for this node.
    #[default]
    Disabled,
    /// Periodic ICMP echo (ping) probe.
    Icmp,
    /// Periodic TCP port connect probe.
    TcpPort,
}

/// Configuration for periodic health checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthCheckConfig {
    /// Probe strategy to execute.
    pub kind: HealthCheckKind,
    /// Seconds between consecutive probes.
    pub interval_secs: u32,
    /// Per-probe timeout in milliseconds.
    pub timeout_ms: u32,
}

impl Default for HealthCheckConfig {
    fn default() -> Self {
        Self {
            kind: HealthCheckKind::Disabled,
            interval_secs: 30,
            timeout_ms: 2000,
        }
    }
}

/// Observed health state of a connection node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    /// No check has completed yet.
    #[default]
    Unknown,
    /// Host responded within timeout.
    Up {
        /// Measured round-trip latency in milliseconds.
        latency_ms: u32,
    },
    /// Host failed to respond or refused connection.
    Down {
        /// Short human-readable failure reason.
        reason: String,
    },
}

/// Timestamped health-check result produced by a runtime prober.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    /// Target connection node.
    pub node_id: NodeId,
    /// Outcome of the probe.
    pub status: HealthStatus,
    /// Unix timestamp in milliseconds when the check completed.
    pub checked_at_unix_ms: u64,
}
