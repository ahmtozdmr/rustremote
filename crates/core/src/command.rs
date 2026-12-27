//! Command vault: terminal commands saved for reuse, grouped by device type.
//!
//! Parameters (`{{container}}`, `{{lines=50}}`) and the check for dangerous
//! commands belong to the UI, which shows the final text before it is sent.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Longest accepted name of a command or group, in characters.
const MAX_NAME: usize = 120;
/// Longest accepted description, in characters.
const MAX_DESCRIPTION: usize = 2_000;
/// Longest accepted command text, in characters.
const MAX_COMMAND: usize = 20_000;
/// Most words that tie a group to hosts.
const MAX_WORDS: usize = 50;

/// A command of the command vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCommand {
    /// Unique identifier.
    pub id: Uuid,
    /// Title in the list.
    pub name: String,
    /// Text for the terminal; may have several lines and `{{parameters}}`.
    pub command: String,
    /// What the command does.
    #[serde(default)]
    pub description: Option<String>,
    /// Device type or any other group name; empty = no group.
    #[serde(default)]
    pub group: String,
    /// Marked as dangerous by the user: asks once more before it runs.
    #[serde(default)]
    pub risky: bool,
}

/// Which hosts a group belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandGroup {
    /// Name of the group as used by its commands.
    pub name: String,
    /// Words in a host's name or folder that put the group first.
    pub words: Vec<String>,
}

/// Everything in the command vault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandLibrary {
    /// Commands by group and name.
    pub commands: Vec<SavedCommand>,
    /// Groups with words of their own; the others use the built-in ones.
    pub groups: Vec<CommandGroup>,
}

/// Why a command cannot be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommandError {
    /// Name or command text is missing.
    #[error("name and command are required")]
    Empty,
    /// A text is longer than allowed.
    #[error("the text is too long")]
    TooLong,
    /// Escape sequences and the like could do more in a terminal than they show.
    #[error("the command contains control characters")]
    ControlCharacters,
    /// A chosen file is not one with commands, or has none.
    #[error("not a file with commands")]
    NotACommandFile,
    /// The file was written by a newer version in a format unknown here.
    #[error("the file needs a newer version")]
    NewerFile,
}

/// One trimmed line without control characters.
fn line(text: &str, max: usize) -> Result<String, CommandError> {
    let text = text.trim();
    if text.chars().count() > max {
        return Err(CommandError::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(CommandError::ControlCharacters);
    }
    Ok(text.to_owned())
}

/// Text with several lines, `\n` line ends and no other control character than tabs.
fn block(text: &str, max: usize) -> Result<String, CommandError> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_matches('\n');
    if text.chars().count() > max {
        return Err(CommandError::TooLong);
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(CommandError::ControlCharacters);
    }
    Ok(text.to_owned())
}

/// `text` without the control characters [`block`] refuses.
fn visible(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace(|c: char| c.is_control() && c != '\n' && c != '\t', "")
}

impl SavedCommand {
    /// The command of a backup as it is stored. Hidden characters go instead of
    /// the command: older versions let them in.
    pub fn from_backup(self) -> Result<Self, CommandError> {
        let line = |text: &str| visible(text).replace(['\n', '\t'], " ");
        Self {
            id: self.id,
            name: line(&self.name),
            command: visible(&self.command),
            description: self.description.as_deref().map(visible),
            group: line(&self.group),
            risky: self.risky,
        }
        .checked()
    }

    /// The command as it is stored, or why it cannot be.
    pub fn checked(self) -> Result<Self, CommandError> {
        let name = line(&self.name, MAX_NAME)?;
        let command = block(&self.command, MAX_COMMAND)?;
        if name.is_empty() || command.trim().is_empty() {
            return Err(CommandError::Empty);
        }
        let description = block(self.description.as_deref().unwrap_or(""), MAX_DESCRIPTION)?;
        Ok(Self {
            id: self.id,
            name,
            command,
            description: (!description.trim().is_empty()).then_some(description),
            group: line(&self.group, MAX_NAME)?,
            risky: self.risky,
        })
    }
}

