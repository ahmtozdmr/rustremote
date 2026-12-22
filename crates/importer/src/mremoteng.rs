//! Parser for mRemoteNG `confCons.xml` connection exports.

use std::fmt;

use roxmltree::{Document, Node as XmlNode};
use rustremote_core::inherit::Inheritable;
use rustremote_core::protocol::{Protocol, RdpResolution};
use rustremote_core::settings::{CredentialRef, Settings};
use rustremote_core::{Connection, ConnectionTree, NodeId, NodeKind};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::ImportError;
use crate::legacy_crypto::{decrypt_string, CipherScheme, DEFAULT_PASSWORD};

/// Decrypted credential extracted from an imported mRemoteNG node.
pub struct ImportedCredential {
    /// Reference stored in the corresponding node's [`Settings::credential`].
    pub credential: CredentialRef,
    /// Node that owns this credential reference.
    pub node: NodeId,
    /// Plaintext secret held in zeroizing memory until saved to the vault.
    pub secret: Zeroizing<String>,
}

impl fmt::Debug for ImportedCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportedCredential")
            .field("credential", &self.credential)
            .field("node", &self.node)
            .field("secret", &"***")
            .finish()
    }
}

/// Output of importing an mRemoteNG `confCons.xml` file.
#[derive(Debug)]
pub struct ImportResult {
    /// Reconstructed RustRemote connection tree.
    pub tree: ConnectionTree,
    /// Decrypted credentials to persist in `rustremote-storage`.
    pub credentials: Vec<ImportedCredential>,
    /// Non-fatal warnings (skipped unsupported nodes, undecryptable passwords, etc.).
    pub warnings: Vec<String>,
}

/// Parse and decrypt an mRemoteNG `confCons.xml` string.
///
/// Pass `None` for `password` to use mRemoteNG's default password (`"mR3m"`).
pub fn import_confcons(xml: &str, password: Option<&str>) -> Result<ImportResult, ImportError> {
    let pass = password.unwrap_or(DEFAULT_PASSWORD);
    let doc = Document::parse(xml).map_err(|err| ImportError::Xml(err.to_string()))?;
    let root = doc.root_element();

    if root.tag_name().name() != "Connections" {
        return Err(ImportError::NotConfCons);
    }

    let scheme = detect_cipher_scheme(&root)?;
    verify_protected_attr(&root, &scheme, pass)?;

    let mut result = ImportResult {
        tree: ConnectionTree::new(),
        credentials: Vec::new(),
        warnings: Vec::new(),
    };

    if attr_bool(&root, "FullFileEncryption") {
        let encrypted_body = root.text().unwrap_or("").trim();
        let inner = decrypt_string(&scheme, pass, encrypted_body)
            .map_err(|_| ImportError::WrongPassword)?;
        let wrapped = format!("<Root>{}</Root>", inner.as_str());
        let inner_doc =
            Document::parse(&wrapped).map_err(|err| ImportError::Xml(err.to_string()))?;
        walk_children(&inner_doc.root_element(), None, &scheme, pass, &mut result)?;
    } else {
        walk_children(&root, None, &scheme, pass, &mut result)?;
    }

    Ok(result)
}

fn detect_cipher_scheme(root: &XmlNode<'_, '_>) -> Result<CipherScheme, ImportError> {
    if let Some(engine) = root.attribute("EncryptionEngine") {
        if !engine.eq_ignore_ascii_case("AES") {
            return Err(ImportError::UnsupportedCipher(format!("engine={engine}")));
        }
    }

    match root.attribute("BlockCipherMode") {
        None => Ok(CipherScheme::LegacyCbc),
        Some(mode) if mode.eq_ignore_ascii_case("GCM") => {
            let iterations = root
                .attribute("KdfIterations")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1000);
            Ok(CipherScheme::Gcm {
                kdf_iterations: iterations,
            })
        }
        Some(mode) => Err(ImportError::UnsupportedCipher(format!("mode={mode}"))),
    }
}

