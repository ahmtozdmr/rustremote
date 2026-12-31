//! The list of switches and firewalls whose configuration is backed up: by hand,
//! and if the person wants it once a day, while the app is open and the vault
//! unlocked.
//!
//! A login that a device refuses is not tried on the next one: with a domain
//! account a hundred devices in a row would lock it. Nobody watches the daily
//! run, so it also asks nothing and trusts no new host key. The UI knows the
//! kinds of the devices and says when it is time; what came of each device is
//! noted here.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rustremote_core::device_config::ConfigKind;
use rustremote_proto_ssh::reach::{check_host, Reach};
use rustremote_proto_ssh::{ProtoSshError, SshConnectConfig, SshCredentials};
use rustremote_storage::{StorageError, Vault};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use tokio::sync::watch;
use zeroize::Zeroizing;

use super::bulk_run::{in_time, run_on, timed, ConfirmedHost, HostResult, ModeDto};
use super::config_backup::{report, ConfigBackupEvent, DeviceReport, LIMITS};
use super::new_keys::{each_asking, NewKey};
use super::terminal::{connect_known, connect_unattended, unattended, SshPlan};
use crate::error::{AppError, AppResult};
use crate::jump::Asking;
use crate::state::{with_vault, AppState};
use crate::target::resolve_node;
use crate::team::{full_tree, FullTree};

/// `app_kv` entry; ids of the tree and what came of them, nothing a device wrote.
const KEY: &str = "config.daily";
/// Folders and hosts that can be switched on or off.
const MAX_MARKS: usize = 20_000;
/// A device nobody has read for this long is forgotten here, in seconds.
const FORGET: i64 = 60 * 24 * 3600;
/// Devices in a row that may refuse a login others have accepted.
const REFUSED_MAX: u8 = 3;

/// The list as the person has set it and what came of its devices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Daily {
    /// Read once a day; off until the person switches it on.
    enabled: bool,
    /// Folders and hosts that are in the list or left out; what has no entry goes
    /// with the nearest folder that has one. The empty id is the whole tree.
    marks: BTreeMap<String, bool>,
    /// What came of each device the last time.
    tried: BTreeMap<String, Tried>,
    /// Devices in which the daily run found a change that nobody has looked at yet.
    unseen: BTreeSet<String>,
    /// A device has a problem that goes away only when somebody does something.
    unseen_problem: bool,
    /// When the person stopped it, in Unix seconds: it rests for that day.
    stopped_at: Option<i64>,
}

/// What came of a device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tried {
    /// When its configuration was read, in Unix seconds.
    read_at: Option<i64>,
    /// When it could not be read; `None` if it was read since then.
    failed_at: Option<i64>,
    /// Why, see [`problem`].
    problem: Option<String>,
    /// It may work in an hour: the device was not reached.
    again: bool,
}

fn load(vault: &Vault) -> AppResult<Daily> {
    let mut daily: Daily = vault
        .get_value(KEY)?
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    // It needs a master password, which can be taken off while nothing is stored.
    daily.enabled = daily.enabled && !vault.is_passwordless()?;
    Ok(daily)
}

fn save(vault: &Vault, daily: &Daily) -> AppResult<()> {
    let json = serde_json::to_string(daily).map_err(|err| AppError::Invalid(err.to_string()))?;
    Ok(vault.set_value(KEY, &json)?)
}

/// Why there is no configuration and whether to try again on the same day.
/// `None` if that says nothing about the device: it was not its turn.
fn problem(report: &DeviceReport) -> Option<(&'static str, bool)> {
    use ProtoSshError as Ssh;
    Some(match &report.error {
        Some(AppError::VaultClosed) => return None,
        Some(AppError::LoginHeld) => ("held", false),
        Some(AppError::HostKeyUnknown { .. }) => ("key_unknown", false),
        Some(AppError::HostKeyChanged { .. }) => ("key_changed", false),
        Some(
            AppError::Ssh(
                Ssh::AuthFailed(_)
                | Ssh::AgentKeysRejected(_)
                | Ssh::AgentRefused
                | Ssh::AgentHungUp(_)
                | Ssh::AgentUnavailable
                | Ssh::AgentNoKeys,
            )
            | AppError::PasswordRequired
            | AppError::UsernameRequired
            | AppError::LoginRequired
            | AppError::DeviceChoice { .. },
        ) => ("login", false),
        Some(AppError::Ssh(_) | AppError::HostNotFound(_)) => ("unreachable", true),
        Some(_) => ("other", false),
        None => match report.state {
            "skipped" | "stopped" => return None,
            "timeout" | "closed" => ("cut_off", true),
            _ => ("no_config", false),
        },
    })
}

