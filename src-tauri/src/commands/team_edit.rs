//! Changing a team list: as an administrator directly, as a member with a
//! proposal an administrator looks at.
//!
//! Every change starts with a look at the store, so that it is made on the
//! newest state, and is a new file there. Nothing is stored on this computer
//! before that file is written.

use std::collections::BTreeSet;

use rustremote_core::{NodeId, Settings};
use rustremote_storage::Vault;
use rustremote_team::{
    Conflict, Edit, Happened, Past, Place, Policy, PublicKey, Received, RevId, Store as _, TeamDoc,
    TeamError, TeamList, TeamLogin, TeamNode, TeamNodeKind, Wish,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::commands::node::{
    check_ip, check_management, parent_resolved, CredentialState, NodeDetail,
};
use crate::commands::team::{keep, now, parse_list, state_of, TeamStateDto};
use crate::commands::team_shared::{group_dtos, group_ids, shared_dtos, GroupDto, SharedDto};
use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::team::script::server_script;
use crate::team::store::{request_folder, AnyStore, SftpLogin};
use crate::team::{full_tree, identity, load_list, need_identity, sftp_login, Identity};

/// Revisions shown as history.
const HISTORY: usize = 30;
/// Longest time a member can go without a look at the store.
const MAX_OFFLINE_DAYS: u32 = 365;
/// Changes named for each of them.
const NAMED: usize = 6;

/// File of a change, the list after it, and what the change returned.
type Made<T> = Result<(String, Vec<u8>, TeamList, T), TeamError>;

pub(crate) fn uuid(raw: &str) -> AppResult<Uuid> {
    parse_id(raw).map(|id| id.0)
}

fn uuids(raw: &[String]) -> AppResult<Vec<Uuid>> {
    raw.iter().map(|id| uuid(id)).collect()
}

/// Folder in a list: the list itself is the top.
fn folder(raw: Option<&str>, list: Uuid) -> AppResult<Option<Uuid>> {
    let id = raw.map(uuid).transpose()?;
    Ok(id.filter(|id| *id != list))
}

fn rev(raw: &str) -> AppResult<RevId> {
    Ok(raw.parse::<RevId>()?)
}

/// The list as this computer knows it, with what is needed to change it.
struct Mine {
    list: TeamList,
    login: Option<SftpLogin>,
    me: Identity,
}

fn mine(vault: &Vault, id: Uuid) -> AppResult<Mine> {
    Ok(Mine {
        list: load_list(vault, id)?,
        login: sftp_login(vault, id)?,
        me: identity(vault)?.ok_or(TeamError::NotAdmin)?,
    })
}

/// Change the list `id` as an administrator: bring it up to date, make the
/// change and add the new file. After a refused change the newer state is kept,
/// so that the person sees what has happened.
pub(crate) async fn change<T>(
    state: &AppState,
    id: Uuid,
    make: impl FnOnce(&TeamList, &Identity) -> Made<T>,
) -> AppResult<T> {
    let _one = state.team_guard().lock().await;
    let Mine {
        mut list,
        login,
        me,
    } = with_vault(state.vault_slot(), move |vault| mine(vault, id)).await?;
    let store = AnyStore::open(&list.location, login).await?;
    let result = async {
        list.refresh(&store, now()).await?;
        let made = async {
            let (name, file, next, out) = make(&list, &me)?;
            store.add(&Place::List, &name, &file).await?;
            Ok::<_, TeamError>((next, out))
        }
        .await;
        Ok::<_, TeamError>(match made {
            Ok((next, out)) => (next, Ok(out)),
            Err(err) => (list, Err(err)),
        })
    }
    .await;
    store.close().await;
    let (list, out) = result?;
    keep(list, None, state).await?;
    Ok(out?)
}

/// Change only the content.
pub(crate) async fn edit<T>(
    state: &AppState,
    id: Uuid,
    make: impl FnOnce(&mut TeamDoc, &str, i64) -> Result<T, TeamError>,
) -> AppResult<T> {
    change(state, id, |list, me| {
        let at = now();
        list.edit(&me.keys, at, |doc| make(doc, &me.name, at))
    })
    .await
}

/// Send a request to the administrators.
async fn ask(state: &AppState, id: Uuid, wish: Wish) -> AppResult<()> {
    let _one = state.team_guard().lock().await;
    let Mine { list, login, me } =
        with_vault(state.vault_slot(), move |vault| mine(vault, id)).await?;
    let (name, file, next) = list.ask(&me.keys, wish, now())?;
    let place = Place::From(request_folder(login.as_ref(), &me.public().code()));
    let store = AnyStore::open(&list.location, login).await?;
    let sent = async {
        store.prepare(&place).await?;
        store.add(&place, &name, &file).await
    }
    .await;
    store.close().await;
    sent?;
    // Problems of the last look at the list are not over with this.
    with_vault(state.vault_slot(), move |vault| {
        crate::team::save_list(vault, &next)
    })
    .await
}

/// A folder or host of a list for the editor.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamNodeDto {
    /// What the editor of personal hosts shows as well.
    detail: NodeDetail,
    /// Own choice of login; `None` = that of the folder.
    login: Option<TeamLogin>,
    /// The login the folder gives.
    folder_login: TeamLogin,
    /// The node as it is, to be sent back with the change.
    before: Option<TeamNode>,
    /// Domains this person has a login for, as suggestions.
    domains: Vec<String>,
    /// The shared logins of the list.
    shared: Vec<SharedDto>,
}

