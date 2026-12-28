//! AES-256-GCM authenticated encryption and key-verifier helpers.
//!
//! Serialized blob format:
//! `[version: u8 = 1][nonce: 12 bytes][ciphertext || 16-byte GCM tag]`

use aes_gcm::{
    aead::{consts::U12, Aead, AeadCore, KeyInit, OsRng, Payload},
    Aes256Gcm, Nonce,
};
use hmac::{Hmac, KeyInit as _, Mac};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{CryptoError, Result};
use crate::secret::{MasterKey, SecretString};

/// Current binary blob format version.
pub const BLOB_VERSION: u8 = 1;

const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 1 + NONCE_LEN;
const MIN_BLOB_LEN: usize = HEADER_LEN + TAG_LEN;

// Part of the stored vault format: changing these locks every existing vault out.
const VERIFIER_PLAINTEXT: &[u8] = b"rustremote-key-check-v1";
const VERIFIER_AAD: &[u8] = b"rustremote:verifier";

/// Encrypt `plaintext` with `key` and associated authenticated data `aad`.
pub fn encrypt(key: &MasterKey, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let cipher =
        Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| CryptoError::InvalidKeyLength {
            expected: MasterKey::LEN,
            actual: key.as_bytes().len(),
        })?;
    seal_with(
        &cipher,
        Aes256Gcm::generate_nonce(&mut OsRng),
        plaintext,
        aad,
    )
}

fn seal_with(
    cipher: &Aes256Gcm,
    nonce: Nonce<U12>,
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>> {
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Encryption)?;

    let mut blob = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    blob.push(BLOB_VERSION);
    blob.extend_from_slice(nonce.as_slice());
    blob.extend_from_slice(&ciphertext);
    Ok(blob)
}

/// Decrypt a versioned blob encrypted by [`encrypt`], authenticating `aad`.
pub fn decrypt(key: &MasterKey, blob: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if blob.len() < MIN_BLOB_LEN {
        return Err(CryptoError::InvalidBlob("too short"));
    }
    let version = blob[0];
    if version != BLOB_VERSION {
        return Err(CryptoError::UnsupportedVersion(version));
    }

    let cipher =
        Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| CryptoError::InvalidKeyLength {
            expected: MasterKey::LEN,
            actual: key.as_bytes().len(),
        })?;
    let nonce = Nonce::from_slice(&blob[1..HEADER_LEN]);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &blob[HEADER_LEN..],
                aad,
            },
        )
        .map_err(|_| CryptoError::Decryption)?;

    Ok(Zeroizing::new(plaintext))
}

/// Encrypt a UTF-8 [`SecretString`] using AES-256-GCM.
pub fn encrypt_secret(key: &MasterKey, secret: &SecretString, aad: &[u8]) -> Result<Vec<u8>> {
    encrypt(key, secret.expose().as_bytes(), aad)
}

/// Decrypt a UTF-8 [`SecretString`] previously produced by [`encrypt_secret`].
pub fn decrypt_secret(key: &MasterKey, blob: &[u8], aad: &[u8]) -> Result<SecretString> {
    let plaintext = decrypt(key, blob, aad)?;
    let text = String::from_utf8(plaintext.to_vec())
        .map_err(|_| CryptoError::InvalidBlob("invalid utf-8"))?;
    Ok(SecretString::new(text))
}

/// Create an encrypted sentinel blob used to verify a candidate master key.
pub fn create_key_verifier(key: &MasterKey) -> Result<Vec<u8>> {
    encrypt(key, VERIFIER_PLAINTEXT, VERIFIER_AAD)
}

/// A verifier that also says that the plain parts of the vault are sealed. Every
/// version accepts it: the mark is the nonce, which only the key can make.
/// Without it, deleting the seal would look like a vault that never had one.
pub fn create_sealed_verifier(key: &MasterKey) -> Result<Vec<u8>> {
    let cipher =
        Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| CryptoError::InvalidKeyLength {
            expected: MasterKey::LEN,
            actual: key.as_bytes().len(),
        })?;
    // Always the same bytes under this nonce, so using it again gives nothing away.
    let nonce = Nonce::clone_from_slice(&sealed_mark(key));
    seal_with(&cipher, nonce, VERIFIER_PLAINTEXT, VERIFIER_AAD)
}

/// Whether `verifier` was made by [`create_sealed_verifier`] with this key.
pub fn is_sealed_verifier(key: &MasterKey, verifier: &[u8]) -> bool {
    verifier.get(1..HEADER_LEN) == Some(sealed_mark(key).as_slice())
}

