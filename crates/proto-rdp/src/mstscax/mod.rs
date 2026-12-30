//! **Mode C** (Windows only): the system's own RDP engine, the `mstscax.dll`
//! ActiveX control, hosted in a child window of the app.
//!
//! This file holds the platform independent rules (which control classes to
//! try, how settings and disconnect codes are read, pixel maths). The COM host
//! itself is in `host.rs` and only exists on Windows.

use serde::Serialize;
use zeroize::Zeroizing;

use crate::config::{CertificateCheck, RdpConnectConfig};
pub use crate::problem::DisconnectKind;
use rustremote_core::protocol::RdpResolution;

#[cfg(windows)]
mod dispatch;
#[cfg(windows)]
mod host;
#[cfg(windows)]
pub use host::{shape_window, MstscHost};

/// A registered version of the RDP ActiveX control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlClass {
    /// COM class name, for the log.
    pub name: &'static str,
    /// Its CLSID.
    pub clsid: u128,
}

/// Control classes, newest first. The first one the system can create is used:
/// version 9 exists since Windows 8.1, version 6 since Windows 7.
///
/// The "not safe for scripting" classes are the ones that accept a password.
pub const CONTROL_CLASSES: [ControlClass; 4] = [
    ControlClass {
        name: "MsRdpClient9NotSafeForScripting",
        clsid: 0x8B918B82_7985_4C24_89DF_C33AD2BBFBCD,
    },
    ControlClass {
        name: "MsRdpClient8NotSafeForScripting",
        clsid: 0xA3BC03A0_041D_42E3_AD22_882B7865C9C5,
    },
    ControlClass {
        name: "MsRdpClient7NotSafeForScripting",
        clsid: 0x54D38BF7_B1EF_4479_9674_1BD6EA465258,
    },
    ControlClass {
        name: "MsRdpClient6NotSafeForScripting",
        clsid: 0xD2EA46A7_C2BF_426B_AF24_E19C44456399,
    },
];

/// Smallest and largest desktop edge the control accepts.
pub const MIN_DESKTOP: u32 = 200;
/// See [`MIN_DESKTOP`].
pub const MAX_DESKTOP: u32 = 8192;

/// A rectangle in physical pixels, relative to the parent window's client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width, at least 1.
    pub width: i32,
    /// Height, at least 1.
    pub height: i32,
}

impl PixelRect {
    /// Convert a rectangle in CSS (logical) pixels with the page's device pixel
    /// ratio. Both edges are rounded, not the size: neighbouring areas then
    /// neither overlap nor leave a gap at 125 % or 150 % scaling.
    pub fn from_logical(x: f64, y: f64, width: f64, height: f64, scale: f64) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let edge = |v: f64| {
            let v = if v.is_finite() { v * scale } else { 0.0 };
            v.round().clamp(-32_768.0, 32_767.0) as i32
        };
        let (left, top) = (edge(x), edge(y));
        Self {
            x: left,
            y: top,
            width: (edge(x + width) - left).max(1),
            height: (edge(y + height) - top).max(1),
        }
    }

    /// The part of `other` inside this rectangle, seen from its top left
    /// corner; `None` when they do not meet.
    pub fn cut_out(&self, other: &Self) -> Option<Self> {
        let (left, top) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (left < right && top < bottom).then(|| Self {
            x: left - self.x,
            y: top - self.y,
            width: right - left,
            height: bottom - top,
        })
    }

    /// Remote desktop size for a session that fills this rectangle.
    pub fn desktop_size(&self) -> (u32, u32) {
        let fit = |v: i32| (v.max(0) as u32).clamp(MIN_DESKTOP, MAX_DESKTOP);
        (fit(self.width), fit(self.height))
    }
}

/// Everything the control needs to connect.
#[derive(Clone)]
pub struct MstscConfig {
    /// Host name or address.
    pub server: String,
    /// TCP port.
    pub port: u16,
    /// User name without a domain prefix (or a UPN).
    pub username: String,
    /// Windows domain, if any.
    pub domain: Option<String>,
    /// Password; only ever handed to the control in memory.
    pub password: Zeroizing<String>,
    /// Use NLA (CredSSP).
    pub nla: bool,
    /// Let Windows ask when it cannot verify the server's certificate.
    pub check_certificate: bool,
    /// Share the clipboard with the remote computer.
    pub clipboard: bool,
    /// Fixed remote desktop size; `None` follows the tab.
    pub fixed_size: Option<(u32, u32)>,
}

impl std::fmt::Debug for MstscConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MstscConfig")
            .field("server", &self.server)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("domain", &self.domain)
            .field("password", &"***")
            .field("nla", &self.nla)
            .field("check_certificate", &self.check_certificate)
            .field("clipboard", &self.clipboard)
            .field("fixed_size", &self.fixed_size)
            .finish()
    }
}

