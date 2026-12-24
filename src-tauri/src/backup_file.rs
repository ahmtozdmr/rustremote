//! `.rustbackup` files on disk: reading one, and the check of a written one.

use std::path::Path;

use rustremote_crypto::SecretString;
use rustremote_storage::backup::{open_backup, BackupCounts, BackupPayload};

use crate::error::{AppError, AppResult};

/// Larger files are not restored. A backup can hold a configuration of every
/// switch and firewall.
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Read and decrypt a backup, as a restore does.
pub fn read(path: &Path, password: &SecretString) -> AppResult<BackupPayload> {
    let io = |err: std::io::Error| AppError::Io(err.to_string());
    if std::fs::metadata(path).map_err(io)?.len() > MAX_BYTES {
        return Err(AppError::Invalid("file is too large".into()));
    }
    Ok(open_backup(&std::fs::read(path).map_err(io)?, password)?)
}

/// Open the backup just written to `path` like a restore would and compare it
/// with what went into it.
pub fn check(path: &Path, password: &SecretString, written: BackupCounts) -> AppResult<()> {
    let found = read(path, password)
        .map_err(|err| AppError::BackupUnreadable(err.to_string()))?
        .counts();
    if found == written {
        return Ok(());
    }
    Err(AppError::BackupUnreadable(format!(
        "{written:?} was written, {found:?} was read"
    )))
}

#[cfg(test)]
mod tests {
    use rustremote_crypto::KdfParams;
    use rustremote_storage::backup::seal_backup_with_params;
    use rustremote_storage::Vault;

    use super::*;

    #[test]
    fn a_damaged_shortened_or_incomplete_backup_is_noticed() {
        let mut vault = Vault::open_in_memory().unwrap();
        let kdf = KdfParams::with_costs(1024, 1, 1, [7; 16]);
        vault
            .initialize_with_params(&SecretString::new("master-password"), kdf.clone())
            .unwrap();
        let mut tree = vault.load_tree().unwrap();
        tree.add_folder(None, "Production").unwrap();
        vault.save_tree(&tree).unwrap();
        let payload = vault.backup_payload().unwrap();
        let password = SecretString::new("backup-password");
        let bytes = seal_backup_with_params(&payload, &password, kdf).unwrap();
        let path = std::env::temp_dir().join(format!("{}.rustbackup", uuid::Uuid::new_v4()));
        let checked = |bytes: &[u8], written: BackupCounts| {
            std::fs::write(&path, bytes).unwrap();
            check(&path, &password, written)
        };

        assert!(checked(&bytes, payload.counts()).is_ok());
        let mut damaged = bytes.clone();
        damaged[bytes.len() / 2] ^= 1;
        for wrong in [&damaged[..], &bytes[..bytes.len() - 1], &[]] {
            let result = checked(wrong, payload.counts());
            assert!(matches!(result, Err(AppError::BackupUnreadable(_))));
        }
        let more = BackupCounts {
            hosts: 1,
            ..payload.counts()
        };
        assert!(matches!(
            checked(&bytes, more),
            Err(AppError::BackupUnreadable(_))
        ));
        std::fs::remove_file(&path).unwrap();
        assert!(check(&path, &password, payload.counts()).is_err());
    }
}
