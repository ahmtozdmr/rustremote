//! Windows Hello as a second way into the vault.
//!
//! Windows keeps a private key that signs only after Hello agreed. It signs the
//! same bytes the same way every time, so the signature can be turned into a
//! key. `rustremote_storage::hello` keeps the vault key encrypted with it:
//! without the signature there is nothing in the file to read, a plain
//! "approved" from Windows would not be enough.

// Only Windows uses most of this; the tests run everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use rustremote_crypto::MasterKey;
use rustremote_storage::hello::{HelloLevel, HelloRequest, HelloState};
use rustremote_storage::Vault;
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::state::{with_vault, AppState};

/// Why Windows Hello gave no key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HelloError {
    /// Not set up for this Windows account, or forbidden by the company.
    #[error("Windows Hello is not set up on this computer")]
    Unavailable,
    /// The person closed the window of Windows Hello.
    #[error("cancelled")]
    Cancelled,
    /// Too many wrong tries; Windows itself holds Hello back.
    #[error("Windows has locked Windows Hello for now")]
    Locked,
    /// The key is gone from Windows, for example after the PIN was reset, or
    /// the vault was copied from another computer or user.
    #[error("the key of Windows Hello does not exist any more")]
    Lost,
    /// The same bytes were signed differently.
    #[error("Windows Hello does not give the same answer twice")]
    Unstable,
    /// A window of Windows Hello is open already.
    #[error("Windows Hello is already asking")]
    Busy,
    /// Another app is in front; the question would come out of nowhere.
    #[error("the window of the app is not in front")]
    Background,
    /// Without a TPM the key is only kept by software.
    #[error("this computer has no TPM")]
    NoTpm,
    /// Anything else Windows reports.
    #[error("Windows Hello: {0}")]
    Failed(String),
}

impl HelloError {
    /// Code for the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unavailable => "hello_unavailable",
            Self::Cancelled => "cancelled",
            Self::Locked => "hello_locked",
            Self::Lost => "hello_broken",
            Self::Unstable => "hello_unstable",
            Self::Busy => "hello_busy",
            Self::Background => "hello_background",
            Self::NoTpm => "hello_no_tpm",
            Self::Failed(_) => "hello_failed",
        }
    }

    /// Whether Hello was asked and gave nothing; these are counted.
    pub fn counts(&self) -> bool {
        !matches!(self, Self::Busy | Self::Background)
    }
}

/// Where Windows asks while Hello is turned on. Each is a window of its own,
/// and all of them have to be confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Create,
    FirstSignature,
    SecondSignature,
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Create => "creating the key",
            Self::FirstSignature => "the first signature",
            Self::SecondSignature => "the second signature",
        })
    }
}

/// What this computer offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HelloSupport {
    /// Windows Hello exists here at all; the UI shows nothing of it otherwise.
    pub windows: bool,
    /// It is set up for this account.
    pub available: bool,
    /// There is a TPM that can keep the key.
    pub tpm: bool,
}

/// State for the UI. A vault copied to a system without Hello has none.
pub fn state(vault: &Vault) -> (HelloState, Option<HelloLevel>) {
    if system::EXISTS {
        vault.hello_state()
    } else {
        (HelloState::Off, None)
    }
}

/// The key made from a signature. `user_part` are random bytes that only this
/// Windows user can read.
fn derive(user_part: &[u8], signature: &[u8]) -> MasterKey {
    let mut hash = Sha256::new();
    hash.update(b"rustremote:hello-key:v1");
    hash.update((user_part.len() as u64).to_be_bytes());
    hash.update(user_part);
    hash.update(signature);
    let digest = Zeroizing::new(<[u8; 32]>::from(hash.finalize()));
    MasterKey::from_bytes(*digest)
}

/// Name of a new Windows key. Random, so that two copies of the app do not
/// replace the key of each other.
fn new_key_name() -> String {
    format!("RustRemote-{}", uuid::Uuid::new_v4().simple())
}

