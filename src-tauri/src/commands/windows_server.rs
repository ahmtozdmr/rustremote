//! The window with the services and the event log of a Windows server, without a
//! remote desktop. Windows only.
//!
//! Services and events have a connection each, made when they are first asked
//! for: one may work where the other does not. The login stays in memory until
//! the window is closed.

use std::sync::Arc;
use std::time::Duration;

use rustremote_core::health::HealthStatus;
use rustremote_core::smb::SmbHost;
use rustremote_core::windows_events::{Event, EventQuery};
use rustremote_core::windows_services::{
    ServerError, Service, ServiceAction, ServiceDetail, ServiceStart,
};
use rustremote_core::NodeId;
use rustremote_proto_ssh::health::probe_tcp_port;
use serde::Serialize;
use tauri::State;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::smb::{target_of, QuickLogin, SmbCredentials, SmbLogin, SmbOpened};
use crate::error::{AppError, AppResult};
use crate::jump::Route;
use crate::service_log::{self, ServiceRecord};
use crate::state::{with_vault, AppState};
use crate::target::resolve;
use crate::windows_server::{needs_new_connection, EventReader, Events, Services};
use crate::worker::Worker;

/// Whether this build has the window.
pub const AVAILABLE: bool = cfg!(windows);

/// Port of file sharing, which also carries services and the older event log.
const SMB: u16 = 445;
/// Port that tells where RPC is.
const RPC: u16 = 135;
/// Windows itself waits 20 s and more when a firewall drops the packets.
const PORT_TIMEOUT: Duration = Duration::from_millis(2500);

/// Which ports of a server answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ports {
    /// 445
    pub smb: bool,
    /// 135
    pub rpc: bool,
}

/// The server behind an open window.
pub struct WindowsServer {
    host: SmbHost,
    login: SmbLogin,
    ports: Ports,
    services: Mutex<Option<Arc<Worker<Services>>>>,
    events: Mutex<Option<Arc<Worker<EventReader>>>>,
}

/// Result of [`windows_server_open`].
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ServerOpened {
    /// The services and events can be asked for.
    Ports(Ports),
    /// No complete login is stored; the UI asks for one.
    Login(SmbOpened),
}

/// Look which ports of a server answer, and note its login for the window `id`,
/// a number the UI has chosen. The login is not tried yet.
#[tauri::command]
pub async fn windows_server_open(
    id: Uuid,
    node_id: Option<String>,
    host_override: Option<String>,
    one_time_creds: Option<SmbCredentials>,
    quick_connect: Option<QuickLogin>,
    state: State<'_, AppState>,
) -> AppResult<ServerOpened> {
    if !AVAILABLE {
        return Err(AppError::Unsupported(
            "Windows servers can only be managed on Windows".into(),
        ));
    }
    let typed = one_time_creds.and_then(SmbLogin::typed);
    let target = target_of(node_id, host_override.as_deref(), quick_connect);
    let endpoint = with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        resolve(vault, target)
    })
    .await?;
    if !endpoint.route.as_ref().is_ok_and(Route::is_direct) {
        return Err(ServerError::JumpServer.into());
    }
    let host = SmbHost::parse(&endpoint.host)?;
    let ports = ports_of(&host, SMB, RPC, PORT_TIMEOUT).await?;
    let login = match typed.map_or_else(|| SmbLogin::stored(endpoint), Ok) {
        Ok(login) => login,
        Err(required) => return Ok(ServerOpened::Login(required)),
    };
    let server = WindowsServer {
        host,
        login,
        ports,
        services: Mutex::default(),
        events: Mutex::default(),
    };
    state.add_windows_server(id, server).await?;
    Ok(ServerOpened::Ports(ports))
}

async fn ports_of(host: &SmbHost, smb: u16, rpc: u16, limit: Duration) -> AppResult<Ports> {
    let is_open = |port| async move {
        let answer = probe_tcp_port(NodeId::new(), &host.address, port, limit).await;
        matches!(answer.status, HealthStatus::Up { .. })
    };
    let (smb, rpc) = tokio::join!(is_open(smb), is_open(rpc));
    if smb || rpc {
        return Ok(Ports { smb, rpc });
    }
    let host = host.address.clone();
    Err(ServerError::NoPort { host }.into())
}

