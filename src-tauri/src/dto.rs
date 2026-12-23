//! Flat data transfer objects exchanged with the React UI.

use rustremote_core::{ConnectionTree, NodeKind, Protocol};
use serde::Serialize;

/// A tree node flattened for the UI (children are referenced by id).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNodeDto {
    /// Node identifier.
    pub id: String,
    /// Parent folder identifier.
    pub parent: Option<String>,
    /// Display name.
    pub name: String,
    /// `true` for folders.
    pub is_folder: bool,
    /// Ordered child identifiers (folders only).
    pub children: Vec<String>,
    /// Host for connections.
    pub host: Option<String>,
    /// Effective port for connections.
    pub port: Option<u16>,
    /// Effective (inherited) protocol.
    pub protocol: Protocol,
    /// Effective username.
    pub username: Option<String>,
    /// Whether a credential reference is attached (inherited or own).
    pub has_credential: bool,
    /// Whether the SFTP badge should be shown.
    pub sftp_badge: bool,
    /// Folder is expanded in the tree view (always `false` for connections).
    pub expanded: bool,
    /// Explicit icon name (`None` = protocol default).
    pub icon: Option<String>,
    /// Effective tab panel name.
    pub panel: Option<String>,
    /// Shown in the Favorites section.
    pub is_favorite: bool,
}

/// Whole tree snapshot.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeDto {
    /// Root-level node ids in display order.
    pub roots: Vec<String>,
    /// All nodes.
    pub nodes: Vec<TreeNodeDto>,
}

impl TreeDto {
    /// Build a UI snapshot from a domain tree.
    pub fn from_tree(tree: &ConnectionTree) -> Self {
        let nodes = tree
            .nodes()
            .map(|node| {
                let resolved = tree.resolve_settings(node.id).unwrap_or_default();
                let (children, host, port, is_folder) = match &node.kind {
                    NodeKind::Folder(folder) => (
                        folder.children.iter().map(ToString::to_string).collect(),
                        None,
                        None,
                        true,
                    ),
                    NodeKind::Connection(conn) => (
                        Vec::new(),
                        Some(conn.host.clone()),
                        Some(conn.effective_port(resolved.protocol)),
                        false,
                    ),
                };
                TreeNodeDto {
                    id: node.id.to_string(),
                    parent: node.parent.map(|p| p.to_string()),
                    name: node.name.clone(),
                    is_folder,
                    children,
                    host,
                    port,
                    protocol: resolved.protocol,
                    username: resolved.username.clone(),
                    has_credential: resolved.credential.is_some(),
                    sftp_badge: !is_folder && tree.shows_sftp_badge(node.id).unwrap_or(false),
                    expanded: matches!(&node.kind, NodeKind::Folder(folder) if folder.expanded),
                    icon: node.icon.clone(),
                    panel: resolved
                        .panel
                        .as_deref()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned),
                    is_favorite: node.is_favorite,
                }
            })
            .collect();
        Self {
            roots: tree.roots().iter().map(ToString::to_string).collect(),
            nodes,
        }
    }
}

/// One question of an SSH server during the login.
#[derive(Debug, Clone, Serialize)]
pub struct LoginPromptDto {
    /// What the server asks.
    pub text: String,
    /// The answer must not be shown while it is typed.
    pub hidden: bool,
}

/// Terminal output event streamed to the UI over a Tauri channel.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TerminalEventDto {
    /// Output bytes.
    Data {
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// Remote process exited.
    Exit {
        /// Exit status.
        code: u32,
    },
    /// Channel closed.
    Closed,
    /// Whether this SSH tab can offer SFTP (sent once, after connecting).
    SftpSupport {
        /// The server answered the SFTP probe, or the user forced it on.
        supported: bool,
    },
    /// How the SSH server names itself; sent once, before the first output.
    ServerId {
        /// Identification line, printable ASCII only.
        id: String,
    },
    /// The SSH server asks something during the login; `terminal_answer` replies.
    LoginQuestion {
        /// Identifies the question.
        id: String,
        /// Title given by the server, may be empty.
        title: String,
        /// Explanation given by the server, may be empty.
        text: String,
        /// What to ask for, in this order.
        prompts: Vec<LoginPromptDto>,
    },
    /// The server only offers outdated encryption (sent before any output).
    WeakCrypto {
        /// SSH names of the outdated algorithms in use.
        algorithms: Vec<String>,
    },
    /// Session logging is on from the start (default for new tabs, or the
    /// tab's own choice after a reconnect).
    LogStarted {
        /// The log file.
        path: String,
    },
    /// The session log could not be created or written; logging stopped,
    /// the session goes on.
    LogError {
        /// OS error text (no session data).
        error: String,
    },
}