/// A folder or host of a list, or with `parent` an empty one to fill in.
#[tauri::command]
pub async fn team_node_get(
    list: String,
    id: Option<String>,
    parent: Option<String>,
    is_folder: bool,
    state: State<'_, AppState>,
) -> AppResult<TeamNodeDto> {
    let list = parse_list(&list)?;
    let id = id.as_deref().map(uuid).transpose()?;
    let parent = folder(parent.as_deref(), list)?;
    with_vault(state.vault_slot(), move |vault| {
        let known = load_list(vault, list)?;
        let doc = known.doc().ok_or(TeamError::NothingUsable)?;
        let before = match id {
            Some(id) => Some(doc.nodes.get(&id).cloned().ok_or(TeamError::Gone)?),
            None => None,
        };
        let parent = before.as_ref().map_or(parent, |node| node.parent);
        let full = full_tree(vault)?;
        let at = NodeId(parent.unwrap_or(list));
        let folder_login = parent.map_or_else(TeamLogin::default, |parent| doc.login_of(parent));
        let (host, port, description) = match before.as_ref().map(|node| &node.kind) {
            Some(TeamNodeKind::Host {
                host,
                port,
                description,
            }) => (host.clone(), *port, description.clone().unwrap_or_default()),
            _ => (String::new(), None, String::new()),
        };
        let node = before.as_ref();
        let detail = NodeDetail {
            id: id.map(|id| id.to_string()),
            name: node.map_or(String::new(), |node| node.name.clone()),
            is_folder: node.map_or(is_folder, TeamNode::is_folder),
            host,
            port,
            description,
            settings: node.map_or_else(Settings::default, |node| node.settings.clone()),
            inherited: parent_resolved(&full, Some(at))?,
            has_own_password: false,
            credential_state: CredentialState::None,
            login: None,
            icon: node.and_then(|node| node.icon.clone()),
            tags: node.map(|node| node.tags.clone()).unwrap_or_default(),
            inherited_tags: full.effective_tags(at)?,
        };
        let mut domains: Vec<String> = vault
            .domain_credentials()?
            .iter()
            .flat_map(|entry| entry.names.iter().take(1).cloned())
            .collect();
        domains.sort();
        domains.dedup();
        Ok(TeamNodeDto {
            detail,
            login: before.as_ref().and_then(|node| node.login.clone()),
            folder_login,
            before,
            domains,
            shared: shared_dtos(&known, None),
        })
    })
    .await
}

/// What the editor sends.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamNodeInput {
    name: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    description: String,
    settings: Settings,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    login: Option<TeamLogin>,
}