fn verify_protected_attr(
    root: &XmlNode<'_, '_>,
    scheme: &CipherScheme,
    password: &str,
) -> Result<(), ImportError> {
    let Some(protected) = root.attribute("Protected").filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let decrypted =
        decrypt_string(scheme, password, protected).map_err(|_| ImportError::WrongPassword)?;
    match decrypted.as_str() {
        "ThisIsNotProtected" | "ThisIsProtected" => Ok(()),
        _ => Err(ImportError::WrongPassword),
    }
}

fn walk_children(
    parent_xml: &XmlNode<'_, '_>,
    parent_id: Option<NodeId>,
    scheme: &CipherScheme,
    password: &str,
    result: &mut ImportResult,
) -> Result<(), ImportError> {
    for child in parent_xml.children().filter(|n| n.is_element()) {
        if child.tag_name().name() != "Node" {
            continue;
        }
        let name = child.attribute("Name").unwrap_or("Unnamed").to_string();
        match child.attribute("Type") {
            Some("Container") => {
                let (settings, pending_cred) =
                    map_settings(&child, &name, false, scheme, password, &mut result.warnings);
                let folder_id = result.tree.add_folder(parent_id, name)?;
                if let Some(NodeKind::Folder(folder)) =
                    result.tree.get_mut(folder_id).map(|n| &mut n.kind)
                {
                    folder.settings = settings;
                    folder.expanded = attr_bool(&child, "Expanded");
                }
                if let Some((credential, secret)) = pending_cred {
                    result.credentials.push(ImportedCredential {
                        credential,
                        node: folder_id,
                        secret,
                    });
                }
                walk_children(&child, Some(folder_id), scheme, password, result)?;
            }
            Some("Connection") => {
                let raw_protocol = child.attribute("Protocol");
                if let Some(proto_str) = raw_protocol {
                    if !inherit(&child, "Protocol") && map_protocol(proto_str).is_none() {
                        result.warnings.push(format!(
                            "skipped '{name}': unsupported protocol {proto_str}"
                        ));
                        continue;
                    }
                }

                if !inherit(&child, "Protocol")
                    && raw_protocol.and_then(map_protocol) == Some(Protocol::Telnet)
                {
                    result.warnings.push(format!(
                        "'{name}': Telnet is no longer supported, choose another protocol to connect"
                    ));
                }

                let (settings, pending_cred) =
                    map_settings(&child, &name, true, scheme, password, &mut result.warnings);

                let raw_host = child.attribute("Hostname").unwrap_or("").to_string();
                let port = if inherit(&child, "Port") {
                    None
                } else {
                    child.attribute("Port").and_then(|v| v.parse::<u16>().ok())
                };
                let host = match raw_protocol {
                    Some(p) if !inherit(&child, "Protocol") && p.eq_ignore_ascii_case("HTTP") => {
                        format_web_url("http", &raw_host, port, 80)
                    }
                    Some(p) if !inherit(&child, "Protocol") && p.eq_ignore_ascii_case("HTTPS") => {
                        format_web_url("https", &raw_host, port, 443)
                    }
                    _ => raw_host,
                };
                let description = child
                    .attribute("Descr")
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);

                let conn = Connection {
                    host,
                    port,
                    description,
                    settings,
                };
                let conn_id = result.tree.add_connection(parent_id, name, conn)?;
                if let Some((credential, secret)) = pending_cred {
                    result.credentials.push(ImportedCredential {
                        credential,
                        node: conn_id,
                        secret,
                    });
                }
            }
            other => {
                let label = other.unwrap_or("<missing>");
                result
                    .warnings
                    .push(format!("skipped '{name}': unknown node type {label}"));
            }
        }
    }
    Ok(())
}

