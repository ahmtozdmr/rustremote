//! IPC-facing error type. Messages never include secret material.

use rustremote_core::command::CommandError;
use rustremote_core::device_passwords::DeviceLoginError;
use rustremote_core::domain_credentials::DomainEntryError;
use rustremote_core::external_tool::ToolError;
use rustremote_core::policy_lookup::FirewallError;
use rustremote_core::smb::{SmbError, SmbFailure};
use rustremote_core::subnet::SubnetError;
use rustremote_core::tunnel::TunnelError;
use rustremote_core::windows_services::{ServerError, ServerFailure};
use rustremote_core::{CoreError, DeviceLogin};
use rustremote_proto_serial::SerialError;
use rustremote_proto_tftp::TftpError;
use rustremote_team::{StoreError, TeamError};
use rustremote_virtualization::VirtualError;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

/// Errors returned from Tauri commands to the UI.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Storage / vault layer failure.
    #[error(transparent)]
    Storage(#[from] rustremote_storage::StorageError),
    /// Domain model failure.
    #[error(transparent)]
    Core(#[from] CoreError),
    /// SSH / SFTP protocol failure.
    #[error(transparent)]
    Ssh(#[from] rustremote_proto_ssh::ProtoSshError),
    /// RDP protocol failure.
    #[error(transparent)]
    Rdp(#[from] rustremote_proto_rdp::ProtoRdpError),
    /// VNC protocol failure.
    #[error(transparent)]
    Vnc(#[from] rustremote_proto_vnc::ProtoVncError),
    /// Serial port failure.
    #[error(transparent)]
    Serial(#[from] SerialError),
    /// The file server could not be opened.
    #[error(transparent)]
    Tftp(#[from] TftpError),
    /// The file server is open already.
    #[error("the file server is already running")]
    TftpRunning,
    /// The folder may not be given away.
    #[error("this folder cannot be shared")]
    TftpFolder,
    /// A tunnel cannot be stored as typed.
    #[error(transparent)]
    Tunnel(#[from] TunnelError),
    /// The tunnel is open, or on its way.
    #[error("the tunnel is already open")]
    TunnelOpen,
    /// More hosts than live monitoring takes.
    #[error("too many hosts")]
    MonitorFull,
    /// First connection to a host: the user must confirm its key.
    #[error("unknown host key for {host}:{port}")]
    HostKeyUnknown {
        /// Host name.
        host: String,
        /// TCP port.
        port: u16,
        /// Presented SHA-256 fingerprint.
        fingerprint: String,
    },
    /// The host presented a key different from the pinned one.
    #[error("HOST KEY CHANGED for {host}:{port}")]
    HostKeyChanged {
        /// Host name.
        host: String,
        /// TCP port.
        port: u16,
        /// Presented SHA-256 fingerprint.
        fingerprint: String,
    },
    /// A web server with a certificate nobody vouches for: the user must confirm it.
    #[error("unknown certificate of {host}:{port}")]
    CertificateUnknown {
        /// Host name.
        host: String,
        /// TCP port.
        port: u16,
        /// Presented SHA-256 fingerprint.
        fingerprint: String,
    },
    /// The certificate is another one than the user has accepted before.
    #[error("CERTIFICATE CHANGED for {host}:{port}")]
    CertificateChanged {
        /// Host name.
        host: String,
        /// TCP port.
        port: u16,
        /// Presented SHA-256 fingerprint.
        fingerprint: String,
    },
    /// First connection to an RDP server without a certificate from a trusted
    /// authority: the user must confirm it.
    #[error("unknown certificate for {host}:{port}")]
    RdpCertificateUnknown {
        /// Host name.
        host: String,
        /// TCP port.
        port: u16,
        /// SHA-256 fingerprint of the certificate.
        fingerprint: String,
    },
    /// The RDP server presented a certificate different from the pinned one.
    #[error("CERTIFICATE CHANGED for {host}:{port}")]
    RdpCertificateChanged {
        /// Host name.
        host: String,
        /// TCP port.
        port: u16,
        /// SHA-256 fingerprint of the certificate.
        fingerprint: String,
    },
    /// Proxmox VE, vSphere or Nutanix could not be read.
    #[error(transparent)]
    Virtual(#[from] VirtualError),
    /// mRemoteNG import failure.
    #[error(transparent)]
    Import(#[from] rustremote_importer::ImportError),
    /// Windows Hello gave no key.
    #[error(transparent)]
    Hello(#[from] crate::hello::HelloError),
    /// The vault database has not been opened yet.
    #[error("vault is not open")]
    VaultClosed,
    /// The connection needs a password and none is stored (the UI asks for one).
    #[error("no password is stored for this host")]
    PasswordRequired,
    /// The connection needs a user name and none is stored (the UI asks for one).
    #[error("no user name is stored for this host")]
    UsernameRequired,
    /// Neither a user name nor a password is stored (the UI asks for both).
    #[error("no user name and password are stored for this host")]
    LoginRequired,
    /// The device password list has several logins for this address, or only
    /// logins of other users (the UI lets the person choose).
    #[error("the device list has several logins for this host")]
    DeviceChoice {
        /// What there is to choose from; carries no passwords.
        choices: Vec<DeviceLogin>,
        /// The connection has no user name of its own either.
        no_username: bool,
    },
    /// An entry of the device password list cannot be stored as typed.
    #[error(transparent)]
    DeviceEntry(#[from] DeviceLoginError),
    /// A command of the command vault cannot be stored as typed.
    #[error(transparent)]
    Command(#[from] CommandError),
    /// An external tool cannot be stored or started as it is.
    #[error(transparent)]
    Tool(#[from] ToolError),
    /// The program of an external tool is not there.
    #[error("{0}")]
    ProgramNotFound(String),
    /// The user said no to the administrator question of Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    #[error("cancelled")]
    Cancelled,
    /// A jump server on the way to the host could not be used.
    #[error("jump server {name}: {cause}")]
    Jump {
        /// Its name in the list.
        name: String,
        /// What happened there.
        cause: std::sync::Arc<AppError>,
    },
    /// The jump server is connected, but does not get to the host.
    #[error("the jump server {name} {}", if *.denied { "does not allow a connection to the host" } else { "cannot reach the host" })]
    JumpNoWay {
        /// Its name in the list.
        name: String,
        /// It is not allowed there, instead of not reachable.
        denied: bool,
    },
    /// The address of a management page cannot be used.
    #[error("not the address of a web page")]
    ManagementAddress,
    /// The file changed between the preview and the import.
    #[error("the file was changed in the meantime")]
    FileChanged,
    /// A command is running on several hosts already.
    #[error("a command is already running on several hosts")]
    BulkRunBusy,
    /// A firewall is being asked already.
    #[error("a question or capture is already running on a firewall")]
    FirewallBusy,
    /// A question or capture cannot be sent as typed.
    #[error(transparent)]
    Firewall(#[from] FirewallError),
    /// Not tried: another device has refused the same login just before.
    #[error("another device refused the same login, so it was not tried here")]
    LoginHeld,
    /// The host is not the one that was confirmed any more.
    #[error("the connection was changed after it was confirmed")]
    HostChanged,
    /// No session with the requested identifier exists.
    #[error("session not found")]
    SessionNotFound,
    /// Invalid request coming from the UI.
    #[error("invalid request: {0}")]
    Invalid(String),
    /// Feature not available for the selected protocol yet.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// Background task panicked or was cancelled.
    #[error("background task failed")]
    Join,
    /// A domain login cannot be stored as typed.
    #[error(transparent)]
    DomainEntry(#[from] DomainEntryError),
    /// The port test got a list it cannot use.
    #[error(transparent)]
    InvalidPorts(#[from] rustremote_core::ports::PortListError),
    /// The IP scan got something other than one small subnet.
    #[error(transparent)]
    ScanRange(#[from] SubnetError),
    /// There is no folder for the hosts an IP scan has found.
    #[error("the folder does not exist or has no name")]
    ScanFolder,
    /// A Windows share could not be opened.
    #[error(transparent)]
    Smb(#[from] SmbError),
    /// The services or events of a Windows server could not be read or changed.
    #[error(transparent)]
    WindowsServer(#[from] ServerError),
    /// A host name could not be resolved.
    #[error("host not found: {0}")]
    HostNotFound(String),
    /// Meant as an IP address, but none, such as `10.8.0.298`.
    #[error("not a valid IP address")]
    BadIp,
    /// A backup was written, but it cannot be opened again.
    #[error("the written backup cannot be opened: {0}")]
    BackupUnreadable(String),
    /// A team list, an invitation or its store.
    #[error(transparent)]
    Team(#[from] rustremote_team::TeamError),
    /// Team keys are not kept in a vault without a master password.
    #[error("a master password is required for this")]
    TeamMasterPassword,
    /// The folder for a new list already holds one.
    #[error("there is already a team list in this folder")]
    TeamInUse,
    /// The folder for the server script is none that is only for the list.
    #[error("the folder needs a full path below another folder")]
    TeamServerFolder,
    /// Not the name of an account on the server, for the server script.
    #[error("{0}")]
    TeamAccount(String),
    /// The user name for a host of a list is that of a domain account.
    #[error("the user name of a list cannot contain a domain")]
    TeamUserName,
    /// A shared login must not leave the program or be shown.
    #[error("the password of a shared login is not shown and not given to other programs")]
    TeamHidden,
    /// The person is not in the group of the shared login.
    #[error("no access to the shared login \"{0}\"")]
    TeamNoAccess(String),
    /// The list names a shared login that does not exist.
    #[error("the shared login of this host is not in the list any more")]
    TeamNoShared,
    /// The list was not read for too long.
    #[error("the team list was not read for more than {0} days")]
    TeamOffline(u32),
    /// The terminal does not ask for a password.
    #[error("the terminal does not ask for a password")]
    NoPasswordPrompt,
    /// A team host wants the person's account in a domain that has no entry.
    #[error("there is no login for the domain {0}")]
    TeamDomain(String),
    /// The address of a team host is another one than the stored password was
    /// used for.
    #[error("the address was changed from {old} to {new}")]
    TeamAddress {
        /// Address before.
        old: String,
        /// Address now.
        new: String,
    },
    /// A team host would hand this person's domain password to its server, and
    /// nobody has agreed to that yet.
    #[error("the domain password was not sent to {0} yet")]
    TeamFirstUse(String),
    /// A team host would send this person's domain password unprotected.
    #[error("the domain password is not sent without encryption")]
    TeamPlain,
    /// Filesystem / path resolution failure.
    #[error("io: {0}")]
    Io(String),
}

fn service_code(err: &rustremote_proto_ssh::ServiceError) -> &'static str {
    use rustremote_proto_ssh::ServiceError as E;
    match err {
        E::NoSystemd => "svc_no_systemd",
        E::Denied => "svc_denied",
        E::SudoDenied => "svc_sudo_denied",
        E::Protected => "svc_protected",
        E::Changed => "svc_changed",
        E::StartFailed => "svc_start_failed",
        E::NoJournal => "svc_no_journal",
        E::Other(_) => "svc_failed",
    }
}

fn docker_code(err: &rustremote_proto_ssh::DockerError) -> &'static str {
    use rustremote_proto_ssh::DockerError as E;
    match err {
        E::Missing => "docker_missing",
        E::Denied => "docker_denied",
        E::SudoDenied => "docker_sudo_denied",
        E::ServiceDown => "docker_service_down",
        E::Gone => "docker_gone",
        E::NotRunning => "docker_not_running",
        E::NoLog => "docker_no_log",
        E::NoShell => "docker_no_shell",
        E::Other(_) => "docker_failed",
    }
}

fn server_code(err: &ServerError) -> &'static str {
    match err {
        ServerError::NoPort { .. } => "win_no_port",
        ServerError::JumpServer => "win_jump",
        ServerError::Slow { .. } => "win_slow",
        ServerError::Dependents(_) => "win_dependents",
        ServerError::Closed => "win_closed",
        ServerError::Failed { failure, .. } => match failure {
            ServerFailure::Logon => "win_logon",
            ServerFailure::Account => "win_account",
            ServerFailure::Denied => "win_denied",
            ServerFailure::Blocked => "win_blocked",
            ServerFailure::Disabled => "win_disabled",
            ServerFailure::Gone => "win_gone",
            ServerFailure::Refused => "win_refused",
            ServerFailure::StartFailed => "win_start_failed",
            ServerFailure::Other => "win_other",
        },
    }
}

impl AppError {
    /// What to ask the user for when parts of a login are missing.
    pub fn missing_login(no_username: bool, no_password: bool) -> Option<Self> {
        match (no_username, no_password) {
            (true, true) => Some(Self::LoginRequired),
            (true, false) => Some(Self::UsernameRequired),
            (false, true) => Some(Self::PasswordRequired),
            (false, false) => None,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Storage(rustremote_storage::StorageError::WrongPassword) => "wrong_password",
            Self::Storage(rustremote_storage::StorageError::MasterPasswordRequired) => {
                "master_password_required"
            }
            Self::Storage(rustremote_storage::StorageError::TeamKeyNeedsPassword)
            | Self::TeamMasterPassword => "team_master_password",
            Self::Storage(rustremote_storage::StorageError::HelloNeedsPassword) => {
                "hello_needs_password"
            }
            Self::Storage(rustremote_storage::StorageError::HelloNotReady) => "hello_not_ready",
            Self::Storage(rustremote_storage::StorageError::HelloBroken) => "hello_broken",
            Self::Storage(_) => "storage",
            Self::Core(CoreError::JumpMissing) => "jump_missing",
            Self::Core(CoreError::JumpNotSsh(_)) => "jump_not_ssh",
            Self::Core(CoreError::JumpLoop(_)) => "jump_loop",
            Self::Core(_) => "core",
            Self::Import(rustremote_importer::ImportError::WrongPassword) => {
                "import_wrong_password"
            }
            Self::Import(rustremote_importer::ImportError::ProtectedFile) => "protected_file",
            Self::Import(rustremote_importer::ImportError::Spreadsheet) => "bad_spreadsheet",
            Self::Import(_) => "import",
            Self::Rdp(rustremote_proto_rdp::ProtoRdpError::TlsHandshakeRefused(_)) => {
                "rdp_legacy_tls"
            }
            Self::Rdp(rustremote_proto_rdp::ProtoRdpError::StandardSecurityOnly(_)) => {
                "rdp_standard_security"
            }
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::Cancelled) => "cancelled",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::LoginCancelled) => "login_cancelled",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::LoginExpired) => "login_expired",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::ClosedBeforeLogin(_)) => {
                "closed_before_login"
            }
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::OnlyOutdated(_)) => "ssh_outdated",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AlreadyExists) => "sftp_exists",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::PermissionDenied) => "sftp_denied",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::InvalidFileName) => "invalid_file_name",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FileTooLarge) => "file_too_large",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::BinaryFile) => "file_binary",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::NotAFile) => "file_not_regular",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FileMissing) => "file_missing",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FileReadDenied) => "file_read_denied",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FileWriteDenied) => "file_write_denied",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FileModified) => "file_modified",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FileIncomplete(_)) => "file_incomplete",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::CopySameFile) => "copy_same_file",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::PartChanged) => "part_changed",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::UnknownUser(_)) => "unknown_user",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::UnknownGroup(_)) => "unknown_group",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::SystemFolder) => "system_folder",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::TooManyFiles) => "too_many_files",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::CopySourceLost) => "copy_source_lost",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::CopyTargetLost) => "copy_target_lost",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::CopyDenied) => "copy_denied",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::CopyRead(_)) => "copy_read",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::CopyWrite(_)) => "copy_write",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::FolderNotEmpty) => "folder_not_empty",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::SudoPasswordNeeded) => {
                "sudo_password_needed"
            }
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::SudoWrongPassword) => {
                "sudo_wrong_password"
            }
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::Sudo(_)) => "sudo_failed",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::Docker(err)) => docker_code(err),
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::Service(err)) => service_code(err),
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AgentUnavailable) => "agent_unavailable",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AgentNoKeys) => "agent_no_keys",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AgentRefused) => "agent_refused",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AgentKeysRejected(_)) => {
                "agent_rejected"
            }
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AgentHungUp(_)) => "agent_hung_up",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::Disconnected) => "disconnected",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::AuthFailed(why)) => {
                if why.contains("private key") {
                    "ssh_key_file"
                } else if why.starts_with("the server asks") {
                    "ssh_asks"
                } else {
                    "ssh_login"
                }
            }
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::Timeout)
            | Self::Vnc(rustremote_proto_vnc::ProtoVncError::Timeout) => "timed_out",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::PortInUse(_)) => "tunnel_port_in_use",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::PortDenied(_)) => "tunnel_port_denied",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::ForwardDenied) => "tunnel_denied",
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::ForwardUnreachable) => {
                "tunnel_unreachable"
            }
            Self::Ssh(_) | Self::Rdp(_) | Self::Vnc(_) => "protocol",
            Self::Serial(err) => match err {
                SerialError::BadName => "serial_bad_name",
                SerialError::BadLine => "serial_bad_line",
                SerialError::NotFound(_) => "serial_not_found",
                SerialError::Busy(_) => "serial_busy",
                SerialError::Timeout(_) => "serial_timeout",
                SerialError::Port(_) => "serial_failed",
                SerialError::Closed => "session_not_found",
            },
            Self::Tftp(err) => match err {
                TftpError::PortInUse(_) => "tftp_port_in_use",
                TftpError::PortDenied(_) => "tftp_port_denied",
                TftpError::NoRoute(_) => "tftp_no_route",
                TftpError::Folder(_) | TftpError::Io(_) => "io",
            },
            Self::TftpRunning => "tftp_running",
            Self::TftpFolder => "tftp_folder",
            Self::Tunnel(err) => match err {
                TunnelError::Host => "tunnel_host",
                TunnelError::Port => "tunnel_port",
                TunnelError::Name => "tunnel_name",
                TunnelError::TooMany => "tunnel_too_many",
            },
            Self::TunnelOpen => "tunnel_open",
            Self::MonitorFull => "monitor_full",
            Self::HostKeyUnknown { .. } => "host_key_unknown",
            Self::HostKeyChanged { .. } => "host_key_changed",
            Self::CertificateUnknown { .. } => "certificate_unknown",
            Self::CertificateChanged { .. } => "certificate_changed",
            Self::RdpCertificateUnknown { .. } => "rdp_certificate_unknown",
            Self::RdpCertificateChanged { .. } => "rdp_certificate_changed",
            Self::Virtual(err) => match err {
                VirtualError::BadAddress => "device_bad_address",
                VirtualError::LoginRefused => "virtual_login",
                VirtualError::SecondFactor => "virtual_second_factor",
                VirtualError::Denied => "virtual_denied",
                VirtualError::WrongServer(_) => "virtual_wrong_server",
                VirtualError::OtherCluster => "virtual_other_cluster",
                VirtualError::NoFolder => "virtual_no_folder",
                VirtualError::Cancelled => "cancelled",
                VirtualError::UntrustedCertificate { .. } | VirtualError::Unreachable(_) => {
                    "virtual_unreachable"
                }
                VirtualError::Tree(_) => "core",
            },
            Self::Hello(err) => err.code(),
            Self::VaultClosed => "vault_closed",
            Self::SessionNotFound => "session_not_found",
            Self::PasswordRequired => "password_required",
            Self::UsernameRequired => "username_required",
            Self::LoginRequired => "login_required",
            Self::DeviceChoice { .. } => "device_choice",
            Self::DeviceEntry(DeviceLoginError::NoAddress) => "device_no_address",
            Self::DeviceEntry(DeviceLoginError::BadAddress(_)) => "device_bad_address",
            Self::DeviceEntry(DeviceLoginError::Taken(_)) => "device_taken",
            Self::Command(CommandError::Empty) => "command_empty",
            Self::Command(CommandError::TooLong) => "command_too_long",
            Self::Command(CommandError::ControlCharacters) => "command_control",
            Self::Command(CommandError::NotACommandFile) => "command_file",
            Self::Command(CommandError::NewerFile) => "command_file_newer",
            Self::Tool(err) => match err {
                ToolError::Empty => "tool_empty",
                ToolError::TooLong => "command_too_long",
                ToolError::ControlCharacters => "command_control",
                ToolError::BadProgram => "tool_program",
                ToolError::OpenQuote => "tool_quote",
                ToolError::Password(_) => "tool_password",
                ToolError::UnknownVariable(_) => "tool_unknown",
                ToolError::NoValue(_) => "tool_no_value",
                ToolError::UnsafeValue(_) => "tool_unsafe",
            },
            Self::ProgramNotFound(_) => "program_not_found",
            Self::Cancelled => "cancelled",
            Self::Jump { .. } => "jump_failed",
            Self::JumpNoWay { denied: true, .. } => "jump_denied",
            Self::JumpNoWay { denied: false, .. } => "jump_unreachable",
            Self::ManagementAddress => "management_address",
            Self::FileChanged => "file_changed",
            Self::BulkRunBusy => "bulk_run_busy",
            Self::FirewallBusy => "firewall_busy",
            Self::Firewall(err) => match err {
                FirewallError::Source => "firewall_source",
                FirewallError::Destination => "firewall_destination",
                FirewallError::Families => "firewall_families",
                FirewallError::Ipv4Only => "firewall_ipv4_only",
                FirewallError::Port => "firewall_port",
                FirewallError::Interface => "firewall_interface",
                FirewallError::Zones => "firewall_zones",
                FirewallError::Name => "firewall_name",
                FirewallError::TcpUdpOnly => "firewall_tcp_udp_only",
                FirewallError::Filter => "firewall_filter",
                FirewallError::Count => "firewall_count",
            },
            Self::LoginHeld => "login_held",
            Self::HostChanged => "host_changed",
            Self::Invalid(_) => "invalid",
            Self::Unsupported(_) => "unsupported",
            Self::Join => "internal",
            Self::DomainEntry(DomainEntryError::NoName) => "domain_no_name",
            Self::DomainEntry(DomainEntryError::BadName(_)) => "domain_bad_name",
            Self::DomainEntry(DomainEntryError::NoUser) => "domain_no_user",
            Self::DomainEntry(DomainEntryError::Taken(_)) => "domain_taken",
            Self::InvalidPorts(_) => "invalid_ports",
            Self::ScanRange(SubnetError::Invalid) => "scan_range",
            Self::ScanRange(SubnetError::TooLarge) => "scan_too_large",
            Self::ScanRange(SubnetError::NoHosts) => "scan_no_hosts",
            Self::ScanFolder => "scan_folder",
            Self::Smb(SmbError::BadHost) => "smb_bad_host",
            Self::Smb(SmbError::BadShare) => "smb_bad_share",
            Self::Smb(SmbError::Off) => "smb_off",
            Self::Smb(SmbError::NotEncrypted { .. }) => "smb_not_encrypted",
            Self::Smb(SmbError::EncryptionFailed { .. }) => "smb_encryption_failed",
            Self::Smb(SmbError::OneShare) => "smb_one_share",
            Self::Smb(SmbError::NotOpen(_)) => "smb_not_open",
            Self::Smb(SmbError::SameFile) => "smb_same_file",
            Self::Smb(SmbError::PortClosed { .. }) => "smb_port_closed",
            Self::Smb(SmbError::Failed { failure, .. }) => match failure {
                SmbFailure::Logon => "smb_logon",
                SmbFailure::Account => "smb_account",
                SmbFailure::Conflict => "smb_conflict",
                SmbFailure::Denied => "smb_denied",
                SmbFailure::DeniedAdmin => "smb_denied_admin",
                SmbFailure::NotFound => "smb_not_found",
                SmbFailure::Smb1 => "smb_smb1",
                SmbFailure::Other => "smb_other",
            },
            Self::WindowsServer(err) => server_code(err),
            Self::HostNotFound(_) => "host_not_found",
            Self::BadIp => "bad_ip",
            Self::BackupUnreadable(_) => "backup_unreadable",
            Self::Team(err) => match err {
                TeamError::NotAFile => "team_not_a_file",
                TeamError::WrongCode => "team_wrong_code",
                TeamError::Newer => "team_newer",
                TeamError::OtherAdmins => "team_other_admins",
                TeamError::NoList => "team_no_list",
                TeamError::NotAdmin => "team_not_admin",
                TeamError::LastAdmin => "team_last_admin",
                TeamError::Changed(_) => "team_changed",
                TeamError::Gone => "team_gone",
                TeamError::NoAccess => "team_no_access",
                TeamError::InUse => "team_still_used",
                TeamError::DomainUser => "team_domain_user",
                TeamError::SpareGone => "team_spare_gone",
                TeamError::Store(StoreError::NotFound(_)) => "team_store_missing",
                TeamError::Store(StoreError::Denied(_)) => "team_store_denied",
                TeamError::Store(StoreError::Login) => "team_store_login",
                TeamError::Store(StoreError::OtherKey) => "team_store_key",
                TeamError::Store(StoreError::Unreachable(_)) => "team_store_unreachable",
                _ => "team_unusable",
            },
            Self::TeamInUse => "team_store_in_use",
            Self::TeamServerFolder => "team_server_folder",
            Self::TeamAccount(_) => "team_account",
            Self::TeamUserName => "team_user_name",
            Self::TeamHidden => "team_hidden",
            Self::TeamNoAccess(_) => "team_no_access",
            Self::TeamNoShared => "team_no_shared",
            Self::TeamOffline(_) => "team_offline",
            Self::NoPasswordPrompt => "no_password_prompt",
            Self::TeamDomain(_) => "team_domain",
            Self::TeamAddress { .. } => "team_address",
            Self::TeamFirstUse(_) => "team_first_use",
            Self::TeamPlain => "team_plain",
            Self::Io(_) => "io",
        }
    }
}

