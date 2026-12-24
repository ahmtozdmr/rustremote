//! Listens for requests and hands every allowed one to a transfer.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{sleep, sleep_until, Instant};

use crate::folder::{files_in, find_file, open, FileInfo};
use crate::packet::{self, Code, Request};
use crate::transfer::{self, Failure, Terms};
use crate::TftpError;

/// Longest time a server can stay open.
pub const MAX_LIFETIME: Duration = Duration::from_secs(2 * 3600);
/// A transfer that runs when the time is up may still end within this time.
const GRACE: Duration = Duration::from_secs(30 * 60);
/// Transfers at the same time: the members of a stack fetch the file together.
const TRANSFERS_MAX: usize = 8;
/// Strangers that are reported; the rest is only ignored.
const STRANGERS_MAX: usize = 20;
/// At most this often the progress of a transfer is reported.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// What the server gives away, to whom and for how long.
#[derive(Debug, Clone)]
pub struct Config {
    /// Only the files directly in it.
    pub folder: PathBuf,
    /// The only address that gets an answer.
    pub client: IpAddr,
    /// UDP port, [`crate::TFTP_PORT`] outside of tests.
    pub port: u16,
    /// At most [`MAX_LIFETIME`].
    pub lifetime: Duration,
}

/// Something worth showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Another address sent something and got no answer; reported once per address.
    Stranger(IpAddr),
    /// The device wanted to store a file.
    WriteRefused(String),
    /// The device asked for a file that is not in the folder.
    NotFound(String),
    /// The device asked for a conversion of line ends, which is not offered.
    TextMode(String),
    /// A transfer has started.
    Started {
        /// Number of the transfer.
        id: u32,
        /// Name in the folder.
        file: String,
        /// Bytes to send.
        size: u64,
    },
    /// Bytes the device has confirmed.
    Progress {
        /// Number of the transfer.
        id: u32,
        /// Bytes so far.
        sent: u64,
    },
    /// The whole file has arrived.
    Finished {
        /// Number of the transfer.
        id: u32,
        /// Duration.
        ms: u64,
    },
    /// The file has not arrived.
    Failed {
        /// Number of the transfer.
        id: u32,
        /// Why.
        reason: Failure,
    },
    /// New requests are ignored from now on; what runs is finished first.
    Closing,
}

/// How far a running server is to be stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stop {
    /// Go on.
    No,
    /// Accept nothing new and finish what runs.
    Finish,
    /// End at once.
    Now,
}

/// A server that has its port.
#[derive(Debug)]
pub struct Server {
    config: Config,
    socket: UdpSocket,
    address: SocketAddr,
}

impl Server {
    /// Take the port, only on the address of this computer the device can reach.
    pub async fn bind(config: Config) -> Result<Self, TftpError> {
        files_in(&config.folder).map_err(TftpError::Folder)?;
        let own = own_address(config.client).await?;
        let socket = UdpSocket::bind((own, config.port))
            .await
            .map_err(|err| match err.kind() {
                ErrorKind::AddrInUse => TftpError::PortInUse(config.port),
                ErrorKind::PermissionDenied => TftpError::PortDenied(config.port),
                _ => TftpError::Io(err),
            })?;
        let address = socket.local_addr().map_err(TftpError::Io)?;
        Ok(Self {
            config,
            socket,
            address,
        })
    }

    /// Address and port the device has to ask.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Answer requests until the time is up or `stop` says so. The port is free
    /// again when this returns; dropping it ends everything at once.
    pub async fn run(
        self,
        mut stop: watch::Receiver<Stop>,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) {
        let Self {
            config,
            socket,
            address,
        } = self;
        let on_event = Arc::new(on_event);
        let end = Instant::now() + config.lifetime.min(MAX_LIFETIME);
        let mut strangers = HashSet::new();
        let mut transfers: JoinSet<SocketAddr> = JoinSet::new();
        // A client that hears nothing asks again from the same port.
        let mut busy = HashSet::new();
        let mut last_id = 0;
        let mut buf = [0u8; 2048];
        loop {
            let (len, from) = tokio::select! {
                () = sleep_until(end) => break,
                () = reached(&mut stop, Stop::Finish) => break,
                Some(done) = transfers.join_next() => {
                    if let Ok(client) = done {
                        busy.remove(&client);
                    }
                    continue;
                }
                received = socket.recv_from(&mut buf) => match received {
                    Ok(received) => received,
                    // Windows reports here that an earlier packet did not arrive.
                    Err(_) => {
                        sleep(Duration::from_millis(20)).await;
                        continue;
                    }
                },
            };
            if from.ip().to_canonical() != config.client.to_canonical() {
                if strangers.len() < STRANGERS_MAX && strangers.insert(from.ip()) {
                    on_event(Event::Stranger(from.ip()));
                }
                continue;
            }
            let Some(request) = packet::request(&buf[..len]) else {
                continue;
            };
            if busy.contains(&from) || transfers.len() >= TRANSFERS_MAX {
                continue;
            }
            last_id += 1;
            busy.insert(from);
            let task = Task {
                id: last_id,
                own: address.ip(),
                client: from,
                folder: config.folder.clone(),
                stop: stop.clone(),
            };
            let on_event = Arc::clone(&on_event);
            transfers.spawn(async move {
                // The socket ends with it: an error the client did not hear is not repeated.
                if let Err(err) = task.answer(request, &*on_event).await {
                    tracing::warn!("TFTP answer failed: {err}");
                }
                from
            });
        }
        // Later requests get the "nobody is there" of the system.
        drop(socket);
        if !transfers.is_empty() {
            on_event(Event::Closing);
        }
        let all = async { while transfers.join_next().await.is_some() {} };
        let _ = tokio::time::timeout(GRACE, all).await;
    }
}

