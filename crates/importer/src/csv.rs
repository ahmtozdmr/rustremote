//! CSV connection import.
//!
//! Expected header (order free, case-insensitive, `,` or `;` separated):
//! `name,folder,protocol,host,port,username,password,icon,auto_sftp,ignore_ssl,description,tags`
//!
//! A row with a `port` and no `protocol` (or `raw`) goes by its port, see [`crate::by_port`].
//! `tags` holds any number of tags separated by `,`, `;` or `|`.
//! `host` of a `serial` row is the port's name and `port` its speed (`COM3`, `115200`).
//! `folder` is a `/`-separated path (e.g. `Production/Network/Firewall`) that creates
//! the folder hierarchy. Passwords are returned as [`ImportedCredential`]s in
//! zeroizing memory and never appear in warnings.

use std::collections::HashMap;

use rustremote_core::icons::{default_icon_for, normalize_icon};
use rustremote_core::inherit::Inheritable;
use rustremote_core::protocol::Protocol;
use rustremote_core::serial::{SerialLine, MAX_BAUD};
use rustremote_core::settings::{CredentialRef, Settings};
use rustremote_core::tags::split_tags;
use rustremote_core::{Connection, ConnectionTree, NodeId, NodeKind};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::by_port::{ByPort, PortChoices};
use crate::error::ImportError;
use crate::mremoteng::{ImportResult, ImportedCredential};
use crate::warning::ImportWarning;

/// Column order of the sample template.
pub const CSV_COLUMNS: &[&str] = &[
    "name",
    "folder",
    "protocol",
    "host",
    "port",
    "username",
    "password",
    "icon",
    "auto_sftp",
    "ignore_ssl",
    "description",
    "tags",
];

/// Sample CSV offered to users as a starting template.
pub const CSV_TEMPLATE: &str = "\
name,folder,protocol,host,port,username,password,icon,auto_sftp,ignore_ssl,description,tags
Web-01,Production/Web,ssh,192.0.2.21,22,root,,linux,true,,Web server,web|linux
Firewall-01,Production/Network,web,https://192.0.2.1:8443,,admin,,firewall,,true,Firewall management page,firewall
Switch-01,Production/Network,ssh,192.0.2.2,22,admin,,switch,false,,Core switch,
DC-01,Production/Windows,rdp,192.0.2.10,3389,Administrator,,windows,,,Domain controller,windows
App-01,Staging/Web,ssh,198.51.100.21,22,deploy,,linux,true,,Test application server,web|test
NAS-01,,ssh,198.51.100.50,22,admin,,nas,true,,Connection in the root folder,
";

