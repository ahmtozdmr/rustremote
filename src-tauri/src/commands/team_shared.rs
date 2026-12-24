//! Shared logins of a team list: groups, who is in them, and the logins. The
//! passwords only ever go in; no command here returns one.

use std::collections::BTreeSet;

use rustremote_crypto::SecretString;
use rustremote_storage::Vault;
use rustremote_team::{PublicKey, SharedForm, TeamDoc, TeamError, TeamList, TeamLogin};
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::commands::team::{now, parse_list, state_of, TeamStateDto};
use crate::commands::team_edit::{change, edit, uuid};
use crate::error::AppResult;
use crate::state::{with_vault, AppState};
use crate::team::store::AnyStore;
use crate::team::{identity, load_list, sftp_login, Identity};

/// Reports read for the overview of who opened what.
const REPORTS: usize = 500;

/// A shared login as everybody sees it who has the list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedDto {
    id: String,
    name: String,
    username: String,
    /// Name of its group.
    group: String,
    /// This person can use it.
    open: bool,
}

/// The shared logins of `list` by name.
pub(crate) fn shared_dtos(list: &TeamList, me: Option<PublicKey>) -> Vec<SharedDto> {
    let Some(doc) = list.doc() else {
        return Vec::new();
    };
    let shut = me.is_none_or(|me| list.shut_out(me, now()));
    let mut out: Vec<SharedDto> = doc
        .shared
        .iter()
        .map(|(id, login)| SharedDto {
            id: id.to_string(),
            name: login.name.clone(),
            username: login.username.clone(),
            group: doc
                .groups
                .get(&login.group)
                .map_or(String::new(), |group| group.name.clone()),
            open: !shut && me.is_some_and(|me| doc.can_open(me, *id)),
        })
        .collect();
    out.sort_by_key(|login| (login.name.to_lowercase(), login.id.clone()));
    out
}

/// A shared login as administrators see it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedAdminDto {
    id: String,
    group: String,
    name: String,
    username: String,
    changed_at: i64,
    changed_by: String,
    /// Hosts that log in with it.
    hosts: usize,
    /// People who may not use it any more but could have known the password.
    known_to: Vec<String>,
    /// Administrator who set another password at the same time.
    rival: Option<String>,
}

/// A group of shared logins.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDto {
    id: String,
    name: String,
    /// Members in it, without the administrators, who can use every group.
    people: usize,
    logins: Vec<SharedAdminDto>,
}

/// The groups of a list with their logins.
pub(crate) fn group_dtos(doc: &TeamDoc) -> Vec<GroupDto> {
    let hosts = doc.nodes.iter().filter(|(_, node)| !node.is_folder());
    let used: Vec<TeamLogin> = hosts.map(|(id, _)| doc.login_of(*id)).collect();
    let logins = |group: Uuid| {
        let mut out: Vec<SharedAdminDto> = doc
            .shared
            .iter()
            .filter(|(_, login)| login.group == group)
            .map(|(id, login)| SharedAdminDto {
                id: id.to_string(),
                group: group.to_string(),
                name: login.name.clone(),
                username: login.username.clone(),
                changed_at: login.changed_at,
                changed_by: login.changed_by.clone(),
                hosts: used
                    .iter()
                    .filter(|used| **used == TeamLogin::Shared { login: *id })
                    .count(),
                known_to: login.known_to.values().cloned().collect(),
                rival: login.rival.clone(),
            })
            .collect();
        out.sort_by_key(|login| login.name.to_lowercase());
        out
    };
    let mut out: Vec<GroupDto> = doc
        .groups
        .iter()
        .map(|(id, group)| GroupDto {
            id: id.to_string(),
            name: group.name.clone(),
            people: group.members.len(),
            logins: logins(*id),
        })
        .collect();
    out.sort_by_key(|group| group.name.to_lowercase());
    out
}

pub(crate) fn group_ids(raw: &[String]) -> AppResult<BTreeSet<Uuid>> {
    raw.iter().map(|id| uuid(id)).collect()
}

/// Add a group or rename it. Returns nothing but the new state.
#[tauri::command]
pub async fn team_group_save(
    list: String,
    id: Option<String>,
    name: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    let known = id.as_deref().map(uuid).transpose()?;
    edit(&state, list, |doc, _, _| {
        if known.is_some_and(|id| !doc.groups.contains_key(&id)) {
            return Err(TeamError::Gone);
        }
        doc.put_group(known.unwrap_or_else(Uuid::new_v4), &name)
    })
    .await?;
    state_of(&state).await
}

/// Remove an empty group.
#[tauri::command]
pub async fn team_group_delete(
    list: String,
    id: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, id) = (parse_list(&list)?, uuid(&id)?);
    edit(&state, list, |doc, _, _| doc.remove_group(id)).await?;
    state_of(&state).await
}

