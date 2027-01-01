//! SSH2 (`russh`), multiplexed SFTP (`russh-sftp` over the existing SSH
//! session with zero extra connection overhead), auto-reconnect backoff, and TCP/port
//! health probing for RustRemote.

pub mod access;
pub mod adapter;
pub mod agent;
pub mod docker;
pub mod error;
pub mod forward;
pub mod health;
mod icmp;
pub mod log;
pub mod login;
pub mod monitor;
pub mod networks;
mod privileged;
pub mod reach;
pub mod reconnect;
pub mod relay;
mod remote_copy;
pub mod run;
pub mod scan;
mod screen;
pub mod services;
pub mod sftp;
mod shell_dir;
pub mod ssh;
mod sudo;
pub mod text_file;
pub mod trace;
pub mod transfer;

pub use access::{AccessChange, AccessInfo, AccessResult};
pub use docker::{
    Container, ContainerState, ContainerStatus, DockerAccess, DockerError, DockerView, Health,
    Shell, Unit,
};
pub use error::{ProtoSshError, Result};
pub use forward::{Forward, ForwardEnd, ForwardPort, ForwardProblem, ForwardState};
pub use health::{probe_node, probe_tcp_port};
pub use log::AnsiStripper;
pub use login::{LoginPrompt, LoginQuestion, LoginQuestions};
pub use reach::{check_host, Reach};
pub use reconnect::ReconnectState;
pub use relay::{Relay, SocksProxy};
pub use run::{Follow, RunEnd, RunLimits, RunMode, RunOutput};
pub use services::{LogEntry, LogQuery, Service, ServiceAction, ServiceError};
pub use sftp::{CancelFlag, RemoteEntry, RemoteStat, SftpClient, TransferProgress};
pub use ssh::{
    HostKeyPolicy, KeyExchange, SshConnectConfig, SshCredentials, SshSession, SshTerminal,
    TerminalEvent,
};
pub use text_file::{LineEnding, RemoteText, SavedText};
pub use transfer::{Partial, SpeedLimit, TransferControl};
