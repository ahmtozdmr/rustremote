//! Update check against the project's GitHub releases.
//!
//! One anonymous request; nothing about the user, device or vault is sent.
//! Nothing is downloaded here, see [`super::self_update`] for that.

use std::time::Duration;

use rustremote_core::update::{
    check_due, is_matching_package, is_project_url, is_repository_url, self_update_file, Version,
};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use super::{self_update, store_update};
use crate::error::{AppError, AppResult};
use crate::self_update::InApp;
use crate::state::{with_vault, AppState};

/// The newest stable release: GitHub leaves out drafts and pre-releases here.
const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/ahmtozdmr/rustremote/releases/latest";
/// The newest releases, betas among them.
const RELEASES_URL: &str = "https://api.github.com/repos/ahmtozdmr/rustremote/releases?per_page=10";
/// Limit for the whole request.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Longest accepted answer.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// Longest release notes passed to the UI.
const MAX_NOTES_CHARS: usize = 20_000;

/// Unix seconds of the last check GitHub answered.
const LAST_CHECKED_KEY: &str = "update.last_checked_at";
/// Version the user chose to skip.
const DISMISSED_KEY: &str = "update.dismissed_version";
/// Newest release seen, so that the notice survives a restart between checks.
const LATEST_KEY: &str = "update.latest_release";

/// `true` when the last check asked for betas too.
const CHECKED_BETA_KEY: &str = "update.checked_beta";

/// Which releases are offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Releases {
    /// Only stable ones.
    #[default]
    Stable,
    /// Stable ones and betas, whichever is newer.
    WithBetas,
}

/// The fields used from GitHub's release object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Release {
    pub(super) tag_name: String,
    html_url: String,
    #[serde(default)]
    pub(super) draft: bool,
    #[serde(default)]
    pub(super) prerelease: bool,
    published_at: Option<String>,
    body: Option<String>,
    #[serde(default)]
    pub(super) assets: Vec<Asset>,
}

impl Release {
    /// Its version, if it is published. A beta must be marked as a pre-release
    /// on GitHub and nothing else may be, or it is offered to nobody.
    pub(super) fn version(&self) -> Option<Version> {
        let version = Version::parse(&self.tag_name)?;
        (!self.draft && self.prerelease == version.is_beta()).then_some(version)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Asset {
    pub(super) name: String,
    pub(super) browser_download_url: String,
    #[serde(default)]
    pub(super) size: u64,
    /// `sha256:...`, computed by GitHub when the file was uploaded.
    pub(super) digest: Option<String>,
}

/// A release newer than the running app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    current_version: String,
    /// `None`: the Microsoft Store has a newer one but does not say which.
    latest_version: Option<String>,
    /// ISO 8601.
    published_at: Option<String>,
    /// Markdown, to be shown as text.
    notes: String,
    release_url: String,
    portable: bool,
    /// Not a stable version.
    beta: bool,
    /// Comes from the Microsoft Store: the app downloads and installs it.
    store: bool,
    /// Whether the app can download and install it by itself.
    in_app: InApp,
    /// Files that fit this copy (portable zip, installers or the Ubuntu package).
    packages: Vec<Package>,
    /// The user chose to skip this version.
    dismissed: bool,
}

/// A downloadable file of a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Package {
    name: String,
    url: String,
    size: u64,
}

/// Why a check gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckError {
    /// Nothing is published (GitHub also says this for a private repository).
    NoRelease,
    /// GitHub's hourly limit, or a proxy that refuses the request.
    Refused,
    /// No connection within the time limit.
    Unreachable,
    /// The answer could not be used.
    BadAnswer,
    /// The Microsoft Store did not answer.
    Store,
}

/// Outcome of a check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CheckResult {
    /// No newer release.
    UpToDate,
    /// A newer release exists.
    UpdateAvailable {
        /// The release.
        update: UpdateInfo,
    },
    /// Only for checks the user asked for.
    Error {
        /// What went wrong.
        reason: CheckError,
    },
    /// Automatic check: not done, or failed. Nothing to show.
    Skipped,
}

/// What the vault remembers between checks.
#[derive(Debug, Default)]
struct Memory {
    enabled: bool,
    releases: Releases,
    /// What the last check asked for.
    checked: Releases,
    last_checked: Option<i64>,
    dismissed: Option<String>,
    latest: Option<Release>,
}