impl Daily {
    fn read(&mut self, id: &str, now: i64) {
        let read = Tried {
            read_at: Some(now),
            ..Tried::default()
        };
        self.tried.insert(id.to_owned(), read);
    }

    /// Note what came of a device. With `by_hand` the person sees it anyway.
    fn note(&mut self, id: &str, report: &DeviceReport, by_hand: bool, now: i64) {
        if report.version.is_some() {
            self.read(id, now);
            if report.state == "changed" && !by_hand {
                self.unseen.insert(id.to_owned());
            }
            return;
        }
        let Some((problem, again)) = problem(report) else {
            return;
        };
        let tried = self.tried.entry(id.to_owned()).or_default();
        // The same problem every day is no news.
        if !by_hand && !again && tried.problem.as_deref() != Some(problem) {
            self.unseen_problem = true;
        }
        tried.failed_at = Some(now);
        tried.problem = Some(problem.to_owned());
        tried.again = again;
    }

    fn forget_old(&mut self, now: i64) {
        self.tried
            .retain(|_, tried| now - tried.read_at.max(tried.failed_at).unwrap_or(0) < FORGET);
    }
}

/// The list, its settings and results.
#[tauri::command]
pub async fn config_daily_get(state: State<'_, AppState>) -> AppResult<Daily> {
    with_vault(state.vault_slot(), |vault| load(vault)).await
}

/// Returns what is set now and whether that has switched the daily run off.
fn set(vault: &Vault, enabled: bool, marks: BTreeMap<String, bool>) -> AppResult<(Daily, bool)> {
    if !vault.is_unlocked() {
        return Err(AppError::VaultClosed);
    }
    if enabled && vault.is_passwordless()? {
        return Err(StorageError::MasterPasswordRequired.into());
    }
    if marks.len() > MAX_MARKS || marks.keys().any(|id| id.len() > 64) {
        return Err(AppError::Invalid("too many folders and hosts".into()));
    }
    let before = load(vault)?;
    let was_enabled = before.enabled;
    let daily = Daily {
        enabled,
        marks,
        // Switching it on starts afresh; another device in the list does not.
        stopped_at: before.stopped_at.filter(|_| was_enabled),
        ..before
    };
    save(vault, &daily)?;
    Ok((daily, was_enabled && !enabled))
}

/// Set which devices are in the list and whether they are read once a day.
#[tauri::command]
pub async fn config_daily_set(
    enabled: bool,
    marks: BTreeMap<String, bool>,
    state: State<'_, AppState>,
) -> AppResult<Daily> {
    let (daily, switched_off) =
        with_vault(state.vault_slot(), move |vault| set(vault, enabled, marks)).await?;
    if switched_off {
        state.stop_daily_run();
    }
    Ok(daily)
}

/// The person has looked at what is new.
#[tauri::command]
pub async fn config_daily_seen(state: State<'_, AppState>) -> AppResult<Daily> {
    with_vault(state.vault_slot(), |vault| {
        let mut daily = load(vault)?;
        if !daily.unseen.is_empty() || daily.unseen_problem {
            daily.unseen.clear();
            daily.unseen_problem = false;
            save(vault, &daily)?;
        }
        Ok(daily)
    })
    .await
}

/// Stop the run. With `rest` none starts by itself again on this day; without it
/// the run only makes way for one that the person has started.
#[tauri::command]
pub async fn config_daily_stop(rest: bool, state: State<'_, AppState>) -> AppResult<()> {
    if !rest {
        state.stop_daily_run();
        return Ok(());
    }
    let now = jiff::Timestamp::now().as_second();
    // Before the run ends: the UI looks at this then.
    let noted = with_vault(state.vault_slot(), move |vault| {
        let mut daily = load(vault)?;
        daily.stopped_at = Some(now);
        save(vault, &daily)
    })
    .await;
    state.stop_daily_run();
    noted
}

