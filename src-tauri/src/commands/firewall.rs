//! Two things asked of one firewall: which rule some traffic would hit, and the
//! packets it sees.
//!
//! The commands are made here and not in the UI. The UI shows them before they
//! go; one that differs from what was shown is not sent.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustremote_core::device_config::ConfigKind;
use rustremote_core::packet_capture::{starts_packet, Capture, CaptureRequest, Direction};
use rustremote_core::policy_lookup::{
    fortigate_rule, FirewallKind, PolicyAnswer, PolicyQuery, StoredRule,
};
use rustremote_proto_ssh::{Follow, RunLimits};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use tokio::sync::watch;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::bulk_run::{run_one, ConfirmedHost, HostResult, ModeDto};
use super::new_keys::once_asking;
use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState, KeptCapture};
use crate::team::full_tree;

/// One look into the rules.
const QUERY_LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(30),
    max_output: 256 * 1024,
};
/// Longest capture, whatever was typed.
const CAPTURE_SECS_MAX: u64 = 600;
/// Text of a capture: the most packets of usual size take about 35 MB.
const CAPTURE_TEXT_MAX: usize = 64 * 1024 * 1024;
/// How often the UI hears the number of packets.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Packets listed in the window; the file has all of them.
const LISTED: usize = 500;

/// The firewall as the person has confirmed it.
#[derive(Debug, Clone, Deserialize)]
pub struct Firewall {
    id: String,
    host: String,
    port: u16,
    username: String,
}

/// Send `command` to the one firewall. `sent` is when that began, in Unix
/// microseconds: a question about its SSH key can come before.
async fn ask(
    firewall: &Firewall,
    command: String,
    limits: RunLimits,
    follow: Option<Follow>,
    stop: watch::Receiver<bool>,
    sent: &AtomicU64,
    app: &AppHandle,
) -> AppResult<HostResult> {
    let state = app.state::<AppState>();
    let tree = with_vault(state.vault_slot(), |vault| full_tree(vault)).await?;
    let host = ConfirmedHost {
        id: firewall.id.clone(),
        host: firewall.host.clone(),
        port: firewall.port,
        username: firewall.username.clone(),
        command,
        mode: ModeDto::Shell,
    };
    let tree = Arc::new(tree);
    once_asking(app, &stop, || {
        let now = jiff::Timestamp::now().as_microsecond().unsigned_abs();
        sent.store(now, Ordering::SeqCst);
        run_one(&host, &tree, limits, stop.clone(), follow.clone(), &state)
    })
    .await
}

/// `command` as made here, if it is the one the person has seen.
fn confirmed(command: String, shown: &str) -> AppResult<String> {
    if command == shown {
        Ok(command)
    } else {
        Err(AppError::Invalid("not the command that was shown".into()))
    }
}

/// The command that asks which rule `query` hits. Connects to nothing.
#[tauri::command]
pub fn firewall_query_command(kind: FirewallKind, query: PolicyQuery) -> AppResult<String> {
    Ok(kind.command(&query)?)
}

/// A rule out of the stored configuration of the firewall.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleFromBackup {
    #[serde(flatten)]
    rule: StoredRule,
    /// When the configuration was last found to be like this, Unix time.
    checked_at: i64,
}

/// What came of a question.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    /// How it ended, like a command on several hosts.
    state: &'static str,
    /// What the firewall says, if it answered.
    answer: Option<PolicyAnswer>,
    /// Its own words.
    text: String,
    /// What it asked instead of answering.
    question: Option<String>,
    /// FortiGate only names the number; the rest is looked up here.
    stored: Option<RuleFromBackup>,
}

/// The rule as the newest complete backup of this firewall has it.
fn stored_rule(
    vault: &Vault,
    node: &str,
    vdom: &str,
    rule: &str,
) -> AppResult<Option<RuleFromBackup>> {
    let node = parse_id(node)?;
    let newest = vault.device_configs()?.into_iter().find(|version| {
        version.node_id == node
            && version.meta.kind == ConfigKind::Fortigate
            && version.meta.complete
    });
    let Some(version) = newest else {
        return Ok(None);
    };
    let text = vault.device_config_text(version.id)?;
    Ok(text
        .and_then(|text| fortigate_rule(&text, vdom, rule))
        .map(|rule| RuleFromBackup {
            rule,
            checked_at: version.meta.checked_at,
        }))
}

