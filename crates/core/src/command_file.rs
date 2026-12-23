//! File with groups of the command vault, to pass them on to other people.
//!
//! The content comes from somebody else, so it is checked like typed text and
//! refused as a whole when a part of it cannot be stored.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::command::{CommandError, CommandGroup, CommandLibrary, SavedCommand};

/// Marks the file; files in use start with it, so it never changes.
const FORMAT: &str = "rustremote-commands";
/// Version written, and the newest one that can be read.
const VERSION: u32 = 1;
/// Most commands in one file.
pub const MAX_COMMANDS: usize = 2_000;

/// The file as it is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandFile {
    format: String,
    version: u32,
    #[serde(default)]
    groups: Vec<FileGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileGroup {
    name: String,
    /// Empty = the words follow from the name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    words: Vec<String>,
    commands: Vec<FileCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileCommand {
    name: String,
    command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    risky: bool,
}

/// Characters that do not show or turn the direction of the text: what is read
/// before the import would not be what runs.
fn misleading(text: &str) -> bool {
    text.contains(|c: char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
}

impl CommandFile {
    /// The commands of `group`; `None` when it has none.
    pub fn of_group(library: &CommandLibrary, group: &str) -> Option<Self> {
        let commands: Vec<FileCommand> = library
            .commands
            .iter()
            .filter(|c| c.group == group)
            .map(|c| FileCommand {
                name: c.name.clone(),
                command: c.command.clone(),
                description: c.description.clone(),
                risky: c.risky,
            })
            .collect();
        let words = library.groups.iter().find(|g| g.name == group);
        (!commands.is_empty()).then(|| Self {
            format: FORMAT.into(),
            version: VERSION,
            groups: vec![FileGroup {
                name: group.to_owned(),
                words: words.map(|g| g.words.clone()).unwrap_or_default(),
                commands,
            }],
        })
    }

    /// Checked commands under new ids, and the groups with words of their own.
    pub fn into_library(self) -> Result<CommandLibrary, CommandError> {
        if self.format != FORMAT {
            return Err(CommandError::NotACommandFile);
        }
        if self.version > VERSION {
            return Err(CommandError::NewerFile);
        }
        if self.groups.iter().map(|g| g.commands.len()).sum::<usize>() > MAX_COMMANDS {
            return Err(CommandError::TooLong);
        }
        let mut library = CommandLibrary::default();
        for group in self.groups {
            let commands = group.commands;
            let group = CommandGroup {
                name: group.name,
                words: group.words,
            }
            .checked()?;
            if misleading(&group.name) || group.words.iter().any(|w| misleading(w)) {
                return Err(CommandError::ControlCharacters);
            }
            for command in commands {
                let texts = [
                    Some(&command.name),
                    Some(&command.command),
                    command.description.as_ref(),
                ];
                if texts
                    .into_iter()
                    .flatten()
                    .any(|text: &String| misleading(text))
                {
                    return Err(CommandError::ControlCharacters);
                }
                let saved = SavedCommand {
                    id: Uuid::new_v4(),
                    name: command.name,
                    command: command.command,
                    description: command.description,
                    group: group.name.clone(),
                    risky: command.risky,
                };
                library.commands.push(saved.checked()?);
            }
            if !group.words.is_empty() {
                library.groups.push(group);
            }
        }
        if library.commands.is_empty() {
            return Err(CommandError::NotACommandFile);
        }
        Ok(library)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> CommandLibrary {
        let command = |group: &str, name: &str, text: &str, risky: bool| SavedCommand {
            id: Uuid::new_v4(),
            name: name.into(),
            command: text.into(),
            description: risky.then(|| "Asks\ntwice".into()),
            group: group.into(),
            risky,
        };
        CommandLibrary {
            commands: vec![
                command("Saha", "Sürüm", "show version", false),
                command("Saha", "Temizle", "clear {{port}}\nshow log", true),
                command("Docker", "Ps", "docker ps", false),
            ],
            groups: vec![CommandGroup {
                name: "Saha".into(),
                words: vec!["lc".into(), "anpr".into()],
            }],
        }
    }

    fn read(json: &str) -> Result<CommandLibrary, CommandError> {
        let file: CommandFile = serde_json::from_str(json).expect("shape");
        file.into_library()
    }

    #[test]
    fn a_group_comes_back_as_it_was_with_new_ids() {
        let library = library();
        let file = CommandFile::of_group(&library, "Saha").expect("has commands");
        let json = serde_json::to_string_pretty(&file).expect("json");
        assert!(!json.contains("docker"));
        let back = read(&json).expect("valid");
        assert_eq!(back.groups, library.groups);
        assert_eq!(back.commands.len(), 2);
        for (a, b) in back.commands.iter().zip(&library.commands) {
            assert_ne!(a.id, b.id);
            let id = b.id;
            assert_eq!(SavedCommand { id, ..a.clone() }, *b);
        }
        assert_eq!(CommandFile::of_group(&library, "Yok"), None);
    }

    #[test]
    fn foreign_newer_and_misleading_files_are_refused() {
        let file = |format: &str, version: u32, command: &str| {
            let command = serde_json::to_string(command).expect("text");
            read(&format!(
                r#"{{"format":"{format}","version":{version},"groups":[{{"name":"A","commands":[{{"name":"x","command":{command}}}]}}]}}"#
            ))
        };
        let refused = |result: Result<CommandLibrary, CommandError>| result.expect_err("refused");
        assert_eq!(
            file(FORMAT, 1, "ls").map(|l| l.commands.len()),
            Ok(1),
            "words, description and risky may be missing"
        );
        assert_eq!(refused(file("x", 1, "ls")), CommandError::NotACommandFile);
        assert_eq!(refused(file(FORMAT, 2, "ls")), CommandError::NewerFile);
        assert_eq!(refused(file(FORMAT, 1, " ")), CommandError::Empty);
        for hidden in ["ls \x1b[8mrm", "ls \u{202e}mr", "l\u{200b}s"] {
            assert_eq!(
                refused(file(FORMAT, 1, hidden)),
                CommandError::ControlCharacters
            );
        }
        let empty = format!(r#"{{"format":"{FORMAT}","version":1,"groups":[]}}"#);
        assert_eq!(refused(read(&empty)), CommandError::NotACommandFile);
    }
}
