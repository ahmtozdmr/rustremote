//! Web connections: embedded child webviews inside the main window's tab
//! area, or external Chrome `--app=` windows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustremote_core::protocol::WebEngine;
use rustremote_core::Protocol;
use serde::Serialize;
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, State, Url, Webview, WebviewBuilder,
    WebviewUrl,
};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::target::{Endpoint, TargetDto, TypedLogin};

/// Default WebView2 switches used by Tauri; kept when adding our own.
#[cfg(windows)]
const WEBVIEW2_DEFAULT_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// Build the URL for a web endpoint (`https://` is assumed when no scheme is given).
pub fn web_url(host: &str, port: u16) -> AppResult<Url> {
    let raw = if host.contains("://") {
        host.to_owned()
    } else if port == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    };
    let url = Url::parse(&raw).map_err(|_| AppError::Invalid(format!("invalid URL `{raw}`")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::Invalid(
            "only http/https URLs are supported".into(),
        ));
    }
    Ok(url)
}

/// Stable profile folder name: `<origin hash>_tls` or `<origin hash>_insecure`.
///
/// WebView2 refuses (0x8007139F) to open one data folder with two different
/// sets of browser switches, so the certificate mode is part of the name.
fn profile_name(url: &Url, ignore_cert: bool) -> String {
    let origin = url.origin().ascii_serialization();
    // FNV-1a: must stay the same across releases, or saved logins are lost.
    let hash = origin.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!(
        "{hash:016x}_{}",
        if ignore_cert { "insecure" } else { "tls" }
    )
}

/// Data folder of an embedded web tab, never the main window's own folder.
fn profile_dir(app_data: &Path, url: &Url, ignore_cert: bool) -> PathBuf {
    app_data
        .join("web-profiles")
        .join(profile_name(url, ignore_cert))
}

fn chrome_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
            if let Some(base) = std::env::var_os(var) {
                out.push(Path::new(&base).join(r"Google\Chrome\Application\chrome.exe"));
            }
        }
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(base) = std::env::var_os(var) {
                out.push(Path::new(&base).join(r"Microsoft\Edge\Application\msedge.exe"));
            }
        }
    } else {
        for bin in [
            "google-chrome",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ] {
            if let Some(paths) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&paths) {
                    out.push(dir.join(bin));
                }
            }
        }
    }
    out
}

fn launch_chrome(url: &Url, ignore_cert: bool, profile_dir: &Path) -> AppResult<String> {
    let binary = chrome_candidates()
        .into_iter()
        .find(|p| p.is_file())
        .ok_or(AppError::Unsupported(
            "Google Chrome / Microsoft Edge was not found".into(),
        ))?;
    let mut cmd = std::process::Command::new(&binary);
    cmd.arg(format!("--app={url}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check");
    if ignore_cert {
        cmd.arg("--ignore-certificate-errors");
    }
    cmd.spawn().map_err(|err| AppError::Io(err.to_string()))?;
    Ok(binary
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// How a web connection was opened.
#[derive(Debug, Serialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum WebOpened {
    /// Launched in an external Chrome/Edge app window.
    External {
        /// Browser executable name.
        program: String,
    },
    /// Must be shown as an embedded tab (see [`web_embed_open`]).
    Embedded,
}

/// Decide how to open a web connection; launches external Chrome directly.
#[tauri::command]
pub async fn web_open(
    target: TargetDto,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<WebOpened> {
    let ep = resolve_web(target, &state).await?;
    match ep.web_engine {
        WebEngine::ExternalChrome => Ok(WebOpened::External {
            program: open_external(&app, &ep)?,
        }),
        WebEngine::EmbeddedWebView => {
            web_url(&ep.host, ep.port)?;
            Ok(WebOpened::Embedded)
        }
    }
}

/// Open a web connection in Chrome/Edge whatever its engine setting says.
/// Returns the browser's executable name.
#[tauri::command]
pub async fn web_open_external(
    target: TargetDto,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let ep = resolve_web(target, &state).await?.not_hidden()?;
    open_external(&app, &ep)
}

fn open_external(app: &AppHandle, ep: &Endpoint) -> AppResult<String> {
    let url = web_url(&ep.host, ep.port)?;
    let dir = profile_root(app)?
        .join("chrome-profiles")
        .join(profile_name(&url, ep.web_ignore_cert_errors));
    launch_chrome(&url, ep.web_ignore_cert_errors, &dir)
}

async fn resolve_web(target: TargetDto, state: &State<'_, AppState>) -> AppResult<Endpoint> {
    let ep: Endpoint = with_vault(state.vault_slot(), move |vault| {
        crate::target::resolve(vault, target)
    })
    .await?;
    check_web(ep)
}

fn check_web(ep: Endpoint) -> AppResult<Endpoint> {
    if ep.protocol != Protocol::Web {
        return Err(AppError::Invalid("not a web connection".into()));
    }
    Ok(ep)
}

fn profile_root(app: &AppHandle) -> AppResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))
}

