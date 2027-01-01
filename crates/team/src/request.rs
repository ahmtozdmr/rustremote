//! What people without the right to change the list ask of its administrators:
//! to be let in, and changes they propose.
//!
//! A request is a signed and encrypted file in the person's own folder. It
//! changes nothing by itself; an administrator looks at it and saves the list
//! with it. That the request is there, or is gone, proves nothing: whoever may
//! write into the folder can do both.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::doc::{short, Member, TeamDoc, TeamNode, BASE_FORMAT, FORMAT};
use crate::edit::{Edit, KEEP_REQUEST};
use crate::error::{Result, TeamError};
use crate::keys::PublicKey;
use crate::record::{open, seal, Kind, RevId};
use crate::shared::{Keys, SealCard};
use crate::store::{Place, Store, StoreError};
use crate::sync::TeamList;

/// Changes in one proposal.
pub const MAX_EDITS: usize = 200;
const MAX_NOTE: usize = 1000;
/// Folders looked through, and new files read in one of them at a time.
const MAX_FOLDERS: usize = 1000;
const MAX_READS: usize = 50;
/// Clocks differ; more than a day ahead is no honest time.
const AHEAD: i64 = 24 * 60 * 60;

/// What somebody asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Wish {
    /// To be a member of the list.
    Join {
        /// Their name. Anybody can write any name: the code of the key has to be
        /// compared.
        name: String,
        /// Key for shared passwords.
        #[serde(default)]
        card: Option<SealCard>,
    },
    /// To change something.
    Propose {
        /// Why.
        #[serde(default)]
        note: String,
        /// The changes.
        edits: Vec<Edit>,
    },
}

impl Wish {
    /// The format an administrator's program needs to understand it.
    fn format(&self) -> u32 {
        match self {
            Self::Join { .. } => BASE_FORMAT,
            Self::Propose { edits, .. } => edits
                .iter()
                .flat_map(|edit| [&edit.before, &edit.after])
                .flatten()
                .map(TeamNode::format)
                .max()
                .unwrap_or(BASE_FORMAT),
        }
    }
}

/// A request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Version of the format needed to understand it.
    pub needs: u32,
    /// When it was made (Unix seconds, clock of the person).
    pub at: i64,
    /// What it asks for.
    #[serde(flatten)]
    pub wish: Wish,
}

/// A request that arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Received {
    /// Who signed it.
    pub from: PublicKey,
    /// The request.
    pub request: Request,
}

/// Requests in both directions, as one computer knows them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Requests {
    /// Those of others, as an administrator gets them.
    pub inbox: BTreeMap<RevId, Received>,
    /// One's own.
    pub sent: BTreeMap<RevId, Request>,
    /// Files that make no sense; not read again.
    refused: BTreeSet<RevId>,
}

fn fresh(at: i64, now: i64) -> bool {
    at + KEEP_REQUEST > now && at <= now + AHEAD
}

/// Read the content of a request file.
fn parse(from: PublicKey, json: &[u8]) -> Result<Request> {
    let mut request: Request = serde_json::from_slice(json)?;
    if request.needs > FORMAT {
        return Err(TeamError::Newer);
    }
    match &mut request.wish {
        Wish::Join { name, card } => {
            *name = short(name, 200);
            if name.is_empty() {
                return Err(TeamError::BadContent("name".into()));
            }
            if card.is_some_and(|card| !card.belongs_to(from)) {
                return Err(TeamError::BadSignature);
            }
        }
        Wish::Propose { note, edits } => {
            *note = note.chars().take(MAX_NOTE).collect();
            if edits.is_empty() || edits.len() > MAX_EDITS {
                return Err(TeamError::BadContent("changes".into()));
            }
            edits.iter_mut().for_each(Edit::clean);
        }
    }
    Ok(request)
}

impl TeamList {
    /// Sign and encrypt a request. Returns the name of the file, the file, and
    /// the list that remembers it as sent.
    pub fn ask(&self, me: &Keys, wish: Wish, now: i64) -> Result<(String, Vec<u8>, Self)> {
        let request = Request {
            needs: wish.format(),
            at: now,
            wish,
        };
        let json = Zeroizing::new(serde_json::to_vec(&request)?);
        let request = parse(me.public(), &json)?;
        let json = Zeroizing::new(serde_json::to_vec(&request)?);
        let time = u64::try_from(now).map_err(|_| TeamError::BadContent("time".into()))?;
        let file = seal(Kind::Request, self.id, time, &self.key, &me.sign, &json)?;
        let id = RevId::of(time, &file);
        let mut list = self.clone();
        list.requests.sent.insert(id, request);
        Ok((id.request_name(), file, list))
    }

