//! Saving a text file with `sudo`, for files the login user may read but not write.
//!
//! The text travels over an exec channel of the existing SSH session. It is
//! never part of the command line, where other users of the server could see it,
//! and the password is sent only after `sudo` has asked for it: with `NOPASSWD`
//! it would otherwise end up in the file.

use std::time::Duration;

use russh::{Channel, ChannelMsg};
use tokio::time::Instant;
use uuid::Uuid;

use crate::access::AccessChange;
use crate::error::{ProtoSshError, Result};
use crate::sftp::SftpClient;
use crate::ssh::SshSession;
use crate::text_file::{self, LineEnding, SavedText};

/// Longest wait for `sudo` to answer: login checks over the network can take a while.
const ANSWER_LIMIT: Duration = Duration::from_secs(60);
/// Longest time for sending and writing the text.
const WRITE_LIMIT: Duration = Duration::from_secs(120);
/// How much of the server's messages is kept for the error text.
const MAX_MESSAGE: usize = 4 * 1024;

/// Runs as root: `$1` is the target, `$2` the size of the text, `$3` the mark for
/// "send the text", `$4` the real path of the target when it was checked. The text
/// goes to a private temporary file first, so a broken connection cannot leave half
/// a file. Then it is written in place, which keeps
/// owner, mode and links. Between the check and now, someone who may write to the
/// folder can have put a link to another file there, which root would follow. So
/// the file is opened first, and what is open must be the checked one. Where there
/// is no `/proc`, the path is looked at once more instead. No single quotes in here,
/// it is quoted with them.
const SCRIPT: &str = concat!(
    "umask 077; t=$(mktemp) || exit 91; trap \"rm -f \\\"$t\\\"\" EXIT; ",
    "printf %s \"$3\"; cat >\"$t\" || exit 92; ",
    "[ \"$(wc -c <\"$t\")\" -eq \"$2\" ] || exit 92; ",
    "o=$4; [ -f \"$1\" ] || exit 93; exec 3<\"$1\"; ",
    "if [ -e /proc/$$/fd/3 ]; then o=/proc/$$/fd/3; n=$(readlink \"$o\"); ",
    "elif [ -L \"$4\" ]; then n=; else n=$4; fi; ",
    "[ \"$n\" = \"$4\" ] || exit 95; true >>\"$o\" || exit 93; cat \"$t\" >\"$o\" || exit 94"
);
/// Runs as root: `$1` is the mark for "started", `$2` the owner (`user:group`)
/// and `$3` the mode as `chmod` takes them, each empty for "leave it", `$4` is `1`
/// for everything below too; then the real paths. The owner comes first: changing
/// it takes setuid and setgid away. Links found on the way are not followed.
/// As with [`SCRIPT`], someone may have put a link in the place of a path since it
/// was shown. So a folder is entered and a file opened first, and what was reached
/// must have that very path. No single quotes in here, it is quoted with them.
const ACCESS_SCRIPT: &str = concat!(
    "printf %s \"$1\"; o=$2; m=$3; r=$4; shift 4; e=0; ",
    "one() { { [ -z \"$o\" ] || chown -- \"$o\" \"$1\"; } && ",
    "{ [ -z \"$m\" ] || chmod -- \"$m\" \"$1\"; }; }; ",
    "all() { { [ -z \"$o\" ] || chown -hR -- \"$o\" .; } && ",
    "{ [ -z \"$m\" ] || chmod -R -- \"$m\" .; }; }; ",
    "is() { [ \"$1\" = \"$p\" ] || { echo \"$p: leads to another file now, not changed\" >&2; false; }; }; ",
    "for p do if [ -d \"$p\" ]; then ",
    "cd -P -- \"$p\" && is \"$(pwd -P)\" && if [ \"$r\" = 1 ]; then all; else one .; fi || e=96; ",
    "elif [ -f \"$p\" ]; then { ",
    "if [ -e /proc/$$/fd/3 ]; then f=/proc/$$/fd/3; n=$(readlink \"$f\"); ",
    "elif [ -L \"$p\" ]; then n=; else f=$p; n=$p; fi; ",
    "is \"$n\" && one \"$f\"; } 3<\"$p\" || e=96; ",
    "else echo \"$p: not a file or folder\" >&2; e=96; fi; done; exit $e"
);
/// Longest time for changing the access of a folder with everything in it.
const ACCESS_LIMIT: Duration = Duration::from_secs(600);
/// Paths for one command. Linux takes at most 128 KB as one argument, and this
/// one is quoted once more on the way.
const MAX_PATHS: usize = 48 * 1024;

