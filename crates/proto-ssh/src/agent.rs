//! Login with the keys of an SSH agent: the OpenSSH agent of Windows, Pageant,
//! or whatever `SSH_AUTH_SOCK` names elsewhere. Private keys stay in the agent,
//! which signs for this program.

use std::path::Path;
use std::time::Duration;

use russh::client::{AuthResult, Handle, Handler};
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::agent::AgentIdentity;
use russh::keys::{key::parse_public_key, Algorithm, Certificate, HashAlg};
use russh::{MethodKind, Signer};
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::error::{ProtoSshError, Result};
use crate::login::answered_after;
use crate::ssh::RsaSignature;

/// An agent on this computer answers at once, or is not there.
const OPEN_TIMEOUT: Duration = Duration::from_secs(3);
/// Some agents ask the person to unlock them before they show their keys.
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// Time to confirm the use of a key or to touch a hardware key. Servers do not
/// wait longer than about two minutes for a login.
const SIGN_TIMEOUT: Duration = Duration::from_secs(120);
/// The limit OpenSSH has for a message of an agent.
const MAX_MESSAGE: usize = 256 * 1024;

const REQUEST_IDENTITIES: u8 = 11;
const IDENTITIES_ANSWER: u8 = 12;

/// The agent service that comes with Windows; other programs (1Password,
/// Bitwarden) answer under the same name.
#[cfg(windows)]
const OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

type Stream = Box<dyn AgentStream + Send + Unpin>;

/// Which agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// The OpenSSH agent of Windows.
    #[serde(rename = "openssh")]
    OpenSsh,
    /// Pageant of PuTTY.
    Pageant,
    /// The agent behind a socket, by default the one of `SSH_AUTH_SOCK`.
    Socket,
}

/// A key as an agent describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentKey {
    /// SSH name of the kind of key (`ssh-ed25519`).
    pub algorithm: String,
    /// Name given to the key, printable text only.
    pub comment: String,
    /// SHA-256 fingerprint.
    pub fingerprint: String,
}

/// What one agent offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentInfo {
    /// Which agent.
    pub kind: AgentKind,
    /// Its usable keys, `None` when it does not run or does not answer.
    pub keys: Option<Vec<AgentKey>>,
}

/// An agent that has shown its keys and is ready to sign.
pub(crate) struct OpenAgent {
    signer: AgentSigner,
    identities: Vec<AgentIdentity>,
}

/// The agents of this computer, or the one at `socket`, with their keys.
pub async fn list_agents(socket: Option<&Path>) -> Vec<AgentInfo> {
    let mut agents = Vec::new();
    for kind in kinds(socket) {
        let keys = open(*kind, socket).await.map(|agent| {
            let keys = agent.identities.iter();
            keys.map(|identity| {
                let key = identity.public_key();
                AgentKey {
                    algorithm: key.algorithm().as_str().to_owned(),
                    comment: identity.comment().to_owned(),
                    fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
                }
            })
            .collect()
        });
        agents.push(AgentInfo { kind: *kind, keys });
    }
    agents
}

/// The agents that have a key to offer.
pub(crate) async fn open_with_keys(socket: Option<&Path>) -> Result<Vec<OpenAgent>> {
    let mut agents = Vec::new();
    let mut running = false;
    for kind in kinds(socket) {
        if let Some(agent) = open(*kind, socket).await {
            running = true;
            if !agent.identities.is_empty() {
                agents.push(agent);
            }
        }
    }
    match (agents.is_empty(), running) {
        (false, _) => Ok(agents),
        (true, true) => Err(ProtoSshError::AgentNoKeys),
        (true, false) => Err(ProtoSshError::AgentUnavailable),
    }
}

