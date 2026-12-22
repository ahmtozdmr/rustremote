//! Reusable command snippets for quick execution in active terminal sessions.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::protocol::Protocol;

/// A saved command snippet or quick-action macro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    /// Unique snippet identifier.
    pub id: Uuid,
    /// Human-readable snippet title.
    pub name: String,
    /// Command text sent to the terminal.
    pub command: String,
    /// Optional description shown in the command palette or snippet library.
    pub description: Option<String>,
    /// Free-form filter tags.
    pub tags: Vec<String>,
    /// Restricted protocols (empty means applicable to all protocols).
    pub protocols: Vec<Protocol>,
}

impl Snippet {
    /// Create a new snippet with a freshly generated v4 identifier.
    pub fn new(name: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            command: command.into(),
            description: None,
            tags: Vec::new(),
            protocols: Vec::new(),
        }
    }

    /// Returns `true` when this snippet is applicable to `protocol`.
    pub fn applies_to(&self, protocol: Protocol) -> bool {
        self.protocols.is_empty() || self.protocols.contains(&protocol)
    }
}

/// In-memory collection of [`Snippet`] items.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SnippetLibrary {
    snippets: Vec<Snippet>,
}

impl SnippetLibrary {
    /// Add a snippet and return its identifier.
    pub fn add(&mut self, snippet: Snippet) -> Uuid {
        let id = snippet.id;
        self.snippets.push(snippet);
        id
    }

    /// Remove and return the snippet with `id`, if present.
    pub fn remove(&mut self, id: Uuid) -> Option<Snippet> {
        let pos = self.snippets.iter().position(|s| s.id == id)?;
        Some(self.snippets.remove(pos))
    }

    /// Look up a snippet by identifier.
    pub fn get(&self, id: Uuid) -> Option<&Snippet> {
        self.snippets.iter().find(|s| s.id == id)
    }

    /// Iterate over all snippets in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &Snippet> {
        self.snippets.iter()
    }

    /// Case-insensitive substring search across name, command, description, and tags.
    pub fn search(&self, query: &str) -> Vec<&Snippet> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.snippets.iter().collect();
        }
        let needle = trimmed.to_lowercase();
        self.snippets
            .iter()
            .filter(|s| {
                s.name.to_lowercase().contains(&needle)
                    || s.command.to_lowercase().contains(&needle)
                    || s.description
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&needle))
                    || s.tags.iter().any(|t| t.to_lowercase().contains(&needle))
            })
            .collect()
    }

    /// Return all snippets applicable to `protocol`.
    pub fn for_protocol(&self, protocol: Protocol) -> Vec<&Snippet> {
        self.snippets
            .iter()
            .filter(|s| s.applies_to(protocol))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Snippet, SnippetLibrary};
    use crate::protocol::Protocol;

    #[test]
    fn search_is_case_insensitive_and_matches_tags() {
        let mut lib = SnippetLibrary::default();
        let mut docker = Snippet::new("List Containers", "docker ps -a");
        docker.tags.push("DevOps".into());
        docker.protocols.push(Protocol::Ssh);
        let docker_id = lib.add(docker);

        let generic = Snippet::new("Uptime", "uptime");
        let generic_id = lib.add(generic);

        assert_eq!(lib.search("").len(), 2);
        assert_eq!(
            lib.search("DEVOPS")
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            vec![docker_id]
        );
        assert_eq!(
            lib.search("UPTIME")
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            vec![generic_id]
        );
    }

    #[test]
    fn for_protocol_respects_empty_as_all() {
        let mut lib = SnippetLibrary::default();
        let mut ssh_only = Snippet::new("Tail syslog", "tail -f /var/log/syslog");
        ssh_only.protocols.push(Protocol::Ssh);
        let ssh_id = lib.add(ssh_only);

        let all = Snippet::new("Whoami", "whoami");
        let all_id = lib.add(all);

        assert_eq!(
            lib.for_protocol(Protocol::Ssh)
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            vec![ssh_id, all_id]
        );
        assert_eq!(
            lib.for_protocol(Protocol::Telnet)
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            vec![all_id]
        );
    }
}
