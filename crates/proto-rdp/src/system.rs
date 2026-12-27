//! Programs of Windows by their full path. By name alone Windows looks in the
//! folder of this app first, and for the portable version that can be the
//! download folder.

use std::path::PathBuf;

use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};

fn folder(ask: unsafe fn(Option<&mut [u16]>) -> u32, usual: &str) -> PathBuf {
    let mut buffer = [0u16; 512];
    // SAFETY: Windows writes no more than the length of the buffer.
    let length = unsafe { ask(Some(&mut buffer)) } as usize;
    match buffer.get(..length) {
        Some(path) if length > 0 => String::from_utf16_lossy(path).into(),
        _ => usual.into(),
    }
}

/// `program` in `C:\Windows\System32`.
pub fn system_program(program: &str) -> PathBuf {
    folder(GetSystemDirectoryW, r"C:\Windows\System32").join(program)
}

/// `explorer.exe`, which lies in the Windows folder itself.
pub fn explorer() -> PathBuf {
    folder(GetSystemWindowsDirectoryW, r"C:\Windows").join("explorer.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_are_where_they_should_be() {
        assert!(system_program("cmd.exe").is_file());
        assert!(explorer().is_file());
        assert!(explorer().is_absolute());
    }
}
