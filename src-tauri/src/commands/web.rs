//! Web connections: embedded child webviews inside the main window's tab
//! area, or external Chrome `--app=` windows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use rustremote_core::address::is_this_computer;
use rustremote_core::protocol::WebEngine;
use rustremote_core::{NodeId, Protocol};
use rustremote_proto_ssh::SocksProxy;
use rustremote_storage::Vault;
use serde::Serialize;
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, State, Url, Webview, WebviewBuilder,
    WebviewUrl,
};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};
use crate::jump::{Asking, Route};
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
///
/// Behind another jump server the same address is another computer, and its proxy
/// is one of the switches: `via` is part of the name too.
fn profile_name(url: &Url, ignore_cert: bool, via: Option<NodeId>) -> String {
    let origin = url.origin().ascii_serialization();
    // FNV-1a: must stay the same across releases, or saved logins are lost.
    let hash = origin.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let mode = if ignore_cert { "insecure" } else { "tls" };
    match via {
        Some(via) => format!("{hash:016x}_{mode}_{}", via.0.simple()),
        None => format!("{hash:016x}_{mode}"),
    }
}

/// Data folder of an embedded web tab, never the main window's own folder.
fn profile_dir(app_data: &Path, url: &Url, ignore_cert: bool, via: Option<NodeId>) -> PathBuf {
    app_data
        .join("web-profiles")
        .join(profile_name(url, ignore_cert, via))
}

