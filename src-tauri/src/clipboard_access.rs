//! The local clipboard, used by one thread of this process at a time.
//!
//! Windows does not keep two threads of the same process apart when neither
//! names a window as owner: both can have the clipboard open. `GetClipboardData`
//! then hands both of them the same memory, Windows' own web threat protection
//! (`wtdccm.dll`) frees it twice, and the process ends with
//! `STATUS_HEAP_CORRUPTION` (0xc0000374), without a panic and without a line in
//! the log. So everything here that opens the clipboard goes through
//! [`exclusive`].

/// Run `work`, which opens the local clipboard, while no other thread does.
/// Must not be nested. Do not wait for anything else inside.
///
/// Only Windows needs this. Elsewhere a program that answers slowly would hold
/// up all sessions instead of one.
pub fn exclusive<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(windows)]
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(windows)]
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    work()
}

/// A number that Windows changes with every change of the clipboard. Asking for
/// it does not open the clipboard. `None` where there is no such number.
pub fn change_number() -> Option<u32> {
    #[cfg(windows)]
    return clipboard_win::seq_num().map(std::num::NonZeroU32::get);
    #[cfg(not(windows))]
    None
}

#[cfg(all(test, windows))]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use super::*;

    #[test]
    fn two_threads_never_use_the_clipboard_together() {
        let inside = AtomicU32::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..10 {
                        exclusive(|| {
                            assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                            std::thread::sleep(Duration::from_millis(1));
                            inside.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                });
            }
        });
    }

    #[test]
    fn a_panic_does_not_close_the_clipboard_for_good() {
        let _ = std::panic::catch_unwind(|| exclusive(|| panic!("broken")));
        assert_eq!(exclusive(|| 7), 7);
    }

    #[test]
    fn the_number_changes_with_the_clipboard() {
        let write = |text: &str| {
            exclusive(|| arboard::Clipboard::new().unwrap().set_text(text)).unwrap();
        };
        write("one");
        let before = change_number();
        assert!(before.is_some());
        write("two");
        assert_ne!(change_number(), before);
    }
}