impl From<&RdpConnectConfig> for MstscConfig {
    fn from(config: &RdpConnectConfig) -> Self {
        let (username, domain) = config.login();
        let (server, port) = config.endpoint();
        let fit = |v: u16| u32::from(v).clamp(MIN_DESKTOP, MAX_DESKTOP);
        Self {
            server,
            port,
            username,
            domain,
            password: config.password.clone(),
            nla: config.nla,
            check_certificate: config.certificate != CertificateCheck::Off,
            clipboard: config.clipboard,
            fixed_size: match config.resolution {
                RdpResolution::Fixed { width, height } => Some((fit(width), fit(height))),
                RdpResolution::FitToWindow | RdpResolution::Fullscreen => None,
            },
        }
    }
}

/// What the control reports about its session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MstscEvent {
    /// Connecting, or reconnecting after a network break.
    Connecting,
    /// The connection is up; the logon follows.
    Connected,
    /// Logged on; the desktop is shown.
    LoginComplete,
    /// The session ended.
    Disconnected {
        /// The control's `discReason`.
        reason: i32,
        /// Its group.
        kind: DisconnectKind,
        /// What Windows itself says about the reason, in the language of Windows.
        text: Option<String>,
    },
    /// The control hit an internal error and cannot go on.
    FatalError {
        /// The control's error code.
        code: i32,
    },
    /// Windows has opened or closed its question about the server's certificate.
    CertificateQuestion {
        /// Whether it is on the screen.
        open: bool,
    },
    /// Size of the remote desktop, in remote pixels.
    DesktopSize {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
    },
}

/// Dispatch ids of the control's `IMsTscAxEvents` used here.
pub mod event_id {
    pub const CONNECTING: i32 = 1;
    pub const CONNECTED: i32 = 2;
    pub const LOGIN_COMPLETE: i32 = 3;
    pub const DISCONNECTED: i32 = 4;
    pub const FATAL_ERROR: i32 = 10;
    pub const REMOTE_DESKTOP_SIZE_CHANGE: i32 = 12;
    pub const CONFIRM_CLOSE: i32 = 15;
    pub const RECEIVED_TS_PUBLIC_KEY: i32 = 16;
    pub const AUTO_RECONNECTING: i32 = 17;
    pub const AUTHENTICATION_WARNING_DISPLAYED: i32 = 18;
    pub const AUTHENTICATION_WARNING_DISMISSED: i32 = 19;
}

