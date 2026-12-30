//! Error types returned by `rustremote-core` operations.

use thiserror::Error;

use crate::NodeId;

/// Errors produced by pure domain operations such as tree manipulation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CoreError {
    /// The referenced node does not exist in the tree.
    #[error("node not found: {0}")]
    NodeNotFound(NodeId),

    /// A folder was expected, but the node is a connection.
    #[error("node {0} is not a folder")]
    NotAFolder(NodeId),

    /// A connection was expected, but the node is a folder.
    #[error("node {0} is not a connection")]
    NotAConnection(NodeId),

    /// Moving a node under itself or one of its descendants would create a cycle.
    #[error("moving node {node} under {target} would create a cycle")]
    CycleDetected {
        /// The node being moved.
        node: NodeId,
        /// The invalid destination folder.
        target: NodeId,
    },

    /// Tree invariants failed validation when rebuilding from persisted data.
    #[error("corrupt tree: {0}")]
    CorruptTree(String),

    /// A smart folder needs a name and a rule of limited length.
    #[error("a smart folder needs a name and a rule")]
    InvalidSmartFolder,

    /// A workspace needs a name of limited length and at least one tab.
    #[error("a workspace needs a name and at least one saved host")]
    InvalidWorkspace,

    /// A rule for configurations needs a name and a line to look for.
    #[error("a rule needs a name and at least one line")]
    InvalidAuditRule,

    /// The jump server of a host is not saved any more.
    #[error("the jump server of this host does not exist any more")]
    JumpMissing,

    /// The jump server is not an SSH host.
    #[error("the jump server '{0}' is not an SSH host")]
    JumpNotSsh(String),

    /// Jump servers that need each other, or too many of them.
    #[error("the jump servers lead in a circle at '{0}'")]
    JumpLoop(String),
}

/// Convenience result alias for `rustremote-core`.
pub type Result<T> = std::result::Result<T, CoreError>;
