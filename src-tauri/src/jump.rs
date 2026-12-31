//! The way to a host through its jump servers, see [`rustremote_core::jump`].
//!
//! Everything that opens a connection to a saved host asks its [`Route`] first.
//! Several connections share one login to a jump server. What that login needs is
//! asked in the main window, whatever the connection is for, so tabs, windows and
//! jobs know nothing of it.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use rustremote_core::protocol::SshAuthMethod;
use rustremote_core::{DeviceLogin, NodeId};
use rustremote_proto_ssh::{
    HostKeyPolicy, LoginQuestion, ProtoSshError, Relay, SshConnectConfig, SshCredentials,
    SshSession,
};
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _, State};
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::dto::LoginPromptDto;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::target::{Endpoint, TypedLogin};
use crate::team::FullTree;
use crate::trust::{accept_host_key, Identity};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE: Duration = Duration::from_secs(30);
/// A connection that nobody needs any more stays open a little: the next step or
/// the next host of a job should not have to log in again.
const LINGER: Duration = Duration::from_secs(20);
/// Jobs that nobody watches do not try a refused login again so soon: many
/// tries lock the account.
const REFUSED_FOR: Duration = Duration::from_secs(600);
/// A question nobody answers must not hold a connection for ever.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);
/// Time for a jump server to say that it is still there.
const ANSWER_WAIT: Duration = Duration::from_secs(3);
/// Port of Windows' RDP client: only for this one it remembers certificates.
const RDP_PORT: u16 = 3389;

/// To the main window: [`Question`], and its id when it is over.
const ASK_EVENT: &str = "jump-question";
const OVER_EVENT: &str = "jump-question-over";

/// One jump server with its login.
struct Hop {
    id: NodeId,
    name: String,
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<Zeroizing<String>>,
    auth: SshAuthMethod,
    choices: Vec<DeviceLogin>,
    pinned: Option<String>,
    modern_only: bool,
}

/// The jump servers on the way to a host, in the order they are connected to.
/// Without any the connection is direct.
#[derive(Default)]
pub struct Route(Vec<Hop>);

/// Whom to ask about a jump server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    /// The person, in the main window.
    Person,
    /// Nobody now; a new host key comes back as an error, about which the job
    /// asks once for all its hosts.
    Later,
    /// Nobody: only a jump server that is known already will do.
    Nobody,
}

/// A connected jump server.
#[derive(Clone)]
pub struct Via {
    /// Its name in the list.
    pub name: String,
    /// The connection to it.
    pub session: Arc<SshSession>,
}

impl Route {
    /// The way to the saved connection `id`, with everything it needs from the vault.
    pub fn of(vault: &Vault, tree: &FullTree, id: NodeId) -> AppResult<Self> {
        let hop = |jump: NodeId| {
            let name = tree.get(jump).map(|node| node.name.clone());
            let name = name.unwrap_or_default();
            let found = crate::target::resolve_jump(vault, tree, jump, None)
                .and_then(|ep| Hop::of(ep, jump, name.clone(), vault));
            found.map_err(|err| failed(&name, err))
        };
        let route = tree.jump_route(id)?;
        Ok(Self(route.into_iter().map(hop).collect::<AppResult<_>>()?))
    }

    /// Whether the connection is direct.
    pub fn is_direct(&self) -> bool {
        self.0.is_empty()
    }

    /// The jump server next to the host.
    pub fn last(&self) -> Option<NodeId> {
        self.0.last().map(|hop| hop.id)
    }

    /// Connect to the jump servers, or use connections that are open.
    pub async fn open(self, asking: Asking, state: &AppState) -> AppResult<Option<Via>> {
        let mut via = None;
        let mut key = Key::default();
        for hop in self.0 {
            key.push((hop.id, hop.host.clone(), hop.port, hop.username.clone()));
            let name = hop.name.clone();
            let session = hop.session(&key, via.take(), asking, state).await?;
            via = Some(Via { name, session });
        }
        Ok(via)
    }
}

/// An error of the jump server `name`.
fn failed(name: &str, cause: impl Into<Arc<AppError>>) -> AppError {
    AppError::Jump {
        name: name.to_owned(),
        cause: cause.into(),
    }
}

