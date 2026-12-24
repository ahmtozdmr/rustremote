//! Serial (COM) ports of this computer. The terminal itself is in [`super::terminal`].

use rustremote_proto_serial::ports;
use serde::Serialize;
use tauri::State;

use crate::error::{AppError, AppResult};
use crate::state::{parse_session, AppState, TabTerminal};

/// A port to choose from.
#[derive(Debug, Clone, Serialize)]
pub struct SerialPortDto {
    /// Name to connect to, such as `COM3`.
    pub name: String,
    /// What the adapter calls itself, if it is known.
    pub description: Option<String>,
}

/// The ports that are plugged in right now.
#[tauri::command]
pub async fn serial_ports() -> AppResult<Vec<SerialPortDto>> {
    let list = tokio::task::spawn_blocking(ports)
        .await
        .map_err(|_| AppError::Join)??;
    Ok(list
        .into_iter()
        .map(|port| SerialPortDto {
            name: port.name,
            description: port.description,
        })
        .collect())
}

/// Send a Break on a serial tab.
#[tauri::command]
pub async fn serial_break(session_id: String, state: State<'_, AppState>) -> AppResult<()> {
    match state.terminal(parse_session(&session_id)?).await? {
        TabTerminal::Serial(terminal) => Ok(terminal.send_break()?),
        TabTerminal::Ssh(_) => Err(AppError::Invalid("not a serial port".into())),
    }
}
