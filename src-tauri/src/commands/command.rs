//! Command vault: saved terminal commands and the groups they belong to.

use rustremote_core::{CommandGroup, CommandLibrary, SavedCommand};
use rustremote_storage::Vault;
use tauri::State;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Most commands taken in one call; far more than any ready-made set has.
const MAX_COMMANDS: usize = 2_000;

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

/// Add the command vault of a backup. What exists here is kept; returns how
/// many commands were added.
pub fn restore(vault: &mut Vault, saved: &CommandLibrary) -> AppResult<usize> {
    let known = vault.command_library()?;
    let new: Vec<SavedCommand> = saved
        .commands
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
        if !known.groups.iter().any(|k| k.name == group.name) {
            vault.save_command_group(group.clone())?;
        }
    }
    Ok(new.len())
}

#[cfg(test)]
mod tests {
    use rustremote_core::command::CommandError;
    use rustremote_core::{CommandGroup, CommandLibrary, SavedCommand};
    use rustremote_crypto::KdfParams;
    use rustremote_storage::Vault;
    use uuid::Uuid;

    use super::{restore, save, AppError};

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
            ],
            groups: vec![group.clone()],
        };
        assert_eq!(restore(&mut vault, &saved).unwrap(), 1);
        let now = vault.command_library().unwrap();
        assert_eq!(now.commands.len(), 2);
        assert_eq!(now.commands[0], mine);
        assert_eq!(now.groups, [group]);
        assert_eq!(restore(&mut vault, &saved).unwrap(), 0);
    }
}
