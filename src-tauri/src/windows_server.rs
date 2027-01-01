//! Services and event log of another Windows computer, through the interfaces of
//! Windows itself: the service control manager and the event log. Nothing is
//! installed or started on the server for it.
//!
//! The login of the vault is used by one thread only ([`Session`]): Windows then
//! shows it to the server, over the port of file sharing (445) as well as over
//! RPC (135 and a port the server chooses). It is never on a command line.

use std::collections::HashMap;
use std::ffi::c_void;
use std::time::Duration;

use rustremote_core::smb::{login_names, Share, SmbHost, ERROR_ACCOUNT_DISABLED, NO_ERROR};
use rustremote_core::windows_events::{
    fill_message, parse_event, parse_records, Event, EventQuery, Record,
};
use rustremote_core::windows_services::{
    act, is_lost, is_part_of_windows, ActError, Dependent, ServerError, ServerFailure, Service,
    ServiceAction, ServiceControl, ServiceDetail, ServiceStart, ServiceState, StartKind,
    ERROR_ACCESS_DENIED, RPC_S_SERVER_UNAVAILABLE,
};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{FreeLibrary, GetLastError, HANDLE, HMODULE};
use windows::Win32::Security::{
    LogonUserW, LOGON32_LOGON_NEW_CREDENTIALS, LOGON32_PROVIDER_WINNT50,
};
use windows::Win32::System::Diagnostics::Debug::{
    FormatMessageW, FORMAT_MESSAGE_FROM_HMODULE, FORMAT_MESSAGE_IGNORE_INSERTS,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::EventLog::{
    CloseEventLog, EvtClose, EvtFormatMessage, EvtFormatMessageEvent, EvtNext,
    EvtOpenPublisherMetadata, EvtOpenSession, EvtQuery, EvtQueryChannelPath,
    EvtQueryReverseDirection, EvtRender, EvtRenderEventXml, EvtRpcLogin, EvtRpcLoginAuthNegotiate,
    OpenEventLogW, ReadEventLogW, EVENTLOG_SEQUENTIAL_READ, EVT_HANDLE, EVT_RPC_LOGIN,
    READ_EVENT_LOG_READ_FLAGS,
};
use windows::Win32::System::LibraryLoader::{
    LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE,
};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, EnumDependentServicesW, EnumServicesStatusExW,
    OpenSCManagerW, OpenServiceW, QueryServiceConfig2W, QueryServiceConfigW, QueryServiceStatusEx,
    StartServiceW, ENUM_SERVICE_STATUSW, ENUM_SERVICE_STATUS_PROCESSW, QUERY_SERVICE_CONFIGW,
    SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE,
    SC_STATUS_PROCESS_INFO, SERVICE_ACTIVE, SERVICE_AUTO_START, SERVICE_CONFIG,
    SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONFIG_TRIGGER_INFO, SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO,
    SERVICE_DESCRIPTIONW, SERVICE_ENUMERATE_DEPENDENTS, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS,
    SERVICE_START, SERVICE_STATE_ALL, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOP,
    SERVICE_TRIGGER_INFO, SERVICE_WIN32,
};

use crate::commands::smb::SmbLogin;
use crate::commands::windows_server::Ports;
use crate::smb::{cancel, connect, wide, Handle, Impersonation};

type Win32<T> = Result<T, u32>;

const MORE_DATA: u32 = 234;
const INSUFFICIENT_BUFFER: u32 = 122;
const NO_MORE_ITEMS: u32 = 259;
const HANDLE_EOF: u32 = 38;
const TIMEOUT: u32 = 1460;
/// `EVENTLOG_BACKWARDS_READ`
const BACKWARDS_READ: u32 = 8;
const LOGON_FAILURE: u32 = 1326;
/// `RPC_S_SEC_PKG_ERROR`: what the server refused was the login.
const SECURITY_PACKAGE: u32 = 1825;

fn code_of(err: &windows::core::Error) -> u32 {
    let code = err.code().0 as u32;
    // HRESULT_FROM_WIN32
    if code >> 16 == 0x8007 {
        code & 0xffff
    } else {
        code
    }
}

fn failure(code: u32) -> ServerError {
    let system = std::io::Error::from_raw_os_error(code as i32).to_string();
    ServerError::Failed {
        failure: ServerFailure::from_code(code),
        code,
        // The code is in the message already.
        system: system.replace(&format!(" (os error {code})"), ""),
    }
}

/// A string of Windows; empty for a null pointer.
///
/// # Safety
/// `text` is null or ends with a zero.
unsafe fn text(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: not null, so it ends with a zero, as the caller promises.
    String::from_utf16_lossy(unsafe { text.as_wide() })
}

