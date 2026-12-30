//! Graphical remote desktop tabs: embedded RDP (IronRDP), VNC, and external RDP clients.
//!
//! Frames are pushed to the UI over a Tauri [`Channel`] as raw binary messages
//! (little-endian `u16` fields) to avoid JSON-encoding pixel data:
//!
//! | kind | layout |
//! |---|---|
//! | `1` resize | `w, h` |
//! | `2` rect | `x, y, w, h, rgba...` |
//! | `3` copy | `src_x, src_y, dst_x, dst_y, w, h` |
//! | `4` closed | `end`, UTF-8 reason; `end`: 0 lost, 1 ended by the server, 2 signed out |
//! | `5` bell | — |
//! | `6` file copy | JSON [`TransferEvent`] |
//! | `7` clipboard | 1 letters replaced for the server, 2 too long to send |
//!
//! Clipboard text never crosses the IPC bridge: remote text is written to
//! the OS clipboard here, and local text is read here. The server hears of it only while its
//! tab is on the screen, and of a password only when the person pastes.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustremote_core::protocol::RdpMode;
use rustremote_core::Protocol;
use rustremote_proto_rdp::{
    exceptions, launch_mstsc, look_at_certificate, CertificateCheck, EmbeddedRdpSession,
    ExternalRdpSession, FileTransfer, ProtoRdpError, RdpConnectConfig, RdpEvent, RdpInput,
    RdpMouseButton, SessionEnd, TransferDirection, TransferState,
};
use rustremote_proto_ssh::Relay;
use rustremote_proto_vnc::{VncClientEvent, VncConnectConfig, VncInput, VncSession};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, Response};
use tauri::State;
use uuid::Uuid;

use crate::clipboard_access::{change_number, exclusive};
use crate::error::{AppError, AppResult};
use crate::jump::{Asking, Route, Via};
use crate::rdp_files::SharedFiles;
use crate::state::{parse_session, with_vault, AppState, DisplayHandle, SessionEntry};
use crate::target::{Endpoint, TargetDto, TypedLogin};
use crate::trust::Identity;
use crate::vnc_clipboard::VncClipboard;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How often the local clipboard is checked while an embedded RDP session runs.
const CLIPBOARD_POLL: Duration = Duration::from_millis(1000);
/// Stack size of the embedded RDP session thread.
const RDP_THREAD_STACK: usize = 16 * 1024 * 1024;

const KIND_RESIZE: u8 = 1;
const KIND_RECT: u8 = 2;
const KIND_COPY: u8 = 3;
const KIND_CLOSED: u8 = 4;
const KIND_BELL: u8 = 5;
const KIND_TRANSFER: u8 = 6;
const KIND_CLIPBOARD: u8 = 7;

/// Shortest time between two progress reports of one file copy.
const TRANSFER_INTERVAL: Duration = Duration::from_millis(100);

/// Progress of an RDP clipboard file copy as the UI gets it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferEvent<'a> {
    session_id: Uuid,
    #[serde(flatten)]
    transfer: &'a FileTransfer,
    /// The files of a finished download are on the local clipboard.
    pasteable: bool,
}

/// Turns file copy events into messages and leaves out progress that comes too fast.
struct TransferReporter {
    session_id: Uuid,
    last: Option<Instant>,
}

impl TransferReporter {
    fn message(
        &mut self,
        transfer: &FileTransfer,
        pasteable: bool,
        now: Instant,
    ) -> Option<Vec<u8>> {
        let over = matches!(transfer.state, TransferState::Done | TransferState::Failed);
        if transfer.state == TransferState::Progress {
            if self
                .last
                .is_some_and(|last| now.duration_since(last) < TRANSFER_INTERVAL)
            {
                return None;
            }
            self.last = Some(now);
        }
        let event = TransferEvent {
            session_id: self.session_id,
            transfer,
            pasteable: pasteable && over && transfer.direction == TransferDirection::RemoteToLocal,
        };
        serde_json::to_vec(&event).ok()
    }

    /// Nothing copied in this session can be pasted elsewhere any more.
    fn gone(&self) -> Response {
        let json = format!(r#"{{"sessionId":"{}","state":"gone"}}"#, self.session_id);
        message(KIND_TRANSFER, &[], json.as_bytes())
    }
}

fn message(kind: u8, fields: &[u16], tail: &[u8]) -> Response {
    let mut buf = Vec::with_capacity(1 + fields.len() * 2 + tail.len());
    buf.push(kind);
    for field in fields {
        buf.extend_from_slice(&field.to_le_bytes());
    }
    buf.extend_from_slice(tail);
    Response::new(buf)
}

/// Rect message with the alpha channel forced opaque (VNC servers send 0 there).
fn rect_message(x: u16, y: u16, w: u16, h: u16, mut rgba: Vec<u8>) -> Response {
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 0xFF;
    }
    message(KIND_RECT, &[x, y, w, h], &rgba)
}

