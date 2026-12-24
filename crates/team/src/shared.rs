//! Shared logins: passwords of accounts that exist once per device.
//!
//! Every login is in a group. The passwords of a group are encrypted with one
//! key, a *lock*, and that key is encrypted once for everybody who may use the
//! group ([HPKE](https://www.rfc-editor.org/rfc/rfc9180), X25519). A list says
//! who is in a group; [`TeamDoc::lock_up`] makes the locks fit whenever an
//! administrator saves. Whoever leaves a group never had the new lock, because
//! a lock is replaced and not taken back.
//!
//! The program does not show these passwords, but it needs them to log in. So
//! whoever may use a login can get at its password with enough effort.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem as _, OpModeR, OpModeS, Serializable as _};
use rustremote_core::{Inheritable, Protocol};
use rustremote_crypto::{decrypt, encrypt, SecretString};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::doc::{short, TeamDoc, TeamLogin, TeamNode, TeamNodeKind, MAX_NAME};
use crate::error::{Result, TeamError};
use crate::keys::{PublicKey, SecretKey, SigningSeed};
use crate::roster::Admin;

type Kem = X25519HkdfSha256;

const CARD: &[u8] = b"rustremote-team/v1/seal-key\0";
const LOCK: &[u8] = b"rustremote-team/v1/lock\0";
const PASSWORD: &[u8] = b"rustremote-team/v1/password\0";
/// Longest password.
const MAX_PASSWORD: usize = 1000;
/// The length of a password is only visible in steps of this size.
const PAD: usize = 64;
const MAX_GROUPS: usize = 1000;
const MAX_LOGINS: usize = 10_000;

/// Bytes written as Base64.
#[derive(Clone, PartialEq, Eq)]
pub struct Blob(Vec<u8>);

impl fmt::Debug for Blob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Blob({} bytes)", self.0.len())
    }
}

impl Serialize for Blob {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = STANDARD.decode(text);
        bytes
            .map(Self)
            .map_err(|_| serde::de::Error::custom("bad data"))
    }
}

/// The private key shared passwords are locked to. It never leaves the vault of
/// its owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SealSeed(SecretKey);

impl SealSeed {
    /// A new random key.
    pub fn generate() -> Self {
        Self(SecretKey::generate())
    }

    fn private(&self) -> Result<<Kem as hpke::Kem>::PrivateKey> {
        <Kem as hpke::Kem>::PrivateKey::from_bytes(self.0.as_bytes())
            .map_err(|_| TeamError::BadContent("key".into()))
    }

    /// The public half, signed by `owner`.
    pub fn card(&self, owner: &SigningSeed) -> Result<SealCard> {
        let public = Kem::sk_to_pk(&self.private()?).to_bytes();
        let key = PublicKey(public.into());
        Ok(SealCard {
            key,
            signature: owner.sign(&card_message(owner.public(), key)),
        })
    }
}

/// Everything secret that makes up a person in a team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    /// For signatures; who somebody is.
    pub sign: SigningSeed,
    /// For shared passwords.
    pub seal: SealSeed,
}

impl Keys {
    /// New random keys.
    pub fn generate() -> Self {
        Self {
            sign: SigningSeed::generate(),
            seal: SealSeed::generate(),
        }
    }

    /// Who this is.
    pub fn public(&self) -> PublicKey {
        self.sign.public()
    }

    /// The key others lock shared passwords to.
    pub fn card(&self) -> Result<SealCard> {
        self.seal.card(&self.sign)
    }
}

fn card_message(owner: PublicKey, key: PublicKey) -> Vec<u8> {
    [CARD, &owner.0, &key.0].concat()
}

/// The public key passwords are locked to for a person, signed by that person.
/// The code compared on the telephone is that of the signing key, so it covers
/// this one too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealCard {
    key: PublicKey,
    #[serde(with = "crate::keys::signature")]
    signature: [u8; 64],
}

impl SealCard {
    /// Whether `owner` made it.
    pub fn belongs_to(&self, owner: PublicKey) -> bool {
        owner.verifies(&card_message(owner, self.key), &self.signature)
    }
}

/// People who may use the same shared logins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Name, such as "iDRAC".
    pub name: String,
    /// The members in it. Administrators can use every group.
    #[serde(default)]
    pub members: BTreeSet<PublicKey>,
}

/// The key of a group, encrypted for everybody who may use it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    /// The group.
    pub group: Uuid,
    /// The encrypted key, by person.
    pub keys: BTreeMap<PublicKey, Blob>,
}

/// A login that several people use without seeing its password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedLogin {
    /// Group it is in.
    pub group: Uuid,
    /// Name, such as "iDRAC root".
    pub name: String,
    /// User name on the device.
    pub username: String,
    /// Another one for every password that is set.
    version: Uuid,
    /// When the password was set (Unix seconds).
    pub changed_at: i64,
    /// Name of the administrator who set it.
    pub changed_by: String,
    /// Lock the password is under.
    lock: Uuid,
    /// The encrypted password.
    sealed: Blob,
    /// People who may not use it any more but could have known this password.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub known_to: BTreeMap<PublicKey, String>,
    /// Name of an administrator who set another password at the same time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rival: Option<String>,
}

