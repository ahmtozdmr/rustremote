//! Updates of the Microsoft Store copy from inside the app.
//!
//! Windows does the work: it knows the newest package, shows its own questions,
//! downloads and installs. Downloading leaves the app alone; installing closes
//! it, so the two are separate steps and the UI asks about open sessions in
//! between.

// Only Windows uses the rules below; their tests run everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::Duration;

use rustremote_core::update::{Stage, Version};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::AppHandle;

use crate::error::{AppError, AppResult};

/// Longest wait for the answer of the Store.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// The app's page in the Microsoft Store.
const STORE_PAGE: &str = "ms-windows-store://pdp/?productid=9PJ9T9NL17GG";

/// How a download or an installation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreOutcome {
    /// Finished. After an installation the app is usually closed before this.
    Done,
    /// The user said no in the window of Windows.
    Cancelled,
    /// The Store has nothing newer after all.
    NoUpdate,
    /// The battery is too low.
    LowBattery,
    /// The Store wants a Wi-Fi connection for the download.
    WifiNeeded,
    /// Anything else; the log has the details.
    Failed,
}

/// App version of a Store package. The package counts one major version more,
/// because the Store refuses 0.x (`scripts/build-msix.ps1`).
fn app_version(major: u16, minor: u16, build: u16) -> Option<Version> {
    Some(Version {
        major: u64::from(major.checked_sub(1)?),
        minor: u64::from(minor),
        patch: u64::from(build),
        // Betas do not go to the Store.
        stage: Stage::Stable,
    })
}

/// The version to announce. `None` when Windows does not tell it: it may hand
/// out the installed package instead of the new one.
fn announced(package: (u16, u16, u16), current: &str) -> Option<String> {
    let new = app_version(package.0, package.1, package.2)?;
    (new > Version::parse(current)?).then(|| new.to_string())
}

/// Meaning of a `StorePackageUpdateState` at the end of an operation.
fn outcome(state: i32) -> StoreOutcome {
    match state {
        3 => StoreOutcome::Done,
        4 => StoreOutcome::Cancelled,
        6 => StoreOutcome::LowBattery,
        7 | 8 => StoreOutcome::WifiNeeded,
        _ => StoreOutcome::Failed,
    }
}

/// Finished part of the download, 0 to 1. The Store's own figure stops at 0.8
/// and leaves the rest to the installation.
fn share(done: u64, total: u64, progress: f64) -> f64 {
    let share = if total > 0 {
        done as f64 / total as f64
    } else {
        progress / 0.8
    };
    if share.is_nan() {
        0.0
    } else {
        share.clamp(0.0, 1.0)
    }
}

/// An update the Store offers; the inner value is its version, if known.
/// The Store itself asks its servers at most every 30 minutes and ten times a
/// day, in between Windows repeats the last answer.
pub async fn look(current: String) -> AppResult<Option<Option<String>>> {
    let found = tauri::async_runtime::spawn_blocking(move || windows_store::look(&current));
    match tokio::time::timeout(CHECK_TIMEOUT, found).await {
        Ok(found) => found.map_err(|err| AppError::Io(err.to_string()))?,
        Err(_) => Err(AppError::Io("the Microsoft Store does not answer".into())),
    }
}

/// Download the update. The app stays usable.
#[tauri::command]
pub async fn store_update_download(
    on_progress: Channel<f64>,
    app: AppHandle,
) -> AppResult<StoreOutcome> {
    run(app, windows_store::Step::Download, on_progress).await
}

/// Install the update. Windows closes the app for it and opens it again.
#[tauri::command]
pub async fn store_update_install(app: AppHandle) -> AppResult<StoreOutcome> {
    run(app, windows_store::Step::Install, Channel::new(|_| Ok(()))).await
}