/// Offer the keys one after the other. The result is a success, or a server
/// that took a key and wants another step.
pub(crate) async fn authenticate<H: Handler>(
    handle: &mut Handle<H>,
    username: &str,
    agents: Vec<OpenAgent>,
    modern_only: bool,
) -> Result<AuthResult> {
    let rsa = RsaSignature::of(handle, modern_only).await?;
    let mut outdated = false;
    // Both agents may hold the same key. A certificate and its key differ.
    let mut offered: Vec<(bool, String)> = Vec::new();
    let mut refused = false;
    'agents: for mut agent in agents {
        for identity in agent.identities {
            let key = identity.public_key().into_owned();
            let certificate = matches!(identity, AgentIdentity::Certificate { .. });
            let id = (certificate, key.fingerprint(HashAlg::Sha256).to_string());
            if offered.contains(&id) {
                continue;
            }
            let hash = match (key.algorithm(), &rsa) {
                (Algorithm::Rsa { .. }, RsaSignature::With(hash)) => *hash,
                (Algorithm::Rsa { .. }, RsaSignature::OnlyOutdated) => {
                    outdated = true;
                    continue;
                }
                _ => None,
            };
            offered.push(id);
            let signer = &mut agent.signer;
            let offer = async {
                match identity {
                    AgentIdentity::PublicKey { key, .. } => {
                        handle
                            .authenticate_publickey_with(username, key, hash, signer)
                            .await
                    }
                    AgentIdentity::Certificate { certificate, .. } => {
                        handle
                            .authenticate_certificate_with(username, certificate, hash, signer)
                            .await
                    }
                }
            };
            // The agent may ask the person before it signs.
            let result = answered_after(SIGN_TIMEOUT, offer).await?;
            match result {
                Ok(AuthResult::Failure {
                    remaining_methods,
                    partial_success: false,
                }) => {
                    if remaining_methods.is_empty() {
                        return Err(ProtoSshError::AgentHungUp(offered.len()));
                    }
                    if !remaining_methods.contains(&MethodKind::PublicKey) {
                        break 'agents;
                    }
                }
                Ok(accepted) => return Ok(accepted),
                Err(SignError::Refused) => refused = true,
                Err(SignError::Disconnected) => {
                    return Err(ProtoSshError::AgentHungUp(offered.len()))
                }
            }
        }
    }
    Err(if refused {
        ProtoSshError::AgentRefused
    } else if outdated {
        RsaSignature::refused()
    } else {
        ProtoSshError::AgentKeysRejected(offered.len())
    })
}

/// Why a key could not be used.
pub(crate) enum SignError {
    /// The agent did not sign.
    Refused,
    /// The server is gone.
    Disconnected,
}

impl From<russh::SendError> for SignError {
    fn from(_: russh::SendError) -> Self {
        Self::Disconnected
    }
}

/// Signs with the keys of one agent.
struct AgentSigner {
    /// Gone after an unfinished answer: the next one could not be told from it.
    client: Option<AgentClient<Stream>>,
}

impl Signer for AgentSigner {
    type Error = SignError;

    async fn auth_sign(
        &mut self,
        key: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> std::result::Result<Vec<u8>, SignError> {
        let mut client = self.client.take().ok_or(SignError::Refused)?;
        let signing = client.sign_request(key, hash_alg, to_sign);
        match tokio::time::timeout(SIGN_TIMEOUT, signing).await {
            Ok(Ok(signed)) => {
                self.client = Some(client);
                Ok(signed)
            }
            Ok(Err(err)) => {
                tracing::warn!("ssh agent did not sign: {err}");
                if matches!(err, russh::keys::Error::AgentFailure) {
                    self.client = Some(client);
                }
                Err(SignError::Refused)
            }
            Err(_) => {
                tracing::warn!("ssh agent did not sign in time");
                Err(SignError::Refused)
            }
        }
    }
}

fn kinds(socket: Option<&Path>) -> &'static [AgentKind] {
    if cfg!(windows) && socket.is_none() {
        &[AgentKind::OpenSsh, AgentKind::Pageant]
    } else {
        &[AgentKind::Socket]
    }
}