impl TeamNodeInput {
    fn into_node(self, is_folder: bool, parent: Option<Uuid>) -> AppResult<TeamNode> {
        let mut settings = self.settings;
        check_management(&mut settings)?;
        let host = self.host.trim().to_owned();
        if !is_folder && host.is_empty() {
            return Err(AppError::Invalid("host is required".into()));
        }
        let name = Some(self.name.trim())
            .filter(|name| !name.is_empty())
            .unwrap_or(&host)
            .to_owned();
        if name.is_empty() {
            return Err(AppError::Invalid("name is required".into()));
        }
        match &self.login {
            Some(TeamLogin::Own {
                username: Some(user),
            }) if user.contains(['\\', '@']) => {
                return Err(AppError::TeamUserName);
            }
            Some(TeamLogin::Domain { domain }) if domain.trim().is_empty() => {
                return Err(AppError::Invalid("domain is required".into()));
            }
            _ => {}
        }
        let kind = if is_folder {
            TeamNodeKind::Folder
        } else {
            TeamNodeKind::Host {
                host,
                port: self.port,
                description: Some(self.description),
            }
        };
        let mut node = TeamNode {
            parent,
            order: 0,
            name,
            kind,
            settings,
            login: self.login,
            icon: self.icon,
            tags: self.tags,
        };
        node.clean();
        Ok(node)
    }
}

/// Result of a change of one node.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamSavedDto {
    /// The node.
    id: String,
    state: TeamStateDto,
}

/// Save a folder or host. With `note` it is proposed to the administrators
/// instead.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn team_node_save(
    list: String,
    id: Option<String>,
    parent: Option<String>,
    is_folder: bool,
    before: Option<TeamNode>,
    form: TeamNodeInput,
    note: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamSavedDto> {
    let list = parse_list(&list)?;
    let id = id.as_deref().map(uuid).transpose()?;
    let parent = folder(parent.as_deref(), list)?;
    let is_folder = before.as_ref().map_or(is_folder, TeamNode::is_folder);
    let known = before.as_ref().and_then(|node| match &node.kind {
        TeamNodeKind::Host { host, .. } => Some(host.as_str()),
        TeamNodeKind::Folder => None,
    });
    if !is_folder {
        check_ip(&form.host, known)?;
    }
    let after = form.into_node(is_folder, parent)?;
    let id = id.unwrap_or_else(Uuid::new_v4);
    let wanted = Edit {
        id,
        before,
        after: Some(after),
    };
    submit(&state, list, vec![wanted], note).await?;
    Ok(TeamSavedDto {
        id: id.to_string(),
        state: state_of(&state).await?,
    })
}

/// Make the changes, or propose them with a note.
async fn submit(
    state: &AppState,
    list: Uuid,
    edits: Vec<Edit>,
    note: Option<String>,
) -> AppResult<()> {
    if let Some(note) = note {
        let known = with_vault(state.vault_slot(), move |vault| load_list(vault, list)).await?;
        if !known.doc().is_some_and(|doc| doc.policy.proposals) {
            return Err(TeamError::NotAdmin.into());
        }
        return ask(state, list, Wish::Propose { note, edits }).await;
    }
    edit(state, list, |doc, by, at| {
        edits
            .into_iter()
            .try_for_each(|edit| doc.apply(edit, by, at, true))
    })
    .await
}

/// Delete folders and hosts with everything in them. `hosts` is how many hosts
/// the person was told. With `note` it is only proposed.
#[tauri::command]
pub async fn team_nodes_delete(
    list: String,
    ids: Vec<String>,
    hosts: usize,
    note: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, ids) = (parse_list(&list)?, uuids(&ids)?);
    let seen = with_vault(state.vault_slot(), move |vault| load_list(vault, list)).await?;
    let seen = seen.doc().ok_or(TeamError::NothingUsable)?;
    // What is in a chosen folder goes with it.
    let inside: BTreeSet<Uuid> = ids
        .iter()
        .flat_map(|id| seen.subtree(*id).into_iter().skip(1))
        .collect();
    let edits: Vec<Edit> = ids
        .iter()
        .filter(|id| !inside.contains(id))
        .map(|id| {
            let before = seen.nodes.get(id).cloned().ok_or(TeamError::Gone)?;
            Ok(Edit {
                id: *id,
                before: Some(before),
                after: None,
            })
        })
        .collect::<Result<_, TeamError>>()?;
    if note.is_some() {
        submit(&state, list, edits, note).await?;
        return state_of(&state).await;
    }
    edit(&state, list, |doc, by, at| {
        // Somebody has put more into the folder: that was not confirmed.
        if doc.hosts_in(&ids) > hosts {
            return Err(TeamError::Changed(String::new()));
        }
        edits
            .into_iter()
            .try_for_each(|edit| doc.apply(edit, by, at, true))
    })
    .await?;
    state_of(&state).await
}