/// The window is closed: its login and connections go. A service that is being
/// restarted is started first.
#[tauri::command]
pub fn windows_server_close(id: Uuid, state: State<'_, AppState>) {
    state.take_windows_server(id);
}

/// Give up a connection that is lost, so that the next question makes a new one.
async fn checked<C, T>(
    slot: &Mutex<Option<Arc<Worker<C>>>>,
    used: &Arc<Worker<C>>,
    result: Result<T, ServerError>,
) -> AppResult<T> {
    if result.as_ref().is_err_and(needs_new_connection) {
        let mut slot = slot.lock().await;
        // Not a new one that somebody else has made meanwhile.
        if slot.as_ref().is_some_and(|now| Arc::ptr_eq(now, used)) {
            *slot = None;
        }
    }
    Ok(result?)
}

impl WindowsServer {
    /// Ask the services, over the connection of the window.
    async fn services<T: Send + 'static>(
        self: Arc<Self>,
        job: impl FnOnce(&mut Services) -> Result<T, ServerError> + Send + 'static,
    ) -> AppResult<T> {
        let worker = {
            let mut slot = self.services.lock().await;
            match &*slot {
                Some(worker) => worker.clone(),
                None => {
                    let server = self.clone();
                    let open = move || Services::open(&server.host, &server.login, server.ports);
                    let worker = Arc::new(Worker::start(open).await??);
                    slot.insert(worker).clone()
                }
            }
        };
        let result = worker.run(job).await?;
        checked(&self.services, &worker, result).await
    }

    /// Ask the event log, which has to be open.
    async fn events<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut EventReader) -> Result<T, ServerError> + Send + 'static,
    ) -> AppResult<T> {
        let worker = self.events.lock().await.clone();
        let worker = worker.ok_or(ServerError::Closed)?;
        let result = worker.run(job).await?;
        checked(&self.events, &worker, result).await
    }

    /// Ask the event log for something else.
    async fn new_events(self: Arc<Self>, query: EventQuery) -> AppResult<EventsDto> {
        let mut slot = self.events.lock().await;
        if let Some(worker) = &*slot {
            let asked = worker.run(move |reader| {
                let events = reader.ask(query)?;
                Ok(EventsDto::new(events, reader.is_old_way()))
            });
            match asked.await? {
                Err(err) if needs_new_connection(&err) => *slot = None,
                result => return Ok(result?),
            }
        }
        let server = self.clone();
        let (first, events) = std::sync::mpsc::channel();
        let worker = Worker::start(move || {
            let (reader, events) =
                EventReader::open(&server.host, &server.login, server.ports, query)?;
            let _ = first.send(EventsDto::new(events, reader.is_old_way()));
            Ok::<_, ServerError>(reader)
        });
        *slot = Some(Arc::new(worker.await??));
        Ok(events.try_recv().map_err(|_| ServerError::Closed)?)
    }
}

/// An event for the UI.
#[derive(Debug, Serialize)]
struct EventDto {
    time: String,
    level: rustremote_core::windows_events::EventLevel,
    source: String,
    id: u32,
}

/// Some events, newest first. Their texts are asked for later.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventsDto {
    events: Vec<EventDto>,
    more: bool,
    /// The texts are those of this computer.
    old_way: bool,
}

impl EventsDto {
    fn new(found: Events, old_way: bool) -> Self {
        let events = found.events.into_iter().map(|event: Event| EventDto {
            time: event.time,
            level: event.level,
            source: event.source,
            id: event.id,
        });
        Self {
            events: events.collect(),
            more: found.more,
            old_way,
        }
    }
}

/// The services of the server.
#[tauri::command]
pub async fn windows_services(id: Uuid, state: State<'_, AppState>) -> AppResult<Vec<Service>> {
    state.windows_server(id)?.services(Services::list).await
}

