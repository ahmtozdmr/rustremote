//! Temporary TFTP server for one device, see [`rustremote_proto_tftp`].

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustremote_core::address::broken_ip;
use rustremote_proto_tftp::{files_in, Config, Event, Failure, FileInfo, Server, Stop, TFTP_PORT};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Files listed for the UI; the others are given away too.
const LIST_MAX: usize = 500;

/// A file the device can fetch.
#[derive(Debug, Serialize)]
pub struct SharedFile {
    name: String,
    size: u64,
}

/// What a folder would give away.
#[derive(Debug, Serialize)]
pub struct SharedFolder {
    files: Vec<SharedFile>,
    /// All files directly in the folder.
    count: usize,
}

/// A running server.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TftpServer {
    /// Address of this computer to type on the device.
    address: String,
    /// The only address that gets an answer.
    device: String,
    /// When it closes (ms since 1970).
    ends_at: u64,
}

/// What happens on the server.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TftpEvent {
    /// Another address asked and got no answer.
    Stranger {
        address: String,
    },
    /// The device wanted to store a file.
    WriteRefused {
        file: String,
    },
    /// There is no such file in the folder.
    NotFound {
        file: String,
    },
    /// The device asked for text mode.
    TextMode {
        file: String,
    },
    Started {
        id: u32,
        file: String,
        size: u64,
    },
    Progress {
        id: u32,
        sent: u64,
    },
    Finished {
        id: u32,
        ms: u64,
    },
    /// `reason`: `no_answer`, `refused`, `stopped` or `io`.
    Failed {
        id: u32,
        reason: &'static str,
        detail: Option<String>,
    },
    /// Only running transfers are finished.
    Closing,
    /// The port is closed.
    Closed,
}

impl From<Event> for TftpEvent {
    fn from(event: Event) -> Self {
        match event {
            Event::Stranger(address) => Self::Stranger {
                address: address.to_canonical().to_string(),
            },
            Event::WriteRefused(file) => Self::WriteRefused { file },
            Event::NotFound(file) => Self::NotFound { file },
            Event::TextMode(file) => Self::TextMode { file },
            Event::Started { id, file, size } => Self::Started { id, file, size },
            Event::Progress { id, sent } => Self::Progress { id, sent },
            Event::Finished { id, ms } => Self::Finished { id, ms },
            Event::Failed { id, reason } => {
                let (reason, detail) = match reason {
                    Failure::NoAnswer => ("no_answer", None),
                    Failure::Refused(text) => ("refused", Some(text)),
                    Failure::Stopped => ("stopped", None),
                    Failure::Io(text) => ("io", Some(text)),
                };
                Self::Failed { id, reason, detail }
            }
            Event::Closing => Self::Closing,
        }
    }
}

/// Folders nobody means to give away: a whole drive, the user's own folder,
/// Windows itself and the vault with its backups.
fn check_folder(folder: &Path, private: &[PathBuf], whole: &[PathBuf]) -> AppResult<PathBuf> {
    let folder = folder
        .canonicalize()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let real = |list: &[PathBuf]| -> Vec<PathBuf> {
        list.iter().filter_map(|p| p.canonicalize().ok()).collect()
    };
    let refused = !folder.is_dir()
        || folder.parent().is_none()
        || real(whole).contains(&folder)
        || real(private).iter().any(|p| folder.starts_with(p));
    if refused {
        return Err(AppError::TftpFolder);
    }
    Ok(folder)
}

fn allowed_folder(folder: &str, app: &AppHandle) -> AppResult<PathBuf> {
    let paths = app.path();
    let mut private: Vec<PathBuf> = paths.app_data_dir().into_iter().collect();
    private.extend(std::env::var_os("SystemRoot").map(PathBuf::from));
    let whole: Vec<PathBuf> = paths.home_dir().into_iter().collect();
    check_folder(Path::new(folder), &private, &whole)
}

/// The files a folder would give away. Nothing is opened yet.
#[tauri::command]
pub async fn tftp_folder(folder: String, app: AppHandle) -> AppResult<SharedFolder> {
    tokio::task::spawn_blocking(move || {
        let files = files_in(&allowed_folder(&folder, &app)?)
            .map_err(|err| AppError::Io(err.to_string()))?;
        Ok(SharedFolder {
            count: files.len(),
            files: files
                .into_iter()
                .take(LIST_MAX)
                .map(|FileInfo { name, size }| SharedFile { name, size })
                .collect(),
        })
    })
    .await?
}