/// Parse a CSV export into a connection tree.
///
/// `choices`: protocols for rows whose port says nothing and that name none.
pub fn import_csv(text: &str, choices: &PortChoices) -> Result<ImportResult, ImportError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let delimiter = detect_delimiter(text);
    let records = parse_records(text, delimiter)?;
    let mut rows = records.into_iter();
    let Some((_, header)) = rows.next() else {
        return Err(ImportError::Csv("file is empty".into()));
    };
    let columns: HashMap<String, usize> = header
        .iter()
        .enumerate()
        .map(|(idx, name)| (name.trim().to_ascii_lowercase(), idx))
        .collect();
    for required in ["name", "host"] {
        if !columns.contains_key(required) {
            return Err(ImportError::Csv(format!(
                "missing required column `{required}`"
            )));
        }
    }

    let mut tree = ConnectionTree::new();
    let mut folders: HashMap<String, NodeId> = HashMap::new();
    let mut credentials = Vec::new();
    let mut warnings = Vec::new();
    let mut by_port = ByPort::new(choices);

    for (line, record) in rows {
        if record.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let get = |col: &str| -> &str {
            let cell = columns.get(col).and_then(|&i| record.get(i));
            let cell = cell.map(|s| s.trim()).unwrap_or("");
            if col == "password" {
                cell
            } else {
                without_guard(cell).trim()
            }
        };

        let host = get("host");
        if host.is_empty() {
            warnings.push(ImportWarning::at(line, "no_host"));
            continue;
        }
        let raw = get("protocol").eq_ignore_ascii_case("raw");
        let unnamed = raw || get("protocol").is_empty();
        let is_url = ["http://", "https://"]
            .iter()
            .any(|scheme| host.to_ascii_lowercase().starts_with(scheme));
        let mut protocol = match parse_protocol(get("protocol")) {
            _ if unnamed && is_url => Protocol::Web,
            _ if unnamed => Protocol::Ssh,
            Some(p) => p,
            None => {
                warnings.push(ImportWarning::at(line, "unknown_protocol").value(get("protocol")));
                continue;
            }
        };
        let name = match get("name") {
            "" => host.to_owned(),
            n => n.to_owned(),
        };
        if protocol == Protocol::Telnet {
            warnings.push(ImportWarning::at(line, "telnet").name(&name));
        }
        let serial = protocol == Protocol::Serial;
        let mut baud = None;
        let port = match get("port") {
            "" => None,
            raw if serial => {
                baud = raw.parse().ok().filter(|b| (1..=MAX_BAUD).contains(b));
                if baud.is_none() {
                    warnings.push(ImportWarning::at(line, "bad_speed").value(raw));
                }
                None
            }
            raw => match raw.parse::<u16>() {
                Ok(p) if p > 0 => Some(p),
                _ => {
                    warnings.push(ImportWarning::at(line, "bad_port").value(raw));
                    None
                }
            },
        };

        let mut host = host.to_owned();
        if unnamed && !is_url && (raw || port.is_some()) {
            let target = by_port.decide(port, &name);
            protocol = target.protocol();
            host = target.host(&host, port);
        }

        let mut settings = Settings {
            protocol: Inheritable::Value(protocol),
            ..Settings::default()
        };
        if let Some(baud) = baud {
            settings.serial_line = Inheritable::Value(SerialLine {
                baud,
                ..SerialLine::default()
            });
        }
        let username = get("username");
        if !username.is_empty() {
            settings.username = Inheritable::Value(Some(username.to_owned()));
        }
        if let Some(v) = parse_flag(get("auto_sftp"), "auto_sftp", line, &mut warnings) {
            settings.auto_open_sftp = Inheritable::Value(v);
        }
        if let Some(v) = parse_flag(get("ignore_ssl"), "ignore_ssl", line, &mut warnings) {
            settings.web_ignore_cert_errors = Inheritable::Value(v);
        }

        let raw_icon = get("icon");
        let icon = match normalize_icon(raw_icon) {
            Some(icon) => icon,
            None => {
                if !raw_icon.is_empty() {
                    warnings.push(ImportWarning::at(line, "unknown_icon").value(raw_icon));
                }
                default_icon_for(protocol).to_owned()
            }
        };

        let password = get("password");
        let credential =
            (!password.is_empty()).then(|| CredentialRef(format!("csv-import-{}", Uuid::new_v4())));
        if let Some(cref) = &credential {
            settings.credential = Inheritable::Value(Some(cref.clone()));
            if protocol == Protocol::Web && !username.is_empty() {
                settings.web_auto_login = Inheritable::Value(true);
            }
        }

        let parent = ensure_folder(&mut tree, &mut folders, get("folder"))?;
        let description = Some(get("description").to_owned()).filter(|d| !d.is_empty());
        let id = tree.add_connection(
            parent,
            name,
            Connection {
                host,
                port,
                description,
                settings,
            },
        )?;
        if let Some(node) = tree.get_mut(id) {
            node.icon = Some(icon);
            node.tags = split_tags(get("tags"));
        }
        if let Some(cref) = credential {
            credentials.push(ImportedCredential {
                credential: cref,
                node: id,
                secret: Zeroizing::new(password.to_owned()),
            });
        }
    }

    let mut result = ImportResult {
        tree,
        credentials,
        warnings,
        by_port: by_port.finish(),
    };
    result.name_broken_ips();
    Ok(result)
}

