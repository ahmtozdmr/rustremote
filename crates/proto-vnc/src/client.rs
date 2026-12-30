//! Async embedded VNC client backed by `vnc-rs`.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use vnc::{
    ClientKeyEvent, ClientMouseEvent, PixelFormat, VncClient, VncConnector, VncEncoding, VncError,
    VncEvent, X11Event,
};
use zeroize::Zeroizing;

use crate::clipboard::{Clipboard, ClipboardNews, ClipboardStream};
use crate::config::VncConnectConfig;
use crate::error::{ProtoVncError, Result};
use crate::login::{Asked, LoginStream};

/// How long the server may take from the connection to the first picture. Long,
/// because some ask the person in front of the screen whether to let us in.
const OPENING: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });

/// How often an incremental framebuffer update is requested (~30 fps).
const REFRESH_INTERVAL: Duration = Duration::from_millis(33);

trait Io: AsyncRead + AsyncWrite + Unpin + Send + Sync {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Sync> Io for T {}
type Stream = Box<dyn Io>;

/// Next event, or `None` after a short wait. `recv_event` would wait longer but
/// keep the client locked meanwhile, and with it every input.
async fn next_event(client: &VncClient) -> std::result::Result<Option<VncEvent>, VncError> {
    let event = client.poll_event().await;
    if matches!(event, Ok(None)) {
        tokio::time::sleep(IDLE_WAIT).await;
    }
    event
}

/// Next news of the clipboard, never without one.
async fn news(clipboard: Option<&Clipboard>) -> ClipboardNews {
    match clipboard {
        Some(clipboard) => clipboard.news().await,
        None => std::future::pending().await,
    }
}

/// Pause while the server sends nothing; without it one processor core is busy.
const IDLE_WAIT: Duration = Duration::from_millis(4);

/// Rectangular pixel region reported by VNC framebuffer updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VncRect {
    /// Left pixel coordinate.
    pub x: u16,
    /// Top pixel coordinate.
    pub y: u16,
    /// Region width in pixels.
    pub width: u16,
    /// Region height in pixels.
    pub height: u16,
}

/// Events emitted by an active [`VncSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VncClientEvent {
    /// Remote desktop resolution changed or was negotiated.
    Resolution {
        /// Framebuffer width in pixels.
        width: u16,
        /// Framebuffer height in pixels.
        height: u16,
    },
    /// Raw RGBA8888 pixel patch for `rect`.
    FrameUpdate {
        /// Target dirty rectangle.
        rect: VncRect,
        /// Tightly packed RGBA pixel bytes.
        rgba: Vec<u8>,
    },
    /// Copy an existing rectangular area from `(src_x, src_y)` to `dst`.
    CopyRect {
        /// Source X coordinate.
        src_x: u16,
        /// Source Y coordinate.
        src_y: u16,
        /// Destination rectangle.
        dst: VncRect,
    },
    /// Remote server emitted a bell notification.
    Bell,
    /// Text was copied on the server; lines end with `\n`.
    ClipboardText(Zeroizing<String>),
    /// The server may only take Latin-1: `ş`, `ğ`, `ı` and others were replaced
    /// in the text it was sent.
    ClipboardSimplified,
    /// The text copied here is too long and was not sent.
    ClipboardTooLong,
    /// Session closed or encountered a fatal error.
    Disconnected {
        /// Human-readable reason.
        reason: String,
    },
}

/// Input actions sent from the UI to an active [`VncSession`].
#[derive(Clone, PartialEq, Eq)]
pub enum VncInput {
    /// X11 keysym press or release.
    Key {
        /// X11 keysym code.
        keysym: u32,
        /// `true` for key down, `false` for key up.
        pressed: bool,
    },
    /// Pointer position and button bitmask.
    Pointer {
        /// X coordinate in pixels.
        x: u16,
        /// Y coordinate in pixels.
        y: u16,
        /// RFB mouse button bitmask.
        buttons: u8,
    },
    /// Text copied on this computer, for the clipboard of the server.
    ClipboardText(Zeroizing<String>),
    /// Request an incremental framebuffer refresh.
    Refresh,
    /// Gracefully disconnect the VNC session.
    Disconnect,
}

impl fmt::Debug for VncInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Key { .. } => "Key",
            Self::Pointer { .. } => "Pointer",
            Self::ClipboardText(_) => "ClipboardText",
            Self::Refresh => "Refresh",
            Self::Disconnect => "Disconnect",
        })
    }
}