/// What an administrator writes into a shared login.
#[derive(Clone, Debug)]
pub struct SharedForm {
    /// Group it is in.
    pub group: Uuid,
    /// Name.
    pub name: String,
    /// User name on the device.
    pub username: String,
    /// New password; `None` = it stays.
    pub password: Option<SecretString>,
}

fn lock_info(list: Uuid, group: Uuid, lock: Uuid) -> Vec<u8> {
    [LOCK, list.as_bytes(), group.as_bytes(), lock.as_bytes()].concat()
}

/// Encrypt the key of a lock for one person.
fn wrap(info: &[u8], person: PublicKey, card: &SealCard, key: &SecretKey) -> Result<Blob> {
    let bad = |_| TeamError::BadContent("key of a person".into());
    let to = <Kem as hpke::Kem>::PublicKey::from_bytes(&card.key.0).map_err(bad)?;
    let (enc, sealed) = hpke::single_shot_seal::<AesGcm256, HkdfSha256, Kem>(
        &OpModeS::Base,
        &to,
        info,
        key.as_bytes(),
        &person.0,
    )
    .map_err(bad)?;
    Ok(Blob([enc.to_bytes().as_slice(), &sealed].concat()))
}

fn unwrap(info: &[u8], me: &Keys, blob: &Blob) -> Result<SecretKey> {
    let bad = |_| TeamError::WrongKey;
    let (enc, sealed) = blob
        .0
        .split_at_checked(<Kem as hpke::Kem>::EncappedKey::size())
        .ok_or(TeamError::WrongKey)?;
    let enc = <Kem as hpke::Kem>::EncappedKey::from_bytes(enc).map_err(bad)?;
    let key = hpke::single_shot_open::<AesGcm256, HkdfSha256, Kem>(
        &OpModeR::Base,
        &me.seal.private()?,
        &enc,
        info,
        sealed,
        &me.public().0,
    )
    .map_err(bad)?;
    let key = Zeroizing::new(key);
    <[u8; 32]>::try_from(key.as_slice())
        .map(SecretKey::from_bytes)
        .map_err(|_| TeamError::WrongKey)
}

fn password_data(list: Uuid, login: Uuid, version: Uuid, lock: Uuid) -> Vec<u8> {
    let ids = [list, login, version, lock];
    let mut out = PASSWORD.to_vec();
    ids.iter()
        .for_each(|id| out.extend_from_slice(id.as_bytes()));
    out
}

fn seal_password(key: &SecretKey, data: &[u8], password: &SecretString) -> Result<Blob> {
    let text = password.expose().as_bytes();
    let length = u16::try_from(text.len()).ok();
    let length = length.filter(|length| usize::from(*length) <= MAX_PASSWORD);
    let length = length.ok_or_else(|| TeamError::BadContent("password".into()))?;
    let mut plain = Zeroizing::new(vec![0; (2 + text.len()).next_multiple_of(PAD)]);
    plain[..2].copy_from_slice(&length.to_be_bytes());
    plain[2..2 + text.len()].copy_from_slice(text);
    Ok(Blob(encrypt(&key.cipher_key(), &plain, data)?))
}

fn open_password(key: &SecretKey, data: &[u8], sealed: &Blob) -> Result<SecretString> {
    let bad = || TeamError::BadContent("password".into());
    let plain = decrypt(&key.cipher_key(), &sealed.0, data)?;
    let (length, rest) = plain.split_first_chunk::<2>().ok_or_else(bad)?;
    let text = rest
        .get(..usize::from(u16::from_be_bytes(*length)))
        .ok_or_else(bad)?;
    let text = std::str::from_utf8(text).map_err(|_| bad())?;
    Ok(SecretString::new(text))
}

/// The place a login is sent to: address, port and protocol of a host.
type Target<'a> = (&'a str, Option<u16>, Option<Protocol>);

impl TeamDoc {
    /// Everybody who may use `group` and has a key: its members and the
    /// administrators.
    fn entitled(&self, admins: &[Admin], group: &Group) -> BTreeSet<PublicKey> {
        let all = admins.iter().map(|admin| admin.key);
        let all = all.chain(group.members.iter().copied());
        all.filter(|who| self.cards.contains_key(who)).collect()
    }

    fn name_of(&self, who: PublicKey) -> Option<String> {
        let member = self.members.get(&who).map(|member| member.name.clone());
        member.or_else(|| self.roster.name_of(who).map(str::to_owned))
    }

    /// The key of `lock`, if it is open to `me`.
    fn key_of(&self, list: Uuid, me: &Keys, lock: Uuid) -> Result<SecretKey> {
        let found = self.locks.get(&lock).ok_or(TeamError::WrongKey)?;
        let blob = found.keys.get(&me.public()).ok_or(TeamError::NoAccess)?;
        unwrap(&lock_info(list, found.group, lock), me, blob)
    }

    /// Whether `who` can use the login `id` right now.
    pub fn can_open(&self, who: PublicKey, id: Uuid) -> bool {
        let lock = self
            .shared
            .get(&id)
            .and_then(|login| self.locks.get(&login.lock));
        lock.is_some_and(|lock| lock.keys.contains_key(&who))
    }

