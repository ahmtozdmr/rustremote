//! One command on several SSH hosts, with a result per host.
//!
//! The UI sends the hosts and texts the person has confirmed. A host whose
//! address or user differs from that by now is left out, and nothing is asked
//! while it runs: what needs a person fails and says so. Only hosts with a new
//! SSH key wait for one question at the end, see `new_keys.rs`.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustremote_core::Protocol;
use rustremote_proto_ssh::{
    Follow, ProtoSshError, RunEnd, RunLimits, RunMode, RunOutput, SshSession,
};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use tokio::sync::watch;

use super::new_keys::{each_asking, NewKey};
use super::terminal::{connect_unattended, unattended, SshPlan};
use crate::error::{AppError, AppResult};
use crate::jump::Asking;
use crate::state::{with_vault, AppState};
use crate::target::{resolve_node, Endpoint};
use crate::team::{full_tree, FullTree};

/// Hosts worked on at the same time, at most.
const PARALLEL_MAX: usize = 20;
/// Longest time for the command on one host.
const TIMEOUT_MAX: u64 = 3600;
/// Connecting and logging in; a login that hangs must not hold a place.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);
/// Beyond the limit of the command: opening the channel and the first prompt.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a stopped run may take to hand over what it has read.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// Text kept per host.
const OUTPUT_MAX: usize = 256 * 1024;

/// A host as the person sees it before confirming.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedHost {
    /// Tree node id.
    pub id: String,
    /// Address the command will go to.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// User it runs as; empty if none is stored.
    pub username: String,
    /// Why it cannot run there, as an error code; `None` if it can.
    pub problem: Option<&'static str>,
}

fn planned(vault: &Vault, tree: &FullTree, id: String) -> AppResult<PlannedHost> {
    let endpoint = match resolve_node(vault, tree, id.clone()) {
        Err(
            err @ (AppError::DeviceChoice { .. }
            | AppError::TeamDomain(_)
            | AppError::TeamAddress { .. }
            | AppError::TeamFirstUse(_)
            | AppError::TeamPlain),
        ) => {
            return Ok(PlannedHost {
                id,
                host: String::new(),
                port: 0,
                username: String::new(),
                problem: Some(err.code()),
            })
        }
        other => other?,
    };
    let (host, port) = (endpoint.host.clone(), endpoint.port);
    let username = endpoint.username.clone().unwrap_or_default();
    let problem = unattended(endpoint, vault).err().map(|err| err.code());
    Ok(PlannedHost {
        id,
        host,
        port,
        username,
        problem,
    })
}

/// Look up where a command would go and as whom. Connects to nothing.
#[tauri::command]
pub async fn bulk_run_plan(
    ids: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<Vec<PlannedHost>> {
    with_vault(state.vault_slot(), move |vault| {
        let tree = full_tree(vault)?;
        ids.into_iter()
            .map(|id| planned(vault, &tree, id))
            .collect()
    })
    .await
}

/// How the command gets to a host.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeDto {
    /// Find out from the server.
    Auto,
    /// Run it directly.
    Exec,
    /// Type it on the command line of a device.
    Shell,
}

/// A host the person has confirmed, with the text for it. No `Debug`: the text
/// may hold a secret.
#[derive(Clone, Deserialize)]
pub struct ConfirmedHost {
    pub(super) id: String,
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) username: String,
    pub(super) command: String,
    pub(super) mode: ModeDto,
}

impl ConfirmedHost {
    fn is(&self, endpoint: &Endpoint) -> bool {
        endpoint.protocol == Protocol::Ssh
            && endpoint.host == self.host
            && endpoint.port == self.port
            && endpoint.username.as_deref().unwrap_or_default() == self.username
    }
}

