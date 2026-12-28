//! Password-protected `.rustbackup` files.
//!
//! Layout: `RRBACKUP` magic, little-endian `u32` header length, JSON header
//! (format version + Argon2id parameters), then an AES-256-GCM blob of the
//! JSON [`BackupPayload`]. The header is authenticated as AAD.

use rustremote_core::config_search::AuditRules;
use rustremote_core::{
    AppSettings, CommandLibrary, ConfigTemplate, ConnectionTree, DeviceLogin, DomainCredential,
    ExternalTool, NodeId, SmartFolder, Tunnel, Workspace,
};
use rustremote_crypto::{decrypt, derive_master_key, encrypt, KdfParams, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::device_configs::ConfigMeta;
use crate::error::{Result, StorageError};

/// File signature; existing backups start with it, so it never changes.
const MAGIC: &[u8; 8] = b"RRBACKUP";
const FORMAT_VERSION: u32 = 1;

/// One stored credential inside a backup.
#[derive(Serialize, Deserialize)]
pub struct BackupCredential {
    /// Credential reference used by the tree's settings.
    pub id: String,
    /// Plaintext secret (zeroized on drop).
    pub secret: String,
}

impl Drop for BackupCredential {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

impl std::fmt::Debug for BackupCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupCredential")
            .field("id", &self.id)
            .field("secret", &"***")
            .finish()
    }
}

/// One entry of the device password list inside a backup.
#[derive(Serialize, Deserialize)]
pub struct BackupDeviceLogin {
    /// Address, purpose and user.
    pub entry: DeviceLogin,
    /// Plaintext password (zeroized on drop).
    pub secret: String,
}

impl Drop for BackupDeviceLogin {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

impl std::fmt::Debug for BackupDeviceLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupDeviceLogin")
            .field("entry", &self.entry)
            .field("secret", &"***")
            .finish()
    }
}

/// One configuration of a switch or firewall inside a backup.
#[derive(Serialize, Deserialize)]
pub struct BackupDeviceConfig {
    /// Host in `tree` it belongs to.
    pub node: NodeId,
    /// When it was read, in Unix seconds.
    pub taken_at: i64,
    /// What is known about it.
    pub meta: ConfigMeta,
    /// The compressed text in base64 (zeroized on drop).
    pub data: String,
}

impl Drop for BackupDeviceConfig {
    fn drop(&mut self) {
        self.data.zeroize();
    }
}

impl std::fmt::Debug for BackupDeviceConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupDeviceConfig")
            .field("node", &self.node)
            .field("data", &"***")
            .finish()
    }
}

/// Everything a backup restores: tree (folders, connections, inherited
/// settings, icons, defaults) and the credentials it references.
#[derive(Debug, Serialize, Deserialize)]
pub struct BackupPayload {
    /// Full connection tree including tree-wide defaults.
    #[serde(with = "crate::stored")]
    pub tree: ConnectionTree,
    /// Secrets for every credential reference used in `tree`.
    pub credentials: Vec<BackupCredential>,
    /// Domain logins; their passwords are in `credentials`. Missing in old files.
    #[serde(default)]
    pub domain_credentials: Vec<DomainCredential>,
    /// Device password list. Missing in old files.
    #[serde(default)]
    pub device_logins: Vec<BackupDeviceLogin>,
    /// Command vault. Missing in old files.
    #[serde(default)]
    pub commands: CommandLibrary,
    /// Smart folders. Missing in old files.
    #[serde(default)]
    pub smart_folders: Vec<SmartFolder>,
    /// The newest configuration of every device. Missing in old files.
    #[serde(default)]
    pub device_configs: Vec<BackupDeviceConfig>,
    /// Workspaces, for the hosts in `tree`. Missing in old files.
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    /// External tools. Missing in old files.
    #[serde(default)]
    pub external_tools: Vec<ExternalTool>,
    /// Port forwardings through the hosts in `tree`. Missing in old files.
    #[serde(default)]
    pub tunnels: Vec<Tunnel>,
    /// Rules for configurations. Missing in old files.
    #[serde(default)]
    pub audit_rules: AuditRules,
    /// Templates of device configurations. Missing in old files.
    #[serde(default)]
    pub config_templates: Vec<ConfigTemplate>,
    /// The app settings. Missing in old files and in the backup of a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_settings: Option<AppSettings>,
}

