//! Port forwarding: a port on this computer whose connections come out at the
//! SSH server, each in a channel of its own (`direct-tcpip`).
//!
//! It carries one port to one address. The port listens on `127.0.0.1` only, so
//! nobody else in the network can use it.

use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{copy_bidirectional, AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{interval, sleep, timeout, MissedTickBehavior};

use crate::error::{ProtoSshError, Result};
use crate::ssh::SshSession;

/// Connections at the same time; more are closed at once.
const CONNECTIONS_MAX: usize = 256;
/// How often the state is looked at and reported.
const TICK: Duration = Duration::from_millis(500);
/// How long the first try waits for the target. A firewall that drops packets
/// answers much later; that is no reason to keep the port closed.
const PROBE_WAIT: Duration = Duration::from_secs(5);
/// Pause after the system could not hand over a connection.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// Why the last connection did not get through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardProblem {
    /// The server does not forward to this address, or not at all.
    Denied,
    /// The server got no connection to the address.
    Unreachable,
}

/// A look at a running forwarding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForwardState {
    /// Connections open now.
    pub connections: usize,
    /// Bytes in both directions since the start.
    pub bytes: u64,
    /// Cleared by the next connection that gets through.
    pub problem: Option<ForwardProblem>,
}

/// How a forwarding ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardEnd {
    /// It was told to stop.
    Stopped,
    /// The connection to the SSH server is gone.
    Lost,
}

#[derive(Default)]
struct Shared {
    bytes: AtomicU64,
    problem: Mutex<Option<ForwardProblem>>,
}

impl Shared {
    fn set_problem(&self, problem: Option<ForwardProblem>) {
        *self.problem.lock().unwrap_or_else(PoisonError::into_inner) = problem;
    }

    fn state(&self, connections: usize) -> ForwardState {
        ForwardState {
            connections,
            bytes: self.bytes.load(Ordering::Relaxed),
            problem: *self.problem.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// Where the connections come out, as the SSH server sees it.
#[derive(Clone)]
struct Target {
    host: String,
    port: u16,
}

/// A port that is taken, but not served yet.
pub struct ForwardPort {
    listener: TcpListener,
    address: SocketAddr,
}

impl ForwardPort {
    /// Take `port` of `127.0.0.1`. Done before the login: a port that is in use
    /// is no reason to connect anywhere.
    pub async fn bind(port: u16) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|err| match err.kind() {
                ErrorKind::AddrInUse => ProtoSshError::PortInUse(port),
                // Windows also says this for ports it keeps for itself.
                ErrorKind::PermissionDenied => ProtoSshError::PortDenied(port),
                _ => ProtoSshError::Io(err),
            })?;
        let address = listener.local_addr()?;
        Ok(Self { listener, address })
    }

    /// Address to connect to.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Lead the port through `session` to `host:port`. Fails if the server does
    /// not allow it. A target that does not answer is only a problem to report:
    /// its service may start later.
    pub async fn lead(self, session: SshSession, host: &str, port: u16) -> Result<Forward> {
        let target = Target {
            host: host.to_owned(),
            port,
        };
        let forward = Forward {
            port: self,
            session: Arc::new(session),
            target,
            shared: Arc::default(),
        };
        let probe = tokio::spawn({
            let (session, target) = (Arc::clone(&forward.session), forward.target.clone());
            let shared = Arc::clone(&forward.shared);
            let from = forward.port.address;
            async move {
                // Dropping the stream closes the channel.
                let result = session.open_forward(&target.host, target.port, from).await;
                shared.set_problem(result.as_ref().err().and_then(problem_of));
                result.map(drop)
            }
        });
        match timeout(PROBE_WAIT, probe).await {
            Ok(Ok(Err(err))) if !matches!(err, ProtoSshError::ForwardUnreachable) => {
                let _ = forward.session.disconnect().await;
                Err(err)
            }
            _ => Ok(forward),
        }
    }
}

fn problem_of(err: &ProtoSshError) -> Option<ForwardProblem> {
    match err {
        ProtoSshError::ForwardDenied => Some(ForwardProblem::Denied),
        ProtoSshError::ForwardUnreachable => Some(ForwardProblem::Unreachable),
        _ => None,
    }
}

/// A port ready to take connections.
pub struct Forward {
    port: ForwardPort,
    session: Arc<SshSession>,
    target: Target,
    shared: Arc<Shared>,
}

impl Forward {
    /// Carry connections until `stop` turns `true` or the SSH session ends.
    /// Everything is closed when this returns. `report` hears every change.
    pub async fn run(
        self,
        mut stop: watch::Receiver<bool>,
        report: impl Fn(ForwardState),
    ) -> ForwardEnd {
        let Self {
            port,
            session,
            target,
            shared,
        } = self;
        let mut connections = JoinSet::new();
        let mut tick = interval(TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last = None;
        let end = loop {
            tokio::select! {
                // An error means that nobody is left who could stop it.
                () = stopped(&mut stop) => break ForwardEnd::Stopped,
                _ = tick.tick() => {
                    if session.is_closed() {
                        break ForwardEnd::Lost;
                    }
                    let now = shared.state(connections.len());
                    if last != Some(now) {
                        last = Some(now);
                        report(now);
                    }
                }
                Some(_) = connections.join_next() => {}
                accepted = port.listener.accept() => match accepted {
                    Ok((stream, from)) if connections.len() < CONNECTIONS_MAX => {
                        let (session, target) = (Arc::clone(&session), target.clone());
                        connections.spawn(carry(stream, from, session, target, Arc::clone(&shared)));
                    }
                    Ok(_) => tracing::warn!("port forwarding: too many connections"),
                    Err(err) => {
                        tracing::warn!("port forwarding: {err}");
                        sleep(ACCEPT_PAUSE).await;
                    }
                },
            }
        };
        drop(port);
        connections.shutdown().await;
        let _ = session.disconnect().await;
        end
    }
}

/// Its own function so that nothing of the lock on the value is kept.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

/// One connection, from its start to its end.
async fn carry(
    stream: TcpStream,
    from: SocketAddr,
    session: Arc<SshSession>,
    target: Target,
    shared: Arc<Shared>,
) {
    let _ = stream.set_nodelay(true);
    let mut remote = match session.open_forward(&target.host, target.port, from).await {
        Ok(remote) => remote,
        Err(err) => {
            if let Some(problem) = problem_of(&err) {
                shared.set_problem(Some(problem));
            }
            tracing::debug!("port forwarding: {err}");
            return;
        }
    };
    shared.set_problem(None);
    let mut local = Counted {
        stream,
        bytes: &shared.bytes,
    };
    // An error is a connection that one side has cut off.
    let _ = copy_bidirectional(&mut local, &mut remote).await;
}

/// Counts what goes through, while it does.
struct Counted<'a> {
    stream: TcpStream,
    bytes: &'a AtomicU64,
}

impl Counted<'_> {
    fn add(&self, count: usize) {
        self.bytes
            .fetch_add(u64::try_from(count).unwrap_or(0), Ordering::Relaxed);
    }
}

impl AsyncRead for Counted<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.add(buf.filled().len() - before);
        result
    }
}

impl AsyncWrite for Counted<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(count)) = &result {
            self.add(*count);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
