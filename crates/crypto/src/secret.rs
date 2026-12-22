//! `zeroize`-backed wrappers for passwords and symmetric master keys.

use std::fmt;

use aes_gcm::aead::{rand_core::RngCore, OsRng};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{CryptoError, Result};

/// A UTF-8 secret string (password, passphrase, or private key) cleared on drop.
///
/// Intentionally does not implement `Display` or `Serialize`.
#[derive(Clone)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    /// Wrap a string value so its memory is zeroized when dropped.
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    /// Borrow the underlying plaintext string slice.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(***)")
    }
}

/// A 256-bit symmetric master key cleared from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey([u8; Self::LEN]);

impl MasterKey {
    /// Length of an AES-256 master key in bytes.
    pub const LEN: usize = 32;

    /// Construct a master key from an exact 32-byte array.
    pub fn from_bytes(bytes: [u8; Self::LEN]) -> Self {
        Self(bytes)
    }

    /// Construct a master key from a byte slice, checking exact length.
    pub fn from_slice(slice: &[u8]) -> Result<Self> {
        let actual = slice.len();
        let bytes: [u8; Self::LEN] =
            slice
                .try_into()
                .map_err(|_| CryptoError::InvalidKeyLength {
                    expected: Self::LEN,
                    actual,
                })?;
        Ok(Self(bytes))
    }

    /// Borrow the raw 32-byte key material.
    pub fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }

    /// Generate a new random 256-bit master key using the OS CSPRNG.
    pub fn generate() -> Self {
        let mut bytes = Zeroizing::new([0u8; Self::LEN]);
        OsRng.fill_bytes(bytes.as_mut());
        Self(*bytes)
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(***)")
    }
}

#[cfg(test)]
mod tests {
    use super::{MasterKey, SecretString};
    use crate::error::CryptoError;

    #[test]
    fn debug_redacts_secret_values() {
        let secret = SecretString::new("super-secret-password");
        assert!(!format!("{secret:?}").contains("super-secret-password"));

        let raw = [0xAB; MasterKey::LEN];
        let key = MasterKey::from_bytes(raw);
        let debug = format!("{key:?}");
        assert!(!debug.contains("171"));
        assert!(!debug.contains("ab"));
        assert_eq!(debug, "MasterKey(***)");
    }

    #[test]
    fn from_slice_checks_length() {
        let err = MasterKey::from_slice(&[1, 2, 3]).expect_err("short slice must fail");
        assert!(matches!(
            err,
            CryptoError::InvalidKeyLength {
                expected: 32,
                actual: 3
            }
        ));

        let ok = MasterKey::from_slice(&[0x42; 32]).expect("valid 32-byte slice");
        assert_eq!(ok.as_bytes(), &[0x42; 32]);
    }
}
