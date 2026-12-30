//! SSH tabs in a window of their own, for a second monitor.
//!
//! The tab stays in the main window's list; only its terminal is drawn in the
//! other window. What a terminal needs to go on there (the handover: its screen
//! as text and its session) is kept here while it is on its way. The output of
//! the session waits meanwhile, see [`crate::terminal_output`].

use std::collections::HashMap;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tauri::webview::Color;
use tauri::{
    AppHandle, Emitter as _, Manager as _, PhysicalPosition, PhysicalSize, State, WebviewUrl,
    WebviewWindowBuilder,
};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Prefix of the window labels; the capability `tabs` names it.
pub(crate) const PREFIX: &str = "tab-";
/// To the tab's window: title, theme, settings and so on have changed.
const PROPS_EVENT: &str = "tab-window-props";
/// To the main window: the tab comes back.
const BACK_EVENT: &str = "tab-window-back";
/// A window that shows nothing by then is given up; the tab stays where it was.
const START_LIMIT: Duration = Duration::from_secs(15);
/// Size in logical pixels.
const SIZE: (f64, f64) = (1000.0, 640.0);
const MIN_SIZE: (f64, f64) = (420.0, 260.0);
/// Offset between windows opened one after the other, in logical pixels.
const STEP: i32 = 32;
/// Same as the main window's, shown before the page is painted.
const BACKGROUND: Color = Color(5, 11, 22, 255);

/// A tab in a window of its own.
pub struct TabWindow {
    props: Value,
    handover: Option<Value>,
    /// Told once the window shows the terminal.
    ready: Option<oneshot::Sender<()>>,
}

/// Open tab windows by tab key.
pub type TabWindows = HashMap<Uuid, TabWindow>;

/// What a tab's window starts with.
#[derive(Serialize)]
pub struct TabWindowStart {
    key: Uuid,
    props: Value,
    /// `None` after the page was loaded again: the output so far is gone.
    handover: Option<Value>,
}

fn label(key: Uuid) -> String {
    format!("{PREFIX}{key}")
}

fn key_of(label: &str) -> Option<Uuid> {
    Uuid::parse_str(label.strip_prefix(PREFIX)?).ok()
}

fn parse_key(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::Invalid("bad tab key".into()))
}

fn window_error(err: tauri::Error) -> AppError {
    AppError::Io(err.to_string())
}

/// Tab key of the calling window.
fn own_key(webview: &tauri::Webview) -> AppResult<Uuid> {
    key_of(webview.label()).ok_or_else(|| AppError::Invalid("not the window of a tab".into()))
}

/// Rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl Rect {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && y >= self.y
            && x < self.x.saturating_add_unsigned(self.width)
            && y < self.y.saturating_add_unsigned(self.height)
    }
}

/// Part of a monitor that is not covered by the taskbar.
#[derive(Debug, Clone, Copy)]
struct Area {
    rect: Rect,
    scale: f64,
}

/// Where a new window goes: under the pointer after a drag, else on a monitor the
/// main window is not on, else in the middle of the only one. `open` counts the
/// windows that are there already. `None` if the system tells of no monitor.
fn place(
    areas: &[Area],
    main: Option<(i32, i32)>,
    pointer: Option<(i32, i32)>,
    open: usize,
) -> Option<Rect> {
    let on = |(x, y): (i32, i32)| areas.iter().position(|a| a.rect.contains(x, y));
    let dropped = pointer.and_then(|at| Some((on(at)?, at)));
    let home = main.and_then(on);
    let at = match (dropped, home) {
        (Some((area, _)), _) => area,
        (None, Some(home)) => (0..areas.len()).find(|i| *i != home).unwrap_or(home),
        (None, None) => 0,
    };
    let Area { rect: area, scale } = *areas.get(at)?;
    let pixels = |logical: f64| (logical * scale).round() as i32;
    let span = |wanted: f64, limit: u32| pixels(wanted).min((f64::from(limit) * 0.9) as i32);
    let (width, height) = (span(SIZE.0, area.width), span(SIZE.1, area.height));
    let (x, y) = match dropped {
        // The pointer holds the title bar.
        Some((_, (x, y))) => (x - width / 3, y - pixels(16.0)),
        None => {
            let step = pixels(f64::from(STEP * (open % 8) as i32));
            (
                area.x + (area.width as i32 - width) / 2 + step,
                area.y + (area.height as i32 - height) / 2 + step,
            )
        }
    };
    let right = area.x + area.width as i32 - width;
    let bottom = area.y + area.height as i32 - height;
    Some(Rect {
        x: x.clamp(area.x, right),
        y: y.clamp(area.y, bottom),
        width: width as u32,
        height: height as u32,
    })
}