/// The same for macOS, where a web tab has no folder but a store with a number.
#[cfg(any(target_os = "macos", test))]
fn store_identifier(profile: &Path) -> [u8; 16] {
    use sha2::{Digest as _, Sha256};

    let name = profile.file_name().unwrap_or_default().to_string_lossy();
    let digest: [u8; 32] = Sha256::digest(name.as_bytes()).into();
    std::array::from_fn(|i| digest[i])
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
    } else if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME").map(|home| Path::new(&home).join("Applications"));
        for folder in [Some(PathBuf::from("/Applications")), home]
            .into_iter()
            .flatten()
        {
            for name in ["Google Chrome", "Microsoft Edge", "Chromium"] {
                out.push(folder.join(format!("{name}.app/Contents/MacOS/{name}")));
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

/// Switches that send a browser through the proxy on `port`, also for pages of
/// the jump server itself (`localhost`), which browsers leave out otherwise.
fn proxy_switches(port: u16) -> [String; 2] {
    [
        format!("--proxy-server=socks5://127.0.0.1:{port}"),
        "--proxy-bypass-list=<-loopback>".to_owned(),
    ]
}

/// `proxy` stays open as long as the browser runs.
fn launch_chrome(
    url: &Url,
    ignore_cert: bool,
    profile_dir: &Path,
    proxy: Option<Arc<SocksProxy>>,
) -> AppResult<String> {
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
    if let Some(proxy) = &proxy {
        cmd.args(proxy_switches(proxy.port()));
    }
    let mut child = cmd.spawn().map_err(|err| AppError::Io(err.to_string()))?;
    if proxy.is_some() {
        std::thread::spawn(move || {
            let _ = child.wait();
            drop(proxy);
        });
    }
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

/// Why others on the way to a page could read the login it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Exposed {
    /// `http://` over a network: nothing is encrypted.
    Http,
    /// Any certificate is accepted, so nobody knows whose page it is.
    Certificate,
}

impl Exposed {
    fn of(url: &Url, ignore_cert: bool) -> Option<Self> {
        if url.host_str().is_some_and(is_this_computer) {
            None
        } else if url.scheme() == "http" {
            Some(Self::Http)
        } else {
            ignore_cert.then_some(Self::Certificate)
        }
    }

    /// Where the vault keeps that the person agreed: among the trusted servers,
    /// which nobody can change in the file unseen.
    fn entry(self, url: &Url) -> (String, u16, &'static str) {
        let host = format!("web:{}", url.host_str().unwrap_or_default());
        let how = match self {
            Self::Http => "login over http",
            Self::Certificate => "login without certificate check",
        };
        (host, url.port_or_known_default().unwrap_or_default(), how)
    }

    fn agreed(self, vault: &Vault, url: &Url) -> AppResult<bool> {
        let (host, port, how) = self.entry(url);
        Ok(vault.known_host(&host, port)?.as_deref() == Some(how))
    }

    fn agree(self, vault: &Vault, url: &Url) -> AppResult<()> {
        let (host, port, how) = self.entry(url);
        Ok(vault.trust_host(&host, port, how)?)
    }
}

/// What a web tab does about the login of its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "exposed", rename_all = "camelCase")]
pub enum PageLogin {
    /// The person types it.
    ByHand,
    /// It is filled in; the tab shows if somebody could read it.
    Filled(Option<Exposed>),
    /// Somebody could read it, and nobody has agreed to that yet: the tab asks.
    Ask(Exposed),
}

impl PageLogin {
    fn decide(auto_login: bool, exposed: Option<Exposed>, agreed: bool) -> Self {
        match exposed {
            _ if !auto_login => Self::ByHand,
            Some(exposed) if !agreed => Self::Ask(exposed),
            exposed => Self::Filled(exposed),
        }
    }
}

/// An embedded web tab, see [`web_embed_open`].
#[derive(Debug, Serialize)]
pub struct WebTab {
    label: String,
    login: PageLogin,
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
            program: open_external(&app, ep, &state).await?,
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
    open_external(&app, ep, &state).await
}

async fn open_external(app: &AppHandle, ep: Endpoint, state: &AppState) -> AppResult<String> {
    let url = web_url(&ep.host, ep.port)?;
    let route = ep.route?;
    let via = route.last();
    let proxy = proxy_for(route, state).await?;
    let dir = profile_root(app)?
        .join("chrome-profiles")
        .join(profile_name(&url, ep.web_ignore_cert_errors, via));
    launch_chrome(&url, ep.web_ignore_cert_errors, &dir, proxy)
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
#[derive(Default)]
pub struct WebTabs {
    /// Label -> saved connection it shows (`None` for Quick Connect).
    open: HashMap<String, Option<String>>,
    /// Label -> what it needs to get there through a jump server.
    ways: HashMap<String, Way>,
}

/// A tab behind a jump server.
struct Way {
    target: TargetDto,
    proxy: Arc<SocksProxy>,
}

/// The proxy of each jump server, and the port it had: tabs with one profile
/// must share it, and one that is opened again should find it unchanged.
#[derive(Default)]
pub struct Proxies(HashMap<NodeId, (u16, Weak<SocksProxy>)>);

/// Connect to the jump servers of a page and open the proxy a browser gets there
/// with; `None` = the page is reached directly.
async fn proxy_for(route: Route, state: &AppState) -> AppResult<Option<Arc<SocksProxy>>> {
    let Some(jump) = route.last() else {
        return Ok(None);
    };
    let Some(via) = route.open(Asking::Person, state).await? else {
        return Ok(None);
    };
    let mut proxies = state.web_proxies().lock().await;
    let Proxies(known) = &mut *proxies;
    let (port, proxy) = known.get(&jump).cloned().unwrap_or_default();
    if let Some(proxy) = proxy.upgrade() {
        if proxy.is_lost() {
            proxy.renew(via.session);
        }
        return Ok(Some(proxy));
    }
    let proxy = Arc::new(SocksProxy::open(via.session, port).await?);
    known.insert(jump, (proxy.port(), Arc::downgrade(&proxy)));
    Ok(Some(proxy))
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
///
/// Where somebody on the way could read the login, it is filled in only if that
/// was turned on for this host or its folder, or if the person has agreed for this
/// address before or does now (`agree`).
#[tauri::command]
pub async fn web_embed_open(
    target: TargetDto,
    bounds: Bounds,
    login: Option<TypedLogin>,
    agree: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<WebTab> {
    let owner = match &target {
        TargetDto::Node { id, management } if *management => Some(format!("{id}/management")),
        TargetDto::Node { id, .. } => Some(id.clone()),
        TargetDto::Adhoc { .. } => None,
    };
    let saved = target.clone();
    let (mut ep, page_login) = with_vault(state.vault_slot(), move |vault| {
        // Without auto-login the page asks, not the app.
        let ep = if crate::target::resolve(vault, target.clone())?.web_auto_login {
            crate::target::resolve_with(vault, target, login)?
        } else {
            crate::target::resolve(vault, target)?
        };
        let ep = check_web(ep)?;
        let page_login = page_login(vault, &ep, agree)?;
        Ok((ep, page_login))
    })
    .await?;
    // Without the lock: a login to a jump server may wait for the person.
    let route = std::mem::replace(&mut ep.route, Ok(Route::default()))?;
    let jump = route.last();
    let way = proxy_for(route, &state).await?.map(|proxy| Way {
        target: saved,
        proxy,
    });
    let through = jump.zip(way.as_ref().map(|way| way.proxy.port()));
    let mut tabs = state.web_tabs().lock().await;
    for old in tabs.take_owner(owner.as_deref()) {
        close_and_wait(&app, &old).await;
        tabs.ways.remove(&old);
    }
    let mut attempt = 0;
    loop {
        let label = WebTabs::new_label();
        match add_webview(&app, &label, &ep, through, page_login, bounds) {
            Ok(()) => {
                tabs.open.insert(label.clone(), owner);
                if let Some(way) = way {
                    tabs.ways.insert(label.clone(), way);
                }
                return Ok(WebTab {
                    label,
                    login: page_login,
                });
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

fn page_login(vault: &Vault, ep: &Endpoint, agree: bool) -> AppResult<PageLogin> {
    let url = web_url(&ep.host, ep.port)?;
    // Only WebView2 is told to accept every certificate.
    let exposed = Exposed::of(&url, ep.web_ignore_cert_errors && cfg!(windows));
    let auto_login = ep.web_auto_login && !ep.no_username() && !ep.no_password();
    let agreed = match exposed {
        Some(exposed) if auto_login && !ep.web_login_chosen => {
            if agree {
                exposed.agree(vault, &url)?;
            }
            exposed.agreed(vault, &url)?
        }
        _ => true,
    };
    Ok(PageLogin::decide(auto_login, exposed, agreed))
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
    through: Option<(NodeId, u16)>,
    login: PageLogin,
    bounds: Bounds,
) -> Result<(), AddError> {
    let url = web_url(&ep.host, ep.port)?;
    let profile = profile_dir(
        &profile_root(app)?,
        &url,
        ep.web_ignore_cert_errors,
        through.map(|(jump, _)| jump),
    );
    #[cfg(target_os = "macos")]
    let store = store_identifier(&profile);
    let mut builder = WebviewBuilder::new(label, WebviewUrl::External(url.clone()))
        .data_directory(profile)
        .on_navigation(|url| !crate::web_popup::is_own(url))
        .on_new_window(crate::web_popup::handler(
            app.clone(),
            label.to_owned(),
            url.host_str().unwrap_or_default().to_owned(),
        ));
    #[cfg(windows)]
    if ep.web_ignore_cert_errors || through.is_some() {
        // With switches of our own wry leaves out the one for its proxy setting.
        let mut args = WEBVIEW2_DEFAULT_ARGS.to_owned();
        if ep.web_ignore_cert_errors {
            args.push_str(" --ignore-certificate-errors");
        }
        for switch in through.iter().flat_map(|(_, port)| proxy_switches(*port)) {
            args.push(' ');
            args.push_str(&switch);
        }
        builder = builder.additional_browser_args(&args);
    }
    // macOS takes no folder. Without a store of its own, the tab would share its
    // logins and its proxy with every other page of the app.
    #[cfg(target_os = "macos")]
    {
        builder = builder.profile_identifier(store);
    }
    #[cfg(not(windows))]
    if let Some((_, port)) = through {
        let proxy = Url::parse(&format!("socks5://127.0.0.1:{port}"));
        builder = builder.proxy_url(proxy.map_err(|_| AppError::Invalid("proxy".into()))?);
    }
    if ep.hidden {
        // The page would show what is in its password field.
        builder = builder.devtools(false);
    }
    if matches!(login, PageLogin::Filled(_)) {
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

/// Reload an embedded web tab; connects to its jump server again if that is gone.
#[tauri::command]
pub async fn web_embed_reload(
    label: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let tabs = state.web_tabs().lock().await;
    let way = tabs.ways.get(&label).filter(|way| way.proxy.is_lost());
    let lost = way.map(|way| way.target.clone());
    drop(tabs);
    if let Some(target) = lost {
        let route = with_vault(state.vault_slot(), move |vault| {
            crate::target::resolve(vault, target)?.route
        });
        // The tab holds the proxy, which gets the new connection.
        proxy_for(route.await?, &state).await?;
    }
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
    tabs.ways.remove(&label);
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
    use super::{
        auto_login_script, profile_dir, profile_name, store_identifier, web_url, Exposed,
        PageLogin, WebTabs, EMBED_PREFIX,
    };
    use rustremote_core::NodeId;
    use rustremote_storage::Vault;
    use std::path::Path;

    #[test]
    fn stores_of_macos_differ_as_the_folders_do() {
        let store = |address: &str, via| {
            let url = tauri::Url::parse(address).unwrap();
            store_identifier(&profile_dir(Path::new("/data"), &url, false, via))
        };
        let jump = Some(NodeId::new());
        assert_eq!(
            store("https://a.example/x", None),
            store("https://a.example/", None)
        );
        assert_ne!(
            store("https://a.example", None),
            store("https://b.example", None)
        );
        assert_ne!(
            store("https://a.example", None),
            store("https://a.example", jump)
        );
    }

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
    fn a_login_somebody_could_read_waits_for_the_person() {
        let of = |url: &str, ignore_cert| Exposed::of(&web_url(url, 443).unwrap(), ignore_cert);
        assert_eq!(of("http://192.0.2.7", false), Some(Exposed::Http));
        assert_eq!(of("http://192.0.2.7", true), Some(Exposed::Http));
        assert_eq!(of("https://192.0.2.7", true), Some(Exposed::Certificate));
        assert_eq!(of("https://192.0.2.7", false), None);
        // A port forwarded through SSH.
        assert_eq!(of("http://127.0.0.1:8080", true), None);
        assert_eq!(of("http://[::1]:8080", false), None);

        for exposed in [Exposed::Http, Exposed::Certificate] {
            let decide = |auto, agreed| PageLogin::decide(auto, Some(exposed), agreed);
            assert_eq!(decide(true, false), PageLogin::Ask(exposed));
            assert_eq!(decide(true, true), PageLogin::Filled(Some(exposed)));
            assert_eq!(decide(false, true), PageLogin::ByHand);
        }
        assert_eq!(
            PageLogin::decide(true, None, false),
            PageLogin::Filled(None)
        );
    }

    #[test]
    fn agreeing_counts_for_one_address_and_one_reason() {
        let vault = Vault::open_in_memory().unwrap();
        let url = |text: &str| web_url(text, 443).unwrap();
        let page = url("http://192.0.2.7/login");
        assert!(!Exposed::Http.agreed(&vault, &page).unwrap());
        Exposed::Http.agree(&vault, &page).unwrap();
        assert!(Exposed::Http.agreed(&vault, &page).unwrap());
        assert!(Exposed::Http
            .agreed(&vault, &url("http://192.0.2.7/other"))
            .unwrap());
        for other in ["http://192.0.2.7:8080", "http://192.0.2.8"] {
            assert!(!Exposed::Http.agreed(&vault, &url(other)).unwrap());
        }
        assert!(!Exposed::Certificate.agreed(&vault, &page).unwrap());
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
        assert_eq!(profile_name(&a, false, None), profile_name(&b, false, None));
        assert_ne!(profile_name(&a, false, None), profile_name(&a, true, None));
        let other_port = web_url("https://a.lan:9443", 443).unwrap();
        assert_ne!(
            profile_name(&a, false, None),
            profile_name(&other_port, false, None)
        );
        // Pinned: a different name would drop the cookies of existing profiles.
        assert_eq!(profile_name(&a, false, None), "00b80f75f3859527_tls");
        assert!(profile_name(&a, true, None).ends_with("_insecure"));
        let (one, two) = (NodeId::new(), NodeId::new());
        let behind = profile_name(&a, false, Some(one));
        assert_eq!(behind, profile_name(&b, false, Some(one)));
        assert_ne!(behind, profile_name(&a, false, Some(two)));
        assert!(behind.starts_with("00b80f75f3859527_tls_"));
        // Never the main window's own data folder.
        let root = Path::new("data");
        assert_eq!(
            profile_dir(root, &a, false, None).parent(),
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
