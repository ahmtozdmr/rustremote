//! Mode B external RDP client wrapper (`mstsc.exe`).
//!
//! `mstsc.exe` is started with `/v:<host>` (no `.rdp` file). Passwords are never
//! on a command line: on Windows the login from the vault is placed in the
//! Windows Credential Manager (`TERMSRV/<host>`, see [`crate::credential`]) and
//! removed again when `mstsc.exe` exits.

use std::fmt;

use rustremote_core::protocol::RdpResolution;
use tokio::process::{Child, Command};

use crate::config::RdpConnectConfig;
use crate::credential::StoredLogin;
use crate::error::{ProtoRdpError, Result};

/// `mstsc.exe` arguments: `/v:<host>` (`/v:<host>:<port>` off 3389) plus the
/// window size. No `.rdp` file is written, so Windows shows no "unknown
/// publisher" warning, and mstsc uses the user's `Default.rdp` settings
/// (clipboard redirection is on there by default). Never contains passwords.
pub fn build_mstsc_args(config: &RdpConnectConfig) -> Vec<String> {
    let (host, port) = config.endpoint();
    let target = if port == 3389 {
        host
    } else {
        format!("{host}:{port}")
    };
    let mut args = vec![format!("/v:{target}")];
    match config.resolution {
        RdpResolution::Fullscreen => args.push("/f".into()),
        RdpResolution::Fixed { width, height } => {
            args.push(format!("/w:{width}"));
            args.push(format!("/h:{height}"));
        }
        RdpResolution::FitToWindow => {}
    }
    args
}

/// Handle owning an external RDP client child process and the login stored for it.
pub struct ExternalRdpSession {
    child: Child,
    /// Removed from the Credential Manager when the session ends.
    login: Option<StoredLogin>,
}

impl fmt::Debug for ExternalRdpSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalRdpSession")
            .field("pid", &self.child.id())
            .field("login", &self.login)
            .finish()
    }
}

impl ExternalRdpSession {
    /// Operating-system process identifier, if still running.
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    /// Wait for the external client process to exit and return its exit code.
    pub async fn wait(&mut self) -> Result<Option<i32>> {
        let status = self.child.wait().await?;
        Ok(status.code())
    }

    /// Terminate the external client process.
    pub async fn kill(&mut self) -> Result<()> {
        self.child.kill().await?;
        Ok(())
    }
}

/// Place the login from the vault where `mstsc.exe` finds it. Without one, or if
/// Windows refuses it, `mstsc.exe` asks for the password itself.
#[cfg(windows)]
fn store_login(config: &RdpConnectConfig) -> Option<StoredLogin> {
    let login = crate::credential::Login::of(config)?;
    StoredLogin::store(&login)
        .inspect_err(|err| {
            tracing::warn!(host = %config.host, %err, "Windows did not store the RDP login");
        })
        .ok()
}

#[cfg(not(windows))]
fn store_login(_config: &RdpConnectConfig) -> Option<StoredLogin> {
    None
}

#[cfg(windows)]
fn mstsc() -> std::path::PathBuf {
    crate::system::system_program("mstsc.exe")
}

#[cfg(not(windows))]
fn mstsc() -> &'static str {
    "mstsc.exe"
}

/// Launch Windows native `mstsc.exe`.
pub async fn launch_mstsc(config: &RdpConnectConfig) -> Result<ExternalRdpSession> {
    config.validate()?;
    // Removed again when the session is dropped, also if mstsc does not start.
    let login = store_login(config);
    let child = Command::new(mstsc())
        .args(build_mstsc_args(config))
        .spawn()
        .map_err(|err| ProtoRdpError::ProcessSpawn {
            program: "mstsc.exe".into(),
            reason: err.to_string(),
        })?;

    tracing::debug!(host = %config.host, port = config.port, "launched external mstsc.exe");
    Ok(ExternalRdpSession { child, login })
}

#[cfg(test)]
mod tests {
    use super::build_mstsc_args;
    use crate::config::RdpConnectConfig;
    use crate::credential::Login;
    use rustremote_core::protocol::{RdpMode, RdpResolution};
    use std::time::Duration;
    use zeroize::Zeroizing;

    fn cfg(resolution: RdpResolution, domain: Option<&str>) -> RdpConnectConfig {
        RdpConnectConfig {
            host: "rdp.example.com".into(),
            port: 3390,
            dial: None,
            username: "jdoe".into(),
            password: Zeroizing::new("NEVER-LEAK-THIS".into()),
            domain: domain.map(str::to_string),
            mode: RdpMode::ExternalMstsc,
            resolution,
            connect_timeout: Duration::from_secs(10),
            client_name: "RustRemote".into(),
            nla: true,
            sound: true,
            clipboard: true,
            certificate: crate::config::CertificateCheck::Off,
        }
    }

    #[test]
    fn mstsc_args_target_host_and_size_without_password() {
        let fixed = build_mstsc_args(&cfg(
            RdpResolution::Fixed {
                width: 1600,
                height: 900,
            },
            Some("CORP"),
        ));
        assert_eq!(fixed, vec!["/v:rdp.example.com:3390", "/w:1600", "/h:900"]);

        let mut default_port = cfg(RdpResolution::Fullscreen, None);
        default_port.port = 3389;
        assert_eq!(
            build_mstsc_args(&default_port),
            vec!["/v:rdp.example.com", "/f"]
        );

        let fit = build_mstsc_args(&cfg(RdpResolution::FitToWindow, None));
        assert_eq!(fit, vec!["/v:rdp.example.com:3390"]);
        // Through a jump server, on a loopback address of its own.
        let mut jumped = cfg(RdpResolution::FitToWindow, None);
        jumped.dial = Some(([127, 5, 6, 7], 3389).into());
        assert_eq!(build_mstsc_args(&jumped), vec!["/v:127.5.6.7"]);
        assert_eq!(Login::of(&jumped).unwrap().target, "TERMSRV/127.5.6.7");
        for args in [fixed, fit] {
            assert!(!args
                .iter()
                .any(|a| a.contains("NEVER-LEAK-THIS") || a.ends_with(".rdp")));
        }
    }

    #[test]
    fn login_for_mstsc_needs_user_and_password() {
        let login = Login::of(&cfg(RdpResolution::Fullscreen, Some("CORP"))).unwrap();
        assert_eq!(login.target, "TERMSRV/rdp.example.com");
        assert_eq!(login.user, "CORP\\jdoe");
        assert_eq!(
            String::from_utf16(&login.password).unwrap(),
            "NEVER-LEAK-THIS"
        );

        let without_domain = Login::of(&cfg(RdpResolution::Fullscreen, Some(""))).unwrap();
        assert_eq!(without_domain.user, "jdoe");

        let mut local = cfg(RdpResolution::Fullscreen, Some("CORP"));
        local.username = ".\\jdoe".into();
        assert_eq!(Login::of(&local).unwrap().user, ".\\jdoe");

        let mut no_password = cfg(RdpResolution::Fullscreen, None);
        no_password.password = Zeroizing::new(String::new());
        assert!(Login::of(&no_password).is_none());

        let mut no_user = cfg(RdpResolution::Fullscreen, None);
        no_user.username.clear();
        assert!(Login::of(&no_user).is_none());
    }
}
