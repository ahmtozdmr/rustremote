//! Copies one file between two folders of the file system, for shares of two
//! servers. The target gets its name only when the copy is complete.

use std::fs;
use std::io;
use std::path::Path;

use uuid::Uuid;

/// Copy `source` to `target`, also over a file that is there. `progress` gets
/// the copied bytes and the size, and stops the copy by returning `false`: then
/// the result is `Ok(None)`. Otherwise it is the size of the file.
///
/// Until the last byte has arrived, the file has a name of its own beside the
/// target, so an unfinished copy never replaces a good file.
pub fn copy_file(
    source: &Path,
    target: &Path,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> io::Result<Option<u64>> {
    let folder = target
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let part = folder.join(format!(".rustremote-{}.part", Uuid::new_v4()));
    let mut stopped = false;
    let mut size = 0;
    let copied = system_copy(source, &part, &mut |done, total| {
        size = total;
        // Asked again after the "no", Windows would copy on.
        stopped = stopped || !progress(done, total);
        !stopped
    });
    let result = match copied {
        Ok(()) if !stopped => finish(&part, target, size).map(Some),
        Err(err) if !stopped => Err(err),
        _ => Ok(None),
    };
    if !matches!(result, Ok(Some(_))) {
        remove(&part);
    }
    result
}

/// Give a complete copy its name. `size` is what the system reported, if it did.
fn finish(part: &Path, target: &Path, size: u64) -> io::Result<u64> {
    let size = if size == 0 {
        fs::metadata(part)?.len()
    } else {
        size
    };
    fs::rename(part, target)?;
    Ok(size)
}

/// Delete an unfinished copy. It may have the read-only mark of its source.
fn remove(part: &Path) {
    let removed = fs::remove_file(part);
    #[cfg(windows)]
    if let (Err(_), Ok(meta)) = (&removed, fs::metadata(part)) {
        let mut rights = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        let _ = fs::set_permissions(part, rights);
        let _ = fs::remove_file(part);
    }
    drop(removed);
}

/// Windows copies with several blocks on their way at once, keeps the dates and
/// attributes, and lets the server copy by itself when both files are on it.
#[cfg(windows)]
fn system_copy(
    source: &Path,
    target: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> io::Result<()> {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        CopyFileExW, COPY_FILE_FAIL_IF_EXISTS, LPPROGRESS_ROUTINE_CALLBACK_REASON, PROGRESS_CANCEL,
        PROGRESS_CONTINUE,
    };

    type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

    unsafe extern "system" fn report(
        total: i64,
        done: i64,
        _stream_size: i64,
        _stream_done: i64,
        _stream: u32,
        _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
        _source: HANDLE,
        _target: HANDLE,
        data: *const c_void,
    ) -> windows::Win32::Storage::FileSystem::COPYPROGRESSROUTINE_PROGRESS {
        // SAFETY: `data` is the `Progress` below, used by nobody else while Windows copies.
        let progress = unsafe { &mut *data.cast_mut().cast::<Progress<'_>>() };
        // A panic must not run through the code of Windows.
        let go_on = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            progress(done as u64, total as u64)
        }));
        if go_on.unwrap_or(false) {
            PROGRESS_CONTINUE
        } else {
            PROGRESS_CANCEL
        }
    }

    let (from, to) = (long_path(source)?, long_path(target)?);
    let mut progress: Progress<'_> = progress;
    // SAFETY: both paths are NUL-terminated and outlive the call, like `progress`.
    let result = unsafe {
        CopyFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            Some(report),
            Some((&raw mut progress).cast_const().cast()),
            None,
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    // Its own error type says "HRESULT"; the one of the standard library is made for people.
    result.map_err(|err| io::Error::from_raw_os_error(err.code().0 & 0xffff))
}

/// `path` for Windows, in the form that may be longer than 260 characters.
#[cfg(windows)]
fn long_path(path: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};

    let path = std::path::absolute(path)?;
    let kind = match path.components().next() {
        Some(Component::Prefix(prefix)) => prefix.kind(),
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    let text = path.as_os_str().encode_wide();
    let mut out: Vec<u16> = match kind {
        // `\\server\share` becomes `\\?\UNC\server\share`.
        Prefix::UNC(..) => r"\\?\UNC\".encode_utf16().chain(text.skip(2)).collect(),
        Prefix::Disk(_) => r"\\?\".encode_utf16().chain(text).collect(),
        _ => text.collect(),
    };
    out.push(0);
    Ok(out)
}