/// The login this thread shows to other computers. Its own programs and files
/// are used as before. Ends when dropped, with its connections.
struct Session {
    /// Connection that carries the login to the port of file sharing.
    ipc: Option<String>,
    // In this order: the thread stops using the token, then it is closed.
    _acting: Option<Impersonation>,
    _token: Option<Handle>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(ipc) = &self.ipc {
            cancel(ipc);
        }
    }
}

/// `DOMAIN\user` in the two parts Windows wants; `user@domain` stays whole.
fn split(name: &str) -> (Option<&str>, &str) {
    match name.split_once('\\') {
        Some((domain, user)) => (Some(domain), user),
        None => (None, name),
    }
}

/// Call `open` with the login, under each name it may have on the server.
fn log_in<T>(
    host: &SmbHost,
    login: &SmbLogin,
    ports: Ports,
    mut open: impl FnMut(Option<(&str, &[u16])>) -> Win32<T>,
) -> Result<(T, Session), ServerError> {
    let SmbLogin::User {
        username,
        domain,
        password,
    } = login
    else {
        let session = Session {
            ipc: None,
            _acting: None,
            _token: None,
        };
        return Ok((open(None).map_err(failure)?, session));
    };
    let password = wide(password);
    let mut last = LOGON_FAILURE;
    for name in login_names(host, domain.as_deref(), username) {
        let (domain, user) = split(&name);
        let (domain, user) = (domain.map(wide), wide(user));
        let mut token = HANDLE::default();
        // Like `runas /netonly`: this computer does not check the login, and
        // the connections of the Windows session stay out of it.
        // SAFETY: every pointer is null or a NUL-terminated buffer outliving the call.
        let made = unsafe {
            LogonUserW(
                PCWSTR(user.as_ptr()),
                domain
                    .as_ref()
                    .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                PCWSTR(password.as_ptr()),
                LOGON32_LOGON_NEW_CREDENTIALS,
                LOGON32_PROVIDER_WINNT50,
                &mut token,
            )
        };
        made.map_err(|err| failure(code_of(&err)))?;
        let token = Handle(token);
        let acting = Impersonation::start(&token).map_err(|err| failure(code_of(&err)))?;
        let mut session = Session {
            ipc: None,
            _acting: Some(acting),
            _token: Some(token),
        };
        if ports.smb {
            // Tells a wrong password from a missing right, which the services do not.
            let path = Share::Root.login_path(host);
            last = connect(&path, false, None, false);
            match last {
                NO_ERROR => session.ipc = Some(path),
                LOGON_FAILURE | ERROR_ACCOUNT_DISABLED => continue,
                // File sharing is off, but RPC may work.
                _ if ports.rpc => {}
                code => return Err(failure(code)),
            }
        }
        match open(Some((&name, &password))) {
            Ok(opened) => return Ok((opened, session)),
            Err(code) => last = code,
        }
        // The server has accepted the name: another one would not be better.
        if session.ipc.is_some()
            || !matches!(last, LOGON_FAILURE | ERROR_ACCESS_DENIED | SECURITY_PACKAGE)
        {
            break;
        }
    }
    Err(failure(last))
}

/// Closed when dropped.
struct ServiceHandle(SC_HANDLE);

impl Drop for ServiceHandle {
    fn drop(&mut self) {
        // SAFETY: owned, and closed only here.
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

/// Ask with a growing buffer. `ask` gets the buffer and where Windows writes the
/// size it needs. The buffer is made of `u64` for the alignment of what is in it.
fn grown(
    mut ask: impl FnMut(&mut [u64], &mut u32) -> windows::core::Result<()>,
) -> Win32<Vec<u64>> {
    let mut buffer = vec![0u64; 128];
    for _ in 0..8 {
        let mut needed = 0;
        match ask(&mut buffer, &mut needed) {
            Ok(()) => return Ok(buffer),
            Err(err) => match code_of(&err) {
                MORE_DATA | INSUFFICIENT_BUFFER => {
                    // The list may grow between two questions.
                    let size = (needed as usize / 8 + 1) * 5 / 4;
                    buffer = vec![0; size.max(buffer.len() * 2)];
                }
                code => return Err(code),
            },
        }
    }
    Err(INSUFFICIENT_BUFFER)
}

fn as_bytes(buffer: &mut [u64]) -> &mut [u8] {
    // SAFETY: the same memory; every byte is a valid `u8`.
    unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), size_of_val(buffer)) }
}