/// What came of one host.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostResult {
    /// `done`, `timeout`, `stopped`, `question`, `closed`, `no_prompt`,
    /// `skipped` (stopped before it was sent) or `error` (it was not sent).
    pub(super) state: &'static str,
    /// Exit code; network devices give none.
    code: Option<u32>,
    pub(super) text: String,
    pub(super) truncated: bool,
    /// Typed on the command line of a device.
    shell: bool,
    /// What the device asked.
    pub(super) question: Option<String>,
    pub(super) error: Option<AppError>,
    /// From connecting to the end.
    pub(super) ms: u64,
    /// Output of each typed line, for callers that send several.
    #[serde(skip)]
    pub(super) parts: Vec<String>,
    /// How many of them, from the first, have nothing missing.
    #[serde(skip)]
    pub(super) whole: usize,
    /// Name in the prompt of a device.
    #[serde(skip)]
    pub(super) device: Option<String>,
}

impl HostResult {
    pub(super) fn without_output(state: &'static str, error: Option<AppError>) -> Self {
        Self {
            state,
            code: None,
            text: String::new(),
            truncated: false,
            shell: false,
            question: None,
            error,
            ms: 0,
            parts: Vec::new(),
            whole: 0,
            device: None,
        }
    }
}

impl From<RunOutput> for HostResult {
    fn from(output: RunOutput) -> Self {
        let (state, code, question) = match output.end {
            RunEnd::Done(code) => ("done", code, None),
            RunEnd::Timeout => ("timeout", None, None),
            RunEnd::Stopped => ("stopped", None, None),
            RunEnd::Question(text) => ("question", None, Some(text)),
            RunEnd::Closed => ("closed", None, None),
            RunEnd::NoPrompt => ("no_prompt", None, None),
        };
        Self {
            code,
            text: output.text,
            truncated: output.truncated,
            shell: output.shell,
            question,
            parts: output.parts,
            whole: output.whole,
            device: output.device,
            ..Self::without_output(state, None)
        }
    }
}

/// Progress of a run.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BulkRunEvent {
    /// The host's turn has come.
    Started {
        /// Tree node id.
        id: String,
    },
    /// The host is finished; every host gets exactly one of these.
    Finished {
        /// Tree node id.
        id: String,
        /// What came of it.
        result: Box<HostResult>,
    },
}

/// The login is looked up when the host's turn comes: locking the vault stops
/// the rest, and passwords are not kept for hosts that wait.
async fn plan_for(
    host: &ConfirmedHost,
    tree: &Arc<FullTree>,
    state: &AppState,
) -> AppResult<SshPlan> {
    let (host, tree) = (host.clone(), Arc::clone(tree));
    with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        let endpoint = resolve_node(vault, &tree, host.id.clone())?;
        if !host.is(&endpoint) {
            return Err(AppError::HostChanged);
        }
        unattended(endpoint, vault)
    })
    .await
}

/// Send one host its command. With `follow` it prints until it is told to end.
pub(super) async fn run_one(
    host: &ConfirmedHost,
    tree: &Arc<FullTree>,
    limits: RunLimits,
    stop: watch::Receiver<bool>,
    follow: Option<Follow>,
    state: &AppState,
) -> AppResult<HostResult> {
    let connect = async {
        let plan = plan_for(host, tree, state).await?;
        let host = plan.reach(Asking::Later, state).await?;
        in_time(connect_unattended(host, state)).await
    };
    run_on(connect, host, limits, stop, follow).await
}

/// Give a login up that hangs.
pub(super) async fn in_time(
    connect: impl Future<Output = AppResult<SshSession>>,
) -> AppResult<SshSession> {
    tokio::time::timeout(LOGIN_TIMEOUT, connect)
        .await
        .map_err(|_| ProtoSshError::Timeout)?
}

