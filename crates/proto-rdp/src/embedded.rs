//! Mode A embedded pure-Rust RDP client powered by `IronRDP`.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ironrdp::connector::{
    self, AudioPlaybackMode, BitmapConfig, ClientConnector, ConnectionOutcome, ConnectionResult,
    Credentials, DesktopSize, ServerName,
};
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::input::{Database, MouseButton, MousePosition, Operation, Scancode, WheelRotations};
use ironrdp::pdu::gcc::{self, ConnectionType, KeyboardType};
use ironrdp::pdu::geometry::Rectangle as _;
use ironrdp::pdu::rdp::capability_sets::{MajorPlatformType, RailSupportLevel};
use ironrdp::pdu::rdp::client_info::{PerformanceFlags, TimezoneInfo};
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{ActiveStageBuilder, ActiveStageOutput, GracefulDisconnectReason};
use ironrdp_tokio::{NetworkClient, TokioFramed};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest as _, Sha256};
use socket2::SockRef;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{Duration, MissedTickBehavior};

use ironrdp::cliprdr::CliprdrClient;
use ironrdp::session::ActiveStage;
use ironrdp::svc::SvcProcessorMessages;

use crate::audio;
use crate::clipboard::{
    signal_messages, ChannelBackend, ClipOutput, ClipState, ClipboardSignal, FileTransfer,
    TransferDirection,
};
use crate::config::{CertificateCheck, RdpConnectConfig};
use crate::error::{ProtoRdpError, Result};
use crate::exceptions::Thumbprint;
use crate::handshake::{self, OPENING_TIMEOUT};
use crate::outbound::Outbound;
use crate::problem::DisconnectKind;
use crate::relay::RemoteFiles;

/// How often a running clipboard upload is checked for having been given up.
const CLIP_TICK: Duration = Duration::from_secs(1);

/// Bytes on their way to the server that the system holds.
const SEND_BUFFER: usize = 256 * 1024;

/// Dirty-rectangle RGBA framebuffer patch emitted by an embedded RDP session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpFrameUpdate {
    /// Left pixel coordinate of the updated rectangle.
    pub x: u16,
    /// Top pixel coordinate of the updated rectangle.
    pub y: u16,
    /// Width of the updated rectangle in pixels.
    pub width: u16,
    /// Height of the updated rectangle in pixels.
    pub height: u16,
    /// Tightly packed RGBA8888 pixel bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

/// How a session ended, as far as connecting again is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    /// The user signed out or disconnected from inside the remote desktop.
    SignedOut,
    /// The server ended it on purpose: an administrator, a time limit, or the
    /// same account signed in elsewhere. Connecting again would undo that.
    ByServer,
    /// Everything else: the network, a restart or a fault.
    Lost,
}

impl SessionEnd {
    /// From the server's Set Error Info code (MS-RDPBCGR 2.2.5.1.1). The Windows
    /// RDP control reports the same codes as `ExtendedDisconnectReason`.
    pub fn from_code(code: u32) -> Self {
        match code {
            // Logoff by a tool in the session, disconnect by the user, logoff by the user.
            0x02 | 0x0B | 0x0C => Self::SignedOut,
            // Disconnect by a tool, idle and active limit, another connection,
            // denied, no privileges, fresh credentials, session locked.
            0x01 | 0x03..=0x05 | 0x07 | 0x09 | 0x0A | 0x1C => Self::ByServer,
            _ => Self::Lost,
        }
    }

    /// A server that sends no code only tells who asked for the disconnect.
    fn from_disconnect(code: Option<u32>, reason: &GracefulDisconnectReason) -> Self {
        match (code, reason) {
            (Some(code), _) => Self::from_code(code),
            (None, GracefulDisconnectReason::UserInitiated) => Self::SignedOut,
            (None, GracefulDisconnectReason::ServerInitiated) => Self::ByServer,
            (None, GracefulDisconnectReason::Other(_)) => Self::Lost,
        }
    }
}

/// Events emitted by an active [`EmbeddedRdpSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RdpEvent {
    /// Initial handshake completed with the negotiated desktop size.
    Connected {
        /// Negotiated desktop width in pixels.
        width: u16,
        /// Negotiated desktop height in pixels.
        height: u16,
    },
    /// Graphics update for a dirty region of the desktop.
    FrameUpdate(RdpFrameUpdate),
    /// The remote clipboard now holds this text (copy on the server).
    ClipboardText(String),
    /// Files were copied on the server. They stay there until they are pasted
    /// in another session or asked for with [`RdpInput::FetchFiles`].
    RemoteFiles(RemoteFiles),
    /// The files offered last are no longer on the server's clipboard.
    RemoteFilesGone,
    /// Files copied on the server were downloaded to these local paths.
    ClipboardFiles(Vec<PathBuf>),
    /// A clipboard file copy started, went on or ended.
    FileTransfer(FileTransfer),
    /// Session ended gracefully or due to an error.
    Terminated {
        /// What it ended with, which decides whether to connect again.
        end: SessionEnd,
        /// Human-readable termination reason.
        reason: String,
    },
}

/// Mouse button identifiers forwarded to the remote RDP desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RdpMouseButton {
    /// Primary left mouse button.
    Left,
    /// Secondary right mouse button.
    Right,
    /// Middle scroll-wheel button.
    Middle,
}

/// Input actions sent from the UI to an active [`EmbeddedRdpSession`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RdpInput {
    /// Absolute pointer move within the remote desktop.
    MouseMove {
        /// X coordinate in pixels.
        x: u16,
        /// Y coordinate in pixels.
        y: u16,
    },
    /// Mouse button press or release.
    MouseButton {
        /// Target button.
        button: RdpMouseButton,
        /// `true` for button press, `false` for release.
        pressed: bool,
    },
    /// Mouse wheel scroll delta.
    Wheel {
        /// `true` for vertical scroll, `false` for horizontal.
        vertical: bool,
        /// Signed wheel rotation units.
        delta: i16,
    },
    /// Keyboard scancode press or release.
    Key {
        /// Hardware keyboard scancode.
        scancode: u16,
        /// Whether this is an extended (`0xE0`) scancode.
        extended: bool,
        /// `true` for key down, `false` for key up.
        pressed: bool,
    },
    /// Local clipboard text to offer to the server (sent on focus / before paste).
    ClipboardText {
        /// Plain text from the local clipboard.
        text: String,
    },
    /// Local clipboard files/folders to offer to the server.
    ClipboardFiles {
        /// Paths copied in the local file manager.
        paths: Vec<PathBuf>,
    },
    /// Offer files copied in another session, or take that offer back.
    #[serde(skip)]
    RelayFiles {
        /// The files, `None` when they can no longer be read.
        files: Option<RemoteFiles>,
    },
    /// Download the files on the server's clipboard for a paste on this computer.
    FetchFiles,
    /// Stop a running clipboard file copy.
    CancelFileTransfer {
        /// Which of the two possible copies.
        direction: TransferDirection,
    },
    /// Request a graceful session disconnect.
    Disconnect,
}

