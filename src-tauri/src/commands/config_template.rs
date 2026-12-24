//! Templates of device configurations and the table that fills them. The UI
//! puts both together; nothing here talks to a device.

use std::io::Write as _;
use std::path::Path;

use rustremote_core::command::CommandError;
use rustremote_core::config_template::{ConfigTemplate, MAX_TEMPLATES};
use rustremote_importer::read_device_table;
use rustremote_proto_ssh::sftp::validate_file_name;
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Rows a table may have, the header included.
const MAX_ROWS: usize = 2_001;
/// Largest table file that is read.
const MAX_BYTES: u64 = 20 * 1024 * 1024;

/// All templates in alphabetical order.
#[tauri::command]
pub async fn template_list(state: State<'_, AppState>) -> AppResult<Vec<ConfigTemplate>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.config_templates()?)).await
}

/// Add a template or replace the one with its id; returns the new list.
#[tauri::command]
pub async fn template_save(
    template: ConfigTemplate,
    state: State<'_, AppState>,
) -> AppResult<Vec<ConfigTemplate>> {
    let template = template.checked()?;
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.config_templates()?;
        list.retain(|known| known.id != template.id);
        if list.len() >= MAX_TEMPLATES {
            return Err(CommandError::TooLong.into());
        }
        list.push(template);
        vault.set_config_templates(list)?;
        Ok(vault.config_templates()?)
    })
    .await
}

/// Delete a template; returns the new list.
#[tauri::command]
pub async fn template_delete(
    id: Uuid,
    state: State<'_, AppState>,
) -> AppResult<Vec<ConfigTemplate>> {
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.config_templates()?;
        list.retain(|known| known.id != id);
        vault.set_config_templates(list)?;
        Ok(vault.config_templates()?)
    })
    .await
}

/// Add the templates of a backup. What exists here is kept.
pub fn restore(vault: &Vault, saved: &[ConfigTemplate]) -> AppResult<()> {
    if saved.is_empty() {
        return Ok(());
    }
    let mut list = vault.config_templates()?;
    for template in saved {
        let Ok(mut new) = template.clone().checked() else {
            continue;
        };
        let same = |known: &ConfigTemplate| (&known.name, &known.text) == (&new.name, &new.text);
        if list.len() >= MAX_TEMPLATES || list.iter().any(same) {
            continue;
        }
        if list.iter().any(|known| known.id == new.id) {
            new.id = Uuid::new_v4();
        }
        list.push(new);
    }
    Ok(vault.set_config_templates(list)?)
}

fn io(err: std::io::Error) -> AppError {
    AppError::Io(err.to_string())
}

/// A table from an Excel or CSV file.
#[derive(Debug, Serialize)]
pub struct TableFile {
    /// All sheets; empty for CSV.
    sheets: Vec<String>,
    /// The sheet that was read.
    sheet: Option<String>,
    /// Cells; `None` = a date, an error or another value the sheet shows differently.
    rows: Vec<Vec<Option<String>>>,
    /// The file has more rows than were read.
    cut: bool,
}

/// Read the table of a file the person chose.
#[tauri::command]
pub async fn template_read_table(path: String, sheet: Option<String>) -> AppResult<TableFile> {
    tokio::task::spawn_blocking(move || {
        if std::fs::metadata(&path).map_err(io)?.len() > MAX_BYTES {
            return Err(CommandError::TooLong.into());
        }
        let table = read_device_table(&std::fs::read(&path).map_err(io)?, sheet.as_deref())?;
        let mut rows = table.cells();
        let cut = rows.len() > MAX_ROWS;
        rows.truncate(MAX_ROWS);
        Ok(TableFile {
            sheets: table.sheets,
            sheet: table.sheet,
            rows,
            cut,
        })
    })
    .await?
}

/// A finished configuration to write.
#[derive(Deserialize)]
pub struct TextFile {
    name: String,
    text: String,
}

/// Write one file per configuration into `folder`. Nothing is overwritten: a
/// name that exists gets a number. Returns the names as written.
#[tauri::command]
pub async fn template_save_files(folder: String, files: Vec<TextFile>) -> AppResult<Vec<String>> {
    tokio::task::spawn_blocking(move || {
        for file in &files {
            validate_file_name(&file.name)?;
        }
        files
            .iter()
            .map(|file| write_new(Path::new(&folder), &file.name, &file.text))
            .collect()
    })
    .await?
}

fn write_new(folder: &Path, name: &str, text: &str) -> AppResult<String> {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{name}.txt")
        } else {
            format!("{name} ({n}).txt")
        };
        let mut options = std::fs::OpenOptions::new();
        match options
            .write(true)
            .create_new(true)
            .open(folder.join(&name))
        {
            Ok(mut file) => {
                file.write_all(text.as_bytes()).map_err(io)?;
                return Ok(name);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(err) => return Err(io(err)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn files_never_replace_others_and_stay_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("rr-template-{}", Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let file = |name: &str, text: &str| TextFile {
            name: name.into(),
            text: text.into(),
        };
        let save = |files| template_save_files(folder.to_str().unwrap().into(), files);
        let names = save(vec![file("SW1", "a"), file("SW1", "b")]).await;
        assert_eq!(names.unwrap(), ["SW1.txt", "SW1 (2).txt"]);
        assert_eq!(std::fs::read(folder.join("SW1.txt")).unwrap(), b"a");
        assert!(save(vec![file("ok", "x"), file("../out", "x")])
            .await
            .is_err());
        assert!(!folder.join("ok.txt").exists(), "all or nothing");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn a_table_is_read_as_it_is() {
        let path = std::env::temp_dir().join(format!("rr-table-{}.csv", Uuid::new_v4()));
        std::fs::write(&path, "ad;ip\r\nSW1;10.0.0.1\r\n;\r\nSW2;\r\n").unwrap();
        let read = template_read_table(path.to_str().unwrap().into(), None).await;
        std::fs::remove_file(&path).unwrap();
        let rows: Vec<Vec<String>> = read
            .unwrap()
            .rows
            .into_iter()
            .map(|row| row.into_iter().map(Option::unwrap).collect())
            .collect();
        assert_eq!(rows, [["ad", "ip"], ["SW1", "10.0.0.1"], ["SW2", ""]]);
    }
}
