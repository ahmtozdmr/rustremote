//! Certificates that Windows' own RDP client accepts without a question.
//!
//! `mstsc.exe` and the control in a tab keep the thumbprint of an accepted
//! certificate per server ("Don't ask me again for connections to this computer").
//! A certificate the person has accepted in the app is entered there, so that the
//! same server is not asked about again in the other modes. Windows still compares
//! it on every connection and asks when the server shows another one.

use crate::error::Result;

/// SHA-1 of the certificate, the thumbprint Windows stores.
pub type Thumbprint = [u8; 20];

/// Port whose servers Windows stores under their bare name.
const PORT: u16 = 3389;

/// Whether an exception for this server can be entered: the name becomes the name
/// of a registry key.
#[must_use]
pub fn can_remember(host: &str, port: u16) -> bool {
    let host = host.trim();
    cfg!(windows)
        && port == PORT
        && !host.is_empty()
        && host.len() < 256
        && !host.contains(['\\', '/', '\0'])
}

/// Let Windows' RDP client accept this certificate of `host`.
#[cfg(windows)]
pub fn remember(host: &str, thumbprint: &Thumbprint) -> Result<()> {
    use crate::error::ProtoRdpError;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY};
    use windows_core::HSTRING;

    let key = HSTRING::from(format!("{SERVERS}\\{}", host.trim()));
    // SAFETY: the strings end with a zero and the data has the given length.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            VALUE,
            REG_BINARY.0,
            Some(thumbprint.as_ptr().cast()),
            thumbprint.len() as u32,
        )
    }
    .ok()
    .map_err(|err| ProtoRdpError::NativeControl(err.to_string()))
}

#[cfg(not(windows))]
pub fn remember(_host: &str, _thumbprint: &Thumbprint) -> Result<()> {
    Ok(())
}

#[cfg(windows)]
const SERVERS: &str = r"Software\Microsoft\Terminal Server Client\Servers";
#[cfg(windows)]
const VALUE: windows_core::PCWSTR = windows_core::w!("CertHash");

#[cfg(all(test, windows))]
mod tests {
    use super::{can_remember, remember, SERVERS, VALUE};
    use windows::Win32::System::Registry::{
        RegDeleteTreeW, RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY,
    };
    use windows_core::HSTRING;

    #[test]
    fn a_certificate_is_entered_and_replaced() {
        let host = "rustremote-test.invalid";
        let key = HSTRING::from(format!("{SERVERS}\\{host}"));
        for thumbprint in [[7; 20], [9; 20]] {
            remember(host, &thumbprint).unwrap();
            let mut found = [0_u8; 64];
            let mut len = found.len() as u32;
            // SAFETY: `found` has room for `len` bytes.
            unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    VALUE,
                    RRF_RT_REG_BINARY,
                    None,
                    Some(found.as_mut_ptr().cast()),
                    Some(&mut len),
                )
            }
            .ok()
            .unwrap();
            assert_eq!(found[..len as usize], thumbprint);
        }
        // SAFETY: the key was made by this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &key) }
            .ok()
            .unwrap();
    }

    #[test]
    fn only_plain_names_on_the_usual_port() {
        assert!(can_remember("192.0.2.1", 3389) && can_remember("srv.example.com", 3389));
        assert!(!can_remember("192.0.2.1", 3390));
        assert!(!can_remember(r"..\Default", 3389) && !can_remember(" ", 3389));
    }
}