/// Extract a tightly packed RGBA8888 sub-rectangle from a full framebuffer.
///
/// Out-of-bounds coordinates are clamped cleanly so callers never panic.
pub fn extract_rgba_region(
    image: &[u8],
    stride_width: u16,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
) -> Vec<u8> {
    let stride_bytes = usize::from(stride_width).saturating_mul(4);
    if stride_bytes == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let total_rows = image.len() / stride_bytes;
    let start_x = usize::from(x).min(usize::from(stride_width));
    let copy_w = usize::from(width).min(usize::from(stride_width).saturating_sub(start_x));
    let start_y = usize::from(y).min(total_rows);
    let copy_h = usize::from(height).min(total_rows.saturating_sub(start_y));

    let mut out = Vec::with_capacity(copy_w.saturating_mul(copy_h).saturating_mul(4));
    let row_bytes = copy_w.saturating_mul(4);
    for row in start_y..start_y.saturating_add(copy_h) {
        let offset = row
            .saturating_mul(stride_bytes)
            .saturating_add(start_x.saturating_mul(4));
        if let Some(slice) = image.get(offset..offset.saturating_add(row_bytes)) {
            out.extend_from_slice(slice);
        }
    }
    out
}

/// Build an `ironrdp::connector::Config` from [`RdpConnectConfig`] and target dimensions.
#[allow(deprecated)]
pub fn build_connector_config(
    config: &RdpConnectConfig,
    width: u16,
    height: u16,
) -> connector::Config {
    let login = config.login();
    connector::Config {
        desktop_size: DesktopSize { width, height },
        monitor_layout: None,
        desktop_scale_factor: 100,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: true,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        credentials: Credentials::UsernamePassword {
            username: login.0,
            password: config.password.as_str().to_string(),
        },
        domain: login.1,
        client_build: 0,
        client_name: config.client_name.clone(),
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: 0,
        connection_type: ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: Some(BitmapConfig {
            lossy_compression: true,
            color_depth: 32,
            codecs: Default::default(),
            drawing_orders: false,
        }),
        dig_product_id: String::new(),
        client_dir: String::new(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
        platform: MajorPlatformType::UNSPECIFIED,
        hardware_id: None,
        request_data: None,
        autologon: true,
        enable_audio_playback: false,
        enable_audio_capture: false,
        redirect_multiple_audio_devices: false,
        audio_playback_mode: Some(if config.sound && audio::available() {
            AudioPlaybackMode::Client
        } else {
            AudioPlaybackMode::Disabled
        }),
        performance_flags: PerformanceFlags::default(),
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        dynamic_time_zone: None,
        compression_type: None,
        enable_server_pointer: false,
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
        rdp_version: gcc::RdpVersion::V5_PLUS,
    }
}

pub(crate) struct NoopNetworkClient;

impl NetworkClient for NoopNetworkClient {
    async fn send(
        &mut self,
        _network_request: &connector::sspi::generator::NetworkRequest,
    ) -> connector::ConnectorResult<Vec<u8>> {
        Err(connector::general_err!(
            "external KDC proxy network requests are not configured"
        ))
    }
}

/// Handle for driving an active Mode A embedded `IronRDP` session.
#[derive(Clone)]
pub struct EmbeddedRdpSession {
    input_tx: mpsc::Sender<RdpInput>,
}

impl fmt::Debug for EmbeddedRdpSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddedRdpSession").finish_non_exhaustive()
    }
}