/// Send the command of `host` over the session that `connect` gives.
pub(super) async fn run_on(
    connect: impl Future<Output = AppResult<SshSession>>,
    host: &ConfirmedHost,
    limits: RunLimits,
    mut stop: watch::Receiver<bool>,
    follow: Option<Follow>,
) -> AppResult<HostResult> {
    let stopping = stop.clone();
    let session = tokio::select! {
        _ = stop.wait_for(|stop| *stop) => {
            return Ok(HostResult::without_output("skipped", None));
        }
        session = connect => session?,
    };
    let mode = match host.mode {
        ModeDto::Auto => RunMode::Auto,
        ModeDto::Exec => RunMode::Exec,
        ModeDto::Shell => RunMode::Shell,
    };
    // A server that stops answering must not hold the run, and with it the
    // automatic lock of the vault, for ever.
    let run = async {
        match follow {
            Some(follow) => {
                session
                    .capture(&host.command, limits, stopping, follow)
                    .await
            }
            None => session.run(&host.command, mode, limits, stopping).await,
        }
    };
    let output = tokio::select! {
        output = run => output.map(HostResult::from),
        () = tokio::time::sleep(limits.timeout + ANSWER_TIMEOUT) => {
            Ok(HostResult::without_output("timeout", None))
        }
        () = async {
            let _ = stop.wait_for(|stop| *stop).await;
            tokio::time::sleep(STOP_TIMEOUT).await;
        } => Ok(HostResult::without_output("stopped", None)),
    };
    let _ = tokio::time::timeout(Duration::from_secs(1), session.disconnect()).await;
    Ok(output?)
}

fn check(hosts: &[ConfirmedHost]) -> AppResult<()> {
    let mut seen = std::collections::HashSet::new();
    if hosts.is_empty() || !hosts.iter().all(|h| seen.insert(&h.id)) {
        return Err(AppError::Invalid("every host once, at least one".into()));
    }
    if hosts.iter().any(|h| h.command.trim().is_empty()) {
        return Err(AppError::Invalid("the command is empty".into()));
    }
    Ok(())
}

/// Send every host its command, `parallel` at a time, and hand over what came
/// of it. Ends when every host is finished. `started` says whether anybody still
/// wants to know; if not, the rest is left out.
pub(super) async fn on_every_host<S, F, Fut>(
    hosts: Vec<ConfirmedHost>,
    parallel: usize,
    limits: RunLimits,
    app: &AppHandle,
    started: S,
    finished: F,
) -> AppResult<()>
where
    S: Fn(String) -> bool + Clone + Send + 'static,
    F: Fn(ConfirmedHost, HostResult) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    check(&hosts)?;
    let state = app.state::<AppState>();
    let (_running, stop) = state.start_bulk_run().ok_or(AppError::BulkRunBusy)?;
    let tree = with_vault(state.vault_slot(), |vault| full_tree(vault)).await?;
    let tree = Arc::new(tree);
    let run = move |app: AppHandle, host: ConfirmedHost, stop: watch::Receiver<bool>| {
        let (tree, started) = (Arc::clone(&tree), started.clone());
        async move {
            let state = app.state::<AppState>();
            if *stop.borrow() {
                return HostResult::without_output("skipped", None);
            }
            if !started(host.id.clone()) {
                // Nobody sees the results any more.
                state.stop_bulk_run();
            }
            timed(run_one(&host, &tree, limits, stop, None, &state)).await
        }
    };
    let done = move |_app: AppHandle, host, result| finished(host, result);
    each_asking(hosts, parallel, app, &stop, run, NewKey::of, done).await;
    Ok(())
}

/// The result of one host with the time it took.
pub(super) async fn timed(run: impl Future<Output = AppResult<HostResult>>) -> HostResult {
    let start = Instant::now();
    let mut result = run
        .await
        .unwrap_or_else(|err| HostResult::without_output("error", Some(err)));
    result.ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    result
}

/// Do `work` for every item, `parallel` at a time.
pub(super) async fn each<T, W, Fut>(
    items: Vec<T>,
    parallel: usize,
    app: &AppHandle,
    stop: &watch::Receiver<bool>,
    work: W,
) where
    T: Send + 'static,
    W: Fn(AppHandle, T, watch::Receiver<bool>) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let places = parallel.clamp(1, PARALLEL_MAX).min(items.len());
    let waiting = Arc::new(Mutex::new(VecDeque::from(items)));
    let mut workers = tokio::task::JoinSet::new();
    for _ in 0..places {
        let (app, stop, work, waiting) = (
            app.clone(),
            stop.clone(),
            work.clone(),
            Arc::clone(&waiting),
        );
        workers.spawn(async move {
            loop {
                let next = waiting
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .pop_front();
                let Some(item) = next else { break };
                work(app.clone(), item, stop.clone()).await;
            }
        });
    }
    while workers.join_next().await.is_some() {}
}