/// Result of opening a graphical connection.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DisplayOpened {
    /// Embedded session rendered inside the tab.
    Embedded {
        /// Session id for input / close commands.
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    /// The tab hosts the Windows RDP control; the UI opens it with
    /// `native_rdp_open` once it knows where the tab is on screen.
    Native,
    /// An external client window was launched; nothing to render in a tab.
    External {
        /// Launched program name.
        program: String,
    },
}

/// How long a server may take to show its certificate before Windows' own client starts.
const LOOK_TIMEOUT: Duration = Duration::from_secs(4);

enum Plan {
    Rdp(RdpConnectConfig),
    Vnc(VncConnectConfig),
}

impl Plan {
    /// Open the way through the jump servers for a client in this program.
    async fn go_through(&mut self, route: Route, state: &AppState) -> AppResult<()> {
        let (host, port, dial) = match self {
            Self::Rdp(cfg) => (&cfg.host, cfg.port, &mut cfg.dial),
            Self::Vnc(cfg) => (&cfg.host, cfg.port, &mut cfg.dial),
        };
        if let Some(via) = route.open(Asking::Person, state).await? {
            *dial = Some(via.once(host, port).await?);
        }
        Ok(())
    }
}

/// Open the way through the jump servers for Windows' own client, as long as the
/// result is kept.
pub(crate) async fn way_for_windows(
    config: &mut RdpConnectConfig,
    via: Option<Via>,
) -> AppResult<Option<Relay>> {
    let Some(via) = via else {
        return Ok(None);
    };
    let relay = via.for_windows(&config.host, config.port).await?;
    config.dial = Some(relay.address());
    Ok(Some(relay))
}

/// How an embedded session checks the certificate of `host:port`.
fn certificate_check(vault: &Vault, host: &str, port: u16) -> AppResult<CertificateCheck> {
    Ok(
        if vault.load_app_settings()?.security.check_rdp_certificates {
            CertificateCheck::On {
                accepted: Identity::RdpCertificate.pinned(vault, host, port)?,
            }
        } else {
            CertificateCheck::Off
        },
    )
}

fn plan_for(ep: Endpoint, vault: &Vault) -> AppResult<(Plan, Route)> {
    let route = ep.route?;
    let plan = match ep.protocol {
        Protocol::Rdp => Plan::Rdp(RdpConnectConfig {
            certificate: certificate_check(vault, &ep.host, ep.port)?,
            host: ep.host,
            port: ep.port,
            dial: None,
            username: ep.username.unwrap_or_default(),
            password: ep.password.unwrap_or_default(),
            domain: ep.domain,
            mode: ep.rdp_mode,
            resolution: ep.rdp_resolution,
            nla: !ep.rdp_no_nla,
            sound: !ep.rdp_no_sound,
            clipboard: !ep.rdp_no_clipboard,
            connect_timeout: CONNECT_TIMEOUT,
            client_name: "RustRemote".into(),
        }),
        Protocol::Vnc => Plan::Vnc(VncConnectConfig {
            host: ep.host,
            port: ep.port,
            dial: None,
            password: ep.password,
            view_only: ep.vnc_view_only,
            clipboard: !ep.vnc_no_clipboard,
            allow_shared: true,
            connect_timeout: CONNECT_TIMEOUT,
        }),
        other => {
            return Err(AppError::Invalid(format!(
                "{other:?} is not a display protocol"
            )))
        }
    };
    Ok((plan, route))
}

/// Boxed `Send` future.
type SendFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Erase a future's type behind an explicit `Send` box (see [`launch_external`]).
fn boxed_send<'a, T>(fut: impl Future<Output = T> + Send + 'a) -> SendFuture<'a, T> {
    Box::pin(fut)
}