    /// Password of the shared login `id`.
    pub fn open_shared(&self, list: Uuid, me: &Keys, id: Uuid) -> Result<SecretString> {
        let login = self.shared.get(&id).ok_or(TeamError::Gone)?;
        let key = self.key_of(list, me, login.lock)?;
        let data = password_data(list, id, login.version, login.lock);
        open_password(&key, &data, &login.sealed)
    }

    /// Add the shared login `id` or change it.
    pub fn put_shared(
        &mut self,
        list: Uuid,
        me: &Keys,
        id: Uuid,
        form: SharedForm,
        by: &str,
        now: i64,
    ) -> Result<()> {
        if !self.groups.contains_key(&form.group) {
            return Err(TeamError::Gone);
        }
        let (name, username) = (short(&form.name, MAX_NAME), short(&form.username, MAX_NAME));
        if name.is_empty() {
            return Err(TeamError::BadContent("name".into()));
        }
        // A domain account belongs to one person.
        if username.contains('\\') && !username.starts_with(".\\") {
            return Err(TeamError::DomainUser);
        }
        let old = self.shared.get(&id);
        let mut login = match (&form.password, old) {
            (Some(password), _) => {
                if password.expose().is_empty() {
                    return Err(TeamError::BadContent("password".into()));
                }
                // Under a lock of its own first; saving puts it under the one
                // of the group.
                let (lock, version, key) = (Uuid::new_v4(), Uuid::new_v4(), SecretKey::generate());
                let info = lock_info(list, form.group, lock);
                let mine = wrap(&info, me.public(), &me.card()?, &key)?;
                let made = Lock {
                    group: form.group,
                    keys: BTreeMap::from([(me.public(), mine)]),
                };
                let data = password_data(list, id, version, lock);
                let sealed = seal_password(&key, &data, password)?;
                self.locks.insert(lock, made);
                SharedLogin {
                    group: form.group,
                    name: String::new(),
                    username: String::new(),
                    version,
                    changed_at: now,
                    changed_by: by.to_owned(),
                    lock,
                    sealed,
                    known_to: BTreeMap::new(),
                    rival: None,
                }
            }
            (None, Some(old)) => old.clone(),
            (None, None) => return Err(TeamError::BadContent("password".into())),
        };
        (login.group, login.name, login.username) = (form.group, name, username);
        login.rival = None;
        self.shared.insert(id, login);
        self.check_shared()
    }

    /// Hosts and folders that name the shared login `id` themselves.
    pub fn users_of(&self, id: Uuid) -> Vec<Uuid> {
        let uses = |node: &TeamNode| node.login == Some(TeamLogin::Shared { login: id });
        let nodes = self.nodes.iter().filter(|(_, node)| uses(node));
        nodes.map(|(id, _)| *id).collect()
    }

    /// Remove a shared login that no host uses.
    pub fn remove_shared(&mut self, id: Uuid) -> Result<()> {
        if !self.users_of(id).is_empty() {
            return Err(TeamError::InUse);
        }
        self.shared.remove(&id).map(drop).ok_or(TeamError::Gone)
    }

    /// Add a group or rename it.
    pub fn put_group(&mut self, id: Uuid, name: &str) -> Result<()> {
        let name = short(name, MAX_NAME);
        if name.is_empty() {
            return Err(TeamError::BadContent("name".into()));
        }
        self.groups.entry(id).or_default().name = name;
        self.check_shared()
    }

    /// Remove an empty group.
    pub fn remove_group(&mut self, id: Uuid) -> Result<()> {
        if self.shared.values().any(|login| login.group == id) {
            return Err(TeamError::InUse);
        }
        self.groups.remove(&id).map(drop).ok_or(TeamError::Gone)
    }

    /// Say which groups a member is in.
    pub fn set_groups(&mut self, who: PublicKey, groups: &BTreeSet<Uuid>) -> Result<()> {
        if !self.members.contains_key(&who) || groups.iter().any(|id| !self.groups.contains_key(id))
        {
            return Err(TeamError::Gone);
        }
        for (id, group) in &mut self.groups {
            if groups.contains(id) {
                group.members.insert(who);
            } else {
                group.members.remove(&who);
            }
        }
        Ok(())
    }

    /// Whether the locks do not fit the groups: somebody has a key they should
    /// not have any more, or somebody lacks one. That happens when two
    /// administrators save at the same time; the next save puts it right.
    pub fn unfit(&self, list: Uuid) -> bool {
        let admins = self.roster.verify(list).unwrap_or_default();
        self.shared.values().any(|login| {
            let (Some(group), Some(lock)) =
                (self.groups.get(&login.group), self.locks.get(&login.lock))
            else {
                return true;
            };
            lock.group != login.group || !lock.keys.keys().eq(&self.entitled(&admins, group))
        })
    }

