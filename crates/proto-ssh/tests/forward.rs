//! Port forwarding through a real SSH server in this process.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{Algorithm, PrivateKey};
use russh::server::{
    self, Auth, ChannelOpenHandle, Msg, RunningServerHandle, Server as _, Session,
};
use russh::{Channel, ChannelOpenFailure};
use rustremote_proto_ssh::{
    ForwardEnd, ForwardPort, ForwardProblem, ForwardState, HostKeyPolicy, ProtoSshError, Relay,
    SocksProxy, SshConnectConfig, SshCredentials, SshSession,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use zeroize::Zeroizing;

const SOON: Duration = Duration::from_secs(5);

/// Like sshd: connects to what it is told to, unless the port is refused.
/// Nothing ever answers for the host `silent`.
#[derive(Clone)]
struct Gate {
    allowed: Arc<AtomicBool>,
}

impl server::Server for Gate {
    type Handler = Self;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

impl server::Handler for Gate {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        from: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(from, "127.0.0.1");
        if !self.allowed.load(Ordering::Relaxed) {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        let target = (host.to_owned(), u16::try_from(port).unwrap());
        tokio::spawn(async move {
            if target.0 == "silent" {
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
            match TcpStream::connect(target).await {
                Ok(mut stream) => {
                    reply.accept().await;
                    let mut channel = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut channel, &mut stream).await;
                }
                Err(_) => reply.reject(ChannelOpenFailure::ConnectFailed).await,
            }
        });
        Ok(())
    }
}

struct Bench {
    config: SshConnectConfig,
    allowed: Arc<AtomicBool>,
    server: RunningServerHandle,
}

async fn bench() -> Bench {
    let mut config = server::Config::default();
    config.keys = vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()];
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let allowed = Arc::new(AtomicBool::new(true));
    let mut gate = Gate {
        allowed: Arc::clone(&allowed),
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let running = gate.run_on_socket(Arc::new(config), &listener);
        let _ = tx.send(running.handle());
        let _ = running.await;
    });
    Bench {
        config: SshConnectConfig {
            host: "127.0.0.1".into(),
            port,
            username: "root".into(),
            credentials: SshCredentials::Password(Zeroizing::new("x".into())),
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: SOON,
            keepalive_interval: None,
            modern_only: false,
        },
        allowed,
        server: rx.await.unwrap(),
    }
}

/// Sends back what it gets.
async fn echo(port: u16) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    port
}

/// A port on which nothing listens.
async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

struct Open {
    port: u16,
    stop: watch::Sender<bool>,
    states: mpsc::UnboundedReceiver<ForwardState>,
    running: JoinHandle<ForwardEnd>,
}

impl Open {
    async fn until(&mut self, wanted: impl Fn(&ForwardState) -> bool) -> ForwardState {
        timeout(SOON, async {
            loop {
                let state = self.states.recv().await.expect("still open");
                if wanted(&state) {
                    return state;
                }
            }
        })
        .await
        .expect("the state")
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect(("127.0.0.1", self.port)).await.unwrap()
    }
}

async fn open(bench: &Bench, host: &str, port: u16) -> Result<Open, ProtoSshError> {
    let taken = ForwardPort::bind(0).await?;
    let local = taken.address().port();
    let session = SshSession::connect(bench.config.clone()).await?;
    let forward = taken.lead(session, host, port).await?;
    let (stop, stopped) = watch::channel(false);
    let (tx, states) = mpsc::unbounded_channel();
    let running = tokio::spawn(async move {
        forward
            .run(stopped, |state| {
                let _ = tx.send(state);
            })
            .await
    });
    Ok(Open {
        port: local,
        stop,
        states,
        running,
    })
}

async fn say(stream: &mut TcpStream, text: &[u8]) {
    stream.write_all(text).await.unwrap();
    let mut back = vec![0; text.len()];
    timeout(SOON, stream.read_exact(&mut back))
        .await
        .expect("an answer")
        .unwrap();
    assert_eq!(back, text);
}

/// The connection was closed without an answer.
async fn is_cut(stream: &mut TcpStream) {
    let read = timeout(SOON, stream.read(&mut [0; 8])).await.expect("cut");
    assert!(matches!(read, Ok(0) | Err(_)));
}

#[tokio::test]
async fn data_gets_through_and_is_counted() {
    let bench = bench().await;
    let mut open = open(&bench, "127.0.0.1", echo(0).await).await.unwrap();
    let mut one = open.connect().await;
    let mut two = open.connect().await;
    say(&mut one, b"hello").await;
    say(&mut two, b"abc").await;
    let state = open.until(|state| state.bytes == 16).await;
    assert_eq!((state.connections, state.problem), (2, None));

    // The end of one side reaches the other one.
    let big = vec![7; 3_000_000];
    let (mut read, mut write) = one.into_split();
    let sent = big.clone();
    tokio::spawn(async move {
        write.write_all(&sent).await.unwrap();
        write.shutdown().await.unwrap();
    });
    let mut back = Vec::new();
    timeout(SOON * 4, read.read_to_end(&mut back))
        .await
        .expect("the end")
        .unwrap();
    assert!(back == big);
    open.until(|state| state.connections == 1).await;
}

