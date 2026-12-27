//! Legacy mRemoteNG string encryption/decryption formats.
//!
//! Supports both:
//! - **GCM (mRemoteNG ≥ 1.76, `AeadCryptographyProvider`)**:
//!   `base64(salt[16] || nonce[16] || ciphertext || tag[16])`
//!   with PBKDF2-HMAC-SHA1 key derivation (32-byte key) and `AAD = salt`.
//! - **Legacy CBC (pre-1.76, `LegacyRijndaelCryptographyProvider`)**:
//!   `base64(iv[16] || ciphertext)`
//!   with AES-128-CBC (PKCS#7 padding) and `key = MD5(password)`.

use aes::{Aes128, Aes256};
use aes_gcm::{
    aead::{consts::U16, Aead, KeyInit, Payload},
    AesGcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use md5::{Digest as _, Md5};
use pbkdf2::pbkdf2_hmac;
use sha1::Sha1;
use zeroize::Zeroizing;

use crate::error::ImportError;

/// Default password used by mRemoteNG when the user has not set a custom password.
pub const DEFAULT_PASSWORD: &str = "mR3m";

const GCM_SALT_LEN: usize = 16;
const GCM_NONCE_LEN: usize = 16;
const GCM_TAG_LEN: usize = 16;
const GCM_HEADER_LEN: usize = GCM_SALT_LEN + GCM_NONCE_LEN;
const GCM_MIN_LEN: usize = GCM_HEADER_LEN + GCM_TAG_LEN;
const GCM_KEY_LEN: usize = 32;

const CBC_IV_LEN: usize = 16;

type Aes256Gcm16 = AesGcm<Aes256, U16>;
type Aes128CbcDec = cbc::Decryptor<Aes128>;

/// Encryption format declared by an mRemoteNG `confCons.xml` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CipherScheme {
    /// Pre-1.76 AES-128-CBC with MD5-derived key.
    LegacyCbc,
    /// mRemoteNG ≥ 1.76 AES-256-GCM (16-byte nonce) with PBKDF2-HMAC-SHA1 key.
    Gcm {
        /// PBKDF2 iteration count declared in `KdfIterations`.
        kdf_iterations: u32,
    },
}

/// mRemoteNG allows far fewer. Every field derives its key again, so a file with
/// more would keep the app busy for hours.
const MAX_KDF_ITERATIONS: u32 = 1_000_000;

/// Decrypt a base64-encoded mRemoteNG field value using `scheme` and `password`.
pub fn decrypt_string(
    scheme: &CipherScheme,
    password: &str,
    encoded: &str,
) -> Result<Zeroizing<String>, ImportError> {
    if encoded.is_empty() {
        return Ok(Zeroizing::new(String::new()));
    }

    let decoded = BASE64
        .decode(encoded.trim())
        .map_err(|_| ImportError::Decrypt)?;

    let plaintext = match *scheme {
        CipherScheme::Gcm { kdf_iterations } => decrypt_gcm(&decoded, password, kdf_iterations)?,
        CipherScheme::LegacyCbc => decrypt_legacy_cbc(&decoded, password)?,
    };

    let text = String::from_utf8(plaintext.to_vec()).map_err(|_| ImportError::Decrypt)?;
    Ok(Zeroizing::new(text))
}

fn decrypt_gcm(
    decoded: &[u8],
    password: &str,
    kdf_iterations: u32,
) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    if decoded.len() < GCM_MIN_LEN || !(1..=MAX_KDF_ITERATIONS).contains(&kdf_iterations) {
        return Err(ImportError::Decrypt);
    }

    let salt = &decoded[..GCM_SALT_LEN];
    let nonce = &decoded[GCM_SALT_LEN..GCM_HEADER_LEN];
    let ciphertext = &decoded[GCM_HEADER_LEN..];

    let mut key = Zeroizing::new([0u8; GCM_KEY_LEN]);
    pbkdf2_hmac::<Sha1>(password.as_bytes(), salt, kdf_iterations, key.as_mut());

    let cipher = Aes256Gcm16::new_from_slice(key.as_ref()).map_err(|_| ImportError::Decrypt)?;
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: salt,
            },
        )
        .map_err(|_| ImportError::Decrypt)?;

    Ok(Zeroizing::new(plaintext))
}

fn decrypt_legacy_cbc(decoded: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    if decoded.len() <= CBC_IV_LEN {
        return Err(ImportError::Decrypt);
    }

    let iv = &decoded[..CBC_IV_LEN];
    let ciphertext = &decoded[CBC_IV_LEN..];

    let mut key = Zeroizing::new([0u8; 16]);
    let mut hasher = Md5::new();
    hasher.update(password.as_bytes());
    key.copy_from_slice(&hasher.finalize());

    let decryptor =
        Aes128CbcDec::new_from_slices(key.as_ref(), iv).map_err(|_| ImportError::Decrypt)?;
    let mut buf = Zeroizing::new(ciphertext.to_vec());
    let plaintext = decryptor
        .decrypt_padded_mut::<Pkcs7>(buf.as_mut())
        .map_err(|_| ImportError::Decrypt)?;

    Ok(Zeroizing::new(plaintext.to_vec()))
}