#[cfg(not(windows))]
fn system_copy(
    source: &Path,
    target: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> io::Result<()> {
    use std::io::{Read, Write};

    let mut from = fs::File::open(source)?;
    let total = from.metadata()?.len();
    let mut to = fs::File::create_new(target)?;
    let mut block = vec![0; 1 << 20];
    let mut done = 0;
    while progress(done, total) {
        let read = from.read(&mut block)?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&block[..read])?;
        done += read as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("rustremote-copy-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn data(len: usize) -> Vec<u8> {
        (0..len).map(|n| (n * 31 % 251) as u8).collect()
    }

    #[test]
    fn a_file_arrives_whole_and_replaces_the_old_one() {
        let dir = Folder::new();
        let (from, to) = (dir.0.join("a"), dir.0.join("b"));
        let content = data(5 << 20);
        fs::write(&from, &content).unwrap();
        fs::write(&to, "old and shorter").unwrap();
        let mut seen = Vec::new();
        let copied = copy_file(&from, &to, |done, total| {
            seen.push((done, total));
            true
        });
        assert_eq!(copied.unwrap(), Some(content.len() as u64));
        assert!(fs::read(&to).unwrap() == content);
        assert!(seen.is_sorted() && seen.iter().all(|(_, total)| *total == content.len() as u64));
        assert_eq!(dir.names(), ["a", "b"]);
    }

    #[test]
    fn an_empty_file_is_a_file_too() {
        let dir = Folder::new();
        fs::write(dir.0.join("a"), "").unwrap();
        let copied = copy_file(&dir.0.join("a"), &dir.0.join("b"), |_, _| true);
        assert_eq!(copied.unwrap(), Some(0));
        assert_eq!(dir.names(), ["a", "b"]);
    }

    #[test]
    fn a_stopped_copy_leaves_the_old_file_and_nothing_else() {
        let dir = Folder::new();
        let (from, to) = (dir.0.join("a"), dir.0.join("b"));
        fs::write(&from, data(5 << 20)).unwrap();
        fs::write(&to, "old").unwrap();
        for limit in [0, 2 << 20] {
            let copied = copy_file(&from, &to, |done, _| done < limit);
            assert_eq!(copied.unwrap(), None);
            assert_eq!(fs::read(&to).unwrap(), b"old");
            assert_eq!(dir.names(), ["a", "b"]);
        }
    }

    #[test]
    fn failures_leave_nothing_behind() {
        let dir = Folder::new();
        let go = |_, _| true;
        let err = copy_file(&dir.0.join("missing"), &dir.0.join("b"), go).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        fs::write(dir.0.join("a"), "x").unwrap();
        assert!(copy_file(&dir.0.join("a"), &dir.0.join("no/b"), go).is_err());
        // A folder has the name of the file.
        fs::create_dir(dir.0.join("d")).unwrap();
        fs::write(dir.0.join("d/x"), "x").unwrap();
        assert!(copy_file(&dir.0.join("a"), &dir.0.join("d"), go).is_err());
        assert_eq!(dir.names(), ["a", "d"]);
    }

    #[cfg(windows)]
    #[test]
    fn read_only_files_and_long_paths_work() {
        let dir = Folder::new();
        let from = dir.0.join("a");
        fs::write(&from, "x").unwrap();
        let mut rights = fs::metadata(&from).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&from, rights).unwrap();
        assert_eq!(
            copy_file(&from, &dir.0.join("b"), |_, _| true).unwrap(),
            Some(1)
        );
        assert_eq!(
            copy_file(&from, &dir.0.join("c"), |_, _| false).unwrap(),
            None
        );
        assert_eq!(dir.names(), ["a", "b"]);
        let deep = dir.0.join("x".repeat(120)).join("y".repeat(120));
        fs::create_dir_all(&deep).unwrap();
        assert_eq!(
            copy_file(&from, &deep.join("c"), |_, _| true).unwrap(),
            Some(1)
        );
        let wide = String::from_utf16(&long_path(Path::new(r"\\srv\c$\a")).unwrap()).unwrap();
        assert_eq!(wide, "\\\\?\\UNC\\srv\\c$\\a\0");
    }
}
