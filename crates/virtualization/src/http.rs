//! HTTPS with a certificate check that also knows certificates the user has
//! accepted, shared by all systems.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, SET_COOKIE};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};
use rustremote_core::device_passwords::Address;
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{Result, VirtualError};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// Limit of a request; a guest agent that hangs answers after a few seconds.
const TIMEOUT: Duration = Duration::from_secs(15);
/// Limit of a request for a whole list.
pub(crate) const LIST_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest accepted answer; thousands of guests fit.
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Host and port of a typed address: `192.0.2.5`, `pve1:8006` or a URL.
pub fn split_address(text: &str, default_port: u16) -> Result<(String, u16)> {
    let text = text.trim();
    let host = match Address::parse(text).ok_or(VirtualError::BadAddress)? {
        Address::Ip(ip) => ip.to_string(),
        Address::Name(name) => name,
    };
    let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Without brackets, the colons of an IPv6 address start no port.
    let plain_v6 = !authority.starts_with('[') && authority.matches(':').count() > 1;
    let port = match authority.rsplit_once(':') {
        Some((_, port)) if !plain_v6 && !port.contains(']') => port
            .parse()
            .ok()
            .filter(|port| *port > 0)
            .ok_or(VirtualError::BadAddress)?,
        _ => default_port,
    };
    Ok((host, port))
}

/// Which server to read, and the certificate the user has accepted for it.
#[derive(Debug, Clone)]
pub struct Server {
    /// Address or name.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Fingerprint of an accepted certificate, `AB:CD:…`.
    pub trusted: Option<String>,
}

/// How to log in. Has no `Debug` on purpose.
#[derive(Clone)]
pub struct Login {
    /// User as the system expects it. Proxmox VE also takes the id of an API
    /// token, `user@realm!token`.
    pub username: String,
    /// Secret of the token, or the password.
    pub secret: Zeroizing<String>,
}

/// Accepts what the operating system trusts, and the one pinned certificate.
#[derive(Debug)]
struct Verifier {
    system: rustls_platform_verifier::Verifier,
    trusted: Option<String>,
    refused: Arc<Mutex<Option<String>>>,
}

fn fingerprint(certificate: &CertificateDer<'_>) -> String {
    let digest = Sha256::digest(certificate.as_ref());
    let bytes: Vec<String> = digest.iter().map(|byte| format!("{byte:02X}")).collect();
    bytes.join(":")
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let shown = fingerprint(end_entity);
        if self.trusted.as_deref() == Some(shown.as_str()) {
            return Ok(ServerCertVerified::assertion());
        }
        let checked = self.system.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        checked.map_err(|_| {
            *self
                .refused
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(shown);
            CertificateError::ApplicationVerificationFailure.into()
        })
    }

    // The server must prove that the certificate is its own, pinned or not.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.system.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.system.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.system.supported_verify_schemes()
    }
}

/// Every byte but letters, digits and `-._~` as `%XX`.
pub(crate) fn encode(text: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len() * 3));
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn secret_header(text: &str) -> Result<HeaderValue> {
    let mut value = HeaderValue::from_str(text).map_err(|_| VirtualError::LoginRefused)?;
    value.set_sensitive(true);
    Ok(value)
}

// Deprecated for its missing post-quantum algorithms, see `update.rs` of the app.
#[allow(deprecated)]
fn crypto() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The innermost reason, without the address that reqwest puts in front.
fn reason(err: &reqwest::Error) -> String {
    let mut source: &dyn std::error::Error = err;
    while let Some(inner) = source.source() {
        source = inner;
    }
    source.to_string()
}

/// A connection to one server. Clones share it.
#[derive(Clone)]
pub(crate) struct Http {
    tls: ClientConfig,
    refused: Arc<Mutex<Option<String>>>,
    client: reqwest::Client,
    /// `https://host:port`
    root: String,
    /// Address it was asked to connect to.
    pub host: String,
    pub port: u16,
}

/// An answer that arrived, whatever its status.
pub(crate) struct Answer {
    pub status: u16,
    /// First part of the first cookie, `name=value`.
    pub cookie: Option<HeaderValue>,
    pub body: Zeroizing<Vec<u8>>,
}

