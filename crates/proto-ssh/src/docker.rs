//! Docker containers of a server, through its own `docker` command.
//!
//! Nothing is installed and no port of Docker is opened: the login user needs
//! the right to use Docker already, or `sudo`. The password for `sudo` is never
//! part of the command line and is sent only after `sudo` has asked for it.

use std::time::Duration;

use russh::ChannelMsg;
use thiserror::Error;
use tokio::sync::mpsc;
use tokio::time::Instant;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{ProtoSshError, Result};
use crate::ssh::{SshSession, SshTerminal, TerminalEvent};
use crate::sudo::quote;

/// Time for a question to Docker; login checks of `sudo` can take a while.
const ANSWER_LIMIT: Duration = Duration::from_secs(45);
/// Docker gives a container 10 seconds to end, or what the container asks for.
const RESTART_LIMIT: Duration = Duration::from_secs(150);
/// Time for ending what a closed shell left behind.
const END_LIMIT: Duration = Duration::from_secs(4);
/// Longest list that is read.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// Longest error text that is kept.
const MAX_MESSAGE: usize = 4 * 1024;
/// Lines of the log shown at first, unless the person wants another number.
pub const LOG_LINES: u32 = 200;
/// Most lines that can be asked for.
pub const MAX_LOG_LINES: u32 = 100_000;
/// Output of `sudo` before its question, such as a welcome text.
const MAX_BEFORE_ASK: usize = 2 * 1024;

/// Ends every process of the container that was started with the mark `$1`.
/// Docker leaves the shell of a lost terminal running (moby issue 9098). No
/// single quotes in here, it is quoted with them.
const END_SCRIPT: &str = "for p in /proc/[0-9]*; do \
    grep -q \"RR_TAB=$1\" \"$p/environ\" 2>/dev/null && kill -HUP \"${p#/proc/}\"; done; :";

/// Why Docker did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DockerError {
    /// There is no `docker` command.
    #[error("Docker is not installed on this server")]
    Missing,
    /// The login user may not use Docker.
    #[error("this user may not use Docker")]
    Denied,
    /// `sudo` does not help either.
    #[error("this user may not use Docker with sudo either")]
    SudoDenied,
    /// The service does not run.
    #[error("the Docker service is not running")]
    ServiceDown,
    /// The container was removed or made anew.
    #[error("the container does not exist any more")]
    Gone,
    /// Only a running container has a shell.
    #[error("the container is not running")]
    NotRunning,
    /// The container keeps no log.
    #[error("the container keeps no log")]
    NoLog,
    /// The image has neither `bash` nor `sh`.
    #[error("the container has no shell")]
    NoShell,
    /// Anything else, in the words of the server.
    #[error("{0}")]
    Other(String),
}

/// With what right Docker is asked.
#[derive(Clone)]
pub enum DockerAccess {
    /// As the login user.
    Direct,
    /// As root. Without a password only where `sudo` asks for none.
    Sudo(Option<Zeroizing<String>>),
}

/// What a container does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerState {
    /// Runs.
    Running,
    /// Runs, but is frozen.
    Paused,
    /// Ends again and again and is started again by Docker.
    Restarting,
    /// Has ended.
    Exited,
    /// Was never started.
    Created,
    /// Could not be removed completely.
    Dead,
    /// Is being removed, or a word of a newer Docker.
    Other,
}

/// What the health check of a container says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Passed.
    Healthy,
    /// Failed several times.
    Unhealthy,
    /// No result yet.
    Starting,
}

/// Unit of [`Span`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Unit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

/// Rounded length of time, as Docker writes it.
pub type Span = (u32, Unit);

/// The status text of `docker ps`. Versions before 20.10 have no field for the
/// state, so it is always read from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerStatus {
    /// What it does.
    pub state: ContainerState,
    /// Result of the health check, if there is one.
    pub health: Option<Health>,
    /// Exit code, once it has ended.
    pub code: Option<i32>,
    /// How long it has been running, or how long ago it ended.
    pub span: Option<Span>,
}