/// Export every connection of `tree` in the import format (header + one row
/// per connection, tree order, `,` separated, UTF-8 BOM for Excel).
///
/// Values are the effective (inherited) ones so each row stands alone.
/// `secret` is consulted only when `include_passwords` is true.
pub fn export_csv(
    tree: &ConnectionTree,
    include_passwords: bool,
    secret: &dyn Fn(&CredentialRef) -> Option<Zeroizing<String>>,
) -> Result<Zeroizing<String>, ImportError> {
    let mut out = Zeroizing::new(String::from("\u{feff}"));
    out.push_str(&CSV_COLUMNS.join(","));
    out.push_str("\r\n");
    let mut stack: Vec<(NodeId, String)> = tree
        .roots()
        .iter()
        .rev()
        .map(|id| (*id, String::new()))
        .collect();
    while let Some((id, path)) = stack.pop() {
        let Some(node) = tree.get(id) else {
            continue;
        };
        match &node.kind {
            NodeKind::Folder(folder) => {
                let sub = if path.is_empty() {
                    node.name.replace('/', "-")
                } else {
                    format!("{path}/{}", node.name.replace('/', "-"))
                };
                for child in folder.children.iter().rev() {
                    stack.push((*child, sub.clone()));
                }
            }
            NodeKind::Connection(conn) => {
                let resolved = tree.resolve_settings(id)?;
                let password = match (&resolved.credential, include_passwords) {
                    (Some(cref), true) => secret(cref),
                    _ => None,
                };
                let port = match resolved.protocol {
                    Protocol::Serial => Some(resolved.serial_line.baud),
                    _ => conn.port.map(u32::from),
                };
                let port = port.map(|p| p.to_string()).unwrap_or_default();
                let tags = tree.effective_tags(id)?.join(", ");
                let fields: [&str; 12] = [
                    &node.name,
                    &path,
                    protocol_name(resolved.protocol),
                    &conn.host,
                    &port,
                    resolved.username.as_deref().unwrap_or(""),
                    password.as_deref().map(String::as_str).unwrap_or(""),
                    node.icon.as_deref().unwrap_or(""),
                    if resolved.auto_open_sftp {
                        "true"
                    } else {
                        "false"
                    },
                    if resolved.web_ignore_cert_errors {
                        "true"
                    } else {
                        "false"
                    },
                    conn.description.as_deref().unwrap_or(""),
                    &tags,
                ];
                for (column, field) in CSV_COLUMNS.iter().zip(fields) {
                    if *column != "name" {
                        out.push(',');
                    }
                    // A password stays as it is for other programs that read the
                    // file; it is the person's own text.
                    if *column != "password" && needs_guard(field) {
                        push_field(&mut out, &format!("'{field}"));
                    } else {
                        push_field(&mut out, field);
                    }
                }
                out.push_str("\r\n");
            }
        }
    }
    Ok(out)
}

/// Whether Excel would take the text for a formula. Names of machines come from
/// other systems. Text that looks guarded already is guarded again, so that the
/// import gives back exactly what was exported.
fn needs_guard(value: &str) -> bool {
    value
        .trim_start_matches('\'')
        .starts_with(['=', '+', '-', '@', '\t', '\r'])
}

/// Undo the guard of an exported cell.
fn without_guard(value: &str) -> &str {
    match value.strip_prefix('\'') {
        Some(rest) if needs_guard(rest) => rest,
        _ => value,
    }
}

fn push_field(out: &mut String, value: &str) {
    let needs_quotes = value.contains([',', ';', '"', '\n', '\r'])
        || value.starts_with(' ')
        || value.ends_with(' ');
    if needs_quotes {
        out.push('"');
        out.push_str(&value.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(value);
    }
}

fn protocol_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Ssh => "ssh",
        Protocol::Sftp => "sftp",
        Protocol::Telnet => "telnet",
        Protocol::Rdp => "rdp",
        Protocol::Vnc => "vnc",
        Protocol::Web => "web",
        Protocol::Serial => "serial",
    }
}

/// Folders inside each other that a file may ask for.
const MAX_DEPTH: usize = 64;

/// The folder `path` names; what lies deeper than [`MAX_DEPTH`] is left out.
fn ensure_folder(
    tree: &mut ConnectionTree,
    cache: &mut HashMap<String, NodeId>,
    path: &str,
) -> Result<Option<NodeId>, ImportError> {
    let mut parent = None;
    let mut key = String::new();
    let segments = path.split('/').map(str::trim).filter(|s| !s.is_empty());
    for segment in segments.take(MAX_DEPTH) {
        key.push('/');
        key.push_str(segment);
        parent = Some(match cache.get(&key) {
            Some(&id) => id,
            None => {
                let id = tree.add_folder(parent, segment)?;
                cache.insert(key.clone(), id);
                id
            }
        });
    }
    Ok(parent)
}

fn parse_protocol(raw: &str) -> Option<Protocol> {
    Some(match raw.to_ascii_lowercase().as_str() {
        "ssh" | "ssh2" => Protocol::Ssh,
        "sftp" => Protocol::Sftp,
        "telnet" => Protocol::Telnet,
        "rdp" => Protocol::Rdp,
        "vnc" => Protocol::Vnc,
        "web" | "http" | "https" => Protocol::Web,
        "serial" | "seri" | "com" | "console" => Protocol::Serial,
        _ => return None,
    })
}

