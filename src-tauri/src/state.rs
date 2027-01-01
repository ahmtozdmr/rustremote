//! Shared application state: vault handle and active session registry.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rustremote_core::bulk::BulkUndo;
use rustremote_core::windows_services::ServerError;
use rustremote_proto_rdp::EmbeddedRdpSession;
use rustremote_proto_serial::SerialTerminal;
use rustremote_proto_ssh::services::Access;
use rustremote_proto_ssh::transfer::Gate;
use rustremote_proto_ssh::{
    CancelFlag, DockerAccess, Partial, SftpClient, SpeedLimit, SshSession, SshTerminal,
    TransferControl,
};
use rustremote_proto_tftp::Stop;
use rustremote_proto_vnc::VncSession;
use rustremote_storage::Vault;
use tokio::sync::{oneshot, watch, Mutex as AsyncMutex};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::commands::docker::{DockerHost, DockerShell};
use crate::commands::linux_services::LinuxServer;
use crate::commands::native_rdp::NativeTabs;
use crate::commands::smb_files::OpenHosts;
use crate::commands::tab_window::TabWindows;
use crate::commands::terminal::TerminalPrompt;
use crate::commands::virtualization::Kept;
use crate::commands::web::{Proxies, WebTabs};
use crate::commands::windows_server::WindowsServer;
use crate::error::{AppError, AppResult};
use crate::jump::Jumps;
use crate::rdp_files::SharedFiles;
use crate::session_log::TerminalLog;
use crate::terminal_output::TerminalOutput;
use crate::vnc_clipboard::VncClipboard;

/// Longest wait at the end of the program for a service that is being restarted.
const SERVICE_LIMIT: Duration = Duration::from_secs(90);

/// Graphical remote desktop backend of a tab.
#[derive(Clone)]
pub enum DisplayHandle {
    /// Embedded IronRDP session.
    Rdp {
        /// The connection.
        session: EmbeddedRdpSession,
        /// Whether its tab is the one on the screen: only then does the server
        /// hear of what is copied on this computer. `None` = no shared clipboard.
        shown: Option<Arc<AtomicBool>>,
    },
    /// Embedded VNC session.
    Vnc {
        /// The connection.
        session: VncSession,
        /// `None` = no shared clipboard.
        clipboard: Option<VncClipboard>,
    },
}

/// What a terminal tab types into.
#[derive(Clone)]
pub enum TabTerminal {
    /// Shell of an SSH server.
    Ssh(SshTerminal),
    /// Device on a serial port.
    Serial(SerialTerminal),
}

impl TabTerminal {
    /// Send what was typed.
    pub async fn send(&self, bytes: &[u8]) -> AppResult<()> {
        match self {
            Self::Ssh(terminal) => Ok(terminal.send(bytes).await?),
            Self::Serial(terminal) => Ok(terminal.send(bytes)?),
        }
    }

    /// Tell the other side the size of the window. A serial line cannot carry it.
    pub async fn resize(&self, cols: u32, rows: u32) -> AppResult<()> {
        match self {
            Self::Ssh(terminal) => Ok(terminal.resize(cols, rows).await?),
            Self::Serial(_) => Ok(()),
        }
    }

    async fn close(&self) {
        match self {
            Self::Ssh(terminal) => {
                let _ = terminal.close().await;
            }
            Self::Serial(terminal) => terminal.close().await,
        }
    }
}

/// An active tab and the protocol resources it owns.
pub struct SessionEntry {
    /// Terminal backend (SSH and serial tabs).
    pub terminal: Option<TabTerminal>,
    /// What `terminal` is connected to and what it asks for (SSH tabs).
    pub prompt: Option<Arc<TerminalPrompt>>,
    /// Log file switch of `terminal`.
    pub log: Option<Arc<TerminalLog>>,
    /// Output of `terminal`, on its way to the window that shows it.
    pub output: Option<Arc<TerminalOutput>>,
    /// Remote desktop backend (RDP / VNC tabs).
    pub display: Option<DisplayHandle>,
    /// SSH session (multiplexes the terminal and SFTP), if any.
    pub ssh: Option<Arc<SshSession>>,
    /// SFTP client opened over `ssh`, if the panel was opened.
    pub sftp: Option<Arc<SftpClient>>,
    /// Shell in a container, which outlives its terminal unless it is ended.
    pub docker: Option<DockerShell>,
}