/// The script had started to replace the content when it failed.
const EXIT_INCOMPLETE: u32 = 94;
/// The path leads to another file than the one that was checked.
const EXIT_OTHER_FILE: u32 = 95;

/// Quote one argument for the login shell of the server.
pub(crate) fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn command(path: &str, real: &str, size: usize, ask: &str, go: &str) -> String {
    format!(
        "env LC_ALL=C sudo -S -p {ask} -- sh -c {} sh {} {size} {go} {}",
        quote(SCRIPT),
        quote(path),
        quote(real),
    )
}

fn access_command(
    ask: &str,
    go: &str,
    owner: &str,
    mode: &str,
    all: bool,
    paths: &[&str],
) -> String {
    let mut command = format!(
        "env LC_ALL=C sudo -S -p {ask} -- sh -c {} sh {go} {} {} {}",
        quote(ACCESS_SCRIPT),
        quote(owner),
        quote(mode),
        u8::from(all),
    );
    for path in paths {
        command.push(' ');
        command.push_str(&quote(path));
    }
    command
}

/// Paths in groups that are short enough for one command.
fn groups<'a>(paths: &'a [&'a str]) -> Vec<&'a [&'a str]> {
    let mut groups = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (at, path) in paths.iter().enumerate() {
        let len = quote(path).len() + 1;
        if at > start && size + len > MAX_PATHS {
            groups.push(&paths[start..at]);
            (start, size) = (at, 0);
        }
        size += len;
    }
    if start < paths.len() {
        groups.push(&paths[start..]);
    }
    groups
}

/// What to do after output of the server.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    SendPassword,
    SendText,
}

/// The conversation with `sudo`, without the channel it runs over.
struct Dialog {
    ask: String,
    go: String,
    has_password: bool,
    asked: usize,
    started: bool,
    out: Vec<u8>,
    err: Vec<u8>,
}

impl Dialog {
    fn new(has_password: bool) -> Self {
        // Unknown to the server's own messages, so they cannot be mistaken for it.
        let id = Uuid::new_v4().simple();
        Self {
            ask: format!("RR-ASK-{id}"),
            go: format!("RR-GO-{id}"),
            has_password,
            asked: 0,
            started: false,
            out: Vec::new(),
            err: Vec::new(),
        }
    }

    fn output(&mut self, data: &[u8]) -> Step {
        keep(&mut self.out, data);
        if !self.started && String::from_utf8_lossy(&self.out).contains(&self.go) {
            self.started = true;
            return Step::SendText;
        }
        Step::Wait
    }

    fn message(&mut self, data: &[u8]) -> Result<Step> {
        keep(&mut self.err, data);
        // `sudo-rs` puts the prompt between words of its own.
        let asked = String::from_utf8_lossy(&self.err)
            .matches(&self.ask)
            .count();
        if self.started || asked <= self.asked {
            return Ok(Step::Wait);
        }
        self.asked = asked;
        match (self.has_password, asked) {
            (false, _) => Err(ProtoSshError::SudoPasswordNeeded),
            (true, 1) => Ok(Step::SendPassword),
            (true, _) => Err(ProtoSshError::SudoWrongPassword),
        }
    }

    /// The channel is closed; `status` is the exit code, if there was one.
    fn finish(&self, status: Option<u32>) -> Result<()> {
        if self.started && status == Some(0) {
            return Ok(());
        }
        if status.is_none() && self.err.is_empty() {
            return Err(ProtoSshError::Disconnected);
        }
        let text = String::from_utf8_lossy(&self.err).replace(&self.ask, "");
        let text = text.trim();
        let text = if self.started && status == Some(EXIT_OTHER_FILE) {
            "the path leads to another file now, nothing was written".to_owned()
        } else if text.is_empty() {
            format!("exit code {}", status.unwrap_or_default())
        } else {
            text.to_owned()
        };
        if self.started && status == Some(EXIT_INCOMPLETE) {
            return Err(ProtoSshError::FileIncomplete(text));
        }
        Err(ProtoSshError::Sudo(text))
    }
}

