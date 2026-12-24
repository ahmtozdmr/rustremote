//! A second key for the administrators' work, kept in a file for the day the
//! computer of the only administrator is lost.
//!
//! It is a person of its own in the list, not a copy of somebody's key: it can
//! be removed like any administrator, and what it signs carries its name. The
//! file holds what an invitation holds as well, so that it is all somebody
//! needs who has nothing else left. Whoever has the file *and* its code can do
//! everything an administrator can. Hence the long code, and hence it is not
//! part of the ordinary backup of the vault.

use rustremote_crypto::{KdfParams, SecretString};
use serde::{Deserialize, Serialize};

use crate::coded;
use crate::doc::{short, MAX_NAME};
use crate::error::Result;
use crate::invite::Invite;
use crate::shared::Keys;
use crate::sync::TeamList;

const MAGIC: &[u8; 8] = b"RRSPARE1";
/// 120 random bits, as many as in the recovery code of the vault.
const CODE_CHARS: usize = 24;
/// The name of a spare key starts with it. The chain of administrators has no
/// other place for a remark that older versions would keep.
const MARK: char = '\u{1f511}';

/// Whether an administrator of this name is a spare key.
pub(crate) fn is_spare(name: &str) -> bool {
    name.starts_with(MARK)
}

/// `name` for a person: without the mark of a spare key.
pub(crate) fn person(name: &str) -> String {
    let name = name.trim_start_matches(|c: char| c == MARK || c.is_whitespace());
    short(name, MAX_NAME)
}

/// Content of the file.
#[derive(Clone, Serialize, Deserialize)]
pub struct Spare {
    /// Where the list is and how it is read.
    pub invite: Invite,
    /// The key.
    pub keys: Keys,
    /// Its name in the list.
    pub name: String,
}

impl Spare {
    /// A new key for `list`. It counts once an administrator has added it, see
    /// [`TeamList::add_spare`].
    pub fn of(list: &TeamList, name: &str) -> Result<Self> {
        Ok(Self {
            invite: Invite::to(list)?,
            keys: Keys::generate(),
            name: format!("{MARK} {}", person(name)),
        })
    }

    /// Encrypt it; the code is needed to open it.
    pub fn seal(&self) -> Result<(Vec<u8>, SecretString)> {
        self.seal_with(KdfParams::generate())
    }

    /// [`Spare::seal`] with explicit costs (fast tests).
    pub fn seal_with(&self, params: KdfParams) -> Result<(Vec<u8>, SecretString)> {
        let code = coded::new_code(CODE_CHARS);
        Ok((coded::seal(MAGIC, self, &code, &params)?, code))
    }

    /// Open the file with its code.
    pub fn open(file: &[u8], code: &SecretString) -> Result<Self> {
        coded::open(MAGIC, file, code)
    }
}

#[cfg(test)]
mod tests {
    use rustremote_crypto::{KdfParams, SecretString};

    use super::*;
    use crate::sync::Location;
    use crate::TeamError;

    fn list() -> TeamList {
        let location = Location::Folder {
            path: "Z:\\liste-klasoru".into(),
        };
        let admin = Keys::generate();
        let (list, _, _) =
            TeamList::found("Network", "A", &admin, location, 5, |_| Ok(())).unwrap();
        list
    }

    #[test]
    fn a_spare_key_opens_only_with_its_code() {
        let list = list();
        let spare = Spare::of(&list, "Spare key (A, 24.12.2026)").unwrap();
        let fast = || KdfParams::with_costs(1024, 1, 1, [3; 16]);
        let (file, code) = spare.seal_with(fast()).unwrap();
        // 120 random bits: the file may lie on a stick for years.
        assert_eq!(code.expose().replace('-', "").len(), 24);
        for hidden in [&b"Network"[..], b"klasoru", b"Spare", b"sign"] {
            assert!(!file.windows(hidden.len()).any(|part| part == hidden));
        }
        let opened = Spare::open(&file, &code).unwrap();
        assert_eq!((opened.invite.team, opened.invite.min_rev), (list.id, 1));
        assert_eq!((&opened.keys, &opened.name), (&spare.keys, &spare.name));
        assert!(matches!(
            Spare::open(&file, &SecretString::new("AAAA-AAAA-AAAA-AAAA-AAAA-AAAA")),
            Err(TeamError::WrongCode)
        ));
        let mut changed = file.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(Spare::open(&changed, &code).is_err());
        // Neither of the two files passes for the other.
        assert!(matches!(
            Invite::open(&file, &code),
            Err(TeamError::NotAFile)
        ));
        let (invite, code) = Invite::to(&list).unwrap().seal_with(fast()).unwrap();
        assert!(matches!(
            Spare::open(&invite, &code),
            Err(TeamError::NotAFile)
        ));
        let mut disguised = invite.clone();
        disguised[..8].copy_from_slice(&file[..8]);
        assert!(matches!(
            Spare::open(&disguised, &code),
            Err(TeamError::WrongCode)
        ));
    }

    #[test]
    fn only_a_spare_key_looks_like_one() {
        let spare = Spare::of(&list(), "  Spare\nkey ").unwrap();
        assert!(is_spare(&spare.name));
        assert_eq!(person(&spare.name), "Spare key");
        assert_eq!(person("Ahmet \u{1f511}"), "Ahmet \u{1f511}");
        assert!(!is_spare("Ahmet"));
        // Twice, so that nothing is left after taking one away.
        assert!(!is_spare(&person("\u{1f511}\u{1f511} Ahmet")));
    }
}
