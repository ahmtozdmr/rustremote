//! Which team hosts this person opened, until it is reported. Kept only for
//! lists whose rules ask for it.

use std::collections::BTreeMap;

use rustremote_core::NodeId;
use rustremote_storage::Vault;
use rustremote_team::usage::MAX_USES;
use rustremote_team::{TeamDoc, Use};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::team::{identity, FullTree};

/// `app_kv` key: list -> host and time. Ids only.
const USES_KV: &str = "team_uses";
/// A report is written once its oldest entry is this old, so that there are a
/// few files a day and not one for every connection.
const WAIT: i64 = 6 * 60 * 60;

type Waiting = BTreeMap<Uuid, Vec<(Uuid, i64)>>;

fn load(vault: &Vault) -> AppResult<Waiting> {
    let json = vault.get_value(USES_KV)?;
    Ok(json
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

fn save(vault: &Vault, waiting: &Waiting) -> AppResult<()> {
    let json = serde_json::to_string(waiting).map_err(|_| AppError::Invalid("uses".into()))?;
    Ok(vault.set_value(USES_KV, &json)?)
}

/// Remember that the team host `id` was opened, if its list wants to know.
pub fn note(vault: &Vault, tree: &FullTree, id: NodeId, now: i64) -> AppResult<()> {
    let list = tree.team_host(id).and_then(|host| tree.list(host.list));
    let Some((list, doc)) = list.and_then(|list| Some((list, list.doc()?))) else {
        return Ok(());
    };
    let Some(me) = identity(vault)?.filter(|_| doc.policy.usage_log) else {
        return Ok(());
    };
    // The administrators do not know anybody else.
    if !doc.members.contains_key(&me.public()) && !list.is_admin(me.public()) {
        return Ok(());
    }
    let mut waiting = load(vault)?;
    let uses = waiting.entry(list.id).or_default();
    uses.push((id.0, now));
    if uses.len() > MAX_USES {
        uses.remove(0);
    }
    save(vault, &waiting)
}

/// What is to be reported for the list `id` now; empty while there is time.
pub fn due(vault: &Vault, id: Uuid, now: i64) -> AppResult<Vec<(Uuid, i64)>> {
    let uses = load(vault)?.remove(&id).unwrap_or_default();
    let oldest = uses.iter().map(|(_, at)| *at).min();
    let old = oldest.is_some_and(|at| at + WAIT <= now || at > now);
    Ok(if old { uses } else { Vec::new() })
}

/// Give the hosts their names.
pub fn named(doc: &TeamDoc, uses: &[(Uuid, i64)]) -> Vec<Use> {
    let name = |id: &Uuid| {
        let node = doc.nodes.get(id);
        let node = node.or_else(|| doc.trash.get(id).map(|old| &old.node));
        node.map_or(String::new(), |node| node.name.clone())
    };
    uses.iter()
        .map(|(node, at)| Use {
            node: *node,
            name: name(node),
            at: *at,
        })
        .collect()
}

/// Forget what was reported.
pub fn reported(vault: &Vault, id: Uuid, uses: &[(Uuid, i64)]) -> AppResult<()> {
    let mut waiting = load(vault)?;
    if let Some(known) = waiting.get_mut(&id) {
        known.retain(|one| !uses.contains(one));
        if known.is_empty() {
            waiting.remove(&id);
        }
    }
    save(vault, &waiting)
}

/// Forget everything about a list.
pub fn forget(vault: &Vault, id: Uuid) -> AppResult<()> {
    let mut waiting = load(vault)?;
    if waiting.remove(&id).is_none() {
        return Ok(());
    }
    save(vault, &waiting)
}
