//! Updates of the portable and the installed copy from inside the app.
//!
//! Two steps like for the Microsoft Store copy: the download leaves open
//! sessions alone, the installation closes the app. In between the UI asks
//! about them. What replaces what is in [`crate::self_update`].

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use rustremote_core::update::{
    is_download_host, is_repository_url, parse_digest, self_update_file, signature_file, Version,
};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _};

use super::update::{self, Release};
use crate::error::{AppError, AppResult};
use crate::self_update::{
    clean_portable, clean_setup, installed_place, portable_place, program_from_package, sha256,
    Files, InApp, Outcome, Portable, Setup, Sha, Signers,
};

/// Longest silence of the server during the download.
const SILENCE: Duration = Duration::from_secs(30);
/// Largest package that is downloaded.
const MAX_PACKAGE_BYTES: u64 = 200 * 1024 * 1024;
/// Largest list of signatures; it has a line for every file.
const MAX_SIGNATURES_BYTES: u64 = 16 * 1024;
/// How long the previous program may take to close before it is left there.
const CLOSING_TIME: Duration = Duration::from_secs(30);
/// Folder of the setup file inside the data folder.
const SETUP_DIR: &str = "update";

/// The downloaded update, until it is installed.
static STAGED: Mutex<Option<Staged>> = Mutex::new(None);

#[derive(Debug)]
enum Staged {
    Portable(Portable),
    Setup(Setup),
}

/// The packages hold Windows programs. Debug builds take part everywhere, so
/// that the whole way can be tried on Linux.
const AVAILABLE: bool = cfg!(any(windows, debug_assertions));

/// Whether this copy can update itself. Touches the disk.
pub fn place(portable: bool) -> InApp {
    if !AVAILABLE || crate::store_package::active() {
        return InApp::Manual;
    }
    match std::env::current_exe() {
        Ok(exe) if portable => portable_place(&exe),
        Ok(exe) => installed_place(&exe),
        Err(_) => InApp::Manual,
    }
}

/// The file to download, if the release still is `wanted`.
fn choose(release: &Release, wanted: Version, portable: bool) -> Result<(&str, u64, Sha), Outcome> {
    if release.version() != Some(wanted) {
        return Err(Outcome::Changed);
    }
    let name = self_update_file(wanted, portable);
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == name && is_repository_url(&a.browser_download_url))
        .ok_or(Outcome::Changed)?;
    let digest = asset.digest.as_deref().and_then(parse_digest);
    let digest = digest.ok_or(Outcome::Unverifiable)?;
    if asset.size == 0 || asset.size > MAX_PACKAGE_BYTES {
        return Err(Outcome::UnknownPackage);
    }
    Ok((&asset.browser_download_url, asset.size, digest))
}

/// The list of signatures of the release, for a version that wants one.
fn choose_signatures(release: &Release, wanted: Version) -> Result<(&str, u64), Outcome> {
    let name = signature_file(wanted);
    release
        .assets
        .iter()
        .find(|a| a.name == name && is_repository_url(&a.browser_download_url))
        .filter(|a| (1..=MAX_SIGNATURES_BYTES).contains(&a.size))
        .map(|a| (a.browser_download_url.as_str(), a.size))
        .ok_or(Outcome::Unsigned)
}

fn unreachable(err: reqwest::Error) -> Outcome {
    tracing::warn!("update download: {err}");
    Outcome::Unreachable
}

async fn fetch(
    current: &str,
    url: &str,
    size: u64,
    on_share: impl Fn(f64),
) -> Result<Vec<u8>, Outcome> {
    let client = update::client(current)
        .connect_timeout(SILENCE)
        .read_timeout(SILENCE)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let trusted = attempt.url().host_str().is_some_and(is_download_host);
            if trusted && attempt.previous().len() <= 5 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(unreachable)?;
    let mut answer = client.get(url).send().await.map_err(unreachable)?;
    if answer.status() != reqwest::StatusCode::OK {
        tracing::warn!("update download: HTTP {}", answer.status());
        return Err(Outcome::Unreachable);
    }
    let mut bytes = Vec::new();
    let mut told = 0;
    while let Some(chunk) = answer.chunk().await.map_err(unreachable)? {
        bytes.extend_from_slice(&chunk);
        let done = bytes.len() as u64;
        if done > size {
            return Err(Outcome::Damaged);
        }
        let percent = done * 100 / size;
        if percent != told {
            told = percent;
            on_share(done as f64 / size as f64);
        }
    }
    Ok(bytes)
}

