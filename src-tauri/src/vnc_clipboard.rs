//! The local clipboard as one VNC session sees it.
//!
//! The rules are those of embedded RDP: the server hears of a copied text only
//! while its tab is on the screen, and of a password only when the person pastes.
//! Texts never cross the IPC bridge and are never logged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustremote_proto_vnc::{VncInput, VncSession};
use zeroize::Zeroizing;

use crate::clipboard_access::{change_number, exclusive};
use crate::secret_clipboard::holds_secret;

/// How often the local clipboard is looked at while the tab is on the screen.
const POLL: Duration = Duration::from_millis(1000);

type Text = Zeroizing<String>;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum AtServer {
    #[default]
    No,
    Sent,
    CameFromThere,
}

/// The newest text on the local clipboard, as far as this session knows.
#[derive(Default)]
struct Newest {
    text: Option<Text>,
    at_server: AtServer,
}

impl Newest {
    /// `text` is on the local clipboard: what the server has to be sent now.
    fn read(&mut self, text: Text, secret: bool, paste: bool) -> Option<Text> {
        if self.text.as_ref() != Some(&text) {
            self.text = Some(text);
            self.at_server = AtServer::No;
        }
        let send = match self.at_server {
            AtServer::No => paste || !secret,
            // Once more: a server may have dropped it.
            AtServer::Sent => paste,
            AtServer::CameFromThere => false,
        };
        if !send {
            return None;
        }
        self.at_server = AtServer::Sent;
        self.text.clone()
    }

    fn came_from_server(&mut self, text: Text) {
        *self = Self {
            text: Some(text),
            at_server: AtServer::CameFromThere,
        };
    }
}

#[derive(Default)]
struct Shared {
    shown: AtomicBool,
    newest: Mutex<Newest>,
    /// Kept for the session: on Linux a copied text goes with its owner.
    clipboard: Mutex<Option<arboard::Clipboard>>,
}

/// Clipboard of one VNC session. Not on the screen until the page says so.
#[derive(Clone, Default)]
pub struct VncClipboard(Arc<Shared>);

impl VncClipboard {
    /// The tab came to the front or went behind another one.
    pub fn set_shown(&self, shown: bool) {
        self.0.shown.store(shown, Ordering::Relaxed);
    }

    /// Send the server what was copied here and it does not have yet.
    /// `paste`: the person pastes, so passwords too.
    pub async fn sync(&self, session: &VncSession, paste: bool) {
        let shared = Arc::clone(&self.0);
        let text = tauri::async_runtime::spawn_blocking(move || shared.read(paste)).await;
        if let Ok(Some(text)) = text {
            // Fails only when the session is over.
            let _ = session.send_input(VncInput::ClipboardText(text)).await;
        }
    }

    /// Offer what is copied here without waiting for a paste. Runs until it is stopped.
    pub async fn watch(self, session: VncSession) {
        let mut tick = tokio::time::interval(POLL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut read_at = None;
        loop {
            tick.tick().await;
            if !self.0.shown.load(Ordering::Relaxed) {
                continue;
            }
            // Before reading: a change in between is read next time.
            let now = change_number();
            if now.is_some() && now == read_at {
                continue;
            }
            read_at = now;
            self.sync(&session, false).await;
        }
    }

    /// Put a text copied on the server on the local clipboard.
    pub async fn write(&self, text: Text) {
        let shared = Arc::clone(&self.0);
        let _ = tauri::async_runtime::spawn_blocking(move || shared.write(text)).await;
    }
}

impl Shared {
    fn read(&self, paste: bool) -> Option<Text> {
        let mut slot = lock(&self.clipboard);
        let clipboard = open(&mut slot)?;
        let (text, secret) = exclusive(|| {
            let text = Zeroizing::new(clipboard.get_text().ok()?);
            let secret = holds_secret(&text);
            Some((text, secret))
        })?;
        // One kind of line end, or a text would not be known again.
        let text = Zeroizing::new(text.replace("\r\n", "\n"));
        // While `slot` is held: no text of the server gets in between.
        lock(&self.newest).read(text, secret, paste)
    }

    fn write(&self, text: Text) {
        let mut slot = lock(&self.clipboard);
        #[cfg(windows)]
        let local = Zeroizing::new(text.replace('\n', "\r\n"));
        #[cfg(not(windows))]
        let local = text.clone();
        lock(&self.newest).came_from_server(text);
        // The owner of the clipboard may have gone away: once more with a fresh handle.
        for _ in 0..2 {
            let Some(clipboard) = open(&mut slot) else {
                return;
            };
            if exclusive(|| clipboard.set_text(local.as_str())).is_ok() {
                return;
            }
            *slot = None;
        }
        tracing::warn!("vnc: a text copied on the server did not get on the clipboard");
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn open(slot: &mut Option<arboard::Clipboard>) -> Option<&mut arboard::Clipboard> {
    if slot.is_none() {
        *slot = arboard::Clipboard::new().ok();
    }
    slot.as_mut()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Text {
        Zeroizing::new(text.to_owned())
    }

    #[test]
    fn a_text_is_sent_once_and_again_for_a_paste_but_never_back() {
        let mut newest = Newest::default();
        assert_eq!(newest.read(text("a"), false, false), Some(text("a")));
        assert_eq!(newest.read(text("a"), false, false), None);
        assert_eq!(newest.read(text("a"), false, true), Some(text("a")));
        newest.came_from_server(text("b"));
        assert_eq!(newest.read(text("b"), false, true), None);
        assert_eq!(newest.read(text("a"), false, false), Some(text("a")));
    }

    #[test]
    fn a_password_waits_for_the_paste() {
        let mut newest = Newest::default();
        assert_eq!(newest.read(text("pw"), true, false), None);
        assert_eq!(newest.read(text("pw"), true, false), None);
        assert_eq!(newest.read(text("pw"), true, true), Some(text("pw")));
        assert_eq!(newest.read(text("pw"), true, false), None);
    }
}