fn map_settings(
    node: &XmlNode<'_, '_>,
    node_name: &str,
    _is_connection: bool,
    scheme: &CipherScheme,
    password: &str,
    warnings: &mut Vec<String>,
) -> (Settings, Option<(CredentialRef, Zeroizing<String>)>) {
    let mut settings = Settings::default();
    let mut pending_cred = None;

    if !inherit(node, "Protocol") {
        if let Some(proto_str) = node.attribute("Protocol") {
            if let Some(proto) = map_protocol(proto_str) {
                settings.protocol = Inheritable::Value(proto);
            }
        }
    }

    if !inherit(node, "Username") {
        if let Some(user) = node.attribute("Username").map(str::trim) {
            let value = (!user.is_empty()).then(|| user.to_string());
            settings.username = Inheritable::Value(value);
        }
    }

    if !inherit(node, "Domain") {
        if let Some(domain) = node.attribute("Domain").map(str::trim) {
            let value = (!domain.is_empty()).then(|| domain.to_string());
            settings.domain = Inheritable::Value(value);
        }
    }

    // mRemoteNG's "Use CredSSP" (NLA) switch.
    if !inherit(node, "UseCredSsp") {
        if let Some(flag) = node.attribute("UseCredSsp") {
            settings.rdp_no_nla = Inheritable::Value(flag.eq_ignore_ascii_case("false"));
        }
    }

    if !inherit(node, "Panel") {
        if let Some(panel) = node.attribute("Panel").map(str::trim) {
            let value = (!panel.is_empty()).then(|| panel.to_string());
            settings.panel = Inheritable::Value(value);
        }
    }

    if !inherit(node, "Password") {
        if let Some(encoded_pw) = node.attribute("Password").filter(|s| !s.is_empty()) {
            match decrypt_string(scheme, password, encoded_pw) {
                Ok(secret) if !secret.is_empty() => {
                    let cref = CredentialRef(format!("import-{}", Uuid::new_v4()));
                    settings.credential = Inheritable::Value(Some(cref.clone()));
                    pending_cred = Some((cref, secret));
                }
                Ok(_) => {}
                Err(_) => {
                    warnings.push(format!("could not decrypt password for '{node_name}'"));
                }
            }
        }
    }

    if !inherit(node, "Resolution") {
        if let Some(res_str) = node.attribute("Resolution") {
            if let Some(res) = map_resolution(res_str) {
                settings.rdp_resolution = Inheritable::Value(res);
            }
        }
    }

    if !inherit(node, "VNCViewOnly") {
        if let Some(raw) = node.attribute("VNCViewOnly") {
            settings.vnc_view_only = Inheritable::Value(raw.eq_ignore_ascii_case("true"));
        }
    }

    (settings, pending_cred)
}

fn map_protocol(raw: &str) -> Option<Protocol> {
    if raw.eq_ignore_ascii_case("SSH1") || raw.eq_ignore_ascii_case("SSH2") {
        Some(Protocol::Ssh)
    } else if raw.eq_ignore_ascii_case("Telnet") {
        Some(Protocol::Telnet)
    } else if raw.eq_ignore_ascii_case("RDP") {
        Some(Protocol::Rdp)
    } else if raw.eq_ignore_ascii_case("VNC") {
        Some(Protocol::Vnc)
    } else if raw.eq_ignore_ascii_case("HTTP") || raw.eq_ignore_ascii_case("HTTPS") {
        Some(Protocol::Web)
    } else {
        None
    }
}

fn map_resolution(raw: &str) -> Option<RdpResolution> {
    if raw.eq_ignore_ascii_case("FitToWindow") || raw.eq_ignore_ascii_case("SmartSize") {
        Some(RdpResolution::FitToWindow)
    } else if raw.eq_ignore_ascii_case("Fullscreen") {
        Some(RdpResolution::Fullscreen)
    } else if let Some((w, h)) = raw.split_once('x') {
        let width = w.parse::<u16>().ok()?;
        let height = h.parse::<u16>().ok()?;
        Some(RdpResolution::Fixed { width, height })
    } else {
        None
    }
}

fn format_web_url(scheme: &str, host: &str, port: Option<u16>, default_port: u16) -> String {
    match port {
        Some(p) if p != default_port => format!("{scheme}://{host}:{p}"),
        _ => format!("{scheme}://{host}"),
    }
}