/// Whether nothing better can come from this server without a new connection.
pub fn needs_new_connection(err: &ServerError) -> bool {
    matches!(err, ServerError::Failed { code, .. } if is_lost(*code))
}

/// The services of a server.
pub struct Services {
    manager: ServiceHandle,
    _session: Session,
}

impl Services {
    /// Connect. Where only port 445 answers, Windows tries the other way first
    /// and needs more than 20 seconds.
    pub fn open(host: &SmbHost, login: &SmbLogin, ports: Ports) -> Result<Self, ServerError> {
        let machine = wide(&format!(r"\\{}", host.unc));
        let (manager, session) = log_in(host, login, ports, |_| {
            // SAFETY: `machine` is NUL-terminated and outlives the call.
            let opened = unsafe {
                OpenSCManagerW(
                    PCWSTR(machine.as_ptr()),
                    PCWSTR::null(),
                    SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
                )
            };
            opened.map(ServiceHandle).map_err(|err| code_of(&err))
        })?;
        Ok(Self {
            manager,
            _session: session,
        })
    }

    /// All services; drivers are left out.
    pub fn list(&mut self) -> Result<Vec<Service>, ServerError> {
        let mut found = Vec::new();
        let mut buffer = vec![0u64; 32 * 1024];
        let mut resume = 0;
        loop {
            let (mut needed, mut count) = (0, 0);
            // SAFETY: the buffer is given with its size, the numbers outlive the call.
            let asked = unsafe {
                EnumServicesStatusExW(
                    self.manager.0,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_STATE_ALL,
                    Some(as_bytes(&mut buffer)),
                    &mut needed,
                    &mut count,
                    Some(&mut resume),
                    PCWSTR::null(),
                )
            };
            let code = asked.map_or_else(|err| code_of(&err), |()| NO_ERROR);
            if code != NO_ERROR && code != MORE_DATA {
                return Err(failure(code));
            }
            // SAFETY: Windows wrote `count` structures at the start of the
            // buffer; their strings are in the buffer too.
            let entries = unsafe {
                std::slice::from_raw_parts(
                    buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                    count as usize,
                )
            };
            for entry in entries {
                let status = entry.ServiceStatusProcess;
                found.push(Service {
                    // SAFETY: see above.
                    name: unsafe { text(entry.lpServiceName) },
                    title: unsafe { text(entry.lpDisplayName) },
                    state: ServiceState::from_code(status.dwCurrentState.0),
                    pid: status.dwProcessId,
                    exit_code: status.dwWin32ExitCode,
                });
            }
            if code == NO_ERROR {
                return Ok(found);
            }
            if count == 0 {
                buffer = vec![0; buffer.len() * 2];
            }
        }
    }

    fn service(&self, name: &str, access: u32) -> Win32<ServiceHandle> {
        let name = wide(name);
        // SAFETY: `name` is NUL-terminated and outlives the call.
        let opened = unsafe { OpenServiceW(self.manager.0, PCWSTR(name.as_ptr()), access) };
        opened.map(ServiceHandle).map_err(|err| code_of(&err))
    }

    /// When a service starts. What Windows does not tell is left open: some
    /// services keep it from administrators too.
    pub fn start_of(&mut self, name: String) -> Result<ServiceStart, ServerError> {
        let mut found = ServiceStart {
            name,
            start: None,
            triggered: false,
            system: false,
        };
        let service = match self.service(&found.name, SERVICE_QUERY_CONFIG) {
            Ok(service) => service,
            Err(code) if is_lost(code) => return Err(failure(code)),
            Err(_) => return Ok(found),
        };
        let (start, program) = match config(&service) {
            // SAFETY: Windows wrote the structure at the start of the buffer,
            // and its strings behind it.
            Ok(buffer) => unsafe {
                let config = &*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>();
                (config.dwStartType, text(config.lpBinaryPathName))
            },
            Err(code) if is_lost(code) => return Err(failure(code)),
            Err(_) => return Ok(found),
        };
        found.system = is_part_of_windows(&program);
        let mut delayed = false;
        if start == SERVICE_AUTO_START {
            delayed = more(&service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO).is_ok_and(|buffer| {
                // SAFETY: as above.
                unsafe { &*buffer.as_ptr().cast::<SERVICE_DELAYED_AUTO_START_INFO>() }
                    .fDelayedAutostart
                    .as_bool()
            });
            found.triggered = more(&service, SERVICE_CONFIG_TRIGGER_INFO).is_ok_and(|buffer| {
                // SAFETY: as above.
                unsafe { (*buffer.as_ptr().cast::<SERVICE_TRIGGER_INFO>()).cTriggers > 0 }
            });
        }
        found.start = Some(StartKind::from_code(start.0, delayed));
        Ok(found)
    }

