//! The file a new colleague opens: where the list is, the key to read it and
//! what is needed to recognise its administrators. It holds no password of any
//! device, but whoever has it and the folder can read the list. It is therefore
//! encrypted with a code that is told in another way than the file.

use rustremote_crypto::{decrypt, derive_master_key, encrypt, KdfParams, MasterKey, SecretString};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{Result, TeamError};
use crate::keys::SecretKey;
use crate::roster::RosterPin;
use crate::sync::{Location, TeamList};

const MAGIC: &[u8; 8] = b"RRINVIT1";
/// 60 random bits, behind Argon2id.
const CODE_CHARS: usize = 12;
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Largest invitation that is read.
pub const MAX_INVITE: usize = 1024 * 1024;

/// Content of an invitation.
#[derive(Clone, Serialize, Deserialize)]
pub struct Invite {
    /// Id of the list.
    pub team: Uuid,
    /// Its name.
    pub name: String,
    /// Key the list is encrypted with.
    pub key: SecretKey,
    /// Where the list is, as the administrator sees it.
    pub location: Location,
    /// The administrators known when the invitation was made.
    pub pin: RosterPin,
    /// Newest revision at that time: nothing older is accepted.
    pub min_rev: u64,
}

/// A code as it is shown: `ABCD-EFGH-JKMN`.
fn new_code() -> SecretString {
    let random = MasterKey::generate();
    let mut code = String::new();
    for (i, byte) in random.as_bytes().iter().take(CODE_CHARS).enumerate() {
        if i > 0 && i % 4 == 0 {
            code.push('-');
        }
        code.push(char::from(CODE_ALPHABET[usize::from(byte & 0x1f)]));
    }
    SecretString::new(code)
}

/// The code without what people change when they type it.
fn typed(code: &SecretString) -> SecretString {
    let text = code.expose().chars().filter(char::is_ascii_alphanumeric);
    let text = text.map(|c| match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    });
    SecretString::new(text.collect::<String>())
}

impl Invite {
    /// The invitation to `list`.
    pub fn to(list: &TeamList) -> Result<Self> {
        let roster = list.roster();
        if roster.is_empty() {
            return Err(TeamError::NothingUsable);
        }
        Ok(Self {
            team: list.id,
            name: list.name().to_owned(),
            key: list.key.clone(),
            location: list.location.clone(),
            pin: roster.pin(list.id),
            min_rev: list.rev(),
        })
    }

    /// Encrypt the invitation; the code is needed to open it.
    pub fn seal(&self) -> Result<(Vec<u8>, SecretString)> {
        self.seal_with(KdfParams::generate())
    }

    /// [`Invite::seal`] with explicit costs (fast tests).
    pub fn seal_with(&self, params: KdfParams) -> Result<(Vec<u8>, SecretString)> {
        let code = new_code();
        let key = derive_master_key(&typed(&code), &params)?;
        let head = serde_json::to_vec(&params)?;
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&(head.len() as u32).to_le_bytes());
        file.extend_from_slice(&head);
        let content = Zeroizing::new(serde_json::to_vec(self)?);
        let blob = encrypt(&key, &content, &file)?;
        file.extend_from_slice(&blob);
        Ok((file, code))
    }

    /// Open an invitation with its code.
    pub fn open(file: &[u8], code: &SecretString) -> Result<Self> {
        let start = MAGIC.len() + 4;
        if file.len() > MAX_INVITE || file.len() < start || !file.starts_with(MAGIC) {
            return Err(TeamError::NotAFile);
        }
        let len = file[MAGIC.len()..start]
            .iter()
            .rev()
            .fold(0usize, |sum, byte| sum << 8 | usize::from(*byte));
        let end = start.saturating_add(len);
        if len > 4096 || end > file.len() {
            return Err(TeamError::NotAFile);
        }
        let params: KdfParams =
            serde_json::from_slice(&file[start..end]).map_err(|_| TeamError::NotAFile)?;
        // A file must not be able to use up the memory of the computer.
        if params.m_cost_kib > 1024 * 1024 || params.t_cost > 20 || params.p_cost > 16 {
            return Err(TeamError::NotAFile);
        }
        let key = derive_master_key(&typed(code), &params)?;
        let content =
            decrypt(&key, &file[end..], &file[..end]).map_err(|_| TeamError::WrongCode)?;
        Ok(serde_json::from_slice(&content)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::SigningSeed;

    #[test]
    fn an_invitation_opens_only_with_its_code() {
        let admin = SigningSeed::generate();
        let location = Location::Folder {
            path: "Z:\\liste-klasoru".into(),
        };
        let (list, _, _) =
            TeamList::found("Network", "A", &admin, location, 5, |_| Ok(())).unwrap();
        let invite = Invite::to(&list).unwrap();
        let fast = KdfParams::with_costs(1024, 1, 1, [3; 16]);
        let (file, code) = invite.seal_with(fast).unwrap();
        assert!(!file.windows(7).any(|w| w == b"Network" || w == b"klasoru"));
        let sloppy = code
            .expose()
            .to_lowercase()
            .replace('-', " ")
            .replace('0', "o");
        let opened = Invite::open(&file, &SecretString::new(sloppy)).unwrap();
        assert_eq!((opened.team, opened.min_rev), (list.id, 1));
        assert_eq!(opened.key, list.key);
        assert!(matches!(
            Invite::open(&file, &SecretString::new("AAAA-AAAA-AAAA")),
            Err(TeamError::WrongCode)
        ));
        for end in 0..file.len() {
            assert!(Invite::open(&file[..end], &code).is_err());
        }
        let mut changed = file.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(Invite::open(&changed, &code).is_err());
    }
}
