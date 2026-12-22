//! Diagnostics log: UI errors in, recent lines and the log folder out.

use crate::app_log;
use crate::error::{AppError, AppResult};

/// Longest UI error text that is logged.
const MAX_UI_ERROR_CHARS: usize = 4000;
/// Lines returned by [`log_tail`].
const TAIL_LINES: usize = 100;

/// Indent follow-up lines, so UI text cannot pass for a log entry of its own.
fn ui_error_text(kind: &str, message: &str, stack: Option<&str>) -> String {
    let kind: String = kind.chars().take(40).collect();
    let text = match stack.map(str::trim).filter(|s| !s.is_empty()) {
        Some(stack) => format!("{kind}: {message}\n{stack}"),
        None => format!("{kind}: {message}"),
    };
    let text: String = text.chars().take(MAX_UI_ERROR_CHARS).collect();
    text.lines().collect::<Vec<_>>().join("\n    ")
}

/// Write an error caught in the UI to `app.log`.
#[tauri::command]
pub fn log_frontend_error(kind: String, message: String, stack: Option<String>) {
    let text = ui_error_text(&kind, &message, stack.as_deref());
    tracing::error!(target: "rustremote_ui", "{text}");
}

/// The last lines of `app.log` without sensitive values.
#[tauri::command]
pub async fn log_tail() -> AppResult<String> {
    tokio::task::spawn_blocking(|| app_log::tail(TAIL_LINES))
        .await?
        .map_err(|err| AppError::Io(err.to_string()))
}

/// Show the log folder in the file manager.
#[tauri::command]
pub fn log_open_folder() -> AppResult<()> {
    let dir = app_log::dir().ok_or(AppError::Io("no log folder".into()))?;
    std::fs::create_dir_all(&dir).map_err(|err| AppError::Io(err.to_string()))?;
    let program = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(&dir)
        .spawn()
        .map_err(|err| AppError::Io(format!("{program}: {err}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_errors_are_indented_and_shortened() {
        assert_eq!(
            ui_error_text("error", "boom", Some("at a\nat b")),
            "error: boom\n    at a\n    at b"
        );
        let long = "x".repeat(10_000);
        assert_eq!(
            ui_error_text("error", &long, None).chars().count(),
            MAX_UI_ERROR_CHARS
        );
    }
}