#[tokio::test]
async fn stopping_closes_the_port_and_its_connections() {
    let bench = bench().await;
    let open = open(&bench, "127.0.0.1", echo(0).await).await.unwrap();
    let mut stream = open.connect().await;
    say(&mut stream, b"hello").await;
    open.stop.send_replace(true);
    let end = timeout(SOON, open.running).await.expect("an end").unwrap();
    assert_eq!(end, ForwardEnd::Stopped);
    is_cut(&mut stream).await;
    ForwardPort::bind(open.port)
        .await
        .expect("the port is free");
}

#[tokio::test]
async fn a_server_that_goes_away_ends_it() {
    let bench = bench().await;
    let open = open(&bench, "127.0.0.1", echo(0).await).await.unwrap();
    bench.server.shutdown("bye".into());
    let end = timeout(SOON, open.running).await.expect("an end").unwrap();
    assert_eq!(end, ForwardEnd::Lost);
    assert!(TcpStream::connect(("127.0.0.1", open.port)).await.is_err());
}

#[tokio::test]
async fn a_server_that_refuses_does_not_open_it() {
    let bench = bench().await;
    let target = echo(0).await;
    bench.allowed.store(false, Ordering::Relaxed);
    let refused = open(&bench, "127.0.0.1", target).await;
    assert!(matches!(refused, Err(ProtoSshError::ForwardDenied)));

    // Refused later: the port stays, and the reason is known.
    bench.allowed.store(true, Ordering::Relaxed);
    let mut open = open(&bench, "127.0.0.1", target).await.unwrap();
    bench.allowed.store(false, Ordering::Relaxed);
    is_cut(&mut open.connect().await).await;
    open.until(|state| state.problem == Some(ForwardProblem::Denied))
        .await;
}

#[tokio::test]
async fn a_service_may_start_later() {
    let bench = bench().await;
    let target = free_port().await;
    let mut open = open(&bench, "127.0.0.1", target).await.unwrap();
    open.until(|state| state.problem == Some(ForwardProblem::Unreachable))
        .await;
    is_cut(&mut open.connect().await).await;
    echo(target).await;
    let mut stream = open.connect().await;
    say(&mut stream, b"hello").await;
    open.until(|state| state.problem.is_none()).await;
}

#[tokio::test]
async fn a_target_that_never_answers_does_not_hold_up_the_end() {
    let bench = bench().await;
    let open = open(&bench, "silent", 1).await.unwrap();
    let mut waiting = open.connect().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    open.stop.send_replace(true);
    let end = timeout(SOON, open.running).await.expect("an end").unwrap();
    assert_eq!(end, ForwardEnd::Stopped);
    is_cut(&mut waiting).await;
}

#[tokio::test]
async fn a_port_in_use_is_named() {
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = taken.local_addr().unwrap().port();
    let refused = ForwardPort::bind(port).await;
    assert!(matches!(refused, Err(ProtoSshError::PortInUse(p)) if p == port));
}

impl Bench {
    /// Connections to the server that are open now.
    fn connections(&self) -> usize {
        // One is held by the bench, one by the server itself.
        Arc::strong_count(&self.allowed) - 2
    }

