//! Services of a Windows server: what the window shows of them, the steps of
//! starting, stopping and restarting one, and the meaning of Windows errors.

use serde::Serialize;

/// `ERROR_ACCESS_DENIED`
pub const ERROR_ACCESS_DENIED: u32 = 5;
/// `RPC_S_SERVER_UNAVAILABLE`
pub const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;
/// `ERROR_SERVICE_ALREADY_RUNNING`
const ALREADY_RUNNING: u32 = 1056;
/// `ERROR_SERVICE_NOT_ACTIVE`
const NOT_ACTIVE: u32 = 1062;

/// Why a Windows server did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServerError {
    /// Neither port answers, so Windows was not asked at all.
    #[error("TCP ports 445 and 135 of {host} cannot be reached")]
    NoPort {
        /// Tested host.
        host: String,
    },
    /// Windows cannot go through the jump server of the host, and the same
    /// address may be another server when it is called directly.
    #[error("this host is reached through a jump server")]
    JumpServer,
    /// Windows gave an error.
    #[error("Windows error {code}. {system}")]
    Failed {
        /// What the code means for the user.
        failure: ServerFailure,
        /// Win32 error code.
        code: u32,
        /// Text of the system for this code; may be empty.
        system: String,
    },
    /// A service does not get into the state it was sent to.
    #[error("{service}")]
    Slow {
        /// Its name.
        service: String,
    },
    /// Other services would be stopped than the person has agreed to.
    #[error("{0}")]
    Dependents(String),
    /// The window is closed, or its connection is.
    #[error("the window is not connected")]
    Closed,
}

/// Meaning of a Win32 error code of a service or event log function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ServerFailure {
    /// Wrong user name or password.
    Logon,
    /// The account is disabled, locked, expired or restricted.
    Account,
    /// Logged in, but without the right.
    Denied,
    /// The server does not answer (any more), or a firewall drops it.
    Blocked,
    /// Its start type is "disabled".
    Disabled,
    /// There is no such service (any more).
    Gone,
    /// The service does not take this command.
    Refused,
    /// The service started and ended again, or did not answer.
    StartFailed,
    /// Anything else.
    Other,
}

impl ServerFailure {
    /// Classify a Win32 error code.
    pub fn from_code(code: u32) -> Self {
        match code {
            86 | 1326 | 2202 => Self::Logon,
            1327..=1331 | 1385 | 1793 | 1907 | 1909 => Self::Account,
            ERROR_ACCESS_DENIED => Self::Denied,
            code if is_lost(code) => Self::Blocked,
            53 | 67 | 121 | 1231 | 1460 => Self::Blocked,
            1058 => Self::Disabled,
            1060 | 1072 => Self::Gone,
            1051 | 1052 | 1061 => Self::Refused,
            1053 | 1066..=1070 | 1075 => Self::StartFailed,
            _ => Self::Other,
        }
    }
}

/// Whether only a new connection helps after this error.
pub fn is_lost(code: u32) -> bool {
    // Invalid handle, lost names and the RPC errors "server unavailable", "too
    // busy", "call failed", "no endpoint" and "cancelled".
    matches!(
        code,
        6 | 59 | 64 | 1702 | RPC_S_SERVER_UNAVAILABLE | 1723 | 1726 | 1727 | 1753 | 1818
    )
}

/// State of a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ServiceState {
    Stopped,
    Starting,
    Stopping,
    Running,
    /// Paused, or on its way there and back.
    Paused,
}

impl ServiceState {
    /// `dwCurrentState`
    pub fn from_code(code: u32) -> Self {
        match code {
            1 => Self::Stopped,
            2 => Self::Starting,
            3 => Self::Stopping,
            4 => Self::Running,
            _ => Self::Paused,
        }
    }
}

/// When a service starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum StartKind {
    Automatic,
    /// Automatic, some time after the others.
    Delayed,
    Manual,
    Disabled,
}

