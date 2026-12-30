//! Ways through a jump server for programs that only know network connections:
//! a port that leads to one address ([`Relay`]) and a SOCKS5 proxy for a browser
//! ([`SocksProxy`]). Both listen on a loopback address only and close when they
//! are dropped, together with what goes through them.

use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use russh::client::Msg;
use russh::ChannelStream;
use tokio::io::{copy_bidirectional, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};

use crate::error::{ProtoSshError, Result};
use crate::ssh::SshSession;

/// Connections at the same time; more are closed at once.
const CONNECTIONS_MAX: usize = 256;
/// Pause after the system could not hand over a connection.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);
/// How often and how long to wait for a port that is in use.
const PORT_TRIES: u32 = 4;
const PORT_PAUSE: Duration = Duration::from_millis(50);
/// Time for a program to connect, and to say where it wants to go.
const ASK_WAIT: Duration = Duration::from_secs(10);

/// Stops the task together with everything in it.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Take the port `wanted`, or any if it is not free. A relay that was just
/// dropped may need a moment to let go of it.
async fn listen(at: Ipv4Addr, wanted: u16) -> Result<(TcpListener, SocketAddr)> {
    let mut bound = TcpListener::bind((at, wanted)).await;
    for _ in 0..PORT_TRIES {
        if !matches!(&bound, Err(err) if err.kind() == ErrorKind::AddrInUse) {
            break;
        }
        sleep(PORT_PAUSE).await;
        bound = TcpListener::bind((at, wanted)).await;
    }
    let listener = match bound {
        Ok(listener) => listener,
        Err(_) => TcpListener::bind((at, 0)).await?,
    };
    let address = listener.local_addr()?;
    Ok((listener, address))
}

/// Hand every connection to `serve`, for ever.
async fn accept_all<F>(listener: TcpListener, serve: impl Fn(TcpStream, SocketAddr) -> F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = connections.join_next() => {}
            accepted = listener.accept() => match accepted {
                Ok((stream, from)) if connections.len() < CONNECTIONS_MAX => {
                    let _ = stream.set_nodelay(true);
                    connections.spawn(serve(stream, from));
                }
                Ok(_) => tracing::warn!("jump server: too many connections"),
                Err(err) => {
                    tracing::warn!("jump server: {err}");
                    sleep(ACCEPT_PAUSE).await;
                }
            },
        }
    }
}

/// A port of this computer that leads through an SSH server to one address.
pub struct Relay {
    address: SocketAddr,
    _task: Task,
}

impl Relay {
    /// For a program that connects exactly once, to the address this returns. The
    /// way to `host:port` is open then, so one that cannot be reached is an error
    /// here. Nobody else can use the port after the first connection, and
    /// everything ends with it.
    pub async fn once(session: Arc<SshSession>, host: &str, port: u16) -> Result<SocketAddr> {
        let (listener, address) = listen(Ipv4Addr::LOCALHOST, 0).await?;
        let mut remote = session.open_forward(host, port, address).await?;
        tokio::spawn(async move {
            if let Ok(Ok((mut stream, _))) = timeout(ASK_WAIT, listener.accept()).await {
                drop(listener);
                let _ = stream.set_nodelay(true);
                // An error is a connection that one side has cut off.
                let _ = copy_bidirectional(&mut stream, &mut remote).await;
            }
            // Only now: the last one to go closes the connection to the server.
            drop(session);
        });
        Ok(address)
    }

    /// For a program that may connect again by itself. Listens on the loopback
    /// address `at`, on the port `wanted` if it is free. Fails if the server
    /// cannot reach `host:port` now.
    pub async fn open(
        session: Arc<SshSession>,
        host: &str,
        port: u16,
        at: Ipv4Addr,
        wanted: u16,
    ) -> Result<Self> {
        if !at.is_loopback() {
            return Err(ProtoSshError::InvalidConfig("not a loopback address"));
        }
        let (listener, address) = listen(at, wanted).await?;
        drop(session.open_forward(host, port, address).await?);
        let host = host.to_owned();
        let task = tokio::spawn(accept_all(listener, move |mut stream, from| {
            let (session, host) = (Arc::clone(&session), host.clone());
            async move {
                match session.open_forward(&host, port, from).await {
                    Ok(mut remote) => {
                        let _ = copy_bidirectional(&mut stream, &mut remote).await;
                    }
                    Err(err) => tracing::warn!("jump server: {err}"),
                }
            }
        }));
        Ok(Self {
            address,
            _task: Task(task),
        })
    }