/// Move folders and hosts within a list.
#[tauri::command]
pub async fn team_nodes_move(
    list: String,
    ids: Vec<String>,
    parent: Option<String>,
    before: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, ids) = (parse_list(&list)?, uuids(&ids)?);
    let parent = folder(parent.as_deref(), list)?;
    let before = before.as_deref().map(uuid).transpose()?;
    edit(&state, list, |doc, _, _| doc.relocate(&ids, parent, before)).await?;
    state_of(&state).await
}

/// Copy personal folders and hosts into a list.
#[tauri::command]
pub async fn team_copy_in(
    list: String,
    parent: Option<String>,
    nodes: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    let parent = folder(parent.as_deref(), list)?;
    let picked = nodes
        .iter()
        .map(|id| parse_id(id))
        .collect::<AppResult<Vec<NodeId>>>()?;
    let tree = with_vault(state.vault_slot(), |vault| Ok(vault.load_tree()?)).await?;
    edit(&state, list, |doc, _, _| {
        let there = |up: Uuid| doc.nodes.get(&up).is_some_and(TeamNode::is_folder);
        if parent.is_some_and(|up| !there(up)) {
            return Err(TeamError::Gone);
        }
        doc.copy_from(&tree, &picked, parent)
    })
    .await?;
    state_of(&state).await
}

/// One changed folder or host, before and after.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeDto {
    id: String,
    old: Option<TeamNode>,
    new: Option<TeamNode>,
    /// Folders as text; empty = the list itself.
    old_folder: String,
    new_folder: String,
    /// The list has changed since the proposal was made.
    stale: bool,
    /// Hosts that would be deleted with it.
    hosts: usize,
}

fn folder_path(doc: &TeamDoc, node: Option<&TeamNode>) -> String {
    let mut names = Vec::new();
    let mut up = node.and_then(|node| node.parent);
    while let Some(folder) = up.and_then(|id| doc.nodes.get(&id)) {
        names.push(folder.name.as_str());
        up = folder.parent;
        if names.len() > doc.nodes.len() {
            break;
        }
    }
    names.reverse();
    names.join(" / ")
}

fn change_dto(
    doc: &TeamDoc,
    id: Uuid,
    old: Option<&TeamNode>,
    new: Option<&TeamNode>,
) -> ChangeDto {
    ChangeDto {
        id: id.to_string(),
        old: old.cloned(),
        new: new.cloned(),
        old_folder: folder_path(doc, old),
        new_folder: folder_path(doc, new),
        stale: false,
        hosts: if new.is_none() {
            doc.hosts_in(&[id])
        } else {
            0
        },
    }
}

/// A request to the administrators.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestDto {
    id: String,
    name: String,
    /// Short text for the key of the person.
    code: String,
    at: i64,
    /// Asks to become a member; otherwise it is a proposal.
    join: bool,
    note: String,
    changes: Vec<ChangeDto>,
    /// Shared logins that would be sent to another place than now.
    sends: Vec<SendDto>,
}

/// A host that would get a shared login.
#[derive(Debug, Serialize)]
pub struct SendDto {
    host: String,
    /// Where it is.
    address: String,
    login: String,
}

/// What accepting `edits` would send where. Changes that cannot be made any
/// more are an error of their own once somebody accepts them.
fn sends(doc: &TeamDoc, edits: &[Edit]) -> Vec<SendDto> {
    let mut after = doc.clone();
    for edit in edits {
        if after.apply(edit.clone(), "", 0, false).is_err() {
            break;
        }
    }
    let sent = doc.newly_sent(&after).into_iter();
    sent.filter_map(|(id, login)| {
        let node = after.nodes.get(&id)?;
        let TeamNodeKind::Host { host, .. } = &node.kind else {
            return None;
        };
        Some(SendDto {
            host: node.name.clone(),
            address: host.clone(),
            login: doc.shared.get(&login)?.name.clone(),
        })
    })
    .collect()
}