impl StartKind {
    /// `dwStartType`, and whether an automatic one is delayed.
    pub fn from_code(code: u32, delayed: bool) -> Self {
        match code {
            4 => Self::Disabled,
            3 => Self::Manual,
            _ if delayed => Self::Delayed,
            _ => Self::Automatic,
        }
    }
}

/// A service in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Service {
    /// Short name (`W32Time`).
    pub name: String,
    /// Name for people, in the language of the server.
    pub title: String,
    /// Its state.
    pub state: ServiceState,
    /// Process, 0 if there is none.
    pub pid: u32,
    /// Win32 error of its last run; 0 is none, 1077 "not started since boot".
    pub exit_code: u32,
}

/// When a service starts, which takes several questions for each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServiceStart {
    /// Short name.
    pub name: String,
    /// `None`: Windows does not say.
    pub start: Option<StartKind>,
    /// An event starts it, so it may rest until then.
    pub triggered: bool,
    /// Part of Windows, see [`is_part_of_windows`]. False if Windows does not say.
    pub system: bool,
}

/// Programs in the Windows folder that only run what somebody else has set up.
const WRAPPERS: [&str; 10] = [
    "nssm",
    "srvany",
    "winsw",
    "instsrv",
    "cmd",
    "powershell",
    "wscript",
    "cscript",
    "java",
    "javaw",
];
/// Folders in the Windows folder with programs that do not come with Windows:
/// drivers of devices, the agent of Configuration Manager, leftovers of a setup.
const NOT_WINDOWS: [&str; 5] = [
    r"system32\driverstore\",
    r"ccm\",
    r"ccmsetup\",
    r"temp\",
    r"installer\",
];
/// Parts of Windows outside its folder, without the drive.
const WINDOWS_ELSEWHERE: [&str; 7] = [
    r"program files\windows defender\",
    r"program files\windows defender advanced threat protection\",
    r"programdata\microsoft\windows defender\",
    r"program files\windows media player\",
    r"program files\windows nt\",
    r"program files (x86)\microsoft\edge\",
    r"program files (x86)\microsoft\edgeupdate\",
];