/// A login during a run. `None` as the secret stands for the keys of the agent.
struct Login {
    username: String,
    secret: Option<Zeroizing<String>>,
    /// A device has accepted it.
    proven: AtomicBool,
    /// Devices in a row that have refused it. Held while nobody knows yet
    /// whether the login is right, so that only one device finds out.
    refused: tokio::sync::Mutex<u8>,
}

impl Login {
    /// Whether it is not to be tried any more. Before a device has accepted it,
    /// one refusal is enough: that device may be the odd one, but finding out
    /// could cost the account.
    fn is_out(&self, refused: u8) -> bool {
        let max = if self.proven.load(Ordering::SeqCst) {
            REFUSED_MAX
        } else {
            1
        };
        refused >= max
    }
}

/// The logins of a run, so that a wrong one is not tried on every device.
#[derive(Default)]
struct Logins(Mutex<Vec<Arc<Login>>>);

impl Logins {
    /// `None` for a key file: a refused key locks nobody out.
    fn find(&self, config: &SshConnectConfig) -> Option<Arc<Login>> {
        let secret = match &config.credentials {
            SshCredentials::Password(password) => Some(password.clone()),
            SshCredentials::Agent { .. } => None,
            _ => return None,
        };
        let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let known = all
            .iter()
            .find(|login| login.username == config.username && login.secret == secret);
        if let Some(login) = known {
            return Some(Arc::clone(login));
        }
        let login = Arc::new(Login {
            username: config.username.clone(),
            secret,
            proven: AtomicBool::new(false),
            refused: tokio::sync::Mutex::new(0),
        });
        all.push(Arc::clone(&login));
        Some(login)
    }

    /// Log in with `connect`, unless the login has turned out to be wrong.
    /// Until one device has accepted it, the others wait.
    async fn log_in<T>(
        login: Option<Arc<Login>>,
        connect: impl Future<Output = AppResult<T>>,
    ) -> AppResult<T> {
        let Some(login) = login else {
            return connect.await;
        };
        let mut refused = login.refused.lock().await;
        if login.is_out(*refused) {
            return Err(AppError::LoginHeld);
        }
        let result = if login.proven.load(Ordering::SeqCst) {
            drop(refused);
            let result = connect.await;
            refused = login.refused.lock().await;
            result
        } else {
            connect.await
        };
        match &result {
            Ok(_) => {
                login.proven.store(true, Ordering::SeqCst);
                *refused = 0;
            }
            Err(AppError::Ssh(
                ProtoSshError::AuthFailed(_)
                | ProtoSshError::AgentRefused
                | ProtoSshError::AgentUnavailable
                | ProtoSshError::AgentNoKeys,
            )) => *refused = refused.saturating_add(1),
            // A device that is off says nothing about the login.
            Err(_) => {}
        }
        result
    }
}

/// A device to read; the address and the login are looked up when it is its turn.
#[derive(Debug, Clone, Deserialize)]
pub struct DailyDevice {
    id: String,
    kind: ConfigKind,
}

async fn plan_of(id: String, tree: Arc<FullTree>, state: &AppState) -> AppResult<SshPlan> {
    with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        unattended(resolve_node(vault, &tree, id)?, vault)
    })
    .await
}

