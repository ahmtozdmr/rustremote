//! RDP tabs drawn by the Windows RDP control (`mstscax.dll`).
//!
//! The control is a native child window of the main window. It lives on the
//! UI thread: every step that touches it is queued there, and opening and
//! closing are serialised by the lock around [`NativeTabs`], so a quick tab
//! switch or reconnect never leaves a window behind.

use std::collections::HashMap;

use rustremote_proto_rdp::mstscax::MstscEvent;
use rustremote_proto_rdp::RdpConnectConfig;
use rustremote_proto_ssh::Relay;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::commands::web::Bounds;
use crate::error::{AppError, AppResult};
use crate::jump::Via;
use crate::state::{with_vault, AppState};
use crate::target::{TargetDto, TypedLogin};

/// Open native RDP tabs. Its lock is held while one is created or closed.
#[derive(Default)]
pub struct NativeTabs {
    /// Tab id -> saved connection it shows (`None` for Quick Connect).
    open: HashMap<Uuid, Option<String>>,
    /// Ways through a jump server; they stay until the control has said goodbye.
    ways: HashMap<Uuid, Relay>,
}

impl NativeTabs {
    /// Forget and return the tabs that still show `owner`.
    fn take_owner(&mut self, owner: Option<&str>) -> Vec<Uuid> {
        let Some(owner) = owner else {
            return Vec::new();
        };
        let old: Vec<Uuid> = self
            .open
            .iter()
            .filter(|(_, o)| o.as_deref() == Some(owner))
            .map(|(id, _)| *id)
            .collect();
        for id in &old {
            self.open.remove(id);
        }
        old
    }

    async fn close(&mut self, app: &AppHandle, ids: Vec<Uuid>) {
        imp::close(app, ids.clone()).await;
        for id in ids {
            self.ways.remove(&id);
        }
    }

    /// Forget and return every tab.
    fn take_all(&mut self) -> Vec<Uuid> {
        self.open.drain().map(|(id, _)| id).collect()
    }
}

/// A native RDP tab that started connecting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeOpened {
    /// Id for the other `native_rdp_*` commands.
    pub id: String,
    /// Name of the control class in use (shows the control's version).
    pub control: String,
    /// Width of the requested remote desktop.
    pub width: u32,
    /// Height of the requested remote desktop.
    pub height: u32,
}

/// Where a native RDP tab is drawn.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
// Only the Windows implementation reads it.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Placement {
    /// Area in CSS pixels of the main window's page.
    pub bounds: Bounds,
    /// The page's device pixel ratio.
    pub scale: f64,
    /// Whether the tab is on screen (not covered by a menu or dialog).
    pub visible: bool,
}

/// Whether this build can host the Windows RDP control.
pub const AVAILABLE: bool = cfg!(windows);

fn parse_id(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::Invalid("not a native RDP tab".into()))
}