/// A container of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// Full id. A container made anew under the same name has another one.
    pub id: String,
    /// Name.
    pub name: String,
    /// Image.
    pub image: String,
    /// Status as Docker writes it.
    pub text: String,
    /// The same, understood.
    pub status: ContainerStatus,
}

/// What a terminal shows of a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerView {
    /// The last `lines` of the log.
    Log {
        /// Number of lines, at most [`MAX_LOG_LINES`].
        lines: u32,
        /// With the time Docker noted for every line.
        times: bool,
        /// Goes on with new lines, else it ends there.
        live: bool,
    },
    /// `shell` inside the container, found by [`SshSession::docker_shell`].
    Shell {
        /// `bash` or `sh`.
        shell: Shell,
        /// Mark by which [`SshSession::docker_end_shell`] finds it again.
        mark: Uuid,
    },
}

/// Shell of an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Shell {
    Bash,
    Sh,
}

impl Shell {
    fn name(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Sh => "sh",
        }
    }
}

/// `About a minute`, `Less than a second`, `3 days`.
fn span(text: &str) -> Option<Span> {
    let mut words = text.split_whitespace();
    let (count, unit) = match words.next()? {
        "About" => (1, words.nth(1)?),
        "Less" => (1, words.nth(2)?),
        count => (count.parse().ok()?, words.next()?),
    };
    let unit = match unit.trim_end_matches('s') {
        "second" => Unit::Second,
        "minute" => Unit::Minute,
        "hour" => Unit::Hour,
        "day" => Unit::Day,
        "week" => Unit::Week,
        "month" => Unit::Month,
        "year" => Unit::Year,
        _ => return None,
    };
    Some((count, unit))
}

/// The text between the first brackets.
fn bracket(text: &str) -> Option<&str> {
    text.split_once('(')?.1.split_once(')').map(|(in_, _)| in_)
}

fn status(text: &str) -> ContainerStatus {
    let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
    let note = bracket(rest);
    let state = match word {
        "Up" if note == Some("Paused") => ContainerState::Paused,
        "Up" => ContainerState::Running,
        "Restarting" => ContainerState::Restarting,
        "Exited" => ContainerState::Exited,
        "Created" => ContainerState::Created,
        "Dead" => ContainerState::Dead,
        _ => ContainerState::Other,
    };
    let up = word == "Up";
    ContainerStatus {
        state,
        health: match note.filter(|_| up) {
            Some("healthy") => Some(Health::Healthy),
            Some("unhealthy") => Some(Health::Unhealthy),
            Some(note) if note.starts_with("health:") => Some(Health::Starting),
            _ => None,
        },
        code: note.filter(|_| !up).and_then(|code| code.parse().ok()),
        span: if up {
            span(rest)
        } else {
            rest.split_once(") ").and_then(|(_, ago)| span(ago))
        },
    }
}

/// Only the full id leads to exactly the container of the list.
fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn checked(id: &str) -> Result<&str> {
    if is_id(id) {
        Ok(id)
    } else {
        Err(ProtoSshError::InvalidConfig("not a container id"))
    }
}

fn list(text: &str) -> Vec<Container> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.trim_end_matches('\r').split('\t');
            let (id, name) = (fields.next()?, fields.next()?);
            let (image, text) = (fields.next()?, fields.next()?);
            is_id(id).then(|| Container {
                id: id.to_owned(),
                // Links to other containers follow after commas.
                name: name.split(',').next().unwrap_or(name).to_owned(),
                image: image.to_owned(),
                text: text.to_owned(),
                status: status(text),
            })
        })
        .collect()
}

