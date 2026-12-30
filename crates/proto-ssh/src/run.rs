//! One command on one host, with its output as text.
//!
//! Servers run it directly (`exec`), which gives an exit code. Switches and
//! firewalls mostly know nothing but their command line, so there the lines are
//! typed like a person would. A line is only sent when the device shows its
//! prompt again: otherwise it could answer a question it was not meant for.

use std::time::Duration;

use russh::client::Msg;
use russh::{Channel, ChannelMsg, Sig};
use tokio::sync::watch;
use tokio::time::{sleep_until, Instant};

use crate::error::{ProtoSshError, Result};
use crate::screen::Screen;
use crate::ssh::SshSession;

/// How the command gets to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    /// Directly, unless the server names itself as a network device or refuses.
    Auto,
    /// As a command of its own (Linux, ESXi).
    Exec,
    /// Typed on the command line of a network device.
    Shell,
}

/// Bounds of one run.
#[derive(Debug, Clone, Copy)]
pub struct RunLimits {
    /// Time for the command and its output.
    pub timeout: Duration,
    /// Text kept per host, in bytes.
    pub max_output: usize,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEnd {
    /// The command ended; network devices give no exit code.
    Done(Option<u32>),
    /// Not finished in time. It may still be running on the host.
    Timeout,
    /// Stopped by the person. It may still be running on the host.
    Stopped,
    /// The device waits for an answer, which is never given.
    Question(String),
    /// The connection ended before the command did.
    Closed,
    /// No prompt was recognized, so nothing was sent.
    NoPrompt,
}

/// Result of [`SshSession::run`].
#[derive(Debug, Clone)]
pub struct RunOutput {
    /// Standard and error output as readable text.
    pub text: String,
    /// The output was longer than the limit.
    pub truncated: bool,
    /// How it ended.
    pub end: RunEnd,
    /// The lines were typed on the command line of a device.
    pub shell: bool,
    /// What the device wrote after each typed line, without echo and prompt.
    /// Lines that were never sent have none; empty on a server.
    pub parts: Vec<String>,
    /// How many of `parts`, from the first, are answers without anything missing.
    pub whole: usize,
    /// The name in the prompt of the device.
    pub device: Option<String>,
}

/// Quiet time after which a line without an end counts as complete.
const PROMPT_QUIET: Duration = Duration::from_millis(150);
/// The same for the first prompt, which may follow a banner in pieces, and for
/// one that looks different than before.
const NEW_PROMPT_QUIET: Duration = Duration::from_millis(700);
const PAGER_QUIET: Duration = Duration::from_millis(60);
const QUESTION_QUIET: Duration = Duration::from_millis(1_500);
/// Longest wait for the first prompt.
const LOGIN_LIMIT: Duration = Duration::from_secs(20);
/// Longest wait for the prompt after a capture was told to end.
const INTERRUPT_LIMIT: Duration = Duration::from_secs(3);
/// Processes left in the background keep the channel open after the command.
const AFTER_EXIT: Duration = Duration::from_secs(1);
/// Wide and high, so that devices neither wrap nor page if they honour it.
const COLS: u32 = 511;
const ROWS: u32 = 1_000;

/// `---(more)---`, `--More--`, `---- More ----`, `<--- More --->`.
fn is_pager(line: &str) -> bool {
    let text = line.trim().trim_start_matches('<');
    let dashes = text.len() - text.trim_start_matches('-').len();
    let word = text
        .trim_start_matches('-')
        .trim_start()
        .trim_start_matches('(');
    dashes >= 2
        && word
            .get(..4)
            .is_some_and(|w| w.eq_ignore_ascii_case("more"))
        && word[4..].contains("--")
        || is_less(line)
        || is_worded_pager(line)
}

/// Pagers without dashes: Extreme and Alcatel-Lucent.
fn is_worded_pager(line: &str) -> bool {
    let text = line.trim().to_lowercase();
    text.starts_with("press <space> to continue") || text.starts_with("more? [next screen")
}

/// The end of the banner of HPE and Aruba switches. Only before the first
/// prompt: later it may be the confirmation of something.
fn is_banner_stop(line: &str) -> bool {
    line.trim()
        .to_lowercase()
        .starts_with("press any key to continue")
}

/// `lines 1-23`, the last line of `less` on Palo Alto and Junos shells.
fn is_less(line: &str) -> bool {
    let text = line.trim();
    text == "(END)"
        || text.strip_prefix("lines ").is_some_and(|rest| {
            rest.starts_with(|c: char| c.is_ascii_digit())
                && rest
                    .chars()
                    .all(|c| c.is_ascii_digit() || "-/%() END".contains(c))
        })
}

/// A line a device ends its output with: `<sw1>`, `ops@sw1> `, `FGT (root) # `.
fn is_prompt(line: &str) -> bool {
    let text = line.trim();
    let mut chars = text.chars();
    text.chars().count() <= 120
        && matches!(chars.next_back(), Some('>' | '#' | '$' | '%' | ']'))
        && chars.any(char::is_alphanumeric)
        && !is_pager(text)
        && !is_question(text)
}

/// `Continue? [Y/N]:`, `Password:`, `Proceed with reload? [confirm]`.
fn is_question(line: &str) -> bool {
    let text = line.trim().to_lowercase();
    let end = text.trim_end_matches([':', ' ']);
    text.ends_with(['?', ':'])
        || [
            "[confirm]",
            "[y/n]",
            "(y/n)",
            "[yes/no]",
            "(yes/no)",
            "[no]",
            "[yes]",
        ]
        .iter()
        .any(|e| end.ends_with(e))
}

/// The name of the device inside its prompt: `sw1` in `ops@sw1>` and `[~sw1-Vlanif10]`.
fn prompt_name(prompt: &str) -> &str {
    let from = prompt.rfind('@').map_or(prompt, |at| &prompt[at + 1..]);
    from.split(|c: char| !(c.is_alphanumeric() || "-_.".contains(c)))
        .find(|part| !part.is_empty())
        .unwrap_or(from)
}

/// The mode may have changed (`<sw1>` to `[sw1]`), the device not.
fn same_device(line: &str, name: &str) -> bool {
    is_prompt(line) && line.contains(name)
}

/// Whether an SSH server names itself as something without a shell.
fn is_network_device(server_id: &str) -> bool {
    let id = server_id.to_lowercase();
    ["huawei", "cisco", "comware", "vrp", "fortinet", "paloalto"]
        .iter()
        .any(|word| id.contains(word))
}

/// Resolves when the person stops the run (or nobody can any more).
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

enum Heard {
    Output,
    Quiet,
    Closed,
    Stopped,
}

/// The command line of a device: what it shows and when it last did.
struct Cli {
    channel: Channel<Msg>,
    screen: Screen,
    last: Instant,
    /// Line ends when a pager got its last key. One key each: a second one
    /// could already answer the question after it.
    paged: Option<usize>,
    stop: watch::Receiver<bool>,
    follow: Option<Follow>,
}

/// How far a command that prints until it is told to end has come.
#[derive(Clone)]
pub struct Follow {
    /// The lines that count, such as the first one of a packet.
    pub counts: fn(&str) -> bool,
    /// Their number so far.
    pub count: watch::Sender<usize>,
}

impl Cli {
    /// Wait for output, at most until `until`.
    async fn hear(&mut self, until: Instant) -> Heard {
        tokio::select! {
            () = stopped(&mut self.stop) => Heard::Stopped,
            msg = self.channel.wait() => match msg {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    let from = self.screen.lines().len();
                    self.screen.feed(&data);
                    self.last = Instant::now();
                    if let Some(follow) = &self.follow {
                        let new = &self.screen.lines()[from..];
                        let new = new.iter().filter(|line| (follow.counts)(line)).count();
                        if new > 0 {
                            follow.count.send_modify(|count| *count += new);
                        }
                    }
                    Heard::Output
                }
                Some(ChannelMsg::Close | ChannelMsg::Eof) | None => Heard::Closed,
                Some(_) => Heard::Output,
            },
            () = sleep_until(until) => Heard::Quiet,
        }
    }