async fn download(
    app: &AppHandle,
    version: &str,
    on_share: impl Fn(f64),
) -> Result<Staged, Outcome> {
    let wanted = Version::parse(version).ok_or(Outcome::Changed)?;
    let current = app.package_info().version.to_string();
    if Version::parse(&current).is_none_or(|running| wanted <= running) {
        return Err(Outcome::Changed);
    }
    let portable = crate::portable::active_dir().is_some();
    // Asked again: the checksum must be the one GitHub gives now.
    let (status, body) = update::request_releases(&current, update::listed_with(wanted))
        .await
        .map_err(unreachable)?;
    let release = update::find_release(wanted, status, &body)
        .map_err(|_| Outcome::Unreachable)?
        .ok_or(Outcome::Changed)?;
    let (url, size, digest) = choose(&release, wanted, portable)?;
    let signed = match Signers::known()? {
        Some(signers) => {
            let (url, size) = choose_signatures(&release, wanted)?;
            let list = fetch(&current, url, size, |_| ()).await?;
            Some((signers, String::from_utf8_lossy(&list).into_owned()))
        }
        None => None,
    };
    let package = fetch(&current, url, size, on_share).await?;
    let setup_dir = setup_dir(app).ok_or(Outcome::Failed)?;
    tauri::async_runtime::spawn_blocking(move || {
        if sha256(&package) != digest {
            tracing::warn!("update download: not the file GitHub describes");
            return Err(Outcome::Damaged);
        }
        if let Some((signers, list)) = &signed {
            signers.check(list, &self_update_file(wanted, portable), &digest)?;
        }
        let version = wanted.to_string();
        if portable {
            let files = Files::of(&std::env::current_exe()?).ok_or(Outcome::Failed)?;
            let program = program_from_package(&package)?;
            Portable::prepare(files, &program, &version).map(Staged::Portable)
        } else {
            let name = self_update_file(wanted, false);
            Setup::prepare(&setup_dir, &name, &package).map(Staged::Setup)
        }
    })
    .await
    .map_err(|_| Outcome::Failed)?
}

fn setup_dir(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_data_dir().ok()?.join(SETUP_DIR))
}

fn staged() -> std::sync::MutexGuard<'static, Option<Staged>> {
    STAGED.lock().unwrap_or_else(|err| err.into_inner())
}

/// Download `version`, check it and put it ready. The app stays usable.
#[tauri::command]
pub async fn self_update_download(
    version: String,
    on_progress: Channel<f64>,
    app: AppHandle,
) -> AppResult<Outcome> {
    let portable = crate::portable::active_dir().is_some();
    let place = tauri::async_runtime::spawn_blocking(move || place(portable)).await;
    if !matches!(place, Ok(InApp::Ready)) {
        return Err(AppError::Invalid("this copy cannot update itself".into()));
    }
    tracing::info!("update: downloading {version}");
    let result = download(&app, &version, |share| {
        let _ = on_progress.send(share);
    })
    .await;
    Ok(match result {
        Ok(ready) => {
            tracing::info!("update: {version} is ready");
            *staged() = Some(ready);
            Outcome::Done
        }
        Err(outcome) => {
            tracing::warn!("update: download ended with {outcome:?}");
            outcome
        }
    })
}

/// Install the downloaded update and close the app; the new version opens by itself.
#[tauri::command]
pub async fn self_update_install(app: AppHandle) -> AppResult<Outcome> {
    let result = tauri::async_runtime::spawn_blocking(|| {
        let staged = staged();
        match staged.as_ref() {
            Some(Staged::Portable(ready)) => {
                let args: Vec<_> = std::env::args_os().skip(1).collect();
                ready.install(&args)
            }
            Some(Staged::Setup(setup)) => setup.install(),
            None => Err(Outcome::Failed),
        }
    })
    .await
    .map_err(|err| AppError::Io(err.to_string()))?;
    if let Err(outcome) = result {
        tracing::warn!("update: installation ended with {outcome:?}");
        return Ok(outcome);
    }
    tracing::info!("update: closing for the new version");
    // Like closing the window, without its questions: they have been answered.
    if let Some(window) = app.get_window("main") {
        window
            .destroy()
            .map_err(|err| AppError::Io(err.to_string()))?;
    }
    Ok(Outcome::Done)
}