fn request_dto(doc: &TeamDoc, id: RevId, received: &Received) -> RequestDto {
    let sends = match &received.request.wish {
        Wish::Join { .. } => Vec::new(),
        Wish::Propose { edits, .. } => sends(doc, edits),
    };
    let (join, name, note, changes) = match &received.request.wish {
        Wish::Join { name, .. } => (true, name.clone(), String::new(), Vec::new()),
        Wish::Propose { note, edits } => {
            let change = |edit: &Edit| {
                let current = doc.nodes.get(&edit.id);
                let mut dto = change_dto(doc, edit.id, current, edit.result(current).as_ref());
                dto.stale = match (current, &edit.before) {
                    (None, None) => false,
                    (Some(now), Some(before)) => !now.same(before),
                    _ => true,
                };
                dto
            };
            let member = doc.members.get(&received.from);
            let name = member.map_or(String::new(), |member| member.name.clone());
            (
                false,
                name,
                note.clone(),
                edits.iter().map(change).collect(),
            )
        }
    };
    RequestDto {
        id: id.to_string(),
        name,
        code: received.from.code(),
        at: received.request.at,
        join,
        note,
        changes,
        sends,
    }
}

/// Two versions of the same folder or host.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictDto {
    kept_by: String,
    other_by: String,
    /// From the version in the list to the other one.
    change: ChangeDto,
}

/// Somebody who uses the list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonDto {
    /// Their key, to name them in commands.
    key: PublicKey,
    name: String,
    code: String,
    admin: bool,
    /// No person but a spare key in a file.
    spare: bool,
    /// It is this person.
    me: bool,
    /// Groups of shared logins they are in; an administrator can use all.
    groups: Vec<String>,
    /// Their program has given a key for shared passwords.
    has_key: bool,
    /// Shared logins whose password they could know.
    knows: Vec<String>,
    /// Spare keys they made.
    spares: Vec<String>,
}

/// Something that was deleted.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashDto {
    id: String,
    name: String,
    is_folder: bool,
    at: i64,
    by: String,
}

/// One of this person's own requests.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentDto {
    id: String,
    at: i64,
    join: bool,
    note: String,
    /// Names of the folders and hosts it is about.
    names: Vec<String>,
    /// `None` = not answered yet.
    accepted: Option<bool>,
}

/// What the window about one list shows beside its hosts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamDetailsDto {
    conflicts: Vec<ConflictDto>,
    requests: Vec<RequestDto>,
    people: Vec<PersonDto>,
    trash: Vec<TrashDto>,
    sent: Vec<SentDto>,
    /// Groups of shared logins, for administrators.
    groups: Vec<GroupDto>,
    /// See [`rustremote_team::Policy::offline_days`].
    offline_days: u32,
}