async fn address_of(device: &str) -> AppResult<IpAddr> {
    let device = device.trim().trim_matches(['[', ']']);
    if device.is_empty() {
        return Err(AppError::Invalid(
            "the address of the device is required".into(),
        ));
    }
    if broken_ip(device) {
        return Err(AppError::BadIp);
    }
    let not_found = || AppError::HostNotFound(device.to_owned());
    let found = tokio::net::lookup_host((device, TFTP_PORT))
        .await
        .map_err(|_| not_found())?;
    let mut found: Vec<IpAddr> = found.map(|addr| addr.ip()).collect();
    found.sort_by_key(|ip| !ip.is_ipv4());
    let ip = found.first().copied().ok_or_else(not_found)?;
    // These stand for many devices or for none.
    let broadcast = matches!(ip, IpAddr::V4(ip) if ip.is_broadcast());
    if ip.is_unspecified() || ip.is_multicast() || broadcast {
        return Err(not_found());
    }
    Ok(ip)
}

/// Open the port for one device. It closes after `minutes`, or with [`tftp_stop`].
#[tauri::command]
pub async fn tftp_start(
    folder: String,
    device: String,
    minutes: u64,
    on_event: Channel<TftpEvent>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<TftpServer> {
    let checked = app.clone();
    let folder = tokio::task::spawn_blocking(move || allowed_folder(&folder, &checked)).await??;
    let client = address_of(&device).await?;
    let lifetime = Duration::from_secs(minutes.clamp(1, 120) * 60);
    let stop = state.start_tftp().ok_or(AppError::TftpRunning)?;
    let config = Config {
        folder,
        client,
        port: TFTP_PORT,
        lifetime,
    };
    let server = match Server::bind(config).await {
        Ok(server) => server,
        Err(err) => {
            state.tftp_ended();
            return Err(err.into());
        }
    };
    let ends_at = SystemTime::now() + lifetime;
    let info = TftpServer {
        address: server.address().ip().to_string(),
        device: client.to_string(),
        ends_at: ends_at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
    };
    tracing::info!("TFTP server opened for {minutes} minutes");
    tokio::spawn(async move {
        let events = on_event.clone();
        let send = move |event: Event| {
            let _ = events.send(event.into());
        };
        // On its own task, so that the place is free again whatever happens in it.
        let _ = tokio::spawn(server.run(stop, send)).await;
        app.state::<AppState>().tftp_ended();
        tracing::info!("TFTP server closed");
        let _ = on_event.send(TftpEvent::Closed);
    });
    Ok(info)
}

/// Close the port. With `now` a running transfer is cut off, else it is finished.
#[tauri::command]
pub fn tftp_stop(now: bool, state: State<'_, AppState>) {
    state.stop_tftp(if now { Stop::Now } else { Stop::Finish });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_nobody_means_to_give_away_are_refused() {
        let base = std::env::temp_dir().join(format!("rr-share-{}", uuid::Uuid::new_v4()));
        let make = |name: &str| {
            let path = base.join(name);
            std::fs::create_dir_all(&path).unwrap();
            path
        };
        let (home, data, backups) = (make("home"), make("home/data"), make("home/data/backups"));
        let images = make("home/images");
        let check = |folder: &Path| {
            check_folder(
                folder,
                std::slice::from_ref(&data),
                std::slice::from_ref(&home),
            )
        };
        assert_eq!(check(&images).unwrap(), images.canonicalize().unwrap());
        for refused in [&home, &data, &backups, &home.join("images/..")] {
            assert!(matches!(check(refused), Err(AppError::TftpFolder)));
        }
        let root = base.ancestors().last().unwrap();
        assert!(matches!(check(root), Err(AppError::TftpFolder)));
        assert!(matches!(check(&base.join("none")), Err(AppError::Io(_))));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[tokio::test]
    async fn the_device_is_one_address() {
        assert_eq!(
            address_of(" 192.0.2.7 ").await.unwrap(),
            IpAddr::from([192, 0, 2, 7])
        );
        for device in ["", "0.0.0.0", "255.255.255.255", "224.0.0.1", "10.0.0.0/24"] {
            assert!(address_of(device).await.is_err(), "{device}");
        }
    }

    #[test]
    fn events_reach_the_ui_with_their_type() {
        let event = TftpEvent::from(Event::Failed {
            id: 3,
            reason: Failure::Refused("flash full".into()),
        });
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            serde_json::json!({"type": "failed", "id": 3, "reason": "refused", "detail": "flash full"})
        );
    }
}
