//! Puts files on the local clipboard, so that a paste in the file manager copies them.

use std::path::PathBuf;

/// Offer `paths` on the clipboard instead of whatever it holds now.
///
/// `arboard` adds the file list on Windows without emptying the clipboard
/// first. What another program had copied before stays there next to the files,
/// and Explorer prefers a data object left by such a program: the paste then
/// brings the old content or nothing at all.
#[cfg(windows)]
pub fn offer(_slot: &mut Option<arboard::Clipboard>, paths: &[PathBuf]) -> Result<(), String> {
    use clipboard_win::{options::DoClear, raw, register_format, Clipboard};

    /// `DROPEFFECT_COPY`: the files are copied, never moved.
    const COPY: u32 = 1;

    // Exactly the given paths, so that they are recognised when read back.
    let names: Vec<&str> = paths.iter().filter_map(|p| p.to_str()).collect();
    if names.is_empty() || names.len() != paths.len() {
        return Err("a path is not valid Unicode".into());
    }
    // Other programs hold the clipboard for a moment whenever it changes.
    let _open = Clipboard::new_attempts(20).map_err(|err| format!("open: {err}"))?;
    raw::set_file_list_with(&names, DoClear).map_err(|err| format!("file list: {err}"))?;
    if let Some(format) = register_format("Preferred DropEffect") {
        // Copying is the default as well.
        let _ = raw::set_without_clear(format.get(), &COPY.to_le_bytes());
    }
    Ok(())
}

/// Offer `paths` on the clipboard instead of whatever it holds now.
///
/// Elsewhere the program has to stay the owner of the clipboard for as long as
/// the files are offered, hence the caller's `slot`.
#[cfg(not(windows))]
pub fn offer(slot: &mut Option<arboard::Clipboard>, paths: &[PathBuf]) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..2 {
        if slot.is_none() {
            *slot = arboard::Clipboard::new().ok();
        }
        let Some(clipboard) = slot.as_mut() else {
            continue;
        };
        match clipboard.set().file_list(paths) {
            Ok(()) => return Ok(()),
            // The connection may have gone away: once more with a new one.
            Err(err) => last = err.to_string(),
        }
        *slot = None;
    }
    Err(last)
}