/// When these services start. Slow, so the UI asks for a few at a time.
#[tauri::command]
pub async fn windows_service_starts(
    id: Uuid,
    names: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<Vec<ServiceStart>> {
    let job = move |services: &mut Services| {
        let starts = names.into_iter().map(|name| services.start_of(name));
        starts.collect()
    };
    state.windows_server(id)?.services(job).await
}

/// More about one service, before something is done with it.
#[tauri::command]
pub async fn windows_service_detail(
    id: Uuid,
    name: String,
    state: State<'_, AppState>,
) -> AppResult<ServiceDetail> {
    let job = move |services: &mut Services| services.detail(&name);
    state.windows_server(id)?.services(job).await
}

/// Start, stop or restart a service. The person has agreed, also that the
/// services `agreed` are stopped with it. Returns those that do not run again.
#[tauri::command]
pub async fn windows_service_act(
    id: Uuid,
    name: String,
    action: ServiceAction,
    agreed: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<Vec<String>> {
    let server = state.windows_server(id)?;
    let at_work = state.service_at_work();
    let host = server.host.address.clone();
    let account = server.login.account();
    let job = move |services: &mut Services| {
        tracing::info!("services: {action:?} {name} on {host}");
        let result = services.act(&name, action, &agreed);
        if let Err(err) = &result {
            tracing::warn!("services: {action:?} {name} on {host}: {err}");
        }
        let problem = match &result {
            Ok(left) if left.is_empty() => None,
            Ok(left) => Some(format!("not running again: {}", left.join(", "))),
            Err(ServerError::Slow { service }) => Some(format!("no answer in time: {service}")),
            Err(ServerError::Dependents(title)) => Some(format!("not agreed to stop: {title}")),
            Err(ServerError::Failed { code, .. }) => Some(format!("Windows error {code}")),
            Err(err) => Some(err.to_string()),
        };
        service_log::record(&ServiceRecord {
            system: "windows",
            action: match action {
                ServiceAction::Start => "start",
                ServiceAction::Stop => "stop",
                ServiceAction::Restart => "restart",
            },
            service: &name,
            with: &agreed,
            host: &host,
            account: &account,
            problem: problem.as_deref(),
        });
        drop(at_work);
        result
    };
    server.services(job).await
}

/// The newest events of `query`.
#[tauri::command]
pub async fn windows_events(
    id: Uuid,
    query: EventQuery,
    state: State<'_, AppState>,
) -> AppResult<EventsDto> {
    state.windows_server(id)?.new_events(query).await
}

/// Older events of the last query.
#[tauri::command]
pub async fn windows_events_more(id: Uuid, state: State<'_, AppState>) -> AppResult<EventsDto> {
    let job = |reader: &mut EventReader| Ok(EventsDto::new(reader.next()?, reader.is_old_way()));
    state.windows_server(id)?.events(job).await
}

/// Texts of `count` events of the last query, from the one at `from` on.
#[tauri::command]
pub async fn windows_event_texts(
    id: Uuid,
    from: usize,
    count: usize,
    state: State<'_, AppState>,
) -> AppResult<Vec<Option<String>>> {
    let job = move |reader: &mut EventReader| {
        let places = from..from.saturating_add(count.min(100));
        Ok(places.map(|at| reader.text(at)).collect())
    };
    state.windows_server(id)?.events(job).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_open_port_is_enough() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        let closed = {
            let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            other.local_addr().unwrap().port()
        };
        let host = SmbHost::parse("127.0.0.1").unwrap();
        let ports = |smb, rpc| {
            let host = host.clone();
            async move { ports_of(&host, smb, rpc, Duration::from_secs(3)).await }
        };
        let found = ports(open, closed).await.unwrap();
        assert_eq!(
            found,
            Ports {
                smb: true,
                rpc: false
            }
        );
        let found = ports(closed, open).await.unwrap();
        assert_eq!(
            found,
            Ports {
                smb: false,
                rpc: true
            }
        );
        let err = ports(closed, closed).await.unwrap_err();
        assert_eq!(err.code(), "win_no_port");
    }

    #[test]
    fn answers_for_the_ui() {
        let json = |opened: &ServerOpened| serde_json::to_string(opened).unwrap();
        let ports = Ports {
            smb: true,
            rpc: false,
        };
        assert_eq!(
            json(&ServerOpened::Ports(ports)),
            r#"{"smb":true,"rpc":false}"#
        );
        let required = SmbOpened::CredentialsRequired {
            username: None,
            domain: None,
        };
        assert_eq!(
            json(&ServerOpened::Login(required)),
            r#"{"status":"credentials_required","username":null,"domain":null}"#
        );
    }
}