fn parse_flag(
    raw: &str,
    column: &str,
    line: usize,
    warnings: &mut Vec<ImportWarning>,
) -> Option<bool> {
    match raw.to_lowercase().as_str() {
        "" => None,
        "1" | "true" | "yes" | "y" | "evet" | "e" | "x" => Some(true),
        "0" | "false" | "no" | "n" | "hayır" | "hayir" | "h" => Some(false),
        other => {
            warnings.push(
                ImportWarning::at(line, "bad_flag")
                    .name(column)
                    .value(other),
            );
            None
        }
    }
}

/// Text of a CSV file. Excel on Turkish Windows often saves CSV as
/// Windows-1254, which is assumed when the bytes are not UTF-8.
pub fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| cp1254(b)).collect(),
    }
}

/// Windows-1254 (Turkish) byte to char for the bytes that differ from Latin-1.
fn cp1254(b: u8) -> char {
    match b {
        0xD0 => 'Ğ',
        0xDD => 'İ',
        0xDE => 'Ş',
        0xF0 => 'ğ',
        0xFD => 'ı',
        0xFE => 'ş',
        _ => char::from(b),
    }
}

fn detect_delimiter(text: &str) -> char {
    let header = text.lines().next().unwrap_or("");
    if header.matches(';').count() > header.matches(',').count() {
        ';'
    } else {
        ','
    }
}