/// Handle for driving an active embedded VNC session.
#[derive(Clone)]
pub struct VncSession {
    input_tx: mpsc::Sender<VncInput>,
    view_only: bool,
}

impl fmt::Debug for VncSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VncSession")
            .field("view_only", &self.view_only)
            .finish_non_exhaustive()
    }
}

impl VncSession {
    /// Connect to a VNC server and start the background event/input loop.
    pub async fn connect(
        config: VncConnectConfig,
    ) -> Result<(Self, mpsc::Receiver<VncClientEvent>)> {
        config.validate()?;
        let connect = async {
            match config.dial {
                Some(dial) => TcpStream::connect(dial).await,
                None => TcpStream::connect((config.host.as_str(), config.port)).await,
            }
        };
        let tcp = tokio::time::timeout(config.connect_timeout, connect)
            .await
            .map_err(|_| ProtoVncError::Timeout)??;

        let password = config.password.clone().unwrap_or_default();
        let asked = Asked::default();
        let clipboard = config.clipboard.then(Clipboard::default);
        let stream = LoginStream::new(tcp, asked.clone());
        // Without a clipboard nothing looks into what the server sends.
        let stream: Stream = match &clipboard {
            Some(clipboard) => Box::new(ClipboardStream::new(stream, clipboard.clone())),
            None => Box::new(stream),
        };
        let opening = VncConnector::new(stream)
            .set_auth_method(async move {
                // The stream answers; the library never sees the password.
                asked.answer_with(password);
                Ok(String::new())
            })
            .add_encoding(VncEncoding::Tight)
            .add_encoding(VncEncoding::Zrle)
            .add_encoding(VncEncoding::CopyRect)
            .add_encoding(VncEncoding::Raw)
            .allow_shared(config.allow_shared)
            .set_pixel_format(PixelFormat::rgba())
            .build()
            .map_err(|err| ProtoVncError::Protocol(err.to_string()))?
            .try_start();
        let vnc_client = tokio::time::timeout(OPENING, opening)
            .await
            .map_err(|_| ProtoVncError::Timeout)?
            .map_err(|err| ProtoVncError::Protocol(err.to_string()))?
            .finish()
            .map_err(|err| ProtoVncError::Protocol(err.to_string()))?;

        let view_only = config.view_only;
        let (input_tx, mut input_rx) = mpsc::channel::<VncInput>(128);
        let (event_tx, event_rx) = mpsc::channel::<VncClientEvent>(64);

        tracing::debug!(
            host = %config.host,
            port = config.port,
            view_only,
            "vnc session connected"
        );

        tokio::spawn(async move {
            // RFB is pull-based: keep requesting incremental framebuffer updates.
            let mut refresh = tokio::time::interval(REFRESH_INTERVAL);
            refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let reason = loop {
                tokio::select! {
                    _ = refresh.tick() => {
                        if let Err(err) = vnc_client.input(X11Event::Refresh).await {
                            break err.to_string();
                        }
                    }
                    polled = next_event(&vnc_client) => {
                        match polled {
                            Ok(Some(event)) => {
                                let mapped = match event {
                                    VncEvent::SetResolution(screen) => Some(VncClientEvent::Resolution {
                                        width: screen.width,
                                        height: screen.height,
                                    }),
                                    VncEvent::RawImage(rect, rgba) => Some(VncClientEvent::FrameUpdate {
                                        rect: VncRect {
                                            x: rect.x,
                                            y: rect.y,
                                            width: rect.width,
                                            height: rect.height,
                                        },
                                        rgba,
                                    }),
                                    VncEvent::Copy(dst, src) => Some(VncClientEvent::CopyRect {
                                        src_x: src.x,
                                        src_y: src.y,
                                        dst: VncRect {
                                            x: dst.x,
                                            y: dst.y,
                                            width: dst.width,
                                            height: dst.height,
                                        },
                                    }),
                                    VncEvent::Bell => Some(VncClientEvent::Bell),
                                    VncEvent::Error(msg) => break msg,
                                    _ => None,
                                };
                                if let Some(evt) = mapped {
                                    if event_tx.send(evt).await.is_err() {
                                        break "ui receiver closed".into();
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(err) => break err.to_string(),
                        }
                    }
                    news = news(clipboard.as_ref()) => {
                        let event = match news {
                            ClipboardNews::Text(text) => VncClientEvent::ClipboardText(text),
                            ClipboardNews::Simplified => VncClientEvent::ClipboardSimplified,
                            ClipboardNews::TooLong => VncClientEvent::ClipboardTooLong,
                        };
                        if event_tx.send(event).await.is_err() {
                            break "ui receiver closed".into();
                        }
                    }
                    input = input_rx.recv() => {
                        match input {
                            Some(VncInput::Key { keysym, pressed }) => {
                                let ev = X11Event::KeyEvent(ClientKeyEvent::from((keysym, pressed)));
                                if let Err(err) = vnc_client.input(ev).await {
                                    break err.to_string();
                                }
                            }
                            Some(VncInput::Pointer { x, y, buttons }) => {
                                let ev = X11Event::PointerEvent(ClientMouseEvent::from((x, y, buttons)));
                                if let Err(err) = vnc_client.input(ev).await {
                                    break err.to_string();
                                }
                            }
                            Some(VncInput::ClipboardText(text)) => {
                                if let Some(clipboard) = &clipboard {
                                    clipboard.offer(&text);
                                }
                            }
                            Some(VncInput::Refresh) => {
                                if let Err(err) = vnc_client.input(X11Event::Refresh).await {
                                    break err.to_string();
                                }
                            }
                            Some(VncInput::Disconnect) | None => {
                                let _ = vnc_client.close().await;
                                break "disconnected by client".into();
                            }
                        }
                    }
                }
            };

            tracing::debug!(reason = %reason, "vnc session disconnected");
            let _ = event_tx.send(VncClientEvent::Disconnected { reason }).await;
        });

        Ok((
            Self {
                input_tx,
                view_only,
            },
            event_rx,
        ))
    }

    /// Returns `true` if outgoing interactive input is blocked for this session.
    pub fn is_view_only(&self) -> bool {
        self.view_only
    }

    /// Forward an input action to the VNC session, enforcing `view_only` mode.
    pub async fn send_input(&self, input: VncInput) -> Result<()> {
        if self.view_only
            && matches!(
                input,
                VncInput::Key { .. } | VncInput::Pointer { .. } | VncInput::ClipboardText(_)
            )
        {
            return Err(ProtoVncError::ViewOnly);
        }

        self.input_tx
            .send(input)
            .await
            .map_err(|_| ProtoVncError::ChannelClosed)
    }

    /// Request a graceful disconnect from the VNC server.
    pub async fn disconnect(&self) -> Result<()> {
        let _ = self.input_tx.send(VncInput::Disconnect).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{VncInput, VncSession};
    use crate::error::ProtoVncError;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn a_server_that_says_nothing_is_given_up() {
        use tokio::io::AsyncReadExt as _;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let config = crate::config::VncConnectConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().expect("addr").port(),
            dial: None,
            password: None,
            view_only: false,
            clipboard: true,
            allow_shared: true,
            connect_timeout: std::time::Duration::from_secs(5),
        };
        let silent = async {
            let (mut socket, _) = listener.accept().await.expect("accept");
            // Returns once the client has hung up.
            socket.read(&mut [0; 1]).await
        };
        let both = async { tokio::join!(VncSession::connect(config), silent) };
        let (session, end) = tokio::time::timeout(std::time::Duration::from_secs(20), both)
            .await
            .expect("does not wait for ever");
        assert!(matches!(session, Err(ProtoVncError::Timeout)));
        assert!(matches!(end, Ok(0) | Err(_)), "closed");
    }

    #[tokio::test]
    async fn view_only_blocks_interactive_input_and_allows_refresh_disconnect() {
        let (tx, mut rx) = mpsc::channel::<VncInput>(8);
        let session = VncSession {
            input_tx: tx,
            view_only: true,
        };
        assert!(session.is_view_only());

        assert!(matches!(
            session
                .send_input(VncInput::Key {
                    keysym: 0x41,
                    pressed: true
                })
                .await,
            Err(ProtoVncError::ViewOnly)
        ));
        assert!(matches!(
            session
                .send_input(VncInput::Pointer {
                    x: 10,
                    y: 20,
                    buttons: 1
                })
                .await,
            Err(ProtoVncError::ViewOnly)
        ));
        assert!(matches!(
            session
                .send_input(VncInput::ClipboardText(zeroize::Zeroizing::new(
                    "hello".into()
                )))
                .await,
            Err(ProtoVncError::ViewOnly)
        ));

        session
            .send_input(VncInput::Refresh)
            .await
            .expect("refresh allowed");
        assert_eq!(rx.recv().await, Some(VncInput::Refresh));

        session.disconnect().await.expect("disconnect allowed");
        assert_eq!(rx.recv().await, Some(VncInput::Disconnect));
    }
}
