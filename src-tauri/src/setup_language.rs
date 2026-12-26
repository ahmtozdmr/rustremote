//! Language chosen in `setup.exe`, for the first start of the app.
//!
//! The installer keeps the choice for its own later runs. The app only suggests
//! it while no language is stored in the vault. A Store or portable copy has no
//! such choice and starts in the language of Windows.

/// Code of the UI language chosen in the installer, `None` without one.
pub fn chosen() -> Option<&'static str> {
    if crate::store_package::active() || crate::portable::active_dir().is_some() {
        return None;
    }
    code(&installer_language()?)
}

/// The installer stores a Windows language id as a decimal number, see
/// `MUI_LANGDLL_REGISTRY_KEY` in `nsis/installer.nsi`.
fn code(id: &str) -> Option<&'static str> {
    // The lower ten bits are the language, the others its region.
    match id.trim().parse::<u32>().ok()? & 0x3ff {
        0x07 => Some("de"),
        0x09 => Some("en"),
        0x0a => Some("es"),
        0x0c => Some("fr"),
        0x1f => Some("tr"),
        _ => None,
    }
}

#[cfg(windows)]
fn installer_language() -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

    let mut value = [0u16; 16];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    // SAFETY: `bytes` is the size of `value`, which lives longer than the call.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\RustRemote\\RustRemote"),
            w!("Installer Language"),
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if result.is_err() {
        return None;
    }
    let len = value.iter().position(|&c| c == 0).unwrap_or(value.len());
    String::from_utf16(&value[..len]).ok()
}

#[cfg(not(windows))]
fn installer_language() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_of_the_installer_has_a_code() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let languages = config["bundle"]["windows"]["nsis"]["languages"]
            .as_array()
            .unwrap();
        // Ids that the language files of NSIS give.
        let codes = languages.iter().map(|name| match name.as_str().unwrap() {
            "English" => code("1033"),
            "Turkish" => code("1055"),
            "German" => code("1031"),
            "Spanish" => code("1034"),
            "French" => code("1036"),
            other => panic!("{other}: add its id here and to code()"),
        });
        assert_eq!(
            codes.collect::<Vec<_>>(),
            ["en", "tr", "de", "es", "fr"].map(Some)
        );
    }

    #[test]
    fn unknown_ids_are_ignored() {
        assert_eq!(code(" 3082 "), Some("es"));
        for id in ["", "x", "-1", "1041"] {
            assert_eq!(code(id), None, "{id}");
        }
    }
}
