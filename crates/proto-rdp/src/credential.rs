//! The login that `mstsc.exe` looks up in the Windows Credential Manager.
//!
//! It is written with the Windows API and not with `cmdkey.exe`: the command line
//! of a process can be read by other programs while it runs.

#[cfg(any(windows, test))]
use zeroize::Zeroizing;

#[cfg(any(windows, test))]
use crate::config::RdpConnectConfig;

/// What is stored for one connection. No `Debug`: it holds the password.
#[cfg(any(windows, test))]
pub(crate) struct Login {
    /// Name under which `mstsc.exe` looks for the login of a host.
    pub(crate) target: String,
    /// `DOMAIN\user` or `user`.
    pub(crate) user: String,
    /// UTF-16 without a closing zero, as Windows expects it.
    pub(crate) password: Zeroizing<Vec<u16>>,
}

#[cfg(any(windows, test))]
impl Login {
    /// `None` unless both a user name and a password are known.
    pub(crate) fn of(config: &RdpConnectConfig) -> Option<Self> {
        if config.username.is_empty() || config.password.is_empty() {
            return None;
        }
        let user = match config.domain.as_deref().filter(|d| !d.is_empty()) {
            Some(domain) => format!("{domain}\\{}", config.username),
            None => config.username.clone(),
        };
        // Room for the longest result, so that growing leaves no copy behind.
        let mut password = Zeroizing::new(Vec::with_capacity(config.password.len()));
        password.extend(config.password.encode_utf16());
        Some(Self {
            target: format!("TERMSRV/{}", config.host),
            user,
            password,
        })
    }
}

/// Begins the comment of our logins, to tell them from those of the user and other
/// programs. The number of the process follows: a second copy of the app may be open.
#[cfg(windows)]
const MARK: &str = "RustRemote:";

#[cfg(windows)]
fn our_mark() -> String {
    format!("{MARK}{}", std::process::id())
}

/// Whether the process that left `comment` has ended. A number that is in use again
/// counts as running: the login then goes when the user signs out.
#[cfg(windows)]
fn left_behind(comment: &str) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    let Some(id) = comment
        .strip_prefix(MARK)
        .and_then(|id| id.parse::<u32>().ok())
    else {
        return false;
    };
    // SAFETY: the handle is ours, only asked for its state and closed once.
    unsafe {
        let process = match OpenProcess(PROCESS_SYNCHRONIZE, false, id) {
            Ok(process) => process,
            // Any other error is about one that is there, as administrator for example.
            Err(err) => return err.code() == ERROR_INVALID_PARAMETER.to_hresult(),
        };
        let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(process);
        !running
    }
}

/// A login in the Credential Manager, removed again on drop.
#[derive(Debug)]
pub(crate) struct StoredLogin {
    #[cfg(windows)]
    target: String,
    #[cfg(windows)]
    id: u64,
}

/// One name in the Credential Manager while `mstsc.exe` needs it.
#[cfg(windows)]
struct InUse {
    /// The [`StoredLogin`]s that are not dropped yet.
    ids: Vec<u64>,
    /// What the user had stored there, to be put back.
    before: Option<Entry>,
}

#[cfg(windows)]
#[derive(Default)]
struct Logins {
    last_id: u64,
    by_target: std::collections::BTreeMap<String, InUse>,
}

#[cfg(windows)]
static LOGINS: std::sync::Mutex<Option<Logins>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn with_logins<T>(work: impl FnOnce(&mut Logins) -> T) -> T {
    let mut logins = LOGINS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    work(logins.get_or_insert_default())
}

/// Remove every login this process has stored, also while `mstsc.exe` is open.
/// For the moment the vault is locked or the app ends.
pub fn forget_logins() {
    #[cfg(windows)]
    with_logins(|logins| {
        for (target, used) in std::mem::take(&mut logins.by_target) {
            put_back(&target, used.before.as_ref());
        }
    });
}

/// Remove logins an earlier run could not remove because it crashed.
pub fn remove_left_logins() {
    #[cfg(windows)]
    with_logins(|logins| {
        for target in left_targets() {
            if !logins.by_target.contains_key(&target) {
                tracing::info!("removed an RDP login that was left in Windows");
                remove(&target);
            }
        }
    });
}