fn client(tls: &ClientConfig, headers: HeaderMap) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls.clone())
        .default_headers(headers)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TIMEOUT)
        .https_only(true)
        // Like SSH: straight to the server, and nowhere else.
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| VirtualError::Unreachable(reason(&e)))
}

impl Http {
    pub fn new(server: &Server) -> Result<Self> {
        let refused = Arc::new(Mutex::new(None));
        let failed = |err: String| VirtualError::Unreachable(err);
        let system =
            rustls_platform_verifier::Verifier::new(crypto()).map_err(|e| failed(e.to_string()))?;
        let tls = ClientConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .map_err(|e| failed(e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Verifier {
                system,
                trusted: server.trusted.clone(),
                refused: Arc::clone(&refused),
            }))
            .with_no_client_auth();
        let host = match server.host.contains(':') {
            true => format!("[{}]", server.host),
            false => server.host.clone(),
        };
        Ok(Self {
            client: client(&tls, HeaderMap::new())?,
            tls,
            refused,
            root: format!("https://{host}:{}", server.port),
            host: server.host.clone(),
            port: server.port,
        })
    }

    /// Send these headers with every request, such as those of a login.
    pub fn set_headers(&mut self, headers: HeaderMap) -> Result<()> {
        self.client = client(&self.tls, headers)?;
        Ok(())
    }

    /// The address asked, for finding the guest addresses close to it.
    pub fn ip(&self) -> Option<std::net::IpAddr> {
        self.host.parse().ok()
    }

    /// `path` starts with `/`.
    pub fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.client.get(format!("{}{path}", self.root))
    }

    pub fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.client.post(format!("{}{path}", self.root))
    }

    fn lost(&self, err: &reqwest::Error) -> VirtualError {
        let seen = self
            .refused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        match seen {
            Some(fingerprint) => VirtualError::UntrustedCertificate { fingerprint },
            None => VirtualError::Unreachable(reason(err)),
        }
    }

    /// The certificate is checked before anything is sent.
    pub async fn send(&self, request: reqwest::RequestBuilder) -> Result<Answer> {
        let mut answer = request.send().await.map_err(|e| self.lost(&e))?;
        let status = answer.status().as_u16();
        let cookie = answer.headers().get(SET_COOKIE).and_then(|value| {
            let pair = value.as_bytes().split(|byte| *byte == b';').next()?;
            let mut pair = HeaderValue::from_bytes(pair).ok()?;
            pair.set_sensitive(true);
            Some(pair)
        });
        let mut body = Zeroizing::new(Vec::new());
        while let Some(chunk) = answer.chunk().await.map_err(|e| self.lost(&e))? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BODY_BYTES {
                return Err(VirtualError::WrongServer(status));
            }
        }
        Ok(Answer {
            status,
            cookie,
            body,
        })
    }

    /// A JSON answer; every status but 200 is an error.
    pub async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value> {
        let answer = self.send(request).await?;
        match answer.status {
            200 => {}
            401 => return Err(VirtualError::LoginRefused),
            403 => return Err(VirtualError::Denied),
            status => return Err(VirtualError::WrongServer(status)),
        }
        serde_json::from_slice(&answer.body).map_err(|_| VirtualError::WrongServer(200))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses() {
        let ok = |text: &str| split_address(text, 8006).unwrap();
        assert_eq!(ok(" 192.0.2.5 "), ("192.0.2.5".into(), 8006));
        assert_eq!(
            ok("https://PVE1.example/#v1"),
            ("pve1.example".into(), 8006)
        );
        assert_eq!(ok("https://192.0.2.5:443/"), ("192.0.2.5".into(), 443));
        assert_eq!(ok("2001:db8::5"), ("2001:db8::5".into(), 8006));
        assert_eq!(ok("[2001:db8::5]:8443"), ("2001:db8::5".into(), 8443));
        for bad in ["", "a b", "pve1:0", "pve1:99999"] {
            assert_eq!(
                split_address(bad, 8006),
                Err(VirtualError::BadAddress),
                "{bad}"
            );
        }
    }

    #[test]
    fn values_are_encoded_for_forms_and_cookies() {
        assert_eq!(encode("a+b=/&ş").as_str(), "a%2Bb%3D%2F%26%C5%9F");
        assert_eq!(
            encode("PVE:root@pam:1::x").as_str(),
            "PVE%3Aroot%40pam%3A1%3A%3Ax"
        );
    }
}