fn details(list: &TeamList, me: Option<PublicKey>) -> AppResult<TeamDetailsDto> {
    let doc = list.doc().ok_or(TeamError::NothingUsable)?;
    let conflict = |(id, conflict): (&Uuid, &Conflict)| ConflictDto {
        kept_by: conflict.kept_by.clone(),
        other_by: conflict.other_by.clone(),
        change: change_dto(doc, *id, doc.nodes.get(id), conflict.other.as_ref()),
    };
    let person = |key: PublicKey, name: String, admin: bool, spare: bool| PersonDto {
        code: key.code(),
        me: me == Some(key),
        groups: doc
            .groups
            .iter()
            .filter(|(_, group)| group.members.contains(&key))
            .map(|(id, _)| id.to_string())
            .collect(),
        has_key: doc.cards.contains_key(&key),
        knows: doc
            .known_by(key)
            .iter()
            .filter_map(|id| Some(doc.shared.get(id)?.name.clone()))
            .collect(),
        spares: list
            .spares_of(key)
            .into_iter()
            .map(|spare| spare.name)
            .collect(),
        key,
        name,
        admin,
        spare,
    };
    let admins = list.admins();
    let mut people: Vec<PersonDto> = admins
        .iter()
        .map(|admin| person(admin.key, admin.name.clone(), true, admin.is_spare()))
        .collect();
    let members = doc.members.iter();
    people.extend(
        members
            .filter(|(key, _)| !list.is_admin(**key))
            .map(|(key, member)| person(*key, member.name.clone(), false, false)),
    );
    people.sort_by_key(|person| (!person.admin, person.name.to_lowercase()));
    let deleted = |id: Uuid| {
        let old = doc.trash.get(&id)?;
        Some(TrashDto {
            id: id.to_string(),
            name: old.node.name.clone(),
            is_folder: old.node.is_folder(),
            at: old.at,
            by: old.by.clone(),
        })
    };
    let sent = list.requests.sent.iter().rev().map(|(id, sent)| {
        let (join, note, names) = match &sent.wish {
            Wish::Join { .. } => (true, String::new(), Vec::new()),
            Wish::Propose { note, edits } => {
                let nodes = edits
                    .iter()
                    .filter_map(|edit| edit.after.as_ref().or(edit.before.as_ref()));
                (
                    false,
                    note.clone(),
                    nodes.map(|node| node.name.clone()).collect(),
                )
            }
        };
        SentDto {
            id: id.to_string(),
            at: sent.at,
            join,
            note,
            names,
            accepted: doc.decided.get(id).map(|decision| decision.ok),
        }
    });
    let is_admin = me.is_some_and(|me| list.is_admin(me));
    let requests = list.open_requests().into_iter().filter(|_| is_admin);
    Ok(TeamDetailsDto {
        conflicts: doc.conflicts.iter().map(conflict).collect(),
        requests: requests
            .map(|(id, from)| request_dto(doc, id, from))
            .collect(),
        people,
        trash: doc.trash_tops().into_iter().filter_map(deleted).collect(),
        sent: sent.collect(),
        groups: if is_admin {
            group_dtos(doc)
        } else {
            Vec::new()
        },
        offline_days: doc.policy.offline_days,
    })
}

/// People, requests, conflicts and the trash of a list.
#[tauri::command]
pub async fn team_details(list: String, state: State<'_, AppState>) -> AppResult<TeamDetailsDto> {
    let list = parse_list(&list)?;
    with_vault(state.vault_slot(), move |vault| {
        let me = identity(vault)?.map(|me| me.public());
        details(&load_list(vault, list)?, me)
    })
    .await
}

/// Bring something back from the trash.
#[tauri::command]
pub async fn team_restore(
    list: String,
    id: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, id) = (parse_list(&list)?, uuid(&id)?);
    edit(&state, list, |doc, _, _| doc.restore(id)).await?;
    state_of(&state).await
}

/// An earlier state of the list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PastDto {
    id: String,
    rev: u64,
    at: i64,
    by: String,
    hosts: usize,
    /// The first of its changes against the revision before.
    changes: Vec<PastChangeDto>,
    /// All of them.
    count: usize,
}

/// A change in the history.
#[derive(Debug, Serialize)]
pub struct PastChangeDto {
    what: Happened,
    name: String,
}

fn past_dtos(past: &[Past]) -> Vec<PastDto> {
    past.iter()
        .map(|this| {
            // The newest revision it contains; the last one read has none here.
            let older = past.iter().find(|old| this.doc.merged.contains(&old.id));
            let changes = older
                .map(|old| this.doc.since(&old.doc))
                .unwrap_or_default();
            PastDto {
                id: this.id.to_string(),
                rev: this.id.rev,
                at: this.doc.saved_at,
                by: this.by.clone(),
                hosts: this
                    .doc
                    .nodes
                    .values()
                    .filter(|node| !node.is_folder())
                    .count(),
                count: changes.len(),
                changes: changes
                    .into_iter()
                    .take(NAMED)
                    .map(|(what, name)| PastChangeDto { what, name })
                    .collect(),
            }
        })
        .collect()
}