/// Prefix of every embedded web tab label; other webviews are off limits.
const EMBED_PREFIX: &str = "webtab-";

/// How often a refused webview is tried again, and the first pause.
const OPEN_RETRIES: u32 = 3;
const OPEN_RETRY_MS: u64 = 250;

/// Embedded web tabs by webview label. Its lock is held while one is created
/// or closed, so WebView2 never sees two of these steps at once.
#[derive(Debug, Default)]
pub struct WebTabs {
    /// Label -> saved connection it shows (`None` for Quick Connect).
    open: HashMap<String, Option<String>>,
}

impl WebTabs {
    /// A label no other webview has used.
    fn new_label() -> String {
        format!("{EMBED_PREFIX}{}", Uuid::new_v4().simple())
    }

    /// Forget and return the tabs that still show `owner`.
    fn take_owner(&mut self, owner: Option<&str>) -> Vec<String> {
        let Some(owner) = owner else {
            return Vec::new();
        };
        let old: Vec<String> = self
            .open
            .iter()
            .filter(|(_, o)| o.as_deref() == Some(owner))
            .map(|(label, _)| label.clone())
            .collect();
        for label in &old {
            self.open.remove(label);
        }
        old
    }
}

/// WebView2 is still busy with a webview that is being closed.
fn is_busy(err: &tauri::Error) -> bool {
    err.to_string().to_ascii_lowercase().contains("0x8007139f")
}

/// Close a webview and wait until the UI thread has torn it down.
async fn close_and_wait(app: &AppHandle, label: &str) {
    crate::web_popup::close_of_tab(app, label);
    let Some(webview) = app.get_webview(label) else {
        return;
    };
    if let Err(err) = webview.close() {
        tracing::warn!("closing a web tab failed: {err}");
    }
    // Queued behind the close request.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let queued = app.run_on_main_thread(move || {
        let _ = tx.send(());
    });
    if queued.is_ok() {
        let _ = tokio::time::timeout(Duration::from_secs(3), rx).await;
    }
}

/// Give the keyboard back to the app's own UI.
fn focus_main(app: &AppHandle) {
    if let Some(main) = app.get_webview("main") {
        let _ = main.set_focus();
    }
}

fn embedded(app: &AppHandle, label: &str) -> AppResult<Webview> {
    if !label.starts_with(EMBED_PREFIX) {
        return Err(AppError::Invalid("not a web tab".into()));
    }
    app.get_webview(label)
        .ok_or(AppError::Invalid("web tab is closed".into()))
}

/// Area of the main window (logical pixels) an embedded web tab occupies.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Bounds {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