impl EmbeddedRdpSession {
    /// Connect to an RDP server via pure-Rust `IronRDP` + `rustls-ring` TLS.
    pub async fn connect(
        config: RdpConnectConfig,
        viewport_width: u16,
        viewport_height: u16,
    ) -> Result<(Self, mpsc::Receiver<RdpEvent>)> {
        config.validate()?;
        let (width, height) = config.dimensions(viewport_width, viewport_height);
        if width == 0 || height == 0 {
            return Err(ProtoRdpError::InvalidConfig(
                "desktop dimensions must be non-zero",
            ));
        }

        tracing::debug!(width, height, "embedded rdp: requested desktop size");

        let (clip_tx, mut clip_rx) = mpsc::unbounded_channel::<ClipboardSignal>();
        let (conn_result, tls_framed) =
            // Boxed: keeps the large connect state machines off the caller's stack.
            match Box::pin(establish(&config, width, height, config.nla, clip_tx.clone())).await {
                Ok(done) => done,
                Err(err) if is_standard_security_only(&err) => {
                    return Err(ProtoRdpError::StandardSecurityOnly(err.to_string()));
                }
                // No second try without NLA: the server would get the password
                // itself. The person decides that, for this host.
                Err(err) => return Err(err),
            };

        let negotiated_w = conn_result.desktop_size.width;
        let negotiated_h = conn_result.desktop_size.height;

        let clipboard_channel = conn_result
            .static_channels
            .get_channel_id_by_type::<CliprdrClient>();
        let mut active_stage = ActiveStageBuilder {
            static_channels: conn_result.static_channels,
            user_channel_id: conn_result.user_channel_id,
            io_channel_id: conn_result.io_channel_id,
            message_channel_id: conn_result.message_channel_id,
            share_id: conn_result.share_id,
            compression_type: conn_result.compression_type,
            enable_server_pointer: conn_result.enable_server_pointer,
            pointer_software_rendering: conn_result.pointer_software_rendering,
        }
        .build();

        let mut image = DecodedImage::new(PixelFormat::RgbA32, negotiated_w, negotiated_h);

        let (input_tx, mut input_rx) = mpsc::channel::<RdpInput>(128);
        let (event_tx, event_rx) = mpsc::channel::<RdpEvent>(64);

        tracing::debug!(
            host = %config.host,
            port = config.port,
            width = negotiated_w,
            height = negotiated_h,
            "embedded rdp session connected"
        );

        let _ = event_tx
            .send(RdpEvent::Connected {
                width: negotiated_w,
                height: negotiated_h,
            })
            .await;

        tokio::spawn(async move {
            let mut input_db = Database::new();
            let mut clip = ClipState::new(clipboard_download_dir(), clip_tx);
            let (mut reader, writer) = ironrdp_tokio::split_tokio_framed(tls_framed);
            let mut out = Outbound::new(writer.into_inner_no_leftover(), clipboard_channel);
            let mut clip_tick = tokio::time::interval(CLIP_TICK);
            clip_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut end = SessionEnd::Lost;
            let reason = loop {
                // Whatever the last step did on the clipboard: tell the host
                // application, then offer content that had to wait.
                if clip.apply_pending() {
                    if let Some(frame) = clipboard_frame(
                        &mut active_stage,
                        ClipboardSignal::AnnounceLocal,
                        &mut clip,
                    ) {
                        if let Err(err) = out.send(frame).await {
                            break err.to_string();
                        }
                    }
                }
                if !send_outputs(&mut clip, &event_tx).await {
                    break "ui receiver closed".into();
                }
                tokio::select! {
                    signal = clip_rx.recv(), if !out.is_full() => {
                        let Some(signal) = signal else { continue };
                        if let Some(frame) = clipboard_frame(&mut active_stage, signal, &mut clip) {
                            if let Err(err) = out.send(frame).await {
                                break err.to_string();
                            }
                            clip.sent(Instant::now());
                        }
                    }
                    () = out.written(), if out.is_full() => {}
                    _ = clip_tick.tick(), if clip.needs_tick() => {
                        // The server waits for us, not we for it.
                        if out.is_busy() {
                            clip.sent(Instant::now());
                        }
                        clip.tick(Instant::now());
                    }
                    pdu = reader.read_pdu() => {
                        match pdu {
                            Ok((action, payload)) => {
                                match active_stage.process(&mut image, action, &payload, None) {
                                    Ok(outputs) => {
                                        let mut terminate_reason = None;
                                        for output in outputs {
                                            match output {
                                                ActiveStageOutput::ResponseFrame(frame) => {
                                                    if let Err(err) = out.send(frame).await {
                                                        terminate_reason = Some(err.to_string());
                                                        break;
                                                    }
                                                }
                                                ActiveStageOutput::GraphicsUpdate(region) => {
                                                    let x = region.left;
                                                    let y = region.top;
                                                    let w = region.width();
                                                    let h = region.height();
                                                    let rgba = extract_rgba_region(
                                                        image.data(),
                                                        image.width(),
                                                        x,
                                                        y,
                                                        w,
                                                        h,
                                                    );
                                                    let update = RdpFrameUpdate {
                                                        x,
                                                        y,
                                                        width: w,
                                                        height: h,
                                                        rgba,
                                                    };
                                                    if event_tx.send(RdpEvent::FrameUpdate(update)).await.is_err() {
                                                        terminate_reason = Some("ui receiver closed".into());
                                                        break;
                                                    }
                                                }
                                                ActiveStageOutput::Terminate(graceful) => {
                                                    let code = active_stage.take_server_error_info().map(|info| info.as_u32());
                                                    end = SessionEnd::from_disconnect(code, &graceful);
                                                    terminate_reason = Some(graceful.to_string());
                                                    break;
                                                }
                                                _ => {}
                                            }
                                        }
                                        if let Some(r) = terminate_reason {
                                            break r;
                                        }
                                    }
                                    Err(err) => break err.to_string(),
                                }
                            }
                            Err(err) => break err.to_string(),
                        }
                    }
                    input = input_rx.recv() => {
                        match input {
                            Some(RdpInput::Disconnect) | None => {
                                if let Ok(outputs) = active_stage.graceful_shutdown() {
                                    for output in outputs {
                                        if let ActiveStageOutput::ResponseFrame(frame) = output {
                                            let _ = out.send(frame).await;
                                        }
                                    }
                                }
                                break "disconnected by client".into();
                            }
                            Some(local @ (RdpInput::ClipboardText { .. } | RdpInput::ClipboardFiles { .. } | RdpInput::RelayFiles { .. })) => {
                                let changed = match local {
                                    RdpInput::ClipboardText { text } => clip.set_local_text(text),
                                    RdpInput::ClipboardFiles { paths } => clip.set_local_files(paths),
                                    RdpInput::RelayFiles { files } => clip.set_relayed(files.as_ref()),
                                    _ => false,
                                };
                                if changed {
                                    tracing::debug!("cliprdr: local clipboard changed");
                                    if let Some(frame) = clipboard_frame(
                                        &mut active_stage,
                                        ClipboardSignal::AnnounceLocal,
                                        &mut clip,
                                    ) {
                                        if let Err(err) = out.send(frame).await {
                                            break err.to_string();
                                        }
                                    }
                                }
                            }
                            Some(RdpInput::FetchFiles) => {
                                if !clip.fetch() {
                                    tracing::debug!("cliprdr: no files to fetch");
                                }
                            }
                            Some(RdpInput::CancelFileTransfer { direction }) => {
                                clip.cancel_transfer(direction, Instant::now());
                            }
                            Some(evt) => {
                                let op = translate_input(evt);
                                let fastpath_events = input_db.apply([op]);
                                match active_stage.process_fastpath_input(&mut image, &fastpath_events) {
                                    Ok(outputs) => {
                                        let mut input_error = None;
                                        for output in outputs {
                                            if let ActiveStageOutput::ResponseFrame(frame) = output {
                                                if let Err(err) = out.send(frame).await {
                                                    input_error = Some(err.to_string());
                                                    break;
                                                }
                                            }
                                        }
                                        if let Some(err) = input_error {
                                            break err;
                                        }
                                    }
                                    Err(err) => break err.to_string(),
                                }
                            }
                        }
                    }
                }
            };

            out.finish().await;
            for direction in [
                TransferDirection::RemoteToLocal,
                TransferDirection::LocalToRemote,
            ] {
                clip.cancel_transfer(direction, Instant::now());
            }
            let _ = send_outputs(&mut clip, &event_tx).await;
            // Deletes its downloaded files.
            drop(clip);
            tracing::info!("embedded rdp session ended ({end:?}): {reason}");
            let _ = event_tx.send(RdpEvent::Terminated { end, reason }).await;
        });

        Ok((Self { input_tx }, event_rx))
    }