    /// Read until the device waits for a command. `Err` is any other end.
    ///
    /// `known` is the prompt so far and the number of line ends when a line was
    /// sent: the prompt that is still on the screen then is not the new one.
    async fn until_prompt(
        &mut self,
        known: Option<(&str, usize)>,
        deadline: Instant,
    ) -> std::result::Result<String, RunEnd> {
        loop {
            let line = self.screen.current();
            let fresh = known.is_none_or(|(_, ends)| self.screen.ends() > ends);
            // What the line means if nothing follows for a while.
            let paged = is_pager(&line) || known.is_none() && is_banner_stop(&line);
            let (quiet, pager) = match known {
                _ if paged && self.paged == Some(self.screen.ends()) => (None, false),
                _ if paged => (Some(PAGER_QUIET), true),
                _ if !fresh => (None, false),
                Some((prompt, _)) if line == prompt => (Some(PROMPT_QUIET), false),
                // Printed traffic can look like anything, also like a question.
                Some(_) if self.follow.is_some() => (None, false),
                Some((prompt, _)) if same_device(&line, prompt_name(prompt)) => {
                    (Some(NEW_PROMPT_QUIET), false)
                }
                None if is_prompt(&line) => (Some(NEW_PROMPT_QUIET), false),
                _ if is_question(&line) => (Some(QUESTION_QUIET), false),
                _ => (None, false),
            };
            let due = quiet.map(|quiet| self.last + quiet);
            match self.hear(due.unwrap_or(deadline).min(deadline)).await {
                Heard::Output => {}
                Heard::Stopped => return Err(RunEnd::Stopped),
                Heard::Closed => return Err(RunEnd::Closed),
                Heard::Quiet if Instant::now() >= deadline => return Err(RunEnd::Timeout),
                Heard::Quiet if pager => {
                    let key: &[u8] = if line.contains("(END)") { b"q" } else { b" " };
                    self.paged = Some(self.screen.ends());
                    if self.channel.data(key).await.is_err() {
                        return Err(RunEnd::Closed);
                    }
                }
                Heard::Quiet if is_prompt(&line) => return Ok(line),
                Heard::Quiet => return Err(RunEnd::Question(line.trim().to_owned())),
            }
        }
    }
}