fn load_memory(vault: &Vault) -> AppResult<Memory> {
    let general = vault.load_app_settings()?.general;
    let releases = |betas| match betas {
        true => Releases::WithBetas,
        false => Releases::Stable,
    };
    Ok(Memory {
        enabled: general.check_updates_on_startup,
        releases: releases(general.beta_updates),
        checked: releases(vault.get_value(CHECKED_BETA_KEY)?.as_deref() == Some("true")),
        last_checked: vault
            .get_value(LAST_CHECKED_KEY)?
            .and_then(|v| v.parse().ok()),
        dismissed: vault.get_value(DISMISSED_KEY)?,
        latest: vault
            .get_value(LATEST_KEY)?
            .and_then(|v| serde_json::from_str(&v).ok()),
    })
}

/// The update to offer, `None` when the release is not newer.
fn evaluate(
    release: &Release,
    wanted: Releases,
    current: &str,
    portable: bool,
    place: InApp,
    dismissed: Option<&str>,
) -> Result<Option<UpdateInfo>, CheckError> {
    let tag = Version::parse(&release.tag_name).ok_or(CheckError::BadAnswer)?;
    let latest = release
        .version()
        .filter(|_| wanted == Releases::WithBetas || !tag.is_beta())
        .ok_or(CheckError::NoRelease)?;
    let running = Version::parse(current).ok_or(CheckError::BadAnswer)?;
    if !is_repository_url(&release.html_url) {
        return Err(CheckError::BadAnswer);
    }
    if latest <= running {
        return Ok(None);
    }
    let latest_version = latest.to_string();
    let file = self_update_file(latest, portable);
    let in_app = if release.assets.iter().any(|a| a.name == file) {
        place
    } else {
        InApp::Manual
    };
    Ok(Some(UpdateInfo {
        current_version: running.to_string(),
        published_at: release.published_at.clone(),
        notes: release
            .body
            .as_deref()
            .unwrap_or_default()
            .chars()
            .take(MAX_NOTES_CHARS)
            .collect(),
        release_url: release.html_url.clone(),
        portable,
        beta: latest.is_beta(),
        packages: release
            .assets
            .iter()
            .filter(|a| is_matching_package(&a.name, portable, std::env::consts::OS))
            .filter(|a| is_repository_url(&a.browser_download_url))
            .map(|a| Package {
                name: a.name.clone(),
                url: a.browser_download_url.clone(),
                size: a.size,
            })
            .collect(),
        store: false,
        in_app,
        dismissed: dismissed == Some(latest_version.as_str()),
        latest_version: Some(latest_version),
    }))
}

/// The update the Microsoft Store offers. It has no notes: they are on the
/// app's page there.
fn from_store(current: String, version: Option<String>, dismissed: Option<&str>) -> UpdateInfo {
    UpdateInfo {
        current_version: current,
        published_at: None,
        notes: String::new(),
        release_url: String::new(),
        portable: false,
        beta: false,
        store: true,
        in_app: InApp::Manual,
        packages: Vec::new(),
        dismissed: version.is_some() && version.as_deref() == dismissed,
        latest_version: version,
    }
}

/// Map GitHub's answer to the newest release it holds.
pub(super) fn parse_answer(
    releases: Releases,
    status: u16,
    body: &[u8],
) -> Result<Release, CheckError> {
    match releases {
        Releases::Stable => read_answer(status, body),
        // In the order of their dates, which need not be that of the versions.
        Releases::WithBetas => read_answer::<Vec<Release>>(status, body)?
            .into_iter()
            .filter(|release| release.version().is_some())
            .max_by_key(Release::version)
            .ok_or(CheckError::NoRelease),
    }
}

/// The release `wanted` in GitHub's answer; `None` if it is not there any more.
pub(super) fn find_release(
    wanted: Version,
    status: u16,
    body: &[u8],
) -> Result<Option<Release>, CheckError> {
    let releases = match listed_with(wanted) {
        Releases::Stable => vec![read_answer(status, body)?],
        Releases::WithBetas => read_answer(status, body)?,
    };
    let mut releases = releases.into_iter();
    Ok(releases.find(|release: &Release| release.version() == Some(wanted)))
}

/// The answer of GitHub that names this version.
pub(super) fn listed_with(version: Version) -> Releases {
    if version.is_beta() {
        Releases::WithBetas
    } else {
        Releases::Stable
    }
}