/// Read one device. Only a run that a person has started may trust a new key.
async fn read(
    plan: SshPlan,
    kind: ConfigKind,
    logins: &Logins,
    by_hand: bool,
    stop: watch::Receiver<bool>,
    state: &AppState,
) -> AppResult<HostResult> {
    let config = &plan.config;
    let host = ConfirmedHost {
        id: String::new(),
        host: config.host.clone(),
        port: config.port,
        username: config.username.clone(),
        command: kind.command().to_owned(),
        mode: ModeDto::Shell,
    };
    let login = logins.find(config);
    let connect = async {
        let waits = login
            .as_ref()
            .is_some_and(|login| !login.proven.load(Ordering::SeqCst));
        if waits && plan.route.is_direct() {
            // Devices that are off must not take their turn one after the other.
            match check_host(&plan.config.host, plan.config.port).await {
                Reach::Online { .. } => {}
                Reach::NameNotFound => return Err(AppError::HostNotFound(plan.config.host)),
                _ => return Err(ProtoSshError::Timeout.into()),
            }
        }
        let asking = if by_hand {
            Asking::Later
        } else {
            Asking::Nobody
        };
        let device = plan.reach(asking, state).await?;
        if waits {
            device.is_there().await?;
        }
        let connect = async {
            if by_hand {
                connect_unattended(device, state).await
            } else {
                connect_known(device, state).await
            }
        };
        Logins::log_in(login, in_time(connect)).await
    };
    run_on(connect, &host, LIMITS, stop, None).await
}

