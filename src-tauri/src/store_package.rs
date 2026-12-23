//! Microsoft Store copy (MSIX): where it keeps its files.
//!
//! Windows redirects new files under `%APPDATA%` and `%LOCALAPPDATA%` to a place
//! only the package can see. A vault there could be half shared with an installed
//! copy, and File Explorer would not find the paths the app hands out. So the
//! Store copy uses the folders Windows gives the package, which are not redirected:
//! `%LOCALAPPDATA%\Packages\<package>\LocalState` and `TempState`. Windows
//! deletes both when the app is uninstalled.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DATA_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Data and temporary folder of the package `family`.
fn folders(local_app_data: &Path, family: &str) -> (PathBuf, PathBuf) {
    let package = local_app_data.join("Packages").join(family);
    (package.join("LocalState"), package.join("TempState"))
}

/// Data folder when the app runs from its Store package (first call decides).
/// Also moves temporary files to the package's own folder: files copied out of
/// an RDP session are pasted by File Explorer. Call before any thread starts.
pub fn detect() -> Option<PathBuf> {
    DATA_DIR
        .get_or_init(|| {
            let family = package_family()?;
            let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
            let (data, temp) = folders(&base, &family);
            for dir in [&data, &temp] {
                if let Err(err) = std::fs::create_dir_all(dir) {
                    eprintln!("[rustremote] {}: {err}", dir.display());
                }
            }
            std::env::set_var("TMP", &temp);
            std::env::set_var("TEMP", &temp);
            Some(data)
        })
        .clone()
}

/// Whether this is the Store copy. Known after [`detect`].
pub fn active() -> bool {
    matches!(DATA_DIR.get(), Some(Some(_)))
}

/// Family name of the package the process runs in, `None` outside of one.
#[cfg(windows)]
fn package_family() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Storage::Packaging::Appx::{
        GetCurrentPackageFamilyName, PACKAGE_FAMILY_NAME_MAX_LENGTH,
    };

    // One more for the terminating zero.
    let mut name = [0u16; PACKAGE_FAMILY_NAME_MAX_LENGTH as usize + 1];
    let mut len = name.len() as u32;
    // SAFETY: `len` is the size of `name` in characters.
    let code = unsafe { GetCurrentPackageFamilyName(&mut len, Some(PWSTR(name.as_mut_ptr()))) };
    if code != ERROR_SUCCESS {
        return None;
    }
    let end = name.iter().position(|c| *c == 0)?;
    String::from_utf16(&name[..end]).ok()
}

#[cfg(not(windows))]
fn package_family() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_those_of_the_package() {
        let (data, temp) = folders(Path::new("local"), "Some.App_123");
        let package = Path::new("local").join("Packages").join("Some.App_123");
        assert_eq!(data, package.join("LocalState"));
        assert_eq!(temp, package.join("TempState"));
    }

    #[test]
    fn a_test_run_is_not_a_store_copy() {
        assert_eq!(detect(), None);
        assert!(!active());
    }
}