    /// Account, program, description and what depends on it now.
    pub fn detail(&mut self, name: &str) -> Result<ServiceDetail, ServerError> {
        let service = self.service(name, SERVICE_QUERY_CONFIG).map_err(failure)?;
        let buffer = config(&service).map_err(failure)?;
        // SAFETY: Windows wrote the structure at the start of the buffer, and
        // its strings behind it.
        let (account, program) = unsafe {
            let config = &*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            (
                text(config.lpServiceStartName),
                text(config.lpBinaryPathName),
            )
        };
        let description = more(&service, SERVICE_CONFIG_DESCRIPTION).map_or_else(
            |_| String::new(),
            // SAFETY: as above.
            |buffer| unsafe {
                text((*buffer.as_ptr().cast::<SERVICE_DESCRIPTIONW>()).lpDescription)
            },
        );
        Ok(ServiceDetail {
            account,
            program,
            description,
            dependents: self.dependents(name).map_err(failure)?,
        })
    }

    /// Start, stop or restart a service; see [`act`].
    pub fn act(
        &mut self,
        name: &str,
        action: ServiceAction,
        agreed: &[String],
    ) -> Result<Vec<String>, ServerError> {
        act(self, name, action, agreed).map_err(|err| match err {
            ActError::Code(code) => failure(code),
            ActError::Slow(service) => ServerError::Slow { service },
            ActError::Dependents(title) => ServerError::Dependents(title),
        })
    }
}

fn config(service: &ServiceHandle) -> Win32<Vec<u64>> {
    grown(|buffer, needed| {
        let size = size_of_val(buffer) as u32;
        // SAFETY: the buffer has this size and is aligned for the structure.
        unsafe { QueryServiceConfigW(service.0, Some(buffer.as_mut_ptr().cast()), size, needed) }
    })
}

fn more(service: &ServiceHandle, what: SERVICE_CONFIG) -> Win32<Vec<u64>> {
    grown(|buffer, needed| {
        // SAFETY: the buffer is given with its size.
        unsafe { QueryServiceConfig2W(service.0, what, Some(as_bytes(buffer)), needed) }
    })
}

impl ServiceControl for Services {
    fn state(&mut self, name: &str) -> Win32<(ServiceState, u32)> {
        let service = self.service(name, SERVICE_QUERY_STATUS)?;
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        // SAFETY: the buffer is the structure Windows writes.
        let asked = unsafe {
            let bytes = std::slice::from_raw_parts_mut(
                (&raw mut status).cast::<u8>(),
                size_of::<SERVICE_STATUS_PROCESS>(),
            );
            QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed)
        };
        asked.map_err(|err| code_of(&err))?;
        let state = ServiceState::from_code(status.dwCurrentState.0);
        Ok((state, status.dwWin32ExitCode))
    }

    fn start(&mut self, name: &str) -> Win32<()> {
        let service = self.service(name, SERVICE_START)?;
        // SAFETY: the handle is open.
        unsafe { StartServiceW(service.0, None) }.map_err(|err| code_of(&err))
    }

    fn stop(&mut self, name: &str) -> Win32<()> {
        let service = self.service(name, SERVICE_STOP)?;
        let mut status = SERVICE_STATUS::default();
        // SAFETY: the handle is open, `status` outlives the call.
        unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) }
            .map_err(|err| code_of(&err))
    }

    fn dependents(&mut self, name: &str) -> Win32<Vec<Dependent>> {
        let service = self.service(name, SERVICE_ENUMERATE_DEPENDENTS)?;
        let mut count = 0;
        let buffer = grown(|buffer, needed| {
            let size = size_of_val(buffer) as u32;
            // SAFETY: the buffer has this size and is aligned for the structures.
            unsafe {
                EnumDependentServicesW(
                    service.0,
                    SERVICE_ACTIVE,
                    Some(buffer.as_mut_ptr().cast()),
                    size,
                    needed,
                    &mut count,
                )
            }
        })?;
        // SAFETY: Windows wrote `count` structures at the start of the buffer,
        // and their strings behind them.
        let entries = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr().cast::<ENUM_SERVICE_STATUSW>(),
                count as usize,
            )
        };
        let entries = entries.iter().map(|entry| Dependent {
            // SAFETY: see above.
            name: unsafe { text(entry.lpServiceName) },
            title: unsafe { text(entry.lpDisplayName) },
        });
        Ok(entries.collect())
    }

    fn wait(&mut self, looks: u32) -> bool {
        std::thread::sleep(Duration::from_millis(500));
        looks < 120
    }
}