async fn run(
    app: AppHandle,
    step: windows_store::Step,
    on_progress: Channel<f64>,
) -> AppResult<StoreOutcome> {
    if !crate::store_package::active() {
        return Err(AppError::Invalid("not the Microsoft Store copy".into()));
    }
    tracing::info!("Microsoft Store update: {step:?}");
    let result = tauri::async_runtime::spawn_blocking(move || {
        windows_store::run(&app, step, move |share| {
            let _ = on_progress.send(share);
        })
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))?;
    let outcome = result.unwrap_or_else(|err| {
        tracing::warn!("Microsoft Store update: {err}");
        StoreOutcome::Failed
    });
    tracing::info!("Microsoft Store update: {step:?} ended with {outcome:?}");
    Ok(outcome)
}

/// Open the app's page in the Microsoft Store.
#[tauri::command]
pub fn store_update_page() -> AppResult<()> {
    crate::shell::open(STORE_PAGE)
}

#[cfg(windows)]
mod windows_store {
    use tauri::{AppHandle, Manager as _};
    use windows::core::{Interface as _, PCWSTR};
    use windows::Services::Store::{
        StoreContext, StorePackageUpdate, StorePackageUpdateResult, StorePackageUpdateStatus,
    };
    use windows::Win32::System::Recovery::{
        RegisterApplicationRestart, UnregisterApplicationRestart, RESTART_NO_CRASH,
        RESTART_NO_HANG, RESTART_NO_REBOOT,
    };
    use windows::Win32::UI::Shell::IInitializeWithWindow;
    use windows_collections::IIterable;
    use windows_future::{AsyncOperationProgressHandler, IAsyncOperationWithProgress};

    use super::{announced, outcome, share, StoreOutcome};
    use crate::error::{AppError, AppResult};

    type Operation =
        IAsyncOperationWithProgress<StorePackageUpdateResult, StorePackageUpdateStatus>;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Step {
        Download,
        Install,
    }

    fn failed(err: impl std::fmt::Display) -> AppError {
        AppError::Io(err.to_string())
    }

    fn updates() -> windows::core::Result<Vec<StorePackageUpdate>> {
        let found = StoreContext::GetDefault()?
            .GetAppAndOptionalStorePackageUpdatesAsync()?
            .join()?;
        Ok(found.into_iter().collect())
    }

    pub fn look(current: &str) -> AppResult<Option<Option<String>>> {
        let updates = updates().map_err(failed)?;
        let Some(update) = updates.first() else {
            return Ok(None);
        };
        let version = || -> windows::core::Result<_> { update.Package()?.Id()?.Version() };
        let version = version()
            .inspect_err(|err| tracing::debug!("version of the Store update: {err}"))
            .ok();
        Ok(Some(version.and_then(|v| {
            announced((v.Major, v.Minor, v.Build), current)
        })))
    }

    /// Start the operation. On the UI thread: Windows shows its questions over
    /// the main window and refuses other threads.
    fn start(
        app: &AppHandle,
        step: Step,
        updates: Vec<StorePackageUpdate>,
    ) -> AppResult<Operation> {
        let window = app
            .get_window("main")
            .ok_or_else(|| AppError::Invalid("no main window".into()))?;
        let owner = window.hwnd().map_err(failed)?;
        let begin = || {
            let context = StoreContext::GetDefault()?;
            // SAFETY: the main window lives as long as the app.
            unsafe { context.cast::<IInitializeWithWindow>()?.Initialize(owner)? };
            let updates: IIterable<StorePackageUpdate> =
                updates.into_iter().map(Some).collect::<Vec<_>>().into();
            match step {
                Step::Download => context.RequestDownloadStorePackageUpdatesAsync(&updates),
                Step::Install => {
                    context.RequestDownloadAndInstallStorePackageUpdatesAsync(&updates)
                }
            }
        };
        begin().map_err(|err: windows::core::Error| failed(err))
    }

    pub fn run(
        app: &AppHandle,
        step: Step,
        on_progress: impl Fn(f64) + Send + 'static,
    ) -> AppResult<StoreOutcome> {
        let updates = updates().map_err(failed)?;
        if updates.is_empty() {
            return Ok(StoreOutcome::NoUpdate);
        }
        if step == Step::Install {
            // Has to be known before Windows closes the app.
            // SAFETY: no pointer is passed.
            let registered = unsafe {
                RegisterApplicationRestart(
                    PCWSTR::null(),
                    RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT,
                )
            };
            if let Err(err) = registered {
                tracing::warn!("the app will not open again by itself: {err}");
            }
        }
        let result = operate(app, step, updates, on_progress);
        if step == Step::Install {
            // Still running: nothing was installed, or only at the next start.
            // SAFETY: no arguments.
            let _ = unsafe { UnregisterApplicationRestart() };
        }
        result
    }