fn sealed_mark(key: &MasterKey) -> [u8; NONCE_LEN] {
    let mut hash = Sha256::new();
    hash.update(b"rustremote:sealed:v1");
    hash.update(key.as_bytes());
    let mut mark = [0; NONCE_LEN];
    mark.copy_from_slice(&hash.finalize()[..NONCE_LEN]);
    mark
}

/// A name to find an encrypted entry by without storing what it is called. The
/// same `text` always gives the same name; without the key nothing can be learned
/// from it, not even by trying addresses.
pub fn blind_index(key: &MasterKey, text: &[u8]) -> [u8; 32] {
    let mac = |key: &[u8], text: &[u8]| -> [u8; 32] {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key");
        mac.update(text);
        mac.finalize().into_bytes().into()
    };
    // Not the key that encrypts.
    let own = Zeroizing::new(mac(key.as_bytes(), b"rustremote:index:v1"));
    mac(own.as_slice(), text)
}

/// Return `true` iff `verifier` decrypts under `key` to the expected sentinel.
pub fn verify_key(key: &MasterKey, verifier: &[u8]) -> bool {
    decrypt(key, verifier, VERIFIER_AAD)
        .map(|plain| plain.as_slice() == VERIFIER_PLAINTEXT)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::{
        create_key_verifier, decrypt, decrypt_secret, encrypt, encrypt_secret, verify_key,
    };
    use crate::error::CryptoError;
    use crate::secret::{MasterKey, SecretString};

    #[test]
    fn round_trip_and_nonce_uniqueness() {
        let key = MasterKey::generate();
        let aad = b"conn:42:password";
        let plaintext = b"hello rustremote";

        let blob1 = encrypt(&key, plaintext, aad).expect("encrypt 1");
        let blob2 = encrypt(&key, plaintext, aad).expect("encrypt 2");
        assert_ne!(blob1, blob2);

        let decoded = decrypt(&key, &blob1, aad).expect("decrypt 1");
        assert_eq!(decoded.as_slice(), plaintext);
    }

    #[test]
    fn empty_plaintext_round_trips() {
        let key = MasterKey::generate();
        let blob = encrypt(&key, b"", b"aad").expect("encrypt empty");
        let decoded = decrypt(&key, &blob, b"aad").expect("decrypt empty");
        assert!(decoded.is_empty());
    }

    #[test]
    fn rejects_wrong_key_aad_tampering_and_bad_headers() {
        let key = MasterKey::generate();
        let other = MasterKey::generate();
        let blob = encrypt(&key, b"data", b"aad-ok").expect("encrypt");

        assert!(matches!(
            decrypt(&other, &blob, b"aad-ok"),
            Err(CryptoError::Decryption)
        ));
        assert!(matches!(
            decrypt(&key, &blob, b"aad-wrong"),
            Err(CryptoError::Decryption)
        ));

        let mut tampered = blob.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(matches!(
            decrypt(&key, &tampered, b"aad-ok"),
            Err(CryptoError::Decryption)
        ));

        let mut bad_version = blob;
        bad_version[0] = 2;
        assert!(matches!(
            decrypt(&key, &bad_version, b"aad-ok"),
            Err(CryptoError::UnsupportedVersion(2))
        ));

        assert!(matches!(
            decrypt(&key, &[1, 2, 3, 4, 5], b"aad-ok"),
            Err(CryptoError::InvalidBlob(_))
        ));
    }

    #[test]
    fn secret_string_round_trip() {
        let key = MasterKey::generate();
        let secret = SecretString::new("p@ssw0rd!");
        let blob = encrypt_secret(&key, &secret, b"cred:1").expect("encrypt secret");
        let decoded = decrypt_secret(&key, &blob, b"cred:1").expect("decrypt secret");
        assert_eq!(decoded.expose(), "p@ssw0rd!");
    }

    #[test]
    fn key_verifier_accepts_only_matching_key() {
        let key = MasterKey::generate();
        let wrong = MasterKey::generate();
        let verifier = create_key_verifier(&key).expect("create verifier");

        assert!(verify_key(&key, &verifier));
        assert!(!verify_key(&wrong, &verifier));
        assert!(!verify_key(&key, b"garbage"));
    }

    #[test]
    fn verifier_constants_are_frozen() {
        assert_eq!(super::VERIFIER_PLAINTEXT, b"rustremote-key-check-v1");
        assert_eq!(super::VERIFIER_AAD, b"rustremote:verifier");
    }
}