/// Whether a service came with Windows or one of its roles, by the place of its
/// program. Windows keeps no mark for it. Services of others that run inside
/// `svchost.exe` are taken for a part of Windows.
pub fn is_part_of_windows(program: &str) -> bool {
    let program = program.trim().to_lowercase().replace('/', r"\");
    let program = program.strip_prefix(r"\??\").unwrap_or(&program);
    let path = match program.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        // A path with spaces may come without quotes.
        None => match program.find(".exe") {
            Some(end) => &program[..end + 4],
            None => program.split(' ').next().unwrap_or_default(),
        },
    };
    let in_windows = [r"%systemroot%\", r"%windir%\", r"\systemroot\"]
        .iter()
        .find_map(|root| path.strip_prefix(root));
    let on_drive = match path.split_once(r":\") {
        Some((drive, rest)) if drive.len() == 1 => Some(rest),
        _ => None,
    };
    let in_windows = in_windows.or_else(|| {
        let rest = on_drive?;
        rest.strip_prefix(r"windows\")
            .or_else(|| rest.strip_prefix(r"winnt\"))
    });
    let Some(inside) = in_windows else {
        return on_drive
            .is_some_and(|rest| WINDOWS_ELSEWHERE.iter().any(|at| rest.starts_with(at)));
    };
    // Windows has its services in folders; what lies beside them was put there.
    let Some((_, file)) = inside.rsplit_once('\\') else {
        return false;
    };
    let file = file.strip_suffix(".exe").unwrap_or(file);
    !WRAPPERS.contains(&file) && !NOT_WINDOWS.iter().any(|at| inside.starts_with(at))
}

/// What the person sees of one service before a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServiceDetail {
    /// Account it runs as.
    pub account: String,
    /// Program and its arguments.
    pub program: String,
    /// Description, in the language of the server.
    pub description: String,
    /// Running services that need this one, in the order to stop them.
    pub dependents: Vec<Dependent>,
}

/// A running service that needs another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Dependent {
    /// Short name.
    pub name: String,
    /// Name for people.
    pub title: String,
}

/// What to do with a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

/// The functions of Windows behind [`act`]. Errors are Win32 codes.
#[allow(missing_docs)]
pub trait ServiceControl {
    /// State and exit code.
    fn state(&mut self, name: &str) -> Result<(ServiceState, u32), u32>;
    fn start(&mut self, name: &str) -> Result<(), u32>;
    fn stop(&mut self, name: &str) -> Result<(), u32>;
    /// Running services that need this one, in the order to stop them.
    fn dependents(&mut self, name: &str) -> Result<Vec<Dependent>, u32>;
    /// Wait a moment; false when a service has had time enough. `looks` counts
    /// from 1 for each service.
    fn wait(&mut self, looks: u32) -> bool;
}

/// How [`act`] ended early.
#[derive(Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ActError {
    Code(u32),
    Slow(String),
    Dependents(String),
}

impl From<u32> for ActError {
    fn from(code: u32) -> Self {
        Self::Code(code)
    }
}

fn start(control: &mut impl ServiceControl, name: &str) -> Result<(), ActError> {
    match control.start(name) {
        Ok(()) => {}
        Err(ALREADY_RUNNING) => return Ok(()),
        Err(code) => return Err(code.into()),
    }
    let mut looks = 1;
    loop {
        match control.state(name)? {
            (ServiceState::Running, _) => return Ok(()),
            // It ended by itself: some do so when there is nothing to do.
            (ServiceState::Stopped, 0) => return Ok(()),
            (ServiceState::Stopped, code) => return Err(code.into()),
            _ => {}
        }
        if !control.wait(looks) {
            return Err(ActError::Slow(name.to_owned()));
        }
        looks += 1;
    }
}

fn stop(control: &mut impl ServiceControl, name: &str) -> Result<(), ActError> {
    match control.stop(name) {
        Ok(()) => {}
        Err(NOT_ACTIVE) => return Ok(()),
        Err(code) => return Err(code.into()),
    }
    let mut looks = 1;
    loop {
        if control.state(name)?.0 == ServiceState::Stopped {
            return Ok(());
        }
        if !control.wait(looks) {
            return Err(ActError::Slow(name.to_owned()));
        }
        looks += 1;
    }
}

/// Start, stop or restart `name` and wait until it is done. `agreed` are the
/// other services that may be stopped with it; a restart starts them again.
///
/// Returns the services that were running before and do not run any more,
/// although they should.
pub fn act(
    control: &mut impl ServiceControl,
    name: &str,
    action: ServiceAction,
    agreed: &[String],
) -> Result<Vec<String>, ActError> {
    if action == ServiceAction::Start {
        start(control, name)?;
        return Ok(Vec::new());
    }
    let dependents = control.dependents(name)?;
    if let Some(new) = dependents.iter().find(|d| !agreed.contains(&d.name)) {
        return Err(ActError::Dependents(new.title.clone()));
    }
    let mut stopped: Vec<Dependent> = Vec::new();
    let mut result = Ok(());
    for dependent in dependents {
        result = stop(control, &dependent.name);
        // Also one that is slow: it may still end.
        stopped.push(dependent);
        if result.is_err() {
            break;
        }
    }
    if result.is_ok() {
        result = stop(control, name);
    }
    if result.is_ok() {
        if action == ServiceAction::Stop {
            return Ok(Vec::new());
        }
        // The others cannot run without it.
        start(control, name)?;
    }
    // After a failure too: what was stopped for nothing comes back.
    let mut missing = Vec::new();
    for dependent in stopped.into_iter().rev() {
        if start(control, &dependent.name).is_err() {
            missing.push(dependent.title);
        }
    }
    result.map(|()| missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Services by name: state, looks until a change is done, needed by.
    #[derive(Default)]
    struct Fake {
        states: HashMap<String, ServiceState>,
        needed_by: HashMap<String, Vec<&'static str>>,
        log: Vec<String>,
        /// Never leaves "stopping".
        hangs: Option<&'static str>,
        /// Ends right after its start with this code.
        broken: Option<(&'static str, u32)>,
    }

    impl Fake {
        fn new(running: &[&str]) -> Self {
            let states = running
                .iter()
                .map(|n| ((*n).to_owned(), ServiceState::Running));
            Self {
                states: states.collect(),
                ..Self::default()
            }
        }
        fn log(&self) -> String {
            self.log.join(" ")
        }
    }

    impl ServiceControl for Fake {
        fn state(&mut self, name: &str) -> Result<(ServiceState, u32), u32> {
            let state = *self.states.get(name).ok_or(1060u32)?;
            // What was on its way has arrived at the next look.
            let next = match state {
                ServiceState::Stopping if self.hangs != Some(name) => ServiceState::Stopped,
                ServiceState::Starting if self.broken.is_some_and(|b| b.0 == name) => {
                    ServiceState::Stopped
                }
                ServiceState::Starting => ServiceState::Running,
                other => other,
            };
            self.states.insert(name.into(), next);
            Ok((
                state,
                self.broken.filter(|b| b.0 == name).map_or(0, |b| b.1),
            ))
        }
        fn start(&mut self, name: &str) -> Result<(), u32> {
            self.log.push(format!("+{name}"));
            if self.states[name] == ServiceState::Running {
                return Err(1056);
            }
            self.states.insert(name.into(), ServiceState::Starting);
            Ok(())
        }
        fn stop(&mut self, name: &str) -> Result<(), u32> {
            self.log.push(format!("-{name}"));
            if self.states[name] == ServiceState::Stopped {
                return Err(1062);
            }
            self.states.insert(name.into(), ServiceState::Stopping);
            Ok(())
        }
        fn dependents(&mut self, name: &str) -> Result<Vec<Dependent>, u32> {
            let names = self.needed_by.get(name).cloned().unwrap_or_default();
            Ok(names
                .into_iter()
                .filter(|n| self.states[*n] == ServiceState::Running)
                .map(|n| Dependent {
                    name: n.into(),
                    title: n.to_uppercase(),
                })
                .collect())
        }
        fn wait(&mut self, looks: u32) -> bool {
            looks < 5
        }
    }

    #[test]
    fn a_restart_waits_for_the_stop_before_the_start() {
        let mut fake = Fake::new(&["web"]);
        assert_eq!(
            act(&mut fake, "web", ServiceAction::Restart, &[]),
            Ok(vec![])
        );
        assert_eq!(fake.log(), "-web +web");
        assert_eq!(fake.states["web"], ServiceState::Running);
    }

    #[test]
    fn services_that_need_it_stop_first_and_start_last() {
        let mut fake = Fake::new(&["db", "api", "web"]);
        fake.needed_by.insert("db".into(), vec!["web", "api"]);
        let agreed = ["api".to_owned(), "web".to_owned()];
        let done = act(&mut fake, "db", ServiceAction::Restart, &agreed);
        assert_eq!(done, Ok(vec![]));
        assert_eq!(fake.log(), "-web -api -db +db +api +web");
    }

    #[test]
    fn nothing_is_stopped_that_was_not_agreed_to() {
        let mut fake = Fake::new(&["db", "api"]);
        fake.needed_by.insert("db".into(), vec!["api"]);
        for action in [ServiceAction::Stop, ServiceAction::Restart] {
            let done = act(&mut fake, "db", action, &[]);
            assert_eq!(done, Err(ActError::Dependents("API".into())));
        }
        assert_eq!(fake.log(), "");
    }

    #[test]
    fn what_was_stopped_for_nothing_comes_back() {
        let mut fake = Fake::new(&["db", "api"]);
        fake.needed_by.insert("db".into(), vec!["api"]);
        fake.hangs = Some("db");
        let done = act(&mut fake, "db", ServiceAction::Restart, &["api".into()]);
        assert_eq!(done, Err(ActError::Slow("db".into())));
        assert_eq!(fake.log(), "-api -db +api");
        assert_eq!(fake.states["api"], ServiceState::Running);
    }

    #[test]
    fn a_service_that_does_not_come_back_is_named() {
        let mut fake = Fake::new(&["db", "api"]);
        fake.needed_by.insert("db".into(), vec!["api"]);
        fake.broken = Some(("api", 1067));
        let done = act(&mut fake, "db", ServiceAction::Restart, &["api".into()]);
        assert_eq!(done, Ok(vec!["API".into()]));
    }

    #[test]
    fn a_start_that_fails_says_why() {
        let mut fake = Fake::new(&[]);
        fake.states.insert("web".into(), ServiceState::Stopped);
        fake.broken = Some(("web", 1069));
        assert_eq!(
            act(&mut fake, "web", ServiceAction::Start, &[]),
            Err(ActError::Code(1069))
        );
        // Done by somebody else in the meantime.
        let mut fake = Fake::new(&["web"]);
        assert_eq!(act(&mut fake, "web", ServiceAction::Start, &[]), Ok(vec![]));
        fake.states.insert("web".into(), ServiceState::Stopped);
        assert_eq!(act(&mut fake, "web", ServiceAction::Stop, &[]), Ok(vec![]));
    }

    #[test]
    fn services_of_windows_are_known_by_their_place() {
        for program in [
            r"C:\Windows\system32\svchost.exe -k netsvcs -p",
            r"C:\WINDOWS\System32\spoolsv.exe",
            r"%SystemRoot%\system32\dns.exe",
            r"\SystemRoot\System32\lsass.exe",
            r"D:\Windows\servicing\TrustedInstaller.exe",
            r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\SMSvcHost.exe",
            r#""C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.1-0\MsMpEng.exe""#,
            r#""C:\Program Files\Windows Defender Advanced Threat Protection\MsSense.exe""#,
            r#""C:\Program Files (x86)\Microsoft\EdgeUpdate\MicrosoftEdgeUpdate.exe" /svc"#,
        ] {
            assert!(is_part_of_windows(program), "{program}");
        }
        for program in [
            r#""C:\Program Files\Microsoft SQL Server\MSSQL16\MSSQL\Binn\sqlservr.exe" -sMSSQLSERVER"#,
            r"C:\Program Files\Example\agent.exe -c C:\Windows\agent.ini",
            r#""C:\Program Files\Windows Admin Center\sme.exe""#,
            r"D:\App\bin\service.exe",
            r"C:\WindowsApp\service.exe",
            r"C:\Windows\nssm.exe",
            r"C:\Windows\PSEXESVC.exe",
            r"C:\Windows\System32\nssm.exe",
            r"C:\Windows\System32\cmd.exe /c D:\start.bat",
            r"C:\Windows\CCM\CcmExec.exe",
            r"C:\Windows\System32\DriverStore\FileRepository\gpu.inf_amd64_1\gpu.exe",
            r"\\server\share\service.exe",
            "",
            "\"",
        ] {
            assert!(!is_part_of_windows(program), "{program}");
        }
    }

    #[test]
    fn codes_are_told_apart() {
        for (code, expected) in [
            (1326, ServerFailure::Logon),
            (1331, ServerFailure::Account),
            (5, ServerFailure::Denied),
            (1722, ServerFailure::Blocked),
            (53, ServerFailure::Blocked),
            (1058, ServerFailure::Disabled),
            (1060, ServerFailure::Gone),
            (1052, ServerFailure::Refused),
            (1067, ServerFailure::StartFailed),
            (8, ServerFailure::Other),
        ] {
            assert_eq!(ServerFailure::from_code(code), expected, "{code}");
        }
        assert!(is_lost(1726) && !is_lost(5) && !is_lost(1060));
    }
}