/// Translate one event of the control. `args` are its integer arguments in
/// declaration order, `extended` its `ExtendedDisconnectReason` and `text` its
/// own description of the end.
pub fn event_from_dispatch(
    id: i32,
    args: &[i32],
    extended: i32,
    text: Option<String>,
) -> Option<MstscEvent> {
    let arg = |i: usize| args.get(i).copied().unwrap_or_default();
    match id {
        event_id::CONNECTING | event_id::AUTO_RECONNECTING => Some(MstscEvent::Connecting),
        event_id::CONNECTED => Some(MstscEvent::Connected),
        event_id::LOGIN_COMPLETE => Some(MstscEvent::LoginComplete),
        event_id::DISCONNECTED => Some(MstscEvent::Disconnected {
            reason: arg(0),
            kind: DisconnectKind::from_reason(arg(0), extended),
            text,
        }),
        event_id::FATAL_ERROR => Some(MstscEvent::FatalError { code: arg(0) }),
        event_id::AUTHENTICATION_WARNING_DISPLAYED => {
            Some(MstscEvent::CertificateQuestion { open: true })
        }
        event_id::AUTHENTICATION_WARNING_DISMISSED => {
            Some(MstscEvent::CertificateQuestion { open: false })
        }
        event_id::REMOTE_DESKTOP_SIZE_CHANGE => Some(MstscEvent::DesktopSize {
            width: arg(0).max(0) as u32,
            height: arg(1).max(0) as u32,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rustremote_core::protocol::RdpMode;

    use super::*;

    #[test]
    fn newest_control_is_tried_first() {
        let names: Vec<_> = CONTROL_CLASSES.iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            [
                "MsRdpClient9NotSafeForScripting",
                "MsRdpClient8NotSafeForScripting",
                "MsRdpClient7NotSafeForScripting",
                "MsRdpClient6NotSafeForScripting",
            ]
        );
        // As documented by Microsoft for each class.
        let ids: Vec<_> = CONTROL_CLASSES
            .iter()
            .map(|c| format!("{:032X}", c.clsid))
            .collect();
        assert_eq!(
            ids,
            [
                "8B918B8279854C2489DFC33AD2BBFBCD",
                "A3BC03A0041D42E3AD22882B7865C9C5",
                "54D38BF7B1EF447996741BD6EA465258",
                "D2EA46A7C2BF426BAF24E19C44456399",
            ]
        );
    }

    #[test]
    fn events_are_translated() {
        assert_eq!(
            event_from_dispatch(1, &[], 0, None),
            Some(MstscEvent::Connecting)
        );
        assert_eq!(
            event_from_dispatch(17, &[], 0, None),
            Some(MstscEvent::Connecting)
        );
        assert_eq!(
            event_from_dispatch(3, &[], 0, None),
            Some(MstscEvent::LoginComplete)
        );
        assert_eq!(
            event_from_dispatch(4, &[2055], 0, Some("Windows says no".into())),
            Some(MstscEvent::Disconnected {
                reason: 2055,
                kind: DisconnectKind::LoginFailed,
                text: Some("Windows says no".into())
            })
        );
        assert_eq!(
            event_from_dispatch(12, &[1920, 1080], 0, None),
            Some(MstscEvent::DesktopSize {
                width: 1920,
                height: 1080
            })
        );
        for (id, open) in [(18, true), (19, false)] {
            assert_eq!(
                event_from_dispatch(id, &[], 0, None),
                Some(MstscEvent::CertificateQuestion { open })
            );
        }
        // Events without a meaning here, and missing arguments.
        assert_eq!(event_from_dispatch(5, &[], 0, None), None);
        assert_eq!(
            event_from_dispatch(10, &[], 0, None),
            Some(MstscEvent::FatalError { code: 0 })
        );
        let json = serde_json::to_string(&event_from_dispatch(4, &[3], 0, None)).unwrap();
        assert_eq!(
            json,
            r#"{"type":"disconnected","reason":3,"kind":"by_server","text":null}"#
        );
    }

    #[test]
    fn logical_rectangles_become_physical_pixels() {
        let at = |scale| PixelRect::from_logical(288.5, 40.0, 991.5, 736.0, scale);
        assert_eq!(
            at(1.0),
            PixelRect {
                x: 289,
                y: 40,
                width: 991,
                height: 736
            }
        );
        assert_eq!(
            at(1.25),
            PixelRect {
                x: 361,
                y: 50,
                width: 1239,
                height: 920
            }
        );
        assert_eq!(
            at(1.5),
            PixelRect {
                x: 433,
                y: 60,
                width: 1487,
                height: 1104
            }
        );
        // Two areas side by side still meet exactly.
        let left = PixelRect::from_logical(0.0, 0.0, 288.5, 10.0, 1.25);
        assert_eq!(left.x + left.width, at(1.25).x);
        // Nonsense input never gives an empty or huge window.
        let odd = PixelRect::from_logical(f64::NAN, -5.0, 0.0, -3.0, 0.0);
        assert_eq!((odd.x, odd.y, odd.width, odd.height), (0, -5, 1, 1));
        assert_eq!(odd.desktop_size(), (MIN_DESKTOP, MIN_DESKTOP));
        let huge = PixelRect::from_logical(0.0, 0.0, 1e9, 1e9, 2.0);
        assert_eq!(huge.desktop_size(), (MAX_DESKTOP, MAX_DESKTOP));
    }

    #[test]
    fn a_menu_is_cut_out_where_it_lies_over_the_picture() {
        let rect = |x, y, width, height| PixelRect {
            x,
            y,
            width,
            height,
        };
        let picture = rect(300, 50, 1000, 700);
        // A tab menu starts above the picture.
        assert_eq!(
            picture.cut_out(&rect(500, 30, 280, 380)),
            Some(rect(200, 0, 280, 360))
        );
        assert_eq!(
            picture.cut_out(&rect(1250, 700, 100, 100)),
            Some(rect(950, 650, 50, 50))
        );
        // The main menu over the tree, and one that only touches the edge.
        assert_eq!(picture.cut_out(&rect(10, 40, 200, 300)), None);
        assert_eq!(picture.cut_out(&rect(100, 60, 200, 300)), None);
    }

    #[test]
    fn settings_come_from_the_connection() {
        let config = RdpConnectConfig {
            host: " server.example ".into(),
            port: 3390,
            dial: None,
            username: "CORP\\alice".into(),
            password: Zeroizing::new("secret".into()),
            domain: None,
            mode: RdpMode::EmbeddedNative,
            resolution: RdpResolution::Fixed {
                width: 100,
                height: 1080,
            },
            connect_timeout: Duration::from_secs(10),
            client_name: "RustRemote".into(),
            nla: false,
            sound: true,
            clipboard: true,
            certificate: CertificateCheck::On { accepted: None },
        };
        let native = MstscConfig::from(&config);
        assert_eq!(native.server, "server.example");
        assert!(native.check_certificate);
        assert_eq!(native.port, 3390);
        assert_eq!(
            (native.username.as_str(), native.domain.as_deref()),
            ("alice", Some("CORP"))
        );
        assert!(!native.nla);
        assert_eq!(native.fixed_size, Some((MIN_DESKTOP, 1080)));
        assert!(!format!("{native:?}").contains("secret"));
    }
}