impl SessionEntry {
    /// Close every resource owned by this entry.
    pub async fn shutdown(self) {
        if let Some(output) = &self.output {
            output.close();
        }
        if let Some(sftp) = &self.sftp {
            let _ = sftp.close().await;
        }
        if let Some(terminal) = &self.terminal {
            terminal.close().await;
        }
        match &self.display {
            Some(DisplayHandle::Rdp { session: rdp, .. }) => {
                let _ = rdp.disconnect().await;
            }
            Some(DisplayHandle::Vnc { session: vnc, .. }) => {
                let _ = vnc.disconnect().await;
            }
            None => {}
        }
        if let Some(ssh) = &self.ssh {
            if let Some(shell) = &self.docker {
                shell.end(ssh).await;
            }
            let _ = ssh.disconnect().await;
        }
    }
}

/// Global state managed by Tauri.
#[derive(Default)]
pub struct AppState {
    vault: Arc<Mutex<Option<Vault>>>,
    sessions: AsyncMutex<HashMap<Uuid, SessionEntry>>,
    docker_hosts: Mutex<HashMap<Uuid, DockerHost>>,
    docker_tickets: Mutex<HashMap<Uuid, Zeroizing<String>>>,
    linux_servers: Mutex<HashMap<Uuid, LinuxServer>>,
    backup: AsyncMutex<()>,
    web_tabs: AsyncMutex<WebTabs>,
    native_tabs: AsyncMutex<NativeTabs>,
    rdp_files: SharedFiles,
    smb_hosts: Mutex<OpenHosts>,
    windows_servers: Mutex<HashMap<Uuid, Arc<WindowsServer>>>,
    /// Held to read while a service is started or stopped.
    services_at_work: Arc<tokio::sync::RwLock<()>>,
    tab_windows: Mutex<TabWindows>,
    transfers: Mutex<HashMap<String, CancelFlag>>,
    sftp_jobs: Mutex<HashMap<String, SftpJob>>,
    sftp_speed: SpeedLimit,
    questions: Mutex<HashMap<Uuid, AnswerSender>>,
    new_keys: Mutex<HashMap<Uuid, oneshot::Sender<bool>>>,
    bulk_undo: Mutex<Option<BulkUndo>>,
    bulk_run: Mutex<Option<watch::Sender<bool>>>,
    daily_run: Mutex<Option<watch::Sender<bool>>>,
    firewall_run: Mutex<Option<watch::Sender<bool>>>,
    capture: Mutex<Option<KeptCapture>>,
    inventory: Mutex<Option<(Uuid, Kept)>>,
    log_search: Arc<AtomicU64>,
    team: AsyncMutex<()>,
    team_problems: Mutex<HashMap<Uuid, TeamProblem>>,
    monitors: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    trace: Mutex<Option<tokio::task::AbortHandle>>,
    tftp: Mutex<Option<watch::Sender<Stop>>>,
    tunnels: Mutex<HashMap<Uuid, watch::Sender<bool>>>,
    jumps: Jumps,
    web_proxies: AsyncMutex<Proxies>,
}

/// A transfer in the queue of the UI. It outlives the connections it needs and
/// may consist of many files.
#[derive(Default)]
struct SftpJob {
    gate: Gate,
    /// What files that lost their connection have left, by the UI's name for them.
    partials: HashMap<String, Partial>,
}

/// Why the last look at the store of a team list failed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TeamProblem {
    /// Error code.
    pub code: &'static str,
    /// Error text.
    pub message: String,
}

/// Where the answers to the questions of an SSH login go.
pub type AnswerSender = oneshot::Sender<Vec<Zeroizing<String>>>;