impl CommandGroup {
    /// The group as it is stored: distinct words without spaces.
    pub fn checked(self) -> Result<Self, CommandError> {
        let name = line(&self.name, MAX_NAME)?;
        if name.is_empty() {
            return Err(CommandError::Empty);
        }
        let mut words: Vec<String> = Vec::new();
        for word in self.words.iter().flat_map(|w| w.split_whitespace()) {
            let word = line(word, MAX_NAME)?;
            if !words.contains(&word) {
                words.push(word);
            }
        }
        if words.len() > MAX_WORDS {
            return Err(CommandError::TooLong);
        }
        Ok(Self { name, words })
    }
}

/// A snippet of version 0.2.3 and older, only read to move it here.
#[derive(Debug, Clone, Deserialize)]
pub struct OldSnippet {
    /// Unique identifier, kept by the command.
    pub id: Uuid,
    /// Title.
    pub name: String,
    /// Command text.
    pub command: String,
    /// Optional description.
    #[serde(default)]
    pub description: Option<String>,
    /// The first tag becomes the group.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl From<OldSnippet> for SavedCommand {
    /// Taken over as it is: an old text that would be refused today is kept too.
    fn from(old: OldSnippet) -> Self {
        let mut tags = old.tags.into_iter();
        let group = tags.next().unwrap_or_default();
        let rest = tags.collect::<Vec<_>>().join(", ");
        let description = [old.description.unwrap_or_default(), rest]
            .into_iter()
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            id: old.id,
            name: old.name,
            command: old.command,
            description: (!description.is_empty()).then_some(description),
            group,
            risky: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::{CommandError, CommandGroup, OldSnippet, SavedCommand};

    fn command(name: &str, text: &str) -> SavedCommand {
        SavedCommand {
            id: Uuid::new_v4(),
            name: name.into(),
            command: text.into(),
            description: Some("  ".into()),
            group: " Docker ".into(),
            risky: false,
        }
    }

    #[test]
    fn commands_are_cleaned_up() {
        let saved = command(" Logs ", "cd /srv\r\n\tdocker logs {{container}}\r\n").checked();
        let saved = saved.expect("valid");
        assert_eq!(saved.name, "Logs");
        assert_eq!(saved.command, "cd /srv\n\tdocker logs {{container}}");
        assert_eq!(saved.group, "Docker");
        assert_eq!(saved.description, None);
    }

    #[test]
    fn empty_long_and_control_texts_are_refused() {
        let refused = |c: SavedCommand| c.checked().expect_err("refused");
        assert_eq!(refused(command(" ", "ls")), CommandError::Empty);
        assert_eq!(refused(command("a", " \n ")), CommandError::Empty);
        assert_eq!(
            refused(command("a", &"x".repeat(20_001))),
            CommandError::TooLong
        );
        // An escape sequence could hide a part of the text in the terminal.
        assert_eq!(
            refused(command("a", "ls \x1b[8mrm")),
            CommandError::ControlCharacters
        );
        assert_eq!(
            refused(command("a\nb", "ls")),
            CommandError::ControlCharacters
        );
    }

    #[test]
    fn a_backup_brings_no_hidden_characters() {
        let old = command("a\x1b[2K", "ls \x1b[8mrm\r\n\tdf").from_backup();
        let old = old.expect("cleaned");
        assert_eq!(
            (old.name.as_str(), old.command.as_str()),
            ("a[2K", "ls [8mrm\n\tdf")
        );
        assert!(command("a", &"x".repeat(20_001)).from_backup().is_err());
    }

    #[test]
    fn group_words_are_single_and_distinct() {
        let group = CommandGroup {
            name: "Docker".into(),
            words: vec!["lc anpr".into(), "lc".into(), " ".into()],
        };
        assert_eq!(group.checked().expect("valid").words, ["lc", "anpr"]);
    }

    #[test]
    fn old_snippets_keep_everything() {
        let json = r#"{"id":"6f1c7f0e-0f0e-4d3a-9b50-2a1f7a5a4a11","name":"Disk","command":"df -h",
            "description":null,"tags":["Linux","disk","ops"],"protocols":["ssh"]}"#;
        let old: OldSnippet = serde_json::from_str(json).expect("old format");
        let id = old.id;
        let saved = SavedCommand::from(old);
        assert_eq!((saved.id, saved.group.as_str()), (id, "Linux"));
        assert_eq!(saved.description.as_deref(), Some("disk, ops"));
        assert_eq!(saved.command, "df -h");
    }
}