/// [`place`] with the monitors and windows as they are now.
fn placement(app: &AppHandle, at_pointer: bool, open: usize) -> Option<Rect> {
    let areas: Vec<_> = app
        .available_monitors()
        .ok()?
        .iter()
        .map(|monitor| {
            let area = monitor.work_area();
            Area {
                rect: Rect {
                    x: area.position.x,
                    y: area.position.y,
                    width: area.size.width,
                    height: area.size.height,
                },
                scale: monitor.scale_factor(),
            }
        })
        .collect();
    // Its middle: a maximized window reaches a little over the edges.
    let main = app.get_window("main").and_then(|window| {
        let (at, size) = (window.outer_position().ok()?, window.outer_size().ok()?);
        Some((at.x + size.width as i32 / 2, at.y + size.height as i32 / 2))
    });
    let pointer = at_pointer
        .then(|| app.cursor_position().ok())
        .flatten()
        .map(|at| (at.x as i32, at.y as i32));
    place(&areas, main, pointer, open)
}

/// Build the window, hidden until its page has drawn the terminal.
fn build(
    app: &AppHandle,
    key: Uuid,
    title: &str,
    at: Option<Rect>,
) -> tauri::Result<tauri::WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, label(key), WebviewUrl::App("tab.html".into()))
        .title(title)
        .visible(false)
        .inner_size(SIZE.0, SIZE.1)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .background_color(BACKGROUND)
        // As in the main window: the page handles dropped files itself.
        .disable_drag_drop_handler()
        .build()?;
    if let Some(at) = at {
        window.set_position(PhysicalPosition::new(at.x, at.y))?;
        // After the move: another monitor may have another scale.
        window.set_size(PhysicalSize::new(at.width, at.height))?;
        window.set_position(PhysicalPosition::new(at.x, at.y))?;
    }
    Ok(window)
}

fn destroy(app: &AppHandle, key: Uuid) {
    if let Some(window) = app.get_window(&label(key)) {
        if let Err(err) = window.destroy() {
            tracing::warn!("closing the window of a tab failed: {err}");
        }
    }
}

/// Close the window of every tab without bringing the tabs back.
pub fn close_all(app: &AppHandle) {
    let open: Vec<_> = app
        .state::<AppState>()
        .tab_windows()
        .drain()
        .map(|(key, _)| key)
        .collect();
    for key in open {
        destroy(app, key);
    }
}

/// A window is gone. If it was a tab's and nobody here closed it, the tab comes back.
pub fn destroyed(app: &AppHandle, label: &str) {
    let Some(key) = key_of(label) else { return };
    if app.state::<AppState>().tab_windows().contains_key(&key) {
        let _ = app.emit_to("main", BACK_EVENT, key);
    }
}

/// Open a window for the tab `key` and hand its terminal over. Returns once the
/// window shows it; on an error there is no window, and the tab keeps its terminal.
#[tauri::command]
pub async fn tab_window_open(
    key: String,
    title: String,
    props: Value,
    handover: Value,
    at_pointer: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let key = parse_key(&key)?;
    let (ready, shown) = oneshot::channel();
    let open = {
        let mut windows = state.tab_windows();
        if windows.contains_key(&key) {
            return Err(AppError::Invalid("the tab has a window already".into()));
        }
        let open = windows.len();
        let window = TabWindow {
            props,
            handover: Some(handover),
            ready: Some(ready),
        };
        windows.insert(key, window);
        open
    };
    let result = match build(&app, key, &title, placement(&app, at_pointer, open)) {
        Ok(_) => match tokio::time::timeout(START_LIMIT, shown).await {
            Ok(Ok(())) => Ok(()),
            // Closed meanwhile, for example by locking the vault.
            Ok(Err(_)) => Err(AppError::SessionNotFound),
            Err(_) => Err(AppError::Io("the window did not start".into())),
        },
        Err(err) => Err(window_error(err)),
    };
    if let Err(err) = &result {
        tracing::warn!("a tab could not be moved to its own window: {err}");
        state.tab_windows().remove(&key);
        destroy(&app, key);
    }
    result
}