    async fn until_left(&self) {
        timeout(SOON, async {
            while self.connections() > 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("nobody is connected any more");
    }
}

async fn jump(bench: &Bench) -> Arc<SshSession> {
    Arc::new(SshSession::connect(bench.config.clone()).await.unwrap())
}

#[tokio::test]
async fn a_session_goes_through_another_server() {
    let (gate, target) = (bench().await, bench().await);
    let via = jump(&gate).await;
    assert!(via.answers(SOON).await);
    let through = |config| SshSession::connect_through(config, None, Some(Arc::clone(&via)));
    let session = through(target.config.clone()).await.unwrap();
    assert_eq!(session.peer(), None);
    assert_eq!((gate.connections(), target.connections()), (1, 1));

    // The key that counts is that of the target.
    let mut pinned = target.config.clone();
    pinned.host_key_policy = HostKeyPolicy::PinnedSha256("SHA256:other".into());
    assert!(matches!(
        through(pinned).await,
        Err(ProtoSshError::HostKeyRejected { .. })
    ));
    let mut gone = target.config.clone();
    gone.port = free_port().await;
    assert!(matches!(
        through(gone).await,
        Err(ProtoSshError::ForwardUnreachable)
    ));
    let mut silent = target.config.clone();
    silent.host = "silent".into();
    silent.connect_timeout = Duration::from_millis(300);
    assert!(matches!(through(silent).await, Err(ProtoSshError::Timeout)));
    gate.allowed.store(false, Ordering::Relaxed);
    assert!(matches!(
        through(target.config.clone()).await,
        Err(ProtoSshError::ForwardDenied)
    ));

    // The jump server is left with the last session that needs it.
    drop(via);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(gate.connections(), 1);
    drop(session);
    target.until_left().await;
    gate.until_left().await;
}

#[tokio::test]
async fn a_relay_for_one_connection_ends_with_it() {
    let gate = bench().await;
    let address = Relay::once(jump(&gate).await, "127.0.0.1", echo(0).await)
        .await
        .unwrap();
    let mut stream = TcpStream::connect(address).await.unwrap();
    say(&mut stream, b"hello").await;
    assert!(TcpStream::connect(address).await.is_err());
    drop(stream);
    gate.until_left().await;

    let refused = Relay::once(jump(&gate).await, "127.0.0.1", free_port().await).await;
    assert!(matches!(refused, Err(ProtoSshError::ForwardUnreachable)));
    gate.until_left().await;
}

#[tokio::test]
async fn a_relay_that_stays_closes_when_it_is_dropped() {
    let gate = bench().await;
    let (at, target) = ([127, 0, 0, 1].into(), echo(0).await);
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wanted = taken.local_addr().unwrap().port();
    let relay = Relay::open(jump(&gate).await, "127.0.0.1", target, at, wanted)
        .await
        .unwrap();
    assert_ne!(relay.address().port(), wanted);
    let mut one = TcpStream::connect(relay.address()).await.unwrap();
    let mut two = TcpStream::connect(relay.address()).await.unwrap();
    say(&mut one, b"hello").await;
    say(&mut two, b"again").await;
    let address = relay.address();
    drop((relay, taken));
    // Free again at once for the next one.
    let next = Relay::open(jump(&gate).await, "127.0.0.1", target, at, address.port());
    assert_eq!(next.await.unwrap().address(), address);
    is_cut(&mut one).await;
    is_cut(&mut two).await;
    // Windows may still take one in the moment the port closes, and cuts it.
    if let Ok(mut late) = TcpStream::connect(address).await {
        is_cut(&mut late).await;
    }
    assert!(TcpStream::connect(address).await.is_err());
    gate.until_left().await;
    let at = [127, 0, 0, 1].into();
    let gone = Relay::open(jump(&gate).await, "127.0.0.1", free_port().await, at, 0).await;
    assert!(matches!(gone, Err(ProtoSshError::ForwardUnreachable)));
    let everyone = Relay::open(jump(&gate).await, "x", 1, [0, 0, 0, 0].into(), 0).await;
    assert!(matches!(everyone, Err(ProtoSshError::InvalidConfig(_))));
}

/// Ask the proxy for `address` (kind and bytes); returns its answer.
async fn socks(proxy: &SocksProxy, command: u8, address: &[u8], port: u16) -> (TcpStream, u8) {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy.port()))
        .await
        .unwrap();
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut hello = [0; 2];
    stream.read_exact(&mut hello).await.unwrap();
    assert_eq!(hello, [5, 0]);
    let mut ask = vec![5, command, 0];
    ask.extend_from_slice(address);
    ask.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&ask).await.unwrap();
    let mut answer = [0; 10];
    timeout(SOON, stream.read_exact(&mut answer))
        .await
        .expect("an answer")
        .unwrap();
    (stream, answer[1])
}

#[tokio::test]
async fn a_browser_goes_through_the_proxy() {
    let gate = bench().await;
    let target = echo(0).await;
    let proxy = SocksProxy::open(jump(&gate).await, 0).await.unwrap();
    let (address, name) = ([1, 127, 0, 0, 1], b"\x03\x09127.0.0.1");
    for host in [&address[..], &name[..]] {
        let (mut stream, answer) = socks(&proxy, 1, host, target).await;
        assert_eq!(answer, 0);
        say(&mut stream, b"hello").await;
    }
    assert_eq!(socks(&proxy, 1, &address, free_port().await).await.1, 4);
    assert_eq!(socks(&proxy, 2, &address, target).await.1, 7);
    gate.allowed.store(false, Ordering::Relaxed);
    assert_eq!(socks(&proxy, 1, &address, target).await.1, 2);
    gate.allowed.store(true, Ordering::Relaxed);

    // Whoever wants to log in is not let in.
    let mut stream = TcpStream::connect(("127.0.0.1", proxy.port()))
        .await
        .unwrap();
    stream.write_all(&[5, 1, 2]).await.unwrap();
    let mut hello = [0; 2];
    stream.read_exact(&mut hello).await.unwrap();
    assert_eq!(hello, [5, 0xff]);

    // The connection to the server is lost: a new one takes its place.
    gate.server.shutdown("bye".into());
    timeout(SOON, async {
        while !proxy.is_lost() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("lost");
    let other = bench().await;
    proxy.renew(jump(&other).await);
    assert!(!proxy.is_lost());
    assert_eq!(socks(&proxy, 1, &address, target).await.1, 0);
    let port = proxy.port();
    let second = SocksProxy::open(jump(&other).await, port).await.unwrap();
    assert_ne!(second.port(), port);
    drop((proxy, second));
    other.until_left().await;
}