/// Connect to an agent and read its keys; `None` when it does not run.
async fn open(kind: AgentKind, socket: Option<&Path>) -> Option<OpenAgent> {
    let mut stream = tokio::time::timeout(OPEN_TIMEOUT, connect(kind, socket))
        .await
        .ok()
        .flatten()?;
    // Pageant counts as connected even when it does not run.
    let answer = tokio::time::timeout(LIST_TIMEOUT, request_identities(&mut stream)).await;
    let identities = match answer {
        Ok(Ok(answer)) => identities(&answer)?,
        Ok(Err(err)) => {
            tracing::debug!(?kind, "ssh agent does not answer: {err}");
            return None;
        }
        Err(_) => {
            tracing::warn!(?kind, "ssh agent did not list its keys in time");
            return None;
        }
    };
    Some(OpenAgent {
        signer: AgentSigner {
            client: Some(AgentClient::connect(stream)),
        },
        identities,
    })
}

#[cfg(windows)]
async fn connect(kind: AgentKind, socket: Option<&Path>) -> Option<Stream> {
    let pipe = match kind {
        AgentKind::Pageant => {
            let client = AgentClient::connect_pageant().await.ok()?;
            return Some(client.into_inner());
        }
        AgentKind::OpenSsh => Path::new(OPENSSH_PIPE),
        AgentKind::Socket => socket?,
    };
    let client = AgentClient::connect_named_pipe(pipe).await.ok()?;
    Some(client.into_inner())
}

#[cfg(unix)]
async fn connect(_kind: AgentKind, socket: Option<&Path>) -> Option<Stream> {
    let path = match socket {
        Some(path) => path.to_owned(),
        None => std::env::var_os("SSH_AUTH_SOCK")?.into(),
    };
    let stream = tokio::net::UnixStream::connect(path).await.ok()?;
    Some(Box::new(stream))
}

/// Ask for the list of keys. russh can do it as well, but gives up on the whole
/// list for one unknown key or a comment that is not UTF-8.
async fn request_identities(stream: &mut Stream) -> std::io::Result<Vec<u8>> {
    stream.write_all(&[0, 0, 0, 1, REQUEST_IDENTITIES]).await?;
    stream.flush().await?;
    let len = stream.read_u32().await? as usize;
    if len > MAX_MESSAGE {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut answer = vec![0; len];
    stream.read_exact(&mut answer).await?;
    Ok(answer)
}

/// Keys in the answer of an agent, without those this program cannot use.
/// `None` when it is no such answer.
fn identities(answer: &[u8]) -> Option<Vec<AgentIdentity>> {
    let (IDENTITIES_ANSWER, rest) = answer.split_first().map(|(kind, rest)| (*kind, rest))? else {
        return None;
    };
    let (_count, mut rest) = rest.split_at_checked(4)?;
    let mut found = Vec::new();
    while !rest.is_empty() {
        let blob = next_string(&mut rest)?;
        let comment = next_string(&mut rest)?;
        found.extend(identity(blob, printable(comment)));
    }
    Some(found)
}

fn next_string<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (len, rest) = input.split_first_chunk::<4>()?;
    let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
    let (value, rest) = rest.split_at_checked(len)?;
    *input = rest;
    Some(value)
}

fn printable(comment: &[u8]) -> String {
    String::from_utf8_lossy(comment)
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

fn identity(blob: &[u8], comment: String) -> Option<AgentIdentity> {
    let mut start = blob;
    let algorithm = next_string(&mut start)?;
    if algorithm.ends_with(b"-cert-v01@openssh.com") {
        let certificate = Certificate::from_bytes(blob).ok()?;
        return Some(AgentIdentity::Certificate {
            certificate,
            comment,
        });
    }
    // No server of today takes DSA, and every key offered counts as an attempt.
    let key = parse_public_key(blob)
        .ok()
        .filter(|key| key.algorithm() != Algorithm::Dsa)?;
    Some(AgentIdentity::PublicKey { key, comment })
}

#[cfg(test)]
mod tests {
    use super::identities;

    #[test]
    fn broken_answers_are_no_list_of_keys() {
        assert!(identities(&[]).is_none());
        assert!(identities(&[5]).is_none());
        assert!(identities(&[12, 0, 0]).is_none());
        assert!(identities(&[12, 0, 0, 0, 1, 0, 0, 0, 9, 1]).is_none());
        assert!(identities(&[12, 0, 0, 0, 0]).is_some_and(|keys| keys.is_empty()));
    }
}
