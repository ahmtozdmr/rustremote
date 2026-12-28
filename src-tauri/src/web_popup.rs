//! Windows opened by the pages of an embedded web tab (`window.open`,
//! `target="_blank"`), e.g. the remote console of a server's management page.
//!
//! Without a handler the webview refuses them and pages report a blocked popup.
//! A popup shares its tab's browser session (cookies, certificate setting), gets
//! no saved credentials and is closed together with the tab.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::webview::{NewWindowFeatures, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};
use uuid::Uuid;

/// Prefix of every popup label. No capability names it, and Tauri refuses
/// app commands from remote pages.
const POPUP_PREFIX: &str = "webpopup-";
/// Open popups per tab; a page asking for more is refused.
const MAX_POPUPS: usize = 8;
const DEFAULT_SIZE: (f64, f64) = (1024.0, 768.0);
const MIN_SIZE: (f64, f64) = (320.0, 240.0);
/// Address the page is sent to by its own `window.close()`.
const CLOSE_SCHEME: &str = "rustremote-close";

/// The webview only removes itself on `window.close()` and would leave an empty
/// window behind, so the call is turned into a navigation the app can see.
const CLOSE_JS: &str = r#"if (window === window.top) {
  window.close = function () { window.location.href = "rustremote-close:"; };
}"#;

/// The lock screen is shown. Popups are windows of their own, so they are
/// hidden instead of covered.
static COVERED: AtomicBool = AtomicBool::new(false);

/// Hide every popup, or show them again.
pub fn set_covered(app: &AppHandle, covered: bool) {
    COVERED.store(covered, Ordering::SeqCst);
    for window in popups(app, POPUP_PREFIX) {
        let done = if covered {
            window.hide()
        } else {
            window.show()
        };
        if let Err(err) = done {
            tracing::warn!("window of a web page: {err}");
        }
    }
}

/// Label prefix shared by the popups of the tab `tab_label`.
fn popup_prefix(tab_label: &str) -> String {
    format!("{POPUP_PREFIX}{tab_label}-")
}

/// Pages may open web pages and documents they created, no other programs.
fn is_allowed(url: &Url) -> bool {
    !is_own(url)
        && (matches!(url.scheme(), "http" | "https" | "blob") || url.as_str() == "about:blank")
}

/// Whether `url` is the app's own page or one of its channels. A web page must
/// not bring them up: the person would click in the app without knowing.
pub fn is_own(url: &Url) -> bool {
    matches!(url.scheme(), "tauri" | "ipc" | "asset")
        || matches!(
            url.host_str().map(|host| host.trim_end_matches('.')),
            Some("tauri.localhost" | "ipc.localhost" | "asset.localhost")
        )
}

/// Requested size, or a default; never too small to be found.
fn popup_size(requested: Option<(f64, f64)>) -> (f64, f64) {
    let (width, height) = requested.unwrap_or(DEFAULT_SIZE);
    (width.max(MIN_SIZE.0), height.max(MIN_SIZE.1))
}

/// The page's title followed by the host it came from.
fn popup_title(title: &str, host: &str) -> String {
    match (title.trim(), host) {
        ("", host) => host.to_owned(),
        (title, "") => title.to_owned(),
        (title, host) => format!("{title} - {host}"),
    }
}

fn popups(app: &AppHandle, prefix: &str) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with(prefix))
        .map(|(_, window)| window)
        .collect()
}

/// Handler for the new-window requests of the tab `tab_label` and its popups.
/// `host` is the saved host, shown until the popup has an address of its own.
pub fn handler(
    app: AppHandle,
    tab_label: String,
    host: String,
) -> impl Fn(Url, NewWindowFeatures) -> NewWindowResponse<Wry> + Send + 'static {
    move |url, features| {
        if !is_allowed(&url) {
            tracing::warn!("a web page tried to open a `{}:` address", url.scheme());
            return NewWindowResponse::Deny;
        }
        if popups(&app, &popup_prefix(&tab_label)).len() >= MAX_POPUPS {
            tracing::warn!("a web page tried to open more than {MAX_POPUPS} windows");
            return NewWindowResponse::Deny;
        }
        match open(&app, &tab_label, &host, features) {
            Ok(window) => NewWindowResponse::Create { window },
            Err(err) => {
                tracing::error!("window of a web page could not be opened: {err}");
                NewWindowResponse::Deny
            }
        }
    }
}