#[cfg(test)]
pub(crate) fn encrypt_string(scheme: &CipherScheme, password: &str, plaintext: &str) -> String {
    use aes_gcm::aead::{rand_core::RngCore, OsRng};
    use cbc::cipher::BlockEncryptMut;

    type Aes128CbcEnc = cbc::Encryptor<Aes128>;

    let blob = match *scheme {
        CipherScheme::Gcm { kdf_iterations } => {
            let mut salt = [0u8; GCM_SALT_LEN];
            let mut nonce = [0u8; GCM_NONCE_LEN];
            OsRng.fill_bytes(&mut salt);
            OsRng.fill_bytes(&mut nonce);

            let mut key = Zeroizing::new([0u8; GCM_KEY_LEN]);
            pbkdf2_hmac::<Sha1>(password.as_bytes(), &salt, kdf_iterations, key.as_mut());

            let cipher = Aes256Gcm16::new_from_slice(key.as_ref()).expect("valid key len");
            let ciphertext = cipher
                .encrypt(
                    Nonce::from_slice(&nonce),
                    Payload {
                        msg: plaintext.as_bytes(),
                        aad: &salt,
                    },
                )
                .expect("encrypt gcm");

            let mut out = Vec::with_capacity(GCM_HEADER_LEN + ciphertext.len());
            out.extend_from_slice(&salt);
            out.extend_from_slice(&nonce);
            out.extend_from_slice(&ciphertext);
            out
        }
        CipherScheme::LegacyCbc => {
            let mut iv = [0u8; CBC_IV_LEN];
            OsRng.fill_bytes(&mut iv);

            let mut key = Zeroizing::new([0u8; 16]);
            let mut hasher = Md5::new();
            hasher.update(password.as_bytes());
            key.copy_from_slice(&hasher.finalize());

            let encryptor =
                Aes128CbcEnc::new_from_slices(key.as_ref(), &iv).expect("valid key/iv len");
            let msg = plaintext.as_bytes();
            let padded_len = ((msg.len() / 16) + 1) * 16;
            let mut buf = vec![0u8; padded_len];
            buf[..msg.len()].copy_from_slice(msg);
            let ciphertext = encryptor
                .encrypt_padded_mut::<Pkcs7>(&mut buf, msg.len())
                .expect("encrypt cbc");

            let mut out = Vec::with_capacity(CBC_IV_LEN + ciphertext.len());
            out.extend_from_slice(&iv);
            out.extend_from_slice(ciphertext);
            out
        }
    };

    BASE64.encode(blob)
}

#[cfg(test)]
mod tests {
    use super::{decrypt_string, encrypt_string, CipherScheme, DEFAULT_PASSWORD};
    use crate::error::ImportError;
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

    #[test]
    fn a_file_cannot_ask_for_endless_iterations() {
        let encoded = encrypt_string(
            &CipherScheme::Gcm { kdf_iterations: 1 },
            DEFAULT_PASSWORD,
            "x",
        );
        let endless = CipherScheme::Gcm {
            kdf_iterations: u32::MAX,
        };
        assert!(matches!(
            decrypt_string(&endless, DEFAULT_PASSWORD, &encoded),
            Err(ImportError::Decrypt)
        ));
    }

    #[test]
    fn gcm_round_trip_wrong_password_and_tamper() {
        let scheme = CipherScheme::Gcm {
            kdf_iterations: 1000,
        };
        let encoded = encrypt_string(&scheme, DEFAULT_PASSWORD, "ThisIsNotProtected");
        let decoded = decrypt_string(&scheme, DEFAULT_PASSWORD, &encoded).expect("decrypt gcm");
        assert_eq!(decoded.as_str(), "ThisIsNotProtected");

        assert!(matches!(
            decrypt_string(&scheme, "wrong", &encoded),
            Err(ImportError::Decrypt)
        ));

        let mut bytes = BASE64.decode(&encoded).expect("b64");
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        let tampered = BASE64.encode(bytes);
        assert!(matches!(
            decrypt_string(&scheme, DEFAULT_PASSWORD, &tampered),
            Err(ImportError::Decrypt)
        ));
    }

    #[test]
    fn legacy_cbc_round_trip_and_errors() {
        let scheme = CipherScheme::LegacyCbc;
        let encoded = encrypt_string(&scheme, "hunter2", "s3cr3t!");
        let decoded = decrypt_string(&scheme, "hunter2", &encoded).expect("decrypt cbc");
        assert_eq!(decoded.as_str(), "s3cr3t!");

        assert!(matches!(
            decrypt_string(&scheme, "nope", &encoded),
            Err(ImportError::Decrypt)
        ));
        assert!(matches!(
            decrypt_string(&scheme, "hunter2", "!!!not-base64!!!"),
            Err(ImportError::Decrypt)
        ));
    }
}