fn read_answer<T: serde::de::DeserializeOwned>(status: u16, body: &[u8]) -> Result<T, CheckError> {
    match status {
        200 => serde_json::from_slice(body).map_err(|_| CheckError::BadAnswer),
        404 => Err(CheckError::NoRelease),
        403 | 407 | 429 => Err(CheckError::Refused),
        _ => Err(CheckError::BadAnswer),
    }
}

/// reqwest is built without a crypto provider; use the RDP client's.
// Deprecated for its missing post-quantum algorithms; the alternative, aws-lc-rs,
// would add a second C and assembly library to the build.
#[allow(deprecated)]
fn install_crypto_provider() {
    // An error only means that a provider is already set.
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Settings every request to GitHub shares.
pub(super) fn client(version: &str) -> reqwest::ClientBuilder {
    install_crypto_provider();
    reqwest::Client::builder()
        .user_agent(format!("RustRemote/{version}"))
        .https_only(true)
}

/// Status code and body of GitHub's answer about the newest releases.
pub(super) async fn request_releases(
    version: &str,
    releases: Releases,
) -> Result<(u16, Vec<u8>), reqwest::Error> {
    let url = match releases {
        Releases::Stable => LATEST_RELEASE_URL,
        Releases::WithBetas => RELEASES_URL,
    };
    let client = client(version)
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            // A renamed repository redirects within the API host.
            if attempt.url().host_str() == Some("api.github.com") && attempt.previous().len() <= 3 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?;
    let mut answer = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?;
    let status = answer.status().as_u16();
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BODY_BYTES {
            // Cut JSON is refused by the parser.
            break;
        }
    }
    Ok((status, body))
}

/// Look for a newer release. Automatic checks (`manual == false`) ask GitHub at
/// most once a day and never report an error; in between they repeat what the
/// last check found. The Store copy asks the Microsoft Store instead.
#[tauri::command]
pub async fn check_for_updates(
    manual: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<CheckResult> {
    let current = app.package_info().version.to_string();
    let store = crate::store_package::active();
    let portable = crate::portable::active_dir().is_some();
    let place = tauri::async_runtime::spawn_blocking(move || self_update::place(portable))
        .await
        .unwrap_or(InApp::Manual);
    let memory = match with_vault(state.vault_slot(), |vault| load_memory(vault)).await {
        Ok(memory) => memory,
        Err(err) if manual => return Err(err),
        Err(err) => {
            tracing::debug!("update check skipped: {err}");
            return Ok(CheckResult::Skipped);
        }
    };
    let dismissed = memory.dismissed.as_deref();
    let releases = memory.releases;
    let now = jiff::Timestamp::now().as_second();
    if !manual {
        if !memory.enabled {
            return Ok(CheckResult::Skipped);
        }
        // What was asked before says nothing about the other kind of releases.
        let asked = memory.checked == releases;
        if !store && asked && !check_due(memory.last_checked, now) {
            let known = memory.latest.and_then(|r| {
                evaluate(&r, releases, &current, portable, place, dismissed)
                    .ok()
                    .flatten()
            });
            return Ok(match known {
                Some(update) => CheckResult::UpdateAvailable { update },
                None => CheckResult::Skipped,
            });
        }
    }

    if store {
        return Ok(match store_update::look(current.clone()).await {
            Ok(Some(version)) => CheckResult::UpdateAvailable {
                update: from_store(current, version, dismissed),
            },
            Ok(None) => CheckResult::UpToDate,
            Err(err) => {
                tracing::debug!("update check in the Microsoft Store: {err}");
                failed(manual, CheckError::Store)
            }
        });
    }

    let (status, body) = match request_releases(&current, releases).await {
        Ok(answer) => answer,
        Err(err) => {
            tracing::debug!("update check failed: {err}");
            return Ok(failed(manual, CheckError::Unreachable));
        }
    };
    let release = parse_answer(releases, status, &body);
    let outcome = release
        .as_ref()
        .map_err(|reason| *reason)
        .and_then(|r| evaluate(r, releases, &current, portable, place, dismissed));
    // Only a usable, newer release is worth remembering.
    let latest = match (&release, &outcome) {
        (Ok(release), Ok(Some(_))) => serde_json::to_string(release).unwrap_or_default(),
        _ => String::new(),
    };
    let saved = with_vault(state.vault_slot(), move |vault| {
        vault.set_value(LAST_CHECKED_KEY, &now.to_string())?;
        vault.set_value(LATEST_KEY, &latest)?;
        let betas = releases == Releases::WithBetas;
        vault.set_value(CHECKED_BETA_KEY, &betas.to_string())?;
        Ok(())
    })
    .await;
    if let Err(err) = saved {
        tracing::debug!("update check time was not saved: {err}");
    }
    Ok(match outcome {
        Ok(Some(update)) => CheckResult::UpdateAvailable { update },
        Ok(None) => CheckResult::UpToDate,
        Err(reason) => {
            tracing::debug!("update check: HTTP {status}, {reason:?}");
            failed(manual, reason)
        }
    })
}

fn failed(manual: bool, reason: CheckError) -> CheckResult {
    if manual {
        CheckResult::Error { reason }
    } else {
        CheckResult::Skipped
    }
}

/// Do not announce `version` again; a newer one is announced.
#[tauri::command]
pub async fn update_dismiss(version: String, state: State<'_, AppState>) -> AppResult<()> {
    let version = Version::parse(&version)
        .ok_or_else(|| AppError::Invalid("not a version".into()))?
        .to_string();
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.set_value(DISMISSED_KEY, &version)?)
    })
    .await
}

