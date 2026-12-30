//! Flat data transfer objects exchanged with the React UI.

use rustremote_core::colors::normalize_color;
use rustremote_core::management::page_url;
use rustremote_core::{ConnectionTree, NodeKind, Protocol, SerialLine};
use serde::Serialize;

use crate::commands::node::own_ref;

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
    /// A password is stored for this node itself and goes away with it.
    pub own_password: bool,
    /// Whether the SFTP badge should be shown.
    pub sftp_badge: bool,
    /// Folder is expanded in the tree view (always `false` for connections).
    pub expanded: bool,
    /// Explicit icon name (`None` = protocol default).
    pub icon: Option<String>,
    /// Effective tab panel name.
    pub panel: Option<String>,
    /// Effective colour mark (own or from a folder above).
    pub color: Option<String>,
    /// The colour (or "no colour") is set on this node, not taken from above.
    pub own_color: bool,
    /// Speed and format of the port, for serial hosts only.
    pub serial_line: Option<SerialLine>,
    /// Effective management page (SSH hosts).
    pub management: Option<String>,
    /// Address of that page.
    pub management_url: Option<String>,
    /// The management page is set on this node, not taken from above.
    pub own_management: bool,
    /// Jump server a connection goes through; `None` = directly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump: Option<String>,
    /// Effective kind of device; `None` = nobody said.
    pub device_kind: Option<String>,
    /// The kind is set on this node, not taken from above.
    pub own_device_kind: bool,
    /// Shown in the Favorites section.
    pub is_favorite: bool,
    /// Tags, those of the folders above included.
    pub tags: Vec<String>,
    /// Tags set on this node itself.
    pub own_tags: Vec<String>,
    /// Description of a connection.
    pub description: Option<String>,
    /// Host of a team that is logged in to with a shared login.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shared_login: bool,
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
                        resolved
                            .protocol
                            .on_network()
                            .then(|| conn.effective_port(resolved.protocol)),
                        false,
                    ),
                };
                TreeNodeDto {
                    shared_login: false,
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
                    own_password: own_ref(node.settings()).is_some(),
                    sftp_badge: !is_folder && tree.shows_sftp_badge(node.id).unwrap_or(false),
                    expanded: matches!(&node.kind, NodeKind::Folder(folder) if folder.expanded),
                    icon: node.icon.clone(),
                    panel: resolved
                        .panel
                        .as_deref()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned),
                    color: resolved.color.as_deref().and_then(normalize_color),
                    own_color: !node.settings().color.is_inherit(),
                    management_url: match (&node.kind, &resolved.management) {
                        (NodeKind::Connection(conn), Some(page)) => page_url(&conn.host, page),
                        _ => None,
                    },
                    serial_line: (!is_folder && resolved.protocol == Protocol::Serial)
                        .then_some(resolved.serial_line),
                    management: resolved.management.clone(),
                    own_management: !node.settings().management.is_inherit(),
                    jump: resolved
                        .jump
                        .filter(|jump| {
                            !is_folder && *jump != node.id && resolved.protocol.on_network()
                        })
                        .map(|jump| jump.to_string()),
                    device_kind: resolved.device_kind.clone(),
                    own_device_kind: !node.settings().device_kind.is_inherit(),
                    is_favorite: node.is_favorite,
                    tags: tree.effective_tags(node.id).unwrap_or_default(),
                    own_tags: node.tags.clone(),
                    description: match &node.kind {
                        NodeKind::Connection(conn) => conn
                            .description
                            .as_deref()
                            .map(str::trim)
                            .filter(|text| !text.is_empty())
                            .map(str::to_owned),
                        NodeKind::Folder(_) => None,
                    },
                }
            })
            .collect();
        Self {
            roots: tree.roots().iter().map(ToString::to_string).collect(),
            nodes,
        }
    }
}

