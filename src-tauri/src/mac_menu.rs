//! The menu bar of macOS. Copy and paste with the Command key need it.
//!
//! Not the one Tauri makes by itself: there Cmd+W closes the window, which ends
//! the app with all its tabs, and Cmd+Q ends it without asking.

use tauri::menu::{AboutMetadata, Menu, MenuBuilder, MenuEvent, MenuItem, SubmenuBuilder};
use tauri::{AppHandle, Manager as _, Wry};

const QUIT: &str = "quit";

pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let about = AboutMetadata {
        version: Some(app.package_info().version.to_string()),
        ..AboutMetadata::default()
    };
    let quit = MenuItem::with_id(app, QUIT, "Quit RustRemote", true, Some("Cmd+Q"))?;
    let program = SubmenuBuilder::new(app, "RustRemote")
        .about(Some(about))
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .item(&quit)
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .fullscreen()
        .build()?;
    MenuBuilder::new(app)
        .items(&[&program, &edit, &window])
        .build()
}

/// Quitting closes the main window, which asks about open sessions first.
pub fn chosen(app: &AppHandle, event: MenuEvent) {
    if event.id() != QUIT {
        return;
    }
    match app.get_window("main") {
        Some(window) => {
            if let Err(err) = window.close() {
                tracing::warn!("cannot close the main window: {err}");
            }
        }
        None => app.exit(0),
    }
}