#[cfg(windows)]
impl StoredLogin {
    /// Store `login` until this value is dropped, at the latest until the user signs out of Windows.
    pub(crate) fn store(login: &Login) -> windows::core::Result<Self> {
        use windows::Win32::Security::Credentials::CRED_PERSIST_SESSION;

        let target = login.target.clone();
        with_logins(|logins| {
            let before = match logins.by_target.get(&target) {
                Some(_) => None,
                None => Entry::read(&target).filter(|entry| !entry.comment.starts_with(MARK)),
            };
            let bytes = login.password.iter().flat_map(|unit| unit.to_le_bytes());
            // Room for all of it, so that growing leaves no copy behind.
            let mut blob = Zeroizing::new(Vec::with_capacity(login.password.len() * 2));
            blob.extend(bytes);
            Entry {
                user: login.user.clone(),
                comment: our_mark(),
                blob,
                persist: CRED_PERSIST_SESSION,
            }
            .write(&target)?;
            logins.last_id += 1;
            let id = logins.last_id;
            let used = logins.by_target.entry(target.clone()).or_insert(InUse {
                ids: Vec::new(),
                before,
            });
            used.ids.push(id);
            Ok(Self { target, id })
        })
    }
}

#[cfg(windows)]
impl Drop for StoredLogin {
    fn drop(&mut self) {
        with_logins(|logins| {
            // Gone already when the vault was locked in the meantime.
            let Some(used) = logins.by_target.get_mut(&self.target) else {
                return;
            };
            used.ids.retain(|id| *id != self.id);
            if used.ids.is_empty() {
                let before = logins
                    .by_target
                    .remove(&self.target)
                    .and_then(|used| used.before);
                put_back(&self.target, before.as_ref());
            }
        });
    }
}

/// A generic login of the Credential Manager. No `Debug`: it holds the password.
#[cfg(windows)]
struct Entry {
    user: String,
    comment: String,
    blob: Zeroizing<Vec<u8>>,
    persist: windows::Win32::Security::Credentials::CRED_PERSIST,
}

