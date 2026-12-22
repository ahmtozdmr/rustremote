//! Hand a folder or link to the operating system.

use std::ffi::OsStr;

use crate::error::{AppError, AppResult};

/// Open `target` with the file manager or the default browser. The caller must
/// have checked it: any program or address would be opened.
pub fn open(target: impl AsRef<OsStr>) -> AppResult<()> {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(target)
        .spawn()
        .map_err(|err| AppError::Io(format!("{program}: {err}")))?;
    Ok(())
}