impl Cli {
    /// Ctrl+C, and the rest of the output up to the prompt.
    async fn interrupt(&mut self, prompt: &str) {
        // Stopping has done its part; it must not cut the rest off as well.
        let (_keep, stop) = watch::channel(false);
        self.stop = stop;
        let ends = self.screen.ends();
        self.last = Instant::now();
        if self.channel.data(&b"\x03"[..]).await.is_ok() {
            let limit = Instant::now() + INTERRUPT_LIMIT;
            let _ = self.until_prompt(Some((prompt, ends)), limit).await;
        }
    }
}

fn failed(err: russh::Error) -> ProtoSshError {
    ProtoSshError::Ssh(err.to_string())
}

impl SshSession {
    /// Run `command` on a channel of its own. `stop` ends it early when it
    /// becomes `true`; what was read until then is returned.
    pub async fn run(
        &self,
        command: &str,
        mode: RunMode,
        limits: RunLimits,
        stop: watch::Receiver<bool>,
    ) -> Result<RunOutput> {
        let deadline = Instant::now() + limits.timeout;
        let channel = self.open_channel().await?;
        // Known by now: the server has answered on a channel.
        let device = self.server_id().is_some_and(is_network_device);
        if mode == RunMode::Shell || (mode == RunMode::Auto && device) {
            return run_shell(channel, command, limits, stop, None).await;
        }
        match run_exec(channel, command, limits, deadline, stop.clone()).await? {
            Some(output) => Ok(output),
            // Refused, so it did not run: the only case where it is sent again.
            None if mode == RunMode::Auto => {
                run_shell(self.open_channel().await?, command, limits, stop, None).await
            }
            None => Err(ProtoSshError::Ssh(
                "the server does not run commands directly".into(),
            )),
        }
    }

    /// Type one `command` that prints until it is done, like a packet capture.
    /// When the time is up or `stop` becomes `true` it gets Ctrl+C, so that it
    /// does not go on by itself; what was read until then is returned.
    pub async fn capture(
        &self,
        command: &str,
        limits: RunLimits,
        stop: watch::Receiver<bool>,
        follow: Follow,
    ) -> Result<RunOutput> {
        run_shell(
            self.open_channel().await?,
            command,
            limits,
            stop,
            Some(follow),
        )
        .await
    }
}