/// Closed when dropped.
struct EventHandle(EVT_HANDLE);

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: owned, and closed only here.
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

/// Closed when dropped.
struct LogHandle(HANDLE);

impl Drop for LogHandle {
    fn drop(&mut self) {
        // SAFETY: owned, and closed only here.
        unsafe {
            let _ = CloseEventLog(self.0);
        }
    }
}

/// How the events are read.
enum Reader {
    /// "Remote Event Log Management" over RPC.
    Rpc {
        /// Events shown so far, for their texts.
        shown: Vec<(EventHandle, Event)>,
        results: Option<EventHandle>,
        /// By source; `None` if the server has no texts of it.
        publishers: HashMap<String, Option<EventHandle>>,
        server: EventHandle,
    },
    /// The older interface over the port of file sharing.
    Old {
        shown: Vec<Record>,
        log: Option<(LogHandle, EventQuery)>,
        /// Read, but not asked for yet.
        waiting: std::collections::VecDeque<Record>,
        machine: String,
    },
}

/// Some events, newest first.
pub struct Events {
    /// The events.
    pub events: Vec<Event>,
    /// There may be older ones.
    pub more: bool,
}

/// The event log of a server.
pub struct EventReader {
    reader: Reader,
    _session: Session,
}

/// Events one step gives.
const STEP: usize = 100;
/// Records of the older interface looked through in one step.
const LOOK_THROUGH: usize = 20_000;

impl EventReader {
    /// Connect the better way that works, and read the newest events of `query`.
    pub fn open(
        host: &SmbHost,
        login: &SmbLogin,
        ports: Ports,
        query: EventQuery,
    ) -> Result<(Self, Events), ServerError> {
        let mut problem = None;
        if ports.rpc {
            let opened = log_in(host, login, ports, |login| {
                let server = open_session(host, login)?;
                let mut reader = Reader::Rpc {
                    shown: Vec::new(),
                    results: None,
                    publishers: HashMap::new(),
                    server,
                };
                // Windows connects with the first question.
                let events = reader.ask(query)?;
                Ok((reader, events))
            });
            match opened {
                Ok(((reader, events), session)) => {
                    return Ok((
                        Self {
                            reader,
                            _session: session,
                        },
                        events,
                    ))
                }
                // Its firewall rule is off, but file sharing may be open.
                Err(ServerError::Failed { code, .. })
                    if ports.smb && (is_lost(code) || code == TIMEOUT) =>
                {
                    tracing::info!("events: no RPC (Windows error {code}), trying port 445");
                    problem = Some(code);
                }
                Err(err) => return Err(err),
            }
        }
        if !ports.smb {
            return Err(failure(problem.unwrap_or(RPC_S_SERVER_UNAVAILABLE)));
        }
        let ((reader, events), session) = log_in(host, login, ports, |_| {
            let mut reader = Reader::Old {
                shown: Vec::new(),
                log: None,
                waiting: std::collections::VecDeque::new(),
                machine: format!(r"\\{}", host.unc),
            };
            let events = reader.ask(query)?;
            Ok((reader, events))
        })?;
        Ok((
            Self {
                reader,
                _session: session,
            },
            events,
        ))
    }

    /// Whether the texts come from this computer, as the server only gives the data.
    pub fn is_old_way(&self) -> bool {
        matches!(self.reader, Reader::Old { .. })
    }

    /// The newest events of another `query`.
    pub fn ask(&mut self, query: EventQuery) -> Result<Events, ServerError> {
        self.reader.ask(query).map_err(failure)
    }

    /// Older events of the last query.
    pub fn next(&mut self) -> Result<Events, ServerError> {
        self.reader.next().map_err(failure)
    }

    /// Text of the event `at`, counted from the newest one of the query.
    pub fn text(&mut self, at: usize) -> Option<String> {
        match &mut self.reader {
            Reader::Rpc {
                shown,
                publishers,
                server,
                ..
            } => {
                let (handle, event) = shown.get(at)?;
                let publisher = publishers
                    .entry(event.source.clone())
                    .or_insert_with(|| open_publisher(server, &event.source));
                let text = publisher.as_ref().and_then(|p| event_text(p, handle));
                text.or_else(|| data_text(&event.data))
            }
            Reader::Old { shown, log, .. } => {
                let record = shown.get(at)?;
                let (_, query) = log.as_ref()?;
                let template = local_template(query.log.name(), &record.source, record.message);
                template
                    .map(|template| fill_message(&template, &record.strings))
                    .filter(|text| !text.is_empty())
                    .or_else(|| data_text(&record.strings))
            }
        }
    }
}

