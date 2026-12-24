//! Keys: the shared key of a list, and the signing key of an administrator.

use std::fmt;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use rustremote_crypto::MasterKey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

fn read32<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 32], D::Error> {
    let text = Zeroizing::new(String::deserialize(deserializer)?);
    let bytes = Zeroizing::new(
        STANDARD
            .decode(text.as_bytes())
            .map_err(|_| serde::de::Error::custom("bad key"))?,
    );
    <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| serde::de::Error::custom("bad key"))
}

/// A secret key of 32 bytes; written as Base64, never shown.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SecretKey([u8; 32]);

impl SecretKey {
    /// A new random key from the operating system.
    pub fn generate() -> Self {
        Self(*MasterKey::generate().as_bytes())
    }

    /// The raw bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Take over raw bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The key for AES-256-GCM.
    pub fn cipher_key(&self) -> MasterKey {
        MasterKey::from_bytes(self.0)
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(***)")
    }
}

impl Serialize for SecretKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&Zeroizing::new(STANDARD.encode(self.0)))
    }
}

impl<'de> Deserialize<'de> for SecretKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read32(deserializer).map(Self)
    }
}

/// The public Ed25519 key of a person.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    /// Whether `signature` of `message` was made with this key. Strict: no weak
    /// keys and only one valid form of a signature.
    pub fn verifies(&self, message: &[u8], signature: &[u8; 64]) -> bool {
        VerifyingKey::from_bytes(&self.0).is_ok_and(|key| {
            key.verify_strict(message, &Signature::from_bytes(signature))
                .is_ok()
        })
    }

    /// Text two people can compare on the telephone: `ABCD-EFGH-JKMN`, 60 bits.
    pub fn code(&self) -> String {
        code_of(&[b"rustremote-team/v1/code\0", &self.0])
    }
}

/// 60 bits of a hash as three groups of four characters that are hard to mix up.
pub(crate) fn code_of(parts: &[&[u8]]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    let digest = hash.finalize();
    let mut out = String::new();
    for (i, byte) in digest.iter().take(12).enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(ALPHABET[usize::from(byte & 0x1f)]));
    }
    out
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", self.code())
    }
}

impl Serialize for PublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(self.0))
    }
}

impl<'de> Deserialize<'de> for PublicKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read32(deserializer).map(Self)
    }
}

/// The private half of a [`PublicKey`]. It never leaves the vault of its owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SigningSeed(SecretKey);

impl SigningSeed {
    /// A new random signing key.
    pub fn generate() -> Self {
        Self(SecretKey::generate())
    }

    /// The key others check signatures with.
    pub fn public(&self) -> PublicKey {
        PublicKey(self.key().verifying_key().to_bytes())
    }

    /// Sign `message`.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key().sign(message).to_bytes()
    }

    fn key(&self) -> SigningKey {
        SigningKey::from_bytes(self.0.as_bytes())
    }
}

/// Serde helper: a signature as Base64.
pub(crate) mod signature {
    use super::*;

    pub fn serialize<S: Serializer>(value: &[u8; 64], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 64], D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD
            .decode(text)
            .ok()
            .and_then(|bytes| <[u8; 64]>::try_from(bytes.as_slice()).ok())
            .ok_or_else(|| serde::de::Error::custom("bad signature"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_belong_to_their_message_and_key() {
        let (a, b) = (SigningSeed::generate(), SigningSeed::generate());
        let signature = a.sign(b"hello");
        assert!(a.public().verifies(b"hello", &signature));
        assert!(!a.public().verifies(b"hellO", &signature));
        assert!(!b.public().verifies(b"hello", &signature));
        // The neutral element "verifies" everything unless it is refused.
        let mut weak = [0; 32];
        weak[0] = 1;
        let mut forged = [0; 64];
        forged[0] = 1;
        assert!(!PublicKey(weak).verifies(b"hello", &forged));
    }

    #[test]
    fn secrets_are_not_shown() {
        let key = SigningSeed::generate();
        let text = serde_json::to_string(&key).unwrap();
        assert!(!format!("{key:?}").contains(text.trim_matches('"')));
        assert_eq!(serde_json::from_str::<SigningSeed>(&text).unwrap(), key);
        assert_eq!(key.public().code().len(), 14);
        assert!(serde_json::from_str::<SecretKey>("\"AAAA\"").is_err());
    }
}
