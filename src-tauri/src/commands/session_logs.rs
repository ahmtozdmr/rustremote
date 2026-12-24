//! The window with the session logs: list, search, read. Only while unlocked.

use std::io;
use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::error::{AppError, AppResult};
use crate::log_search::{self, Limits, LogFile, LogPage, SearchResult};
use crate::state::{with_vault, AppState};

/// Matching lines returned by one search.
const MAX_HITS: usize = 1000;
/// Matching lines per log when several are searched.
const MAX_HITS_PER_LOG: usize = 50;
/// Lines returned at once.
const MAX_LINES: usize = 5000;

/// The session logs and where they are.
#[derive(Serialize)]
pub struct LogList {
    dir: String,
    files: Vec<LogFile>,
}

async fn folder(app: &AppHandle, state: &AppState) -> AppResult<PathBuf> {
    let logging = with_vault(state.vault_slot(), |vault| {
        if !vault.is_unlocked() {
            return Err(rustremote_storage::StorageError::Locked.into());
        }
        Ok(vault.load_app_settings()?.logging)
    })
    .await?;
    super::terminal::log_folder(app, &logging).map_err(io_error)
}

fn io_error(err: io::Error) -> AppError {
    AppError::Io(err.to_string())
}

/// Every session log in the folder of the settings, newest first.
#[tauri::command]
pub async fn session_log_list(app: AppHandle, state: State<'_, AppState>) -> AppResult<LogList> {
    let dir = folder(&app, &state).await?;
    tokio::task::spawn_blocking(move || {
        let files = log_search::list(&dir).map_err(io_error)?;
        Ok(LogList {
            dir: dir.display().to_string(),
            files,
        })
    })
    .await?
}

/// Search the logs `names` in this order. A running search is stopped.
#[tauri::command]
pub async fn session_log_search(
    names: Vec<String>,
    query: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SearchResult> {
    let stopped = state.start_log_search();
    let dir = folder(&app, &state).await?;
    let limits = Limits {
        per_file: if names.len() == 1 {
            MAX_HITS
        } else {
            MAX_HITS_PER_LOG
        },
        total: MAX_HITS,
    };
    tokio::task::spawn_blocking(move || {
        log_search::search(&dir, &names, &query, limits, &stopped).map_err(io_error)
    })
    .await?
}

/// Stop the running search, if there is one.
#[tauri::command]
pub fn session_log_search_stop(state: State<'_, AppState>) {
    let _ = state.start_log_search();
}

/// `count` lines of a log starting with line `from`, with the hits of `query`.
#[tauri::command]
pub async fn session_log_read(
    name: String,
    from: usize,
    count: usize,
    query: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<LogPage> {
    let dir = folder(&app, &state).await?;
    tokio::task::spawn_blocking(move || {
        log_search::read(&dir, &name, from, count.min(MAX_LINES), &query).map_err(io_error)
    })
    .await?
}

/// Show the folder of the session logs in the file manager.
#[tauri::command]
pub async fn session_log_open_folder(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let dir = folder(&app, &state).await?;
    std::fs::create_dir_all(&dir).map_err(io_error)?;
    crate::shell::open(dir)
}