/// Read the configuration of these devices, `parallel` at a time, and store what
/// changed. Each result comes as an event. `by_hand`: the person has pressed the
/// button and is there.
#[tauri::command]
pub async fn config_daily_start(
    devices: Vec<DailyDevice>,
    parallel: usize,
    by_hand: bool,
    on_event: Channel<ConfigBackupEvent>,
    app: AppHandle,
) -> AppResult<()> {
    let state = app.state::<AppState>();
    let (_running, stop) = state.start_daily_run().ok_or(AppError::BulkRunBusy)?;
    let tree = with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        if vault.is_passwordless()? {
            return Err(StorageError::MasterPasswordRequired.into());
        }
        let mut daily = load(vault)?;
        if !daily.enabled && !by_hand {
            return Err(AppError::Invalid("the daily backup is off".into()));
        }
        daily.forget_old(jiff::Timestamp::now().as_second());
        save(vault, &daily)?;
        full_tree(vault)
    })
    .await?;
    tracing::info!(
        "backing up the configuration of {} devices, {}",
        devices.len(),
        if by_hand { "by hand" } else { "daily" }
    );
    let (tree, logins) = (Arc::new(tree), Arc::new(Logins::default()));
    let starts = on_event.clone();
    let run = move |app: AppHandle, device: DailyDevice, stop: watch::Receiver<bool>| {
        let (tree, logins, on_event) = (Arc::clone(&tree), Arc::clone(&logins), starts.clone());
        async move {
            let state = app.state::<AppState>();
            let DailyDevice { id, kind } = device;
            if *stop.borrow() {
                return (String::new(), HostResult::without_output("skipped", None));
            }
            let started = ConfigBackupEvent::Started { id: id.clone() };
            if on_event.send(started).is_err() {
                // Nobody sees the results any more.
                state.stop_daily_run();
            }
            let plan = plan_of(id, tree, &state).await;
            let host = plan.as_ref().map(|p| p.config.host.clone());
            let host = host.unwrap_or_default();
            let run = async { read(plan?, kind, &logins, by_hand, stop, &state).await };
            (host, timed(run).await)
        }
    };
    let done = move |app: AppHandle, device: DailyDevice, (host, result)| {
        let on_event = on_event.clone();
        async move {
            let state = app.state::<AppState>();
            let DailyDevice { id, kind } = device;
            let mut report = report(id.clone(), host, kind, result, &state).await;
            report.problem = problem(&report).map(|(problem, _)| problem);
            let (node, now) = (id.clone(), jiff::Timestamp::now().as_second());
            let noted = with_vault(state.vault_slot(), move |vault| {
                let mut daily = load(vault)?;
                daily.note(&node, &report, by_hand, now);
                save(vault, &daily)?;
                Ok(report)
            });
            match noted.await {
                Ok(result) => {
                    let result = Box::new(result);
                    let _ = on_event.send(ConfigBackupEvent::Finished { id, result });
                }
                Err(err) => tracing::warn!("configuration backup: a result was not noted: {err}"),
            }
        }
    };
    // The daily reading asks nobody: a device with a new key is on its list.
    let new_key = if by_hand {
        |(_, result): &(String, HostResult)| NewKey::of(result)
    } else {
        |_: &(String, HostResult)| None
    };
    each_asking(devices, parallel, &app, &stop, run, new_key, done).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustremote_crypto::SecretString;
    use uuid::Uuid;

    use super::*;

    fn vault() -> Vault {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        vault
    }

    fn came(state: &'static str, error: Option<AppError>) -> DeviceReport {
        let good = matches!(state, "first" | "same" | "changed");
        DeviceReport {
            version: good.then(Uuid::new_v4),
            state,
            error,
            ..DeviceReport::default()
        }
    }

    fn refused() -> AppError {
        ProtoSshError::AuthFailed("server rejected credentials").into()
    }

    #[test]
    fn it_is_off_at_first_and_keeps_what_is_chosen() {
        let vault = vault();
        assert_eq!(load(&vault).unwrap(), Daily::default());
        assert!(!load(&vault).unwrap().enabled);
        let marks = BTreeMap::from([(String::new(), true), ("a".to_owned(), false)]);
        // The list alone does not switch it on.
        assert!(!set(&vault, false, marks.clone()).unwrap().1);
        assert!(!load(&vault).unwrap().enabled);
        set(&vault, true, marks.clone()).unwrap();
        let mut daily = load(&vault).unwrap();
        assert!(daily.enabled && daily.marks == marks);
        // What was read before stays known when it is switched off and on again.
        daily.read("b", 5);
        daily.stopped_at = Some(5);
        save(&vault, &daily).unwrap();
        // Another device in the list does not start what was stopped for today.
        assert_eq!(
            set(&vault, true, marks.clone()).unwrap().0.stopped_at,
            Some(5)
        );
        assert!(set(&vault, false, marks.clone()).unwrap().1);
        let (daily, _) = set(&vault, true, marks).unwrap();
        assert_eq!(daily.tried["b"].read_at, Some(5));
        assert_eq!(daily.stopped_at, None);

        let many = (0..=MAX_MARKS).map(|n| (n.to_string(), true)).collect();
        assert!(set(&vault, true, many).is_err());
        let long = BTreeMap::from([("x".repeat(65), true)]);
        assert!(set(&vault, true, long).is_err());
    }

    #[test]
    fn it_needs_a_master_password_and_an_open_vault() {
        let mut open = Vault::open_in_memory().unwrap();
        open.initialize_passwordless().unwrap();
        assert!(matches!(
            set(&open, true, BTreeMap::new()),
            Err(AppError::Storage(StorageError::MasterPasswordRequired))
        ));
        assert!(set(&open, false, BTreeMap::new()).is_ok());
        // The password was taken off later: nothing is to be started any more.
        let on = Daily {
            enabled: true,
            ..Daily::default()
        };
        save(&open, &on).unwrap();
        assert!(!load(&open).unwrap().enabled);
        let mut locked = vault();
        locked.lock();
        assert!(matches!(
            set(&locked, true, BTreeMap::new()),
            Err(AppError::VaultClosed)
        ));
    }

    #[test]
    fn a_change_is_news_until_somebody_looks() {
        let mut daily = Daily::default();
        daily.note("a", &came("first", None), false, 1);
        daily.note("b", &came("same", None), false, 2);
        assert!(daily.unseen.is_empty());
        daily.note("a", &came("changed", None), false, 3);
        daily.note("b", &came("changed", None), true, 4);
        assert_eq!(daily.unseen, BTreeSet::from(["a".to_owned()]));
        // No change on the next day does not make the news old.
        daily.note("a", &came("same", None), false, 5);
        assert_eq!((daily.unseen.len(), daily.tried["a"].read_at), (1, Some(5)));
    }

    #[test]
    fn a_failure_says_whether_to_try_again_today() {
        let mut daily = Daily::default();
        daily.note("a", &came("same", None), false, 1);
        let off = || came("error", Some(ProtoSshError::Timeout.into()));
        daily.note("a", &off(), false, 2);
        let tried = &daily.tried["a"];
        assert_eq!((tried.read_at, tried.failed_at), (Some(1), Some(2)));
        assert!(tried.again && !daily.unseen_problem);
        // Not its turn: nothing to note.
        for not_tried in [
            came("skipped", None),
            came("stopped", None),
            came("error", Some(AppError::VaultClosed)),
            came("not_stored", Some(AppError::VaultClosed)),
        ] {
            daily.note("a", &not_tried, false, 3);
            assert_eq!(daily.tried["a"].failed_at, Some(2));
        }
        // News once, not every morning.
        daily.note("a", &came("error", Some(refused())), false, 4);
        assert_eq!(daily.tried["a"].problem.as_deref(), Some("login"));
        assert!(!daily.tried["a"].again && std::mem::take(&mut daily.unseen_problem));
        daily.note("a", &came("error", Some(refused())), false, 5);
        assert!(!daily.unseen_problem);
        daily.note("a", &came("same", None), false, 6);
        assert_eq!(daily.tried["a"].problem, None);

        for (report, expected) in [
            (came("closed", None), ("cut_off", true)),
            (came("not_config", None), ("no_config", false)),
            (came("question", None), ("no_config", false)),
            (came("error", Some(AppError::LoginHeld)), ("held", false)),
            (
                came("error", Some(AppError::PasswordRequired)),
                ("login", false),
            ),
            (
                came("error", Some(AppError::HostNotFound("x".into()))),
                ("unreachable", true),
            ),
        ] {
            assert_eq!(problem(&report), Some(expected));
        }
    }

    #[test]
    fn a_device_that_nobody_has_read_for_long_is_forgotten() {
        let mut daily = Daily::default();
        daily.read("a", 7);
        daily.read("b", 7 + FORGET);
        daily.forget_old(7 + FORGET);
        assert_eq!(daily.tried.keys().collect::<Vec<_>>(), ["b"]);
    }

    fn config(username: &str, password: &str) -> SshConnectConfig {
        SshConnectConfig {
            host: "10.0.0.1".into(),
            port: 22,
            username: username.into(),
            credentials: SshCredentials::Password(Zeroizing::new(password.into())),
            host_key_policy: rustremote_proto_ssh::HostKeyPolicy::AcceptAny,
            connect_timeout: std::time::Duration::from_secs(1),
            keepalive_interval: None,
            modern_only: false,
        }
    }

    /// Tries `outcomes` one after the other, counts the devices that were asked.
    async fn asked(logins: &Logins, outcomes: Vec<AppResult<()>>) -> usize {
        let mut asked = 0;
        for outcome in outcomes {
            let connect = async {
                asked += 1;
                outcome
            };
            let _ = Logins::log_in(logins.find(&config("ops", "pw")), connect).await;
        }
        asked
    }

    #[tokio::test]
    async fn a_wrong_login_is_sent_to_one_device_only() {
        let logins = Logins::default();
        let refusals = |n: usize| (0..n).map(|_| Err(refused())).collect::<Vec<_>>();
        assert_eq!(asked(&logins, refusals(20)).await, 1);
        // Another password of the same user is another login.
        let other = logins.find(&config("ops", "other"));
        assert!(Logins::log_in(other, async { Ok(()) }).await.is_ok());
        assert!(matches!(
            Logins::log_in(logins.find(&config("ops", "pw")), async { Ok(()) }).await,
            Err(AppError::LoginHeld)
        ));

        // One that works elsewhere may be refused by a few devices.
        let logins = Logins::default();
        let mut mixed = vec![Err(ProtoSshError::Timeout.into()), Ok(())];
        for _ in 0..3 {
            mixed.extend(refusals(2));
            mixed.push(Ok(()));
        }
        assert_eq!(asked(&logins, mixed).await, 11);
        assert_eq!(asked(&logins, refusals(20)).await, usize::from(REFUSED_MAX));
    }

    #[tokio::test]
    async fn the_others_wait_until_the_first_device_has_answered() {
        let logins = Arc::new(Logins::default());
        let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut all = tokio::task::JoinSet::new();
        for _ in 0..10 {
            let (logins, sent) = (Arc::clone(&logins), Arc::clone(&sent));
            all.spawn(async move {
                let connect = async {
                    sent.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    Err::<(), _>(refused())
                };
                Logins::log_in(logins.find(&config("ops", "old")), connect).await
            });
        }
        while all.join_next().await.is_some() {}
        assert_eq!(sent.load(Ordering::SeqCst), 1);
    }
}