/// The window is up, so this version works: remove what its update left behind.
#[tauri::command]
pub fn self_update_cleanup(app: AppHandle) {
    let portable = crate::portable::active_dir().is_some();
    if !AVAILABLE || tauri::is_dev() || crate::store_package::active() {
        return;
    }
    let Some(setup_dir) = setup_dir(&app) else {
        return;
    };
    std::thread::spawn(move || {
        if !portable {
            clean_setup(&setup_dir, CLOSING_TIME);
        } else if let Ok(exe) = std::env::current_exe() {
            clean_portable(&exe, CLOSING_TIME);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, digest: Option<&str>) -> Release {
        let file = |name: &str| {
            serde_json::json!({
                "name": name,
                "browser_download_url":
                    format!("https://github.com/ahmtozdmr/rustremote/releases/download/{tag}/{name}"),
                "size": 9_000_000,
                "digest": digest,
            })
        };
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "html_url": "",
            "assets": [
                file("RustRemote-Portable-0.3.1-x64.zip"),
                file("RustRemote_0.3.1_x64-setup.exe"),
                file("RustRemote_0.3.1_signatures.txt"),
            ],
        }))
        .unwrap()
    }

    #[test]
    fn the_file_for_this_copy_is_chosen() {
        let digest = format!("sha256:{}", "ab".repeat(32));
        let release = release("v0.3.1", Some(&digest));
        let wanted = Version::parse("0.3.1").unwrap();
        let (zip, size, sha) = choose(&release, wanted, true).unwrap();
        assert!(zip.ends_with(".zip"));
        assert_eq!((size, sha), (9_000_000, [0xab; 32]));
        assert!(choose(&release, wanted, false)
            .unwrap()
            .0
            .ends_with("-setup.exe"));
    }

    #[test]
    fn a_beta_is_downloaded_only_when_it_is_marked_as_one() {
        let digest = format!("sha256:{}", "ab".repeat(32));
        let mut release = release("0.3.2-beta.1", Some(&digest));
        release.assets[1].name = "RustRemote_0.3.2-beta.1_x64-setup.exe".into();
        let wanted = Version::parse("0.3.2-beta.1").unwrap();
        assert_eq!(choose(&release, wanted, false), Err(Outcome::Changed));
        release.prerelease = true;
        assert!(choose(&release, wanted, false).is_ok());
        let stable = Version::parse("0.3.2").unwrap();
        assert_eq!(choose(&release, stable, false), Err(Outcome::Changed));
    }

    #[test]
    fn the_signatures_must_belong_to_the_version() {
        let mut release = release("v0.3.1", None);
        let wanted = Version::parse("0.3.1").unwrap();
        // 9 MB is no list.
        assert_eq!(choose_signatures(&release, wanted), Err(Outcome::Unsigned));
        release.assets[2].size = 300;
        let (url, size) = choose_signatures(&release, wanted).unwrap();
        assert!(url.ends_with("/RustRemote_0.3.1_signatures.txt") && size == 300);
        let next = Version::parse("0.3.2").unwrap();
        assert_eq!(choose_signatures(&release, next), Err(Outcome::Unsigned));
    }

    #[test]
    fn nothing_is_downloaded_without_a_checksum_or_for_another_version() {
        let wanted = Version::parse("0.3.1").unwrap();
        for digest in [None, Some("sha256:12")] {
            assert_eq!(
                choose(&release("v0.3.1", digest), wanted, true),
                Err(Outcome::Unverifiable)
            );
        }
        let digest = format!("sha256:{}", "ab".repeat(32));
        assert_eq!(
            choose(&release("v0.3.2", Some(&digest)), wanted, true),
            Err(Outcome::Changed)
        );
        let mut foreign = release("v0.3.1", Some(&digest));
        foreign.assets[0].browser_download_url = "https://example.com/x.zip".into();
        assert_eq!(choose(&foreign, wanted, true), Err(Outcome::Changed));
        let mut huge = release("v0.3.1", Some(&digest));
        huge.assets[0].size = MAX_PACKAGE_BYTES + 1;
        assert_eq!(choose(&huge, wanted, true), Err(Outcome::UnknownPackage));
    }
}
