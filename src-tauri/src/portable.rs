//! Portable mode: keep every file next to `rustremote.exe` instead of `%APPDATA%`.
//!
//! Active when the executable's folder holds a `portable.flag` file or a
//! `data` folder, or when started with `--portable`. All app directories
//! (vault `rustremote.db`, its backups, WebView2 profiles, logs) then live in
//! `<exe folder>/data/`. An update replaces only the executable, see `self_update`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Marker file that turns portable mode on.
pub const FLAG_FILE: &str = "portable.flag";
/// Data folder (next to the executable) used in portable mode.
pub const DATA_DIR: &str = "data";
/// Command-line switch that turns portable mode on.
pub const ARG: &str = "--portable";

static PORTABLE_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The portable data folder for an executable folder, if portable mode applies.
pub fn portable_data_dir(
    exe_dir: &Path,
    args: impl IntoIterator<Item = String>,
) -> Option<PathBuf> {
    let data = exe_dir.join(DATA_DIR);
    let requested =
        exe_dir.join(FLAG_FILE).is_file() || data.is_dir() || args.into_iter().any(|a| a == ARG);
    requested.then_some(data)
}

/// Detect portable mode for the running executable (first call decides) and
/// create the data folder. Falls back to the standard location when the
/// folder cannot be created (e.g. read-only media).
pub fn detect() -> Option<PathBuf> {
    PORTABLE_DIR
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let dir = portable_data_dir(exe.parent()?, std::env::args().skip(1))?;
            match std::fs::create_dir_all(&dir) {
                Ok(()) => Some(dir),
                Err(err) => {
                    eprintln!(
                        "[rustremote] portable data folder {} is not writable ({err}); using the standard location",
                        dir.display()
                    );
                    None
                }
            }
        })
        .clone()
}

/// Portable data folder when portable mode is active.
pub fn active_dir() -> Option<PathBuf> {
    PORTABLE_DIR.get().cloned().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_exe_dir() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustremote-portable-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn standard_mode_without_flag_data_or_argument() {
        let dir = temp_exe_dir();
        assert_eq!(portable_data_dir(&dir, Vec::<String>::new()), None);
        assert_eq!(portable_data_dir(&dir, vec!["--other".to_owned()]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn flag_file_data_folder_or_argument_enable_portable_mode() {
        let dir = temp_exe_dir();
        let expected = Some(dir.join("data"));
        assert_eq!(
            portable_data_dir(&dir, vec!["--portable".to_owned()]),
            expected
        );

        std::fs::write(dir.join("portable.flag"), b"").unwrap();
        assert_eq!(portable_data_dir(&dir, Vec::<String>::new()), expected);
        std::fs::remove_file(dir.join("portable.flag")).unwrap();

        std::fs::create_dir(dir.join("data")).unwrap();
        assert_eq!(portable_data_dir(&dir, Vec::<String>::new()), expected);

        // A file named `data` is not the data folder.
        std::fs::remove_dir(dir.join("data")).unwrap();
        std::fs::write(dir.join("data"), b"").unwrap();
        assert_eq!(portable_data_dir(&dir, Vec::<String>::new()), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