/// Minimal RFC 4180 reader: quoted fields, `""` escapes, CRLF/LF, newlines in quotes.
/// Returns `(1-based starting line, fields)` per record.
pub(crate) fn parse_records(
    text: &str,
    delimiter: char,
) -> Result<Vec<(usize, Vec<String>)>, ImportError> {
    let mut records = Vec::new();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut line = 1usize;
    let mut record_line = 1usize;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => in_quotes = false,
                '\n' => {
                    line += 1;
                    field.push('\n');
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.trim().is_empty() => {
                field.clear();
                in_quotes = true;
            }
            '\r' => {}
            '\n' => {
                fields.push(std::mem::take(&mut field));
                records.push((record_line, std::mem::take(&mut fields)));
                line += 1;
                record_line = line;
            }
            c if c == delimiter => fields.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    if in_quotes {
        return Err(ImportError::Csv(format!(
            "unterminated quoted field starting on line {record_line}"
        )));
    }
    if !field.is_empty() || !fields.is_empty() {
        fields.push(field);
        records.push((record_line, fields));
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::by_port::PortTarget;

    fn names_under(tree: &ConnectionTree, parent: Option<NodeId>) -> Vec<String> {
        tree.children(parent)
            .unwrap()
            .iter()
            .map(|id| tree.get(*id).unwrap().name.clone())
            .collect()
    }

    #[test]
    fn a_name_never_becomes_a_formula_and_comes_back_as_it_was() {
        let names = [
            "=cmd|'/c calc'!A1",
            "+90 312",
            "-old",
            "@home",
            "'=x",
            "'quoted'",
        ];
        let mut tree = ConnectionTree::new();
        for name in names {
            let conn = Connection {
                host: "192.0.2.1".into(),
                ..Connection::default()
            };
            tree.add_connection(None, name, conn).unwrap();
        }
        let text = export_csv(&tree, false, &|_| None).unwrap();
        for line in text.lines().skip(1) {
            let first = line.trim_start_matches('"').chars().next().unwrap();
            assert_eq!(first, '\'', "{line}");
        }
        let back = import_csv(&text, &PortChoices::default()).unwrap().tree;
        let mut found: Vec<_> = back.nodes().map(|n| n.name.as_str()).collect();
        let mut wanted = names.to_vec();
        found.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(found, wanted);
    }

    #[test]
    fn template_parses_cleanly() {
        let result = import_csv(CSV_TEMPLATE, &PortChoices::new()).unwrap();
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        let conns = result.tree.nodes().filter(|n| !n.is_folder()).count();
        assert_eq!(conns, 6);
        assert_eq!(
            names_under(&result.tree, None),
            vec!["Production", "Staging", "NAS-01"]
        );
        assert!(result.credentials.is_empty());
    }

    #[test]
    fn telnet_rows_are_kept_with_a_warning() {
        let result = import_csv(
            "name;protocol;host\nold;telnet;192.0.2.1\n",
            &PortChoices::new(),
        )
        .unwrap();
        assert_eq!(result.tree.nodes().count(), 1);
        assert_eq!(result.warnings.len(), 1);
        assert_eq!(
            result.warnings[0],
            ImportWarning::at(2, "telnet").name("old")
        );
    }

    #[test]
    fn folders_end_at_the_depth_limit() {
        let deep = vec!["f"; 5000].join("/");
        let csv = format!("name;host;folder\nsrv;10.0.0.1;{deep}\n");
        let result = import_csv(&csv, &PortChoices::new()).unwrap();
        let folders = result.tree.nodes().filter(|n| n.is_folder()).count();
        assert_eq!(folders, MAX_DEPTH);
        assert!(result.tree.nodes().any(|n| n.name == "srv"));
    }

    #[test]
    fn a_serial_row_has_a_port_name_and_a_speed() {
        let csv = "name;protocol;host;port\ncore;serial;COM3;115200\nfast;com;COM4;x\n";
        let result = import_csv(csv, &PortChoices::new()).unwrap();
        assert_eq!(result.warnings.len(), 1);
        let core = result.tree.nodes().find(|n| n.name == "core").unwrap();
        let resolved = result.tree.resolve_settings(core.id).unwrap();
        assert_eq!(resolved.protocol, Protocol::Serial);
        assert_eq!(resolved.serial_line.baud, 115_200);
        let text = export_csv(&result.tree, false, &|_| None).unwrap();
        assert!(text.contains("core,,serial,COM3,115200,"));
        assert!(text.contains("fast,,serial,COM4,9600,"));
    }

    #[test]
    fn builds_hierarchy_credentials_and_warnings() {
        let csv = "\u{feff}Name;Folder;Protocol;Host;Port;Username;Password;Icon;auto_sftp;ignore_ssl;Description\r\n\
                   fw1;Production/Network/Firewall;web;https://10.0.0.1;;admin;\"p;a\"\"ss\";fortigate;;evet;\"çok\nsatırlı\"\r\n\
                   sw1;Production/Network;ssh;10.0.0.2;99999;;;;yes;;\r\n\
                   bad;;gopher;10.0.0.3;;;;;;;\r\n\
                   nohost;;ssh;;;;;;;;\r\n\
                   srv;Production / Network / Firewall;;10.0.0.4;;;;bogus;;;\r\n";
        let result = import_csv(csv, &PortChoices::new()).unwrap();
        let tree = &result.tree;
        let folders = tree.nodes().filter(|n| n.is_folder()).count();
        assert_eq!(folders, 3);
        assert_eq!(tree.nodes().filter(|n| !n.is_folder()).count(), 3);

        assert_eq!(result.credentials.len(), 1);
        assert_eq!(result.credentials[0].secret.as_str(), "p;a\"ss");

        let fw = tree.nodes().find(|n| n.name == "fw1").unwrap();
        assert_eq!(fw.icon.as_deref(), Some("fortigate"));
        let NodeKind::Connection(conn) = &fw.kind else {
            panic!("connection expected")
        };
        assert_eq!(conn.description.as_deref(), Some("çok\nsatırlı"));
        assert_eq!(
            conn.settings.web_ignore_cert_errors,
            Inheritable::Value(true)
        );
        assert_eq!(conn.settings.web_auto_login, Inheritable::Value(true));

        let srv = tree.nodes().find(|n| n.name == "srv").unwrap();
        assert_eq!(srv.parent, fw.parent, "trimmed path reuses folder");
        assert_eq!(srv.icon.as_deref(), Some("ssh"));

        let w: Vec<_> = result.warnings.iter().map(|w| (w.line, w.code)).collect();
        assert_eq!(
            w,
            [
                (4, "bad_port"),
                (5, "unknown_protocol"),
                (6, "no_host"),
                (7, "unknown_icon")
            ]
        );
        let w = format!("{:?}", result.warnings);
        assert!(!w.contains("p;a"), "password must not leak");
    }

    #[test]
    fn missing_columns_and_bad_quotes_fail() {
        assert!(import_csv("name,folder\nx,y\n", &PortChoices::new()).is_err());
        assert!(import_csv("name,host\n\"x,y\n", &PortChoices::new()).is_err());
        assert!(import_csv("", &PortChoices::new()).is_err());
    }

    #[test]
    fn export_then_import_round_trips() {
        let src = "name,folder,protocol,host,port,username,password,icon,auto_sftp,ignore_ssl,description,tags\n\
                   fw,Production/Network/Firewall,web,https://10.0.0.1:8443,,admin,\"p,\"\"q\",fortigate,false,true,\"FW, ana\",\"Ankara; #fw\"\n\
                   srv,Production/Network,ssh,10.0.0.2,2222,root,,linux,true,false,\n\
                   dc, Staging ,rdp,10.0.0.3,,Administrator,,windows,false,false,çok satır\n";
        let first = import_csv(src, &PortChoices::new()).unwrap();
        let fw = first.tree.nodes().find(|n| n.name == "fw").unwrap();
        assert_eq!(fw.tags, ["Ankara", "fw"]);
        let secrets: std::collections::HashMap<String, String> = first
            .credentials
            .iter()
            .map(|c| (c.credential.0.clone(), c.secret.to_string()))
            .collect();
        let lookup = |c: &CredentialRef| secrets.get(&c.0).map(|s| Zeroizing::new(s.clone()));

        let without = export_csv(&first.tree, false, &lookup).unwrap();
        assert!(without.starts_with('\u{feff}'));
        assert!(
            !without.contains("\"p,"),
            "password must be omitted by default"
        );

        let with = export_csv(&first.tree, true, &lookup).unwrap();
        let second = import_csv(&with, &PortChoices::new()).unwrap();
        assert!(second.warnings.is_empty(), "{:?}", second.warnings);
        assert_eq!(second.credentials.len(), 1);
        assert_eq!(second.credentials[0].secret.as_str(), "p,\"q");

        let rows = |t: &ConnectionTree| {
            let mut v: Vec<_> = t
                .nodes()
                .filter(|n| !n.is_folder())
                .map(|n| {
                    let r = t.resolve_settings(n.id).unwrap();
                    let NodeKind::Connection(c) = &n.kind else {
                        unreachable!()
                    };
                    (
                        n.name.clone(),
                        c.host.clone(),
                        c.port,
                        r.protocol,
                        r.username,
                        n.icon.clone(),
                        r.auto_open_sftp,
                        r.web_ignore_cert_errors,
                        c.description.clone(),
                        t.effective_tags(n.id).unwrap(),
                        t.children(n.parent).unwrap().len(),
                    )
                })
                .collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        assert_eq!(rows(&first.tree), rows(&second.tree));
        let folders = |t: &ConnectionTree| t.nodes().filter(|n| n.is_folder()).count();
        assert_eq!(folders(&first.tree), folders(&second.tree));
    }

    #[test]
    fn a_mistyped_ip_is_named_and_kept() {
        let csv = "name,host\nweb,10.8.0.298\ndb,10.8.0.29\nsrv,srv.example\n";
        let result = import_csv(csv, &PortChoices::new()).unwrap();
        assert_eq!(result.tree.nodes().count(), 3);
        assert_eq!(
            result.warnings,
            [ImportWarning::new("bad_ip").name("web").value("10.8.0.298")]
        );
    }

    #[test]
    fn a_row_with_a_port_and_no_protocol_goes_by_its_port() {
        let csv = "name;protocol;host;port\n\
                   a;;10.0.0.1;22\n\
                   b;;10.0.0.2;3389\n\
                   c;RAW;10.0.0.3;8443\n\
                   d;;10.0.0.4;4001\n\
                   e;raw;10.0.0.5;\n\
                   f;;10.0.0.6;\n\
                   g;;https://10.0.0.7:8443;\n";
        let choices = PortChoices::from([(4001, PortTarget::Vnc)]);
        let result = import_csv(csv, &choices).unwrap();
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        let mut hosts: Vec<_> = (result.tree.nodes())
            .map(|n| {
                let NodeKind::Connection(c) = &n.kind else {
                    unreachable!()
                };
                let protocol = result.tree.resolve_settings(n.id).unwrap().protocol;
                let icon = n.icon.clone().unwrap();
                (n.name.as_str(), c.host.as_str(), c.port, protocol, icon)
            })
            .collect();
        hosts.sort_by_key(|h| h.0);
        let row = |name, host, port, protocol| {
            let icon = default_icon_for(protocol).to_owned();
            (name, host, port, protocol, icon)
        };
        assert_eq!(
            hosts,
            [
                row("a", "10.0.0.1", Some(22), Protocol::Ssh),
                row("b", "10.0.0.2", Some(3389), Protocol::Rdp),
                row("c", "https://10.0.0.3:8443", Some(8443), Protocol::Web),
                row("d", "10.0.0.4", Some(4001), Protocol::Vnc),
                row("e", "10.0.0.5", None, Protocol::Ssh),
                // Neither protocol nor port is SSH, as it always was.
                row("f", "10.0.0.6", None, Protocol::Ssh),
                row("g", "https://10.0.0.7:8443", None, Protocol::Web),
            ]
        );
        assert_eq!(result.by_port.len(), 5);
    }
}