/// A running SFTP transfer; dropping it forgets the transfer's id.
pub struct RunningTransfer<'a> {
    transfers: &'a Mutex<HashMap<String, CancelFlag>>,
    id: String,
    /// Cancelled by [`AppState::cancel_transfer`].
    pub cancel: CancelFlag,
}

impl Drop for RunningTransfer<'_> {
    fn drop(&mut self) {
        lock_transfers(self.transfers).remove(&self.id);
    }
}

fn lock_transfers(
    slot: &Mutex<HashMap<String, CancelFlag>>,
) -> MutexGuard<'_, HashMap<String, CancelFlag>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where a run that can be stopped is noted; one at a time.
type RunSlot = Mutex<Option<watch::Sender<bool>>>;

/// A command running on several hosts, or a question to a firewall; dropping it
/// lets the next one start.
pub struct RunGuard<'a>(&'a RunSlot);

impl Drop for RunGuard<'_> {
    fn drop(&mut self) {
        lock_run(self.0).take();
    }
}

fn lock_run(slot: &RunSlot) -> MutexGuard<'_, Option<watch::Sender<bool>>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Claim the one place of `slot`. The receiver turns `true` when the run is to
/// stop; `None` while another one is there.
fn start_run(slot: &RunSlot) -> Option<(RunGuard<'_>, watch::Receiver<bool>)> {
    let mut place = lock_run(slot);
    if place.is_some() {
        return None;
    }
    let (tx, rx) = watch::channel(false);
    *place = Some(tx);
    Some((RunGuard(slot), rx))
}

fn stop_run(slot: &RunSlot) {
    if let Some(stop) = lock_run(slot).as_ref() {
        stop.send_replace(true);
    }
}

/// Packets of a firewall that are not in a file yet. They hold real traffic.
pub struct KeptCapture {
    /// Told to the UI with the result.
    pub id: Uuid,
    /// The file as it will be written.
    pub file: Zeroizing<Vec<u8>>,
    /// Where it was written to.
    pub saved: Option<std::path::PathBuf>,
}

impl AppState {
    /// Claim the one place for a command on several hosts. The receiver turns
    /// `true` when it is to stop; `None` while another one runs.
    pub fn start_bulk_run(&self) -> Option<(RunGuard<'_>, watch::Receiver<bool>)> {
        start_run(&self.bulk_run)
    }