/// Run a command on the hosts the person has confirmed, `parallel` at a time.
/// Returns when every host is finished; each result comes as an event.
#[tauri::command]
pub async fn bulk_run_start(
    hosts: Vec<ConfirmedHost>,
    parallel: usize,
    timeout_secs: u64,
    on_event: Channel<BulkRunEvent>,
    app: AppHandle,
) -> AppResult<()> {
    let limits = RunLimits {
        timeout: Duration::from_secs(timeout_secs.clamp(1, TIMEOUT_MAX)),
        max_output: OUTPUT_MAX,
    };
    // Never the command: it may hold a secret.
    tracing::info!("running a command on {} hosts", hosts.len());
    let starts = on_event.clone();
    let started = move |id| starts.send(BulkRunEvent::Started { id }).is_ok();
    let finished = move |host: ConfirmedHost, result| {
        let _ = on_event.send(BulkRunEvent::Finished {
            id: host.id,
            result: Box::new(result),
        });
        std::future::ready(())
    };
    on_every_host(hosts, parallel, limits, &app, started, finished).await
}

/// Stop the run: hosts that wait are left out, running ones are cut off.
#[tauri::command]
pub fn bulk_run_stop(state: State<'_, AppState>) {
    state.stop_bulk_run();
}

/// Write the results as the UI made them (CSV or text) to a file the person chose.
#[tauri::command]
pub async fn bulk_run_save(path: String, content: String) -> AppResult<()> {
    tokio::task::spawn_blocking(move || crate::private_files::write(path, content))
        .await?
        .map_err(|err| AppError::Io(err.to_string()))
}

#[cfg(test)]
mod tests {
    use rustremote_core::settings::{CredentialRef, Settings};
    use rustremote_core::{Connection, Inheritable};
    use rustremote_crypto::SecretString;

    use super::*;
    use crate::team::{combine, Prefs};

    #[test]
    fn the_plan_says_where_it_goes_and_what_is_missing() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let cref = CredentialRef("own:a".into());
        vault
            .put_credential(&cref, &SecretString::new("pw"))
            .unwrap();
        let mut tree = rustremote_core::ConnectionTree::new();
        let mut add = |name: &str, protocol, credential: Option<CredentialRef>| {
            let settings = Settings {
                protocol: Inheritable::Value(protocol),
                username: Inheritable::Value(Some("root".into())),
                credential: Inheritable::Value(credential),
                ..Settings::default()
            };
            let connection = Connection {
                host: format!("{name}.example"),
                settings,
                ..Connection::default()
            };
            tree.add_connection(None, name, connection)
                .unwrap()
                .to_string()
        };
        let ready = add("a", Protocol::Ssh, Some(cref.clone()));
        let locked_out = add("b", Protocol::Ssh, None);
        let other = add("c", Protocol::Rdp, Some(cref));

        let tree = combine(tree, Vec::new(), &Prefs::default()).unwrap();
        let a = planned(&vault, &tree, ready.clone()).unwrap();
        assert_eq!(
            (a.host.as_str(), a.port, a.username.as_str(), a.problem),
            ("a.example", 22, "root", None)
        );
        let b = planned(&vault, &tree, locked_out).unwrap();
        assert_eq!(b.problem, Some("password_required"));
        assert_eq!(
            planned(&vault, &tree, other).unwrap().problem,
            Some("invalid")
        );

        // Only exactly what was confirmed is accepted.
        let confirmed = |host: &str, username: &str| ConfirmedHost {
            id: ready.clone(),
            host: host.into(),
            port: 22,
            username: username.into(),
            command: "uptime".into(),
            mode: ModeDto::Auto,
        };
        let endpoint = resolve_node(&vault, &tree, ready.clone()).unwrap();
        assert!(confirmed("a.example", "root").is(&endpoint));
        assert!(!confirmed("b.example", "root").is(&endpoint));
        assert!(!confirmed("a.example", "admin").is(&endpoint));

        assert!(check(&[confirmed("a", "root")]).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&[confirmed("a", "root"), confirmed("a", "root")]).is_err());
    }
}
