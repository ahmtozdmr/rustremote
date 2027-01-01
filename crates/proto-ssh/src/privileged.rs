//! One command on the server, as the login user or through `sudo`.
//!
//! The password for `sudo` is never part of the command line and is sent only
//! after `sudo` has asked for it.

use std::time::Duration;

use russh::ChannelMsg;
use tokio::time::Instant;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{ProtoSshError, Result};
use crate::ssh::SshSession;

/// Longest error text that is kept.
const MAX_MESSAGE: usize = 4 * 1024;

/// With what right a command is run.
#[derive(Clone)]
pub enum Access {
    /// As the login user.
    Direct,
    /// As root. Without a password only where `sudo` asks for none.
    Sudo(Option<Zeroizing<String>>),
}

/// How a command ended.
pub(crate) struct Ended {
    pub(crate) code: Option<u32>,
    pub(crate) out: Vec<u8>,
    pub(crate) err: String,
}

impl Ended {
    /// Its output, or what `reason` makes of the error text and the exit code.
    pub(crate) fn finished(
        self,
        reason: impl FnOnce(&str, Option<u32>) -> ProtoSshError,
    ) -> Result<String> {
        if self.code == Some(0) {
            return Ok(String::from_utf8_lossy(&self.out).into_owned());
        }
        if self.code.is_none() && self.err.trim().is_empty() {
            return Err(ProtoSshError::Disconnected);
        }
        Err(reason(&self.err, self.code))
    }
}

/// Whether `sudo` itself refused: `message` is its error text in lower case.
pub(crate) fn sudo_refused(message: &str) -> bool {
    [
        "not in the sudoers",
        "may not run sudo",
        "is not allowed to",
        "not allowed to run sudo",
        "no new privileges",
    ]
    .iter()
    .any(|words| message.contains(words))
}

/// `command`, quoted already, for the login shell of the server. `ask` is what
/// `sudo` asks with.
fn line(access: &Access, command: &str, ask: &str) -> String {
    match access {
        Access::Direct => format!("env LC_ALL=C {command}"),
        Access::Sudo(_) => format!("env LC_ALL=C sudo -S -p {ask} -- {command}"),
    }
}

/// Unknown to the server's own messages, so they cannot be mistaken for it.
pub(crate) fn new_ask() -> String {
    format!("RR-ASK-{}", Uuid::new_v4().simple())
}

fn keep(buffer: &mut Vec<u8>, data: &[u8], limit: usize) {
    let room = limit.saturating_sub(buffer.len());
    buffer.extend_from_slice(&data[..data.len().min(room)]);
}

fn lost(err: russh::Error) -> ProtoSshError {
    tracing::debug!("command: {err}");
    ProtoSshError::Disconnected
}

impl SshSession {
    /// Run `command` once, without a terminal. Of its output the first
    /// `max_output` bytes are kept.
    pub(crate) async fn run_as(
        &self,
        access: &Access,
        command: &str,
        limit: Duration,
        max_output: usize,
    ) -> Result<Ended> {
        let password = match access {
            Access::Sudo(password) => password.as_ref(),
            Access::Direct => None,
        };
        if password.is_some_and(|p| p.contains(['\n', '\r'])) {
            return Err(ProtoSshError::SudoWrongPassword);
        }
        let mut channel = self.open_channel().await?;
        let work = async {
            let ask = new_ask();
            let (mut code, mut asked) = (None, 0);
            let (mut out, mut err) = (Vec::new(), Vec::new());
            channel
                .exec(true, line(access, command, &ask))
                .await
                .map_err(lost)?;
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Data { data }) => keep(&mut out, &data, max_output),
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        keep(&mut err, &data, MAX_MESSAGE);
                        let now = String::from_utf8_lossy(&err).matches(&ask).count();
                        if now <= asked {
                            continue;
                        }
                        asked = now;
                        let Some(password) = password else {
                            return Err(ProtoSshError::SudoPasswordNeeded);
                        };
                        if asked > 1 {
                            return Err(ProtoSshError::SudoWrongPassword);
                        }
                        let line = Zeroizing::new([password.as_bytes(), b"\n"].concat());
                        channel.data(line.as_slice()).await.map_err(lost)?;
                    }
                    Some(ChannelMsg::Failure) => {
                        let program = command.split(' ').next().unwrap_or_default();
                        let err = format!("{program}: not found");
                        let code = Some(127);
                        return Ok(Ended { code, out, err });
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                    Some(ChannelMsg::Close) | None => break,
                    Some(_) => {}
                }
            }
            let err = String::from_utf8_lossy(&err).replace(&ask, "");
            Ok(Ended { code, out, err })
        };
        let result = tokio::time::timeout_at(Instant::now() + limit, work).await;
        let _ = tokio::time::timeout(Duration::from_secs(1), channel.close()).await;
        result.map_err(|_| ProtoSshError::Timeout)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_is_not_part_of_a_command() {
        let access = Access::Sudo(Some(Zeroizing::new("geheim".into())));
        assert_eq!(
            line(&access, "docker ps", "ASK"),
            "env LC_ALL=C sudo -S -p ASK -- docker ps"
        );
        assert_eq!(
            line(&Access::Direct, "docker ps", "ASK"),
            "env LC_ALL=C docker ps"
        );
    }
}