/// Ask a firewall which rule `query` hits. No traffic is sent.
#[tauri::command]
pub async fn firewall_query_run(
    firewall: Firewall,
    kind: FirewallKind,
    query: PolicyQuery,
    command: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<QueryResult> {
    let command = confirmed(kind.command(&query)?, &command)?;
    let (_running, stop) = state.start_firewall_run().ok_or(AppError::FirewallBusy)?;
    tracing::info!("asking a firewall for the rule of some traffic");
    let result = ask(
        &firewall,
        command,
        QUERY_LIMITS,
        None,
        stop,
        &AtomicU64::new(0),
        &app,
    )
    .await?;
    let answer = (result.state == "done").then(|| kind.read(&result.text));
    let rule = answer.as_ref().and_then(|answer| answer.rule.clone());
    let stored = match rule {
        Some(rule) if kind == FirewallKind::Fortigate => {
            let looked_up = with_vault(state.vault_slot(), move |vault| {
                stored_rule(vault, &firewall.id, &query.vdom, &rule)
            });
            // Only an addition: the answer counts without it.
            looked_up.await.unwrap_or_else(|err| {
                tracing::warn!("the rule was not looked up: {err}");
                None
            })
        }
        _ => None,
    };
    Ok(QueryResult {
        state: result.state,
        answer,
        text: result.text,
        question: result.question,
        stored,
    })
}

/// The command of a capture. Connects to nothing.
#[tauri::command]
pub fn capture_command(request: CaptureRequest) -> AppResult<String> {
    Ok(request.command()?)
}

/// One packet for the list.
#[derive(Debug, Serialize)]
pub struct ListedPacket {
    /// Microseconds since 1970.
    at: u64,
    interface: String,
    direction: Option<Direction>,
    summary: String,
}

/// What came of a capture.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureResult {
    /// How it ended, like a command on several hosts.
    state: &'static str,
    /// To save it; none without packets.
    id: Option<Uuid>,
    /// Packets in the file.
    packets: usize,
    /// The first of them.
    listed: Vec<ListedPacket>,
    /// Packets left out because they were not readable.
    broken: usize,
    /// Packets in the file whose end is missing.
    cut: usize,
    /// Lost by the count of the firewall.
    dropped: u64,
    /// The text was longer than what is kept.
    truncated: bool,
    /// What was not understood, as it came.
    other: Vec<String>,
    question: Option<String>,
}

/// Pass the number of packets on until the capture is over.
async fn tell_progress(mut seen: watch::Receiver<usize>, on_packets: Channel<usize>) {
    while seen.changed().await.is_ok() {
        let count = *seen.borrow_and_update();
        if on_packets.send(count).is_err() {
            return;
        }
        tokio::time::sleep(PROGRESS_EVERY).await;
    }
}