/// `None` if the server refused to run commands.
async fn run_exec(
    mut channel: Channel<Msg>,
    command: &str,
    limits: RunLimits,
    deadline: Instant,
    mut stop: watch::Receiver<bool>,
) -> Result<Option<RunOutput>> {
    let mut screen = Screen::new(limits.max_output);
    let mut code = None;
    let mut exited = false;
    let mut until = deadline;
    channel.exec(true, command).await.map_err(failed)?;
    let end = loop {
        let msg = tokio::select! {
            () = stopped(&mut stop) => break RunEnd::Stopped,
            () = sleep_until(until) => {
                break if exited { RunEnd::Done(code) } else { RunEnd::Timeout };
            }
            msg = channel.wait() => msg,
        };
        match msg {
            // Nobody types: a command that reads input gets its end at once.
            // If that fails the connection is gone, but the command was accepted.
            Some(ChannelMsg::Success) => {
                if channel.eof().await.is_err() {
                    break RunEnd::Closed;
                }
            }
            Some(ChannelMsg::Failure) => {
                let _ = channel.close().await;
                return Ok(None);
            }
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                screen.feed(&data);
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                (code, exited) = (Some(exit_status), true);
                until = deadline.min(Instant::now() + AFTER_EXIT);
            }
            // Killed by a signal: shown like a shell does, 128 and more.
            Some(ChannelMsg::ExitSignal { .. }) => {
                (code, exited) = (Some(128), true);
                until = deadline.min(Instant::now() + AFTER_EXIT);
            }
            Some(ChannelMsg::Close) | None => {
                break if exited {
                    RunEnd::Done(code)
                } else {
                    RunEnd::Closed
                };
            }
            Some(_) => {}
        }
    };
    if matches!(end, RunEnd::Timeout | RunEnd::Stopped) {
        // Newer OpenSSH servers pass it on; the others leave the command running.
        let _ = channel.signal(Sig::TERM).await;
    }
    let _ = channel.close().await;
    let mut lines = screen.lines().to_vec();
    lines.push(screen.current());
    Ok(Some(RunOutput {
        text: joined(&lines),
        truncated: screen.truncated(),
        end,
        shell: false,
        parts: Vec::new(),
        whole: 0,
        device: None,
    }))
}

async fn run_shell(
    channel: Channel<Msg>,
    command: &str,
    limits: RunLimits,
    stop: watch::Receiver<bool>,
    follow: Option<Follow>,
) -> Result<RunOutput> {
    channel
        .request_pty(false, "vt100", COLS, ROWS, 0, 0, &[])
        .await
        .map_err(failed)?;
    channel.request_shell(false).await.map_err(failed)?;
    let mut cli = Cli {
        channel,
        screen: Screen::new(limits.max_output),
        last: Instant::now(),
        paged: None,
        stop,
        follow,
    };
    let output = |cli: &Cli, from: usize, only: Option<&str>, end| RunOutput {
        text: transcript(&cli.screen, from, only),
        truncated: cli.screen.truncated(),
        end,
        shell: true,
        parts: Vec::new(),
        whole: 0,
        device: None,
    };
    let mut prompt = match cli.until_prompt(None, Instant::now() + LOGIN_LIMIT).await {
        Ok(prompt) => prompt,
        Err(end) => {
            let _ = cli.channel.close().await;
            let end = match end {
                RunEnd::Timeout => RunEnd::NoPrompt,
                other => other,
            };
            return Ok(output(&cli, 0, None, end));
        }
    };
    // The banner before the first prompt says nothing about the command.
    let from = cli.screen.lines().len();
    let lines: Vec<&str> = command
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    let only = match lines.as_slice() {
        [line] => Some(*line),
        _ => None,
    };
    // One limit for the whole command, as with a server.
    let deadline = Instant::now() + limits.timeout;
    let mut end = RunEnd::Done(None);
    let device = prompt_name(&prompt).to_owned();
    let mut parts = Vec::with_capacity(lines.len());
    let mut whole = 0;
    for line in &lines {
        // Checked right before sending: a stopped run must not send another line.
        if *cli.stop.borrow() {
            end = RunEnd::Stopped;
            break;
        }
        let ends = cli.screen.ends();
        let first = cli.screen.lines().len();
        cli.last = Instant::now();
        if cli
            .channel
            .data(format!("{line}\r").as_bytes())
            .await
            .is_err()
        {
            end = RunEnd::Closed;
            break;
        }
        let answer = cli.until_prompt(Some((&prompt, ends)), deadline).await;
        parts.push(transcript(&cli.screen, first, Some(line)));
        match answer {
            Ok(next) => prompt = next,
            Err(other) => {
                if cli.follow.is_some() && matches!(other, RunEnd::Timeout | RunEnd::Stopped) {
                    cli.interrupt(&prompt).await;
                }
                end = other;
                break;
            }
        }
        // Once the limit is reached, nothing more is kept.
        if !cli.screen.truncated() {
            whole = parts.len();
        }
    }
    let result = RunOutput {
        parts,
        whole,
        device: Some(device),
        ..output(&cli, from, only, end)
    };
    let _ = cli.channel.close().await;
    Ok(result)
}

