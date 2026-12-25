//! Passwords on the clipboard: copied by Rust, so they never reach the UI, kept
//! out of the clipboard history and cleared after a while.

use std::time::Duration;

use zeroize::Zeroizing;

use crate::clipboard_access::exclusive;
use crate::error::{AppError, AppResult};

/// How long a copied password stays on the clipboard.
const PASSWORD_CLIPBOARD_SECS: u64 = 30;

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
    set.text(password)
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
            let _ = tx.send(Ok(()));
            std::thread::sleep(Duration::from_secs(PASSWORD_CLIPBOARD_SECS));
            exclusive(|| {
                let still_ours = clipboard
                    .get_text()
                    .map(|current| Zeroizing::new(current).as_str() == password.as_str())
                    .unwrap_or(false);
                if still_ours {
                    let _ = clipboard.clear();
                }
            });
        })
        .map_err(|err| AppError::Io(err.to_string()))?;
    rx.await.map_err(|_| AppError::Join)?
}