fn data_text(data: &[String]) -> Option<String> {
    let parts: Vec<_> = data.iter().filter(|part| !part.is_empty()).collect();
    (!parts.is_empty()).then(|| {
        let parts: Vec<_> = parts.into_iter().map(String::as_str).collect();
        parts.join(" | ")
    })
}

fn open_session(host: &SmbHost, login: Option<(&str, &[u16])>) -> Win32<EventHandle> {
    let mut server = wide(&host.unc);
    let (domain, user) = login.map_or((None, None), |(name, _)| {
        let (domain, user) = split(name);
        (domain.map(wide), Some(wide(user)))
    });
    let pointer = |text: &Option<zeroize::Zeroizing<Vec<u16>>>| {
        text.as_ref()
            .map_or(PWSTR::null(), |t| PWSTR(t.as_ptr().cast_mut()))
    };
    let login = EVT_RPC_LOGIN {
        Server: PWSTR(server.as_mut_ptr()),
        User: pointer(&user),
        Domain: pointer(&domain),
        Password: login.map_or(PWSTR::null(), |(_, p)| PWSTR(p.as_ptr().cast_mut())),
        Flags: EvtRpcLoginAuthNegotiate.0,
    };
    // SAFETY: the structure for this kind of login; its strings are only read
    // and outlive the call.
    let opened =
        unsafe { EvtOpenSession(EvtRpcLogin, (&raw const login).cast::<c_void>(), None, None) };
    opened.map(EventHandle).map_err(|err| code_of(&err))
}

impl Reader {
    fn ask(&mut self, query: EventQuery) -> Win32<Events> {
        let name = wide(query.log.name());
        match self {
            Self::Rpc {
                shown,
                results,
                server,
                ..
            } => {
                shown.clear();
                *results = None;
                let xpath = wide(&query.xpath());
                // SAFETY: the session is open, the strings are NUL-terminated
                // and outlive the call.
                let found = unsafe {
                    EvtQuery(
                        Some(server.0),
                        PCWSTR(name.as_ptr()),
                        PCWSTR(xpath.as_ptr()),
                        EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
                    )
                };
                *results = Some(EventHandle(found.map_err(|err| code_of(&err))?));
            }
            Self::Old {
                shown,
                log,
                waiting,
                machine,
            } => {
                shown.clear();
                waiting.clear();
                let machine = wide(machine);
                // SAFETY: as above.
                let opened =
                    unsafe { OpenEventLogW(PCWSTR(machine.as_ptr()), PCWSTR(name.as_ptr())) };
                *log = Some((LogHandle(opened.map_err(|err| code_of(&err))?), query));
            }
        }
        self.next()
    }

    fn next(&mut self) -> Win32<Events> {
        match self {
            Self::Rpc { shown, results, .. } => {
                let Some(results) = results else {
                    return Ok(Events {
                        events: Vec::new(),
                        more: false,
                    });
                };
                let before = shown.len();
                let more = next_events(results, shown)?;
                let events = shown[before..].iter().map(|(_, event)| event.clone());
                Ok(Events {
                    events: events.collect(),
                    more,
                })
            }
            Self::Old {
                shown,
                log,
                waiting,
                ..
            } => {
                let before = shown.len();
                let more = match log {
                    Some((log, query)) => next_records(log, *query, waiting, shown)?,
                    None => false,
                };
                let events = shown[before..].iter().map(event_of);
                Ok(Events {
                    events: events.collect(),
                    more,
                })
            }
        }
    }
}

/// Fill `shown` with the next step of events; false when there are no more.
fn next_events(results: &EventHandle, shown: &mut Vec<(EventHandle, Event)>) -> Win32<bool> {
    let full = shown.len() + STEP;
    while shown.len() < full {
        let mut handles = [0isize; 25];
        let mut count = 0;
        // SAFETY: the query is open, the buffers outlive the call.
        let asked = unsafe { EvtNext(results.0, &mut handles, 30_000, 0, &mut count) };
        if let Err(err) = asked {
            return match code_of(&err) {
                NO_MORE_ITEMS => Ok(false),
                code => Err(code),
            };
        }
        for handle in &handles[..count as usize] {
            let handle = EventHandle(EVT_HANDLE(*handle));
            // An event that cannot be read is left out, not the whole list.
            if let Some(event) = render(&handle).as_deref().and_then(parse_event) {
                shown.push((handle, event));
            }
        }
    }
    Ok(true)
}