/// Open the connection in a native child window over `placement`.
///
/// The password comes from the vault, or from the one-time `login` typed at
/// the prompt; it is handed to the control in memory and never stored or
/// logged. A tab that still shows the same saved connection is closed first.
#[tauri::command]
pub async fn native_rdp_open(
    target: TargetDto,
    placement: Placement,
    login: Option<TypedLogin>,
    on_event: Channel<MstscEvent>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<NativeOpened> {
    let owner = owner_of(&target);
    let ready = crate::commands::display::rdp_config(target, login, &state).await?;
    let mut tabs = state.native_tabs().lock().await;
    open_locked(&mut tabs, owner, ready, placement, on_event, &app, &state).await
}

/// Close tab `id` and open the connection again in its place, as one step.
#[tauri::command]
pub async fn native_rdp_reconnect(
    id: String,
    target: TargetDto,
    placement: Placement,
    login: Option<TypedLogin>,
    on_event: Channel<MstscEvent>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<NativeOpened> {
    let owner = owner_of(&target);
    let ready = crate::commands::display::rdp_config(target, login, &state).await;
    let mut tabs = state.native_tabs().lock().await;
    if let Ok(old) = parse_id(&id) {
        if tabs.open.remove(&old).is_some() {
            tabs.close(&app, vec![old]).await;
        }
    }
    open_locked(&mut tabs, owner, ready?, placement, on_event, &app, &state).await
}

/// The saved connection a tab shows.
fn owner_of(target: &TargetDto) -> Option<String> {
    match target {
        TargetDto::Node { id, .. } => Some(id.clone()),
        TargetDto::Adhoc { .. } => None,
    }
}

/// `ready` is looked up without the lock: a login to a jump server may wait for
/// the person.
async fn open_locked(
    tabs: &mut NativeTabs,
    owner: Option<String>,
    ready: (RdpConnectConfig, Option<Via>),
    placement: Placement,
    on_event: Channel<MstscEvent>,
    app: &AppHandle,
    state: &State<'_, AppState>,
) -> AppResult<NativeOpened> {
    let (mut config, via) = ready;
    // The control must not open its own credential dialog over the app.
    crate::commands::display::require_login(&config)?;
    // One session per saved connection.
    let old = tabs.take_owner(owner.as_deref());
    if !old.is_empty() {
        tabs.close(app, old).await;
    }
    let way = crate::commands::display::way_for_windows(&mut config, via).await?;
    let id = Uuid::new_v4();
    let opened = imp::open(app, id, config, placement, on_event).await?;
    if let Some(way) = way {
        tabs.ways.insert(id, way);
    }
    // Locked meanwhile: nobody would see it any more. `close_all` waits for `tabs`.
    if !with_vault(state.vault_slot(), |vault| Ok(vault.is_unlocked())).await? {
        tabs.close(app, vec![id]).await;
        return Err(AppError::VaultClosed);
    }
    tabs.open.insert(id, owner);
    Ok(opened)
}

/// Move the tab's window; with `fit` also ask the server for a desktop of the
/// new size. Returns that size when the server was asked.
#[tauri::command]
pub async fn native_rdp_resize(
    id: String,
    placement: Placement,
    fit: bool,
    app: AppHandle,
) -> AppResult<Option<(u32, u32)>> {
    imp::resize(&app, parse_id(&id)?, placement, fit).await
}

/// Show the tab's window above the page or hide it; `focus` also gives the
/// keyboard to the remote session.
#[tauri::command]
pub async fn native_rdp_set_visible(
    id: String,
    visible: bool,
    focus: bool,
    app: AppHandle,
) -> AppResult<()> {
    imp::set_visible(&app, parse_id(&id)?, visible, focus).await
}

/// Leave the areas of open menus to the page, so that they show over the
/// picture (CSS pixels, `scale` as in [`Placement`]). Empty: no menu is open.
#[tauri::command]
pub async fn native_rdp_set_holes(
    id: String,
    holes: Vec<Bounds>,
    scale: f64,
    app: AppHandle,
) -> AppResult<()> {
    imp::set_holes(&app, parse_id(&id)?, holes, scale).await
}

/// Disconnect and remove the tab's window.
#[tauri::command]
pub async fn native_rdp_close(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let id = parse_id(&id)?;
    let mut tabs = state.native_tabs().lock().await;
    tabs.open.remove(&id);
    tabs.close(&app, vec![id]).await;
    Ok(())
}

/// Close every native RDP tab (vault lock).
pub async fn close_all(app: &AppHandle, state: &AppState) {
    let mut tabs = state.native_tabs().lock().await;
    let all = tabs.take_all();
    if !all.is_empty() {
        tabs.close(app, all).await;
    }
}

/// Close every native RDP tab right now; for the UI thread when the main
/// window goes away.
pub fn close_all_now() {
    imp::close_all_now();
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::mem::ManuallyDrop;
    use std::time::Duration;

    use rustremote_proto_rdp::mstscax::{MstscConfig, MstscEvent, MstscHost, PixelRect};
    use rustremote_proto_rdp::RdpConnectConfig;
    use tauri::ipc::Channel;
    use tauri::{AppHandle, Manager};
    use uuid::Uuid;

    use super::{Bounds, NativeOpened, Placement};
    use crate::error::{AppError, AppResult};

    /// How long a command waits for the UI thread.
    const UI_TIMEOUT: Duration = Duration::from_secs(20);

    enum Slot {
        /// Ready for the next call.
        Idle(MstscHost),
        /// A call is inside the control, which may run other queued UI work
        /// meanwhile. A close that arrives then is carried out afterwards.
        Busy { close: bool },
    }

    thread_local! {
        /// The UI thread's controls. Never dropped: at process exit COM is
        /// already gone, and the system frees the windows.
        static HOSTS: RefCell<ManuallyDrop<HashMap<Uuid, Slot>>> =
            RefCell::new(ManuallyDrop::new(HashMap::new()));
    }

    fn pixels(b: Bounds, scale: f64) -> PixelRect {
        PixelRect::from_logical(b.x, b.y, b.width, b.height, scale)
    }

    fn rect_of(placement: Placement) -> PixelRect {
        pixels(placement.bounds, placement.scale)
    }

    /// Run `f` with tab `id`'s control. The control is taken out of the map
    /// meanwhile, so re-entrant calls cannot reach it twice.
    fn with_host<T>(id: Uuid, f: impl FnOnce(&MstscHost) -> T) -> AppResult<T> {
        let taken = HOSTS.with(|hosts| {
            let mut hosts = hosts.borrow_mut();
            match hosts.get_mut(&id) {
                Some(slot @ Slot::Idle(_)) => {
                    match std::mem::replace(slot, Slot::Busy { close: false }) {
                        Slot::Idle(host) => Some(host),
                        Slot::Busy { .. } => None,
                    }
                }
                _ => None,
            }
        });
        let Some(host) = taken else {
            return Err(AppError::SessionNotFound);
        };
        let out = f(&host);
        let close = HOSTS.with(|hosts| {
            let mut hosts = hosts.borrow_mut();
            match hosts.get(&id) {
                Some(Slot::Busy { close: false }) => {
                    hosts.insert(id, Slot::Idle(host));
                    None
                }
                _ => {
                    hosts.remove(&id);
                    Some(host)
                }
            }
        });
        if let Some(host) = close {
            host.close();
        }
        Ok(out)
    }

    fn close_now(id: Uuid) {
        let host = HOSTS.with(|hosts| {
            let mut hosts = hosts.borrow_mut();
            match hosts.get_mut(&id) {
                Some(Slot::Busy { close }) => {
                    *close = true;
                    None
                }
                Some(Slot::Idle(_)) => match hosts.remove(&id) {
                    Some(Slot::Idle(host)) => Some(host),
                    _ => None,
                },
                None => None,
            }
        });
        if let Some(host) = host {
            host.close();
        }
    }

    pub(super) fn close_all_now() {
        let ids: Vec<Uuid> = HOSTS.with(|hosts| hosts.borrow().keys().copied().collect());
        for id in ids {
            close_now(id);
        }
    }

    /// Run `f` on the UI thread and wait for its result.
    async fn on_main<T: Send + 'static>(
        app: &AppHandle,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> AppResult<T> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(f());
        })
        .map_err(|err| AppError::Io(err.to_string()))?;
        match tokio::time::timeout(UI_TIMEOUT, rx).await {
            Ok(Ok(value)) => Ok(value),
            _ => Err(AppError::Io("the window did not answer".into())),
        }
    }

    fn log_event(id: Uuid, event: &MstscEvent) {
        match event {
            MstscEvent::Connected => tracing::info!("native rdp {id}: connected"),
            MstscEvent::LoginComplete => tracing::info!("native rdp {id}: logged on"),
            MstscEvent::Disconnected { reason, kind, text } => {
                tracing::info!(
                    "native rdp {id}: disconnected, reason {reason} ({kind:?}): {}",
                    text.as_deref().unwrap_or("no text")
                );
            }
            MstscEvent::FatalError { code } => {
                tracing::error!("native rdp {id}: fatal error {code}");
            }
            MstscEvent::CertificateQuestion { open } => {
                tracing::info!(
                    "native rdp {id}: Windows question about the certificate {}",
                    if *open { "opened" } else { "closed" }
                );
            }
            MstscEvent::Connecting | MstscEvent::DesktopSize { .. } => {}
        }
    }

    pub(super) async fn open(
        app: &AppHandle,
        id: Uuid,
        config: RdpConnectConfig,
        placement: Placement,
        on_event: Channel<MstscEvent>,
    ) -> AppResult<NativeOpened> {
        // Not `get_webview_window`: it finds nothing while a web tab is open,
        // because the window then holds more than one webview.
        let window = app
            .get_window("main")
            .ok_or_else(|| AppError::Io("the main window is gone".into()))?;
        let config = MstscConfig::from(&config);
        let endpoint = format!("{}:{}", config.server, config.port);
        let (tx, rx) = tokio::sync::oneshot::channel::<AppResult<NativeOpened>>();
        let ui_window = window.clone();
        let queued = window.run_on_main_thread(move || {
            let result = open_now(&ui_window, id, &config, placement, on_event);
            if tx.send(result).is_err() {
                // Nobody waits for this tab any more.
                close_now(id);
            }
        });
        if let Err(err) = queued {
            return Err(AppError::Io(err.to_string()));
        }
        // Dropping `rx` on a timeout makes the queued step clean up after itself.
        let result = match tokio::time::timeout(UI_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            _ => Err(AppError::Io("the window did not answer".into())),
        };
        match &result {
            Ok(opened) => tracing::info!(
                "native rdp {id}: {} to {endpoint}, {}x{}",
                opened.control,
                opened.width,
                opened.height
            ),
            Err(err) => tracing::error!("native rdp {id}: opening {endpoint} failed: {err}"),
        }
        result
    }

    fn open_now(
        window: &tauri::Window,
        id: Uuid,
        config: &MstscConfig,
        placement: Placement,
        on_event: Channel<MstscEvent>,
    ) -> AppResult<NativeOpened> {
        let parent = window
            .hwnd()
            .map_err(|err| AppError::Io(err.to_string()))?
            .0 as isize;
        let rect = rect_of(placement);
        let (width, height) = config.fixed_size.unwrap_or_else(|| rect.desktop_size());
        let handler = Box::new(move |event: MstscEvent| {
            log_event(id, &event);
            let _ = on_event.send(event);
        });
        let host = MstscHost::open(parent, rect, placement.visible, config, handler)?;
        let control = host.control_class().to_owned();
        HOSTS.with(|hosts| hosts.borrow_mut().insert(id, Slot::Idle(host)));
        Ok(NativeOpened {
            id: id.to_string(),
            control,
            width,
            height,
        })
    }

    pub(super) async fn resize(
        app: &AppHandle,
        id: Uuid,
        placement: Placement,
        fit: bool,
    ) -> AppResult<Option<(u32, u32)>> {
        on_main(app, move || {
            with_host(id, |host| {
                host.set_bounds(rect_of(placement));
                host.set_visible(placement.visible);
                if !fit {
                    return None;
                }
                let size = host.fit_session();
                tracing::info!(
                    "native rdp {id}: placed, server resize {}, {}",
                    if size.is_some() {
                        "asked"
                    } else {
                        "not available"
                    },
                    host.describe()
                );
                size
            })
        })
        .await?
    }

    pub(super) async fn set_visible(
        app: &AppHandle,
        id: Uuid,
        visible: bool,
        focus: bool,
    ) -> AppResult<()> {
        let page = app.get_webview("main");
        on_main(app, move || {
            let had_focus = with_host(id, |host| {
                let had_focus = host.has_focus();
                host.set_visible(visible);
                if visible && focus {
                    host.focus();
                }
                tracing::info!(
                    "native rdp {id}: {}, {}",
                    if visible { "shown" } else { "hidden" },
                    host.describe()
                );
                if visible {
                    tracing::info!("native rdp {id}: windows {}", host.describe_windows());
                }
                had_focus
            })?;
            if !visible && had_focus {
                // A hidden window cannot keep the keyboard.
                if let Some(page) = page {
                    let _ = page.set_focus();
                }
            }
            Ok(())
        })
        .await?
    }

    pub(super) async fn set_holes(
        app: &AppHandle,
        id: Uuid,
        holes: Vec<Bounds>,
        scale: f64,
    ) -> AppResult<()> {
        let page = app.get_webview("main");
        on_main(app, move || {
            let menu_open = !holes.is_empty();
            let had_focus = with_host(id, |host| {
                host.set_holes(holes.into_iter().map(|b| pixels(b, scale)).collect());
                host.has_focus()
            })?;
            if menu_open && had_focus {
                // Escape and the arrow keys belong to the menu.
                if let Some(page) = page {
                    let _ = page.set_focus();
                }
            }
            Ok(())
        })
        .await?
    }

    pub(super) async fn close(app: &AppHandle, ids: Vec<Uuid>) {
        let result = on_main(app, move || {
            for id in ids {
                close_now(id);
            }
        })
        .await;
        if let Err(err) = result {
            tracing::warn!("closing a native rdp tab failed: {err}");
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use rustremote_proto_rdp::mstscax::MstscEvent;
    use rustremote_proto_rdp::RdpConnectConfig;
    use tauri::ipc::Channel;
    use tauri::AppHandle;
    use uuid::Uuid;

    use super::{Bounds, NativeOpened, Placement};
    use crate::error::{AppError, AppResult};

    fn unsupported<T>() -> AppResult<T> {
        Err(AppError::Unsupported(
            "the Windows RDP control exists only on Windows".into(),
        ))
    }

    pub(super) async fn open(
        _app: &AppHandle,
        _id: Uuid,
        _config: RdpConnectConfig,
        _placement: Placement,
        _on_event: Channel<MstscEvent>,
    ) -> AppResult<NativeOpened> {
        unsupported()
    }

    pub(super) async fn resize(
        _app: &AppHandle,
        _id: Uuid,
        _placement: Placement,
        _fit: bool,
    ) -> AppResult<Option<(u32, u32)>> {
        unsupported()
    }

    pub(super) async fn set_visible(
        _app: &AppHandle,
        _id: Uuid,
        _visible: bool,
        _focus: bool,
    ) -> AppResult<()> {
        unsupported()
    }

    pub(super) async fn set_holes(
        _app: &AppHandle,
        _id: Uuid,
        _holes: Vec<Bounds>,
        _scale: f64,
    ) -> AppResult<()> {
        unsupported()
    }

    pub(super) async fn close(_app: &AppHandle, _ids: Vec<Uuid>) {}

    pub(super) fn close_all_now() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_connection_gives_up_its_older_tabs_only() {
        let mut tabs = NativeTabs::default();
        let (a, b, quick) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        tabs.open.insert(a, Some("node-1".into()));
        tabs.open.insert(b, Some("node-2".into()));
        tabs.open.insert(quick, None);

        assert!(tabs.take_owner(None).is_empty());
        assert_eq!(tabs.take_owner(Some("node-1")), vec![a]);
        assert!(tabs.take_owner(Some("node-1")).is_empty());
        assert_eq!(tabs.open.len(), 2);

        let mut rest = tabs.take_all();
        rest.sort();
        let mut expected = vec![b, quick];
        expected.sort();
        assert_eq!(rest, expected);
        assert!(tabs.open.is_empty());
    }

    #[test]
    fn tab_ids_must_be_uuids() {
        assert!(parse_id("not-an-id").is_err());
        let id = Uuid::new_v4();
        assert_eq!(parse_id(&id.to_string()).ok(), Some(id));
    }
}