    /// Forward a pointer or keyboard input event to the active RDP session.
    pub async fn send_input(&self, input: RdpInput) -> Result<()> {
        self.input_tx
            .send(input)
            .await
            .map_err(|_| ProtoRdpError::ChannelClosed)
    }

    /// Request a graceful disconnect of the embedded RDP session.
    pub async fn disconnect(&self) -> Result<()> {
        let _ = self.input_tx.send(RdpInput::Disconnect).await;
        Ok(())
    }
}

type TlsFramed = TokioFramed<ironrdp_tls::TlsStream<TcpStream>>;

/// Resolve the host and connect: the two fail for different reasons.
async fn open_socket(config: &RdpConnectConfig) -> Result<TcpStream> {
    let addresses: Vec<_> = tokio::net::lookup_host(config.endpoint())
        .await
        .map_err(|err| ProtoRdpError::HostNotFound(err.to_string()))?
        .collect();
    let stream = TcpStream::connect(addresses.as_slice())
        .await
        .map_err(ProtoRdpError::Connect)?;
    // A mouse move must not wait until the server has confirmed what went before.
    if let Err(err) = stream.set_nodelay(true) {
        tracing::debug!(%err, "rdp: small packets may wait");
    }
    // What the system has taken cannot be overtaken any more, see `outbound`.
    if let Err(err) = SockRef::from(&stream).set_send_buffer_size(SEND_BUFFER) {
        tracing::debug!(%err, "rdp: send buffer kept as it is");
    }
    Ok(stream)
}

/// Keeps the cause sspi gives (e.g. logon denied), not just "[CredSSP]".
pub(crate) fn connector_error(err: &connector::ConnectorError, nla: bool) -> ProtoRdpError {
    ProtoRdpError::Connector {
        detail: err.report().to_string(),
        problem: DisconnectKind::from_connector(err, nla),
    }
}

/// TCP connect, security negotiation (CredSSP when `nla`), TLS and the RDP
/// connection sequence.
async fn establish(
    config: &RdpConnectConfig,
    width: u16,
    height: u16,
    nla: bool,
    clip_tx: mpsc::UnboundedSender<ClipboardSignal>,
) -> Result<(ConnectionResult, TlsFramed)> {
    let stream = tokio::time::timeout(config.connect_timeout, open_socket(config))
        .await
        .map_err(|_| ProtoRdpError::Timeout)??;
    let client_addr = stream.local_addr()?;

    let mut connector_cfg = build_connector_config(config, width, height);
    connector_cfg.enable_credssp = nla;
    let mut connector = ClientConnector::new(connector_cfg, client_addr);
    if config.clipboard {
        connector.attach_static_channel(CliprdrClient::new(Box::new(ChannelBackend::new(clip_tx))));
    }
    if let Some((sound, devices)) = config
        .sound
        .then(|| audio::channels(&config.client_name))
        .flatten()
    {
        connector.attach_static_channel(sound);
        connector.attach_static_channel(devices);
    }
    let mut framed = TokioFramed::new(stream);

    // Nobody has to do anything on the server before the login, so these two
    // steps get no more time than the connection itself.
    let should_upgrade = tokio::time::timeout(
        config.connect_timeout,
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await
    .map_err(|_| ProtoRdpError::Timeout)?
    // Before any login: NLA has not started.
    .map_err(|err| connector_error(&err, false))?;

    let (stream, leftover) = framed.into_inner();
    let Upgraded {
        stream: tls_stream,
        public_key: server_public_key,
        ..
    } = tokio::time::timeout(config.connect_timeout, upgrade_tls(stream, config))
        .await
        .map_err(|_| ProtoRdpError::Timeout)??;

    let _ = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let mut tls_framed = TokioFramed::new_with_leftover(tls_stream, leftover);

    let outcome = Box::pin(handshake::finalize(
        connector,
        &mut tls_framed,
        &mut NoopNetworkClient,
        ServerName::new(config.host.clone()),
        server_public_key,
        nla,
        OPENING_TIMEOUT,
    ))
    .await?;

    let conn_result = match outcome {
        ConnectionOutcome::Connected(res) => res,
        // The rest of the message can hold a login: not in the error.
        ConnectionOutcome::Redirected(to) => {
            return Err(ProtoRdpError::Connector {
                detail: format!(
                    "server redirected the connection to session {}",
                    to.session_id
                ),
                problem: Some(DisconnectKind::Redirected),
            });
        }
    };
    Ok((conn_result, tls_framed))
}

/// The certificate of a server, see [`look_at_certificate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Looked {
    /// As Windows stores it.
    pub thumbprint: Thumbprint,
    /// The person has accepted it before; otherwise a trusted authority vouches
    /// for it.
    pub accepted: bool,
}

/// Look at the certificate of a server before Windows' own client connects to it.
/// No login is sent. [`ProtoRdpError::CertificateRejected`] when no authority this
/// computer trusts vouches for it and the person has not accepted it.
pub async fn look_at_certificate(config: &RdpConnectConfig, timeout: Duration) -> Result<Looked> {
    let look = async {
        let stream = open_socket(config).await?;
        let mut connector = ClientConnector::new(
            build_connector_config(config, 800, 600),
            stream.local_addr()?,
        );
        let mut framed = TokioFramed::new(stream);
        ironrdp_tokio::connect_begin(&mut framed, &mut connector)
            .await
            .map_err(|err| connector_error(&err, false))?;
        let upgraded = upgrade_tls(framed.into_inner_no_leftover(), config).await?;
        Ok(Looked {
            thumbprint: upgraded.thumbprint,
            accepted: upgraded.accepted,
        })
    };
    tokio::time::timeout(timeout, Box::pin(look))
        .await
        .map_err(|_| ProtoRdpError::Timeout)?
}

