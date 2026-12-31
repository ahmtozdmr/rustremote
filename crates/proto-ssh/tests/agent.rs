//! Logins with the keys of an SSH agent: a small agent on a socket and a real
//! server in this process.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::signature::Signer as _;
use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server::{self, Auth, PublicKeyOffer, Server as _, VerifiedPublicKey};
use russh::{kex, MethodKind, MethodSet, Preferred};
use rustremote_proto_ssh::agent::{list_agents, AgentKind};
use rustremote_proto_ssh::{
    HostKeyPolicy, ProtoSshError, SshConnectConfig, SshCredentials, SshSession,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

fn key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("key")
}

/// One entry in the list of the test agent.
#[derive(Clone)]
enum Entry {
    Key(PrivateKey),
    /// The agent has the key, but the person refuses to use it.
    Refused(PrivateKey),
    /// Something this program does not know.
    Unknown,
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend(u32::try_from(bytes.len()).expect("length").to_be_bytes());
    out.extend(bytes);
}

fn take<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let (len, rest) = input.split_at(4);
    let len = u32::from_be_bytes(len.try_into().expect("length")) as usize;
    let (value, rest) = rest.split_at(len);
    *input = rest;
    value
}

fn answer(entries: &[Entry], request: &[u8]) -> Vec<u8> {
    let blob = |key: &PrivateKey| key.public_key().to_bytes().expect("blob");
    match request[0] {
        11 => {
            let mut out = vec![12];
            out.extend(u32::try_from(entries.len()).expect("count").to_be_bytes());
            for entry in entries {
                match entry {
                    Entry::Key(key) | Entry::Refused(key) => put(&mut out, &blob(key)),
                    Entry::Unknown => {
                        let mut unknown = Vec::new();
                        put(&mut unknown, b"ssh-future");
                        put(&mut out, &unknown);
                    }
                }
                // "şifre" as an old Windows program writes it, which is no UTF-8.
                put(&mut out, b"\xfeifre");
            }
            out
        }
        13 => {
            let mut rest = &request[1..];
            let wanted = take(&mut rest);
            let data = take(&mut rest);
            let key = entries.iter().find_map(|entry| match entry {
                Entry::Key(key) if blob(key) == wanted => Some(key),
                _ => None,
            });
            let Some(key) = key else {
                return vec![5];
            };
            let signature = key.try_sign(data).expect("sign");
            let mut inner = Vec::new();
            put(&mut inner, signature.algorithm().as_str().as_bytes());
            put(&mut inner, signature.as_bytes());
            let mut out = vec![14];
            put(&mut out, &inner);
            out
        }
        _ => vec![5],
    }
}

/// A folder for the socket of an agent that is removed at the end.
struct TestAgent(PathBuf);

impl TestAgent {
    fn path(&self) -> PathBuf {
        self.0.join("agent")
    }
}

impl Drop for TestAgent {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn no_agent() -> TestAgent {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "rr-agent-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("folder");
    TestAgent(dir)
}

fn agent(entries: Vec<Entry>) -> TestAgent {
    let agent = no_agent();
    let listener = UnixListener::bind(agent.path()).expect("bind");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(talk(stream, entries.clone()));
        }
    });
    agent
}

async fn talk(mut stream: UnixStream, entries: Vec<Entry>) -> std::io::Result<()> {
    loop {
        let len = stream.read_u32().await?;
        let mut request = vec![0; len as usize];
        stream.read_exact(&mut request).await?;
        let mut reply = Vec::new();
        put(&mut reply, &answer(&entries, &request));
        stream.write_all(&reply).await?;
    }
}

#[derive(Clone)]
struct KeyServer {
    accepts: Vec<PublicKey>,
    /// Whether a password is needed after the key.
    second_step: bool,
    /// Hangs up when it is offered more keys than this.
    patience: u32,
    offered: Arc<Mutex<u32>>,
}

impl server::Server for KeyServer {
    type Handler = Self;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

fn reject(method: MethodKind, partial_success: bool) -> Auth {
    Auth::Reject {
        proceed_with_methods: Some(MethodSet::from([method].as_slice())),
        partial_success,
    }
}

impl KeyServer {
    fn new(accepts: &[&PrivateKey]) -> Self {
        Self {
            accepts: accepts.iter().map(|k| k.public_key().clone()).collect(),
            second_step: false,
            patience: u32::MAX,
            offered: Arc::default(),
        }
    }

    fn check(&self, key: &PublicKey) -> Auth {
        if self.accepts.iter().any(|k| k.key_data() == key.key_data()) {
            Auth::Accept
        } else {
            reject(MethodKind::PublicKey, false)
        }
    }

    /// Log in with the keys of `agent`.
    async fn login(&self, agent: &TestAgent) -> Result<SshSession, ProtoSshError> {
        self.login_with(agent, Preferred::DEFAULT).await
    }

    async fn login_with(
        &self,
        agent: &TestAgent,
        preferred: Preferred,
    ) -> Result<SshSession, ProtoSshError> {
        let mut config = server::Config::default();
        config.keys = vec![key()];
        config.auth_rejection_time = Duration::ZERO;
        config.preferred = preferred;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let mut server = self.clone();
        tokio::spawn(async move {
            let _ = server.run_on_socket(Arc::new(config), &listener).await;
        });
        SshSession::connect(SshConnectConfig {
            host: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            credentials: SshCredentials::Agent {
                socket: Some(agent.path()),
            },
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: Duration::from_secs(10),
            keepalive_interval: None,
            modern_only: false,
        })
        .await
    }

