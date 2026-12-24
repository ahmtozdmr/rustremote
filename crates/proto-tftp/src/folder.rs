//! The files the server gives away: those directly in its folder.

use std::fs::File;
use std::io;
use std::path::Path;

/// A file the device can ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// Name to ask for.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
}

/// The files directly in `folder`, in alphabetical order. Subfolders and links
/// are left out, a link could lead out of the folder.
pub fn files_in(folder: &Path) -> io::Result<Vec<FileInfo>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        // Describes the link itself, not what it points to.
        let Ok(meta) = entry.metadata() else { continue };
        if let (true, Ok(name)) = (meta.is_file(), entry.file_name().into_string()) {
            files.push(FileInfo {
                name,
                size: meta.len(),
            });
        }
    }
    files.sort_by_cached_key(|file| file.name.to_lowercase());
    Ok(files)
}

/// The file of `folder` a request means.
///
/// The requested text is only compared with the names that are there and never
/// becomes part of a path, so `..\secret`, `C:\x` or `nul` find nothing.
pub fn find_file(folder: &Path, wanted: &str) -> io::Result<Option<FileInfo>> {
    // Many devices ask for "/image.bin" or "./image.bin".
    let wanted = wanted
        .trim_start_matches("./")
        .trim_start_matches(['/', '\\']);
    let mut files = files_in(folder)?;
    let at = files
        .iter()
        .position(|file| file.name == wanted)
        // Devices without small letters.
        .or_else(|| {
            files
                .iter()
                .position(|file| file.name.eq_ignore_ascii_case(wanted))
        });
    Ok(at.map(|at| files.swap_remove(at)))
}

/// Open a file found by [`find_file`]; returns it with its present size.
pub(crate) fn open(folder: &Path, file: &FileInfo) -> io::Result<(File, u64)> {
    let path = folder.join(&file.name);
    // It may have been replaced by a link since the folder was read.
    if !path.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let opened = File::open(path)?;
    let size = opened.metadata()?.len();
    Ok((opened, size))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A folder of its own for a test, deleted at the end.
    pub(crate) struct TestFolder(pub PathBuf);

    impl TestFolder {
        pub(crate) fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("rr-tftp-{}-{n}", std::process::id()));
            std::fs::create_dir_all(path.join("share/sub")).unwrap();
            Self(path)
        }

        pub(crate) fn share(&self) -> PathBuf {
            self.0.join("share")
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_files_directly_in_the_folder_are_found() {
        let dir = TestFolder::new();
        let share = dir.share();
        std::fs::write(dir.0.join("secret.txt"), "x").unwrap();
        std::fs::write(share.join("sub/deep.bin"), "x").unwrap();
        std::fs::write(share.join("Image.bin"), "12345").unwrap();
        std::fs::write(share.join("b.cfg"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.0.join("secret.txt"), share.join("link.txt")).unwrap();

        let names: Vec<_> = files_in(&share)
            .unwrap()
            .into_iter()
            .map(|f| (f.name, f.size))
            .collect();
        assert_eq!(names, [("b.cfg".into(), 0), ("Image.bin".into(), 5)]);

        let find = |wanted: &str| find_file(&share, wanted).unwrap().map(|f| f.name);
        for wanted in [
            "Image.bin",
            "/Image.bin",
            "./Image.bin",
            "\\Image.bin",
            "IMAGE.BIN",
        ] {
            assert_eq!(find(wanted).as_deref(), Some("Image.bin"), "{wanted}");
        }
        let outside = dir.0.join("secret.txt");
        for wanted in [
            "../secret.txt",
            "..\\secret.txt",
            "/../secret.txt",
            "sub/../../secret.txt",
            outside.to_str().unwrap(),
            "sub/deep.bin",
            "sub",
            "link.txt",
            "nul",
            "Image.bin::$DATA",
            "Image.bin.",
            "Image.bin ",
            ".",
            "",
        ] {
            assert_eq!(find(wanted), None, "{wanted}");
        }
    }
}