fn render(event: &EventHandle) -> Option<String> {
    let mut buffer = vec![0u16; 4096];
    loop {
        let (mut used, mut count) = (0, 0);
        let size = size_of_val(&buffer[..]) as u32;
        // SAFETY: the buffer has the size given.
        let done = unsafe {
            EvtRender(
                None,
                event.0,
                EvtRenderEventXml.0,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
                &mut count,
            )
        };
        match done {
            Ok(()) => {
                buffer.truncate(used as usize / 2);
                return Some(String::from_utf16_lossy(&buffer));
            }
            Err(err) if code_of(&err) == INSUFFICIENT_BUFFER && used > size => {
                buffer = vec![0; used as usize / 2 + 1];
            }
            Err(_) => return None,
        }
    }
}

/// The texts of `source`: those of the server, as this computer may have others.
fn open_publisher(server: &EventHandle, source: &str) -> Option<EventHandle> {
    let source = wide(source);
    [Some(server.0), None].into_iter().find_map(|session| {
        // SAFETY: the session is open or none, the string is NUL-terminated.
        let opened = unsafe {
            EvtOpenPublisherMetadata(session, PCWSTR(source.as_ptr()), PCWSTR::null(), 0, 0)
        };
        opened.ok().map(EventHandle)
    })
}

fn event_text(publisher: &EventHandle, event: &EventHandle) -> Option<String> {
    let mut buffer = vec![0u16; 1024];
    for _ in 0..3 {
        let mut used = 0;
        // SAFETY: both handles are open, the buffer is given with its size.
        let done = unsafe {
            EvtFormatMessage(
                Some(publisher.0),
                Some(event.0),
                0,
                None,
                EvtFormatMessageEvent.0,
                Some(&mut buffer),
                &mut used,
            )
        };
        match done.map_err(|err| code_of(&err)) {
            Ok(()) => {
                let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
                let text = String::from_utf16_lossy(&buffer[..end]).trim().to_owned();
                return (!text.is_empty()).then_some(text);
            }
            Err(INSUFFICIENT_BUFFER) => buffer = vec![0; used as usize + 1],
            Err(_) => return None,
        }
    }
    None
}

fn event_of(record: &Record) -> Event {
    let time = jiff::Timestamp::from_second(record.time.into()).unwrap_or_default();
    Event {
        time: time.to_string(),
        level: record.level,
        source: record.source.clone(),
        id: record.id(),
        data: Vec::new(),
    }
}

/// Fill `shown` with the next step of records; false when there are no more.
fn next_records(
    log: &LogHandle,
    query: EventQuery,
    waiting: &mut std::collections::VecDeque<Record>,
    shown: &mut Vec<Record>,
) -> Win32<bool> {
    let now = jiff::Timestamp::now().as_second().max(0) as u64;
    let full = shown.len() + STEP;
    // `u32` for the alignment of the records; the most one call gives is 512 KB.
    let mut buffer = vec![0u32; 16 * 1024];
    let mut looked = 0;
    loop {
        while let Some(record) = waiting.pop_front() {
            looked += 1;
            if query.is_before(&record, now) {
                waiting.clear();
                return Ok(false);
            }
            if query.wants(&record, now) {
                shown.push(record);
                if shown.len() == full {
                    return Ok(true);
                }
            }
        }
        if looked >= LOOK_THROUGH {
            return Ok(true);
        }
        let (mut read, mut needed) = (0, 0);
        let flags = BACKWARDS_READ | EVENTLOG_SEQUENTIAL_READ.0;
        // SAFETY: the log is open, the buffer has the size given.
        let done = unsafe {
            ReadEventLogW(
                log.0,
                READ_EVENT_LOG_READ_FLAGS(flags),
                0,
                buffer.as_mut_ptr().cast(),
                size_of_val(&buffer[..]) as u32,
                &mut read,
                &mut needed,
            )
        };
        match done.map_err(|err| code_of(&err)) {
            Ok(()) => {
                // SAFETY: the same memory, as far as Windows wrote it.
                let bytes = unsafe {
                    std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), read as usize)
                };
                let records = parse_records(bytes);
                if records.is_empty() {
                    return Ok(false);
                }
                waiting.extend(records);
            }
            Err(HANDLE_EOF) => return Ok(false),
            Err(INSUFFICIENT_BUFFER) if needed as usize > size_of_val(&buffer[..]) => {
                buffer = vec![0; needed as usize / 4 + 1];
            }
            Err(code) => return Err(code),
        }
    }
}

