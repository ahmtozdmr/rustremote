//! Passwords on the clipboard: copied by Rust, so they never reach the UI, kept
//! out of the clipboard history and cleared after a while.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use zeroize::Zeroizing;

use crate::clipboard_access::exclusive;
use crate::error::{AppError, AppResult};

/// How long a copied password stays on the clipboard.
const PASSWORD_CLIPBOARD_SECS: u64 = 30;

/// The password this app put on the clipboard last, until it is cleared.
static ON_CLIPBOARD: Mutex<Option<Zeroizing<String>>> = Mutex::new(None);

fn remember(password: Option<Zeroizing<String>>) {
    *ON_CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner) = password;
}

/// Whether `text`, read from the clipboard just now, is a password: copied by
/// this app or marked by a password manager.
pub fn holds_secret(text: &str) -> bool {
    let ours = ON_CLIPBOARD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|password| password.as_str() == text);
    ours || marked_secret()
}

/// The mark that keeps a text out of clipboard managers and the history.
#[cfg(windows)]
fn marked_secret() -> bool {
    clipboard_win::register_format("ExcludeClipboardContentFromMonitorProcessing")
        .is_some_and(|format| clipboard_win::is_format_avail(format.get()))
}

#[cfg(not(windows))]
fn marked_secret() -> bool {
    false
}

fn set(clipboard: &mut arboard::Clipboard, password: &str) -> Result<(), arboard::Error> {
    let set = clipboard.set();
    // Not in Win+V, not on the person's other devices, not in clipboard managers.
    #[cfg(windows)]
    let set = {
        use arboard::SetExtWindows;
        set.exclude_from_monitoring()
            .exclude_from_cloud()
            .exclude_from_history()
    };
    #[cfg(target_os = "linux")]
    let set = {
        use arboard::SetExtLinux;
        set.exclude_from_history()
    };
    #[cfg(target_os = "macos")]
    let set = {
        use arboard::SetExtApple;
        set.exclude_from_history()
    };
    set.text(password)
}

/// Put a code the page shows (recovery key, invitation) on the clipboard like a
/// password. The page has it already, so it may hand it over.
#[tauri::command]
pub async fn secret_copy(text: String) -> AppResult<()> {
    copy_password(Zeroizing::new(text)).await
}

/// Put `password` on the clipboard and clear it after 30 s if it is still there.
pub async fn copy_password(password: Zeroizing<String>) -> AppResult<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A dedicated thread owns the clipboard for the whole window (X11/Wayland
    // drop the selection with its owner) and clears it afterwards.
    std::thread::Builder::new()
        .name("rustremote-pw-clip".into())
        .spawn(move || {
            let mut clipboard = match arboard::Clipboard::new() {
                Ok(c) => c,
                Err(err) => {
                    let _ = tx.send(Err(AppError::Io(err.to_string())));
                    return;
                }
            };
            if let Err(err) = exclusive(|| set(&mut clipboard, &password)) {
                let _ = tx.send(Err(AppError::Io(err.to_string())));
                return;
            }
            remember(Some(password.clone()));
            let _ = tx.send(Ok(()));
            std::thread::sleep(Duration::from_secs(PASSWORD_CLIPBOARD_SECS));
            exclusive(|| {
                let still_ours = clipboard
                    .get_text()
                    .map(|current| Zeroizing::new(current).as_str() == password.as_str())
                    .unwrap_or(false);
                if still_ours {
                    let _ = clipboard.clear();
                    remember(None);
                }
            });
        })
        .map_err(|err| AppError::Io(err.to_string()))?;
    rx.await.map_err(|_| AppError::Join)?
}

/// Take a password this app copied off the clipboard at once: the vault is
/// locked or the app ends, and then nobody would do it later.
pub fn clear_now() {
    let password = ON_CLIPBOARD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let Some(password) = password else {
        return;
    };
    exclusive(|| {
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return;
        };
        let ours = clipboard
            .get_text()
            .is_ok_and(|current| Zeroizing::new(current).as_str() == password.as_str());
        if ours {
            let _ = clipboard.clear();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_password_is_known_until_it_is_cleared() {
        remember(Some(Zeroizing::new("s3cret".into())));
        assert!(holds_secret("s3cret"));
        remember(None);
        #[cfg(not(windows))]
        assert!(!holds_secret("s3cret"));
    }
}