/// Create a child webview for a web connection inside the main window.
///
/// Each origin and certificate mode gets its own profile directory. A webview
/// that still shows the same saved connection is closed first. Stored credentials never reach
/// the UI: the auto-login script is built here and evaluated only on pages of
/// the connection's own origin. With auto-login on, the device password list may
/// need a choice (`device_choice`), which comes back in `login`.
#[tauri::command]
pub async fn web_embed_open(
    target: TargetDto,
    bounds: Bounds,
    login: Option<TypedLogin>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let owner = match &target {
        TargetDto::Node { id, management } if *management => Some(format!("{id}/management")),
        TargetDto::Node { id, .. } => Some(id.clone()),
        TargetDto::Adhoc { .. } => None,
    };
    let ep = with_vault(state.vault_slot(), move |vault| {
        // Without auto-login the page asks, not the app.
        if crate::target::resolve(vault, target.clone())?.web_auto_login {
            crate::target::resolve_with(vault, target, login)
        } else {
            crate::target::resolve(vault, target)
        }
    })
    .await
    .and_then(check_web)?;
    let mut tabs = state.web_tabs().lock().await;
    for old in tabs.take_owner(owner.as_deref()) {
        close_and_wait(&app, &old).await;
    }
    let mut attempt = 0;
    loop {
        let label = WebTabs::new_label();
        match add_webview(&app, &label, &ep, bounds) {
            Ok(()) => {
                tabs.open.insert(label.clone(), owner);
                return Ok(label);
            }
            Err(AddError::Webview(err)) if is_busy(&err) && attempt < OPEN_RETRIES => {
                attempt += 1;
                tracing::warn!("web tab refused ({err}), attempt {attempt}");
                tokio::time::sleep(Duration::from_millis(OPEN_RETRY_MS << attempt)).await;
            }
            Err(err) => {
                focus_main(&app);
                let err = AppError::from(err);
                tracing::error!("web tab could not be opened: {err}");
                return Err(err);
            }
        }
    }
}

enum AddError {
    App(AppError),
    Webview(tauri::Error),
}

impl From<AppError> for AddError {
    fn from(err: AppError) -> Self {
        Self::App(err)
    }
}

impl From<AddError> for AppError {
    fn from(err: AddError) -> Self {
        match err {
            AddError::App(err) => err,
            AddError::Webview(err) => Self::Io(err.to_string()),
        }
    }
}

fn add_webview(
    app: &AppHandle,
    label: &str,
    ep: &Endpoint,
    bounds: Bounds,
) -> Result<(), AddError> {
    let url = web_url(&ep.host, ep.port)?;
    let profile = profile_dir(&profile_root(app)?, &url, ep.web_ignore_cert_errors);
    let mut builder = WebviewBuilder::new(label, WebviewUrl::External(url.clone()))
        .data_directory(profile)
        .on_navigation(|url| !crate::web_popup::is_own(url))
        .on_new_window(crate::web_popup::handler(
            app.clone(),
            label.to_owned(),
            url.host_str().unwrap_or_default().to_owned(),
        ));
    #[cfg(windows)]
    if ep.web_ignore_cert_errors {
        builder = builder.additional_browser_args(&format!(
            "{WEBVIEW2_DEFAULT_ARGS} --ignore-certificate-errors"
        ));
    }
    if ep.hidden {
        // The page would show what is in its password field.
        builder = builder.devtools(false);
    }
    if ep.web_auto_login {
        if let Some(script) = auto_login_script(
            &url,
            ep.username.as_deref(),
            ep.password.as_ref().map(|p| p.as_str()),
            ep.hidden,
        ) {
            let script = Arc::new(script);
            let origin = url.origin();
            builder = builder.on_page_load(move |webview, payload| {
                if payload.event() == PageLoadEvent::Finished && payload.url().origin() == origin {
                    let _ = webview.eval(script.as_str());
                }
            });
        }
    }

    let window = app
        .get_window("main")
        .ok_or(AppError::Invalid("main window not found".into()))?;
    // A refused WebView2 leaves its empty host window behind, which would sit on
    // top of the UI and swallow every click: create it as a dot outside the
    // window and move it into place once it works.
    let start = if cfg!(windows) {
        (
            LogicalPosition::new(-100.0, -100.0),
            LogicalSize::new(1.0, 1.0),
        )
    } else {
        (
            LogicalPosition::new(bounds.x, bounds.y),
            LogicalSize::new(bounds.width.max(1.0), bounds.height.max(1.0)),
        )
    };
    let webview = window
        .add_child(builder, start.0, start.1)
        .map_err(AddError::Webview)?;
    if cfg!(windows) {
        place(&webview, bounds).map_err(AddError::Webview)?;
    }
    Ok(())
}