impl Via {
    /// Tell a jump server that cannot reach the host from other failures.
    pub fn explain(&self, err: ProtoSshError) -> AppError {
        let denied = match err {
            ProtoSshError::ForwardDenied => true,
            ProtoSshError::ForwardUnreachable => false,
            other => return other.into(),
        };
        AppError::JumpNoWay {
            name: self.name.clone(),
            denied,
        }
    }

    /// Open the way for a program that connects once. Returns where to.
    pub async fn once(self, host: &str, port: u16) -> AppResult<std::net::SocketAddr> {
        let open = Relay::once(Arc::clone(&self.session), bare(host), port);
        match tokio::time::timeout(CONNECT_TIMEOUT, open).await {
            Ok(opened) => opened.map_err(|err| self.explain(err)),
            Err(_) => Err(ProtoSshError::Timeout.into()),
        }
    }

    /// Open the way for Windows' own RDP client, which may connect again by
    /// itself. It knows servers by their address only, so every host gets a
    /// loopback address of its own that stays the same.
    pub async fn for_windows(self, host: &str, port: u16) -> AppResult<Relay> {
        let at = own_loopback(host, port);
        let session = Arc::clone(&self.session);
        let open = Relay::open(session, bare(host), port, at, RDP_PORT);
        match tokio::time::timeout(CONNECT_TIMEOUT, open).await {
            Ok(opened) => opened.map_err(|err| self.explain(err)),
            Err(_) => Err(ProtoSshError::Timeout.into()),
        }
    }
}

/// `[2001:db8::1]` is a way to write an address in a URL; SSH wants it bare.
pub fn bare(host: &str) -> &str {
    let host = host.trim();
    host.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host)
}

/// An address in 127.64.0.0/10, away from what other programs use.
fn own_loopback(host: &str, port: u16) -> Ipv4Addr {
    // FNV-1a: Windows keeps the accepted certificate under this address, so it
    // must stay the same across releases.
    let name = format!("{}:{port}", bare(host).to_lowercase());
    let hash = name.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    let [a, b, c, d] = hash.to_be_bytes();
    Ipv4Addr::new(127, 64 | (a & 63), b ^ d, c.clamp(1, 254))
}

/// The jump servers up to one of them, with their users.
type Key = Vec<(NodeId, String, u16, Option<String>)>;

/// The one connection to a jump server.
#[derive(Default)]
struct Place {
    session: Weak<SshSession>,
    /// It was made without allowing outdated algorithms.
    modern_only: bool,
    /// Why the last try failed, and with which login.
    failure: Option<Failure>,
}

struct Failure {
    at: Instant,
    login: u64,
    refused: bool,
    cause: Arc<AppError>,
}

/// Connections to jump servers and the questions about them.
#[derive(Default)]
pub struct Jumps {
    places: Mutex<HashMap<Key, Arc<AsyncMutex<Place>>>>,
    open: Mutex<Vec<Weak<SshSession>>>,
    questions: Mutex<HashMap<Uuid, oneshot::Sender<Answer>>>,
    app: OnceLock<AppHandle>,
}

fn lock<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Jumps {
    /// Where questions go.
    pub fn set_app(&self, app: AppHandle) {
        let _ = self.app.set(app);
    }

    fn place(&self, key: &Key) -> Arc<AsyncMutex<Place>> {
        Arc::clone(lock(&self.places).entry(key.clone()).or_default())
    }

    fn note(&self, session: &Arc<SshSession>) {
        let mut open = lock(&self.open);
        open.retain(|known| known.strong_count() > 0);
        open.push(Arc::downgrade(session));
    }

    /// Close every connection and every question; what goes through them ends.
    pub async fn close_all(&self) {
        lock(&self.questions).clear();
        lock(&self.places).clear();
        let open = std::mem::take(&mut *lock(&self.open));
        for session in open.iter().filter_map(Weak::upgrade) {
            let _ = session.disconnect().await;
        }
    }

    /// Something timed out behind `session`: if it is the jump server that does
    /// not answer any more, do not use it again.
    pub async fn doubt(&self, session: &Arc<SshSession>) {
        if session.answers(ANSWER_WAIT).await {
            return;
        }
        let _ = tokio::time::timeout(Duration::from_secs(1), session.disconnect()).await;
        let places: Vec<_> = lock(&self.places).values().cloned().collect();
        for place in places {
            // One that is being connected is a new one.
            if let Ok(mut place) = place.try_lock() {
                if place.session.as_ptr() == Arc::as_ptr(session) {
                    place.session = Weak::new();
                }
            }
        }
    }

    /// Ask the person; `None` = no answer, or nobody there.
    async fn ask(&self, hop: &Hop, about: About) -> Option<Answer> {
        let app = self.app.get()?;
        let id = Uuid::new_v4();
        let (tx, rx) = oneshot::channel();
        lock(&self.questions).insert(id, tx);
        let _over = Over { jumps: self, id };
        let question = Question {
            id,
            node: hop.id,
            name: hop.name.clone(),
            host: hop.host.clone(),
            port: hop.port,
            about,
        };
        app.emit_to("main", ASK_EVENT, question).ok()?;
        tokio::time::timeout(ANSWER_TIMEOUT, rx).await.ok()?.ok()
    }
}