/// First call of a tab's window: what to show.
#[tauri::command]
pub fn tab_window_start(
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> AppResult<TabWindowStart> {
    let key = own_key(&webview)?;
    let mut windows = state.tab_windows();
    let window = windows.get_mut(&key).ok_or(AppError::SessionNotFound)?;
    Ok(TabWindowStart {
        key,
        props: window.props.clone(),
        handover: window.handover.take(),
    })
}

/// The window has drawn its terminal and can be seen.
#[tauri::command]
pub fn tab_window_ready(webview: tauri::Webview, state: State<'_, AppState>) -> AppResult<()> {
    let key = own_key(&webview)?;
    let ready = state
        .tab_windows()
        .get_mut(&key)
        .and_then(|window| window.ready.take());
    if let Some(ready) = ready {
        let window = webview.window();
        window.show().map_err(window_error)?;
        window.set_focus().map_err(window_error)?;
        let _ = ready.send(());
    }
    Ok(())
}

/// Title, theme, settings or state of the tab have changed.
#[tauri::command]
pub fn tab_window_update(
    key: String,
    title: String,
    props: Value,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let key = parse_key(&key)?;
    if let Some(window) = state.tab_windows().get_mut(&key) {
        window.props = props.clone();
    }
    if let Some(window) = app.get_window(&label(key)) {
        window.set_title(&title).map_err(window_error)?;
        app.emit_to(label(key), PROPS_EVENT, props)
            .map_err(window_error)?;
    }
    Ok(())
}

/// The window gives its terminal back to the main window, which then closes it.
#[tauri::command]
pub fn tab_window_return(
    handover: Option<Value>,
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let key = own_key(&webview)?;
    state
        .tab_windows()
        .get_mut(&key)
        .ok_or(AppError::SessionNotFound)?
        .handover = handover;
    app.emit_to("main", BACK_EVENT, key).map_err(window_error)
}

/// The handover of a tab that comes back, if its window left one.
#[tauri::command]
pub fn tab_window_take(key: String, state: State<'_, AppState>) -> AppResult<Option<Value>> {
    let key = parse_key(&key)?;
    Ok(state
        .tab_windows()
        .get_mut(&key)
        .and_then(|window| window.handover.take()))
}

/// Bring the window of a tab to the front.
#[tauri::command]
pub fn tab_window_focus(key: String, app: AppHandle) -> AppResult<()> {
    if let Some(window) = app.get_window(&label(parse_key(&key)?)) {
        window.unminimize().map_err(window_error)?;
        window.set_focus().map_err(window_error)?;
    }
    Ok(())
}

/// Bring the main window to the front: the vault is unlocked there.
#[tauri::command]
pub fn main_window_focus(app: AppHandle) -> AppResult<()> {
    if let Some(window) = app.get_window("main") {
        window.unminimize().map_err(window_error)?;
        window.set_focus().map_err(window_error)?;
    }
    Ok(())
}

/// Close the window of a tab. `back`: the main window shows the terminal now.
#[tauri::command]
pub fn tab_window_close(
    key: String,
    back: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let key = parse_key(&key)?;
    state.tab_windows().remove(&key);
    destroy(&app, key);
    if back {
        if let Some(main) = app.get_window("main") {
            main.unminimize().map_err(window_error)?;
            main.set_focus().map_err(window_error)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(x: i32, y: i32, width: u32, height: u32, scale: f64) -> Area {
        Area {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            scale,
        }
    }
    const LEFT: Area = area(0, 0, 1920, 1040, 1.0);
    const RIGHT: Area = area(1920, 0, 2560, 1400, 1.25);

    #[test]
    fn a_label_leads_back_to_its_tab() {
        let key = Uuid::new_v4();
        assert_eq!(key_of(&label(key)), Some(key));
        assert_eq!(key_of("main"), None);
        assert_eq!(key_of("tab-x"), None);
    }

    #[test]
    fn a_window_opens_on_the_other_monitor() {
        let at = place(&[LEFT, RIGHT], Some((900, 500)), None, 0).unwrap();
        assert_eq!((at.width, at.height), (1250, 800), "scaled by 125 %");
        assert_eq!((at.x, at.y), (1920 + 655, 300));
        let at = place(&[LEFT, RIGHT], Some((2500, 500)), None, 0).unwrap();
        assert_eq!((at.x, at.width), (460, 1000));
    }

    #[test]
    fn windows_do_not_cover_each_other_completely() {
        let first = place(&[LEFT], Some((900, 500)), None, 0).unwrap();
        let second = place(&[LEFT], Some((900, 500)), None, 1).unwrap();
        assert_eq!((second.x - first.x, second.y - first.y), (STEP, STEP));
    }

    #[test]
    fn a_dragged_tab_opens_under_the_pointer_and_stays_on_the_monitor() {
        let on = |x, y| place(&[LEFT, RIGHT], Some((900, 500)), Some((x, y)), 3).unwrap();
        let at = on(2800, 300);
        assert!(at.x < 2800 && 2800 < at.x + at.width as i32);
        assert_eq!(at.y, 300 - 20);
        let corner = on(4479, 1399);
        assert_eq!(
            (corner.x, corner.y),
            (1920 + 2560 - 1250, 1400 - 800),
            "all of it can be seen"
        );
        // Outside every monitor: as without a pointer.
        assert_eq!(on(-50, 10).width, 1250);
    }

    #[test]
    fn small_monitors_and_no_monitor() {
        let at = place(&[area(0, 0, 800, 600, 1.0)], None, None, 7).unwrap();
        assert_eq!((at.width, at.height), (720, 540));
        assert!(at.x + 720 <= 800 && at.y + 540 <= 600);
        assert_eq!(place(&[], None, None, 0), None);
    }
}