fn place(webview: &Webview, bounds: Bounds) -> tauri::Result<()> {
    webview.set_position(LogicalPosition::new(bounds.x, bounds.y))?;
    webview.set_size(LogicalSize::new(
        bounds.width.max(1.0),
        bounds.height.max(1.0),
    ))
}

/// Move/resize an embedded web tab.
#[tauri::command]
pub fn web_embed_bounds(label: String, bounds: Bounds, app: AppHandle) -> AppResult<()> {
    place(&embedded(&app, &label)?, bounds).map_err(|err| AppError::Io(err.to_string()))
}

/// Show or hide an embedded web tab (tab switches, dialogs over it).
#[tauri::command]
pub fn web_embed_visible(label: String, visible: bool, app: AppHandle) -> AppResult<()> {
    let webview = embedded(&app, &label)?;
    if visible {
        webview.show()
    } else {
        webview.hide()
    }
    .map_err(|err| AppError::Io(err.to_string()))
}

/// Leave the areas of open menus to the app's own page, so that they show over
/// a web tab that stays visible. `bounds` is the tab's area; all in CSS pixels
/// with the page's pixel ratio `scale`. No holes: no menu is open. Only on
/// Windows; elsewhere the page hides the tab under a menu.
#[tauri::command]
pub fn web_embed_holes(
    label: String,
    bounds: Bounds,
    holes: Vec<Bounds>,
    scale: f64,
    app: AppHandle,
) -> AppResult<()> {
    let webview = embedded(&app, &label)?;
    #[cfg(windows)]
    webview
        .with_webview(move |platform| cut_holes(&platform, bounds, &holes, scale))
        .map_err(|err| AppError::Io(err.to_string()))?;
    #[cfg(not(windows))]
    let _ = (webview, bounds, holes, scale);
    Ok(())
}

/// Runs on the UI thread.
#[cfg(windows)]
fn cut_holes(
    platform: &tauri::webview::PlatformWebview,
    bounds: Bounds,
    holes: &[Bounds],
    scale: f64,
) {
    use rustremote_proto_rdp::mstscax::{shape_window, PixelRect};

    let pixels = |b: &Bounds| PixelRect::from_logical(b.x, b.y, b.width, b.height, scale);
    let area = pixels(&bounds);
    let cut: Vec<PixelRect> = holes
        .iter()
        .filter_map(|hole| area.cut_out(&pixels(hole)))
        .collect();
    let mut hwnd = windows::Win32::Foundation::HWND::default();
    // SAFETY: the controller is alive while this closure runs on its thread;
    // it writes the handle of the window that holds the web tab.
    let found = unsafe { platform.controller().ParentWindow(&mut hwnd) };
    if found.is_err() || !shape_window(hwnd, &area, &cut) {
        tracing::warn!("a web tab did not make room for a menu");
    }
}

/// Reload an embedded web tab.
#[tauri::command]
pub fn web_embed_reload(label: String, app: AppHandle) -> AppResult<()> {
    embedded(&app, &label)?
        .reload()
        .map_err(|err| AppError::Io(err.to_string()))
}

/// Close an embedded web tab. Closing an already closed tab is not an error.
#[tauri::command]
pub async fn web_embed_close(
    label: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let mut tabs = state.web_tabs().lock().await;
    tabs.open.remove(&label);
    if embedded(&app, &label).is_ok() {
        close_and_wait(&app, &label).await;
        focus_main(&app);
    }
    Ok(())
}

/// Build the login-form filler. Values are JSON-encoded, so they cannot break
/// out of the string literals. Returns `None` unless both a user name and a
/// password are known: a half-filled form could lock the account. With `hide`
/// the password stays dots, whatever the page does, and is taken out again.
///
/// The script looks at the address again by itself: the page may have changed
/// since the app saw it.
fn auto_login_script(
    url: &Url,
    username: Option<&str>,
    password: Option<&str>,
    hide: bool,
) -> Option<Zeroizing<String>> {
    let username = username.filter(|u| !u.trim().is_empty())?;
    let password = password.filter(|p| !p.is_empty())?;
    let user = Zeroizing::new(serde_json::to_string(username).ok()?);
    let pass = Zeroizing::new(serde_json::to_string(password).ok()?);
    let origin = serde_json::to_string(&url.origin().ascii_serialization()).ok()?;
    let mut script = Zeroizing::new(String::with_capacity(
        AUTO_LOGIN_JS.len() + origin.len() + user.len() + pass.len() + 16,
    ));
    script.push('(');
    script.push_str(AUTO_LOGIN_JS.trim_end());
    script.push_str(")(");
    script.push_str(&origin);
    script.push(',');
    script.push_str(&user);
    script.push(',');
    script.push_str(&pass);
    script.push_str(if hide { ",true);" } else { ",false);" });
    Some(script)
}