fn keep(buffer: &mut Vec<u8>, data: &[u8]) {
    let room = MAX_MESSAGE.saturating_sub(buffer.len());
    buffer.extend_from_slice(&data[..data.len().min(room)]);
}

fn lost(err: russh::Error) -> ProtoSshError {
    tracing::debug!("sudo: {err}");
    ProtoSshError::Disconnected
}

/// Run the conversation on an open channel.
async fn converse(
    channel: &mut Channel<russh::client::Msg>,
    command: impl FnOnce(&Dialog) -> String,
    data: &[u8],
    limit: Duration,
    password: Option<&str>,
) -> Result<()> {
    let mut dialog = Dialog::new(password.is_some());
    let command = command(&dialog);
    channel.exec(true, command).await.map_err(lost)?;
    let mut deadline = Instant::now() + ANSWER_LIMIT;
    let mut status = None;
    loop {
        let message = tokio::time::timeout_at(deadline, channel.wait())
            .await
            .map_err(|_| ProtoSshError::Timeout)?;
        let step = match message {
            Some(ChannelMsg::Data { data }) => dialog.output(&data),
            Some(ChannelMsg::ExtendedData { data, .. }) => dialog.message(&data)?,
            Some(ChannelMsg::Failure) => {
                return Err(ProtoSshError::Sudo("the server runs no commands".into()));
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                status = Some(exit_status);
                Step::Wait
            }
            Some(ChannelMsg::Close) | None => return dialog.finish(status),
            Some(_) => Step::Wait,
        };
        match step {
            Step::Wait => {}
            Step::SendPassword => {
                let mut line = zeroize::Zeroizing::new(Vec::new());
                line.extend_from_slice(password.unwrap_or_default().as_bytes());
                line.push(b'\n');
                channel.data(line.as_slice()).await.map_err(lost)?;
            }
            Step::SendText => {
                deadline = Instant::now() + limit;
                let send = async {
                    if !data.is_empty() {
                        channel.data(data).await?;
                    }
                    channel.eof().await
                };
                tokio::time::timeout_at(deadline, send)
                    .await
                    .map_err(|_| ProtoSshError::Timeout)?
                    .map_err(lost)?;
            }
        }
    }
}

impl SshSession {
    async fn sudo(
        &self,
        command: impl FnOnce(&Dialog) -> String,
        data: &[u8],
        limit: Duration,
        password: Option<&str>,
    ) -> Result<()> {
        let mut channel = self.open_channel().await?;
        let result = converse(&mut channel, command, data, limit, password).await;
        let _ = tokio::time::timeout(Duration::from_secs(1), channel.close()).await;
        result
    }

    /// Change owner and permissions as root through `sudo`.
    pub async fn sudo_set_access(
        &self,
        paths: &[&str],
        change: &AccessChange,
        password: Option<&str>,
    ) -> Result<()> {
        change.check(paths)?;
        if password.is_some_and(|p| p.contains(['\n', '\r'])) {
            return Err(ProtoSshError::SudoWrongPassword);
        }
        let (owner, mode) = (change.owner_text(), change.mode_text());
        for paths in groups(paths) {
            let command = |dialog: &Dialog| {
                access_command(
                    &dialog.ask,
                    &dialog.go,
                    &owner,
                    &mode,
                    change.recursive,
                    paths,
                )
            };
            self.sudo(command, &[], ACCESS_LIMIT, password).await?;
        }
        Ok(())
    }