/// Fingerprint of a certificate as `openssl x509 -fingerprint -sha256` shows it.
fn certificate_fingerprint(der: &[u8]) -> String {
    let hex: Vec<String> = Sha256::digest(der)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    format!("SHA256:{}", hex.join(":"))
}

struct Upgraded {
    stream: ironrdp_tls::TlsStream<TcpStream>,
    public_key: Vec<u8>,
    thumbprint: Thumbprint,
    /// The certificate was taken because the person had accepted it.
    accepted: bool,
}

/// TLS handshake. With the check on it goes on only with a certificate that a
/// trusted authority has issued for this host, or with the accepted one; in both
/// cases the server has to prove that it holds the certificate's key.
async fn upgrade_tls(stream: TcpStream, config: &RdpConnectConfig) -> Result<Upgraded> {
    let taken = Arc::new(AtomicBool::new(false));
    let upgraded = match &config.certificate {
        CertificateCheck::Off => ironrdp_tls::upgrade(stream, &config.host).await,
        CertificateCheck::On { accepted } => {
            let rejected = Arc::new(Mutex::new(None));
            let slot = Arc::clone(&rejected);
            let accepted = accepted.clone();
            let taken = Arc::clone(&taken);
            let check = Arc::new(move |der: &[u8], _: &str, reason: &str| {
                let fingerprint = certificate_fingerprint(der);
                if accepted.as_deref() == Some(fingerprint.as_str()) {
                    taken.store(true, Ordering::Relaxed);
                    return true;
                }
                tracing::warn!(%fingerprint, reason, "rdp server certificate rejected");
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(fingerprint);
                }
                false
            });
            let upgraded = ironrdp_tls::upgrade_with_certificate_validation_callback(
                stream,
                &config.host,
                check,
            )
            .await;
            if let Some(fingerprint) = rejected.lock().ok().and_then(|mut slot| slot.take()) {
                return Err(ProtoRdpError::CertificateRejected { fingerprint });
            }
            upgraded
        }
    };
    let (tls_stream, cert) = upgraded.map_err(|err| tls_upgrade_error(&err))?;
    let public_key = ironrdp_tls::extract_tls_server_public_key(&cert)
        .ok_or_else(|| ProtoRdpError::Tls("missing server public key in certificate".into()))?
        .to_vec();
    let shown = tls_stream.get_ref().1.peer_certificates();
    let shown = shown
        .and_then(|chain| chain.first())
        .ok_or_else(|| ProtoRdpError::Tls("the server showed no certificate".into()))?;
    let thumbprint = Sha1::digest(shown).into();
    let accepted = taken.load(Ordering::Relaxed);
    Ok(Upgraded {
        stream: tls_stream,
        public_key,
        thumbprint,
        accepted,
    })
}

/// Tell a server that ends the TLS handshake (reset such as Windows error 10054,
/// early close, no common version or cipher) from other TLS failures.
fn tls_upgrade_error(err: &std::io::Error) -> ProtoRdpError {
    use std::io::ErrorKind;
    let msg = err.to_string();
    let closed = matches!(
        err.kind(),
        ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::BrokenPipe
            | ErrorKind::UnexpectedEof
    );
    let refused = [
        "HandshakeFailure",
        "ProtocolVersion",
        "peer is incompatible",
    ]
    .iter()
    .any(|k| msg.contains(k));
    if closed || refused {
        ProtoRdpError::TlsHandshakeRefused(msg)
    } else {
        ProtoRdpError::Tls(msg)
    }
}

/// Whether the server turned down TLS and NLA and offered only the old
/// Standard RDP Security.
fn is_standard_security_only(err: &ProtoRdpError) -> bool {
    matches!(err, ProtoRdpError::Connector { detail, .. } if detail.contains("Standard RDP Security"))
}

/// Encode the channel PDUs for a clipboard signal into a frame for the server.
fn clipboard_frame(
    stage: &mut ActiveStage,
    signal: ClipboardSignal,
    clip: &mut ClipState,
) -> Option<Vec<u8>> {
    let cliprdr = stage.get_svc_processor_mut::<CliprdrClient>()?;
    let messages = signal_messages(cliprdr, signal, clip)?;
    if messages.is_empty() {
        return None;
    }
    stage
        .process_svc_processor_messages(SvcProcessorMessages::<CliprdrClient>::new(messages))
        .ok()
}

/// Forward what the clipboard produced; `false` when nobody listens any more.
async fn send_outputs(clip: &mut ClipState, events: &mpsc::Sender<RdpEvent>) -> bool {
    for output in clip.take_outputs() {
        let event = match output {
            ClipOutput::Text(text) => RdpEvent::ClipboardText(text),
            ClipOutput::Files(paths) => RdpEvent::ClipboardFiles(paths),
            ClipOutput::Transfer(transfer) => RdpEvent::FileTransfer(transfer),
            ClipOutput::Offered(files) => RdpEvent::RemoteFiles(files),
            ClipOutput::Withdrawn => RdpEvent::RemoteFilesGone,
        };
        if events.send(event).await.is_err() {
            return false;
        }
    }
    true
}

/// `%TEMP%` can hold short names (`C:\Users\LONGNA~1`). The clipboard gives file
/// paths back in their long form, and the files would then look like a new
/// local copy to be offered to the server.
fn long_path(path: PathBuf) -> PathBuf {
    let Ok(full) = path.canonicalize() else {
        return path;
    };
    // `\\?\C:\...`: not every program takes that spelling.
    match full.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if plain.as_bytes().get(1) == Some(&b':') => PathBuf::from(plain),
        Some(_) => path,
        None => full,
    }
}

/// Per-session folder for files copied on the server (removed at session end).
fn clipboard_download_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    // Not in a folder shared by all sessions: on Linux another user could own it.
    long_path(std::env::temp_dir()).join(format!(
        "rustremote-clipboard-{}-{stamp}",
        std::process::id()
    ))
}

