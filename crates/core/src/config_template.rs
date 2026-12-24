//! Templates of device configurations: a text with `{{variables}}` that the UI
//! fills from the rows of a table. Only text is made of it, nothing is sent.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::command::CommandError;

/// Longest accepted name, in characters.
const MAX_NAME: usize = 80;
/// Longest accepted template, in characters.
const MAX_TEXT: usize = 200_000;
/// Most templates that are stored.
pub const MAX_TEMPLATES: usize = 200;

/// A stored template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigTemplate {
    /// Unique identifier.
    pub id: Uuid,
    /// Name in the list.
    pub name: String,
    /// The configuration with `{{variables}}`.
    pub text: String,
}

impl ConfigTemplate {
    /// The template as it is stored: lines end with `\n`, the name is trimmed.
    pub fn checked(self) -> Result<Self, CommandError> {
        let name = self.name.trim().to_owned();
        let text = self.text.replace("\r\n", "\n").replace('\r', "\n");
        if name.is_empty() || text.trim().is_empty() {
            return Err(CommandError::Empty);
        }
        if name.chars().count() > MAX_NAME || text.chars().count() > MAX_TEXT {
            return Err(CommandError::TooLong);
        }
        let hidden = |c: char| c.is_control() && c != '\n' && c != '\t';
        if name.chars().any(char::is_control) || text.chars().any(hidden) {
            return Err(CommandError::ControlCharacters);
        }
        Ok(Self {
            id: self.id,
            name,
            text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(name: &str, text: &str) -> Result<ConfigTemplate, CommandError> {
        ConfigTemplate {
            id: Uuid::nil(),
            name: name.into(),
            text: text.into(),
        }
        .checked()
    }

    #[test]
    fn templates_are_checked_before_they_are_stored() {
        let good = checked(" Access switch ", "sysname {{ad}}\r\n vlan 10\r\n").unwrap();
        assert_eq!(good.name, "Access switch");
        assert_eq!(good.text, "sysname {{ad}}\n vlan 10\n");
        assert_eq!(checked(" ", "x"), Err(CommandError::Empty));
        assert_eq!(checked("x", " \n"), Err(CommandError::Empty));
        assert_eq!(
            checked("x", "a\u{1b}[2J"),
            Err(CommandError::ControlCharacters)
        );
        assert_eq!(checked(&"x".repeat(81), "x"), Err(CommandError::TooLong));
    }
}