/// The last revisions of a list, read from its store.
#[tauri::command]
pub async fn team_history(list: String, state: State<'_, AppState>) -> AppResult<Vec<PastDto>> {
    let list = parse_list(&list)?;
    let _one = state.team_guard().lock().await;
    let (list, login) = with_vault(state.vault_slot(), move |vault| {
        Ok((load_list(vault, list)?, sftp_login(vault, list)?))
    })
    .await?;
    let store = AnyStore::open(&list.location, login).await?;
    let past = list.history(&store, HISTORY).await;
    store.close().await;
    Ok(past_dtos(&past?))
}

/// Take the folders and hosts of an earlier revision.
#[tauri::command]
pub async fn team_go_back(
    list: String,
    revision: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, revision) = (parse_list(&list)?, rev(&revision)?);
    let older = {
        let _one = state.team_guard().lock().await;
        let (known, login) = with_vault(state.vault_slot(), move |vault| {
            Ok((load_list(vault, list)?, sftp_login(vault, list)?))
        })
        .await?;
        let store = AnyStore::open(&known.location, login).await?;
        let older = known.revision(&store, revision).await;
        store.close().await;
        older?.1
    };
    edit(&state, list, |doc, by, at| {
        doc.go_back(&older, by, at);
        Ok(())
    })
    .await?;
    state_of(&state).await
}

/// Settle two versions of the same folder or host.
#[tauri::command]
pub async fn team_settle(
    list: String,
    id: String,
    other: bool,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, id) = (parse_list(&list)?, uuid(&id)?);
    edit(&state, list, |doc, by, at| doc.settle(id, other, by, at)).await?;
    state_of(&state).await
}

/// Answer a request. `groups` are the groups of shared logins for somebody who
/// asks to join.
#[tauri::command]
pub async fn team_answer(
    list: String,
    request: String,
    accept: bool,
    groups: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, request) = (parse_list(&list)?, rev(&request)?);
    let groups = group_ids(&groups)?;
    change(&state, list, |list, me| {
        let received = list.requests.inbox.get(&request).ok_or(TeamError::Gone)?;
        let at = now();
        list.edit(&me.keys, at, |doc| {
            doc.answer(request, received, accept, &me.name, at)?;
            if accept && !groups.is_empty() {
                doc.set_groups(received.from, &groups)?;
            }
            Ok(())
        })
    })
    .await?;
    state_of(&state).await
}

/// Make a member an administrator, or an administrator a member.
#[tauri::command]
pub async fn team_set_admin(
    list: String,
    key: PublicKey,
    admin: bool,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    change(&state, list, |list, me| {
        let at = now();
        if admin {
            return list.add_admin(&me.keys, key, at);
        }
        list.remove_admin(&me.keys, key, at)
    })
    .await?;
    state_of(&state).await
}

/// Remove a person from the list, whatever they were in it.
#[tauri::command]
pub async fn team_member_remove(
    list: String,
    key: PublicKey,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    change(&state, list, |list, me| {
        list.remove_person(&me.keys, key, now())
    })
    .await?;
    state_of(&state).await
}

/// Name and rules of a list.
#[tauri::command]
pub async fn team_settings(
    list: String,
    name: String,
    proposals: bool,
    offline_days: u32,
    usage_log: bool,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    if name.trim().is_empty() {
        return Err(AppError::Invalid("name is empty".into()));
    }
    edit(&state, list, |doc, _, _| {
        doc.name = name;
        doc.policy = Policy {
            proposals,
            offline_days: offline_days.min(MAX_OFFLINE_DAYS),
            usage_log,
        };
        Ok(())
    })
    .await?;
    state_of(&state).await
}

/// Ask the administrators to confirm this person. `my_name` counts only when
/// the person has no name in their teams yet.
#[tauri::command]
pub async fn team_ask_join(
    list: String,
    my_name: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    let me = with_vault(state.vault_slot(), move |vault| {
        need_identity(vault, &my_name)
    })
    .await?;
    let card = Some(me.keys.card()?);
    let name = me.name;
    ask(&state, list, Wish::Join { name, card }).await?;
    state_of(&state).await
}