/// What a failed command means.
fn reason(message: &str, code: Option<u32>, sudo: bool) -> DockerError {
    let text = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let not_found = has(&["not found", "no such file"]) || code == Some(127);
    if sudo
        && (has(&[
            "not in the sudoers",
            "may not run sudo",
            "is not allowed to",
            "not allowed to run sudo",
            "no new privileges",
        ]) || not_found && !text.contains("docker"))
    {
        DockerError::SudoDenied
    } else if text.contains("no such container") {
        DockerError::Gone
    } else if has(&["is not running", "is restarting", "is paused"]) {
        DockerError::NotRunning
    } else if text.contains("permission denied") && text.contains("docker") {
        DockerError::Denied
    } else if has(&[
        "cannot connect to the docker",
        "failed to connect to the docker",
    ]) {
        DockerError::ServiceDown
    } else if not_found && has(&["docker: ", "docker\"", "\"docker", "docker'"])
        || code == Some(127)
    {
        DockerError::Missing
    } else if text.trim().is_empty() {
        DockerError::Other(format!("exit code {}", code.unwrap_or_default()))
    } else {
        DockerError::Other(message.trim().to_owned())
    }
}

/// How a command ended.
struct Ended {
    code: Option<u32>,
    out: Vec<u8>,
    err: String,
}

impl Ended {
    fn ok(self, access: &DockerAccess) -> Result<String> {
        if self.code == Some(0) {
            return Ok(String::from_utf8_lossy(&self.out).into_owned());
        }
        if self.code.is_none() && self.err.trim().is_empty() {
            return Err(ProtoSshError::Disconnected);
        }
        let sudo = matches!(access, DockerAccess::Sudo(_));
        Err(reason(&self.err, self.code, sudo).into())
    }
}

/// `docker` with `args`, which are quoted already, for the login shell of the
/// server. `ask` is what `sudo` asks with.
fn command(access: &DockerAccess, args: &str, ask: &str) -> String {
    match access {
        DockerAccess::Direct => format!("env LC_ALL=C docker {args}"),
        DockerAccess::Sudo(_) => format!("env LC_ALL=C sudo -S -p {ask} -- docker {args}"),
    }
}

/// The same in a terminal. With a password `sudo` is told to ask in any case
/// (`-k`): then nothing of the container can come before the question.
fn terminal_command(access: &DockerAccess, args: &str, ask: &str) -> String {
    match access {
        DockerAccess::Direct => format!("docker {args}"),
        DockerAccess::Sudo(None) => format!("sudo -- docker {args}"),
        DockerAccess::Sudo(Some(_)) => format!("sudo -k -p {ask} -- docker {args}"),
    }
}

/// Unknown to the server's own messages, so they cannot be mistaken for it.
fn new_ask() -> String {
    format!("RR-ASK-{}", Uuid::new_v4().simple())
}

fn view_args(id: &str, view: &DockerView) -> String {
    match view {
        DockerView::Log { lines, times, live } => {
            let live = if *live { "-f " } else { "" };
            let times = if *times { "-t " } else { "" };
            let lines = (*lines).clamp(1, MAX_LOG_LINES);
            format!("logs {live}{times}--tail {lines} {id}")
        }
        DockerView::Shell { shell, mark } => {
            format!("exec -it -e RR_TAB={mark} {id} {}", shell.name())
        }
    }
}

fn keep(buffer: &mut Vec<u8>, data: &[u8], limit: usize) {
    let room = limit.saturating_sub(buffer.len());
    buffer.extend_from_slice(&data[..data.len().min(room)]);
}

/// Answers the question of `sudo` in a terminal and keeps both out of sight.
pub(crate) struct SudoAnswer {
    ask: String,
    password: Zeroizing<String>,
    step: Step,
    held: Vec<u8>,
}

#[derive(PartialEq)]
enum Step {
    /// The question has not come yet.
    Before,
    /// Answered; the rest of its line is not shown.
    Answered,
    /// `sudo` has nothing to ask any more.
    Over,
}

impl SudoAnswer {
    fn new(ask: String, password: Zeroizing<String>) -> Self {
        Self {
            ask,
            password,
            step: Step::Before,
            held: Vec::new(),
        }
    }