/// Takes a question back however it ended, also when nobody waits any more.
struct Over<'a> {
    jumps: &'a Jumps,
    id: Uuid,
}

impl Drop for Over<'_> {
    fn drop(&mut self) {
        lock(&self.jumps.questions).remove(&self.id);
        if let Some(app) = self.jumps.app.get() {
            let _ = app.emit_to("main", OVER_EVENT, self.id);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Question {
    id: Uuid,
    node: NodeId,
    /// Name of the jump server.
    name: String,
    host: String,
    port: u16,
    #[serde(flatten)]
    about: About,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum About {
    /// Its login is not stored, or not completely.
    #[serde(rename_all = "camelCase")]
    Login {
        no_username: bool,
        no_password: bool,
        /// Entries of the device password list to choose from instead.
        choices: Vec<DeviceLogin>,
    },
    /// It asks something during the login.
    Prompts {
        title: String,
        text: String,
        prompts: Vec<LoginPromptDto>,
    },
    /// Its host key is new or another one than before.
    Key { fingerprint: String, changed: bool },
}

/// Has no `Debug` on purpose.
#[derive(Default, Deserialize)]
pub struct Answer {
    /// To a question about the login.
    #[serde(default)]
    login: Option<TypedLogin>,
    /// One per prompt.
    #[serde(default)]
    answers: Option<Vec<String>>,
    /// The host key is trusted.
    #[serde(default)]
    trust: bool,
}

/// Answer a question about a jump server; without `answer` it is cancelled.
/// Nothing of it is stored but a trusted host key.
#[tauri::command]
pub fn jump_answer(id: Uuid, answer: Option<Answer>, state: State<'_, AppState>) {
    let asked = lock(&state.jumps().questions).remove(&id);
    if let (Some(asked), Some(answer)) = (asked, answer) {
        let _ = asked.send(answer);
    }
}

fn is_refusal(err: &AppError) -> bool {
    matches!(
        err,
        AppError::Ssh(ProtoSshError::AuthFailed(_) | ProtoSshError::AgentRefused)
    )
}

impl Hop {
    fn of(ep: Endpoint, id: NodeId, name: String, vault: &Vault) -> AppResult<Self> {
        Ok(Self {
            id,
            name,
            modern_only: ep.modern_only(vault)?,
            pinned: Identity::SshKey.pinned(vault, &ep.host, ep.port)?,
            host: ep.host,
            port: ep.port,
            username: ep.username,
            password: ep.password,
            auth: ep.ssh_auth,
            choices: ep.choices,
        })
    }

    /// Tells logins apart without keeping them.
    fn login(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        self.username.hash(&mut hash);
        self.password.as_ref().map(|p| p.as_str()).hash(&mut hash);
        format!("{:?}", self.auth).hash(&mut hash);
        hash.finish()
    }

    async fn session(
        self,
        key: &Key,
        via: Option<Via>,
        asking: Asking,
        state: &AppState,
    ) -> AppResult<Arc<SshSession>> {
        let jumps = state.jumps();
        let (name, login, since) = (self.name.clone(), self.login(), Instant::now());
        let place = jumps.place(key);
        // Whoever comes second waits for the first login and takes part in it.
        let mut place = place.lock().await;
        let modern_only = self.modern_only;
        // One from before the setting was turned on may use what is refused now.
        let good = place.modern_only || !modern_only;
        let open = place.session.upgrade();
        let session = match open.filter(|open| good && !open.is_closed()) {
            Some(session) => session,
            None => {
                if let Some(failure) = &place.failure {
                    let waited = failure.at > since;
                    let again = asking != Asking::Person
                        && failure.refused
                        && failure.login == login
                        && failure.at.elapsed() < REFUSED_FOR;
                    if waited || again {
                        return Err(failed(&name, Arc::clone(&failure.cause)));
                    }
                }
                match self.connect(via, asking, state).await {
                    Ok(session) => {
                        let session = Arc::new(session);
                        jumps.note(&session);
                        place.session = Arc::downgrade(&session);
                        place.modern_only = modern_only;
                        place.failure = None;
                        // Locked meanwhile: `close_all` has not seen it.
                        let open = with_vault(state.vault_slot(), |v| Ok(v.is_unlocked())).await?;
                        if !open {
                            let _ = session.disconnect().await;
                            return Err(AppError::VaultClosed);
                        }
                        session
                    }
                    // The job asks about it and tries again.
                    Err(err @ AppError::HostKeyUnknown { .. }) if asking == Asking::Later => {
                        return Err(err);
                    }
                    Err(err) => {
                        let cause = Arc::new(err);
                        place.failure = Some(Failure {
                            at: Instant::now(),
                            login,
                            refused: is_refusal(&cause),
                            cause: Arc::clone(&cause),
                        });
                        return Err(failed(&name, cause));
                    }
                }
            }
        };
        let kept = Arc::clone(&session);
        tokio::spawn(async move {
            tokio::time::sleep(LINGER).await;
            drop(kept);
        });
        Ok(session)
    }

    fn no_username(&self) -> bool {
        self.username.as_deref().is_none_or(|u| u.trim().is_empty())
    }

    /// A key file may need no passphrase and an agent asks by itself.
    fn no_password(&self) -> bool {
        self.auth == SshAuthMethod::Password && self.password.as_ref().is_none_or(|p| p.is_empty())
    }

    /// Ask for what the login lacks.
    async fn complete(&mut self, asking: Asking, state: &AppState) -> AppResult<()> {
        let (no_username, no_password) = (self.no_username(), self.no_password());
        let Some(missing) = AppError::missing_login(no_username, no_password) else {
            return Ok(());
        };
        if asking != Asking::Person {
            return Err(missing);
        }
        let about = About::Login {
            no_username,
            no_password,
            choices: self.choices.clone(),
        };
        let answer = state.jumps().ask(self, about).await;
        let typed = answer.and_then(|a| a.login).ok_or(AppError::Cancelled)?;
        if let Some(entry) = typed.device {
            // Only one that was offered.
            let entry = self.choices.iter().find(|e| e.id == entry).cloned();
            let entry = entry.ok_or(AppError::Cancelled)?;
            let (id, chosen) = (self.id, entry.id);
            let ep = with_vault(state.vault_slot(), move |vault| {
                let tree = crate::team::full_tree(vault)?;
                crate::target::resolve_jump(vault, &tree, id, Some(chosen))
            })
            .await?;
            (self.username, self.password) = (ep.username, ep.password);
        }
        if self.no_username() {
            self.username = typed.username.map(|u| u.trim().to_owned());
        }
        if self.no_password() {
            self.password = typed.password.map(Zeroizing::new);
        }
        AppError::missing_login(self.no_username(), self.no_password()).map_or(Ok(()), Err)
    }

    async fn connect(
        mut self,
        via: Option<Via>,
        asking: Asking,
        state: &AppState,
    ) -> AppResult<SshSession> {
        self.complete(asking, state).await?;
        let credentials = match &self.auth {
            SshAuthMethod::Password => {
                SshCredentials::Password(self.password.take().unwrap_or_default())
            }
            SshAuthMethod::PrivateKey { path } => SshCredentials::PrivateKeyFile {
                path: PathBuf::from(path),
                passphrase: self.password.take(),
            },
            SshAuthMethod::Agent => SshCredentials::Agent { socket: None },
        };
        let mut config = SshConnectConfig {
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone().unwrap_or_default(),
            credentials,
            host_key_policy: HostKeyPolicy::PinnedSha256(self.pinned.clone().unwrap_or_default()),
            connect_timeout: CONNECT_TIMEOUT,
            keepalive_interval: Some(KEEPALIVE),
            modern_only: self.modern_only,
        };
        let result = match self
            .log_in(config.clone(), via.as_ref(), asking, state)
            .await
        {
            Err(ProtoSshError::HostKeyRejected { fingerprint, .. }) => {
                // Refused before the login: nothing has been sent to this key.
                self.trust(fingerprint.clone(), asking, state).await?;
                config.host_key_policy = HostKeyPolicy::PinnedSha256(fingerprint);
                self.log_in(config, via.as_ref(), asking, state).await
            }
            other => other,
        };
        result.map_err(|err| match &via {
            Some(via) => via.explain(err),
            None => err.into(),
        })
    }

    /// Decide about a host key that is not the pinned one.
    async fn trust(&self, fingerprint: String, asking: Asking, state: &AppState) -> AppResult<()> {
        let (host, port, key) = (self.host.clone(), self.port, fingerprint.clone());
        let decided = with_vault(state.vault_slot(), move |vault| {
            if asking == Asking::Nobody {
                return Err(Identity::SshKey.question(vault, host, port, key)?);
            }
            accept_host_key(vault, host, port, key)
        });
        let changed = match decided.await {
            Err(AppError::HostKeyUnknown { .. }) if asking == Asking::Person => false,
            Err(AppError::HostKeyChanged { .. }) if asking == Asking::Person => true,
            other => return other,
        };
        let about = About::Key {
            fingerprint: fingerprint.clone(),
            changed,
        };
        let answer = state.jumps().ask(self, about).await;
        if !answer.is_some_and(|answer| answer.trust) {
            return Err(AppError::Cancelled);
        }
        let (host, port) = (self.host.clone(), self.port);
        with_vault(state.vault_slot(), move |vault| {
            Identity::SshKey.pin(vault, &host, port, &fingerprint)
        })
        .await
    }

    /// Connect, passing on what the server asks.
    async fn log_in(
        &self,
        config: SshConnectConfig,
        via: Option<&Via>,
        asking: Asking,
        state: &AppState,
    ) -> Result<SshSession, ProtoSshError> {
        let through = via.map(|via| Arc::clone(&via.session));
        if asking != Asking::Person {
            return SshSession::connect_through(config, None, through).await;
        }
        let (tx, mut questions) = mpsc::channel::<LoginQuestion>(1);
        let connect = SshSession::connect_through(config, Some(tx), through);
        tokio::pin!(connect);
        loop {
            let question = tokio::select! {
                result = &mut connect => return result,
                Some(question) = questions.recv() => question,
            };
            let about = About::Prompts {
                title: question.title.clone(),
                text: question.text.clone(),
                prompts: question
                    .prompts
                    .iter()
                    .map(|p| LoginPromptDto {
                        text: p.text.clone(),
                        hidden: p.hidden,
                    })
                    .collect(),
            };
            // The server may hang up in the meantime.
            let answer = tokio::select! {
                result = &mut connect => return result,
                answer = state.jumps().ask(self, about) => answer,
            };
            // Without an answer the question is dropped, which cancels.
            if let Some(answers) = answer.and_then(|answer| answer.answers) {
                let answers = answers.into_iter().map(Zeroizing::new).collect();
                let _ = question.into_answer().send(answers);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_host_has_a_loopback_address_of_its_own() {
        let one = own_loopback("server.example", 3389);
        // Pinned: Windows keeps accepted certificates under it.
        assert_eq!(one, own_loopback(" SERVER.example ", 3389));
        assert_ne!(one, own_loopback("server.example", 3390));
        for n in 0..=255 {
            let at = own_loopback(&format!("10.0.0.{n}"), 3389);
            assert!(at.is_loopback());
            assert!(at.octets()[1] >= 64 && (1..=254).contains(&at.octets()[3]));
        }
        assert_eq!(bare("[2001:db8::1]"), "2001:db8::1");
        assert_eq!(bare(" 10.0.0.1 "), "10.0.0.1");
    }
}
