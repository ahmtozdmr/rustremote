//! Command vault: saved terminal commands and the groups they belong to.

use rustremote_core::command::CommandError;
use rustremote_core::command_file::MAX_COMMANDS;
use rustremote_core::{CommandFile, CommandGroup, CommandLibrary, SavedCommand};
use rustremote_storage::Vault;
use tauri::State;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Largest command file read into memory.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// All commands and groups. Snippets of older versions are moved here first.
#[tauri::command]
pub async fn command_list(state: State<'_, AppState>) -> AppResult<CommandLibrary> {
    with_vault(state.vault_slot(), |vault| {
        let moved = vault.move_old_snippets()?;
        if moved > 0 {
            tracing::info!(moved, "snippets moved into the command vault");
        }
        Ok(vault.command_library()?)
    })
    .await
}

/// Insert or update commands, all or nothing; returns the refreshed library.
#[tauri::command]
pub async fn command_save(
    commands: Vec<SavedCommand>,
    state: State<'_, AppState>,
) -> AppResult<CommandLibrary> {
    with_vault(state.vault_slot(), move |vault| save(vault, commands)).await
}

fn save(vault: &mut Vault, commands: Vec<SavedCommand>) -> AppResult<CommandLibrary> {
    if commands.len() > MAX_COMMANDS {
        return Err(AppError::Invalid("too many commands".into()));
    }
    let checked = commands
        .into_iter()
        .map(SavedCommand::checked)
        .collect::<Result<Vec<_>, _>>()?;
    vault.update_commands(&checked, &[])?;
    Ok(vault.command_library()?)
}

/// Delete commands; returns the refreshed library.
#[tauri::command]
pub async fn command_delete(
    ids: Vec<Uuid>,
    state: State<'_, AppState>,
) -> AppResult<CommandLibrary> {
    with_vault(state.vault_slot(), move |vault| {
        vault.update_commands(&[], &ids)?;
        Ok(vault.command_library()?)
    })
    .await
}

/// Set the words that put a group first for matching hosts (none = built-in ones).
#[tauri::command]
pub async fn command_group_save(
    group: CommandGroup,
    state: State<'_, AppState>,
) -> AppResult<CommandLibrary> {
    with_vault(state.vault_slot(), move |vault| {
        vault.save_command_group(group.checked()?)?;
        Ok(vault.command_library()?)
    })
    .await
}

/// Write the commands of a group to a file, as plain text; returns how many.
#[tauri::command]
pub async fn command_file_save(
    path: String,
    group: String,
    state: State<'_, AppState>,
) -> AppResult<usize> {
    with_vault(state.vault_slot(), move |vault| {
        let library = vault.command_library()?;
        let file = CommandFile::of_group(&library, &group)
            .ok_or_else(|| AppError::Invalid("the group has no commands".into()))?;
        let json =
            serde_json::to_string_pretty(&file).map_err(|err| AppError::Io(err.to_string()))?;
        std::fs::write(&path, json).map_err(|err| AppError::Io(err.to_string()))?;
        Ok(library.commands.iter().filter(|c| c.group == group).count())
    })
    .await
}

/// Read and check a command file. Nothing is stored: the UI shows the commands first.
#[tauri::command]
pub async fn command_file_read(path: String) -> AppResult<CommandLibrary> {
    tokio::task::spawn_blocking(move || {
        let io = |err: std::io::Error| AppError::Io(err.to_string());
        if std::fs::metadata(&path).map_err(io)?.len() > MAX_FILE_BYTES {
            return Err(CommandError::TooLong.into());
        }
        parse_file(&std::fs::read(&path).map_err(io)?)
    })
    .await?
}

fn parse_file(bytes: &[u8]) -> AppResult<CommandLibrary> {
    // Editors on Windows may put a byte order mark in front.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let file: CommandFile =
        serde_json::from_slice(bytes).map_err(|_| CommandError::NotACommandFile)?;
    Ok(file.into_library()?)
}

