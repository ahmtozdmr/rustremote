//! Mode B external RDP client wrapper (`mstsc.exe`).
//!
//! `mstsc.exe` is started with `/v:<host>` (no `.rdp` file). Passwords are never
//! passed to it: on Windows the vault credential is stored briefly in
//! the Windows Credential Manager (`cmdkey /generic:TERMSRV/<host>`) and removed
//! again when `mstsc.exe` exits.

use std::fmt;
use std::process::Stdio;

use rustremote_core::protocol::RdpResolution;
use tokio::process::{Child, Command};
use zeroize::Zeroizing;

use crate::config::RdpConnectConfig;
use crate::error::{ProtoRdpError, Result};

/// `mstsc.exe` arguments: `/v:<host>` (`/v:<host>:<port>` off 3389) plus the
/// window size. No `.rdp` file is written, so Windows shows no "unknown
/// publisher" warning, and mstsc uses the user's `Default.rdp` settings
/// (clipboard redirection is on there by default). Never contains passwords.
pub fn build_mstsc_args(config: &RdpConnectConfig) -> Vec<String> {
    let target = if config.port == 3389 {
        config.host.clone()
    } else {
        format!("{}:{}", config.host, config.port)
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

/// `DOMAIN\\user` or `user`.
fn user_field(config: &RdpConnectConfig) -> String {
    match config.domain.as_deref().filter(|d| !d.is_empty()) {
        Some(domain) => format!("{domain}\\{}", config.username),
        None => config.username.clone(),
    }
}

/// Both a user name and a password are known for the connection.
fn has_credential(config: &RdpConnectConfig) -> bool {
    !config.username.is_empty() && !config.password.is_empty()
}

/// Credential Manager target that `mstsc.exe` looks up for `host`.
fn termsrv_target(config: &RdpConnectConfig) -> String {
    format!("TERMSRV/{}", config.host)
}

/// `cmdkey` arguments that store the connection's credential for mstsc, or
/// `None` when there is nothing to store. The password argument is zeroized.
pub fn cmdkey_add_args(config: &RdpConnectConfig) -> Option<Vec<Zeroizing<String>>> {
    if !has_credential(config) {
        return None;
    }
    Some(vec![
        Zeroizing::new(format!("/generic:{}", termsrv_target(config))),
        Zeroizing::new(format!("/user:{}", user_field(config))),
        Zeroizing::new(format!("/pass:{}", config.password.as_str())),
    ])
}

/// Run `cmdkey` hidden and quietly; `true` on success. Arguments are never logged.
async fn run_cmdkey(args: &[Zeroizing<String>]) -> bool {
    let mut cmd = Command::new("cmdkey");
    cmd.args(args.iter().map(|a| a.as_str()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    matches!(cmd.status().await, Ok(status) if status.success())
}

/// Remove a Credential Manager entry stored by [`launch_mstsc`] (blocking, quiet).
fn delete_cmdkey(target: &str) {
    let mut cmd = std::process::Command::new("cmdkey");
    cmd.arg(format!("/delete:{target}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd.status();
}

/// Hide console windows of helper processes on Windows.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Handle owning an external RDP client child process and any temporary `.rdp` file.
pub struct ExternalRdpSession {
    child: Child,
    /// Credential Manager entry to delete when the session ends.
    cmdkey_target: Option<String>,
}

impl fmt::Debug for ExternalRdpSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalRdpSession")
            .field("pid", &self.child.id())
            .field("cmdkey_target", &self.cmdkey_target)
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

impl Drop for ExternalRdpSession {
    fn drop(&mut self) {
        if let Some(target) = self.cmdkey_target.take() {
            delete_cmdkey(&target);
        }
    }
}

/// Launch Windows native `mstsc.exe` using a temporary `.rdp` file.
pub async fn launch_mstsc(config: &RdpConnectConfig) -> Result<ExternalRdpSession> {
    config.validate()?;
    // Store the vault credential for mstsc (removed again on exit / drop).
    let cmdkey_target = match cmdkey_add_args(config) {
        Some(args) if cfg!(windows) => {
            if run_cmdkey(&args).await {
                Some(termsrv_target(config))
            } else {
                tracing::warn!(host = %config.host, "cmdkey could not store the RDP credential");
                None
            }
        }
        _ => None,
    };

    let child = Command::new("mstsc.exe")
        .args(build_mstsc_args(config))
        .spawn()
        .map_err(|err| {
            if let Some(target) = &cmdkey_target {
                delete_cmdkey(target);
            }
            ProtoRdpError::ProcessSpawn {
                program: "mstsc.exe".into(),
                reason: err.to_string(),
            }
        })?;

    tracing::debug!(host = %config.host, port = config.port, "launched external mstsc.exe");
    Ok(ExternalRdpSession {
        child,
        cmdkey_target,
    })
}

#[cfg(test)]
mod tests {
    use super::{build_mstsc_args, cmdkey_add_args};
    use crate::config::RdpConnectConfig;
    use rustremote_core::protocol::{RdpMode, RdpResolution};
    use std::time::Duration;
    use zeroize::Zeroizing;

    fn cfg(resolution: RdpResolution, domain: Option<&str>) -> RdpConnectConfig {
        RdpConnectConfig {
            host: "rdp.example.com".into(),
            port: 3390,
            username: "jdoe".into(),
            password: Zeroizing::new("NEVER-LEAK-THIS".into()),
            domain: domain.map(str::to_string),
            mode: RdpMode::ExternalMstsc,
            resolution,
            connect_timeout: Duration::from_secs(10),
            client_name: "RustRemote".into(),
            nla: true,
            sound: true,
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
        for args in [fixed, fit] {
            assert!(!args
                .iter()
                .any(|a| a.contains("NEVER-LEAK-THIS") || a.ends_with(".rdp")));
        }
    }

    #[test]
    fn mstsc_credential_goes_to_cmdkey() {
        let with = cfg(RdpResolution::Fullscreen, Some("CORP"));
        let args: Vec<String> = cmdkey_add_args(&with)
            .unwrap()
            .iter()
            .map(|a| a.to_string())
            .collect();
        assert_eq!(
            args,
            vec![
                "/generic:TERMSRV/rdp.example.com".to_owned(),
                "/user:CORP\\jdoe".to_owned(),
                "/pass:NEVER-LEAK-THIS".to_owned(),
            ]
        );

        let mut without = cfg(RdpResolution::Fullscreen, None);
        without.password = Zeroizing::new(String::new());
        assert!(cmdkey_add_args(&without).is_none());
    }
}