/// What an SSH server asks during the login.
#[derive(Debug, Clone, Serialize)]
pub struct LoginQuestionDto {
    /// Identifies the question.
    pub id: String,
    /// Title given by the server, may be empty.
    pub title: String,
    /// Explanation given by the server, may be empty.
    pub text: String,
    /// What to ask for, in this order.
    pub prompts: Vec<LoginPromptDto>,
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
    /// Nothing more comes on this channel: the tab moves to another window.
    Held,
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
    LoginQuestion(LoginQuestionDto),
    /// The server only offers outdated encryption (sent before any output).
    WeakCrypto {
        /// SSH names of the outdated algorithms in use.
        algorithms: Vec<String>,
    },
    /// How the encryption keys were agreed on (sent before any output).
    #[serde(rename_all = "camelCase")]
    KeyExchange {
        /// SSH name of the method.
        algorithm: String,
        /// Also holds against a future quantum computer.
        post_quantum: bool,
    },
    /// The terminal asks for a password that is stored, or no longer does.
    PasswordPrompt {
        /// [`terminal_send_password`](crate::commands::terminal::terminal_send_password) works now.
        waiting: bool,
    },
    /// Session logging is on from the start (default for new tabs, or the
    /// tab's own choice after a reconnect).
    LogStarted {
        /// The log file.
        path: String,
    },
    /// The serial port is gone, e.g. its adapter was unplugged. `Closed` follows.
    PortLost {
        /// What the operating system says.
        error: String,
    },
    /// The session log could not be created or written; logging stopped,
    /// the session goes on.
    LogError {
        /// OS error text (no session data).
        error: String,
    },
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection, ConnectionTree, Inheritable};

    use super::*;

    #[test]
    fn a_host_shows_the_colour_of_its_folder_until_it_has_its_own() {
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Production").unwrap();
        let mut add = |name: &str| {
            tree.add_connection(Some(folder), name, Connection::default())
                .unwrap()
        };
        let (inherits, blue, plain) = (add("a"), add("b"), add("c"));
        for (id, color) in [(folder, Some("red")), (blue, Some("blue")), (plain, None)] {
            tree.get_mut(id).unwrap().settings_mut().color =
                Inheritable::Value(color.map(str::to_owned));
        }

        let dto = TreeDto::from_tree(&tree);
        let shown = |id: rustremote_core::NodeId| {
            let node = dto.nodes.iter().find(|n| n.id == id.to_string()).unwrap();
            (node.color.as_deref(), node.own_color)
        };
        assert_eq!(shown(folder), (Some("red"), true));
        assert_eq!(shown(inherits), (Some("red"), false));
        assert_eq!(shown(blue), (Some("blue"), true));
        assert_eq!(shown(plain), (None, true));
    }

    #[test]
    fn only_a_password_of_the_host_itself_is_its_own() {
        use rustremote_core::settings::CredentialRef;

        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Production").unwrap();
        let mut add = |name: &str| {
            tree.add_connection(Some(folder), name, Connection::default())
                .unwrap()
        };
        let (own, inherits) = (add("a"), add("b"));
        for id in [folder, own] {
            let cref = CredentialRef(format!(
                "{}{id}",
                crate::commands::node::OWN_CREDENTIAL_PREFIX
            ));
            tree.get_mut(id).unwrap().settings_mut().credential = Inheritable::Value(Some(cref));
        }

        let dto = TreeDto::from_tree(&tree);
        let shown = |id: rustremote_core::NodeId| {
            let node = dto.nodes.iter().find(|n| n.id == id.to_string()).unwrap();
            (node.has_credential, node.own_password)
        };
        assert_eq!(shown(own), (true, true));
        assert_eq!(shown(inherits), (true, false));
    }

    #[test]
    fn a_host_carries_its_description_unless_it_is_blank() {
        let mut tree = ConnectionTree::new();
        for (name, text) in [("a", Some(" Rack 4 ")), ("b", Some("  ")), ("c", None)] {
            let connection = Connection {
                description: text.map(str::to_owned),
                ..Connection::default()
            };
            tree.add_connection(None, name, connection).unwrap();
        }
        let dto = TreeDto::from_tree(&tree);
        let mut shown: Vec<_> = dto
            .nodes
            .iter()
            .map(|n| (n.name.as_str(), n.description.as_deref()))
            .collect();
        shown.sort_unstable();
        assert_eq!(shown, [("a", Some("Rack 4")), ("b", None), ("c", None)]);
    }
}