/// Script for the server that gives everybody the access their role needs.
#[tauri::command]
pub async fn team_server_script(
    folder: String,
    admins: String,
    members: String,
) -> AppResult<String> {
    server_script(&folder, &admins, &members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::Inheritable;
    use rustremote_team::sync::Location;
    use rustremote_team::Keys;

    fn form(name: &str, host: &str, login: Option<TeamLogin>) -> TeamNodeInput {
        TeamNodeInput {
            name: name.into(),
            host: host.into(),
            port: None,
            description: " ".into(),
            settings: Settings::default(),
            icon: None,
            tags: Vec::new(),
            login,
        }
    }

    #[test]
    fn nothing_personal_gets_through_the_editor() {
        let mut sent = form(" ", " 10.0.0.1 ", None);
        let own = Inheritable::Value(Some("FIRMA\\ahmet".to_owned()));
        sent.settings.username = own.clone();
        sent.settings.color = own;
        let node = sent.into_node(false, None).unwrap();
        assert_eq!(node.name, "10.0.0.1");
        assert_eq!(node.settings, Settings::default());
        let expected = TeamNodeKind::Host {
            host: "10.0.0.1".into(),
            port: None,
            description: None,
        };
        assert_eq!(node.kind, expected);

        let user = |name: &str| {
            let username = Some(name.to_owned());
            form("a", "b", Some(TeamLogin::Own { username })).into_node(false, None)
        };
        assert!(user("root").is_ok());
        for name in ["FIRMA\\ahmet", "ahmet@firma.local"] {
            assert!(matches!(user(name), Err(AppError::TeamUserName)));
        }
        let domain = " ".to_owned();
        let empty = form("a", "b", Some(TeamLogin::Domain { domain }));
        assert!(empty.into_node(false, None).is_err());
        assert!(form("a", "", None).into_node(false, None).is_err());
        assert!(form("", "", None).into_node(true, None).is_err());
    }

    /// A list of `admin` with a proposal of somebody who is a member.
    fn list_with_proposal(admin: &Keys) -> TeamList {
        let member = Keys::generate();
        let place = Location::Folder { path: "/x".into() };
        let (list, _, _) = TeamList::found("Net", "A", admin, place, 1, |doc| {
            let name = "Mehmet".to_owned();
            let since = 1;
            doc.members
                .insert(member.public(), rustremote_team::Member { name, since });
            let node = form("web", "10.0.0.1", None).into_node(false, None);
            doc.nodes.insert(Uuid::from_u128(1), node.unwrap());
            Ok(())
        })
        .unwrap();
        let before = list.doc().unwrap().nodes[&Uuid::from_u128(1)].clone();
        let after = TeamNode {
            name: "web2".into(),
            ..before.clone()
        };
        let edits = vec![Edit {
            id: Uuid::from_u128(1),
            before: Some(before),
            after: Some(after),
        }];
        let note = "why".to_owned();
        let (_, _, sent) = list.ask(&member, Wish::Propose { note, edits }, 5).unwrap();
        let mut list = sent.clone();
        for (id, request) in sent.requests.sent {
            let from = member.public();
            list.requests.inbox.insert(id, Received { from, request });
        }
        list
    }

    #[test]
    fn administrators_see_what_a_proposal_changes_now() {
        let admin = Keys::generate();
        let list = list_with_proposal(&admin);
        let me = Some(admin.public());
        let shown = details(&list, me).unwrap();
        let [request] = shown.requests.as_slice() else {
            panic!("one request");
        };
        assert_eq!((&*request.name, &*request.note), ("Mehmet", "why"));
        assert!(!request.changes[0].stale);
        assert_eq!(shown.people.len(), 2);
        assert!(shown.people[0].admin && shown.people[0].me);
        assert_eq!(shown.sent[0].names, ["web2"]);
        assert_eq!(shown.sent[0].accepted, None);
        // Nobody else gets the requests of others.
        assert!(details(&list, None).unwrap().requests.is_empty());

        // The host is changed before anybody has answered.
        let made = list.edit(&admin, 6, |doc| {
            let node = doc.nodes.get_mut(&Uuid::from_u128(1)).unwrap();
            node.name = "web1".into();
            Ok(())
        });
        let shown = details(&made.unwrap().2, me).unwrap();
        let change = &shown.requests[0].changes[0];
        assert!(change.stale);
        assert_eq!(change.old.as_ref().unwrap().name, "web1");
    }
}