/// Finds the login form, fills it in and submits it, at most once per browser
/// session and host, so that a wrong password locks no account.
const AUTO_LOGIN_JS: &str = include_str!("web_login.js");

#[cfg(test)]
mod tests {
    use super::{auto_login_script, profile_dir, profile_name, web_url, WebTabs, EMBED_PREFIX};
    use std::path::Path;

    #[test]
    fn auto_login_script_escapes_values_and_needs_user_and_password() {
        let url = web_url("10.0.0.1", 8443).unwrap();
        assert!(auto_login_script(&url, Some("admin"), None, false).is_none());
        assert!(auto_login_script(&url, Some("admin"), Some(""), false).is_none());
        assert!(auto_login_script(&url, None, Some("pw"), false).is_none());
        assert!(auto_login_script(&url, Some(" "), Some("pw"), false).is_none());
        let script =
            auto_login_script(&url, Some("ad\"min"), Some("p\"); alert(1); //"), true).unwrap();
        assert!(
            script.ends_with(r#")("https://10.0.0.1:8443","ad\"min","p\"); alert(1); //",true);"#)
        );
    }

    #[test]
    fn urls_default_to_https_and_keep_ports() {
        assert_eq!(
            web_url("10.0.0.1", 443).unwrap().as_str(),
            "https://10.0.0.1/"
        );
        assert_eq!(
            web_url("10.0.0.1", 8443).unwrap().as_str(),
            "https://10.0.0.1:8443/"
        );
        assert_eq!(
            web_url("http://router.lan/admin", 443).unwrap().as_str(),
            "http://router.lan/admin"
        );
        assert!(web_url("file:///etc/passwd", 443).is_err());
        assert!(web_url("javascript:alert(1)", 443).is_err());
    }

    #[test]
    fn profiles_are_per_origin_and_cert_mode() {
        let a = web_url("https://a.lan:8443/x", 443).unwrap();
        let b = web_url("https://a.lan:8443/y", 443).unwrap();
        assert_eq!(profile_name(&a, false), profile_name(&b, false));
        assert_ne!(profile_name(&a, false), profile_name(&a, true));
        let other_port = web_url("https://a.lan:9443", 443).unwrap();
        assert_ne!(profile_name(&a, false), profile_name(&other_port, false));
        // Pinned: a different name would drop the cookies of existing profiles.
        assert_eq!(profile_name(&a, false), "00b80f75f3859527_tls");
        assert!(profile_name(&a, true).ends_with("_insecure"));
        // Never the main window's own data folder.
        let root = Path::new("data");
        assert_eq!(
            profile_dir(root, &a, false).parent(),
            Some(root.join("web-profiles").as_path())
        );
    }

    #[test]
    fn reopening_a_connection_replaces_its_old_webview() {
        let mut tabs = WebTabs::default();
        let (a, b, adhoc) = (
            WebTabs::new_label(),
            WebTabs::new_label(),
            WebTabs::new_label(),
        );
        assert!(a.starts_with(EMBED_PREFIX) && a != b);
        tabs.open.insert(a.clone(), Some("node-1".into()));
        tabs.open.insert(b.clone(), Some("node-2".into()));
        tabs.open.insert(adhoc.clone(), None);
        assert_eq!(tabs.take_owner(Some("node-1")), vec![a]);
        assert!(tabs.take_owner(Some("node-1")).is_empty());
        assert!(tabs.take_owner(None).is_empty());
        assert!(tabs.open.contains_key(&b) && tabs.open.contains_key(&adhoc));
    }
}