/// Run an embedded IronRDP session on a dedicated thread with its own runtime.
///
/// IronRDP's connect future is not `Send` for every lifetime (it borrows `&str`
/// across awaits), so it cannot be spawned on Tauri's multi-threaded runtime.
/// The thread lives until the session ends, forwarding frames to the UI.
async fn spawn_embedded_rdp(
    session_id: Uuid,
    config: RdpConnectConfig,
    width: u16,
    height: u16,
    on_frame: Channel<Response>,
    shared: SharedFiles,
    shown: Option<Arc<AtomicBool>>,
) -> AppResult<EmbeddedRdpSession> {
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("rustremote-rdp".into())
        // The CredSSP/NLA handshake (sspi) and IronRDP's connect futures are
        // stack hungry, especially in debug builds on Windows; a stack
        // overflow there aborts the whole application.
        .stack_size(RDP_THREAD_STACK)
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    let _ = ready_tx.send(Err(AppError::Io(err.to_string())));
                    return;
                }
            };
            runtime.block_on(async move {
                // Held for the session so the X11/Wayland selection stays owned.
                let mut clipboard: Option<arboard::Clipboard> = None;
                let connected =
                    EmbeddedRdpSession::connect(config, width.max(320), height.max(200)).await;
                let (session, mut events) = match connected {
                    Ok((session, events)) => {
                        if ready_tx.send(Ok(session.clone())).is_err() {
                            return;
                        }
                        (session, events)
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err.into()));
                        return;
                    }
                };
                // Light polling of the local clipboard so text copied elsewhere is
                // offered to the remote without waiting for a focus/paste event.
                let mut poll = tokio::time::interval(CLIPBOARD_POLL);
                let mut last_seen: Option<LocalClip> = None;
                // The server has not heard of `last_seen`: the tab was hidden.
                let mut waiting = false;
                // Change number of the clipboard that was read last.
                let mut read_at: Option<u32> = None;
                let mut transfers = TransferReporter {
                    session_id,
                    last: None,
                };
                let mut pasteable = false;
                let mut polled = false;
                let mut others = shared.join(session_id);
                loop {
                    let event = tokio::select! {
                        event = events.recv() => event,
                        // The own clipboard first: a tab that has just opened
                        // announces it, and the files are the newer copy.
                        files = others.changed(), if polled => {
                            if session.send_input(RdpInput::RelayFiles { files }).await.is_err() {
                                break;
                            }
                            continue;
                        }
                        _ = poll.tick(), if shown.is_some() => {
                            let on_screen = is_shown(shown.as_deref());
                            if waiting && on_screen {
                                waiting = false;
                                if let Some(input) = last_seen.as_ref().and_then(LocalClip::unasked) {
                                    if session.send_input(input).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            // Before reading: a change in between is read next time.
                            let now = change_number();
                            if now.is_some() && now == read_at {
                                continue;
                            }
                            if clipboard.is_none() {
                                clipboard = arboard::Clipboard::new().ok();
                            }
                            let current = clipboard.as_mut().and_then(read_clip);
                            polled = true;
                            if let Some(current) = current {
                                read_at = now;
                                if last_seen.as_ref() != Some(&current) {
                                    if last_seen.is_some() {
                                        others.replaced();
                                        if std::mem::take(&mut pasteable) {
                                            let _ = on_frame.send(transfers.gone());
                                        }
                                    }
                                    let input = current.unasked();
                                    last_seen = Some(current);
                                    waiting = !on_screen;
                                    if let (true, Some(input)) = (on_screen, input) {
                                        if session.send_input(input).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                    };
                    let Some(event) = event else { break };
                    let msg = match event {
                        RdpEvent::Connected { width, height } => {
                            message(KIND_RESIZE, &[width, height], &[])
                        }
                        RdpEvent::FrameUpdate(f) => {
                            rect_message(f.x, f.y, f.width, f.height, f.rgba)
                        }
                        RdpEvent::RemoteFiles(files) => {
                            let summary = files.summary();
                            others.offer(files);
                            match transfers.message(&summary, false, Instant::now()) {
                                Some(json) => message(KIND_TRANSFER, &[], &json),
                                None => continue,
                            }
                        }
                        RdpEvent::RemoteFilesGone => {
                            others.take_back();
                            // Files that were fetched are still on the clipboard here.
                            if pasteable {
                                continue;
                            }
                            transfers.gone()
                        }
                        RdpEvent::ClipboardText(text) => {
                            if std::mem::take(&mut pasteable) {
                                let _ = on_frame.send(transfers.gone());
                            }
                            last_seen = Some(LocalClip::Text {
                                text: zeroize::Zeroizing::new(text.clone()),
                                secret: false,
                            });
                            waiting = false;
                            write_local_clipboard(&mut clipboard, text);
                            continue;
                        }
                        RdpEvent::ClipboardFiles(paths) => {
                            pasteable = offer_files(&mut clipboard, &paths).await;
                            if pasteable {
                                last_seen = Some(LocalClip::Files(paths));
                                waiting = false;
                            }
                            continue;
                        }
                        RdpEvent::FileTransfer(transfer) => {
                            if transfer.state == TransferState::Started {
                                pasteable = false;
                            }
                            match transfers.message(&transfer, pasteable, Instant::now()) {
                                Some(json) => message(KIND_TRANSFER, &[], &json),
                                None => continue,
                            }
                        }
                        RdpEvent::Terminated { end, reason } => {
                            let end = match end {
                                SessionEnd::Lost => 0,
                                SessionEnd::ByServer => 1,
                                SessionEnd::SignedOut => 2,
                            };
                            let _ = on_frame.send(message(KIND_CLOSED, &[end], reason.as_bytes()));
                            return;
                        }
                    };
                    if on_frame.send(msg).is_err() {
                        return;
                    }
                }
                let _ = on_frame.send(message(KIND_CLOSED, &[0], b"closed"));
            });
        })
        .map_err(|err| AppError::Io(err.to_string()))?;
    ready_rx.await.map_err(|_| AppError::Join)?
}

/// Put remote clipboard text on the local clipboard (content is never logged).
fn write_local_clipboard(slot: &mut Option<arboard::Clipboard>, text: String) {
    let text = zeroize::Zeroizing::new(text);
    if slot.is_none() {
        *slot = arboard::Clipboard::new().ok();
    }
    if let Some(clipboard) = slot.as_mut() {
        if exclusive(|| clipboard.set_text(text.as_str())).is_err() {
            // The clipboard owner may have gone away; retry once with a fresh handle.
            *slot = arboard::Clipboard::new().ok();
            if let Some(clipboard) = slot.as_mut() {
                let _ = exclusive(|| clipboard.set_text(text.as_str()));
            }
        }
    }
}

/// Put files downloaded from the remote clipboard on the local clipboard.
/// Names never go to the log, only their number.
async fn offer_files(slot: &mut Option<arboard::Clipboard>, paths: &[std::path::PathBuf]) -> bool {
    const ATTEMPTS: u32 = 5;
    for attempt in 1..=ATTEMPTS {
        match exclusive(|| crate::clipboard_files::offer(slot, paths)) {
            Ok(()) => {
                tracing::info!(count = paths.len(), "rdp: copied files are ready to paste");
                return true;
            }
            Err(err) if attempt == ATTEMPTS => {
                tracing::warn!(error = %err, "rdp: copied files did not get on the clipboard");
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
    false
}

/// What the local clipboard holds, as far as RDP redirection is concerned.
#[derive(PartialEq, Eq)]
enum LocalClip {
    Text {
        text: zeroize::Zeroizing<String>,
        /// A password, by the mark its program gave it.
        secret: bool,
    },
    Files(Vec<std::path::PathBuf>),
}

impl LocalClip {
    /// What the server hears of without a paste: everything but passwords.
    fn unasked(&self) -> Option<RdpInput> {
        (!matches!(self, Self::Text { secret: true, .. })).then(|| self.to_input())
    }

    fn to_input(&self) -> RdpInput {
        match self {
            Self::Text { text, .. } => RdpInput::ClipboardText {
                text: text.as_str().to_owned(),
            },
            Self::Files(paths) => RdpInput::ClipboardFiles {
                paths: paths.clone(),
            },
        }
    }
}

/// Read local files (preferred, e.g. copied in Explorer) or text.
fn read_clip(clipboard: &mut arboard::Clipboard) -> Option<LocalClip> {
    exclusive(|| match clipboard.get().file_list() {
        Ok(paths) if !paths.is_empty() => Some(LocalClip::Files(paths)),
        _ => clipboard.get_text().ok().map(|text| LocalClip::Text {
            secret: crate::secret_clipboard::holds_secret(&text),
            text: zeroize::Zeroizing::new(text),
        }),
    })
}

fn is_shown(shown: Option<&AtomicBool>) -> bool {
    shown.is_some_and(|shown| shown.load(Ordering::Relaxed))
}

/// Read the local clipboard (files or text), if any.
async fn read_local_clipboard() -> Option<LocalClip> {
    tauri::async_runtime::spawn_blocking(|| read_clip(&mut arboard::Clipboard::new().ok()?))
        .await
        .ok()
        .flatten()
}

/// Launch mstsc. Boxed with an explicit `Send` bound to sidestep a rustc
/// higher-ranked lifetime limitation with `&RdpConnectConfig` futures.
fn launch_external(
    config: RdpConnectConfig,
) -> SendFuture<'static, AppResult<(ExternalRdpSession, String)>> {
    Box::pin(async move { Ok((launch_mstsc(&config).await?, "mstsc.exe".to_owned())) })
}

/// Launch mstsc and return its program name; the client then runs on its own.
/// The `way` through a jump server stays open for it.
async fn start_mstsc(config: RdpConnectConfig, way: Option<Relay>) -> AppResult<String> {
    let (mut child, program) = launch_external(config).await?;
    // Reap the child so the login stored for it is removed when mstsc exits.
    tauri::async_runtime::spawn(async move {
        let _ = child.wait().await;
        drop(way);
    });
    Ok(program)
}

/// Ends a task together with the one that holds this.
struct StopOnDrop(Option<tauri::async_runtime::JoinHandle<()>>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

/// Connect a display plan. `Ok(Err(program))` means an external client was launched.
async fn connect(
    session_id: Uuid,
    plan: Plan,
    way: Option<Relay>,
    width: u16,
    height: u16,
    on_frame: Channel<Response>,
    shared: SharedFiles,
) -> AppResult<Result<DisplayHandle, String>> {
    let handle = match plan {
        Plan::Rdp(config) => match config.mode {
            RdpMode::ExternalMstsc => {
                return Ok(Err(start_mstsc(config, way).await?));
            }
            RdpMode::Embedded | RdpMode::EmbeddedNative => {
                // Hidden until the page says otherwise: it may open in the background.
                let shown = config.clipboard.then(|| Arc::new(AtomicBool::new(false)));
                let session = spawn_embedded_rdp(
                    session_id,
                    config,
                    width,
                    height,
                    on_frame,
                    shared,
                    shown.clone(),
                )
                .await?;
                DisplayHandle::Rdp { session, shown }
            }
        },
        Plan::Vnc(config) => {
            let clipboard = config.clipboard.then(VncClipboard::default);
            let (session, mut events) = boxed_send(VncSession::connect(config)).await?;
            // A session that is only watched sends nothing, so nothing is read for it.
            let watch = clipboard
                .clone()
                .filter(|_| !session.is_view_only())
                .map(|clipboard| tauri::async_runtime::spawn(clipboard.watch(session.clone())));
            let local = clipboard.clone();
            tauri::async_runtime::spawn(async move {
                let _stop = StopOnDrop(watch);
                while let Some(event) = events.recv().await {
                    let msg = match event {
                        VncClientEvent::Resolution { width, height } => {
                            message(KIND_RESIZE, &[width, height], &[])
                        }
                        VncClientEvent::FrameUpdate { rect, rgba } => {
                            rect_message(rect.x, rect.y, rect.width, rect.height, rgba)
                        }
                        VncClientEvent::CopyRect { src_x, src_y, dst } => message(
                            KIND_COPY,
                            &[src_x, src_y, dst.x, dst.y, dst.width, dst.height],
                            &[],
                        ),
                        VncClientEvent::Bell => message(KIND_BELL, &[], &[]),
                        VncClientEvent::ClipboardText(text) => {
                            if let Some(clipboard) = &local {
                                clipboard.write(text).await;
                            }
                            continue;
                        }
                        VncClientEvent::ClipboardSimplified => message(KIND_CLIPBOARD, &[1], &[]),
                        VncClientEvent::ClipboardTooLong => message(KIND_CLIPBOARD, &[2], &[]),
                        VncClientEvent::Disconnected { reason } => {
                            let _ = on_frame.send(message(KIND_CLOSED, &[0], reason.as_bytes()));
                            return;
                        }
                    };
                    if on_frame.send(msg).is_err() {
                        return;
                    }
                }
                let _ = on_frame.send(message(KIND_CLOSED, &[0], b"closed"));
            });
            DisplayHandle::Vnc { session, clipboard }
        }
    };
    Ok(Ok(handle))
}

/// Pin (or replace) the certificate of an RDP server after the user confirmed it.
#[tauri::command]
pub async fn rdp_trust_certificate(
    host: String,
    port: u16,
    fingerprint: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        Identity::RdpCertificate.pin(vault, &host, port, &fingerprint)
    })
    .await
}

/// One answer about a server's certificate for all three RDP modes: what was
/// accepted in the app is entered where Windows' own client looks. When nobody has
/// accepted the certificate yet, the app asks as for its own client, but only
/// where Windows would surely ask too. It can also know a server by its account
/// in the domain, so a server with a name is left to Windows, unless its
/// certificate is another one than before. Behind a jump server it is always asked
/// here: Windows would only show the address of the way there.
async fn agree_with_windows(
    config: &RdpConnectConfig,
    state: &State<'_, AppState>,
) -> AppResult<()> {
    let CertificateCheck::On { accepted } = &config.certificate else {
        return Ok(());
    };
    let (known_as, known_port) = config.endpoint();
    if !exceptions::can_remember(&known_as, known_port) {
        return Ok(());
    }
    let behind = config.dial.is_some();
    let asks = behind || accepted.is_some() || config.host.trim().parse::<IpAddr>().is_ok();
    // On a spawned task for the same reason as in `display_open`.
    let looked = {
        let config = config.clone();
        tauri::async_runtime::spawn(async move { look_at_certificate(&config, LOOK_TIMEOUT).await })
            .await
            .map_err(|_| AppError::Join)?
    };
    match looked {
        // For the address of the way there no authority vouches.
        Ok(looked) if looked.accepted || behind => {
            if let Err(err) = exceptions::remember(&known_as, &looked.thumbprint) {
                tracing::warn!(%err, "rdp: Windows will ask about the certificate again");
            }
            Ok(())
        }
        Err(ProtoRdpError::CertificateRejected { fingerprint }) if asks => {
            let (host, port) = (config.host.clone(), config.port);
            with_vault(state.vault_slot(), move |vault| {
                Err(Identity::RdpCertificate.question(vault, host, port, fingerprint)?)
            })
            .await
        }
        Ok(_) => Ok(()),
        // Windows says better what is wrong with the connection, and asks itself.
        Err(err) => {
            tracing::debug!(%err, "rdp: certificate not looked at");
            Ok(())
        }
    }
}

/// Open an RDP or VNC connection node.
///
/// Unless the settings say otherwise, the certificate of an embedded RDP session
/// is checked: one that no trusted authority vouches for fails with
/// `rdp_certificate_unknown` or `rdp_certificate_changed` until it is accepted.
///
/// `without_nla`: the person chose that for this tab after a failed NLA login.
///
/// Embedded sessions stream frames to `on_frame`; external RDP modes launch the
/// native client window and return immediately.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the fields of one message from the UI
pub async fn display_open(
    target: TargetDto,
    width: u16,
    height: u16,
    on_frame: Channel<Response>,
    login: Option<TypedLogin>,
    rdp_mode: Option<RdpMode>,
    without_nla: bool,
    state: State<'_, AppState>,
) -> AppResult<DisplayOpened> {
    let (mut plan, route) = with_vault(state.vault_slot(), move |vault| {
        let mut endpoint = crate::target::resolve_with(vault, target, login)?;
        if rdp_mode == Some(RdpMode::ExternalMstsc) {
            endpoint = endpoint.not_hidden()?;
        }
        plan_for(endpoint, vault)
    })
    .await?;
    if let Plan::Rdp(cfg) = &mut plan {
        // "Open with ..." from the menu: for this tab only, the saved mode stays.
        if let Some(mode) = rdp_mode {
            cfg.mode = mode;
        }
        cfg.nla &= !without_nla;
        if matches!(cfg.mode, RdpMode::EmbeddedNative) {
            if crate::commands::native_rdp::AVAILABLE {
                let via = route.open(Asking::Person, &state).await?;
                let _way = way_for_windows(cfg, via).await?;
                agree_with_windows(cfg, &state).await?;
                return Ok(DisplayOpened::Native);
            }
            // No Windows RDP control here: the built-in client takes over.
            cfg.mode = RdpMode::Embedded;
        }
        // Embedded RDP cannot log on without a login; mstsc asks itself.
        if matches!(cfg.mode, RdpMode::Embedded) {
            require_login(cfg)?;
        }
    }
    let way = match &mut plan {
        Plan::Rdp(cfg) if matches!(cfg.mode, RdpMode::ExternalMstsc) => {
            let via = route.open(Asking::Person, &state).await?;
            let way = way_for_windows(cfg, via).await?;
            agree_with_windows(cfg, &state).await?;
            way
        }
        plan => {
            plan.go_through(route, &state).await?;
            None
        }
    };
    let session_id = Uuid::new_v4();
    let server = match &plan {
        Plan::Rdp(cfg) => Some((cfg.host.clone(), cfg.port)),
        Plan::Vnc(_) => None,
    };
    // Connect on a spawned task: IronRDP's connect future trips a rustc
    // higher-ranked `Send` limitation when awaited directly next to `State`.
    let connected = tauri::async_runtime::spawn(connect(
        session_id,
        plan,
        way,
        width,
        height,
        on_frame,
        state.rdp_files().clone(),
    ))
    .await
    .map_err(|_| AppError::Join)?;
    let connected = match (connected, server) {
        // Refused during the TLS handshake: no login has been sent.
        (
            Err(AppError::Rdp(ProtoRdpError::CertificateRejected { fingerprint })),
            Some((host, port)),
        ) => {
            return with_vault(state.vault_slot(), move |vault| {
                Err(Identity::RdpCertificate.question(vault, host, port, fingerprint)?)
            })
            .await;
        }
        (connected, _) => connected?,
    };
    let handle = match connected {
        Ok(handle) => handle,
        Err(program) => return Ok(DisplayOpened::External { program }),
    };
    state
        .add_session(
            session_id,
            SessionEntry {
                prompt: None,
                terminal: None,
                log: None,
                output: None,
                display: Some(handle),
                ssh: None,
                sftp: None,
                docker: None,
            },
        )
        .await?;
    Ok(DisplayOpened::Embedded {
        session_id: session_id.to_string(),
    })
}

/// Stop a clipboard file copy of an embedded RDP session.
#[tauri::command]
pub async fn display_cancel_transfer(
    session_id: String,
    direction: TransferDirection,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let sid = parse_session(&session_id)?;
    let handle = state
        .sessions()
        .lock()
        .await
        .get(&sid)
        .and_then(|e| e.display.clone())
        .ok_or(AppError::SessionNotFound)?;
    if let DisplayHandle::Rdp { session: rdp, .. } = handle {
        rdp.send_input(RdpInput::CancelFileTransfer { direction })
            .await?;
    }
    Ok(())
}

/// Download the files copied in an embedded RDP session, for a paste on this computer.
#[tauri::command]
pub async fn display_fetch_files(session_id: String, state: State<'_, AppState>) -> AppResult<()> {
    let sid = parse_session(&session_id)?;
    let handle = state
        .sessions()
        .lock()
        .await
        .get(&sid)
        .and_then(|e| e.display.clone())
        .ok_or(AppError::SessionNotFound)?;
    if let DisplayHandle::Rdp { session: rdp, .. } = handle {
        rdp.send_input(RdpInput::FetchFiles).await?;
    }
    Ok(())
}

/// Fail with what the UI has to ask for. NLA signs in before there is a screen
/// to type on, so it needs the user name too; without NLA the server asks.
pub(crate) fn require_login(config: &RdpConnectConfig) -> AppResult<()> {
    let no_username = config.nla && config.login().0.is_empty();
    AppError::missing_login(no_username, config.password.is_empty()).map_or(Ok(()), Err)
}

/// Resolved settings of an RDP target, for the Windows RDP control. Its jump
/// servers are connected: that may take a question to the person.
pub(crate) async fn rdp_config(
    target: TargetDto,
    login: Option<TypedLogin>,
    state: &State<'_, AppState>,
) -> AppResult<(RdpConnectConfig, Option<Via>)> {
    let (plan, route) = with_vault(state.vault_slot(), move |vault| {
        plan_for(crate::target::resolve_with(vault, target, login)?, vault)
    })
    .await?;
    match plan {
        Plan::Rdp(config) => Ok((config, route.open(Asking::Person, state).await?)),
        Plan::Vnc(_) => Err(AppError::Invalid("not an RDP connection".into())),
    }
}

/// Open an RDP target in `mstsc.exe`, whatever mode it is configured for.
/// Returns the launched program name.
#[tauri::command]
pub async fn rdp_open_mstsc(target: TargetDto, state: State<'_, AppState>) -> AppResult<String> {
    let (plan, route) = with_vault(state.vault_slot(), move |vault| {
        plan_for(crate::target::resolve(vault, target)?.not_hidden()?, vault)
    })
    .await?;
    let Plan::Rdp(mut config) = plan else {
        return Err(AppError::Invalid("not an RDP connection".into()));
    };
    let via = route.open(Asking::Person, &state).await?;
    let way = way_for_windows(&mut config, via).await?;
    agree_with_windows(&config, &state).await?;
    start_mstsc(config, way).await
}

/// Mouse buttons as sent by the UI.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButtonDto {
    /// Primary button.
    Left,
    /// Middle button / wheel click.
    Middle,
    /// Secondary button.
    Right,
}

/// Input events sent by the display canvas.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DisplayInputDto {
    /// Pointer moved; `buttons` is the DOM `MouseEvent.buttons` bitmask.
    Move {
        /// X in remote pixels.
        x: u16,
        /// Y in remote pixels.
        y: u16,
        /// Pressed buttons bitmask (1 left, 2 right, 4 middle).
        buttons: u8,
    },
    /// Button pressed or released.
    Button {
        /// X in remote pixels.
        x: u16,
        /// Y in remote pixels.
        y: u16,
        /// Which button changed.
        button: MouseButtonDto,
        /// `true` on press.
        pressed: bool,
        /// Pressed buttons bitmask after the change.
        buttons: u8,
    },
    /// Wheel notch (`delta` > 0 scrolls up).
    Wheel {
        /// X in remote pixels.
        x: u16,
        /// Y in remote pixels.
        y: u16,
        /// Notches, positive = up.
        delta: i16,
    },
    /// Keyboard key; carries both an RDP scancode and an X11 keysym.
    Key {
        /// PC/AT set-1 scancode (0 when unknown).
        scancode: u16,
        /// Extended (`0xE0`) scancode flag.
        extended: bool,
        /// X11 keysym (0 when unknown).
        keysym: u32,
        /// `true` on key down.
        pressed: bool,
    },
    /// Offer the local clipboard to the remote (canvas focus / before Ctrl+V).
    ClipboardSync {
        /// The person pastes: passwords are offered too.
        paste: bool,
    },
    /// The tab came to the front or went behind another one.
    Shown {
        /// It is on the screen now.
        shown: bool,
    },
}

