//! Files only this person may read. Windows keeps other people out of the user
//! folder by itself; on Linux new files are often readable by everybody.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;

/// Options for a new file only its owner may read.
pub fn options() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

/// Like [`std::fs::write`]; a new file belongs to its owner alone.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    options()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?
        .write_all(bytes.as_ref())
}

/// Keep others out of the app's own folder, and so of everything in it: the
/// vault, its copies, logs and browser profiles. Creates it at the first start.
pub fn close_folder(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let only_owner = std::fs::Permissions::from_mode(0o700);
        let closed =
            std::fs::create_dir_all(dir).and_then(|()| std::fs::set_permissions(dir, only_owner));
        if let Err(err) = closed {
            tracing::warn!("the data folder stays readable for others: {err}");
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn others_can_read_neither_the_folder_nor_a_file() {
        let dir = std::env::temp_dir().join(format!("rr-private-{}", uuid::Uuid::new_v4()));
        close_folder(&dir); // not there yet, as at the first start
        let file = dir.join("a.csv");
        write(&file, "x").unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&file)), (0o700, 0o600));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
