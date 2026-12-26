//! One question about the new SSH keys of a run on many hosts.
//!
//! A run does not stop at every new host. Those are left waiting while the
//! others go on, no login is sent to them, and at the end the person is asked
//! about all of them at once.

use std::future::Future;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter as _, Manager as _, State};
use tokio::sync::watch;
use uuid::Uuid;

use super::bulk_run::{each, HostResult};
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::trust::Identity;

/// To the main window: [`Question`], and its id when it is over.
const ASK_EVENT: &str = "new-host-keys";
const OVER_EVENT: &str = "new-host-keys-over";
/// A question nobody answers must not hold the run, and with it the automatic
/// lock of the vault, for ever.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);

/// A host seen for the first time.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct NewKey {
    host: String,
    port: u16,
    fingerprint: String,
}

impl NewKey {
    /// The key `result` waits for, if that is why the host was not reached.
    pub(super) fn of(result: &HostResult) -> Option<Self> {
        match &result.error {
            Some(AppError::HostKeyUnknown {
                host,
                port,
                fingerprint,
            }) => Some(Self {
                host: host.clone(),
                port: *port,
                fingerprint: fingerprint.clone(),
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Question {
    id: Uuid,
    keys: Vec<NewKey>,
}

/// Ask about `keys` and pin them if the person trusts them. No answer is a no.
async fn trusted(
    mut keys: Vec<NewKey>,
    app: &AppHandle,
    stop: &watch::Receiver<bool>,
) -> AppResult<bool> {
    // Several entries can lead to the same host.
    keys.sort();
    keys.dedup();
    let state = app.state::<AppState>();
    let (id, mut stop) = (Uuid::new_v4(), stop.clone());
    let answer = state.ask_new_keys(id);
    let question = Question {
        id,
        keys: keys.clone(),
    };
    let yes = match app.emit_to("main", ASK_EVENT, question) {
        Ok(()) => tokio::select! {
            answer = answer => answer.unwrap_or(false),
            _ = stop.wait_for(|stop| *stop) => false,
            () = tokio::time::sleep(ANSWER_TIMEOUT) => false,
        },
        Err(_) => false,
    };
    state.answer_new_keys(id, false);
    let _ = app.emit_to("main", OVER_EVENT, id);
    tracing::info!(
        "{} new SSH keys {}",
        keys.len(),
        if yes { "accepted" } else { "not accepted" }
    );
    if yes {
        with_vault(state.vault_slot(), move |vault| {
            keys.iter().try_for_each(|key| {
                Identity::SshKey.pin(vault, &key.host, key.port, &key.fingerprint)
            })
        })
        .await?;
    }
    Ok(yes)
}

/// Do `run` for every item, `parallel` at a time, and hand each result over
/// once. Items for which `new_key` finds a key wait for the answer to one
/// question and are then done again, or keep their result.
pub(super) async fn each_asking<T, O, R, RFut, D, DFut>(
    items: Vec<T>,
    parallel: usize,
    app: &AppHandle,
    stop: &watch::Receiver<bool>,
    run: R,
    new_key: fn(&O) -> Option<NewKey>,
    done: D,
) where
    T: Clone + Send + 'static,
    O: Send + 'static,
    R: Fn(AppHandle, T, watch::Receiver<bool>) -> RFut + Clone + Send + 'static,
    RFut: Future<Output = O> + Send,
    D: Fn(AppHandle, T, O) -> DFut + Clone + Send + 'static,
    DFut: Future<Output = ()> + Send,
{
    let (tx, mut waiting) = tokio::sync::mpsc::unbounded_channel();
    let (first, finish) = (run.clone(), done.clone());
    let work = move |app: AppHandle, item: T, stop| {
        let (run, done, tx) = (first.clone(), finish.clone(), tx.clone());
        async move {
            let result = run(app.clone(), item.clone(), stop).await;
            match new_key(&result) {
                Some(key) => {
                    let _ = tx.send((key, item, result));
                }
                None => done(app, item, result).await,
            }
        }
    };
    // `work` holds the last sender: it is gone when this returns.
    each(items, parallel, app, stop, work).await;
    let (mut keys, mut left) = (Vec::new(), Vec::new());
    while let Some((key, item, result)) = waiting.recv().await {
        keys.push(key);
        left.push((item, result));
    }
    if left.is_empty() {
        return;
    }
    let yes = trusted(keys, app, stop).await.unwrap_or_else(|err| {
        tracing::warn!("new SSH keys were not saved: {err}");
        false
    });
    if !yes {
        for (item, result) in left {
            done(app.clone(), item, result).await;
        }
        return;
    }
    let again = left.into_iter().map(|(item, _)| item).collect();
    let work = move |app: AppHandle, item: T, stop| {
        let (run, done) = (run.clone(), done.clone());
        async move {
            let result = run(app.clone(), item.clone(), stop).await;
            done(app, item, result).await;
        }
    };
    each(again, parallel, app, stop, work).await;
}

/// The same for something that is asked of one host.
pub(super) async fn once_asking<Fut>(
    app: &AppHandle,
    stop: &watch::Receiver<bool>,
    run: impl Fn() -> Fut,
) -> AppResult<HostResult>
where
    Fut: Future<Output = AppResult<HostResult>>,
{
    let result = run().await;
    if let Err(err @ AppError::HostKeyUnknown { .. }) = result {
        let refused = HostResult::without_output("error", Some(err));
        let keys = NewKey::of(&refused).into_iter().collect();
        if trusted(keys, app, stop).await? {
            return run().await;
        }
        return Err(refused.error.unwrap_or(AppError::SessionNotFound));
    }
    result
}

/// Answer the question `id`. One that is over already is ignored.
#[tauri::command]
pub fn new_keys_answer(id: Uuid, trust: bool, state: State<'_, AppState>) {
    state.answer_new_keys(id, trust);
}