    /// Keep the place for the answer to a question about new SSH keys.
    pub fn ask_new_keys(&self, id: Uuid) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        self.new_keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, tx);
        rx
    }

    /// Hand the answer over, if somebody still waits for it.
    pub fn answer_new_keys(&self, id: Uuid, trust: bool) {
        let waiting = self
            .new_keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&id);
        if let Some(waiting) = waiting {
            let _ = waiting.send(trust);
        }
    }

    /// Connections to jump servers.
    pub fn jumps(&self) -> &Jumps {
        &self.jumps
    }

    /// Proxies of the web tabs behind jump servers.
    pub fn web_proxies(&self) -> &AsyncMutex<Proxies> {
        &self.web_proxies
    }

    /// Stop the command running on several hosts, if there is one.
    pub fn stop_bulk_run(&self) {
        stop_run(&self.bulk_run);
    }

    /// The same for the daily backup of device configurations. It has a place of
    /// its own: nobody has to wait for something that started by itself.
    pub fn start_daily_run(&self) -> Option<(RunGuard<'_>, watch::Receiver<bool>)> {
        start_run(&self.daily_run)
    }

    /// Stop the daily backup, if it runs.
    pub fn stop_daily_run(&self) {
        stop_run(&self.daily_run);
    }

    /// The same for the one question or capture on a firewall.
    pub fn start_firewall_run(&self) -> Option<(RunGuard<'_>, watch::Receiver<bool>)> {
        start_run(&self.firewall_run)
    }

    /// Stop the question or capture on a firewall, if there is one.
    pub fn stop_firewall_run(&self) {
        stop_run(&self.firewall_run);
    }

    /// The packets that wait to be saved.
    pub fn capture(&self) -> MutexGuard<'_, Option<KeptCapture>> {
        self.capture
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Hosts of the live monitoring by the id the UI gave them.
    pub fn monitors(&self) -> MutexGuard<'_, HashMap<String, tokio::task::AbortHandle>> {
        self.monitors
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Make this the running route trace; an earlier one is stopped.
    pub fn set_trace(&self, new: Option<tokio::task::AbortHandle>) {
        let mut running = self
            .trace
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(old) = std::mem::replace(&mut *running, new) {
            old.abort();
        }
    }

    fn lock_tftp(&self) -> MutexGuard<'_, Option<watch::Sender<Stop>>> {
        self.tftp
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Claim the one place for a file server; `None` while another one runs.
    /// [`Self::tftp_ended`] gives it back.
    pub fn start_tftp(&self) -> Option<watch::Receiver<Stop>> {
        let mut slot = self.lock_tftp();
        if slot.is_some() {
            return None;
        }
        let (tx, rx) = watch::channel(Stop::No);
        *slot = Some(tx);
        Some(rx)
    }

    /// Stop the file server, if there is one. A stop is never taken back.
    pub fn stop_tftp(&self, how: Stop) {
        if let Some(stop) = self.lock_tftp().as_ref() {
            let next = how.max(*stop.borrow());
            stop.send_replace(next);
        }
    }

    /// The file server has closed its port.
    pub fn tftp_ended(&self) {
        self.lock_tftp().take();
    }

    fn lock_tunnels(&self) -> MutexGuard<'_, HashMap<Uuid, watch::Sender<bool>>> {
        self.tunnels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Claim the place of the port forwarding `id`. The receiver turns `true` when
    /// it is to close; `None` while it is open. [`Self::tunnel_ended`] gives it back.
    pub fn start_tunnel(&self, id: Uuid) -> Option<watch::Receiver<bool>> {
        match self.lock_tunnels().entry(id) {
            Entry::Occupied(_) => None,
            Entry::Vacant(place) => {
                let (tx, rx) = watch::channel(false);
                place.insert(tx);
                Some(rx)
            }
        }
    }

    /// Close the port forwarding `id`, also while it still logs in.
    pub fn stop_tunnel(&self, id: Uuid) {
        if let Some(stop) = self.lock_tunnels().get(&id) {
            stop.send_replace(true);
        }
    }

    /// The port forwarding `id` is closed.
    pub fn tunnel_ended(&self, id: Uuid) {
        self.lock_tunnels().remove(&id);
    }

    /// Start a search in the session logs and stop the one before it. The result
    /// tells whether this one has been stopped in turn.
    pub fn start_log_search(&self) -> impl Fn() -> bool + Send + 'static {
        let latest = Arc::clone(&self.log_search);
        let own = latest.fetch_add(1, Ordering::Relaxed) + 1;
        move || latest.load(Ordering::Relaxed) != own
    }

    /// Shared handle to the vault slot (used from `spawn_blocking`).
    pub fn vault_slot(&self) -> Arc<Mutex<Option<Vault>>> {
        Arc::clone(&self.vault)
    }

    /// Remember how to take the last change to several hosts back.
    pub fn set_bulk_undo(&self, undo: Option<BulkUndo>) {
        *self
            .bulk_undo
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = undo;
    }

    /// The last change to several hosts, if it can still be taken back.
    pub fn bulk_undo(&self) -> Option<BulkUndo> {
        self.bulk_undo
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Keep the inventory shown in the import window.
    pub fn set_inventory(&self, inventory: Option<(Uuid, Kept)>) {
        *self
            .inventory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = inventory;
    }

    /// The inventory `id`, unless another one was read since.
    pub fn inventory(&self, id: Uuid) -> Option<Kept> {
        let kept = self
            .inventory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (known, inventory) = kept.as_ref()?;
        (*known == id).then(|| inventory.clone())
    }

    /// Held while an automatic or "back up now" run writes its file.
    pub fn backup_guard(&self) -> &AsyncMutex<()> {
        &self.backup
    }

    /// Held while a team list is read from or written to its store.
    pub fn team_guard(&self) -> &AsyncMutex<()> {
        &self.team
    }

    /// Problems of the team lists, by list.
    pub fn team_problems(&self) -> MutexGuard<'_, HashMap<Uuid, TeamProblem>> {
        self.team_problems
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Files copied in one embedded RDP tab, on offer for the others.
    pub fn rdp_files(&self) -> &SharedFiles {
        &self.rdp_files
    }

    /// Native RDP tabs; locked while one is opened or closed.
    pub fn native_tabs(&self) -> &AsyncMutex<NativeTabs> {
        &self.native_tabs
    }

    /// SSH tabs that are in a window of their own.
    pub fn tab_windows(&self) -> MutexGuard<'_, TabWindows> {
        self.tab_windows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Embedded web tabs; locked while one is opened or closed.
    pub fn web_tabs(&self) -> &AsyncMutex<WebTabs> {
        &self.web_tabs
    }

    /// Register a transfer under the id chosen by the UI.
    pub fn start_transfer(&self, id: String) -> RunningTransfer<'_> {
        let cancel = lock_transfers(&self.transfers)
            .entry(id.clone())
            .or_default()
            .clone();
        RunningTransfer {
            transfers: &self.transfers,
            id,
            cancel,
        }
    }

    fn sftp_jobs(&self) -> MutexGuard<'_, HashMap<String, SftpJob>> {
        self.sftp_jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What acts on a file of `job`, and what an earlier attempt has left of it.
    pub fn sftp_control(
        &self,
        job: &str,
        part: &str,
        cancel: &CancelFlag,
    ) -> (TransferControl, Option<Partial>) {
        let mut jobs = self.sftp_jobs();
        let job = jobs.entry(job.to_owned()).or_default();
        let control = TransferControl {
            cancel: cancel.clone(),
            gate: job.gate.clone(),
            limit: self.sftp_speed.clone(),
        };
        (control, job.partials.remove(part))
    }

    /// Keep what is left of a file of `job` for the next attempt. Returns it if the
    /// job was given up in the meantime.
    pub fn keep_partial(&self, job: &str, part: String, partial: Partial) -> Option<Partial> {
        match self.sftp_jobs().get_mut(job) {
            Some(job) => {
                job.partials.insert(part, partial);
                None
            }
            None => Some(partial),
        }
    }

    /// Hold back a transfer or let it go on.
    pub fn pause_sftp_job(&self, job: String, paused: bool) {
        self.sftp_jobs()
            .entry(job)
            .or_default()
            .gate
            .set_paused(paused);
    }

    /// Forget a transfer. Returns what is left of its files.
    pub fn end_sftp_job(&self, job: &str) -> Vec<Partial> {
        let job = self.sftp_jobs().remove(job);
        job.map(|job| job.partials.into_values().collect())
            .unwrap_or_default()
    }

    /// Speed of all SFTP transfers together.
    pub fn sftp_speed(&self) -> &SpeedLimit {
        &self.sftp_speed
    }

    /// Hosts whose shares are open for copying.
    pub fn smb_hosts(&self) -> MutexGuard<'_, OpenHosts> {
        self.smb_hosts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Stop a transfer. One that has not started yet (or is between two chunks)
    /// finds its flag already cancelled.
    pub fn cancel_transfer(&self, id: String) {
        lock_transfers(&self.transfers)
            .entry(id)
            .or_default()
            .cancel();
    }

    /// Keep the way back for a question of a login until the person has answered.
    pub fn add_question(&self, id: Uuid, answer: AnswerSender) {
        self.lock_questions().insert(id, answer);
    }

    /// The question is answered, cancelled or no longer waited for.
    pub fn take_question(&self, id: Uuid) -> Option<AnswerSender> {
        self.lock_questions().remove(&id)
    }

    fn lock_questions(&self) -> MutexGuard<'_, HashMap<Uuid, AnswerSender>> {
        self.questions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Async session registry.
    pub fn sessions(&self) -> &AsyncMutex<HashMap<Uuid, SessionEntry>> {
        &self.sessions
    }

    /// Clone the terminal handle of a session.
    pub async fn terminal(&self, id: Uuid) -> AppResult<TabTerminal> {
        self.sessions
            .lock()
            .await
            .get(&id)
            .and_then(|entry| entry.terminal.clone())
            .ok_or(AppError::SessionNotFound)
    }

    /// The switch of a terminal's output between windows.
    pub async fn output(&self, id: Uuid) -> AppResult<Arc<TerminalOutput>> {
        self.sessions
            .lock()
            .await
            .get(&id)
            .and_then(|entry| entry.output.clone())
            .ok_or(AppError::SessionNotFound)
    }

    /// Note a session that has just come up. If the vault was locked meanwhile
    /// it is closed: nobody would see it any more.
    pub async fn add_session(&self, id: Uuid, entry: SessionEntry) -> AppResult<()> {
        let mut sessions = self.sessions.lock().await;
        // Asked while `sessions` is held: a `vault_lock` that closes the sessions empties
        // it after locking.
        if with_vault(self.vault_slot(), |vault| Ok(vault.is_unlocked())).await? {
            sessions.insert(id, entry);
            return Ok(());
        }
        drop(sessions);
        entry.shutdown().await;
        Err(AppError::VaultClosed)
    }

    /// Close and drop every session, port forwardings and the connections of the
    /// Docker and server windows included.
    pub async fn close_all(&self) {
        for stop in self.lock_tunnels().values() {
            stop.send_replace(true);
        }
        self.close_docker_hosts().await;
        self.close_linux_servers().await;
        self.forget_windows_servers();
        // Together: ending a shell in a container can take seconds.
        let mut closing = tokio::task::JoinSet::new();
        for (_, entry) in self.sessions.lock().await.drain() {
            closing.spawn(entry.shutdown());
        }
        while closing.join_next().await.is_some() {}
        self.jumps.close_all().await;
    }

    /// Close the connections of the Docker windows and forget what their tabs
    /// were to be opened with; tabs that are open have connections of their own.
    pub async fn close_docker_hosts(&self) {
        let hosts: Vec<_> = self.docker_hosts().drain().map(|(_, h)| h).collect();
        for host in hosts {
            let _ = host.ssh.disconnect().await;
        }
        self.docker_tickets().clear();
    }

    fn docker_tickets(&self) -> MutexGuard<'_, HashMap<Uuid, Zeroizing<String>>> {
        self.docker_tickets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keep the password for `sudo` until the tab that needs it is connected.
    /// `None` if there is no password.
    pub fn add_docker_ticket(&self, access: DockerAccess) -> Option<Uuid> {
        let DockerAccess::Sudo(Some(password)) = access else {
            return None;
        };
        let ticket = Uuid::new_v4();
        self.docker_tickets().insert(ticket, password);
        Some(ticket)
    }

    /// The password behind `ticket`.
    pub fn docker_ticket(&self, ticket: Uuid) -> Option<Zeroizing<String>> {
        self.docker_tickets().get(&ticket).cloned()
    }

    /// The tab is connected.
    pub fn drop_docker_ticket(&self, ticket: Uuid) {
        self.docker_tickets().remove(&ticket);
    }

    fn docker_hosts(&self) -> MutexGuard<'_, HashMap<Uuid, DockerHost>> {
        self.docker_hosts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The server behind the Docker window `id`.
    pub fn docker_host(&self, id: Uuid) -> AppResult<DockerHost> {
        let host = self.docker_hosts().get(&id).cloned();
        host.ok_or(AppError::SessionNotFound)
    }

    /// Note a connection that has just come up; returns the one it replaces. If
    /// the vault was locked meanwhile it is closed, see [`Self::add_session`].
    pub async fn add_docker_host(
        &self,
        id: Uuid,
        host: DockerHost,
    ) -> AppResult<Option<DockerHost>> {
        let ssh = Arc::clone(&host.ssh);
        let old = self.docker_hosts().insert(id, host);
        // Noted first: whoever locks after this question finds it.
        if with_vault(self.vault_slot(), |vault| Ok(vault.is_unlocked())).await? {
            return Ok(old);
        }
        self.take_docker_host(id);
        let _ = ssh.disconnect().await;
        Err(AppError::VaultClosed)
    }

    /// Forget the server of a window.
    pub fn take_docker_host(&self, id: Uuid) -> Option<DockerHost> {
        self.docker_hosts().remove(&id)
    }

    /// Ask Docker differently from now on.
    pub fn set_docker_access(&self, id: Uuid, access: DockerAccess) {
        if let Some(host) = self.docker_hosts().get_mut(&id) {
            host.access = access;
        }
    }

    fn linux_servers(&self) -> MutexGuard<'_, HashMap<Uuid, LinuxServer>> {
        self.linux_servers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The Linux server behind the window `id`.
    pub fn linux_server(&self, id: Uuid) -> AppResult<LinuxServer> {
        let server = self.linux_servers().get(&id).cloned();
        server.ok_or(AppError::SessionNotFound)
    }

    /// Note a connection that has just come up; returns the one it replaces. If
    /// the vault was locked meanwhile it is closed, see [`Self::add_session`].
    pub async fn add_linux_server(
        &self,
        id: Uuid,
        server: LinuxServer,
    ) -> AppResult<Option<LinuxServer>> {
        let ssh = Arc::clone(&server.ssh);
        let old = self.linux_servers().insert(id, server);
        // Noted first: whoever locks after this question finds it.
        if with_vault(self.vault_slot(), |vault| Ok(vault.is_unlocked())).await? {
            return Ok(old);
        }
        self.take_linux_server(id);
        let _ = ssh.disconnect().await;
        Err(AppError::VaultClosed)
    }

    /// Forget the Linux server of a window.
    pub fn take_linux_server(&self, id: Uuid) -> Option<LinuxServer> {
        self.linux_servers().remove(&id)
    }

    /// Start and stop its services differently from now on.
    pub fn set_linux_access(&self, id: Uuid, access: Access) {
        if let Some(server) = self.linux_servers().get_mut(&id) {
            server.access = access;
        }
    }

    /// Close the connections of the windows with Linux services.
    pub async fn close_linux_servers(&self) {
        let servers: Vec<_> = self.linux_servers().drain().map(|(_, s)| s).collect();
        for server in servers {
            let _ = server.ssh.disconnect().await;
        }
    }

    fn windows_servers(&self) -> MutexGuard<'_, HashMap<Uuid, Arc<WindowsServer>>> {
        self.windows_servers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The server behind the window `id`.
    pub fn windows_server(&self, id: Uuid) -> AppResult<Arc<WindowsServer>> {
        let server = self.windows_servers().get(&id).cloned();
        server.ok_or_else(|| ServerError::Closed.into())
    }

    /// Note the server of a window, unless the vault was locked meanwhile.
    pub async fn add_windows_server(&self, id: Uuid, server: WindowsServer) -> AppResult<()> {
        self.windows_servers().insert(id, Arc::new(server));
        // Noted first: whoever locks after this question finds it.
        if with_vault(self.vault_slot(), |vault| Ok(vault.is_unlocked())).await? {
            return Ok(());
        }
        self.take_windows_server(id);
        Err(AppError::VaultClosed)
    }

    /// Forget the server of a window.
    pub fn take_windows_server(&self, id: Uuid) {
        self.windows_servers().remove(&id);
    }

    /// The vault locks: the windows are gone, and their logins go too.
    pub fn forget_windows_servers(&self) {
        self.windows_servers().clear();
    }

    /// To be held while a service is started or stopped.
    pub fn service_at_work(&self) -> Option<tokio::sync::OwnedRwLockReadGuard<()>> {
        // Fails only when the program ends.
        self.services_at_work.clone().try_read_owned().ok()
    }

    /// The program ends: a service that was stopped for a restart is started
    /// first, else it would stay down.
    pub async fn finish_services(&self) {
        let _ = tokio::time::timeout(SERVICE_LIMIT, self.services_at_work.write()).await;
    }

    /// The program ends: end the shells in containers, which would stay.
    pub async fn end_docker_shells(&self) {
        let mut ending = tokio::task::JoinSet::new();
        for (_, entry) in self.sessions.lock().await.drain() {
            if entry.docker.is_some() {
                ending.spawn(entry.shutdown());
            }
        }
        while ending.join_next().await.is_some() {}
    }
}