    /// Read new requests. One that cannot be read now is tried again later;
    /// a missing folder is no error.
    pub async fn read_requests<S: Store>(&mut self, store: &S, now: i64) -> Result<()> {
        let folders = match store.list(&Place::Requests).await {
            Ok(folders) => folders,
            Err(StoreError::NotFound(_)) => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        let decided = self
            .doc()
            .map(|doc| doc.decided.clone())
            .unwrap_or_default();
        let inbox = &mut self.requests;
        for folder in folders.into_iter().filter(|f| f.is_dir).take(MAX_FOLDERS) {
            let place = Place::From(folder.name);
            // Somebody else's folder may be closed or just gone.
            let Ok(files) = store.list(&place).await else {
                continue;
            };
            let mut ids: Vec<RevId> = files
                .iter()
                .filter(|file| !file.is_dir)
                .filter_map(|file| RevId::parse_request(&file.name))
                .filter(|id| i64::try_from(id.rev).is_ok_and(|at| fresh(at, now)))
                .filter(|id| !decided.contains_key(id))
                .filter(|id| !inbox.inbox.contains_key(id) && !inbox.refused.contains(id))
                .collect();
            ids.sort_unstable_by(|a, b| b.cmp(a));
            for id in ids.into_iter().take(MAX_READS) {
                let Ok(file) = store.read(&place, &id.request_name()).await else {
                    continue;
                };
                if RevId::of(id.rev, &file) != id {
                    continue;
                }
                let read = open(Kind::Request, self.id, &self.key, &file).and_then(|opened| {
                    let request = parse(opened.signer, &opened.content)?;
                    if opened.rev != id.rev || u64::try_from(request.at) != Ok(id.rev) {
                        return Err(TeamError::NotAFile);
                    }
                    Ok(Received {
                        from: opened.signer,
                        request,
                    })
                });
                match read {
                    Ok(received) => {
                        inbox.inbox.insert(id, received);
                    }
                    Err(TeamError::Newer) => {}
                    Err(_) => {
                        inbox.refused.insert(id);
                    }
                }
            }
        }
        self.sweep_requests(now);
        Ok(())
    }

    /// Forget what is answered or too old.
    pub(crate) fn sweep_requests(&mut self, now: i64) {
        let (decided, members, cards) = match self.doc() {
            Some(doc) => (doc.decided.clone(), doc.members.clone(), doc.cards.clone()),
            None => Default::default(),
        };
        let old = |id: &RevId| i64::try_from(id.rev).is_ok_and(|at| !fresh(at, now));
        let admins = self.admins();
        self.requests.refused.retain(|id| !old(id));
        self.requests.sent.retain(|id, _| !old(id));
        self.requests.inbox.retain(|id, received| {
            let known = members.contains_key(&received.from)
                || admins.iter().any(|admin| admin.key == received.from);
            let settled = match received.request.wish {
                Wish::Join { card, .. } => {
                    known && (card.is_none() || cards.contains_key(&received.from))
                }
                Wish::Propose { .. } => false,
            };
            !old(id) && !decided.contains_key(id) && !settled
        });
    }

    /// Requests an administrator has to answer, the oldest first. Proposals of
    /// people who are not members are left out.
    pub fn open_requests(&self) -> Vec<(RevId, &Received)> {
        let Some(doc) = self.doc() else {
            return Vec::new();
        };
        let all = self.requests.inbox.iter();
        all.filter(|(id, _)| !doc.decided.contains_key(id))
            .filter(|(_, received)| match received.request.wish {
                Wish::Join { card, .. } => {
                    let new = card.is_some() && !doc.cards.contains_key(&received.from);
                    new || !doc.members.contains_key(&received.from)
                }
                Wish::Propose { .. } => doc.members.contains_key(&received.from),
            })
            .map(|(id, received)| (*id, received))
            .collect()
    }
}

impl TeamDoc {
    /// Answer `received`. Accepted, it is carried out: the person becomes a
    /// member, or the changes are made.
    pub fn answer(
        &mut self,
        id: RevId,
        received: &Received,
        ok: bool,
        by: &str,
        now: i64,
    ) -> Result<()> {
        if self.decided.contains_key(&id) {
            return Err(TeamError::Gone);
        }
        if ok {
            match &received.request.wish {
                Wish::Join { name, card } => {
                    let (name, since) = (name.clone(), now);
                    let made = Member { name, since };
                    self.members.entry(received.from).or_insert(made);
                    self.cards.extend(card.map(|card| (received.from, card)));
                }
                Wish::Propose { edits, .. } => {
                    for edit in edits {
                        self.apply(edit.clone(), by, now, false)?;
                    }
                }
            }
        }
        self.decide(id, ok, now);
        Ok(())
    }
}