fn attr_bool(node: &XmlNode<'_, '_>, name: &str) -> bool {
    node.attribute(name)
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn inherit(node: &XmlNode<'_, '_>, field: &str) -> bool {
    attr_bool(node, &format!("Inherit{field}"))
}

#[cfg(test)]
mod tests {
    use super::import_confcons;
    use crate::error::ImportError;
    use crate::legacy_crypto::{encrypt_string, CipherScheme, DEFAULT_PASSWORD};
    use rustremote_core::protocol::{Protocol, RdpResolution};
    use rustremote_core::NodeKind;

    fn gcm_scheme() -> CipherScheme {
        CipherScheme::Gcm {
            kdf_iterations: 1000,
        }
    }

    fn wrap_gcm(protected: &str, full_file: bool, body: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<mrng:Connections xmlns:mrng="http://mremoteng.org" Name="Connections"
  EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="1000"
  FullFileEncryption="{full_file}" Protected="{protected}" ConfVersion="2.6">{body}</mrng:Connections>"#
        )
    }

    #[test]
    fn imports_gcm_tree_with_inheritance_and_credentials() {
        let scheme = gcm_scheme();
        let protected = encrypt_string(&scheme, DEFAULT_PASSWORD, "ThisIsNotProtected");
        let conn_pw = encrypt_string(&scheme, DEFAULT_PASSWORD, "ssh-pass-42");

        let body = format!(
            r#"
            <Node Name="Prod" Type="Container" Expanded="true" Username="admin" Panel="Network">
                <Node Name="app-01" Type="Connection" Protocol="SSH2" Hostname="10.0.0.5"
                      Port="2222" InheritUsername="true" Panel="General" InheritPanel="true" Password="{conn_pw}" Descr="App" />
            </Node>"#
        );
        let xml = wrap_gcm(&protected, false, &body);
        let imported = import_confcons(&xml, None).expect("import gcm");
        assert!(imported.warnings.is_empty());
        assert_eq!(imported.credentials.len(), 1);

        let cred = &imported.credentials[0];
        assert_eq!(cred.secret.as_str(), "ssh-pass-42");

        let resolved = imported.tree.resolve_settings(cred.node).expect("resolve");
        assert_eq!(resolved.protocol, Protocol::Ssh);
        assert_eq!(resolved.username.as_deref(), Some("admin"));
        assert_eq!(resolved.panel.as_deref(), Some("Network"));
        assert_eq!(resolved.credential.as_ref(), Some(&cred.credential));

        if let Some(NodeKind::Connection(conn)) = imported.tree.get(cred.node).map(|n| &n.kind) {
            assert_eq!(conn.host, "10.0.0.5");
            assert_eq!(conn.port, Some(2222));
            assert_eq!(conn.description.as_deref(), Some("App"));
        } else {
            panic!("expected connection node");
        }
    }

    #[test]
    fn imports_legacy_cbc_rdp_connection() {
        let protected = encrypt_string(
            &CipherScheme::LegacyCbc,
            DEFAULT_PASSWORD,
            "ThisIsNotProtected",
        );
        let xml = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<Connections Name="Connections" Protected="{protected}" ConfVersion="2.5">
    <Node Name="win-01" Type="Connection" Protocol="RDP" Hostname="win.local"
          Domain=" CORP " Username=" admin " UseCredSsp="False" Panel=" Servers " Resolution="1280x720" />
</Connections>"#
        );

        let imported = import_confcons(&xml, None).expect("import cbc");
        let root_id = imported.tree.roots()[0];
        let resolved = imported.tree.resolve_settings(root_id).expect("resolve");
        assert_eq!(resolved.protocol, Protocol::Rdp);
        assert_eq!(resolved.domain.as_deref(), Some("CORP"));
        assert_eq!(resolved.username.as_deref(), Some("admin"));
        assert!(resolved.rdp_no_nla);
        assert_eq!(resolved.panel.as_deref(), Some("Servers"));
        assert_eq!(
            resolved.rdp_resolution,
            RdpResolution::Fixed {
                width: 1280,
                height: 720
            }
        );
    }

    #[test]
    fn custom_password_required_when_protected() {
        let scheme = gcm_scheme();
        let protected = encrypt_string(&scheme, "secret123", "ThisIsProtected");
        let xml = wrap_gcm(&protected, false, "");

        assert!(matches!(
            import_confcons(&xml, None),
            Err(ImportError::WrongPassword)
        ));
        let ok = import_confcons(&xml, Some("secret123")).expect("unlock with custom pw");
        assert!(ok.tree.is_empty());
    }

    #[test]
    fn imports_full_file_encrypted_confcons() {
        let scheme = gcm_scheme();
        let protected = encrypt_string(&scheme, DEFAULT_PASSWORD, "ThisIsNotProtected");
        let inner =
            r#"<Node Name="fw-01" Type="Connection" Protocol="SSH2" Hostname="192.168.1.1" />"#;
        let encrypted_body = encrypt_string(&scheme, DEFAULT_PASSWORD, inner);
        let xml = wrap_gcm(&protected, true, &encrypted_body);

        let imported = import_confcons(&xml, None).expect("import full file");
        assert_eq!(imported.tree.len(), 1);
        let id = imported.tree.roots()[0];
        assert_eq!(imported.tree.get(id).expect("node").name, "fw-01");
    }

    #[test]
    fn telnet_hosts_are_kept_with_a_warning() {
        let body = r#"<Node Name="old-switch" Type="Connection" Protocol="Telnet" Hostname="192.0.2.1" Port="23" />"#;
        let imported = import_confcons(&wrap_gcm("", false, body), None).expect("import");
        assert_eq!(imported.tree.len(), 1);
        assert_eq!(imported.warnings.len(), 1);
        assert!(imported.warnings[0].contains("old-switch"));
        let id = imported.tree.roots()[0];
        assert_eq!(
            imported
                .tree
                .resolve_settings(id)
                .expect("resolve")
                .protocol,
            Protocol::Telnet
        );
    }

    #[test]
    fn skips_unsupported_protocol_and_formats_https_url() {
        let body = r#"
            <Node Name="legacy-ica" Type="Connection" Protocol="ICA" Hostname="ica.local" />
            <Node Name="panel" Type="Connection" Protocol="HTTPS" Hostname="pve.local" Port="8006" />
        "#;
        let xml = wrap_gcm("", false, body);
        let imported = import_confcons(&xml, None).expect("import");

        assert_eq!(imported.warnings.len(), 1);
        assert!(imported.warnings[0].contains("ICA"));
        assert_eq!(imported.tree.len(), 1);

        let web_id = imported.tree.roots()[0];
        let resolved = imported.tree.resolve_settings(web_id).expect("resolve");
        assert_eq!(resolved.protocol, Protocol::Web);
        if let Some(NodeKind::Connection(conn)) = imported.tree.get(web_id).map(|n| &n.kind) {
            assert_eq!(conn.host, "https://pve.local:8006");
        } else {
            panic!("expected connection");
        }
    }

    #[test]
    fn rejects_invalid_root_and_unsupported_cipher() {
        assert!(matches!(
            import_confcons("<Other />", None),
            Err(ImportError::NotConfCons)
        ));

        let ccm_xml = r#"<Connections BlockCipherMode="CCM" />"#;
        assert!(matches!(
            import_confcons(ccm_xml, None),
            Err(ImportError::UnsupportedCipher(_))
        ));
    }

    #[test]
    fn undecryptable_password_emits_warning_without_failing_import() {
        let body = r#"<Node Name="srv" Type="Connection" Protocol="SSH2" Hostname="srv.local" Password="not-valid-ciphertext" />"#;
        let xml = wrap_gcm("", false, body);

        let imported = import_confcons(&xml, None).expect("import succeeds");
        assert_eq!(imported.tree.len(), 1);
        assert!(imported.credentials.is_empty());
        assert_eq!(imported.warnings.len(), 1);
        assert!(imported.warnings[0].contains("srv"));
    }
}