    /// Where the program has to connect to.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

/// A SOCKS5 proxy whose connections come out at an SSH server. Names are
/// looked up there too.
pub struct SocksProxy {
    port: u16,
    session: Arc<RwLock<Arc<SshSession>>>,
    _task: Task,
}

impl SocksProxy {
    /// Listen on `127.0.0.1`, on the port `wanted` if it is free.
    pub async fn open(session: Arc<SshSession>, wanted: u16) -> Result<Self> {
        let (listener, address) = listen(Ipv4Addr::LOCALHOST, wanted).await?;
        let session = Arc::new(RwLock::new(session));
        let current = Arc::clone(&session);
        let task = tokio::spawn(accept_all(listener, move |stream, from| {
            let session = Arc::clone(&current.read().unwrap_or_else(PoisonError::into_inner));
            async move {
                if let Err(err) = socks(stream, from, &session).await {
                    tracing::debug!("jump server, browser: {err}");
                }
            }
        }));
        Ok(Self {
            port: address.port(),
            session,
            _task: Task(task),
        })
    }

    /// The port on `127.0.0.1`.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether the connection to the SSH server is gone.
    pub fn is_lost(&self) -> bool {
        self.session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_closed()
    }

    /// Go on through another session.
    pub fn renew(&self, session: Arc<SshSession>) {
        *self.session.write().unwrap_or_else(PoisonError::into_inner) = session;
    }
}

const SOCKS_VERSION: u8 = 5;
const NO_LOGIN: u8 = 0;
const NO_WAY_IN: u8 = 0xff;
const CONNECT: u8 = 1;

/// Answers of RFC 1928.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Reply {
    Open = 0,
    Failed = 1,
    NotAllowed = 2,
    HostUnreachable = 4,
    NoCommand = 7,
    NoAddress = 8,
}

async fn answer(stream: &mut TcpStream, reply: Reply) -> io::Result<()> {
    // The address the server uses is not known: 0.0.0.0:0.
    let bytes = [SOCKS_VERSION, reply as u8, 0, 1, 0, 0, 0, 0, 0, 0];
    stream.write_all(&bytes).await
}

/// Where the browser wants to go; `None` = it has been told why it cannot.
async fn asked(stream: &mut TcpStream) -> io::Result<Option<(String, u16)>> {
    let [version, count] = [stream.read_u8().await?, stream.read_u8().await?];
    let mut ways = vec![0; usize::from(count)];
    stream.read_exact(&mut ways).await?;
    if version != SOCKS_VERSION || !ways.contains(&NO_LOGIN) {
        stream.write_all(&[SOCKS_VERSION, NO_WAY_IN]).await?;
        return Ok(None);
    }
    stream.write_all(&[SOCKS_VERSION, NO_LOGIN]).await?;

    let mut head = [0; 4];
    stream.read_exact(&mut head).await?;
    let [_, command, _, kind] = head;
    let host = match kind {
        1 => Some(IpAddr::from(Ipv4Addr::from(stream.read_u32().await?)).to_string()),
        4 => Some(IpAddr::from(Ipv6Addr::from(stream.read_u128().await?)).to_string()),
        3 => {
            let mut name = vec![0; usize::from(stream.read_u8().await?)];
            stream.read_exact(&mut name).await?;
            String::from_utf8(name).ok().filter(|name| !name.is_empty())
        }
        _ => None,
    };
    let Some(host) = host else {
        answer(stream, Reply::NoAddress).await?;
        return Ok(None);
    };
    let port = stream.read_u16().await?;
    if command != CONNECT {
        answer(stream, Reply::NoCommand).await?;
        return Ok(None);
    }
    Ok(Some((host, port)))
}

async fn socks(mut stream: TcpStream, from: SocketAddr, session: &SshSession) -> io::Result<()> {
    let Some((host, port)) = timeout(ASK_WAIT, asked(&mut stream)).await?? else {
        return Ok(());
    };
    let mut remote: ChannelStream<Msg> = match session.open_forward(&host, port, from).await {
        Ok(remote) => remote,
        Err(err) => {
            let reply = match err {
                ProtoSshError::ForwardUnreachable => Reply::HostUnreachable,
                ProtoSshError::ForwardDenied => Reply::NotAllowed,
                _ => Reply::Failed,
            };
            return answer(&mut stream, reply).await;
        }
    };
    answer(&mut stream, Reply::Open).await?;
    copy_bidirectional(&mut stream, &mut remote).await?;
    Ok(())
}