/// How much a backup holds, to compare a written file with what went into it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackupCounts {
    /// Connections.
    pub hosts: usize,
    /// Folders.
    pub folders: usize,
    /// Stored passwords, those of domain logins included.
    pub passwords: usize,
    /// Entries of the device password list.
    pub device_logins: usize,
    /// Commands of the command vault.
    pub commands: usize,
    /// Smart folders.
    pub smart_folders: usize,
    /// Configurations of switches and firewalls.
    pub device_configs: usize,
    /// Workspaces.
    pub workspaces: usize,
    /// External tools.
    pub external_tools: usize,
    /// Port forwardings.
    pub tunnels: usize,
    /// The person's own rules for configurations.
    pub audit_rules: usize,
    /// Templates of device configurations.
    pub config_templates: usize,
    /// The app settings are in it.
    pub app_settings: bool,
}

impl BackupPayload {
    /// Number of entries of every kind.
    pub fn counts(&self) -> BackupCounts {
        let folders = self.tree.nodes().filter(|n| n.is_folder()).count();
        BackupCounts {
            hosts: self.tree.nodes().count() - folders,
            folders,
            passwords: self.credentials.len(),
            device_logins: self.device_logins.len(),
            commands: self.commands.commands.len(),
            smart_folders: self.smart_folders.len(),
            device_configs: self.device_configs.len(),
            workspaces: self.workspaces.len(),
            external_tools: self.external_tools.len(),
            tunnels: self.tunnels.len(),
            audit_rules: self.audit_rules.own.len(),
            config_templates: self.config_templates.len(),
            app_settings: self.app_settings.is_some(),
        }
    }

    /// Whether `cred` belongs to one of `domain_credentials`.
    pub fn is_domain_password(&self, cred: &BackupCredential) -> bool {
        self.domain_credentials
            .iter()
            .any(|entry| cred.id == crate::vault::domain_credential_ref(entry.id).0)
    }

    /// Password of one of `domain_credentials`.
    pub fn domain_password(&self, id: uuid::Uuid) -> Option<&str> {
        let wanted = crate::vault::domain_credential_ref(id).0;
        self.credentials
            .iter()
            .find(|cred| cred.id == wanted)
            .map(|cred| cred.secret.as_str())
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
    kdf: KdfParams,
}

/// Encrypt `payload` with a key derived from `password`.
pub fn seal_backup(payload: &BackupPayload, password: &SecretString) -> Result<Vec<u8>> {
    seal_backup_with_params(payload, password, KdfParams::generate())
}

/// [`seal_backup`] with explicit Argon2id parameters (fast tests).
pub fn seal_backup_with_params(
    payload: &BackupPayload,
    password: &SecretString,
    kdf: KdfParams,
) -> Result<Vec<u8>> {
    let header = serde_json::to_vec(&Header {
        version: FORMAT_VERSION,
        kdf: kdf.clone(),
    })?;
    let key = derive_master_key(password, &kdf)?;
    let plain = Zeroizing::new(serde_json::to_vec(payload)?);
    let blob = encrypt(&key, &plain, &header)?;
    let header_len = u32::try_from(header.len())
        .map_err(|_| StorageError::InvalidData("backup header too large".into()))?;
    let mut out = Vec::with_capacity(12 + header.len() + blob.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&header_len.to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&blob);
    Ok(out)
}

/// Decrypt a `.rustbackup` file. A wrong password yields [`StorageError::WrongPassword`].
pub fn open_backup(bytes: &[u8], password: &SecretString) -> Result<BackupPayload> {
    let invalid = || StorageError::InvalidData("not a RustRemote backup file".into());
    let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or_else(invalid)?;
    let (len_bytes, rest) = rest.split_first_chunk::<4>().ok_or_else(invalid)?;
    let header_len = usize::try_from(u32::from_le_bytes(*len_bytes)).map_err(|_| invalid())?;
    if rest.len() < header_len {
        return Err(invalid());
    }
    let (header_raw, blob) = rest.split_at(header_len);
    let header: Header = serde_json::from_slice(header_raw).map_err(|_| invalid())?;
    if header.version != FORMAT_VERSION {
        return Err(StorageError::InvalidData(format!(
            "unsupported backup version {}",
            header.version
        )));
    }
    let key = derive_master_key(password, &header.kdf)?;
    let plain = decrypt(&key, blob, header_raw).map_err(|_| StorageError::WrongPassword)?;
    Ok(serde_json::from_slice(&plain)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{Connection, Inheritable, Protocol, Settings};

    fn params() -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [3; 16])
    }