    fn offered(&self) -> u32 {
        *self.offered.lock().unwrap()
    }
}

impl server::Handler for KeyServer {
    type Error = russh::Error;

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        offer: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        let mut offered = self.offered.lock().unwrap();
        if *offered == self.patience {
            return Err(russh::Error::Disconnect);
        }
        *offered += 1;
        Ok(self.check(offer.public_key))
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(match self.check(key.public_key) {
            Auth::Accept if self.second_step => reject(MethodKind::Password, true),
            result => result,
        })
    }
}

#[tokio::test]
async fn a_key_of_the_agent_logs_in() {
    let known = key();
    let agent = agent(vec![Entry::Key(known.clone())]);
    KeyServer::new(&[&known])
        .login(&agent)
        .await
        .expect("login");
}

#[tokio::test]
async fn the_keys_are_offered_in_order_until_one_fits() {
    let known = key();
    let agent = agent(vec![
        Entry::Unknown,
        Entry::Key(key()),
        Entry::Key(known.clone()),
        Entry::Key(key()),
    ]);
    let server = KeyServer::new(&[&known]);
    server.login(&agent).await.expect("login");
    assert_eq!(server.offered(), 2);
}

#[tokio::test]
async fn a_key_the_person_refuses_does_not_stop_the_others() {
    let (refused, known) = (key(), key());
    let agent = agent(vec![
        Entry::Refused(refused.clone()),
        Entry::Key(known.clone()),
    ]);
    let server = KeyServer::new(&[&refused, &known]);
    server.login(&agent).await.expect("login");
}

#[tokio::test]
async fn the_error_says_why_no_key_worked() {
    let known = key();
    let server = KeyServer::new(&[&known]);
    let none = agent(vec![Entry::Unknown]);
    assert!(matches!(
        server.login(&none).await,
        Err(ProtoSshError::AgentNoKeys)
    ));
    assert!(matches!(
        server.login(&no_agent()).await,
        Err(ProtoSshError::AgentUnavailable)
    ));
    // Neither of them bothers the server.
    assert_eq!(server.offered(), 0);

    let refused = agent(vec![Entry::Key(key()), Entry::Refused(known.clone())]);
    assert!(matches!(
        server.login(&refused).await,
        Err(ProtoSshError::AgentRefused)
    ));
    let strangers = agent(vec![Entry::Key(key()), Entry::Key(key())]);
    assert!(matches!(
        server.login(&strangers).await,
        Err(ProtoSshError::AgentKeysRejected(2))
    ));
}

#[tokio::test]
async fn a_server_that_hangs_up_after_too_many_keys_is_named() {
    let known = key();
    let mut entries = vec![Entry::Key(key()); 4];
    entries.push(Entry::Key(known.clone()));
    // Four times the same key is offered once.
    entries.insert(0, Entry::Key(key()));
    entries.insert(0, Entry::Key(key()));
    let agent = agent(entries);
    let mut server = KeyServer::new(&[&known]);
    server.patience = 2;
    assert!(matches!(
        server.login(&agent).await,
        Err(ProtoSshError::AgentHungUp(3))
    ));
    server.patience = 4;
    *server.offered.lock().unwrap() = 0;
    server.login(&agent).await.expect("login");
}

#[tokio::test]
async fn a_key_that_is_only_the_first_step_is_not_reported_as_wrong() {
    let known = key();
    let agent = agent(vec![Entry::Key(known.clone()), Entry::Key(key())]);
    let mut server = KeyServer::new(&[&known]);
    server.second_step = true;
    // The server wants a password next, which only the person could give.
    assert!(matches!(
        server.login(&agent).await,
        Err(ProtoSshError::AuthFailed(_))
    ));
    assert_eq!(server.offered(), 1);
}

#[tokio::test]
async fn the_key_exchange_of_a_session_is_known() {
    let known = key();
    let agent = agent(vec![Entry::Key(known.clone())]);
    let server = KeyServer::new(&[&known]);
    let session = server.login(&agent).await.expect("login");
    let exchange = session.key_exchange().expect("key exchange");
    assert_eq!(exchange.algorithm, "mlkem768x25519-sha256");
    assert!(exchange.post_quantum);

    // A server without it is connected to the same way and is not a weak one.
    let older = Preferred {
        kex: vec![kex::CURVE25519].into(),
        ..Preferred::DEFAULT
    };
    let session = server.login_with(&agent, older).await.expect("login");
    let exchange = session.key_exchange().expect("key exchange");
    assert_eq!(exchange.algorithm, "curve25519-sha256");
    assert!(!exchange.post_quantum);
    assert!(session.weak_algorithms().is_empty());
}

#[tokio::test]
async fn the_keys_can_be_listed() {
    let known = key();
    let agent = agent(vec![Entry::Key(known.clone()), Entry::Unknown]);
    let listed = list_agents(Some(&agent.path())).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, AgentKind::Socket);
    let keys = listed[0].keys.as_ref().expect("running");
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].algorithm, "ssh-ed25519");
    assert_eq!(keys[0].comment, "\u{fffd}ifre");
    assert_eq!(
        keys[0].fingerprint,
        known.fingerprint(Default::default()).to_string()
    );

    let listed = list_agents(Some(&no_agent().path())).await;
    assert!(listed[0].keys.is_none());
}
