//! Tells the page when Windows locks its screen (Win+L, screen saver), for
//! Settings > Security > "Lock together with Windows". The page decides.

/// To the main window.
#[cfg(windows)]
const EVENT: &str = "windows-locked";

/// Begin to listen; call it on the main thread once the main window is there.
#[cfg(not(windows))]
pub fn listen(_app: &tauri::AppHandle) {}

#[cfg(windows)]
pub use imp::listen;

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;

    use tauri::{AppHandle, Emitter as _, Manager as _};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_NCDESTROY, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
    };

    /// Tells this subclass from others of the window ("RRlk").
    const SUBCLASS: usize = 0x5252_6C6B;

    static TELL: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    pub fn listen(app: &AppHandle) {
        let Some(window) = app.get_window("main") else {
            return;
        };
        let app = app.clone();
        let tell = move || {
            let _ = app.emit_to("main", super::EVENT, ());
        };
        let result = window
            .hwnd()
            .map_err(|err| err.to_string())
            .and_then(|hwnd| watch(hwnd, Box::new(tell)).map_err(|err| err.to_string()));
        if let Err(err) = result {
            tracing::warn!("not told when Windows locks: {err}");
        }
    }

    /// Call `tell` whenever the session of `hwnd` is locked. On its thread only.
    fn watch(hwnd: HWND, tell: Box<dyn Fn() + Send + Sync>) -> windows::core::Result<()> {
        let _ = TELL.set(tell);
        // SAFETY: a window of this thread, and a procedure that lives as long as
        // the program; it takes itself off when the window is destroyed.
        unsafe {
            SetWindowSubclass(hwnd, Some(on_message), SUBCLASS, 0).ok()?;
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)
        }
    }

    unsafe extern "system" fn on_message(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_WTSSESSION_CHANGE && wparam.0 == WTS_SESSION_LOCK as usize {
            if let Some(tell) = TELL.get() {
                tell();
            }
        }
        // SAFETY: plain window calls on the window this procedure was called for.
        unsafe {
            if message == WM_NCDESTROY {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                let _ = RemoveWindowSubclass(hwnd, Some(on_message), SUBCLASS);
            }
            DefSubclassProc(hwnd, message, wparam, lparam)
        }
    }

    #[cfg(test)]
    mod tests {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WS_OVERLAPPED,
            WTS_SESSION_UNLOCK,
        };

        use super::*;

        #[test]
        fn only_a_lock_is_told() {
            static LOCKS: AtomicUsize = AtomicUsize::new(0);
            // SAFETY: a window of a system class, used on this thread only.
            unsafe {
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("test"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    10,
                    10,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                watch(
                    hwnd,
                    Box::new(|| {
                        LOCKS.fetch_add(1, Ordering::SeqCst);
                    }),
                )
                .unwrap();
                for code in [WTS_SESSION_UNLOCK, WTS_SESSION_LOCK] {
                    SendMessageW(
                        hwnd,
                        WM_WTSSESSION_CHANGE,
                        Some(WPARAM(code as usize)),
                        Some(LPARAM(1)),
                    );
                }
                assert_eq!(LOCKS.load(Ordering::SeqCst), 1);
                DestroyWindow(hwnd).unwrap();
            }
        }
    }
}
