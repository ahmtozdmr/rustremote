//! One file of the store: a signed envelope around encrypted content.
//!
//! ```text
//! "RRTEAM1\n" | kind | list id (16) | revision (8, big endian)
//!             | key of the signer (32) | signature (64) | AES-256-GCM blob
//! ```
//!
//! The signature covers everything but itself, with a text in front that no
//! other signature of the program starts with. It is checked before anything is
//! decrypted. The same fields are the associated data of the encryption, so a
//! blob cannot be moved into another envelope. The content is compressed JSON.

use std::fmt;
use std::io::{Read as _, Write as _};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use rustremote_crypto::{decrypt, encrypt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{Result, TeamError};
use crate::keys::{PublicKey, SecretKey, SigningSeed};

const MAGIC: &[u8; 8] = b"RRTEAM1\n";
const CONTEXT: &[u8] = b"rustremote-team/v1/record\0";
/// kind, list, revision, signer.
const FIELDS: usize = 1 + 16 + 8 + 32;
const HEADER: usize = MAGIC.len() + FIELDS + 64;

/// Largest file that is read.
pub const MAX_FILE: usize = 32 * 1024 * 1024;
/// Largest content after decompression.
const MAX_CONTENT: u64 = 128 * 1024 * 1024;

/// Ending of the files of a list.
pub const LIST_EXT: &str = "rrteam";
/// Ending of requests to the administrators.
pub const REQUEST_EXT: &str = "rrask";
/// Ending of reports about opened hosts.
pub const USAGE_EXT: &str = "rruse";

/// What a file is for. Part of the signature: one cannot pass as another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// A revision of the list, signed by an administrator.
    List = 1,
    /// A request, signed by whoever makes it. Its number is the time.
    Request = 2,
    /// Hosts that were opened, signed by who opened them. Its number is the
    /// time.
    Usage = 3,
}

/// Name of a revision: its number and the start of the hash of its file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RevId {
    /// Counts up; two administrators can use the same number at the same time.
    pub rev: u64,
    /// First half of the SHA-256 of the file.
    pub hash: [u8; 16],
}

impl RevId {
    /// The name `file` must have.
    pub fn of(rev: u64, file: &[u8]) -> Self {
        let digest = Sha256::digest(file);
        let mut hash = [0; 16];
        hash.copy_from_slice(&digest[..16]);
        Self { rev, hash }
    }

    /// File name in the store.
    pub fn file_name(&self) -> String {
        self.with_ext(LIST_EXT)
    }

    /// File name of a request.
    pub fn request_name(&self) -> String {
        self.with_ext(REQUEST_EXT)
    }

    /// File name of a report about opened hosts.
    pub fn usage_name(&self) -> String {
        self.with_ext(USAGE_EXT)
    }

    /// The report a file name stands for.
    pub fn parse_usage(name: &str) -> Option<Self> {
        Self::parse_as(name, USAGE_EXT)
    }

    /// The revision a file name stands for; `None` for any other file.
    pub fn parse(name: &str) -> Option<Self> {
        Self::parse_as(name, LIST_EXT)
    }

    /// The request a file name stands for.
    pub fn parse_request(name: &str) -> Option<Self> {
        Self::parse_as(name, REQUEST_EXT)
    }

    fn with_ext(&self, ext: &str) -> String {
        format!("{self}.{ext}")
    }

    fn parse_as(name: &str, ext: &str) -> Option<Self> {
        let id: Self = name.strip_suffix(ext)?.strip_suffix('.')?.parse().ok()?;
        (id.with_ext(ext) == name).then_some(id)
    }
}

impl fmt::Display for RevId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:010}-", self.rev)?;
        self.hash.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for RevId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::str::FromStr for RevId {
    type Err = TeamError;

    fn from_str(text: &str) -> Result<Self> {
        let parse = || {
            let (rev, hex) = text.split_once('-')?;
            if hex.len() != 32 || !hex.is_ascii() {
                return None;
            }
            let mut hash = [0; 16];
            for (i, byte) in hash.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
            }
            Some(Self {
                rev: rev.parse().ok()?,
                hash,
            })
        };
        parse().ok_or(TeamError::NotAFile)
    }
}

