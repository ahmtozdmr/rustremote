//! HTTPS client for the Proxmox VE API.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, COOKIE};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};
use rustremote_core::device_passwords::{is_api_token, Address};
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{ProxmoxError, Result};

/// Port of the web interface and API.
pub const DEFAULT_PORT: u16 = 8006;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// A guest agent that hangs answers after a few seconds.
const TIMEOUT: Duration = Duration::from_secs(15);
/// Longest accepted answer; thousands of guests fit.
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Host and port of a typed address: `192.0.2.5`, `pve1:8006` or a URL.
pub fn split_address(text: &str) -> Result<(String, u16)> {
    let text = text.trim();
    let host = match Address::parse(text).ok_or(ProxmoxError::BadAddress)? {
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
            .ok_or(ProxmoxError::BadAddress)?,
        _ => DEFAULT_PORT,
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
pub struct Login {
    /// `user@realm!token` of an API token, or `user@realm` (`user` = PAM).
    pub username: String,
    /// Secret of the token, or the password.
    pub secret: Zeroizing<String>,
}

/// A client that is logged in.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    /// Address it was asked to connect to.
    pub(crate) host: String,
    pub(crate) port: u16,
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
fn encode(text: &str) -> Zeroizing<String> {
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

fn secret_header(text: &str) -> Result<HeaderValue> {
    let mut value = HeaderValue::from_str(text).map_err(|_| ProxmoxError::LoginRefused)?;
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

impl Client {
    /// Connect and log in. The certificate is checked before anything is sent.
    pub async fn connect(server: &Server, login: &Login) -> Result<Self> {
        let refused = Arc::new(Mutex::new(None));
        let failed = |err: String| ProxmoxError::Unreachable(err);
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
        let build = |headers: HeaderMap| {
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
                .map_err(|e| ProxmoxError::Unreachable(reason(&e)))
        };
        let host = match server.host.contains(':') {
            true => format!("[{}]", server.host),
            false => server.host.clone(),
        };
        let mut client = Self {
            http: build(HeaderMap::new())?,
            base: format!("https://{host}:{}/api2/json", server.port),
            host: server.host.clone(),
            port: server.port,
        };
        let untrusted = |err: ProxmoxError| {
            let seen = refused
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            match (err, seen) {
                (ProxmoxError::Unreachable(_), Some(fingerprint)) => {
                    ProxmoxError::UntrustedCertificate { fingerprint }
                }
                (err, _) => err,
            }
        };
        let username = login.username.trim();
        let mut headers = HeaderMap::new();
        if is_api_token(username) {
            let value = Zeroizing::new(format!("PVEAPIToken={username}={}", login.secret.trim()));
            headers.insert(AUTHORIZATION, secret_header(&value)?);
        } else {
            let ticket = client.ticket(username, &login.secret).await;
            let cookie = encode(&ticket.map_err(&untrusted)?);
            let value = Zeroizing::new(format!("PVEAuthCookie={}", cookie.as_str()));
            headers.insert(COOKIE, secret_header(&value)?);
        }
        client.http = build(headers)?;
        client.get("/version").await.map_err(&untrusted)?;
        Ok(client)
    }

    async fn ticket(&self, username: &str, password: &str) -> Result<Zeroizing<String>> {
        let realm = if username.contains('@') { "" } else { "@pam" };
        let body = Zeroizing::new(format!(
            "username={}&password={}",
            encode(&format!("{username}{realm}")).as_str(),
            encode(password).as_str()
        ));
        let request = self
            .http
            .post(format!("{}/access/ticket", self.base))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body.as_bytes().to_vec());
        let data = answer(request).await?;
        let ticket = data["ticket"].as_str().ok_or(ProxmoxError::LoginRefused)?;
        if ticket.starts_with("PVE:!tfa!") || !data["NeedTFA"].is_null() {
            return Err(ProxmoxError::SecondFactor);
        }
        Ok(Zeroizing::new(ticket.to_owned()))
    }

    /// The `data` of a `GET` request; `path` starts with `/`.
    pub(crate) async fn get(&self, path: &str) -> Result<Value> {
        answer(self.http.get(format!("{}{path}", self.base))).await
    }
}

async fn answer(request: reqwest::RequestBuilder) -> Result<Value> {
    let lost = |err: reqwest::Error| ProxmoxError::Unreachable(reason(&err));
    let mut answer = request.send().await.map_err(lost)?;
    let status = answer.status().as_u16();
    match status {
        200 => {}
        401 => return Err(ProxmoxError::LoginRefused),
        403 => return Err(ProxmoxError::Denied),
        _ => return Err(ProxmoxError::NotProxmox(status)),
    }
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = answer.chunk().await.map_err(lost)? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BODY_BYTES {
            return Err(ProxmoxError::NotProxmox(status));
        }
    }
    let mut json: Value =
        serde_json::from_slice(&body).map_err(|_| ProxmoxError::NotProxmox(status))?;
    match json.get_mut("data") {
        Some(data) => Ok(data.take()),
        None => Err(ProxmoxError::NotProxmox(status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses() {
        let ok = |text: &str| split_address(text).unwrap();
        assert_eq!(ok(" 192.0.2.5 "), ("192.0.2.5".into(), 8006));
        assert_eq!(
            ok("https://PVE1.example/#v1"),
            ("pve1.example".into(), 8006)
        );
        assert_eq!(ok("https://192.0.2.5:443/"), ("192.0.2.5".into(), 443));
        assert_eq!(ok("2001:db8::5"), ("2001:db8::5".into(), 8006));
        assert_eq!(ok("[2001:db8::5]:8443"), ("2001:db8::5".into(), 8443));
        for bad in ["", "a b", "pve1:0", "pve1:99999"] {
            assert_eq!(split_address(bad), Err(ProxmoxError::BadAddress), "{bad}");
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