/// What the parts of Windows this needs do; replaced in the tests.
trait Hello {
    /// Create the key `name`, replacing one of that name.
    fn create(&self, name: &str) -> Result<(), HelloError>;
    /// Sign `data` with the key `name`. Windows asks the person.
    fn sign(&self, name: &str, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError>;
    /// Delete the key `name`.
    fn delete(&self, name: &str) -> Result<(), HelloError>;
    /// Encrypt for this Windows user.
    fn protect(&self, data: &[u8]) -> Result<Vec<u8>, HelloError>;
    /// The other way round; [`HelloError::Lost`] for another user or computer.
    fn unprotect(&self, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError>;
}

fn set_up_with(windows: &impl Hello) -> Result<(HelloRequest, MasterKey), (Step, HelloError)> {
    let challenge = MasterKey::generate().as_bytes().to_vec();
    let user_part = MasterKey::generate();
    let at = |step| move |err| (step, err);
    let protected = windows
        .protect(user_part.as_bytes())
        .map_err(at(Step::Create))?;
    let key_name = new_key_name();
    windows.create(&key_name).map_err(at(Step::Create))?;
    let sign = |step| windows.sign(&key_name, &challenge).map_err(at(step));
    let signed_twice = || {
        let first = sign(Step::FirstSignature)?;
        if first.is_empty() || first != sign(Step::SecondSignature)? {
            return Err((Step::SecondSignature, HelloError::Unstable));
        }
        Ok(derive(user_part.as_bytes(), &first))
    };
    match signed_twice() {
        Ok(key) => Ok((
            HelloRequest {
                key_name,
                challenge,
                user_part: protected,
            },
            key,
        )),
        Err(err) => {
            let _ = windows.delete(&key_name);
            Err(err)
        }
    }
}

fn ask_with(windows: &impl Hello, request: &HelloRequest) -> Result<MasterKey, HelloError> {
    // First, because it asks nobody: a copied vault opens no window.
    let user_part = windows.unprotect(&request.user_part)?;
    let signature = windows.sign(&request.key_name, &request.challenge)?;
    Ok(derive(&user_part, &signature))
}

/// Create a Windows key and make the vault's Hello key from it. Blocks while
/// Windows asks, two or three times.
pub fn set_up() -> Result<(HelloRequest, MasterKey), HelloError> {
    set_up_with(&system::Windows).map_err(|(step, err)| {
        // A question that was not confirmed is no failure and is logged nowhere
        // else; without this line nobody can tell why Hello stayed off.
        tracing::warn!("Windows Hello was not turned on, stopped at {step}: {err}");
        err
    })
}

/// Ask Windows Hello for the key again. Blocks while Windows asks.
pub fn ask(request: &HelloRequest) -> Result<MasterKey, HelloError> {
    if !system::in_front() {
        return Err(HelloError::Background);
    }
    ask_with(&system::Windows, request)
}

/// Delete a Windows key; one that is gone already is no problem.
pub fn delete(name: &str) {
    if let Err(err) = system::Windows.delete(name) {
        tracing::warn!("the Windows Hello key was not deleted: {err}");
    }
}

pub use system::support;

/// Delete the Windows key when the vault has no use for it any more: Hello was
/// turned off, or the master password is another one.
pub async fn tidy(state: &AppState) {
    let name = with_vault(state.vault_slot(), |vault| Ok(vault.hello_leftover())).await;
    let Ok(Some(name)) = name else { return };
    let _ = tokio::task::spawn_blocking(move || delete(&name)).await;
    let _ = with_vault(state.vault_slot(), |vault| Ok(vault.forget_hello_key()?)).await;
}

#[cfg(windows)]
mod system {
    use windows::core::{Array, HSTRING};
    use windows::Security::Credentials::{
        KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus,
    };
    use windows::Security::Cryptography::CryptographicBuffer;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use windows::Win32::System::TpmBaseServices::{Tbsi_GetDeviceInfo, TPM_DEVICE_INFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, GetForegroundWindow, GetWindowThreadProcessId, ASFW_ANY,
    };
    use zeroize::{Zeroize as _, Zeroizing};

    use super::{Hello, HelloError, HelloSupport};

    pub const EXISTS: bool = true;

    impl From<windows::core::Error> for HelloError {
        fn from(err: windows::core::Error) -> Self {
            Self::Failed(err.to_string())
        }
    }

    fn check(status: KeyCredentialStatus) -> Result<(), HelloError> {
        match status {
            KeyCredentialStatus::Success => Ok(()),
            KeyCredentialStatus::NotFound => Err(HelloError::Lost),
            KeyCredentialStatus::UserCanceled | KeyCredentialStatus::UserPrefersPassword => {
                Err(HelloError::Cancelled)
            }
            KeyCredentialStatus::SecurityDeviceLocked => Err(HelloError::Locked),
            other => Err(HelloError::Failed(format!("status {}", other.0))),
        }
    }

    /// Whether the window in front is one of ours.
    pub fn in_front() -> bool {
        let mut owner = 0;
        // SAFETY: the pointer is valid for the call; a missing window leaves
        // `owner` at zero.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner)) };
        owner == std::process::id()
    }

    /// Hello's window belongs to another program, which needs our leave to come
    /// to the front.
    fn let_it_come_forward() {
        // SAFETY: no pointers. Refused when we are not in front ourselves.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }

    pub fn support() -> HelloSupport {
        let available = KeyCredentialManager::IsSupportedAsync()
            .and_then(|asked| asked.join())
            .unwrap_or_else(|err| {
                tracing::warn!("Windows Hello: {err}");
                false
            });
        let mut info = TPM_DEVICE_INFO::default();
        // SAFETY: `info` has the size that is told.
        let found = unsafe {
            Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut info).cast())
        };
        HelloSupport {
            windows: true,
            available,
            tpm: found == 0,
        }
    }

    /// Run one of the two DPAPI functions, which are alike.
    fn dpapi(
        data: &[u8],
        call: impl FnOnce(
            *const CRYPT_INTEGER_BLOB,
            *mut CRYPT_INTEGER_BLOB,
        ) -> windows::core::Result<()>,
    ) -> windows::core::Result<Zeroizing<Vec<u8>>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        call(&input, &mut output)?;
        // SAFETY: Windows filled `output` with a buffer of that length, which is
        // ours until it is freed here, once.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let copy = Zeroizing::new(bytes.to_vec());
            bytes.zeroize();
            LocalFree(Some(HLOCAL(output.pbData.cast())));
            Ok(copy)
        }
    }

    pub struct Windows;

    impl Hello for Windows {
        fn create(&self, name: &str) -> Result<(), HelloError> {
            let_it_come_forward();
            let made = KeyCredentialManager::RequestCreateAsync(
                &HSTRING::from(name),
                KeyCredentialCreationOption::ReplaceExisting,
            )?
            .join()?;
            // There was no key to find yet: Windows means that Hello is not set up.
            match check(made.Status()?) {
                Err(HelloError::Lost) => Err(HelloError::Unavailable),
                other => other,
            }
        }

        fn sign(&self, name: &str, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError> {
            let opened = KeyCredentialManager::OpenAsync(&HSTRING::from(name))?.join()?;
            check(opened.Status()?)?;
            let data = CryptographicBuffer::CreateFromByteArray(data)?;
            let_it_come_forward();
            let signed = opened.Credential()?.RequestSignAsync(&data)?.join()?;
            check(signed.Status()?)?;
            let mut bytes = Array::<u8>::new();
            CryptographicBuffer::CopyToByteArray(&signed.Result()?, &mut bytes)?;
            let signature = Zeroizing::new(bytes.to_vec());
            bytes.zeroize();
            Ok(signature)
        }

        fn delete(&self, name: &str) -> Result<(), HelloError> {
            Ok(KeyCredentialManager::DeleteAsync(&HSTRING::from(name))?.join()?)
        }

        fn protect(&self, data: &[u8]) -> Result<Vec<u8>, HelloError> {
            // SAFETY: `dpapi` passes valid pointers.
            let sealed = dpapi(data, |input, output| unsafe {
                CryptProtectData(
                    input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    output,
                )
            })?;
            Ok(sealed.to_vec())
        }

        fn unprotect(&self, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError> {
            // SAFETY: `dpapi` passes valid pointers.
            dpapi(data, |input, output| unsafe {
                CryptUnprotectData(
                    input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    output,
                )
            })
            .map_err(|err| {
                tracing::warn!("Windows Hello record: {err}");
                HelloError::Lost
            })
        }
    }
}

/// Other systems have no Windows Hello.
#[cfg(not(windows))]
mod system {
    use zeroize::Zeroizing;

    use super::{Hello, HelloError, HelloSupport};

    pub const EXISTS: bool = false;

    pub fn in_front() -> bool {
        false
    }

    pub fn support() -> HelloSupport {
        HelloSupport {
            windows: false,
            available: false,
            tpm: false,
        }
    }

    pub struct Windows;

    impl Hello for Windows {
        fn create(&self, _: &str) -> Result<(), HelloError> {
            Err(HelloError::Unavailable)
        }
        fn sign(&self, _: &str, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError> {
            Err(HelloError::Unavailable)
        }
        fn delete(&self, _: &str) -> Result<(), HelloError> {
            Err(HelloError::Unavailable)
        }
        fn protect(&self, _: &[u8]) -> Result<Vec<u8>, HelloError> {
            Err(HelloError::Unavailable)
        }
        fn unprotect(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError> {
            Err(HelloError::Unavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    use super::*;

    /// Stands in for Windows: a key signs by hashing its secret with the data.
    #[derive(Default)]
    struct Fake {
        keys: RefCell<HashMap<String, u8>>,
        signed: Cell<u8>,
        /// Signs differently every time, like RSA-PSS.
        unstable: bool,
        /// The question of the set-up that the person does not confirm.
        cancel: Option<Step>,
        asked: Cell<u8>,
        user: u8,
    }

    impl Hello for Fake {
        fn create(&self, name: &str) -> Result<(), HelloError> {
            if self.cancel == Some(Step::Create) {
                return Err(HelloError::Cancelled);
            }
            let secret = self.keys.borrow().len() as u8 + 1;
            self.keys.borrow_mut().insert(name.into(), secret);
            Ok(())
        }
        fn sign(&self, name: &str, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError> {
            let secret = *self.keys.borrow().get(name).ok_or(HelloError::Lost)?;
            let step = match self.asked.replace(self.asked.get() + 1) {
                0 => Step::FirstSignature,
                _ => Step::SecondSignature,
            };
            if self.cancel == Some(step) {
                return Err(HelloError::Cancelled);
            }
            self.signed.set(self.signed.get() + 1);
            let mut hash = Sha256::new();
            hash.update([secret, if self.unstable { self.signed.get() } else { 0 }]);
            hash.update(data);
            Ok(Zeroizing::new(hash.finalize().to_vec()))
        }
        fn delete(&self, name: &str) -> Result<(), HelloError> {
            self.keys.borrow_mut().remove(name);
            Ok(())
        }
        fn protect(&self, data: &[u8]) -> Result<Vec<u8>, HelloError> {
            Ok([&[self.user], data].concat())
        }
        fn unprotect(&self, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, HelloError> {
            match data.split_first() {
                Some((user, rest)) if *user == self.user => Ok(Zeroizing::new(rest.to_vec())),
                _ => Err(HelloError::Lost),
            }
        }
    }

    #[test]
    fn asking_again_gives_the_key_of_the_set_up() {
        let windows = Fake::default();
        let (request, key) = set_up_with(&windows).unwrap();
        let again = ask_with(&windows, &request).unwrap();
        assert_eq!(key.as_bytes(), again.as_bytes());
    }

    #[test]
    fn every_set_up_has_a_key_and_a_name_of_its_own() {
        let windows = Fake::default();
        let (first, first_key) = set_up_with(&windows).unwrap();
        let (second, second_key) = set_up_with(&windows).unwrap();
        assert_ne!(first.key_name, second.key_name);
        assert_ne!(first.challenge, second.challenge);
        assert_ne!(first_key.as_bytes(), second_key.as_bytes());
    }

    #[test]
    fn signatures_that_differ_are_refused_and_the_windows_key_is_deleted() {
        let windows = Fake {
            unstable: true,
            ..Fake::default()
        };
        assert_eq!(
            set_up_with(&windows).unwrap_err(),
            (Step::SecondSignature, HelloError::Unstable)
        );
        assert!(windows.keys.borrow().is_empty());
    }

    #[test]
    fn a_cancelled_set_up_tells_the_step_and_leaves_no_windows_key() {
        for step in [Step::Create, Step::FirstSignature, Step::SecondSignature] {
            let windows = Fake {
                cancel: Some(step),
                ..Fake::default()
            };
            assert_eq!(
                set_up_with(&windows).unwrap_err(),
                (step, HelloError::Cancelled)
            );
            assert!(windows.keys.borrow().is_empty());
        }
    }

    #[test]
    fn a_deleted_windows_key_is_lost() {
        let windows = Fake::default();
        let (request, _) = set_up_with(&windows).unwrap();
        windows.delete(&request.key_name).unwrap();
        assert_eq!(ask_with(&windows, &request).unwrap_err(), HelloError::Lost);
    }

    #[test]
    fn another_windows_user_is_not_even_asked() {
        let mut windows = Fake::default();
        let (request, _) = set_up_with(&windows).unwrap();
        windows.user = 9;
        let before = windows.signed.get();
        assert_eq!(ask_with(&windows, &request).unwrap_err(), HelloError::Lost);
        assert_eq!(windows.signed.get(), before);
    }

    #[test]
    fn the_key_needs_both_the_signature_and_the_part_of_the_user() {
        let key = derive(b"user", b"signature");
        assert_ne!(key.as_bytes(), derive(b"other", b"signature").as_bytes());
        assert_ne!(key.as_bytes(), derive(b"user", b"changed").as_bytes());
        // The border between the two parts counts.
        assert_ne!(
            derive(b"ab", b"c").as_bytes(),
            derive(b"a", b"bc").as_bytes()
        );
    }
}
