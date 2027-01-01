//! Reports about which hosts of a list somebody opened, if the list asks for
//! them. The person's own program writes them into the person's own folder: who
//! wants to can leave them out. They inform, they do not prove anything.

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::doc::{short, BASE_FORMAT, FORMAT, MAX_NAME};
use crate::error::{Result, TeamError};
use crate::keys::PublicKey;
use crate::record::{open, seal, Kind, RevId};
use crate::shared::Keys;
use crate::store::{Place, Store, StoreError};
use crate::sync::TeamList;

/// Connections in one report.
pub const MAX_USES: usize = 5000;
const MAX_FOLDERS: usize = 1000;

/// A connection to a host of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    /// The host.
    pub node: Uuid,
    /// Its name at that time.
    pub name: String,
    /// When (Unix seconds, clock of the person).
    pub at: i64,
}

#[derive(Serialize, Deserialize)]
struct Report {
    needs: u32,
    uses: Vec<Use>,
}

impl TeamList {
    /// Sign and encrypt a report. Returns the name of the file and the file.
    pub fn report(&self, me: &Keys, mut uses: Vec<Use>, now: i64) -> Result<(String, Vec<u8>)> {
        uses.truncate(MAX_USES);
        let needs = BASE_FORMAT;
        let json = Zeroizing::new(serde_json::to_vec(&Report { needs, uses })?);
        let time = u64::try_from(now).map_err(|_| TeamError::BadContent("time".into()))?;
        let file = seal(Kind::Usage, self.id, time, &self.key, &me.sign, &json)?;
        Ok((RevId::of(time, &file).usage_name(), file))
    }

    /// The connections since `since` that members and administrators have
    /// reported, the latest first. At most `files` reports are read, the newest
    /// ones; the second value says whether there are more.
    pub async fn read_reports<S: Store>(
        &self,
        store: &S,
        since: i64,
        files: usize,
    ) -> Result<(Vec<(PublicKey, Use)>, bool)> {
        let folders = match store.list(&Place::Requests).await {
            Ok(folders) => folders,
            Err(StoreError::NotFound(_)) => return Ok((Vec::new(), false)),
            Err(err) => return Err(err.into()),
        };
        let mut found: Vec<(RevId, Place)> = Vec::new();
        for folder in folders.into_iter().filter(|f| f.is_dir).take(MAX_FOLDERS) {
            let place = Place::From(folder.name);
            // A closed folder must not hide the others.
            let entries = store.list(&place).await.unwrap_or_default();
            let ids = entries
                .iter()
                .filter_map(|entry| RevId::parse_usage(&entry.name))
                // Written after what it reports.
                .filter(|id| i64::try_from(id.rev).is_ok_and(|at| at >= since));
            found.extend(ids.map(|id| (id, place.clone())));
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        let more = found.len() > files;
        let mut out: Vec<(PublicKey, Use)> = Vec::new();
        for (id, place) in found.into_iter().take(files) {
            let Ok(file) = store.read(&place, &id.usage_name()).await else {
                continue;
            };
            let Ok((from, uses)) = self.open_report(id, &file) else {
                continue;
            };
            out.extend(
                uses.into_iter()
                    .filter(|used| used.at >= since)
                    .map(|used| (from, used)),
            );
        }
        out.sort_by_key(|(_, used)| std::cmp::Reverse(used.at));
        out.dedup();
        Ok((out, more))
    }

    fn open_report(&self, id: RevId, file: &[u8]) -> Result<(PublicKey, Vec<Use>)> {
        if RevId::of(id.rev, file) != id {
            return Err(TeamError::NotAFile);
        }
        let opened = open(Kind::Usage, self.id, &self.key, file)?;
        let member = |doc: &crate::TeamDoc| doc.members.contains_key(&opened.signer);
        if opened.rev != id.rev || !(self.doc().is_some_and(member) || self.is_admin(opened.signer))
        {
            return Err(TeamError::BadSignature);
        }
        let mut report: Report = serde_json::from_slice(&opened.content)?;
        if report.needs > FORMAT {
            return Err(TeamError::Newer);
        }
        report.uses.truncate(MAX_USES);
        for used in &mut report.uses {
            used.name = short(&used.name, MAX_NAME);
        }
        Ok((opened.signer, report.uses))
    }
}