#[cfg(windows)]
impl Entry {
    fn read(target: &str) -> Option<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let name = wide(target);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` ends with a zero; Windows fills `found` on success, and it is
        // released once, after the last use. Its texts are null or end with a zero, and
        // the blob has the size given.
        unsafe {
            CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
            let stored = &*found;
            let mut blob = Zeroizing::new(Vec::new());
            if !stored.CredentialBlob.is_null() {
                let size = stored.CredentialBlobSize as usize;
                let bytes = std::slice::from_raw_parts_mut(stored.CredentialBlob, size);
                blob.extend_from_slice(bytes);
                zeroize::Zeroize::zeroize(bytes);
            }
            let entry = Self {
                user: text(stored.UserName),
                comment: text(stored.Comment),
                blob,
                persist: stored.Persist,
            };
            CredFree(found.cast());
            Some(entry)
        }
    }

    fn write(&self, target: &str) -> windows::core::Result<()> {
        use windows::core::PWSTR;
        use windows::Win32::Security::Credentials::{CredWriteW, CREDENTIALW, CRED_TYPE_GENERIC};

        let mut target = wide(target);
        let mut user = wide(&self.user);
        let mut comment = wide(&self.comment);
        let size =
            u32::try_from(self.blob.len()).map_err(|_| windows::Win32::Foundation::E_INVALIDARG)?;
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            Comment: PWSTR(comment.as_mut_ptr()),
            CredentialBlobSize: size,
            CredentialBlob: self.blob.as_ptr().cast_mut(),
            Persist: self.persist,
            UserName: PWSTR(user.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: every pointer is to a buffer that outlives the call, the strings end with a
        // zero, the size is that of the password buffer, and Windows only reads them.
        unsafe { CredWriteW(&credential, 0) }
    }
}

/// Remove our login; `before` is what the user had there. A login that somebody else has
/// stored there in the meantime stays.
#[cfg(windows)]
fn put_back(target: &str, before: Option<&Entry>) {
    if Entry::read(target).is_some_and(|entry| entry.comment != our_mark()) {
        return;
    }
    if let Some(before) = before {
        match before.write(target) {
            Ok(()) => return,
            Err(err) => {
                tracing::warn!(%target, %err, "could not put back the RDP login that was stored in Windows");
            }
        }
    }
    remove(target);
}

#[cfg(windows)]
fn remove(target: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

    let name = wide(target);
    // SAFETY: `name` ends with a zero and outlives the call.
    match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => {}
        // Somebody else has already removed it.
        Err(err) if err.code() == ERROR_NOT_FOUND.to_hresult() => {}
        Err(err) => {
            tracing::warn!(%target, %err, "could not remove the RDP login from Windows");
        }
    }
}

/// Names of the logins a copy of the app that has ended left behind.
#[cfg(windows)]
fn left_targets() -> Vec<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Security::Credentials::{
        CredEnumerateW, CredFree, CREDENTIALW, CRED_TYPE_GENERIC,
    };

    let filter = wide("TERMSRV/*");
    let mut count = 0;
    let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `filter` ends with a zero; Windows fills `list` with `count` pointers on
    // success, and it is released once, after the last use.
    unsafe {
        if CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut count, &mut list).is_err() {
            return Vec::new();
        }
        let names = std::slice::from_raw_parts(list, count as usize)
            .iter()
            // Wine does not align them.
            .map(|entry| entry.read_unaligned())
            .filter(|entry| entry.Type == CRED_TYPE_GENERIC && left_behind(&text(entry.Comment)))
            .map(|entry| text(entry.TargetName))
            .collect();
        CredFree(list.cast());
        names
    }
}

/// # Safety
/// `text` is null or ends with a zero.
#[cfg(windows)]
unsafe fn text(text: windows::core::PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: promised by the caller.
    String::from_utf16_lossy(unsafe { text.as_wide() })
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_PERSIST_SESSION};

    /// User name and password as another program (mstsc) finds them.
    fn read(target: &str) -> Option<(String, String)> {
        let entry = Entry::read(target)?;
        let units: Vec<u16> = entry
            .blob
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        Some((entry.user, String::from_utf16(&units).unwrap()))
    }

    fn login(target: &str, password: &str) -> Login {
        Login {
            target: target.into(),
            user: "CORP\\jdoe".into(),
            password: Zeroizing::new(password.encode_utf16().collect()),
        }
    }

    // One test: they share the Credential Manager and the list of this process.
    #[test]
    fn a_login_is_stored_and_what_was_there_comes_back() {
        let target = "TERMSRV/rustremote-test-1.invalid";
        // What a run that failed may have left.
        remove(target);
        // Signs that a command line would have needed quoting for.
        let password = "a \"b\" %PATH% ^&|<> /x ğüşİ 😀";
        let first = StoredLogin::store(&login(target, password)).unwrap();
        assert_eq!(read(target), Some(("CORP\\jdoe".into(), password.into())));
        assert_eq!(Entry::read(target).unwrap().persist, CRED_PERSIST_SESSION);

        // Kept as long as one of two connections to the host is open.
        let second = StoredLogin::store(&login(target, "other")).unwrap();
        drop(first);
        assert_eq!(read(target).unwrap().1, "other");
        drop(second);
        assert_eq!(read(target), None);

        // A login of the user comes back.
        let own = Entry {
            user: "me".into(),
            comment: "mine".into(),
            blob: Zeroizing::new(vec![b'x', 0]),
            persist: CRED_PERSIST_LOCAL_MACHINE,
        };
        own.write(target).unwrap();
        let stored = StoredLogin::store(&login(target, "ours")).unwrap();
        assert_eq!(read(target).unwrap().1, "ours");
        // The vault is locked while mstsc is still open.
        forget_logins();
        let back = Entry::read(target).unwrap();
        assert_eq!((back.user.as_str(), back.comment.as_str()), ("me", "mine"));
        assert_eq!(back.persist, CRED_PERSIST_LOCAL_MACHINE);
        drop(stored);
        assert_eq!(read(target), Some(("me".into(), "x".into())));

        // mstsc stores one itself ("remember me") while it is open: it stays.
        let stored = StoredLogin::store(&login(target, "ours")).unwrap();
        own.write(target).unwrap();
        drop(stored);
        assert_eq!(read(target).unwrap().0, "me");

        // What a crash left is found by its mark, and only that.
        let left = "TERMSRV/rustremote-test-2.invalid";
        Entry {
            comment: our_mark(),
            ..own
        }
        .write(left)
        .unwrap();
        // This process is still there, the next one is not.
        remove_left_logins();
        assert!(read(left).is_some());
        let mut child = std::process::Command::new(crate::system_program("cmd.exe"))
            .args(["/c", "exit"])
            .spawn()
            .unwrap();
        child.wait().unwrap();
        let ended = format!("{MARK}{}", child.id());
        drop(child);
        let mut entry = Entry::read(left).unwrap();
        entry.comment = ended;
        entry.write(left).unwrap();
        remove_left_logins();
        assert_eq!(read(left), None);
        assert!(read(target).is_some());
        remove(target);
    }
}