    /// New output: what may be shown, and what to type.
    pub(crate) fn output(&mut self, data: Vec<u8>) -> (Vec<u8>, Option<Zeroizing<Vec<u8>>>) {
        if self.step == Step::Over {
            return (data, None);
        }
        self.held.extend(data);
        let mut shown = Vec::new();
        let mut typed = None;
        if self.step == Step::Before {
            let ask = self.ask.as_bytes();
            if let Some(at) = self.held.windows(ask.len()).position(|part| part == ask) {
                let line = self.held[..at].iter().rposition(|b| *b == b'\n');
                shown.extend_from_slice(&self.held[..line.map_or(0, |end| end + 1)]);
                self.held.drain(..at + ask.len());
                self.step = Step::Answered;
                typed = Some(Zeroizing::new([self.password.as_bytes(), b"\r"].concat()));
                self.password = Zeroizing::default();
            }
        }
        if self.step == Step::Answered {
            if let Some(end) = self.held.iter().position(|b| *b == b'\n') {
                self.held.drain(..=end);
                self.step = Step::Over;
            }
        }
        if self.step == Step::Over || self.held.len() > MAX_BEFORE_ASK {
            shown.extend(self.end());
        }
        (shown, typed)
    }

    /// Nothing follows: what was kept back.
    pub(crate) fn end(&mut self) -> Vec<u8> {
        self.step = Step::Over;
        self.password = Zeroizing::default();
        let held = String::from_utf8_lossy(&std::mem::take(&mut self.held)).into_owned();
        held.replace(&self.ask, "[sudo] password: ").into_bytes()
    }
}

fn lost(err: russh::Error) -> ProtoSshError {
    tracing::debug!("docker: {err}");
    ProtoSshError::Disconnected
}