/// VNC button mask from the DOM bitmask (DOM: 1 L, 2 R, 4 M; RFB: 1 L, 2 M, 4 R).
fn vnc_mask(dom: u8) -> u8 {
    (dom & 1) | ((dom & 4) >> 1) | ((dom & 2) << 1)
}

/// Forward a canvas input event to an embedded display session.
#[tauri::command]
pub async fn display_input(
    session_id: String,
    event: DisplayInputDto,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let sid = parse_session(&session_id)?;
    let handle = state
        .sessions()
        .lock()
        .await
        .get(&sid)
        .and_then(|e| e.display.clone())
        .ok_or(AppError::SessionNotFound)?;

    match handle {
        DisplayHandle::Rdp {
            session: rdp,
            shown,
        } => {
            let inputs: Vec<RdpInput> = match event {
                DisplayInputDto::Move { x, y, .. } => vec![RdpInput::MouseMove { x, y }],
                DisplayInputDto::Button {
                    x,
                    y,
                    button,
                    pressed,
                    ..
                } => vec![
                    RdpInput::MouseMove { x, y },
                    RdpInput::MouseButton {
                        button: match button {
                            MouseButtonDto::Left => RdpMouseButton::Left,
                            MouseButtonDto::Middle => RdpMouseButton::Middle,
                            MouseButtonDto::Right => RdpMouseButton::Right,
                        },
                        pressed,
                    },
                ],
                DisplayInputDto::Wheel { delta, .. } => vec![RdpInput::Wheel {
                    vertical: true,
                    delta: delta.saturating_mul(120),
                }],
                DisplayInputDto::Key {
                    scancode,
                    extended,
                    pressed,
                    ..
                } if scancode != 0 => vec![RdpInput::Key {
                    scancode,
                    extended,
                    pressed,
                }],
                DisplayInputDto::Key { .. } => Vec::new(),
                DisplayInputDto::ClipboardSync { .. } if shown.is_none() => Vec::new(),
                DisplayInputDto::ClipboardSync { paste } => read_local_clipboard()
                    .await
                    .and_then(|clip| {
                        if paste {
                            Some(clip.to_input())
                        } else {
                            clip.unasked()
                        }
                    })
                    .into_iter()
                    .collect(),
                DisplayInputDto::Shown { shown: now } => {
                    if let Some(shown) = shown {
                        shown.store(now, Ordering::Relaxed);
                    }
                    Vec::new()
                }
            };
            for input in inputs {
                rdp.send_input(input).await?;
            }
        }
        DisplayHandle::Vnc {
            session: vnc,
            clipboard,
        } => {
            if vnc.is_view_only() {
                return Ok(());
            }
            let inputs: Vec<VncInput> = match event {
                DisplayInputDto::Move { x, y, buttons } => vec![VncInput::Pointer {
                    x,
                    y,
                    buttons: vnc_mask(buttons),
                }],
                DisplayInputDto::Button { x, y, buttons, .. } => vec![VncInput::Pointer {
                    x,
                    y,
                    buttons: vnc_mask(buttons),
                }],
                DisplayInputDto::Wheel { x, y, delta } => {
                    // RFB wheel: button 4 (up) / 5 (down) press + release.
                    let bit = if delta > 0 { 1 << 3 } else { 1 << 4 };
                    vec![
                        VncInput::Pointer { x, y, buttons: bit },
                        VncInput::Pointer { x, y, buttons: 0 },
                    ]
                }
                DisplayInputDto::Key {
                    keysym, pressed, ..
                } if keysym != 0 => vec![VncInput::Key { keysym, pressed }],
                DisplayInputDto::Key { .. } => Vec::new(),
                DisplayInputDto::ClipboardSync { paste } => {
                    if let Some(clipboard) = clipboard {
                        clipboard.sync(&vnc, paste).await;
                    }
                    Vec::new()
                }
                DisplayInputDto::Shown { shown } => {
                    if let Some(clipboard) = clipboard {
                        clipboard.set_shown(shown);
                    }
                    Vec::new()
                }
            };
            for input in inputs {
                vnc.send_input(input).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{vnc_mask, TransferReporter, TRANSFER_INTERVAL};
    use rustremote_proto_rdp::{FileTransfer, TransferDirection, TransferState};
    use std::time::Instant;
    use uuid::Uuid;

    #[test]
    fn transfer_events_are_throttled_but_never_the_first_and_last() {
        let mut reporter = TransferReporter {
            session_id: Uuid::nil(),
            last: None,
        };
        let now = Instant::now();
        let mut send = |state, now| {
            let transfer = FileTransfer {
                direction: TransferDirection::RemoteToLocal,
                file_name: "a.bin".into(),
                file_index: 1,
                file_count: 2,
                bytes_transferred: 5,
                total_bytes: None,
                state,
            };
            reporter.message(&transfer, true, now)
        };
        let json = send(TransferState::Started, now).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "sessionId": Uuid::nil(),
                "direction": "remoteToLocal",
                "fileName": "a.bin",
                "fileIndex": 1,
                "fileCount": 2,
                "bytesTransferred": 5,
                "totalBytes": null,
                "state": "started",
                "pasteable": false,
            })
        );
        assert!(send(TransferState::Progress, now).is_some());
        assert!(send(TransferState::Progress, now).is_none());
        assert!(send(TransferState::Progress, now + TRANSFER_INTERVAL).is_some());
        assert!(send(TransferState::Done, now + TRANSFER_INTERVAL).is_some());
    }

    #[test]
    fn dom_buttons_map_to_rfb_mask() {
        assert_eq!(vnc_mask(0), 0);
        assert_eq!(vnc_mask(1), 1); // left
        assert_eq!(vnc_mask(2), 4); // right
        assert_eq!(vnc_mask(4), 2); // middle
        assert_eq!(vnc_mask(7), 7);
    }
}