/// Add the command vault of a backup. What exists here is kept; returns how
/// many commands were left out because they cannot be stored.
pub fn restore(vault: &mut Vault, saved: &CommandLibrary) -> AppResult<usize> {
    let known = vault.command_library()?;
    let usable: Vec<SavedCommand> = saved
        .commands
        .iter()
        .filter_map(|c| c.clone().from_backup().ok())
        .collect();
    let new: Vec<SavedCommand> = usable
        .iter()
        .filter(|c| {
            !known.commands.iter().any(|k| {
                k.id == c.id || (k.group == c.group && k.name == c.name && k.command == c.command)
            })
        })
        .cloned()
        .collect();
    vault.update_commands(&new, &[])?;
    for group in &saved.groups {
        let Ok(group) = group.clone().checked() else {
            continue;
        };
        if !known.groups.iter().any(|k| k.name == group.name) {
            vault.save_command_group(group)?;
        }
    }
    Ok(saved.commands.len() - usable.len())
}

#[cfg(test)]
mod tests {
    use rustremote_core::command::CommandError;
    use rustremote_core::{CommandGroup, CommandLibrary, SavedCommand};
    use rustremote_crypto::KdfParams;
    use rustremote_storage::Vault;
    use uuid::Uuid;

    use super::{parse_file, restore, save, AppError};

    fn command(name: &str, text: &str) -> SavedCommand {
        SavedCommand {
            id: Uuid::new_v4(),
            name: name.into(),
            command: text.into(),
            description: None,
            group: "Docker".into(),
            risky: false,
        }
    }

    fn vault() -> Vault {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_passwordless_with_params(KdfParams::with_costs(1024, 1, 1, [6; 16]))
            .unwrap();
        vault
    }

    #[test]
    fn one_bad_command_stores_none() {
        let mut vault = vault();
        let refused = save(&mut vault, vec![command("ok", "ls"), command("", "ls")]);
        assert!(matches!(
            refused,
            Err(AppError::Command(CommandError::Empty))
        ));
        assert!(vault.command_library().unwrap().commands.is_empty());
    }

    #[test]
    fn only_command_files_are_read() {
        let text = r#"{"format":"rustremote-commands","version":1,
            "groups":[{"name":"A","commands":[{"name":"x","command":"ls"}]}]}"#;
        assert_eq!(parse_file(text.as_bytes()).unwrap().commands.len(), 1);
        let marked = format!("\u{feff}{text}");
        assert_eq!(parse_file(marked.as_bytes()).unwrap().commands.len(), 1);
        for other in ["", "ls -l", "{}", "[1]", r#"{"format":1}"#] {
            let error = parse_file(other.as_bytes()).unwrap_err();
            assert!(matches!(
                error,
                AppError::Command(CommandError::NotACommandFile)
            ));
        }
    }

    #[test]
    fn restore_keeps_what_exists() {
        let mut vault = vault();
        let mine = command("Logs", "docker logs x");
        save(&mut vault, vec![mine.clone()]).unwrap();
        let mut theirs = mine.clone();
        theirs.command = "older text".into();
        let group = CommandGroup {
            name: "Docker".into(),
            words: vec!["lc".into()],
        };
        let saved = CommandLibrary {
            commands: vec![
                theirs,
                command("Logs", "docker logs x"),
                command("Ps", "docker ps"),
                command("Empty", "\u{8}"),
            ],
            groups: vec![group.clone()],
        };
        // The last one shows nothing and is left out.
        assert_eq!(restore(&mut vault, &saved).unwrap(), 1);
        let now = vault.command_library().unwrap();
        assert_eq!(now.commands.len(), 2);
        assert_eq!(now.commands[0], mine);
        assert_eq!(now.groups, [group]);
        restore(&mut vault, &saved).unwrap();
        assert_eq!(vault.command_library().unwrap().commands.len(), 2);
    }
}