    fn operate(
        app: &AppHandle,
        step: Step,
        updates: Vec<StorePackageUpdate>,
        on_progress: impl Fn(f64) + Send + 'static,
    ) -> AppResult<StoreOutcome> {
        let (send, receive) = std::sync::mpsc::channel();
        let handle = app.clone();
        app.run_on_main_thread(move || {
            let _ = send.send(start(&handle, step, updates));
        })
        .map_err(failed)?;
        let operation = receive.recv().map_err(failed)??;
        let progress = AsyncOperationProgressHandler::new(
            move |_, status: windows::core::Ref<StorePackageUpdateStatus>| {
                on_progress(share(
                    status.PackageBytesDownloaded,
                    status.PackageDownloadSizeInBytes,
                    status.PackageDownloadProgress,
                ));
                Ok(())
            },
        );
        if let Err(err) = operation.SetProgress(&progress) {
            tracing::debug!("no progress from the Store: {err}");
        }
        let result = operation.join().map_err(failed)?;
        Ok(outcome(result.OverallState().map_err(failed)?.0))
    }
}

/// There is no Store copy on other systems.
#[cfg(not(windows))]
mod windows_store {
    use super::StoreOutcome;
    use crate::error::{AppError, AppResult};

    #[derive(Debug, Clone, Copy)]
    pub enum Step {
        Download,
        Install,
    }

    fn missing<T>() -> AppResult<T> {
        Err(AppError::Io("no Microsoft Store".into()))
    }

    pub fn look(_current: &str) -> AppResult<Option<Option<String>>> {
        missing()
    }

    pub fn run(
        _app: &tauri::AppHandle,
        _step: Step,
        _on_progress: impl Fn(f64) + Send + 'static,
    ) -> AppResult<StoreOutcome> {
        missing()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_counts_one_major_version_more() {
        assert_eq!(app_version(1, 3, 0).unwrap().to_string(), "0.3.0");
        assert_eq!(app_version(2, 0, 4).unwrap().to_string(), "1.0.4");
        assert_eq!(app_version(0, 3, 0), None);
    }

    #[test]
    fn only_a_newer_version_is_announced() {
        assert_eq!(announced((1, 3, 1), "0.3.0").as_deref(), Some("0.3.1"));
        // The installed package, or one the app cannot make sense of.
        assert_eq!(announced((1, 3, 0), "0.3.0"), None);
        assert_eq!(announced((0, 0, 0), "0.3.0"), None);
    }

    #[test]
    fn every_end_state_has_a_meaning() {
        assert_eq!(outcome(3), StoreOutcome::Done);
        assert_eq!(outcome(4), StoreOutcome::Cancelled);
        assert_eq!(outcome(5), StoreOutcome::Failed);
        assert_eq!(outcome(6), StoreOutcome::LowBattery);
        assert_eq!(outcome(7), StoreOutcome::WifiNeeded);
        assert_eq!(outcome(8), StoreOutcome::WifiNeeded);
        // Still "pending" or unknown at the end is not a success.
        assert_eq!(outcome(0), StoreOutcome::Failed);
        assert_eq!(outcome(99), StoreOutcome::Failed);
    }

    #[test]
    fn the_download_reaches_one() {
        assert_eq!(share(5, 10, 0.4), 0.5);
        assert_eq!(share(10, 10, 0.8), 1.0);
        // No size told: the Store's figure, which ends at 0.8.
        assert_eq!(share(0, 0, 0.4), 0.5);
        assert_eq!(share(0, 0, 1.0), 1.0);
        assert_eq!(share(0, 0, f64::NAN), 0.0);
    }
}