    /// Replace the content of a file as root through `sudo`.
    ///
    /// Without a `password` this works only where `sudo` asks for none, else it
    /// fails with `SudoPasswordNeeded`. With `expected`, the version the file was
    /// opened with, nothing is written when the file has another content by now.
    pub async fn sudo_write_text_file(
        &self,
        sftp: &SftpClient,
        path: &str,
        content: &str,
        ending: LineEnding,
        expected: Option<&str>,
        password: Option<&str>,
    ) -> Result<SavedText> {
        if path.contains(['\0', '\n', '\r']) || password.is_some_and(|p| p.contains(['\n', '\r'])) {
            return Err(ProtoSshError::InvalidFileName);
        }
        let data = text_file::encode(content, ending)?;
        let real = sftp.canonicalize(path).await?;
        if real.contains(['\0', '\n', '\r']) {
            return Err(ProtoSshError::InvalidFileName);
        }
        sftp.check_writable_target(&real, expected).await?;
        let command = |dialog: &Dialog| command(path, &real, data.len(), &dialog.ask, &dialog.go);
        self.sudo(command, &data, WRITE_LIMIT, password).await?;
        Ok(SavedText {
            size: data.len() as u64,
            version: text_file::version(&data),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_for_the_shell() {
        assert_eq!(quote("/etc/a b"), "'/etc/a b'");
        assert_eq!(quote("/x'; rm -rf /'"), r"'/x'\''; rm -rf /'\'''");
        assert!(!SCRIPT.contains('\''));
    }

    #[test]
    fn the_password_is_sent_only_after_the_question_and_only_once() {
        let mut dialog = Dialog::new(true);
        let ask = dialog.ask.clone();
        assert_eq!(dialog.message(b"We trust you\n").unwrap(), Step::Wait);
        // In two parts, and between the words of sudo-rs.
        let (a, b) = ask.split_at(9);
        let first = dialog.message(format!("[sudo: {a}").as_bytes());
        assert_eq!(first.unwrap(), Step::Wait);
        let second = dialog.message(format!("{b}] Password: ").as_bytes());
        assert_eq!(second.unwrap(), Step::SendPassword);
        assert_eq!(dialog.message(b"Sorry\n").unwrap(), Step::Wait);
        let again = dialog.message(ask.as_bytes());
        assert!(matches!(again, Err(ProtoSshError::SudoWrongPassword)));
    }

    #[test]
    fn without_a_question_only_the_text_is_sent() {
        let mut dialog = Dialog::new(true);
        let go = dialog.go.clone();
        assert_eq!(dialog.output(go.as_bytes()), Step::SendText);
        assert_eq!(dialog.output(b"x"), Step::Wait);
        assert!(dialog.finish(Some(0)).is_ok());
        assert!(matches!(
            dialog.finish(Some(EXIT_INCOMPLETE)),
            Err(ProtoSshError::FileIncomplete(_))
        ));
    }

    #[test]
    fn a_missing_password_is_asked_for() {
        let mut dialog = Dialog::new(false);
        let ask = dialog.ask.clone();
        let asked = dialog.message(ask.as_bytes());
        assert!(matches!(asked, Err(ProtoSshError::SudoPasswordNeeded)));
    }

    #[test]
    fn failures_show_the_servers_reason_without_the_mark() {
        let mut dialog = Dialog::new(true);
        let ask = dialog.ask.clone();
        dialog.message(ask.as_bytes()).unwrap();
        dialog
            .message(b"oper is not in the sudoers file.\n")
            .unwrap();
        let Err(ProtoSshError::Sudo(text)) = dialog.finish(Some(1)) else {
            panic!("no sudo error");
        };
        assert_eq!(text, "oper is not in the sudoers file.");
        // Success without our script having started is none.
        assert!(dialog.finish(Some(0)).is_err());
        let silent = Dialog::new(true).finish(None);
        assert!(matches!(silent, Err(ProtoSshError::Disconnected)));
    }

    /// The script itself, run by the local shell without `sudo`.
    #[cfg(unix)]
    #[test]
    fn the_script_writes_in_place_or_not_at_all() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let dir = std::env::temp_dir().join(format!("rustremote-sudo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("it's a.conf");
        std::fs::write(&file, "a much longer old text\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        let real = std::fs::canonicalize(&file).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let run_on = |path: &std::path::Path, size: &str, text: &[u8]| {
            let mut child = Command::new("sh")
                .args(["-c", SCRIPT, "sh"])
                .arg(path)
                .args([size, "GO"])
                .arg(&real)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(text).unwrap();
            let done = child.wait_with_output().unwrap();
            assert_eq!(done.stdout, b"GO");
            done.status.code()
        };
        let run = |size: &str, text: &[u8]| run_on(&file, size, text);
        // Cut off on the way: the old content stays.
        assert_eq!(run("8", b"new"), Some(92));
        let old = std::fs::read(&file).unwrap();
        assert_eq!(old, b"a much longer old text\n");
        assert_eq!(run("4", b"new\n"), Some(0));
        assert_eq!(std::fs::read(&file).unwrap(), b"new\n");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        // A link that led there from the start is fine.
        assert_eq!(run_on(&link, "5", b"link\n"), Some(0));
        assert_eq!(std::fs::read(&file).unwrap(), b"link\n");
        // Someone puts a link to another file in its place.
        let other = dir.join("shadow");
        std::fs::write(&other, "secret").unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert_eq!(run("4", b"new\n"), Some(95));
        assert_eq!(std::fs::read(&other).unwrap(), b"secret");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(run("4", b"new\n"), Some(93));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn long_lists_of_paths_become_several_commands() {
        let long = format!("/{}", "x".repeat(20_000));
        let paths = [long.as_str(); 5];
        let sizes: Vec<_> = groups(&paths).iter().map(|group| group.len()).collect();
        assert_eq!(sizes, [2, 2, 1]);
        assert_eq!(groups(&["/a"]).len(), 1);
        assert!(!ACCESS_SCRIPT.contains('\''));
    }

    /// The script itself, run by the local shell without `sudo`.
    #[cfg(unix)]
    #[test]
    fn the_access_script_changes_a_folder_with_its_content() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let temp = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let dir = temp.join(format!("rustremote-access-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let top = dir.join("it's a folder");
        std::fs::create_dir_all(top.join("sub")).unwrap();
        std::fs::write(top.join("sub/plain"), "").unwrap();
        std::fs::write(top.join("run"), "").unwrap();
        std::fs::write(dir.join("outside"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("outside"), top.join("link")).unwrap();
        let set = |path: &std::path::Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let mode = |path: &str| {
            let meta = std::fs::metadata(dir.join(path)).unwrap();
            meta.permissions().mode() & 0o7777
        };
        set(&top.join("sub/plain"), 0o600);
        set(&top.join("run"), 0o700);
        set(&dir.join("outside"), 0o600);
        let run = |mode: &str, all: &str, path: &std::path::Path| {
            Command::new("sh")
                .args(["-c", ACCESS_SCRIPT, "sh", "GO", "", mode, all])
                .arg(path)
                .output()
                .unwrap()
        };
        let done = run("u+rwX,g+rX,g-w,o+rX,o-w", "1", &top);
        assert_eq!(
            (done.stdout.as_slice(), done.status.code()),
            (&b"GO"[..], Some(0))
        );
        assert_eq!(mode("it's a folder/sub"), 0o755);
        assert_eq!(mode("it's a folder/sub/plain"), 0o644);
        assert_eq!(mode("it's a folder/run"), 0o755);
        assert_eq!(mode("outside"), 0o600);
        let missing = run("u+r", "0", &dir.join("nothing"));
        assert_eq!(missing.status.code(), Some(96));
        // Someone puts a link in the place of the chosen file or folder.
        let link = top.join("link");
        for all in ["0", "1"] {
            assert_eq!(run("u+x", all, &link).status.code(), Some(96));
        }
        assert_eq!(mode("outside"), 0o600);
        std::os::unix::fs::symlink(&top, dir.join("folder link")).unwrap();
        for all in ["0", "1"] {
            let done = run("o+w", all, &dir.join("folder link"));
            assert_eq!(done.status.code(), Some(96));
            assert!(String::from_utf8_lossy(&done.stderr).contains("another file"));
        }
        assert_eq!(mode("it's a folder"), 0o755);
        // One file, and the folder alone.
        assert_eq!(
            run("u+x", "1", &top.join("sub/plain")).status.code(),
            Some(0)
        );
        assert_eq!(mode("it's a folder/sub/plain"), 0o744);
        assert_eq!(run("o-x", "0", &top).status.code(), Some(0));
        assert_eq!(mode("it's a folder"), 0o754);
        assert_eq!(mode("it's a folder/sub"), 0o755);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