    /// Make the locks fit the groups. `before` is the state before the change,
    /// for the names of people who are gone. What `me` cannot open stays as it
    /// is; another administrator can.
    pub(crate) fn lock_up(
        &mut self,
        list: Uuid,
        me: &Keys,
        before: Option<&TeamDoc>,
    ) -> Result<()> {
        let admins = self.roster.verify(list)?;
        self.cards.insert(me.public(), me.card()?);
        let members = &self.members;
        let known = |who: &PublicKey| {
            members.contains_key(who) || admins.iter().any(|admin| admin.key == *who)
        };
        self.cards
            .retain(|who, card| known(who) && card.belongs_to(*who));
        for group in self.groups.values_mut() {
            group.members.retain(known);
        }
        for (id, group) in self.groups.clone() {
            self.lock_group(list, me, id, &self.entitled(&admins, &group), before)?;
        }
        let used: BTreeSet<Uuid> = self.shared.values().map(|login| login.lock).collect();
        self.locks.retain(|id, _| used.contains(id));
        Ok(())
    }

    fn lock_group(
        &mut self,
        list: Uuid,
        me: &Keys,
        group: Uuid,
        who: &BTreeSet<PublicKey>,
        before: Option<&TeamDoc>,
    ) -> Result<()> {
        let logins = self.shared.iter().filter(|(_, login)| login.group == group);
        let logins: Vec<(Uuid, Uuid)> = logins.map(|(id, login)| (*id, login.lock)).collect();
        if logins.is_empty() {
            return Ok(());
        }
        // A lock can stay if nobody has its key who should not have it.
        let uses = |lock: Uuid| logins.iter().filter(|(_, used)| *used == lock).count();
        let good = self.locks.iter().filter(|(_, lock)| {
            lock.group == group && lock.keys.keys().all(|person| who.contains(person))
        });
        let good = good
            .filter_map(|(id, _)| Some((*id, self.key_of(list, me, *id).ok()?)))
            .max_by_key(|(id, _)| (uses(*id), *id));
        let (lock, key) = good.unwrap_or_else(|| (Uuid::new_v4(), SecretKey::generate()));

        let mut moved = Vec::new();
        for (id, old) in &logins {
            if *old == lock {
                continue;
            }
            let Some(login) = self.shared.get(id) else {
                continue;
            };
            let Ok(password) = self.open_shared(list, me, *id) else {
                continue;
            };
            let data = password_data(list, *id, login.version, lock);
            let sealed = seal_password(&key, &data, &password)?;
            let had = self.locks.get(old).map(|lock| &lock.keys);
            let gone = had.into_iter().flatten().filter_map(|(person, _)| {
                let name = self
                    .name_of(*person)
                    .or_else(|| before.and_then(|doc| doc.name_of(*person)));
                (!who.contains(person)).then(|| (*person, name.unwrap_or_default()))
            });
            let gone: Vec<_> = gone.collect();
            moved.push((*id, sealed, gone));
        }
        for (id, sealed, gone) in moved {
            if let Some(login) = self.shared.get_mut(&id) {
                (login.lock, login.sealed) = (lock, sealed);
                login.known_to.extend(gone);
            }
        }
        for (id, _) in &logins {
            if let Some(login) = self.shared.get_mut(id) {
                login.known_to.retain(|person, _| !who.contains(person));
            }
        }
        let info = lock_info(list, group, lock);
        let entry = self.locks.entry(lock).or_insert_with(|| Lock {
            group,
            keys: BTreeMap::new(),
        });
        for person in who {
            if let (false, Some(card)) = (entry.keys.contains_key(person), self.cards.get(person)) {
                entry
                    .keys
                    .insert(*person, wrap(&info, *person, card, &key)?);
            }
        }
        Ok(())
    }

    /// Logins whose password `who` could have known, with their names.
    pub fn known_by(&self, who: PublicKey) -> Vec<Uuid> {
        let logins = self.shared.iter();
        logins
            .filter(|(id, login)| self.can_open(who, **id) || login.known_to.contains_key(&who))
            .map(|(id, _)| *id)
            .collect()
    }

    fn protocol_of(&self, id: Uuid) -> Option<Protocol> {
        let mut at = self.nodes.get(&id);
        for _ in 0..=self.nodes.len() {
            let node = at?;
            if let Inheritable::Value(protocol) = node.settings.protocol {
                return Some(protocol);
            }
            at = node.parent.and_then(|parent| self.nodes.get(&parent));
        }
        None
    }

    fn target(&self, id: Uuid) -> Option<Target<'_>> {
        match &self.nodes.get(&id)?.kind {
            TeamNodeKind::Host { host, port, .. } => Some((host, *port, self.protocol_of(id))),
            TeamNodeKind::Folder => None,
        }
    }

    /// Hosts of `after` that get a shared login they did not get here, or get
    /// it at another address. Whoever proposes such a change could collect the
    /// password with it, so the administrator is told.
    pub fn newly_sent(&self, after: &TeamDoc) -> Vec<(Uuid, Uuid)> {
        let shared = |doc: &TeamDoc, id: Uuid| match doc.login_of(id) {
            TeamLogin::Shared { login } => Some(login),
            _ => None,
        };
        let hosts = after.nodes.iter().filter(|(_, node)| !node.is_folder());
        hosts
            .filter_map(|(id, _)| Some((*id, shared(after, *id)?)))
            .filter(|(id, login)| {
                shared(self, *id) != Some(*login) || self.target(*id) != after.target(*id)
            })
            .collect()
    }

    /// Bring what was read into its form.
    pub(crate) fn clean_shared(&mut self) {
        for group in self.groups.values_mut() {
            group.name = short(&group.name, MAX_NAME);
        }
        for login in self.shared.values_mut() {
            for text in [&mut login.name, &mut login.username, &mut login.changed_by] {
                *text = short(text, MAX_NAME);
            }
            for name in login.known_to.values_mut().chain(&mut login.rival) {
                *name = short(name, MAX_NAME);
            }
        }
    }

    pub(crate) fn check_shared(&self) -> Result<()> {
        if self.groups.len() > MAX_GROUPS || self.shared.len() > MAX_LOGINS {
            return Err(TeamError::BadContent("too many logins".into()));
        }
        Ok(())
    }
}

