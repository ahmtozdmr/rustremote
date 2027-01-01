//! Hand a folder or link to the operating system.

use std::ffi::OsStr;

use crate::error::{AppError, AppResult};

/// Open `target` with the file manager or the default browser. The caller must
/// have checked it: any program or address would be opened.
pub fn open(target: impl AsRef<OsStr>) -> AppResult<()> {
    #[cfg(windows)]
    let program = &rustremote_proto_rdp::explorer();
    #[cfg(target_os = "macos")]
    let program = std::path::Path::new("/usr/bin/open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let program = std::path::Path::new("xdg-open");
    std::process::Command::new(program)
        .arg(target)
        .spawn()
        .map_err(|err| AppError::Io(format!("{}: {err}", program.display())))?;
    Ok(())
}
