//! The folder the terminal of a connection is in, on Linux servers.
//!
//! Read from `/proc` over SFTP alone: no command is run, so nothing can happen on
//! a switch or another device, which has no such files. The process that serves
//! SFTP and the shell of the terminal are children of the same `sshd` process.

use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::sftp::SftpClient;

/// It is asked while the person waits for the file list.
const LIMIT: Duration = Duration::from_secs(3);
/// Processes between `sshd` and the one that serves SFTP: a shell may start it.
const MAX_STEPS: usize = 3;
const MAX_PROC_FILE: u64 = 64 * 1024;

/// The fields of `/proc/<pid>/stat` that are needed here.
#[derive(Debug, PartialEq, Eq)]
struct Process {
    pid: u32,
    name: String,
    parent: u32,
    /// 0 without a terminal.
    terminal: i64,
    /// Process group in the foreground of its terminal.
    foreground: i64,
}

fn parse_stat(text: &str) -> Option<Process> {
    // The name is in brackets and may hold brackets and spaces itself.
    let (pid, rest) = text.split_once(" (")?;
    let (name, rest) = rest.rsplit_once(") ")?;
    let mut fields = rest.split_ascii_whitespace();
    let parent = fields.nth(1)?.parse().ok()?;
    let terminal = fields.nth(2)?.parse().ok()?;
    let foreground = fields.next()?.parse().ok()?;
    Some(Process {
        pid: pid.trim().parse().ok()?,
        name: name.to_owned(),
        parent,
        terminal,
        foreground,
    })
}

/// `sshd`, `sshd-session` or `dropbear`.
fn serves_ssh(name: &str) -> bool {
    name.starts_with("sshd") || name.starts_with("dropbear")
}

impl SftpClient {
    async fn proc_file(&self, path: &str) -> Option<String> {
        let mut file = self.session.open(path).await.ok()?;
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_PROC_FILE)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn process(&self, pid: &str) -> Option<Process> {
        parse_stat(&self.proc_file(&format!("/proc/{pid}/stat")).await?)
    }

    async fn folder_of(&self, pid: i64) -> Option<String> {
        let dir = self
            .session
            .canonicalize(format!("/proc/{pid}/cwd"))
            .await
            .ok()?
            .to_string();
        // Unresolved, or deleted in the meantime.
        if dir.starts_with("/proc/") {
            return None;
        }
        self.stat(&dir).await.ok()?.is_dir.then_some(dir)
    }

    async fn find_terminal_dir(&self) -> Option<String> {
        let mut own = self.process("self").await?;
        let mut server = None;
        for _ in 0..MAX_STEPS {
            // `internal-sftp` runs inside a process of `sshd` itself.
            let above = self.process(&own.parent.to_string()).await?;
            let found = serves_ssh(&above.name);
            if found {
                server = Some(above);
                break;
            }
            own = above;
        }
        let server = server?.pid;
        let children = self
            .proc_file(&format!("/proc/{server}/task/{server}/children"))
            .await?;
        for child in children.split_ascii_whitespace() {
            let Some(shell) = self.process(child).await else {
                continue;
            };
            if shell.pid == own.pid || shell.terminal == 0 {
                continue;
            }
            // What runs in front, such as a second shell; one of another user
            // (`sudo -i`) does not tell its folder, then it is that of the first.
            if shell.foreground > 1 && shell.foreground != i64::from(shell.pid) {
                if let Some(dir) = self.folder_of(shell.foreground).await {
                    return Some(dir);
                }
            }
            return self.folder_of(i64::from(shell.pid)).await;
        }
        None
    }

    /// The folder the terminal of this connection is in; `None` where it cannot
    /// be told, as on everything but Linux.
    pub async fn terminal_dir(&self) -> Option<String> {
        tokio::time::timeout(LIMIT, self.find_terminal_dir())
            .await
            .ok()?
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_stat, serves_ssh, Process};
    use crate::sftp::tests::{memory_client, put};

    #[test]
    fn reads_the_line_of_a_process() {
        let line = "812 (a) b (c) S 790 812 812 34816 901 4194304 1 2 3";
        assert_eq!(
            parse_stat(line),
            Some(Process {
                pid: 812,
                name: "a) b (c".into(),
                parent: 790,
                terminal: 34816,
                foreground: 901,
            })
        );
        assert_eq!(parse_stat("% Invalid input"), None);
        assert!(serves_ssh("sshd-session") && !serves_ssh("bash"));
    }

    #[tokio::test]
    async fn a_server_without_proc_has_no_answer() {
        let (client, files) = memory_client().await;
        assert_eq!(client.terminal_dir().await, None);
        put(&files, "/proc/self/stat", b"5 (sftp-server) S 4 5 5 0 -1 0");
        put(&files, "/proc/4/stat", b"4 (systemd) S 1 4 4 0 -1 0");
        assert_eq!(client.terminal_dir().await, None);
    }
}