/// Text of a message of `source` on this computer: Windows has the same sources
/// almost everywhere.
fn local_template(log: &str, source: &str, message: u32) -> Option<String> {
    // A source is a name, never a path of the registry.
    if source.contains('\\') {
        return None;
    }
    let key = format!(r"SYSTEM\CurrentControlSet\Services\EventLog\{log}\{source}");
    let files = registry_text(&key, "EventMessageFile")?;
    files.split(';').find_map(|file| {
        let file = wide(file.trim());
        // SAFETY: NUL-terminated. The file is opened for its texts only, no code
        // of it runs; only administrators of this computer write this key.
        let module = unsafe {
            LoadLibraryExW(
                PCWSTR(file.as_ptr()),
                None,
                LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
            )
        }
        .ok()?;
        let text = module_message(module, message);
        // SAFETY: loaded above and not used again.
        unsafe {
            let _ = FreeLibrary(module);
        }
        text
    })
}

fn module_message(module: HMODULE, message: u32) -> Option<String> {
    let mut buffer = vec![0u16; 32 * 1024];
    // SAFETY: the module is loaded, the buffer has the size given, and nothing
    // is inserted into the text.
    let length = unsafe {
        FormatMessageW(
            FORMAT_MESSAGE_FROM_HMODULE | FORMAT_MESSAGE_IGNORE_INSERTS,
            Some(module.0.cast_const()),
            message,
            0,
            PWSTR(buffer.as_mut_ptr()),
            buffer.len() as u32,
            None,
        )
    };
    if length == 0 {
        // SAFETY: no arguments.
        tracing::debug!("events: no text for {message:#x}: {:?}", unsafe {
            GetLastError()
        });
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// A string of `HKEY_LOCAL_MACHINE`, with the variables in it filled in.
fn registry_text(key: &str, value: &str) -> Option<String> {
    let (key, value) = (wide(key), wide(value));
    let mut buffer = vec![0u16; 4096];
    let mut size = size_of_val(&buffer[..]) as u32;
    // SAFETY: the strings are NUL-terminated, the buffer has the size given;
    // Windows ends the text with a zero.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read.0 != NO_ERROR {
        return None;
    }
    let mut full = vec![0u16; 8192];
    // SAFETY: as above.
    let length = unsafe { ExpandEnvironmentStringsW(PCWSTR(buffer.as_ptr()), Some(&mut full)) };
    let text = full.get(..(length as usize).checked_sub(1)?)?;
    Some(String::from_utf16_lossy(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads, unless `RUSTREMOTE_TEST_SERVICE` names a service to restart:
    /// `RUSTREMOTE_TEST_SERVER=127.0.0.1 cargo test -p rustremote-app -- --ignored windows_server`
    #[test]
    #[ignore = "needs a Windows server this Windows account may manage"]
    fn services_of_a_real_server() {
        let server = std::env::var("RUSTREMOTE_TEST_SERVER").unwrap_or("127.0.0.1".into());
        let host = SmbHost::parse(&server).unwrap();
        let ports = Ports {
            smb: false,
            rpc: true,
        };
        let mut services = Services::open(&host, &SmbLogin::WindowsSession, ports).unwrap();
        let found = services.list().unwrap();
        assert!(!found.is_empty());
        for service in found {
            let start = services.start_of(service.name.clone()).unwrap();
            println!("{service:?} {start:?}");
            println!("  {:?}", services.detail(&service.name));
        }
        if let Ok(name) = std::env::var("RUSTREMOTE_TEST_SERVICE") {
            for action in [
                ServiceAction::Start,
                ServiceAction::Restart,
                ServiceAction::Stop,
            ] {
                let done = services.act(&name, action, &[]);
                println!("{action:?} {done:?} {:?}", services.state(&name));
                done.unwrap();
            }
        }
        let missing = services.detail("no such service").unwrap_err();
        println!("{missing:?}");
    }

    #[test]
    fn names_and_data() {
        assert_eq!(split(r"FIRMA\ops"), (Some("FIRMA"), "ops"));
        assert_eq!(split("ops@firma.local"), (None, "ops@firma.local"));
        assert_eq!(data_text(&[String::new()]), None);
        let data = ["a".to_owned(), String::new(), "b".to_owned()];
        assert_eq!(data_text(&data).as_deref(), Some("a | b"));
    }

    #[test]
    fn a_buffer_grows_to_what_windows_needs() {
        let mut asked = 0;
        let buffer = grown(|buffer, needed| {
            asked += 1;
            *needed = 5000;
            if size_of_val(buffer) < 5000 {
                return Err(windows::core::Error::from_hresult(
                    windows::core::HRESULT::from_win32(INSUFFICIENT_BUFFER),
                ));
            }
            Ok(())
        });
        assert!(size_of_val(&buffer.unwrap()[..]) >= 5000);
        assert_eq!(asked, 2);
    }
}