/// Capture packets on a FortiGate. They are kept until they are saved, cleared
/// or replaced, and never written to disk before that.
#[tauri::command]
pub async fn capture_run(
    firewall: Firewall,
    request: CaptureRequest,
    seconds: u64,
    command: String,
    on_packets: Channel<usize>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<CaptureResult> {
    let command = confirmed(request.command()?, &command)?;
    let (_running, stop) = state.start_firewall_run().ok_or(AppError::FirewallBusy)?;
    state.capture().take();
    tracing::info!("capturing packets on a firewall");
    let limits = RunLimits {
        timeout: Duration::from_secs(seconds.clamp(1, CAPTURE_SECS_MAX)),
        max_output: CAPTURE_TEXT_MAX,
    };
    let (count, seen) = watch::channel(0);
    tokio::spawn(tell_progress(seen, on_packets));
    let follow = Follow {
        counts: starts_packet,
        count,
    };
    let sent = AtomicU64::new(0);
    let started = Instant::now();
    let result = ask(&firewall, command, limits, Some(follow), stop, &sent, &app).await?;
    let (ended, truncated) = (result.state, result.truncated);
    let text = Zeroizing::new(result.text);
    let interface = request.interface.trim().to_owned();
    // Thousands of packets take a moment.
    let (capture, file) = tokio::task::spawn_blocking(move || {
        let capture = Capture::read(&text, &interface, sent.into_inner());
        let file = Zeroizing::new(capture.pcapng());
        (capture, file)
    })
    .await?;
    tracing::info!(
        "{} packets captured in {} s",
        capture.packets.len(),
        started.elapsed().as_secs()
    );
    let mut id = None;
    if !capture.packets.is_empty() {
        // Locked meanwhile: nothing may stay behind.
        let open = with_vault(state.vault_slot(), |vault| Ok(vault.is_unlocked())).await?;
        if !open {
            return Err(AppError::VaultClosed);
        }
        let kept = KeptCapture {
            id: Uuid::new_v4(),
            file,
            saved: None,
        };
        id = Some(kept.id);
        *state.capture() = Some(kept);
    }
    Ok(CaptureResult {
        state: ended,
        id,
        packets: capture.packets.len(),
        broken: capture.broken,
        cut: capture.cut(),
        dropped: capture.dropped,
        truncated,
        listed: capture
            .packets
            .into_iter()
            .take(LISTED)
            .map(|packet| ListedPacket {
                at: packet.at,
                interface: packet.interface,
                direction: packet.direction,
                summary: packet.summary,
            })
            .collect(),
        other: capture.other,
        question: result.question,
    })
}

fn gone() -> AppError {
    AppError::Invalid("these packets are not kept any more".into())
}

/// Write the packets to a file the person chose.
#[tauri::command]
pub async fn capture_save(id: Uuid, path: String, state: State<'_, AppState>) -> AppResult<()> {
    let file = match &*state.capture() {
        Some(kept) if kept.id == id => kept.file.clone(),
        _ => return Err(gone()),
    };
    let target = path.clone();
    tokio::task::spawn_blocking(move || crate::private_files::write(target, &*file))
        .await?
        .map_err(|err| AppError::Io(err.to_string()))?;
    if let Some(kept) = state.capture().as_mut().filter(|kept| kept.id == id) {
        kept.saved = Some(path.into());
    }
    Ok(())
}

/// Open the file just saved with the program Windows has for it (Wireshark).
#[tauri::command]
pub fn capture_open(id: Uuid, state: State<'_, AppState>) -> AppResult<()> {
    let path = match &*state.capture() {
        Some(kept) if kept.id == id => kept.saved.clone(),
        _ => None,
    };
    crate::shell::open(path.ok_or_else(gone)?)
}

/// Forget the packets.
#[tauri::command]
pub fn capture_clear(state: State<'_, AppState>) {
    state.capture().take();
}

/// Stop what runs on the firewall.
#[tauri::command]
pub fn firewall_stop(state: State<'_, AppState>) {
    state.stop_firewall_run();
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection, ConnectionTree};
    use rustremote_crypto::SecretString;
    use rustremote_storage::device_configs::NewConfig;

    use super::*;

    #[test]
    fn only_the_command_that_was_shown_is_sent() {
        assert!(confirmed("show a".into(), "show a").is_ok());
        assert!(confirmed("show a".into(), "show b").is_err());
    }

    #[test]
    fn the_number_of_a_rule_gets_its_name_from_the_backup() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = ConnectionTree::new();
        let node = tree
            .add_connection(None, "fw", Connection::default())
            .unwrap();
        vault.save_tree(&tree).unwrap();
        let id = node.to_string();
        assert!(stored_rule(&vault, &id, "", "7").unwrap().is_none());
        let text = "config system global\nend\nconfig firewall policy\n    edit 7\n        set name \"web\"\n        set action accept\n    next\nend";
        let new = NewConfig {
            node,
            name: "fw",
            host: "10.0.0.1",
            kind: ConfigKind::Fortigate,
            text,
        };
        vault.store_device_config(&new, 5).unwrap();
        let found = stored_rule(&vault, &id, "", "7").unwrap().unwrap();
        assert_eq!(found.rule.name.as_deref(), Some("web"));
        assert_eq!(
            (found.rule.action.as_str(), found.checked_at),
            ("accept", 5)
        );
        assert!(stored_rule(&vault, &id, "", "8").unwrap().is_none());
    }
}