impl Serialize for RevId {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for RevId {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// An envelope whose signature fits the key it names. Whether that key may sign
/// is for the caller to decide.
pub struct Opened {
    /// Number of the revision (0 for other kinds).
    pub rev: u64,
    /// Who signed it.
    pub signer: PublicKey,
    /// Decrypted JSON.
    pub content: Zeroizing<Vec<u8>>,
}

fn fields(kind: Kind, team: Uuid, rev: u64, signer: PublicKey) -> Vec<u8> {
    let mut out = Vec::with_capacity(CONTEXT.len() + FIELDS);
    out.extend_from_slice(CONTEXT);
    out.push(kind as u8);
    out.extend_from_slice(team.as_bytes());
    out.extend_from_slice(&rev.to_be_bytes());
    out.extend_from_slice(&signer.0);
    out
}

/// Encrypt and sign `content`.
pub fn seal(
    kind: Kind,
    team: Uuid,
    rev: u64,
    key: &SecretKey,
    signer: &SigningSeed,
    content: &[u8],
) -> Result<Vec<u8>> {
    let mut packer = DeflateEncoder::new(Vec::new(), Compression::default());
    let packed = packer
        .write_all(content)
        .and_then(|()| packer.finish())
        .map(Zeroizing::new)
        .map_err(|_| TeamError::BadContent("compression".into()))?;
    let public = signer.public();
    let mut signed = fields(kind, team, rev, public);
    let blob = encrypt(&key.cipher_key(), &packed, &signed)?;
    signed.extend_from_slice(&blob);
    let signature = signer.sign(&signed);
    let mut file = Vec::with_capacity(HEADER + blob.len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&signed[CONTEXT.len()..CONTEXT.len() + FIELDS]);
    file.extend_from_slice(&signature);
    file.extend_from_slice(&blob);
    if file.len() > MAX_FILE {
        return Err(TeamError::BadContent("too large".into()));
    }
    Ok(file)
}

/// Check the signature of `file` and decrypt it.
pub fn open(kind: Kind, team: Uuid, key: &SecretKey, file: &[u8]) -> Result<Opened> {
    if file.len() <= HEADER || file.len() > MAX_FILE || !file.starts_with(MAGIC) {
        return Err(TeamError::NotAFile);
    }
    let (head, blob) = file.split_at(HEADER);
    let head = &head[MAGIC.len()..];
    let take = |from: usize, len: usize| &head[from..from + len];
    if head[0] != kind as u8 {
        return Err(TeamError::NotAFile);
    }
    if take(1, 16) != team.as_bytes() {
        return Err(TeamError::OtherTeam);
    }
    let array = |bytes: &[u8]| <[u8; 32]>::try_from(bytes).map_err(|_| TeamError::NotAFile);
    let rev = <[u8; 8]>::try_from(take(17, 8)).map_err(|_| TeamError::NotAFile)?;
    let rev = u64::from_be_bytes(rev);
    let signer = PublicKey(array(take(25, 32))?);
    let signature = <[u8; 64]>::try_from(take(FIELDS, 64)).map_err(|_| TeamError::NotAFile)?;
    let associated = fields(kind, team, rev, signer);
    let signed = [associated.as_slice(), blob].concat();
    if !signer.verifies(&signed, &signature) {
        return Err(TeamError::BadSignature);
    }
    let packed = decrypt(&key.cipher_key(), blob, &associated).map_err(|_| TeamError::WrongKey)?;
    let mut content = Zeroizing::new(Vec::new());
    DeflateDecoder::new(packed.as_slice())
        .take(MAX_CONTENT + 1)
        .read_to_end(&mut content)
        .map_err(|_| TeamError::BadContent("compression".into()))?;
    if content.len() as u64 > MAX_CONTENT {
        return Err(TeamError::BadContent("too large".into()));
    }
    Ok(Opened {
        rev,
        signer,
        content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_of_a_file_is_protected() {
        let (team, key, signer) = (
            Uuid::new_v4(),
            SecretKey::generate(),
            SigningSeed::generate(),
        );
        let file = seal(Kind::List, team, 7, &key, &signer, b"{\"a\":1}").unwrap();
        let opened = open(Kind::List, team, &key, &file).unwrap();
        assert_eq!(opened.content.as_slice(), b"{\"a\":1}");
        assert_eq!((opened.rev, opened.signer), (7, signer.public()));
        for at in 0..file.len() {
            let mut changed = file.clone();
            changed[at] ^= 1;
            assert!(open(Kind::List, team, &key, &changed).is_err(), "byte {at}");
        }
        for end in 0..file.len() {
            assert!(open(Kind::List, team, &key, &file[..end]).is_err());
        }
        let other = SecretKey::generate();
        assert!(matches!(
            open(Kind::List, team, &other, &file),
            Err(TeamError::WrongKey)
        ));
        assert!(matches!(
            open(Kind::List, Uuid::new_v4(), &key, &file),
            Err(TeamError::OtherTeam)
        ));
    }

    #[test]
    fn a_blob_cannot_change_its_signer() {
        // Someone who can read the list signs its content with a key of their own.
        let (team, key) = (Uuid::new_v4(), SecretKey::generate());
        let (admin, thief) = (SigningSeed::generate(), SigningSeed::generate());
        let file = seal(Kind::List, team, 1, &key, &admin, b"{}").unwrap();
        let mut signed = fields(Kind::List, team, 1, thief.public());
        signed.extend_from_slice(&file[HEADER..]);
        let mut forged = MAGIC.to_vec();
        forged.extend_from_slice(&signed[CONTEXT.len()..CONTEXT.len() + FIELDS]);
        forged.extend_from_slice(&thief.sign(&signed));
        forged.extend_from_slice(&file[HEADER..]);
        assert!(matches!(
            open(Kind::List, team, &key, &forged),
            Err(TeamError::WrongKey)
        ));
    }

    #[test]
    fn content_that_unpacks_to_too_much_is_refused() {
        let (team, key, signer) = (
            Uuid::new_v4(),
            SecretKey::generate(),
            SigningSeed::generate(),
        );
        let zeros = vec![b' '; MAX_CONTENT as usize + 1];
        let file = seal(Kind::List, team, 1, &key, &signer, &zeros).unwrap();
        assert!(file.len() < 1024 * 1024);
        assert!(open(Kind::List, team, &key, &file).is_err());
    }

    #[test]
    fn file_names_are_exact() {
        let id = RevId::of(12, b"x");
        assert_eq!(RevId::parse(&id.file_name()), Some(id));
        let name = id.file_name();
        for other in [
            name.to_uppercase(),
            name.replacen('0', "", 1),
            format!("{name}.tmp"),
            format!("a{name}"),
            "0000000012-zz.rrteam".into(),
        ] {
            assert_eq!(RevId::parse(&other), None, "{other}");
        }
    }
}