impl SharedLogin {
    /// Which password it is; says nothing about the password itself.
    pub(crate) fn version(&self) -> Uuid {
        self.version
    }

    /// The same but for how it is locked.
    pub(crate) fn same(&self, other: &Self) -> bool {
        (self.group, &self.name, &self.username, self.version)
            == (other.group, &other.name, &other.username, other.version)
    }

    /// Take over how `other`, which has the same password, is locked.
    pub(crate) fn relock(&mut self, other: &Self) {
        (self.lock, self.sealed) = (other.lock, other.sealed.clone());
    }

    /// The lock the password is under.
    pub(crate) fn lock(&self) -> Uuid {
        self.lock
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Member;
    use crate::edit::tests::{host, node};
    use crate::merge::{merge, Side};
    use crate::roster::Roster;
    use crate::Edit;

    const LIST: Uuid = Uuid::from_u128(7);
    const IDRAC: Uuid = Uuid::from_u128(100);
    const STORAGE: Uuid = Uuid::from_u128(200);
    const ROOT: Uuid = Uuid::from_u128(101);
    const SAN: Uuid = Uuid::from_u128(201);

    fn form(group: Uuid, name: &str, password: Option<&str>) -> SharedForm {
        SharedForm {
            group,
            name: name.into(),
            username: "root".into(),
            password: password.map(SecretString::new),
        }
    }

    struct Team {
        doc: TeamDoc,
        admin: Keys,
        ali: Keys,
        veli: Keys,
    }

    impl Team {
        /// Two groups with a login each; Ali is in one of them, Veli in none.
        fn new() -> Self {
            let [admin, ali, veli] = std::array::from_fn(|_| Keys::generate());
            let mut doc = TeamDoc {
                roster: Roster::found(LIST, "Ahmet", &admin.sign),
                ..TeamDoc::default()
            };
            for (person, name) in [(&ali, "Ali"), (&veli, "Veli")] {
                let (name, since) = (name.to_owned(), 1);
                doc.members.insert(person.public(), Member { name, since });
                doc.cards.insert(person.public(), person.card().unwrap());
            }
            doc.put_group(IDRAC, "iDRAC").unwrap();
            doc.put_group(STORAGE, "Depolama").unwrap();
            for (group, id, password) in [(IDRAC, ROOT, "calvin"), (STORAGE, SAN, "san-1")] {
                let form = form(group, "login", Some(password));
                doc.put_shared(LIST, &admin, id, form, "Ahmet", 1).unwrap();
            }
            let mut team = Self {
                doc,
                admin,
                ali,
                veli,
            };
            team.groups(&team.ali.public(), &[IDRAC]);
            team.save();
            team
        }

        fn groups(&mut self, who: &PublicKey, groups: &[Uuid]) {
            let groups = groups.iter().copied().collect();
            self.doc.set_groups(*who, &groups).unwrap();
        }

        fn save(&mut self) {
            let before = self.doc.clone();
            save(&mut self.doc, &self.admin, &before);
        }
    }

    fn save(doc: &mut TeamDoc, me: &Keys, before: &TeamDoc) {
        doc.lock_up(LIST, me, Some(before)).unwrap();
        doc.check().unwrap();
    }

    /// What `who` can read of a login, with everything in the document tried.
    fn read(doc: &TeamDoc, who: &Keys, id: Uuid) -> Option<String> {
        let password = doc.open_shared(LIST, who, id).ok();
        assert_eq!(password.is_some(), doc.can_open(who.public(), id));
        password.map(|password| password.expose().to_owned())
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn only_the_group_can_open_a_password() {
        let team = Team::new();
        let (doc, ali, veli) = (&team.doc, &team.ali, &team.veli);
        assert_eq!(read(doc, &team.admin, ROOT), some("calvin"));
        assert_eq!(read(doc, &team.admin, SAN), some("san-1"));
        assert_eq!(read(doc, ali, ROOT), some("calvin"));
        assert_eq!(read(doc, ali, SAN), None);
        assert_eq!(read(doc, veli, ROOT), None);
        assert!(!doc.unfit(LIST));
        // The keys of others do not help either.
        let mixed = Keys {
            sign: ali.sign.clone(),
            seal: veli.seal.clone(),
        };
        assert!(doc.open_shared(LIST, &mixed, ROOT).is_err());
        assert!(doc.open_shared(Uuid::nil(), ali, ROOT).is_err());

        let json = serde_json::to_string(doc).unwrap();
        for text in ["calvin", &STANDARD.encode("calvin")] {
            assert!(!json.contains(text));
            assert!(!format!("{doc:?}").contains(text));
        }
        let again = TeamDoc::from_json(json.as_bytes()).unwrap();
        assert_eq!(read(&again, ali, ROOT), some("calvin"));
    }

    #[test]
    fn the_length_of_a_password_does_not_show() {
        let key = SecretKey::generate();
        let seal = |text: &str| seal_password(&key, b"x", &SecretString::new(text));
        let sizes = ["a", "0123456789", &"p".repeat(62)].map(|text| seal(text).unwrap().0.len());
        assert_eq!(sizes[0], sizes[1]);
        assert_eq!(sizes[0], sizes[2]);
        for text in ["", "şifre", &"ü".repeat(500)] {
            let sealed = seal(text).unwrap();
            assert_eq!(open_password(&key, b"x", &sealed).unwrap().expose(), text);
            assert!(open_password(&key, b"y", &sealed).is_err());
        }
        assert!(seal(&"p".repeat(MAX_PASSWORD + 1)).is_err());
    }

    #[test]
    fn who_leaves_a_group_does_not_get_new_passwords() {
        let mut team = Team::new();
        let (old, ali) = (team.doc.clone(), team.ali.public());
        assert_eq!(old.known_by(ali), [ROOT]);
        team.groups(&ali, &[]);
        team.save();
        assert_eq!(read(&team.doc, &team.ali, ROOT), None);
        assert_eq!(read(&team.doc, &team.admin, ROOT), some("calvin"));
        // Nor with the key Ali has kept.
        let kept = old.key_of(LIST, &team.ali, old.shared[&ROOT].lock).unwrap();
        let now = &team.doc.shared[&ROOT];
        let data = password_data(LIST, ROOT, now.version, now.lock);
        assert!(open_password(&kept, &data, &now.sealed).is_err());
        // The password is still the one Ali could have seen.
        assert_eq!(now.known_to[&ali], "Ali");
        assert_eq!(team.doc.known_by(ali), [ROOT]);

        let change = form(IDRAC, "login", Some("new"));
        let (doc, admin) = (&mut team.doc, &team.admin);
        doc.put_shared(LIST, admin, ROOT, change, "Ahmet", 2)
            .unwrap();
        team.save();
        assert!(team.doc.known_by(ali).is_empty());
        assert_eq!(read(&team.doc, &team.admin, ROOT), some("new"));
        // Back in the group, everything is open again.
        team.groups(&ali, &[IDRAC, STORAGE]);
        team.save();
        assert_eq!(read(&team.doc, &team.ali, ROOT), some("new"));
        assert_eq!(read(&team.doc, &team.ali, SAN), some("san-1"));
    }

    #[test]
    fn who_leaves_the_list_loses_everything() {
        let mut team = Team::new();
        let (ali, before) = (team.ali.public(), team.doc.clone());
        team.doc.members.remove(&ali);
        save(&mut team.doc, &team.admin, &before);
        assert_eq!(read(&team.doc, &team.ali, ROOT), None);
        assert_eq!(team.doc.shared[&ROOT].known_to[&ali], "Ali");
        assert!(!team.doc.cards.contains_key(&ali));
        assert!(!team.doc.groups[&IDRAC].members.contains(&ali));
        assert_eq!(team.doc.locks.len(), 2);
    }

    #[test]
    fn administrators_use_every_group() {
        let mut team = Team::new();
        let (veli, admin) = (team.veli.public(), &team.admin);
        team.doc
            .roster
            .add(LIST, veli, "Veli", &admin.sign)
            .unwrap();
        assert!(team.doc.unfit(LIST));
        team.save();
        assert_eq!(read(&team.doc, &team.veli, SAN), some("san-1"));
        // The new administrator can do the same work.
        let before = team.doc.clone();
        let first = team.admin.public();
        team.doc
            .roster
            .remove(LIST, first, &team.veli.sign)
            .unwrap();
        save(&mut team.doc, &team.veli, &before);
        assert_eq!(read(&team.doc, &team.admin, ROOT), None);
        assert_eq!(read(&team.doc, &team.ali, ROOT), some("calvin"));
        assert_eq!(team.doc.shared[&SAN].known_to[&first], "Ahmet");
    }

    #[test]
    fn a_login_can_move_to_another_group() {
        let mut team = Team::new();
        let (veli, ali) = (team.veli.public(), team.ali.public());
        team.groups(&veli, &[STORAGE]);
        let moved = form(STORAGE, "moved", None);
        let (doc, admin) = (&mut team.doc, &team.admin);
        doc.put_shared(LIST, admin, ROOT, moved, "Ahmet", 2)
            .unwrap();
        assert!(team.doc.unfit(LIST));
        team.save();
        assert_eq!(read(&team.doc, &team.veli, ROOT), some("calvin"));
        assert_eq!(read(&team.doc, &team.ali, ROOT), None);
        assert!(team.doc.shared[&ROOT].known_to.contains_key(&ali));
        assert_eq!(team.doc.locks.len(), 1);
    }

    #[test]
    fn what_is_used_stays() {
        let mut team = Team::new();
        let doc = &mut team.doc;
        assert!(matches!(doc.remove_group(IDRAC), Err(TeamError::InUse)));
        let mut web = host("web", None);
        web.login = Some(TeamLogin::Shared { login: ROOT });
        doc.nodes.insert(Uuid::from_u128(1), web);
        assert!(matches!(doc.remove_shared(ROOT), Err(TeamError::InUse)));
        doc.nodes.clear();
        doc.remove_shared(ROOT).unwrap();
        doc.remove_group(IDRAC).unwrap();
        team.save();
        assert_eq!(team.doc.locks.len(), 1);

        let (doc, admin) = (&mut team.doc, &team.admin);
        for user in ["FIRMA\\ahmet", "a\\b"] {
            let mut form = form(STORAGE, "x", Some("p"));
            form.username = user.into();
            let made = doc.put_shared(LIST, admin, ROOT, form, "A", 1);
            assert!(matches!(made, Err(TeamError::DomainUser)));
        }
        for bad in [
            form(STORAGE, "x", Some("")),
            form(STORAGE, "x", None),
            form(STORAGE, " ", Some("p")),
            form(IDRAC, "x", Some("p")),
        ] {
            assert!(doc.put_shared(LIST, admin, ROOT, bad, "A", 1).is_err());
        }
        assert!(!doc.shared.contains_key(&ROOT));
    }

    #[test]
    fn a_foreign_key_gets_nothing() {
        let mut team = Team::new();
        let (ali, before) = (team.ali.public(), team.doc.clone());
        // Somebody puts their own key in Ali's place.
        let thief = team.veli.card().unwrap();
        assert!(!thief.belongs_to(ali));
        team.doc.cards.insert(ali, thief);
        team.doc.locks.clear();
        team.doc.shared.clear();
        let new = form(IDRAC, "login", Some("new"));
        let (doc, admin) = (&mut team.doc, &team.admin);
        doc.put_shared(LIST, admin, ROOT, new, "Ahmet", 2).unwrap();
        save(&mut team.doc, &team.admin, &before);
        assert!(!team.doc.cards.contains_key(&ali));
        assert!(team.doc.groups[&IDRAC].members.contains(&ali));
        // Without a key there is nothing to put right.
        assert!(!team.doc.unfit(LIST));
        assert_eq!(read(&team.doc, &team.veli, ROOT), None);
        assert_eq!(read(&team.doc, &team.ali, ROOT), None);
    }

    #[test]
    fn who_comes_back_is_not_somebody_who_left() {
        let mut team = Team::new();
        let ali = team.ali.public();
        team.groups(&ali, &[]);
        team.save();
        assert!(team.doc.shared[&ROOT].known_to.contains_key(&ali));
        team.groups(&ali, &[IDRAC]);
        team.save();
        assert!(team.doc.shared[&ROOT].known_to.is_empty());
        assert_eq!(read(&team.doc, &team.ali, ROOT), some("calvin"));
    }

    #[test]
    fn two_who_leave_at_the_same_time_are_both_remembered() {
        let mut team = Team::new();
        let (ali, veli) = (team.ali.public(), team.veli.public());
        team.groups(&veli, &[IDRAC]);
        team.save();
        let base = &team.doc;
        let without = |who: PublicKey| {
            let mut doc = base.clone();
            doc.set_groups(who, &BTreeSet::new()).unwrap();
            save(&mut doc, &team.admin, base);
            doc
        };
        let (a, b) = (without(ali), without(veli));
        for (low, high) in [(&a, &b), (&b, &a)] {
            let mut doc = joined(Some(base), low, high);
            let before = doc.clone();
            save(&mut doc, &team.admin, &before);
            assert_eq!(read(&doc, &team.ali, ROOT), None);
            assert_eq!(read(&doc, &team.veli, ROOT), None);
            let known = &doc.shared[&ROOT].known_to;
            assert!(known.contains_key(&ali) && known.contains_key(&veli));
        }
    }

    fn joined(base: Option<&TeamDoc>, a: &TeamDoc, b: &TeamDoc) -> TeamDoc {
        let (low, high) = (Side { doc: a, by: "A" }, Side { doc: b, by: "B" });
        let doc = merge(base, low, high);
        doc.check().unwrap();
        doc
    }

    #[test]
    fn saves_at_the_same_time_keep_locks_and_people() {
        let team = Team::new();
        let (base, admin) = (&team.doc, &team.admin);
        let (ali, veli) = (team.ali.public(), team.veli.public());
        // One removes Ali, which replaces the lock; the other adds Veli and
        // changes a password under the old one.
        let mut a = base.clone();
        a.members.remove(&ali);
        save(&mut a, admin, base);
        let mut b = base.clone();
        b.set_groups(veli, &[IDRAC].into()).unwrap();
        let change = form(IDRAC, "login", Some("new"));
        b.put_shared(LIST, admin, ROOT, change, "B", 2).unwrap();
        save(&mut b, admin, base);

        for (low, high) in [(&a, &b), (&b, &a)] {
            let mut doc = joined(Some(base), low, high);
            assert_eq!(read(&doc, admin, ROOT), some("new"));
            assert!(!doc.members.contains_key(&ali));
            assert!(doc.shared[&ROOT].rival.is_none());
            assert!(doc.unfit(LIST));
            let before = doc.clone();
            save(&mut doc, admin, &before);
            assert!(!doc.unfit(LIST));
            assert_eq!(read(&doc, &team.ali, ROOT), None);
            assert_eq!(read(&doc, &team.veli, ROOT), some("new"));
            // Ali had the lock the new password was under for a while.
            assert!(doc.shared[&ROOT].known_to.contains_key(&ali));
        }
        // Without the common state nobody comes back into a group.
        assert!(joined(None, &a, &b).groups[&IDRAC].members.is_empty());
    }

    #[test]
    fn a_new_lock_stays_when_the_other_side_did_nothing_to_it() {
        let team = Team::new();
        let (base, admin) = (&team.doc, &team.admin);
        let mut a = base.clone();
        a.set_groups(team.ali.public(), &BTreeSet::new()).unwrap();
        save(&mut a, admin, base);
        let mut b = base.clone();
        b.nodes.insert(Uuid::from_u128(1), host("web", None));
        let renamed = form(IDRAC, "renamed", None);
        b.put_shared(LIST, admin, ROOT, renamed, "B", 2).unwrap();
        for (low, high) in [(&a, &b), (&b, &a)] {
            let doc = joined(Some(base), low, high);
            assert_eq!(read(&doc, &team.ali, ROOT), None);
            assert_eq!(read(&doc, admin, ROOT), some("calvin"));
            assert!(!doc.unfit(LIST));
            assert_eq!(doc.nodes.len(), 1);
            let login = &doc.shared[&ROOT];
            assert_eq!(login.name, "renamed");
            assert_eq!(login.known_to[&team.ali.public()], "Ali");
        }
    }

    #[test]
    fn two_new_passwords_are_a_question() {
        let team = Team::new();
        let (base, admin) = (&team.doc, &team.admin);
        let set = |password: &str| {
            let mut doc = base.clone();
            let change = form(IDRAC, "login", Some(password));
            doc.put_shared(LIST, admin, ROOT, change, "x", 2).unwrap();
            save(&mut doc, admin, base);
            doc
        };
        let (a, b) = (set("one"), set("two"));
        let mut doc = joined(Some(base), &a, &b);
        assert_eq!(read(&doc, admin, ROOT), some("two"));
        assert_eq!(doc.shared[&ROOT].rival.as_deref(), Some("A"));
        let right = form(IDRAC, "login", None);
        doc.put_shared(LIST, admin, ROOT, right, "x", 3).unwrap();
        assert_eq!(doc.shared[&ROOT].rival, None);

        // Deleted by one: a password the other has set is not lost, and its
        // group comes back with it.
        let mut gone = base.clone();
        gone.remove_shared(ROOT).unwrap();
        gone.remove_group(IDRAC).unwrap();
        save(&mut gone, admin, base);
        assert!(!joined(Some(base), &gone, base).shared.contains_key(&ROOT));
        let doc = joined(Some(base), &gone, &a);
        assert_eq!(read(&doc, admin, ROOT), some("one"));
        assert_eq!(doc.groups[&IDRAC].name, "iDRAC");
    }

    #[test]
    fn a_proposal_that_collects_a_password_is_named() {
        let mut doc = TeamDoc::default();
        let [folder, web, other] = [1, 2, 3].map(Uuid::from_u128);
        let mut rack = node("Rack", TeamNodeKind::Folder, None);
        rack.login = Some(TeamLogin::Shared { login: ROOT });
        doc.nodes.insert(folder, rack);
        doc.nodes.insert(web, host("web", Some(folder)));
        doc.nodes.insert(other, host("other", None));
        let after = |id: Uuid, change: &dyn Fn(&mut TeamNode)| {
            let mut next = doc.clone();
            let mut node = next.nodes.get(&id).cloned().unwrap_or(host("n", None));
            change(&mut node);
            let (before, after) = (None, Some(node));
            let edit = Edit { id, before, after };
            next.apply(edit, "x", 1, false).unwrap();
            doc.newly_sent(&next)
        };
        let to = |address: &str| TeamNodeKind::Host {
            host: address.into(),
            port: None,
            description: None,
        };
        assert!(after(web, &|n| n.name = "web2".into()).is_empty());
        assert_eq!(after(web, &|n| n.kind = to("evil")), [(web, ROOT)]);
        let telnet = Inheritable::Value(Protocol::Web);
        assert_eq!(
            after(web, &|n| n.settings.protocol = telnet.clone()),
            [(web, ROOT)]
        );
        assert_eq!(after(other, &|n| n.parent = Some(folder)), [(other, ROOT)]);
        assert!(after(other, &|n| n.kind = to("evil")).is_empty());
        let new = Uuid::from_u128(9);
        assert_eq!(after(new, &|n| n.parent = Some(folder)), [(new, ROOT)]);
        let san = Some(TeamLogin::Shared { login: SAN });
        assert_eq!(after(folder, &|n| n.login = san.clone()), [(web, SAN)]);
    }
}