/// Say which groups a member is in.
#[tauri::command]
pub async fn team_person_groups(
    list: String,
    key: PublicKey,
    groups: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, groups) = (parse_list(&list)?, group_ids(&groups)?);
    edit(&state, list, |doc, _, _| doc.set_groups(key, &groups)).await?;
    state_of(&state).await
}

/// What the window for a shared login sends. Has no `Debug` on purpose.
#[derive(Deserialize)]
pub struct SharedInput {
    /// `None` = a new one.
    id: Option<String>,
    group: String,
    name: String,
    username: String,
    /// `None` = it stays.
    password: Option<String>,
}

/// Whether `username` is an account of a domain the list or the person knows. A
/// name like `root@pam` or `administrator@vsphere.local` belongs to one system.
fn in_known_domain(vault: &Vault, doc: &TeamDoc, username: &str) -> AppResult<bool> {
    let Some((_, domain)) = username.rsplit_once('@') else {
        return Ok(false);
    };
    let domain = domain.trim();
    let named = doc.nodes.values().any(|node| {
        matches!(&node.login, Some(TeamLogin::Domain { domain: known }) if known.eq_ignore_ascii_case(domain))
    });
    Ok(named
        || vault
            .domain_credentials()?
            .iter()
            .any(|entry| entry.has_name(domain)))
}

/// Add a shared login or change it.
#[tauri::command]
pub async fn team_shared_save(
    list: String,
    input: SharedInput,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let list = parse_list(&list)?;
    let known = input.id.as_deref().map(uuid).transpose()?;
    let form = SharedForm {
        group: uuid(&input.group)?,
        name: input.name,
        username: input.username,
        password: input
            .password
            .filter(|password| !password.is_empty())
            .map(SecretString::new),
    };
    let username = form.username.clone();
    let personal = with_vault(state.vault_slot(), move |vault| {
        let list = load_list(vault, list)?;
        list.doc()
            .map_or(Ok(false), |doc| in_known_domain(vault, doc, &username))
    })
    .await?;
    if personal {
        return Err(TeamError::DomainUser.into());
    }
    change(&state, list, |list, me| {
        let at = now();
        let id = known.unwrap_or_else(Uuid::new_v4);
        list.edit(&me.keys, at, |doc| {
            if known.is_some_and(|id| !doc.shared.contains_key(&id)) {
                return Err(TeamError::Gone);
            }
            doc.put_shared(list.id, &me.keys, id, form, &me.name, at)
        })
    })
    .await?;
    state_of(&state).await
}

/// Remove a shared login no host uses.
#[tauri::command]
pub async fn team_shared_delete(
    list: String,
    id: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let (list, id) = (parse_list(&list)?, uuid(&id)?);
    edit(&state, list, |doc, _, _| doc.remove_shared(id)).await?;
    state_of(&state).await
}

/// Save the list unchanged: that makes the locks fit the groups again after two
/// administrators have saved at the same time.
#[tauri::command]
pub async fn team_relock(list: String, state: State<'_, AppState>) -> AppResult<TeamStateDto> {
    edit(&state, parse_list(&list)?, |_, _, _| Ok(())).await?;
    state_of(&state).await
}

/// Who opened which host, as their programs report it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDto {
    /// The latest first.
    uses: Vec<UseDto>,
    /// Older reports were left out.
    more: bool,
}

/// One connection.
#[derive(Debug, Serialize)]
pub struct UseDto {
    who: String,
    host: String,
    at: i64,
}

/// Read the reports of the last `days` days.
#[tauri::command]
pub async fn team_usage(
    list: String,
    days: u32,
    state: State<'_, AppState>,
) -> AppResult<UsageDto> {
    let id = parse_list(&list)?;
    let _one = state.team_guard().lock().await;
    let (list, login, me) = with_vault(state.vault_slot(), move |vault| {
        let me: Option<Identity> = identity(vault)?;
        Ok((load_list(vault, id)?, sftp_login(vault, id)?, me))
    })
    .await?;
    if !me.is_some_and(|me| list.is_admin(me.public())) {
        return Err(TeamError::NotAdmin.into());
    }
    let since = now() - i64::from(days) * 24 * 60 * 60;
    let store = AnyStore::open(&list.location, login).await?;
    let read = list.read_reports(&store, since, REPORTS).await;
    store.close().await;
    let (uses, more) = read?;
    let name = |who: PublicKey| {
        let member = list.doc().and_then(|doc| doc.members.get(&who));
        member.map_or_else(
            || list.roster().name_of(who).unwrap_or_default().to_owned(),
            |member| member.name.clone(),
        )
    };
    let uses = uses.into_iter().map(|(who, used)| UseDto {
        who: name(who),
        host: used.name,
        at: used.at,
    });
    Ok(UsageDto {
        uses: uses.collect(),
        more,
    })
}