/// Parse a session id coming from the UI.
pub fn parse_session(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::Invalid("bad session id".into()))
}

/// Lock the vault slot, recovering from a poisoned mutex.
pub fn lock_vault(slot: &Mutex<Option<Vault>>) -> MutexGuard<'_, Option<Vault>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Run `f` with the opened vault on a blocking thread.
pub async fn with_vault<T, F>(slot: Arc<Mutex<Option<Vault>>>, f: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce(&mut Vault) -> AppResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let mut guard = lock_vault(&slot);
        let vault = guard.as_mut().ok_or(AppError::VaultClosed)?;
        f(vault)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use rustremote_proto_ssh::{CancelFlag, Partial};

    use super::AppState;

    #[test]
    fn one_bulk_run_at_a_time() {
        let state = AppState::default();
        let (guard, stop) = state.start_bulk_run().unwrap();
        assert!(state.start_bulk_run().is_none());
        assert!(!*stop.borrow());
        state.stop_bulk_run();
        assert!(*stop.borrow());
        drop(guard);
        // The next one does not inherit the stop.
        let (_guard, stop) = state.start_bulk_run().unwrap();
        assert!(!*stop.borrow());
    }

    #[tokio::test]
    async fn a_lock_closes_every_tunnel() {
        let state = AppState::default();
        let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let (first, second) = (
            state.start_tunnel(a).unwrap(),
            state.start_tunnel(b).unwrap(),
        );
        assert!(state.start_tunnel(a).is_none());
        state.stop_tunnel(a);
        assert!(*first.borrow() && !*second.borrow());
        // Its port may still be open.
        assert!(state.start_tunnel(a).is_none());
        state.tunnel_ended(a);
        let again = state.start_tunnel(a).unwrap();
        assert!(!*again.borrow());
        state.close_all().await;
        assert!(*again.borrow() && *second.borrow());
    }

    #[test]
    fn what_a_transfer_leaves_belongs_to_its_job() {
        let state = AppState::default();
        let cancel = CancelFlag::default();
        assert!(state.sftp_control("job", "a", &cancel).1.is_none());
        let left = || Partial::of_chunks("/a", 1);
        assert!(state.keep_partial("job", "a".into(), left()).is_none());
        assert!(state.sftp_control("job", "a", &cancel).1.is_some());
        assert!(state.sftp_control("job", "a", &cancel).1.is_none());
        assert!(state.keep_partial("job", "b".into(), left()).is_none());
        assert_eq!(state.end_sftp_job("job").len(), 1);
        // Given up: the caller has to delete it.
        assert!(state.keep_partial("job", "b".into(), left()).is_some());
        assert!(state.end_sftp_job("job").is_empty());
    }

    #[test]
    fn transfer_cancelled_before_it_starts_is_cancelled() {
        let state = AppState::default();
        state.cancel_transfer("a".into());
        let first = state.start_transfer("a".into());
        assert!(first.cancel.is_cancelled());
        drop(first);
        // Forgotten afterwards, and other transfers are not touched.
        assert!(!state.start_transfer("a".into()).cancel.is_cancelled());
        assert!(!state.start_transfer("b".into()).cancel.is_cancelled());
        let running = state.start_transfer("c".into());
        state.cancel_transfer("c".into());
        assert!(running.cancel.is_cancelled());
    }
}