    /// What 0.3.0 and older wrote, and what they make of a file of today.
    #[test]
    fn a_backup_without_app_settings_is_read() {
        let mut settings = AppSettings::default();
        settings.general.theme = "nord".into();
        let mut vault = crate::Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&SecretString::new("pw"), params())
            .unwrap();
        vault.save_app_settings(settings.clone()).unwrap();
        let payload = vault.backup_payload().unwrap();
        assert_eq!(payload.app_settings, Some(settings));
        assert!(payload.counts().app_settings);

        let mut json = serde_json::to_value(&payload).unwrap();
        assert!(json
            .as_object_mut()
            .unwrap()
            .remove("app_settings")
            .is_some());
        let old: BackupPayload = serde_json::from_value(json).unwrap();
        assert_eq!(old.app_settings, None);
        assert!(!old.counts().app_settings);
        // One of a folder does not name them at all.
        let text = serde_json::to_string(&old).unwrap();
        assert!(!text.contains("app_settings"));
    }

    /// Backups lie on network folders and are handed on. What opens this vault or
    /// speaks for this person must not be in one, nor what a job of its own does:
    /// think twice before a name is added here.
    #[test]
    fn a_backup_holds_nothing_that_belongs_to_this_computer_or_person() {
        let mut vault = crate::Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&SecretString::new("pw"), params())
            .unwrap();
        let team = rustremote_core::settings::CredentialRef(crate::vault::TEAM_IDENTITY.into());
        vault
            .put_credential(&team, &SecretString::new("team-private-key"))
            .unwrap();
        vault.set_value("config.daily", "own-mark").unwrap();
        for key in [crate::hello::HELLO_KV, crate::hello::HELLO_KEY_KV] {
            vault.set_value(key, "own-hello").unwrap();
        }
        let payload = serde_json::to_value(vault.backup_payload().unwrap()).unwrap();
        let mut parts: Vec<_> = payload.as_object().unwrap().keys().cloned().collect();
        parts.sort();
        assert_eq!(
            parts,
            [
                "app_settings",
                "audit_rules",
                "commands",
                "config_templates",
                "credentials",
                "device_configs",
                "device_logins",
                "domain_credentials",
                "external_tools",
                "smart_folders",
                "tree",
                "tunnels",
                "workspaces",
            ]
        );
        let text = payload.to_string();
        for own in [
            crate::vault::TEAM_IDENTITY,
            "team-private-key",
            "own-mark",
            "own-hello",
        ] {
            assert!(!text.contains(own), "{own}");
        }
    }

    #[test]
    fn round_trip_and_wrong_password() {
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = Inheritable::Value(Some("root".into()));
        let f = tree.add_folder(None, "Production").unwrap();
        tree.get_mut(f).unwrap().icon = Some("firewall".into());
        tree.set_tags(f, ["ceph"]).unwrap();
        let cable = Connection {
            host: "COM3".into(),
            settings: Settings {
                protocol: Inheritable::Value(Protocol::Serial),
                ..Settings::default()
            },
            ..Connection::default()
        };
        tree.add_connection(Some(f), "core", cable).unwrap();
        let payload = BackupPayload {
            tree,
            credentials: vec![BackupCredential {
                id: "conn:1".into(),
                secret: "p@ss".into(),
            }],
            domain_credentials: Vec::new(),
            device_logins: Vec::new(),
            commands: CommandLibrary::default(),
            smart_folders: vec![SmartFolder {
                id: uuid::Uuid::nil(),
                name: "Ceph".into(),
                query: "#ceph".into(),
            }],
            device_configs: Vec::new(),
            workspaces: Vec::new(),
            external_tools: Vec::new(),
            tunnels: Vec::new(),
            audit_rules: AuditRules::default(),
            config_templates: Vec::new(),
            app_settings: None,
        };
        let pw = SecretString::new("yedek-parola");
        let bytes = seal_backup_with_params(&payload, &pw, params()).unwrap();
        assert!(bytes.starts_with(b"RRBACKUP"));
        assert!(!bytes.windows(4).any(|w| w == b"p@ss"));

        let back = open_backup(&bytes, &pw).unwrap();
        assert_eq!(back.tree, payload.tree);
        assert_eq!(back.smart_folders, payload.smart_folders);
        assert_eq!(back.credentials[0].secret, "p@ss");
        let counts = back.counts();
        assert_eq!(counts, payload.counts());
        assert_eq!((counts.hosts, counts.folders), (1, 1));
        assert_eq!((counts.passwords, counts.smart_folders), (1, 1));

        assert!(matches!(
            open_backup(&bytes, &SecretString::new("wrong")),
            Err(StorageError::WrongPassword)
        ));
        let mut tampered = bytes.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(open_backup(&tampered, &pw).is_err());
        assert!(open_backup(b"garbage", &pw).is_err());
    }
}