/// Serialized as `{ code, message, rdpProblem?, host?, port?, fingerprint?, choices?, noUsername? }`.
impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Every error the UI gets passes here once, so the app log has it too.
        // Something the user stopped is no failure.
        if self.code() != "cancelled" {
            tracing::warn!("command failed [{}]: {self}", self.code());
        }
        let mut st = serializer.serialize_struct("AppError", 13)?;
        st.serialize_field("code", self.code())?;
        st.serialize_field("message", &self.to_string())?;
        match self {
            Self::Rdp(err) => st.serialize_field("rdpProblem", &err.problem())?,
            _ => st.skip_field("rdpProblem")?,
        }
        match self {
            Self::DeviceChoice {
                choices,
                no_username,
            } => {
                st.serialize_field("choices", choices)?;
                st.serialize_field("noUsername", no_username)?;
            }
            _ => {
                st.skip_field("choices")?;
                st.skip_field("noUsername")?;
            }
        }
        match self {
            Self::HostKeyUnknown {
                host,
                port,
                fingerprint,
            }
            | Self::HostKeyChanged {
                host,
                port,
                fingerprint,
            }
            | Self::CertificateUnknown {
                host,
                port,
                fingerprint,
            }
            | Self::CertificateChanged {
                host,
                port,
                fingerprint,
            }
            | Self::RdpCertificateChanged {
                host,
                port,
                fingerprint,
            }
            | Self::RdpCertificateUnknown {
                host,
                port,
                fingerprint,
            } => {
                st.serialize_field("host", host)?;
                st.serialize_field("port", port)?;
                st.serialize_field("fingerprint", fingerprint)?;
            }
            _ => {
                st.skip_field("host")?;
                st.skip_field("port")?;
                st.skip_field("fingerprint")?;
            }
        }
        match self {
            Self::TeamAddress { old, new } => {
                st.serialize_field("oldAddress", old)?;
                st.serialize_field("newAddress", new)?;
            }
            Self::TeamFirstUse(new) => {
                st.skip_field("oldAddress")?;
                st.serialize_field("newAddress", new)?;
            }
            _ => {
                st.skip_field("oldAddress")?;
                st.skip_field("newAddress")?;
            }
        }
        match self {
            Self::Ssh(rustremote_proto_ssh::ProtoSshError::OnlyOutdated(algorithm)) => {
                st.serialize_field("name", algorithm)?;
            }
            Self::Jump { name, cause } => {
                st.serialize_field("jump", name)?;
                st.serialize_field("cause", cause.as_ref())?;
            }
            Self::JumpNoWay { name, .. }
            | Self::Core(CoreError::JumpNotSsh(name) | CoreError::JumpLoop(name)) => {
                st.serialize_field("jump", name)?;
                st.skip_field("cause")?;
            }
            _ => {
                st.skip_field("jump")?;
                st.skip_field("cause")?;
            }
        }
        match self {
            Self::TeamDomain(domain) => st.serialize_field("domain", domain)?,
            Self::TeamNoAccess(name) => st.serialize_field("name", name)?,
            Self::TeamOffline(days) => st.serialize_field("days", days)?,
            _ => st.skip_field("domain")?,
        }
        st.end()
    }
}

impl From<StoreError> for AppError {
    fn from(err: StoreError) -> Self {
        Self::Team(err.into())
    }
}

impl From<tokio::task::JoinError> for AppError {
    fn from(_: tokio::task::JoinError) -> Self {
        Self::Join
    }
}

/// Command result alias.
pub type AppResult<T> = Result<T, AppError>;
