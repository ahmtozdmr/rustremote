//! Smart folders: saved rules that list the matching hosts.
//!
//! Only the rule is stored. The UI finds the hosts, so the list is always up to
//! date and the hosts stay where they are in the tree.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, Result};

const MAX_NAME_CHARS: usize = 80;
const MAX_QUERY_CHARS: usize = 500;

/// A named rule such as `ssh + proxmox + 10.20.*`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartFolder {
    /// Unique identifier.
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// The rule as the user wrote it.
    pub query: String,
}

impl SmartFolder {
    /// The folder with surrounding spaces removed.
    pub fn checked(self) -> Result<Self> {
        let (name, query) = (self.name.trim(), self.query.trim());
        let fits = |text: &str, max: usize| !text.is_empty() && text.chars().count() <= max;
        if !fits(name, MAX_NAME_CHARS) || !fits(query, MAX_QUERY_CHARS) {
            return Err(CoreError::InvalidSmartFolder);
        }
        Ok(Self {
            id: self.id,
            name: name.to_owned(),
            query: query.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_and_a_rule_are_needed() {
        let folder = |name: &str, query: &str| SmartFolder {
            id: Uuid::nil(),
            name: name.into(),
            query: query.into(),
        };
        assert_eq!(
            folder(" Ceph ", " #ceph ").checked().unwrap(),
            folder("Ceph", "#ceph")
        );
        for bad in [
            folder(" ", "a"),
            folder("a", " "),
            folder(&"a".repeat(81), "a"),
        ] {
            assert!(bad.checked().is_err());
        }
    }
}