/// Open a page of the project or its developer on GitHub in the default browser.
#[tauri::command]
pub fn update_open_link(url: String) -> AppResult<()> {
    if !is_project_url(&url) {
        return Err(AppError::Invalid("not a link of this project".into()));
    }
    crate::shell::open(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "https://github.com/ahmtozdmr/rustremote/releases";

    fn answer(tag: &str) -> serde_json::Value {
        let file = |name: &str| {
            serde_json::json!({
                "name": name,
                "browser_download_url": format!("{REPO}/download/{tag}/{name}"),
                "size": 9_000_000,
            })
        };
        serde_json::json!({
            "tag_name": tag,
            "html_url": format!("{REPO}/tag/{tag}"),
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-22T08:00:00Z",
            "body": "- first\n- second",
            "author": { "login": "someone" },
            "assets": [
                file("RustRemote-Portable-0.2.1-x64.zip"),
                file("RustRemote_0.2.1_x64_en-US.msi"),
                file("RustRemote_0.2.1_x64-setup.exe"),
                file("RustRemote_0.2.1_amd64.deb"),
                file("RustRemote_0.2.1_aarch64.dmg"),
            ],
        })
    }

    fn release(json: &serde_json::Value) -> Release {
        parse_answer(Releases::Stable, 200, json.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn newer_release_offers_the_files_for_this_copy() {
        let r = release(&answer("v0.2.1"));
        let update = evaluate(&r, Releases::Stable, "0.2.0", true, InApp::Ready, None)
            .unwrap()
            .unwrap();
        assert_eq!(update.latest_version.as_deref(), Some("0.2.1"));
        assert_eq!(update.release_url, format!("{REPO}/tag/v0.2.1"));
        if cfg!(windows) {
            assert_eq!(update.packages.len(), 1);
            assert!(update.packages[0].name.ends_with(".zip"));
        }
        assert!(!update.dismissed);
        let installed = evaluate(
            &r,
            Releases::Stable,
            "0.2.0",
            false,
            InApp::Ready,
            Some("0.2.1"),
        )
        .unwrap()
        .unwrap();
        let expected = if cfg!(windows) { 2 } else { 1 };
        assert_eq!(installed.packages.len(), expected);
        assert!(installed.dismissed);
        // A skipped older version does not hide this one.
        let next = evaluate(
            &r,
            Releases::Stable,
            "0.2.0",
            false,
            InApp::Ready,
            Some("0.2.0"),
        )
        .unwrap()
        .unwrap();
        assert!(!next.dismissed);
        assert_eq!(update.in_app, InApp::Ready);
        let read_only = evaluate(&r, Releases::Stable, "0.2.0", true, InApp::ReadOnly, None);
        assert_eq!(read_only.unwrap().unwrap().in_app, InApp::ReadOnly);
        // Without the file the app knows, only the release page is left.
        let mut json = answer("v0.2.1");
        json["assets"][2]["name"] = "RustRemote_0.2.1_arm64-setup.exe".into();
        let other = evaluate(
            &release(&json),
            Releases::Stable,
            "0.2.0",
            false,
            InApp::Ready,
            None,
        );
        assert_eq!(other.unwrap().unwrap().in_app, InApp::Manual);
    }

    #[test]
    fn same_or_older_release_is_up_to_date() {
        for current in ["0.2.1", "0.2.2", "0.10.0"] {
            assert_eq!(
                evaluate(
                    &release(&answer("v0.2.1")),
                    Releases::Stable,
                    current,
                    true,
                    InApp::Ready,
                    None
                ),
                Ok(None)
            );
        }
    }

    #[test]
    fn drafts_prereleases_and_bad_tags_are_not_offered() {
        for field in ["draft", "prerelease"] {
            let mut json = answer("v0.2.1");
            json[field] = true.into();
            assert_eq!(
                evaluate(
                    &release(&json),
                    Releases::Stable,
                    "0.2.0",
                    true,
                    InApp::Ready,
                    None
                ),
                Err(CheckError::NoRelease)
            );
        }
        assert_eq!(
            evaluate(
                &release(&answer("nightly")),
                Releases::Stable,
                "0.2.0",
                true,
                InApp::Ready,
                None
            ),
            Err(CheckError::BadAnswer)
        );
    }

    fn beta(tag: &str) -> serde_json::Value {
        let mut json = answer(tag);
        json["prerelease"] = true.into();
        json
    }

    /// The version offered to a copy that asks for `wanted`.
    fn offered(wanted: Releases, list: &[serde_json::Value], current: &str) -> Option<String> {
        let body = serde_json::Value::from(list.to_vec()).to_string();
        let release = parse_answer(Releases::WithBetas, 200, body.as_bytes()).unwrap();
        let update = evaluate(&release, wanted, current, true, InApp::Ready, None);
        update.ok().flatten()?.latest_version
    }

    #[test]
    fn a_beta_is_offered_only_to_those_who_want_betas() {
        let list = [beta("0.3.7-beta.2"), beta("0.3.7-beta.1"), answer("0.3.6")];
        let next = |wanted, current| offered(wanted, &list, current);
        assert_eq!(
            next(Releases::WithBetas, "0.3.6").as_deref(),
            Some("0.3.7-beta.2")
        );
        assert_eq!(next(Releases::WithBetas, "0.3.7-beta.2"), None);
        // For example one found before the switch was turned off.
        assert_eq!(next(Releases::Stable, "0.3.6"), None);
        let body = beta("0.3.7-beta.2").to_string();
        let one = parse_answer(Releases::Stable, 200, body.as_bytes()).unwrap();
        assert_eq!(
            evaluate(&one, Releases::Stable, "0.3.6", true, InApp::Ready, None),
            Err(CheckError::NoRelease)
        );
    }

    #[test]
    fn whoever_uses_a_beta_gets_the_stable_version_after_it() {
        // Published later, but an older version.
        let list = [answer("0.3.6"), beta("0.3.7-beta.2"), answer("0.3.7")];
        assert_eq!(
            offered(Releases::WithBetas, &list, "0.3.7-beta.2").as_deref(),
            Some("0.3.7")
        );
        // With the switch off again: no way back to 0.3.6, on with 0.3.7.
        let stable = |tag| {
            evaluate(
                &release(&answer(tag)),
                Releases::Stable,
                "0.3.7-beta.2",
                true,
                InApp::Ready,
                None,
            )
            .unwrap()
        };
        assert_eq!(stable("0.3.6"), None);
        let update = stable("0.3.7").unwrap();
        assert_eq!(update.current_version, "0.3.7-beta.2");
        assert!(!update.beta);
    }

    #[test]
    fn a_release_marked_the_wrong_way_is_offered_to_nobody() {
        let list = [
            answer("0.3.8-beta.1"), // a beta, but not marked
            beta("0.3.8"),
            beta("nightly"),
            beta("0.3.7-beta.1"),
        ];
        assert_eq!(
            offered(Releases::WithBetas, &list, "0.3.6").as_deref(),
            Some("0.3.7-beta.1")
        );
        let unmarked = release(&answer("0.3.8-beta.1"));
        for wanted in [Releases::Stable, Releases::WithBetas] {
            let result = evaluate(&unmarked, wanted, "0.3.6", true, InApp::Ready, None);
            assert_eq!(result, Err(CheckError::NoRelease));
        }
        assert_eq!(
            parse_answer(Releases::WithBetas, 200, b"[]").unwrap_err(),
            CheckError::NoRelease
        );
    }

    #[test]
    fn the_offered_release_is_found_again() {
        let version = |text| Version::parse(text).unwrap();
        let list = serde_json::json!([beta("0.3.7-beta.2"), beta("0.3.7-beta.1")]).to_string();
        let find = |text| find_release(version(text), 200, list.as_bytes()).unwrap();
        // The offered one, although a newer one came in the meantime.
        assert_eq!(find("0.3.7-beta.1").unwrap().tag_name, "0.3.7-beta.1");
        assert!(find("0.3.7-beta.3").is_none());
        let latest = answer("0.3.6").to_string();
        let find = |text| find_release(version(text), 200, latest.as_bytes()).unwrap();
        assert!(find("0.3.6").is_some() && find("0.3.5").is_none());
    }

    #[test]
    fn foreign_links_are_refused() {
        let mut json = answer("v0.2.1");
        json["html_url"] = "https://example.com/releases/tag/v0.2.1".into();
        assert_eq!(
            evaluate(
                &release(&json),
                Releases::Stable,
                "0.2.0",
                true,
                InApp::Ready,
                None
            ),
            Err(CheckError::BadAnswer)
        );
        let mut json = answer("v0.2.1");
        for asset in json["assets"].as_array_mut().unwrap() {
            asset["browser_download_url"] = "https://example.com/x.zip".into();
        }
        let update = evaluate(
            &release(&json),
            Releases::Stable,
            "0.2.0",
            true,
            InApp::Ready,
            None,
        )
        .unwrap()
        .unwrap();
        assert!(update.packages.is_empty());
        assert!(update_open_link("https://example.com/x.zip".into()).is_err());
    }

    #[test]
    fn answers_without_a_release_have_a_reason() {
        let reason = |status, body: &str| {
            parse_answer(Releases::Stable, status, body.as_bytes()).unwrap_err()
        };
        assert_eq!(reason(404, "{}"), CheckError::NoRelease);
        assert_eq!(reason(403, "{}"), CheckError::Refused);
        assert_eq!(reason(429, "{}"), CheckError::Refused);
        assert_eq!(reason(500, "{}"), CheckError::BadAnswer);
        assert_eq!(reason(200, "<html>login</html>"), CheckError::BadAnswer);
        assert_eq!(failed(false, CheckError::Unreachable), CheckResult::Skipped);
        // Empty notes and dates are null on GitHub.
        let mut json = answer("v0.2.1");
        json["body"] = serde_json::Value::Null;
        json["published_at"] = serde_json::Value::Null;
        assert!(evaluate(
            &release(&json),
            Releases::Stable,
            "0.2.0",
            true,
            InApp::Ready,
            None
        )
        .unwrap()
        .unwrap()
        .notes
        .is_empty());
    }

    #[test]
    fn a_store_update_without_a_version_cannot_be_skipped() {
        let known = |dismissed| from_store("0.3.0".into(), Some("0.3.1".into()), dismissed);
        assert!(known(Some("0.3.1")).dismissed);
        assert!(!known(Some("0.3.0")).dismissed);
        assert!(!from_store("0.3.0".into(), None, None).dismissed);
    }

    #[test]
    fn check_state_is_kept_in_the_vault() {
        let vault = Vault::open_in_memory().unwrap();
        let memory = load_memory(&vault).unwrap();
        assert_eq!(memory.releases, Releases::Stable);
        assert_eq!(memory.checked, Releases::Stable);
        assert!(memory.enabled && memory.last_checked.is_none() && memory.latest.is_none());
        vault.set_value(LAST_CHECKED_KEY, "1800000000").unwrap();
        vault.set_value(DISMISSED_KEY, "0.2.1").unwrap();
        vault.set_value(CHECKED_BETA_KEY, "true").unwrap();
        let mut settings = vault.load_app_settings().unwrap();
        settings.general.beta_updates = true;
        vault.save_app_settings(settings).unwrap();
        let stored = serde_json::to_string(&release(&answer("v0.2.1"))).unwrap();
        vault.set_value(LATEST_KEY, &stored).unwrap();
        let memory = load_memory(&vault).unwrap();
        assert_eq!(memory.releases, Releases::WithBetas);
        assert_eq!(memory.checked, Releases::WithBetas);
        assert_eq!(memory.last_checked, Some(1_800_000_000));
        assert_eq!(memory.dismissed.as_deref(), Some("0.2.1"));
        assert_eq!(memory.latest.unwrap().tag_name, "v0.2.1");
    }
}