/// Wait until the server is stopped at least as far as `wanted`, or its owner is gone.
async fn reached(stop: &mut watch::Receiver<Stop>, wanted: Stop) {
    let _ = stop.wait_for(|stop| *stop >= wanted).await;
}

/// Address of this computer on the way to `client`. Sends nothing.
async fn own_address(client: IpAddr) -> Result<IpAddr, TftpError> {
    let any: SocketAddr = if client.is_ipv4() {
        ([0, 0, 0, 0], 0).into()
    } else {
        ([0u16; 8], 0).into()
    };
    let socket = UdpSocket::bind(any).await.map_err(TftpError::Io)?;
    let no_route = |_| TftpError::NoRoute(client);
    socket.connect((client, 9)).await.map_err(no_route)?;
    let own = socket.local_addr().map_err(no_route)?.ip();
    if own.is_unspecified() {
        return Err(TftpError::NoRoute(client));
    }
    Ok(own)
}

struct Task {
    id: u32,
    own: IpAddr,
    client: SocketAddr,
    folder: PathBuf,
    stop: watch::Receiver<Stop>,
}

impl Task {
    async fn answer(mut self, request: Request, on_event: &impl Fn(Event)) -> std::io::Result<()> {
        // Every transfer has a port of its own, open only for this client.
        let socket = UdpSocket::bind((self.own, 0)).await?;
        socket.connect(self.client).await?;
        let refuse = |code, text| packet::error(code, text);
        let (file, octet, options) = match request {
            Request::Write { file } => {
                on_event(Event::WriteRefused(shown(&file)));
                socket.send(&refuse(Code::Denied, "Read only")).await?;
                return Ok(());
            }
            Request::Read {
                file,
                octet,
                options,
            } => (file, octet, options),
        };
        if !octet {
            on_event(Event::TextMode(shown(&file)));
            let answer = refuse(Code::Illegal, "Use binary (octet) mode");
            socket.send(&answer).await?;
            return Ok(());
        }
        let folder = self.folder.clone();
        let wanted = file.clone();
        let opened = tokio::task::spawn_blocking(move || {
            let Some(found) = find_file(&folder, &wanted)? else {
                return Ok(None);
            };
            let (file, size) = open(&folder, &found)?;
            Ok::<_, std::io::Error>(Some((found, file, size)))
        })
        .await?;
        let (found, source, size): (FileInfo, _, _) = match opened {
            Ok(Some(found)) => found,
            Ok(None) => {
                on_event(Event::NotFound(shown(&file)));
                socket
                    .send(&refuse(Code::NotFound, "File not found"))
                    .await?;
                return Ok(());
            }
            Err(err) => {
                let id = self.id;
                let file = shown(&file);
                on_event(Event::Started { id, file, size: 0 });
                let reason = Failure::Io(err.to_string());
                on_event(Event::Failed { id, reason });
                socket
                    .send(&refuse(Code::Undefined, "The file cannot be read"))
                    .await?;
                return Ok(());
            }
        };
        let id = self.id;
        on_event(Event::Started {
            id,
            file: found.name,
            size,
        });
        let start = Instant::now();
        let mut reported = start;
        let terms = Terms::new(&options, size);
        let source = std::io::BufReader::with_capacity(256 * 1024, source);
        let progress = |sent| {
            if reported.elapsed() >= PROGRESS_EVERY {
                reported = Instant::now();
                on_event(Event::Progress { id, sent });
            }
        };
        let result = tokio::select! {
            result = transfer::send(&socket, source, &terms, progress) => result,
            () = reached(&mut self.stop, Stop::Now) => Err(Failure::Stopped),
        };
        match result {
            Ok(()) => on_event(Event::Finished {
                id,
                ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            }),
            Err(reason) => {
                if !matches!(reason, Failure::Refused(_)) {
                    let _ = socket.send(&refuse(Code::Undefined, "Stopped")).await;
                }
                on_event(Event::Failed { id, reason });
            }
        }
        Ok(())
    }
}

/// A requested name for the screen: short and without control characters.
fn shown(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(200).collect()
}