fn open(
    app: &AppHandle,
    tab_label: &str,
    host: &str,
    features: NewWindowFeatures,
) -> tauri::Result<WebviewWindow> {
    let label = format!("{}{}", popup_prefix(tab_label), Uuid::new_v4().simple());
    let (width, height) = popup_size(features.size().map(|s| (s.width, s.height)));
    // The webview itself loads the requested address into the new window.
    let blank = WebviewUrl::External(Url::parse("about:blank").map_err(tauri::Error::InvalidUrl)?);
    let saved_host = host.to_owned();
    let closing = (app.clone(), label.clone());
    let popup = WebviewWindowBuilder::new(app, &label, blank)
        .visible(!COVERED.load(Ordering::SeqCst))
        // Also shares the tab's browser environment.
        .window_features(features)
        .title(host)
        .inner_size(width, height)
        // Not where the page asked: that may be off the screen.
        .center()
        .initialization_script(CLOSE_JS)
        // WebKitGTK does not run the script above in windows opened by a page.
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let _ = window.eval(CLOSE_JS);
            }
        })
        .on_navigation(move |url| {
            if url.scheme() != CLOSE_SCHEME {
                return !is_own(url);
            }
            let (app, label) = &closing;
            if let Some(window) = app.get_webview_window(label) {
                close(&window);
            }
            false
        })
        .on_document_title_changed(move |window, title| {
            let url = window.url().ok();
            let host = url.as_ref().and_then(Url::host_str).unwrap_or(&saved_host);
            let _ = window.set_title(&popup_title(&title, host));
        })
        .on_new_window(handler(app.clone(), tab_label.to_owned(), host.to_owned()))
        .build()?;
    // Locked or opened while it was being built.
    if COVERED.load(Ordering::SeqCst) {
        let _ = popup.hide();
    }
    Ok(popup)
}

fn close(window: &WebviewWindow) {
    if let Err(err) = window.destroy() {
        tracing::warn!("closing the window of a web page failed: {err}");
    }
}

/// Close the popups of one web tab.
pub fn close_of_tab(app: &AppHandle, tab_label: &str) {
    for window in popups(app, &popup_prefix(tab_label)) {
        close(&window);
    }
}

/// Close every popup; without this the app would keep running for them.
pub fn close_all(app: &AppHandle) {
    for window in popups(app, POPUP_PREFIX) {
        close(&window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_can_only_open_web_addresses() {
        for url in [
            "https://192.0.2.1/console?id=1",
            "http://192.0.2.1/",
            "about:blank",
            "blob:https://192.0.2.1/0a1b",
        ] {
            assert!(is_allowed(&Url::parse(url).unwrap()), "{url}");
        }
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:privacy",
            "javascript:alert(1)",
            "data:text/html,x",
            "tauri://localhost/",
            "http://tauri.localhost/",
            "https://TAURI.localhost./index.html",
            "http://ipc.localhost/vault_lock",
        ] {
            assert!(!is_allowed(&Url::parse(url).unwrap()), "{url}");
        }
    }

    #[test]
    fn size_and_title() {
        assert_eq!(popup_size(None), DEFAULT_SIZE);
        assert_eq!(popup_size(Some((800.0, 1.0))), (800.0, MIN_SIZE.1));
        assert_eq!(popup_title("Console", "192.0.2.1"), "Console - 192.0.2.1");
        assert_eq!(popup_title(" ", "192.0.2.1"), "192.0.2.1");
        assert_eq!(popup_title("Console", ""), "Console");
    }

    #[test]
    fn popups_belong_to_one_tab() {
        let label = format!("{}abc", popup_prefix("webtab-1"));
        assert!(label.starts_with(POPUP_PREFIX));
        assert!(!label.starts_with(&popup_prefix("webtab-12")));
        assert!(!label.starts_with(&popup_prefix("webtab-2")));
    }
}