impl SshSession {
    /// Run `docker` once, without a terminal.
    async fn docker(&self, access: &DockerAccess, args: &str, limit: Duration) -> Result<Ended> {
        let password = match access {
            DockerAccess::Sudo(password) => password.as_ref(),
            DockerAccess::Direct => None,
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
                .exec(true, command(access, args, &ask))
                .await
                .map_err(lost)?;
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Data { data }) => keep(&mut out, &data, MAX_OUTPUT),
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
                        return Err(DockerError::Missing.into());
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

    /// All containers, also those that do not run.
    pub async fn docker_list(&self, access: &DockerAccess) -> Result<Vec<Container>> {
        let args = r"ps -a --no-trunc --format '{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}'";
        let text = self.docker(access, args, ANSWER_LIMIT).await?.ok(access)?;
        Ok(list(&text))
    }

    /// Fails if the log of the container cannot be read. Of its settings only
    /// this one leaves the server; others can hold passwords.
    pub async fn docker_check_log(&self, access: &DockerAccess, id: &str) -> Result<()> {
        let id = checked(id)?;
        let args =
            format!("inspect --type container --format '{{{{.HostConfig.LogConfig.Type}}}}' {id}");
        let driver = self.docker(access, &args, ANSWER_LIMIT).await?.ok(access)?;
        if driver.trim() == "none" {
            return Err(DockerError::NoLog.into());
        }
        Ok(())
    }

    /// The shell of the container: `bash`, else `sh`.
    pub async fn docker_shell(&self, access: &DockerAccess, id: &str) -> Result<Shell> {
        let id = checked(id)?;
        for shell in [Shell::Bash, Shell::Sh] {
            let args = format!("exec {id} {} -c :", shell.name());
            let ended = self.docker(access, &args, ANSWER_LIMIT).await?;
            // 126 and 127: Docker could not start it. The words differ by version.
            let text = format!("{}{}", ended.err, String::from_utf8_lossy(&ended.out));
            let missing = matches!(ended.code, Some(126 | 127))
                || text.contains("executable file not found")
                || text.contains("no such file or directory");
            if !missing || text.contains(&format!("sudo: {}", "docker")) {
                ended.ok(access)?;
                return Ok(shell);
            }
        }
        Err(DockerError::NoShell.into())
    }

    /// Restart the container, or start one that does not run.
    pub async fn docker_restart(&self, access: &DockerAccess, id: &str, start: bool) -> Result<()> {
        let verb = if start { "start" } else { "restart" };
        let args = format!("{verb} {}", checked(id)?);
        self.docker(access, &args, RESTART_LIMIT)
            .await?
            .ok(access)
            .map(drop)
    }

    /// Open a terminal with the log or a shell of the container.
    pub async fn docker_terminal(
        &self,
        access: &DockerAccess,
        id: &str,
        view: &DockerView,
        term: &str,
        cols: u32,
        rows: u32,
    ) -> Result<(SshTerminal, mpsc::Receiver<TerminalEvent>)> {
        let ask = new_ask();
        let command = terminal_command(access, &view_args(checked(id)?, view), &ask);
        let answer = match access {
            DockerAccess::Sudo(Some(password)) => Some(SudoAnswer::new(ask, password.clone())),
            _ => None,
        };
        self.open_command(&command, answer, term, cols, rows).await
    }

    /// End the shell with this mark, and what was started in it.
    pub async fn docker_end_shell(&self, access: &DockerAccess, id: &str, mark: Uuid) {
        let Ok(id) = checked(id) else { return };
        let args = format!("exec {id} sh -c {} sh {mark}", quote(END_SCRIPT));
        match self.docker(access, &args, END_LIMIT).await {
            Ok(ended) => tracing::debug!(code = ended.code, "shell in a container ended"),
            Err(err) => tracing::debug!("shell in a container not ended: {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "4f1c2a9d8e7b6c5d4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9b8c7d6e5f4a3b2c1d";

    fn seen(text: &str) -> (ContainerState, Option<Health>, Option<i32>, Option<Span>) {
        let ContainerStatus {
            state,
            health,
            code,
            span,
        } = status(text);
        (state, health, code, span)
    }

    #[test]
    fn the_log_begins_with_the_lines_asked_for() {
        let log = |lines, times, live| view_args("c1", &DockerView::Log { lines, times, live });
        assert_eq!(log(LOG_LINES, false, true), "logs -f --tail 200 c1");
        assert_eq!(log(100, true, true), "logs -f -t --tail 100 c1");
        assert_eq!(log(50, false, false), "logs --tail 50 c1");
        assert_eq!(log(0, false, true), "logs -f --tail 1 c1");
        assert_eq!(log(u32::MAX, false, true), "logs -f --tail 100000 c1");
    }

    #[test]
    fn the_status_text_is_understood() {
        use ContainerState as S;
        let up = |health, span| (S::Running, health, None, Some(span));
        assert_eq!(seen("Up 3 days"), up(None, (3, Unit::Day)));
        assert_eq!(seen("Up About an hour"), up(None, (1, Unit::Hour)));
        assert_eq!(
            seen("Up Less than a second (health: starting)"),
            up(Some(Health::Starting), (1, Unit::Second))
        );
        assert_eq!(
            seen("Up 2 weeks (unhealthy)"),
            up(Some(Health::Unhealthy), (2, Unit::Week))
        );
        assert_eq!(
            seen("Up 5 minutes (healthy)"),
            up(Some(Health::Healthy), (5, Unit::Minute))
        );
        assert_eq!(
            seen("Up 2 hours (Paused)"),
            (S::Paused, None, None, Some((2, Unit::Hour)))
        );
        assert_eq!(
            seen("Exited (137) About a minute ago"),
            (S::Exited, None, Some(137), Some((1, Unit::Minute)))
        );
        assert_eq!(
            seen("Restarting (1) 12 seconds ago"),
            (S::Restarting, None, Some(1), Some((12, Unit::Second)))
        );
        assert_eq!(seen("Created"), (S::Created, None, None, None));
        assert_eq!(seen("Dead"), (S::Dead, None, None, None));
        assert_eq!(seen("Removal In Progress"), (S::Other, None, None, None));
        assert_eq!(seen(""), (S::Other, None, None, None));
    }

    #[test]
    fn only_whole_lines_with_a_full_id_are_containers() {
        let text = format!(
            "{ID}\tanpr-api,web/api\tanpr/api:2.4\tUp 3 days\r\nWARNING: x\n4f1c\ta\tb\tUp 1 day\n"
        );
        let found = list(&text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "anpr-api");
        assert_eq!(found[0].image, "anpr/api:2.4");
        assert!(checked("x; reboot").is_err());
        assert!(checked(&format!("{}g", &ID[1..])).is_err());
    }

    #[test]
    fn failures_are_told_apart() {
        let direct = |text: &str, code| reason(text, Some(code), false);
        let sudo = |text: &str, code| reason(text, Some(code), true);
        for text in [
            "Got permission denied while trying to connect to the Docker daemon socket at unix:///var/run/docker.sock",
            "permission denied while trying to connect to the docker API at unix:///var/run/docker.sock",
        ] {
            assert_eq!(direct(text, 1), DockerError::Denied);
        }
        for text in [
            "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?",
            "failed to connect to the docker API at unix:///var/run/docker.sock; check if the path is correct and if the daemon is running: dial unix /var/run/docker.sock: connect: no such file or directory",
        ] {
            assert_eq!(direct(text, 1), DockerError::ServiceDown);
            assert_eq!(sudo(text, 1), DockerError::ServiceDown);
        }
        assert_eq!(
            direct("env: 'docker': No such file or directory", 127),
            DockerError::Missing
        );
        assert_eq!(
            sudo("sudo: docker: command not found", 1),
            DockerError::Missing
        );
        assert_eq!(
            sudo("env: 'sudo': No such file or directory", 127),
            DockerError::SudoDenied
        );
        assert_eq!(
            sudo("oper is not in the sudoers file.", 1),
            DockerError::SudoDenied
        );
        assert_eq!(
            sudo(
                "Sorry, user oper is not allowed to execute '/usr/bin/docker ps' as root on lc1.",
                1
            ),
            DockerError::SudoDenied
        );
        assert_eq!(
            direct("Error response from daemon: No such container: 4f1c", 1),
            DockerError::Gone
        );
        assert_eq!(
            direct(
                "Error response from daemon: container 4f1c is not running",
                1
            ),
            DockerError::NotRunning
        );
        let other = "Error response from daemon: driver failed: port is already allocated";
        assert_eq!(direct(other, 1), DockerError::Other(other.into()));
    }

    #[test]
    fn the_password_is_not_part_of_a_command() {
        let access = DockerAccess::Sudo(Some(Zeroizing::new("geheim".into())));
        assert!(!command(&access, "ps", "ASK").contains("geheim"));
        let shown = terminal_command(&access, "ps", "ASK");
        assert_eq!(shown, "sudo -k -p ASK -- docker ps");
        assert!(!END_SCRIPT.contains('\''));
    }

    fn answer() -> SudoAnswer {
        SudoAnswer::new("RR-ASK-1".into(), Zeroizing::new("pw".into()))
    }

    #[test]
    fn the_question_of_sudo_is_answered_out_of_sight() {
        let mut sudo = answer();
        assert_eq!(sudo.output(b"Welcome\r\nRR-A".to_vec()), (vec![], None));
        let (shown, typed) = sudo.output(b"SK-1".to_vec());
        assert_eq!(shown, b"Welcome\r\n");
        assert_eq!(typed.unwrap().as_slice(), b"pw\r");
        assert_eq!(
            sudo.output(b"\r\nroot@4f1c:/# ".to_vec()),
            (b"root@4f1c:/# ".to_vec(), None)
        );
        // Never a second time, whatever a program writes.
        assert!(sudo.output(b"RR-ASK-1".to_vec()).1.is_none());

        // The words of sudo-rs around it go as well.
        let mut sudo = answer();
        assert!(sudo
            .output(b"[sudo: RR-ASK-1] Password: ".to_vec())
            .1
            .is_some());
        assert_eq!(sudo.output(b"\r\nlog".to_vec()).0, b"log");
    }

    #[test]
    fn without_a_question_nothing_is_lost() {
        let mut sudo = answer();
        assert_eq!(sudo.output(b"sudo: error".to_vec()), (vec![], None));
        assert_eq!(sudo.end(), b"sudo: error");
        let mut sudo = answer();
        let long = vec![b'x'; MAX_BEFORE_ASK + 1];
        assert_eq!(sudo.output(long.clone()), (long, None));
        assert!(sudo.output(b"RR-ASK-1".to_vec()).1.is_none());
    }
}