fn translate_input(input: RdpInput) -> Operation {
    match input {
        RdpInput::MouseMove { x, y } => Operation::MouseMove(MousePosition { x, y }),
        RdpInput::MouseButton { button, pressed } => {
            let btn = match button {
                RdpMouseButton::Left => MouseButton::Left,
                RdpMouseButton::Right => MouseButton::Right,
                RdpMouseButton::Middle => MouseButton::Middle,
            };
            if pressed {
                Operation::MouseButtonPressed(btn)
            } else {
                Operation::MouseButtonReleased(btn)
            }
        }
        RdpInput::Wheel { vertical, delta } => Operation::WheelRotations(WheelRotations {
            is_vertical: vertical,
            rotation_units: delta,
        }),
        RdpInput::Key {
            scancode,
            extended,
            pressed,
        } => {
            let code = Scancode::from_u8(extended, (scancode & 0xFF) as u8);
            if pressed {
                Operation::KeyPressed(code)
            } else {
                Operation::KeyReleased(code)
            }
        }
        RdpInput::Disconnect
        | RdpInput::ClipboardText { .. }
        | RdpInput::ClipboardFiles { .. }
        | RdpInput::RelayFiles { .. }
        | RdpInput::FetchFiles
        | RdpInput::CancelFileTransfer { .. } => Operation::MouseMove(MousePosition { x: 0, y: 0 }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::{build_connector_config, extract_rgba_region};
    use crate::config::{CertificateCheck, RdpConnectConfig};
    use crate::error::ProtoRdpError;
    use crate::problem::DisconnectKind;
    use rustremote_core::protocol::{RdpMode, RdpResolution};
    use std::time::Duration;
    use zeroize::Zeroizing;

    #[test]
    fn a_sign_out_is_told_apart_from_a_lost_connection() {
        use super::SessionEnd::{self, ByServer, Lost, SignedOut};
        use ironrdp::session::GracefulDisconnectReason as Reason;
        for (code, end) in [
            (0x02, SignedOut),
            (0x0B, SignedOut),
            (0x0C, SignedOut),
            (0x01, ByServer),
            (0x03, ByServer),
            (0x05, ByServer),
            (0x1C, ByServer),
            // The remote computer restarts or something in it crashed.
            (0x19, Lost),
            (0x1A, Lost),
            (0x17, Lost),
            (0x10C9, Lost),
        ] {
            assert_eq!(SessionEnd::from_code(code), end, "{code:#x}");
        }
        // The code wins over the bare reason, which old servers send alone.
        let of = |code, reason| SessionEnd::from_disconnect(code, &reason);
        assert_eq!(of(Some(0x0C), Reason::Other("x".into())), SignedOut);
        assert_eq!(of(Some(0x1A), Reason::UserInitiated), Lost);
        assert_eq!(of(None, Reason::UserInitiated), SignedOut);
        assert_eq!(of(None, Reason::ServerInitiated), ByServer);
        assert_eq!(of(None, Reason::Other("x".into())), Lost);
    }

    fn connector_error(detail: &str) -> ProtoRdpError {
        ProtoRdpError::Connector {
            detail: detail.into(),
            problem: None,
        }
    }

    #[test]
    fn build_connector_config_maps_fields() {
        let cfg = RdpConnectConfig {
            host: "10.0.0.5".into(),
            port: 3389,
            dial: None,
            username: "admin".into(),
            password: Zeroizing::new("pw".into()),
            domain: Some("LAB".into()),
            mode: RdpMode::Embedded,
            resolution: RdpResolution::Fixed {
                width: 1280,
                height: 720,
            },
            connect_timeout: Duration::from_secs(10),
            client_name: "RustRemote".into(),
            nla: true,
            sound: true,
            clipboard: true,
            certificate: CertificateCheck::Off,
        };
        let built = build_connector_config(&cfg, 1280, 720);
        assert_eq!(built.desktop_size.width, 1280);
        assert_eq!(built.desktop_size.height, 720);
        assert_eq!(built.domain.as_deref(), Some("LAB"));
        assert!(built.enable_tls);
        assert!(built.enable_credssp);
    }

    #[test]
    fn extract_rgba_region_slices_dirty_rect_and_clamps_bounds() {
        // 4x2 RGBA image where each pixel is [x, y, 0, 255]
        let mut img = Vec::new();
        for y in 0u8..2 {
            for x in 0u8..4 {
                img.extend_from_slice(&[x, y, 0, 255]);
            }
        }

        let sub = extract_rgba_region(&img, 4, 1, 0, 2, 2);
        assert_eq!(
            sub,
            vec![
                1, 0, 0, 255, 2, 0, 0, 255, // row 0: x=1,2
                1, 1, 0, 255, 2, 1, 0, 255, // row 1: x=1,2
            ]
        );

        // Out-of-bounds rectangle clamps safely without panicking
        let clamped = extract_rgba_region(&img, 4, 3, 1, 10, 10);
        assert_eq!(clamped, vec![3, 1, 0, 255]);
    }

    #[test]
    fn standard_security_only_is_told_apart_from_other_negotiation_errors() {
        use super::is_standard_security_only;
        let refused = connector_error(
            "[negotiation failure] negotiation failure: server only supports Standard RDP Security",
        );
        assert!(is_standard_security_only(&refused));
        let other = connector_error("[negotiation failure] HYBRID_REQUIRED_BY_SERVER");
        assert!(!is_standard_security_only(&other));
        assert!(!is_standard_security_only(&ProtoRdpError::Tls(
            "Standard RDP Security".into()
        )));
    }

    #[tokio::test]
    async fn a_closed_port_and_an_unknown_name_are_told_apart() {
        let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let err = connect_checking(port, CertificateCheck::Off).await;
        assert_eq!(err.problem(), Some(DisconnectKind::ConnectFailed), "{err}");

        // Not a valid name, so no name server is asked.
        let mut config = config_for("no such host", port, false, CertificateCheck::Off);
        // macOS looks for it in the local network first, for five seconds.
        config.connect_timeout = Duration::from_secs(20);
        let err = super::EmbeddedRdpSession::connect(config, 800, 600)
            .await
            .unwrap_err();
        assert_eq!(err.problem(), Some(DisconnectKind::HostNotFound), "{err}");
    }

    #[test]
    fn tls_handshake_refusals_are_told_apart() {
        use std::io::{Error, ErrorKind};
        let refused = |err: Error| {
            matches!(
                super::tls_upgrade_error(&err),
                ProtoRdpError::TlsHandshakeRefused(_)
            )
        };
        assert!(refused(ErrorKind::ConnectionReset.into()));
        assert!(refused(Error::new(
            ErrorKind::UnexpectedEof,
            "tls handshake eof"
        )));
        assert!(refused(Error::new(
            ErrorKind::InvalidData,
            "received fatal alert: ProtocolVersion"
        )));
        assert!(!refused(Error::other("peer certificate is missing")));
    }

    /// X.224 connection confirm selecting `PROTOCOL_HYBRID`.
    const AGREES_TO_TLS: [u8; 19] = [
        0x03, 0x00, 0x00, 0x13, 0x0e, 0xd0, 0x00, 0x00, 0x12, 0x34, 0x00, 0x02, 0x00, 0x08, 0x00,
        0x02, 0x00, 0x00, 0x00,
    ];

    /// A server that agrees to TLS and then resets, like Windows 7 without TLS 1.2.
    #[tokio::test]
    async fn server_closing_in_the_tls_handshake_is_reported_as_refused() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await.unwrap();
            socket.write_all(&AGREES_TO_TLS).await.unwrap();
            // Client hello arrives; close without an answer.
            let _ = socket.read(&mut buf).await.unwrap();
        });
        let config = RdpConnectConfig {
            host: "127.0.0.1".into(),
            port,
            dial: None,
            username: "u".into(),
            password: Zeroizing::new("p".into()),
            domain: None,
            mode: RdpMode::Embedded,
            resolution: RdpResolution::FitToWindow,
            connect_timeout: Duration::from_secs(5),
            client_name: "RustRemote".into(),
            nla: true,
            sound: true,
            clipboard: true,
            certificate: CertificateCheck::Off,
        };
        let err = super::EmbeddedRdpSession::connect(config, 800, 600)
            .await
            .unwrap_err();
        assert!(
            matches!(err, ProtoRdpError::TlsHandshakeRefused(_)),
            "{err:?}"
        );
    }

    /// Silent from the start, or after it has agreed to TLS.
    #[tokio::test]
    async fn a_server_that_says_nothing_is_given_up() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        for answers in [false, true] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                if answers {
                    let _ = socket.read(&mut [0u8; 1024]).await.unwrap();
                    socket.write_all(&AGREES_TO_TLS).await.unwrap();
                }
                std::future::pending::<()>().await;
            });
            let mut config = config_for("127.0.0.1", port, true, CertificateCheck::Off);
            config.connect_timeout = Duration::from_secs(1);
            let connect = super::EmbeddedRdpSession::connect(config, 800, 600);
            let err = tokio::time::timeout(Duration::from_secs(20), connect)
                .await
                .expect("does not wait for ever")
                .unwrap_err();
            assert!(matches!(err, ProtoRdpError::Timeout), "{err:?}");
        }
    }

    /// Answers the RDP negotiation and a TLS handshake with `certificate`,
    /// signed with `key`, then hangs up. Serves `times` connections.
    // ring is the provider the client uses too.
    #[allow(deprecated)]
    async fn tls_server(
        certificate: rcgen::Certificate,
        key: &rcgen::KeyPair,
        times: usize,
    ) -> u16 {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio_rustls::rustls::{self, crypto::ring, pki_types::PrivatePkcs8KeyDer, sign};

        #[derive(Debug)]
        struct Always(Arc<sign::CertifiedKey>);
        impl rustls::server::ResolvesServerCert for Always {
            fn resolve(
                &self,
                _: rustls::server::ClientHello<'_>,
            ) -> Option<Arc<sign::CertifiedKey>> {
                Some(Arc::clone(&self.0))
            }
        }

        let key = PrivatePkcs8KeyDer::from(key.serialize_der()).into();
        let key = ring::sign::any_supported_type(&key).unwrap();
        let certified = sign::CertifiedKey::new(vec![certificate.der().clone()], key);
        let config = rustls::ServerConfig::builder_with_provider(ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Always(Arc::new(certified))));
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for _ in 0..times {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await.unwrap();
                // X.224 connection confirm selecting PROTOCOL_SSL.
                let confirm = [
                    0x03, 0x00, 0x00, 0x13, 0x0e, 0xd0, 0x00, 0x00, 0x12, 0x34, 0x00, 0x02, 0x00,
                    0x08, 0x00, 0x01, 0x00, 0x00, 0x00,
                ];
                socket.write_all(&confirm).await.unwrap();
                let _ = acceptor.accept(socket).await;
            }
        });
        port
    }

    /// A server that insists on NLA and answers every login with `status`. Its
    /// port, the fingerprint of its certificate and how many connections came.
    #[allow(deprecated)]
    async fn nla_server(status: u32) -> (u16, String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio_rustls::rustls::{self, crypto::ring, pki_types::PrivatePkcs8KeyDer};

        let made = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
        let fingerprint = super::certificate_fingerprint(made.cert.der());
        let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()).into();
        let config = rustls::ServerConfig::builder_with_provider(ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&connections);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                // requestedProtocols, the last field: is PROTOCOL_HYBRID among them?
                let nla = buf[n - 4] & 2 != 0;
                let mut answer = [
                    0x03, 0x00, 0x00, 0x13, 0x0e, 0xd0, 0x00, 0x00, 0x12, 0x34, 0x00, 0x02, 0x00,
                    0x08, 0x00, 0x02, 0x00, 0x00, 0x00,
                ];
                if !nla {
                    // RDP_NEG_FAILURE, HYBRID_REQUIRED_BY_SERVER.
                    answer[11] = 0x03;
                    answer[15] = 0x05;
                }
                socket.write_all(&answer).await.unwrap();
                if !nla {
                    continue;
                }
                let mut tls = acceptor.accept(socket).await.unwrap();
                let _ = tls.read(&mut buf).await.unwrap();
                // TSRequest { version [0] 6, errorCode [4] status }
                let mut refusal = vec![
                    0x30, 0x0d, 0xa0, 0x03, 0x02, 0x01, 0x06, 0xa4, 0x06, 0x02, 0x04,
                ];
                refusal.extend(status.to_be_bytes());
                tls.write_all(&refusal).await.unwrap();
                let _ = tls.shutdown().await;
            }
        });
        (port, fingerprint, connections)
    }

    #[tokio::test]
    async fn the_servers_reason_for_refusing_a_login_reaches_the_user() {
        for (status, problem) in [
            (0xC000_006D_u32, DisconnectKind::LoginFailed),
            (0xC000_005E, DisconnectKind::NoDomainController),
            (0xC000_0224, DisconnectKind::PasswordExpired),
            (0xC000_0234, DisconnectKind::AccountLocked),
        ] {
            let (port, fingerprint, _) = nla_server(status).await;
            let known = accepting(Some(&fingerprint));
            let err = connect_to("127.0.0.1", port, true, known).await;
            assert_eq!(err.problem(), Some(problem), "{err}");
        }
    }

    #[tokio::test]
    async fn a_failed_nla_login_is_not_tried_again_without_nla() {
        // STATUS_NOT_SUPPORTED: the server gives no reason we know.
        let (port, fingerprint, connections) = nla_server(0xC000_00BB).await;
        for check in [accepting(Some(&fingerprint)), CertificateCheck::Off] {
            connections.store(0, Ordering::SeqCst);
            let err = connect_to("127.0.0.1", port, true, check).await;
            assert_eq!(err.problem(), Some(DisconnectKind::LoginUnclear), "{err}");
            assert_eq!(connections.load(Ordering::SeqCst), 1);
        }
        // Only when it was asked for.
        let known = accepting(Some(&fingerprint));
        let err = connect_to("127.0.0.1", port, false, known).await;
        assert_eq!(err.problem(), Some(DisconnectKind::NlaRequired), "{err}");
    }

    fn accepting(accepted: Option<&str>) -> CertificateCheck {
        CertificateCheck::On {
            accepted: accepted.map(Into::into),
        }
    }

    async fn connect_checking(port: u16, certificate: CertificateCheck) -> ProtoRdpError {
        connect_to("127.0.0.1", port, false, certificate).await
    }

    async fn connect_to(
        host: &str,
        port: u16,
        nla: bool,
        certificate: CertificateCheck,
    ) -> ProtoRdpError {
        let config = config_for(host, port, nla, certificate);
        super::EmbeddedRdpSession::connect(config, 800, 600)
            .await
            .unwrap_err()
    }

    pub(crate) fn config_for(
        host: &str,
        port: u16,
        nla: bool,
        certificate: CertificateCheck,
    ) -> RdpConnectConfig {
        RdpConnectConfig {
            host: host.into(),
            port,
            dial: None,
            username: "u".into(),
            password: Zeroizing::new("p".into()),
            domain: None,
            mode: RdpMode::Embedded,
            resolution: RdpResolution::FitToWindow,
            connect_timeout: Duration::from_secs(5),
            client_name: "RustRemote".into(),
            nla,
            sound: false,
            clipboard: true,
            certificate,
        }
    }

    #[tokio::test]
    async fn only_the_accepted_certificate_gets_past_the_tls_handshake() {
        let made = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
        let expected = super::certificate_fingerprint(made.cert.der());
        let port = tls_server(made.cert, &made.signing_key, 4).await;
        for trusted in [None, Some("SHA256:00")] {
            match connect_checking(port, accepting(trusted)).await {
                ProtoRdpError::CertificateRejected { fingerprint } => {
                    assert_eq!(fingerprint, expected);
                }
                other => panic!("{other:?}"),
            }
        }
        // The server hangs up afterwards: the connection got further.
        for check in [accepting(Some(&expected)), CertificateCheck::Off] {
            let err = connect_checking(port, check).await;
            assert!(matches!(err, ProtoRdpError::Connector { .. }), "{err:?}");
        }
    }

    #[tokio::test]
    async fn windows_is_told_only_of_an_accepted_certificate() {
        use sha1::Digest as _;
        let made = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
        let expected = super::certificate_fingerprint(made.cert.der());
        let thumbprint: [u8; 20] = sha1::Sha1::digest(made.cert.der()).into();
        let port = tls_server(made.cert, &made.signing_key, 2).await;
        let look = |trusted: Option<&str>| {
            let mut config = config_for("127.0.0.1", port, true, accepting(trusted));
            config.mode = RdpMode::ExternalMstsc;
            async move { super::look_at_certificate(&config, Duration::from_secs(5)).await }
        };
        match look(None).await.unwrap_err() {
            ProtoRdpError::CertificateRejected { fingerprint } => assert_eq!(fingerprint, expected),
            other => panic!("{other:?}"),
        }
        let looked = look(Some(&expected)).await.unwrap();
        assert_eq!((looked.thumbprint, looked.accepted), (thumbprint, true));
    }

    #[tokio::test]
    async fn the_way_there_does_not_change_whose_certificate_is_expected() {
        let made = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
        let port = tls_server(made.cert, &made.signing_key, 1).await;
        let mut config = config_for("behind.invalid", 3389, false, accepting(None));
        config.dial = Some(([127, 0, 0, 1], port).into());
        let err = super::EmbeddedRdpSession::connect(config, 800, 600).await;
        assert!(matches!(
            err.unwrap_err(),
            ProtoRdpError::CertificateRejected { .. }
        ));
    }

    /// A certificate is public: showing the pinned one is not enough.
    #[tokio::test]
    async fn the_pinned_certificate_without_its_key_is_refused() {
        let made = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
        let pinned = super::certificate_fingerprint(made.cert.der());
        let other_key = rcgen::KeyPair::generate().unwrap();
        let port = tls_server(made.cert, &other_key, 1).await;
        let err = connect_checking(port, accepting(Some(&pinned))).await;
        assert!(
            matches!(
                err,
                ProtoRdpError::Tls(_) | ProtoRdpError::TlsHandshakeRefused(_)
            ),
            "{err:?}"
        );
    }
}
