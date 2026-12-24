//! Whether somebody is working in the window, for the automatic lock.
//!
//! The page sees keys and the mouse only over itself. An embedded Windows RDP
//! session and a web page in a tab are windows of their own above it: without
//! this, the vault would lock in the middle of the work there.

/// Input this recent counts as working; the page asks every 15 seconds.
#[cfg(any(windows, test))]
const RECENT_MS: u32 = 20_000;

/// `now` and `last` are the milliseconds since the start of Windows, which
/// begin at zero again after 49 days.
#[cfg(any(windows, test))]
fn is_recent(now: u32, last: u32) -> bool {
    now.wrapping_sub(last) <= RECENT_MS
}

/// Whether the window in front is one of ours and got input just now.
#[cfg(windows)]
fn used_now() -> bool {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    let mut owner = 0;
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: both pointers are valid for the calls; a window that is gone or
    // missing leaves `owner` at zero.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner));
        owner == std::process::id()
            && GetLastInputInfo(&mut input).as_bool()
            && is_recent(GetTickCount(), input.dwTime)
    }
}

/// Elsewhere every session is drawn by the page, which sees the input itself.
#[cfg(not(windows))]
fn used_now() -> bool {
    false
}

/// Whether the app is being used right now, also in the windows above the page.
#[tauri::command]
pub fn app_in_use() -> bool {
    used_now()
}

#[cfg(test)]
mod tests {
    use super::is_recent;

    #[test]
    fn input_counts_for_a_moment_also_when_the_clock_starts_again() {
        assert!(is_recent(100_000, 100_000));
        assert!(is_recent(100_000, 85_000));
        assert!(!is_recent(100_000, 60_000));
        assert!(is_recent(5_000, u32::MAX - 5_000));
    }
}