/// What the device wrote since line `from`. Of a single command the echo and
/// the prompt after it are left out; with several they tell which is which.
fn transcript(screen: &Screen, from: usize, only: Option<&str>) -> String {
    let mut lines = screen.lines().get(from..).unwrap_or_default().to_vec();
    let last = screen.current();
    if let Some(command) = only {
        if lines.first().is_some_and(|line| line.ends_with(command)) {
            lines.remove(0);
        }
    }
    if !is_prompt(&last) {
        lines.push(last);
    }
    joined(&lines)
}

fn joined(lines: &[String]) -> String {
    let blank = |line: &&String| line.trim().is_empty();
    let start = lines.iter().take_while(blank).count();
    let end = lines.iter().rev().take_while(blank).count();
    if start >= lines.len() {
        return String::new();
    }
    lines[start..lines.len() - end].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_lines_are_told_apart() {
        for line in [
            "--More--",
            " --More-- ",
            "  ---- More ----",
            "---(more)---",
            "---(more 45%)---",
            "<--- More --->",
            "lines 1-23",
            "lines 1-23/90 (END)",
            "-- MORE --, next page: Space, next line: Enter, quit: Control-C",
            "--More-- (q) quit (u) pageup (/) search (n) repeat",
            "Press <SPACE> to continue or <Q> to quit:",
            "More? [next screen <sp>, next line <cr>, filter pattern </>, quit </q>]",
        ] {
            assert!(is_pager(line) && !is_prompt(line), "{line}");
        }
        for line in [
            "<HUAWEI>",
            "[~sw1-Vlanif10]",
            "sw1#",
            "sw1(config-if)#",
            "ops@sw1> ",
            "admin@PA-220(active)>",
            "FGT60F (global) # ",
            "root@pve1:~#",
        ] {
            assert!(is_prompt(line) && !is_pager(line), "{line}");
        }
        for line in [
            "Change now? [Y/N]:",
            "Proceed with reload? [confirm]",
            "Password:",
            "Destination filename [startup-config]? ",
            "Do you want to continue? (y/n)",
            "Are you sure? [no]:",
        ] {
            assert!(is_question(line) && !is_prompt(line), "{line}");
        }
        for line in [
            "",
            "####",
            "more or less",
            "Interface up",
            "lines of code",
            "Press any key to continue",
        ] {
            assert!(!is_prompt(line) && !is_pager(line), "{line}");
        }
    }

    #[test]
    fn the_device_is_known_by_its_name_in_the_prompt() {
        for (prompt, name) in [
            ("<HUAWEI>", "HUAWEI"),
            ("ops@sw1>", "sw1"),
            ("sw-1.x(config)#", "sw-1.x"),
            ("FGT60F (global) #", "FGT60F"),
        ] {
            assert_eq!(prompt_name(prompt), name);
        }
        assert!(same_device("[HUAWEI]", "HUAWEI"));
        assert!(!same_device("progress 40%", "HUAWEI"));
    }

    #[test]
    fn network_devices_give_themselves_away() {
        assert!(is_network_device("SSH-2.0-HUAWEI-1.5"));
        assert!(is_network_device("SSH-2.0-Cisco-1.25"));
        assert!(!is_network_device("SSH-2.0-OpenSSH_9.2p1 Debian-2"));
    }

    use crate::ssh::{HostKeyPolicy, SshConnectConfig, SshCredentials};
    use russh::keys::{Algorithm, PrivateKey};
    use russh::server::{self, Auth, Server as _, Session};
    use russh::ChannelId;
    use std::sync::{Arc, Mutex};
    use zeroize::Zeroizing;

    type Handled<T> = std::result::Result<T, russh::Error>;

    /// A switch with a pager and questions; `exec` runs commands like a server.
    #[derive(Clone)]
    struct Device {
        exec: bool,
        greeting: &'static str,
        /// Everything it was sent: lines, single keys and direct commands.
        got: Arc<Mutex<Vec<String>>>,
        line: String,
        prompt: &'static str,
        paging: bool,
        sniffing: bool,
    }

    impl server::Server for Device {
        type Handler = Self;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
            self.clone()
        }
    }

    impl Device {
        fn note(&self, text: &str) {
            self.got.lock().unwrap().push(text.to_owned());
        }

        fn answer(&mut self, line: &str) -> String {
            let text = match line {
                "show version" => "Version 1.2\r\nUptime 3 days\r\n",
                "show long" => {
                    self.paging = true;
                    return "one\r\n --More-- ".into();
                }
                "configure" => {
                    self.prompt = "sw1(config)#";
                    ""
                }
                "reload" => return "Proceed with reload? [confirm]".into(),
                "hang" => return "working\r\n".into(),
                "wait" => return "Press any key to continue".into(),
                "sniff" => {
                    self.sniffing = true;
                    return "0x0000 aa\r\nsw2#\r\n0x0000 bb\r\nPassword:".into();
                }
                _ => "% Invalid input\r\n",
            };
            format!("{text}{}", self.prompt)
        }
    }

    impl server::Handler for Device {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Handled<Auth> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Handled<()> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            id: ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Handled<()> {
            if !self.exec {
                return session.channel_failure(id);
            }
            let command = String::from_utf8_lossy(data).into_owned();
            self.note(&command);
            session.channel_success(id)?;
            session.data(id, b"out\n".to_vec())?;
            if command == "hang" {
                return Ok(());
            }
            session.extended_data(id, 1, b"err\n".to_vec())?;
            session.exit_status_request(id, 3)?;
            session.close(id)
        }

        async fn shell_request(&mut self, id: ChannelId, session: &mut Session) -> Handled<()> {
            session.data(id, self.greeting.as_bytes().to_vec())
        }

        async fn data(&mut self, id: ChannelId, data: &[u8], session: &mut Session) -> Handled<()> {
            for c in String::from_utf8_lossy(data).chars() {
                if self.paging {
                    self.note(&format!("key {c:?}"));
                    self.paging = false;
                    session.data(id, format!("\r          \rtwo\r\n{}", self.prompt))?;
                } else if self.sniffing {
                    self.note(&format!("key {c:?}"));
                    self.sniffing = false;
                    session.data(id, format!("^C\r\n2 packets\r\n{}", self.prompt))?;
                } else if c == '\r' {
                    let line = std::mem::take(&mut self.line);
                    self.note(&line);
                    let answer = self.answer(&line);
                    session.data(id, format!("\r\n{answer}"))?;
                } else {
                    self.line.push(c);
                    session.data(id, c.to_string())?;
                }
            }
            Ok(())
        }
    }

    async fn run_on(
        exec: bool,
        greeting: &'static str,
        command: &str,
        mode: RunMode,
    ) -> (Result<RunOutput>, Vec<String>) {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let mut config = server::Config::default();
        config.keys = vec![key];
        let config = Arc::new(config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let mut device = Device {
            exec,
            greeting,
            got: Arc::clone(&got),
            line: String::new(),
            prompt: "sw1#",
            paging: greeting.contains("any key"),
            sniffing: false,
        };
        tokio::spawn(async move {
            let _ = device.run_on_socket(config, &listener).await;
        });
        let session = SshSession::connect(SshConnectConfig {
            host: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            credentials: SshCredentials::Password(Zeroizing::new("pw".into())),
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: Duration::from_secs(10),
            keepalive_interval: None,
            modern_only: false,
        })
        .await
        .unwrap();
        let limits = RunLimits {
            timeout: Duration::from_secs(3),
            max_output: 10_000,
        };
        let (_keep, stop) = watch::channel(false);
        let result = if command == "sniff" {
            let (count, seen) = watch::channel(0);
            let counts = |line: &str| line.starts_with("0x0000");
            let limits = RunLimits {
                timeout: Duration::from_millis(1_800),
                ..limits
            };
            let result = session
                .capture(command, limits, stop, Follow { counts, count })
                .await;
            assert_eq!(*seen.borrow(), 2);
            result
        } else {
            session.run(command, mode, limits, stop).await
        };
        let got = got.lock().unwrap().clone();
        (result, got)
    }

    const LOGIN: &str = "Welcome\r\n\r\nsw1#";

    #[tokio::test]
    async fn a_server_runs_it_directly_and_gives_the_exit_code() {
        let (result, got) = run_on(true, LOGIN, "uptime", RunMode::Auto).await;
        let output = result.unwrap();
        assert_eq!(output.end, RunEnd::Done(Some(3)));
        assert_eq!((output.text.as_str(), output.shell), ("out\nerr", false));
        assert_eq!(got, ["uptime"]);
    }

    #[tokio::test]
    async fn a_command_without_an_end_is_cut_off_with_its_output() {
        let (result, _) = run_on(true, LOGIN, "hang", RunMode::Exec).await;
        let output = result.unwrap();
        assert_eq!((output.end, output.text.as_str()), (RunEnd::Timeout, "out"));
        let (result, _) = run_on(false, LOGIN, "hang", RunMode::Shell).await;
        let output = result.unwrap();
        assert_eq!(
            (output.end, output.text.as_str()),
            (RunEnd::Timeout, "working")
        );
    }

    #[tokio::test]
    async fn a_device_that_refuses_gets_the_line_typed_once() {
        let (result, got) = run_on(false, LOGIN, "show version", RunMode::Auto).await;
        let output = result.unwrap();
        assert_eq!(output.end, RunEnd::Done(None));
        assert!(output.shell);
        assert_eq!(output.text, "Version 1.2\nUptime 3 days");
        assert_eq!(got, ["show version"]);
        let (result, got) = run_on(false, LOGIN, "show version", RunMode::Exec).await;
        assert!(result.is_err() && got.is_empty());
    }

    #[tokio::test]
    async fn a_pager_gets_one_key_and_the_mode_may_change() {
        let command = "show long\nconfigure\n\nshow version\n";
        let (result, got) = run_on(false, LOGIN, command, RunMode::Shell).await;
        let output = result.unwrap();
        assert_eq!(output.end, RunEnd::Done(None));
        assert_eq!(got, ["show long", "key ' '", "configure", "show version"]);
        assert_eq!(
            output.text,
            "sw1#show long\none\ntwo\nsw1#configure\nsw1(config)#show version\nVersion 1.2\nUptime 3 days"
        );
        assert_eq!(output.parts, ["one\ntwo", "", "Version 1.2\nUptime 3 days"]);
    }

    #[tokio::test]
    async fn a_banner_that_waits_for_a_key_gets_one_before_the_first_command_only() {
        let greeting = "ArubaOS-Switch\r\n\r\nPress any key to continue";
        let (result, got) = run_on(false, greeting, "show version", RunMode::Shell).await;
        let output = result.unwrap();
        assert_eq!(output.end, RunEnd::Done(None));
        assert_eq!(got, ["key ' '", "show version"]);
        assert_eq!(output.text, "Version 1.2\nUptime 3 days");
        let (result, got) = run_on(false, LOGIN, "wait", RunMode::Shell).await;
        assert_eq!(result.unwrap().end, RunEnd::Timeout);
        assert_eq!(got, ["wait"], "after a command it may be a confirmation");
    }

    #[tokio::test]
    async fn a_capture_is_ended_with_one_key_and_keeps_what_it_printed() {
        let (result, got) = run_on(false, LOGIN, "sniff", RunMode::Shell).await;
        let output = result.unwrap();
        // Neither the other prompt nor the word that looks like a question ended it.
        assert_eq!(output.end, RunEnd::Timeout);
        assert_eq!(got, ["sniff", "key '\\u{3}'"]);
        assert_eq!(
            output.text,
            "0x0000 aa\nsw2#\n0x0000 bb\nPassword:^C\n2 packets"
        );
    }

    #[tokio::test]
    async fn a_question_is_never_answered() {
        let (result, got) = run_on(false, LOGIN, "reload\ny\n", RunMode::Shell).await;
        let output = result.unwrap();
        assert_eq!(
            output.end,
            RunEnd::Question("Proceed with reload? [confirm]".into())
        );
        assert_eq!(got, ["reload"], "the next line must not become the answer");
        assert_eq!(output.whole, 0);
        let (result, _) = run_on(false, LOGIN, "show version\nhang\nx", RunMode::Shell).await;
        let output = result.unwrap();
        assert_eq!(output.end, RunEnd::Timeout);
        assert_eq!(output.parts[..output.whole], ["Version 1.2\nUptime 3 days"]);
        let greeting = "The password needs to be changed. Change now? [Y/N]:";
        let (result, got) = run_on(false, greeting, "show version", RunMode::Shell).await;
        assert!(matches!(result.unwrap().end, RunEnd::Question(_)) && got.is_empty());
    }
}
