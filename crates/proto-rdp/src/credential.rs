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

/// A login in the Credential Manager, removed again on drop.
#[derive(Debug)]
pub(crate) struct StoredLogin {
    #[cfg(windows)]
    target: String,
}

#[cfg(windows)]
impl StoredLogin {
    /// Store `login` until this value is dropped, at the latest until the user signs out of Windows.
    pub(crate) fn store(login: &Login) -> windows::core::Result<Self> {
        use windows::core::PWSTR;
        use windows::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_SESSION, CRED_TYPE_GENERIC,
        };

        let mut target = wide(&login.target);
        let mut user = wide(&login.user);
        let size = u32::try_from(login.password.len() * 2)
            .map_err(|_| windows::Win32::Foundation::E_INVALIDARG)?;
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            CredentialBlobSize: size,
            CredentialBlob: login.password.as_ptr().cast_mut().cast(),
            Persist: CRED_PERSIST_SESSION,
            UserName: PWSTR(user.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: every pointer is to a buffer that outlives the call, both strings end with a
        // zero, the size is that of the password buffer, and Windows only reads them.
        unsafe { CredWriteW(&credential, 0) }?;
        Ok(Self {
            target: login.target.clone(),
        })
    }
}

#[cfg(windows)]
impl Drop for StoredLogin {
    fn drop(&mut self) {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        use windows::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target = wide(&self.target);
        // SAFETY: `target` ends with a zero and outlives the call.
        match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => {}
            // Another session to the same host has already removed it.
            Err(err) if err.code() == ERROR_NOT_FOUND.to_hresult() => {}
            Err(err) => {
                tracing::warn!(target = %self.target, %err, "could not remove the RDP login from Windows");
            }
        }
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::{wide, Login, StoredLogin};
    use windows::core::PCWSTR;
    use windows::Win32::Security::Credentials::{
        CredFree, CredReadW, CREDENTIALW, CRED_PERSIST_SESSION, CRED_TYPE_GENERIC,
    };
    use zeroize::Zeroizing;

    /// User name and password as another program (mstsc) finds them.
    fn read(target: &str) -> Option<(String, String)> {
        let name = wide(target);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` ends with a zero; Windows fills `found` on success, and it is
        // released once, after the last use.
        unsafe {
            CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
            let c = &*found;
            assert_eq!(c.Persist, CRED_PERSIST_SESSION);
            let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let units: Vec<u16> = blob
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect();
            let result = (
                c.UserName.to_string().unwrap(),
                String::from_utf16(&units).unwrap(),
            );
            CredFree(found.cast());
            Some(result)
        }
    }

    fn login(target: &str, password: &str) -> Login {
        Login {
            target: target.into(),
            user: "CORP\\jdoe".into(),
            password: Zeroizing::new(password.encode_utf16().collect()),
        }
    }

    #[test]
    fn a_login_is_stored_replaced_and_removed() {
        let target = "TERMSRV/rustremote-test-1.invalid";
        // Signs that a command line would have needed quoting for.
        let password = "a \"b\" %PATH% ^&|<> /x ğüşİ 😀";
        let first = StoredLogin::store(&login(target, password)).unwrap();
        assert_eq!(read(target), Some(("CORP\\jdoe".into(), password.into())));

        let second = StoredLogin::store(&login(target, "other")).unwrap();
        assert_eq!(read(target).unwrap().1, "other");
        drop(first);
        assert_eq!(read(target), None);
        drop(second); // already gone: no panic
    }
}
