//! Lists a team shares: reading them, joining and founding one, and what a
//! person stores for its hosts.
//!
//! The vault is never locked while a store is read: the list is taken out,
//! brought up to date and put back.

use std::path::{Path, PathBuf};

use rustremote_core::NodeId;
use rustremote_crypto::SecretString;
use rustremote_proto_ssh::{HostKeyPolicy, ProtoSshError};
use rustremote_team::invite::MAX_INVITE;
use rustremote_team::sync::Location;
use rustremote_team::{
    Invite, Place, PublicKey, RefreshReport, RevId, Store, TeamDoc, TeamError, TeamList, TeamLogin,
    Wish,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager as _, State};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::commands::terminal::accept_host_key;
use crate::commands::tree::parse_id;
use crate::dto::{TreeDto, TreeNodeDto};
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState, TeamProblem};
use crate::team::store::{AnyStore, SftpLogin, SftpStore};
use crate::team::{
    accept_address, changed_address, delete_own_login, forget_list, full_tree, identity, list_ids,
    load_list, load_lists, need_identity, own_login, save_list, save_own_login, save_sftp_login,
    sftp_login, with_own_login, OwnLogin, Prefs,
};

/// An administrator, for comparing on the telephone.
#[derive(Debug, Serialize)]
pub struct AdminDto {
    name: String,
    /// Short text for their key.
    code: String,
}

fn admins_of(list: &TeamList) -> Vec<AdminDto> {
    list.admins()
        .into_iter()
        .map(|admin| AdminDto {
            code: admin.key.code(),
            name: admin.name,
        })
        .collect()
}

/// A list as the UI shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamListDto {
    id: String,
    name: String,
    /// Where it is, without the login.
    location: Location,
    /// Account at the SFTP server.
    account: Option<String>,
    rev: u64,
    hosts: usize,
    /// Unix seconds, clock of the administrator.
    saved_at: Option<i64>,
    /// Unix seconds.
    synced_at: Option<i64>,
    is_admin: bool,
    role: Role,
    /// Code of this person's key, to compare on the telephone.
    my_code: Option<String>,
    admins: Vec<AdminDto>,
    /// Members may propose changes.
    proposals: bool,
    /// Requests this person has to answer.
    requests: usize,
    /// Hosts and folders with a second version, to be settled by an
    /// administrator.
    conflicts: usize,
    problem: Option<TeamProblem>,
}

/// What a person is in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// May change it.
    Admin,
    /// Confirmed by an administrator.
    Member,
    /// Has asked to be confirmed.
    Asked,
    /// Only reads it.
    Reader,
}

fn role_of(list: &TeamList, me: Option<PublicKey>) -> Role {
    let Some(me) = me else { return Role::Reader };
    let doc = list.doc();
    if list.is_admin(me) {
        Role::Admin
    } else if doc.is_some_and(|doc| doc.members.contains_key(&me)) {
        Role::Member
    } else if list.requests.sent.iter().any(|(id, sent)| {
        matches!(sent.wish, Wish::Join { .. })
            && !doc.is_some_and(|doc| doc.decided.contains_key(id))
    }) {
        Role::Asked
    } else {
        Role::Reader
    }
}

/// Everything the UI needs to know about teams.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamStateDto {
    /// Name this person has chosen; `None` before they founded a list.
    my_name: Option<String>,
    lists: Vec<TeamListDto>,
    /// The team hosts as a tree; its roots are the folders of the lists.
    tree: TreeDto,
    /// Hosts with a stored login of this person.
    own_logins: Vec<String>,
}

pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub(crate) fn parse_list(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::Invalid("bad list id".into()))
}

/// The team part of the tree. The personal defaults that are no login (such as
/// the port layout or reconnecting) also count for team hosts, so it is cut out
/// of the whole tree.
fn team_tree(vault: &rustremote_storage::Vault) -> AppResult<TreeDto> {
    let full = full_tree(vault)?;
    let own = vault.load_tree()?;
    let mut dto = TreeDto::from_tree(&full);
    let mine = |id: &str| parse_id(id).is_ok_and(|id| own.get(id).is_some());
    dto.roots.retain(|id| !mine(id));
    dto.nodes.retain(|node| !mine(&node.id));
    let stored = with_own_login(vault)?;
    for node in &mut dto.nodes {
        complete(node, &full, &stored);
    }
    Ok(dto)
}

/// What the plain tree does not know: the user name the list suggests.
fn complete(
    node: &mut TreeNodeDto,
    full: &crate::team::FullTree,
    stored: &std::collections::BTreeSet<String>,
) {
    node.has_credential = stored.contains(&node.id);
    let host = parse_id(&node.id).ok().and_then(|id| full.team_host(id));
    if let Some(host) = host {
        node.username = match &host.login {
            TeamLogin::Own { username } => username.clone(),
            TeamLogin::Domain { domain } => Some(format!("{domain}\\")),
        };
    }
}

fn my_key(vault: &rustremote_storage::Vault) -> AppResult<Option<PublicKey>> {
    Ok(identity(vault)?.map(|me| me.sign.public()))
}

pub(crate) async fn state_of(state: &AppState) -> AppResult<TeamStateDto> {
    let problems = state.team_problems().clone();
    with_vault(state.vault_slot(), move |vault| {
        let me = identity(vault)?;
        let my_key = me.as_ref().map(|me| me.sign.public());
        let mut lists = Vec::new();
        for list in load_lists(vault)? {
            let account = match list.location {
                Location::Sftp { .. } => sftp_login(vault, list.id)?.map(|l| l.username.clone()),
                Location::Folder { .. } => None,
            };
            lists.push(TeamListDto {
                id: list.id.to_string(),
                name: list.name().to_owned(),
                location: list.location.clone(),
                account,
                rev: list.rev(),
                hosts: list.doc().map_or(0, |doc| {
                    doc.nodes.values().filter(|node| !node.is_folder()).count()
                }),
                saved_at: list.doc().map(|doc| doc.saved_at),
                synced_at: list.synced_at,
                is_admin: my_key.is_some_and(|me| list.is_admin(me)),
                role: role_of(&list, my_key),
                my_code: my_key.map(|me| me.code()),
                admins: admins_of(&list),
                proposals: list.doc().is_some_and(|doc| doc.policy.proposals),
                requests: if my_key.is_some_and(|me| list.is_admin(me)) {
                    list.open_requests().len()
                } else {
                    0
                },
                conflicts: list.doc().map_or(0, |doc| doc.conflicts.len()),
                problem: problems.get(&list.id).cloned(),
            });
        }
        Ok(TeamStateDto {
            my_name: me.map(|me| me.name),
            lists,
            tree: team_tree(vault)?,
            own_logins: with_own_login(vault)?.into_iter().collect(),
        })
    })
    .await
}

/// Lists, their hosts and their state. Reads only what is on this computer.
#[tauri::command]
pub async fn team_state(state: State<'_, AppState>) -> AppResult<TeamStateDto> {
    state_of(&state).await
}

/// Read the store of `list` once; for an administrator also the requests.
async fn look(
    list: &mut TeamList,
    login: Option<SftpLogin>,
    me: Option<PublicKey>,
) -> Result<RefreshReport, TeamError> {
    let store = AnyStore::open(&list.location, login).await?;
    let result = async {
        let report = list.refresh(&store, now()).await?;
        if me.is_some_and(|me| list.is_admin(me)) {
            list.read_requests(&store, now()).await?;
        }
        Ok(report)
    }
    .await;
    store.close().await;
    result
}

/// What to remember about a look at the store. The text of an error is the
/// reason the system gave, never list content.
fn problem_of(result: Result<RefreshReport, TeamError>) -> Option<TeamProblem> {
    let err = match result {
        Err(err) => err,
        Ok(report) if report.newer => TeamError::Newer,
        Ok(report) if report.refused > 0 => {
            return Some(TeamProblem {
                code: "team_refused",
                message: report.refused.to_string(),
            })
        }
        Ok(_) => return None,
    };
    let err = AppError::from(err);
    Some(TeamProblem {
        code: err.code(),
        message: err.to_string(),
    })
}

/// Bring all lists up to date. One that cannot be reached keeps what it has;
/// the reason is in its `problem`.
#[tauri::command]
pub async fn team_refresh(state: State<'_, AppState>) -> AppResult<TeamStateDto> {
    let _one = state.team_guard().lock().await;
    let (me, lists) = with_vault(state.vault_slot(), |vault| {
        let lists = load_lists(vault)?
            .into_iter()
            .map(|list| Ok((sftp_login(vault, list.id)?, list)))
            .collect::<AppResult<Vec<_>>>()?;
        Ok((my_key(vault)?, lists))
    })
    .await?;
    let mut looks = JoinSet::new();
    for (login, mut list) in lists {
        looks.spawn(async move {
            let result = look(&mut list, login, me).await;
            (list, result)
        });
    }
    while let Some(done) = looks.join_next().await {
        let (list, result) = done?;
        let (id, failed) = (list.id, result.is_err());
        match problem_of(result) {
            Some(problem) => {
                tracing::warn!("team list {id}: {} ({})", problem.message, problem.code);
                state.team_problems().insert(id, problem);
            }
            None => {
                state.team_problems().remove(&id);
            }
        }
        if failed {
            continue;
        }
        with_vault(state.vault_slot(), move |vault| {
            // Left or locked in the meantime.
            if vault.is_unlocked() && list_ids(vault)?.contains(&id) {
                save_list(vault, &list)?;
            }
            Ok(())
        })
        .await?;
    }
    state_of(&state).await
}

/// Where a list is or shall be.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlaceDto {
    /// A folder.
    Folder {
        /// Its path.
        path: String,
    },
    /// An SFTP server.
    Sftp {
        /// Name or address.
        host: String,
        /// Port.
        port: u16,
        /// Folder on the server.
        path: String,
        /// Login at the server.
        login: SftpLogin,
    },
}

/// Turn what was typed into a location. The key of an SFTP server is settled
/// like that of an SSH host: known, new and accepted, or a question to the
/// person. No password is sent before that.
async fn place(
    typed: PlaceDto,
    known_key: Option<String>,
    state: &AppState,
) -> AppResult<(Location, Option<SftpLogin>)> {
    let (host, port, path, login) = match typed {
        PlaceDto::Folder { path } => {
            let path = path.trim().to_owned();
            if !Path::new(&path).is_absolute() {
                return Err(AppError::Invalid("the folder needs a full path".into()));
            }
            return Ok((Location::Folder { path }, None));
        }
        PlaceDto::Sftp {
            host,
            port,
            path,
            login,
        } => (host.trim().to_owned(), port, path.trim().to_owned(), login),
    };
    if host.is_empty() || !path.starts_with('/') || login.username.trim().is_empty() {
        return Err(AppError::Invalid(
            "server, folder or user name is missing".into(),
        ));
    }
    let fingerprint = match known_key {
        Some(key) => key,
        None => {
            // With an empty key the connection ends before the login.
            let policy = HostKeyPolicy::PinnedSha256(String::new());
            let seen = match SftpStore::connect(&host, port, &path, policy, &login).await {
                Err(ProtoSshError::HostKeyRejected { fingerprint, .. }) => fingerprint,
                Err(err) => return Err(err.into()),
                Ok(_) => return Err(AppError::Invalid("server key was not checked".into())),
            };
            let (name, key) = (host.clone(), seen.clone());
            with_vault(state.vault_slot(), move |vault| {
                if vault.known_host(&name, port)?.as_ref() == Some(&key) {
                    return Ok(());
                }
                accept_host_key(vault, name, port, key)
            })
            .await?;
            seen
        }
    };
    let location = Location::Sftp {
        host,
        port,
        path,
        fingerprint,
    };
    Ok((location, Some(login)))
}

/// Found a list with copies of the chosen personal folders and hosts. The
/// person becomes its administrator.
#[tauri::command]
pub async fn team_create(
    name: String,
    my_name: String,
    to: PlaceDto,
    nodes: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::Invalid("name is empty".into()));
    }
    let picked = nodes
        .iter()
        .map(|id| parse_id(id))
        .collect::<AppResult<Vec<NodeId>>>()?;
    let _one = state.team_guard().lock().await;
    let (location, login) = place(to, None, &state).await?;
    let at = location.clone();
    let (mut list, file_name, file) = with_vault(state.vault_slot(), move |vault| {
        let me = need_identity(vault, &my_name)?;
        let tree = vault.load_tree()?;
        let fill = |doc: &mut TeamDoc| doc.copy_from(&tree, &picked, None).map(|_| ());
        Ok(TeamList::found(&name, &me.name, &me.sign, at, now(), fill)?)
    })
    .await?;
    let store = AnyStore::open(&location, login.clone()).await?;
    let written = async {
        store.prepare(&Place::List).await?;
        let there = store.list(&Place::List).await?;
        if there
            .iter()
            .any(|entry| RevId::parse(&entry.name).is_some())
        {
            return Err(AppError::TeamInUse);
        }
        store.add(&Place::List, &file_name, &file).await?;
        store.prepare(&Place::Requests).await?;
        // What the others will get.
        list.refresh(&store, now()).await?;
        Ok(())
    }
    .await;
    store.close().await;
    written?;
    keep(list, login, &state).await?;
    state_of(&state).await
}

/// Store a new or changed list with its server login.
pub(crate) async fn keep(
    list: TeamList,
    login: Option<SftpLogin>,
    state: &AppState,
) -> AppResult<()> {
    state.team_problems().remove(&list.id);
    with_vault(state.vault_slot(), move |vault| {
        if let Some(login) = &login {
            save_sftp_login(vault, list.id, login)?;
        }
        if !list_ids(vault)?.contains(&list.id) {
            Prefs::change(vault, NodeId(list.id), |own| own.expanded = true)?;
        }
        save_list(vault, &list)
    })
    .await
}

/// Write an invitation to `path`; returns the code that opens it.
#[tauri::command]
pub async fn team_invite(
    id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let id = parse_list(&id)?;
    let invite = with_vault(state.vault_slot(), move |vault| {
        let list = load_list(vault, id)?;
        let me = identity(vault)?.ok_or(TeamError::NotAdmin)?;
        if !list.is_admin(me.sign.public()) {
            return Err(TeamError::NotAdmin.into());
        }
        Ok(Invite::to(&list)?)
    })
    .await?;
    tokio::task::spawn_blocking(move || {
        let (file, code) = invite.seal()?;
        std::fs::write(&path, file).map_err(|err| AppError::Io(err.to_string()))?;
        Ok(code.expose().to_owned())
    })
    .await?
}

async fn read_invite(path: String, code: String) -> AppResult<Invite> {
    let code = SecretString::new(code);
    tokio::task::spawn_blocking(move || {
        let io = |err: std::io::Error| AppError::Io(err.to_string());
        if std::fs::metadata(&path).map_err(io)?.len() > MAX_INVITE as u64 {
            return Err(TeamError::NotAFile.into());
        }
        Ok(Invite::open(&std::fs::read(&path).map_err(io)?, &code)?)
    })
    .await?
}

/// What an invitation leads to.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteDto {
    name: String,
    location: Location,
    /// The folder as it was found on this computer.
    folder: Option<String>,
    /// The person already has this list.
    known: bool,
}

/// `path` of somebody else with the home folder of this person in it.
fn in_own_home(path: &str, home: &Path) -> Option<PathBuf> {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let at = parts
        .iter()
        .position(|part| part.eq_ignore_ascii_case("users") || *part == "home")?;
    let below = parts.get(at + 2..)?;
    Some(
        below
            .iter()
            .fold(home.to_owned(), |dir, part| dir.join(part)),
    )
}

/// Look at an invitation without joining.
#[tauri::command]
pub async fn team_invite_open(
    path: String,
    code: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<InviteDto> {
    let invite = read_invite(path, code).await?;
    let id = invite.team;
    let known = with_vault(state.vault_slot(), move |vault| {
        Ok(list_ids(vault)?.contains(&id))
    })
    .await?;
    let mut folder = None;
    if let Location::Folder { path } = &invite.location {
        let mut tries = vec![PathBuf::from(path)];
        tries.extend(
            app.path()
                .home_dir()
                .ok()
                .and_then(|h| in_own_home(path, &h)),
        );
        for dir in tries {
            let store = crate::team::store::FolderStore(dir.clone());
            if dir.is_absolute() && store.list(&Place::List).await.is_ok() {
                folder = Some(dir.display().to_string());
                break;
            }
        }
    }
    Ok(InviteDto {
        name: invite.name,
        location: invite.location,
        folder,
        known,
    })
}

/// Join with an invitation. `folder` is where the list is on this computer,
/// `login` the person's login at the SFTP server.
#[tauri::command]
pub async fn team_join(
    path: String,
    code: String,
    folder: Option<String>,
    login: Option<SftpLogin>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let invite = read_invite(path, code).await?;
    let _one = state.team_guard().lock().await;
    let (typed, key) = match (invite.location.clone(), folder) {
        (Location::Folder { path }, folder) => {
            let path = folder.unwrap_or(path);
            (PlaceDto::Folder { path }, None)
        }
        (
            Location::Sftp {
                host,
                port,
                path,
                fingerprint,
            },
            _,
        ) => {
            let login = login.unwrap_or_default();
            let typed = PlaceDto::Sftp {
                host,
                port,
                path,
                login,
            };
            // The administrator has checked the key; nothing to ask.
            (typed, Some(fingerprint))
        }
    };
    let (location, login) = place(typed, key, &state).await?;
    let mut list = TeamList::invited(invite, location);
    let me = with_vault(state.vault_slot(), |vault| my_key(vault)).await?;
    look(&mut list, login.clone(), me).await?;
    keep(list, login, &state).await?;
    state_of(&state).await
}

/// The list is somewhere else now, or the login at its server is another one.
#[tauri::command]
pub async fn team_move(
    id: String,
    to: PlaceDto,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let id = parse_list(&id)?;
    let _one = state.team_guard().lock().await;
    let (location, login) = place(to, None, &state).await?;
    let mut list = with_vault(state.vault_slot(), move |vault| load_list(vault, id)).await?;
    list.location = location;
    let me = with_vault(state.vault_slot(), |vault| my_key(vault)).await?;
    look(&mut list, login.clone(), me).await?;
    keep(list, login, &state).await?;
    state_of(&state).await
}

/// Remove a list from this computer with the logins stored for its hosts.
/// Nothing is changed in the store.
#[tauri::command]
pub async fn team_leave(id: String, state: State<'_, AppState>) -> AppResult<TeamStateDto> {
    let id = parse_list(&id)?;
    let _one = state.team_guard().lock().await;
    with_vault(state.vault_slot(), move |vault| {
        forget_list(vault, &load_list(vault, id)?)
    })
    .await?;
    state.team_problems().remove(&id);
    state_of(&state).await
}

/// A team host with what this person has stored for it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamHostDto {
    list: String,
    login: TeamLogin,
    description: Option<String>,
    /// User name of the stored login.
    username: String,
    has_password: bool,
    key_path: Option<String>,
    /// The person's own entry for the domain exists.
    domain_ready: bool,
    /// The address the login was used for, if it is another one now.
    old_address: Option<String>,
}

/// Details of a team host for the properties panel.
#[tauri::command]
pub async fn team_host_get(id: String, state: State<'_, AppState>) -> AppResult<TeamHostDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let tree = full_tree(vault)?;
        let host = tree
            .team_host(id)
            .ok_or_else(|| AppError::Invalid("not a team host".into()))?;
        let own = own_login(vault, id)?;
        let domain_ready = match &host.login {
            TeamLogin::Domain { domain } => vault
                .domain_credentials()?
                .iter()
                .any(|entry| entry.has_name(domain)),
            TeamLogin::Own { .. } => false,
        };
        let description = tree.get(id).and_then(|node| match &node.kind {
            rustremote_core::NodeKind::Connection(conn) => conn.description.clone(),
            rustremote_core::NodeKind::Folder(_) => None,
        });
        Ok(TeamHostDto {
            list: host.list.to_string(),
            login: host.login.clone(),
            description,
            username: own.as_ref().map_or(String::new(), |o| o.username.clone()),
            has_password: own.as_ref().is_some_and(|own| !own.password.is_empty()),
            key_path: own.as_ref().and_then(|own| own.key_path.clone()),
            domain_ready,
            old_address: changed_address(vault, &tree, id)?,
        })
    })
    .await
}

/// Store the person's own login for a team host. Without `password` the stored
/// one stays.
#[tauri::command]
pub async fn team_set_login(
    id: String,
    username: String,
    password: Option<String>,
    key_path: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let tree = full_tree(vault)?;
        // Saving again is no consent to a changed address.
        if password.is_none() {
            if let Some(old) = changed_address(vault, &tree, id)? {
                let new = crate::team::address(&tree, id)?;
                return Err(AppError::TeamAddress { old, new });
            }
        }
        let typed = crate::target::TypedLogin {
            username: Some(username),
            password,
            device: None,
        };
        let mut login = OwnLogin::typed(typed, own_login(vault, id)?);
        login.key_path = key_path.filter(|path| !path.trim().is_empty());
        save_own_login(vault, &tree, id, login)
    })
    .await?;
    state_of(&state).await
}

/// Forget the person's own login for a team host.
#[tauri::command]
pub async fn team_clear_login(id: String, state: State<'_, AppState>) -> AppResult<TeamStateDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| delete_own_login(vault, id)).await?;
    state_of(&state).await
}

/// The person has compared the addresses and wants to use the new one.
#[tauri::command]
pub async fn team_accept_address(id: String, state: State<'_, AppState>) -> AppResult<()> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        accept_address(vault, &full_tree(vault)?, id)
    })
    .await
}

/// Personal look of a team host or folder. What is `None` stays; an empty
/// colour is none.
#[tauri::command]
pub async fn team_set_prefs(
    id: String,
    favorite: Option<bool>,
    color: Option<String>,
    expanded: Option<bool>,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        Prefs::change(vault, id, |own| {
            own.favorite = favorite.unwrap_or(own.favorite);
            own.expanded = expanded.unwrap_or(own.expanded);
            if let Some(color) = color {
                own.color = Some(color).filter(|color| !color.is_empty());
            }
        })
    })
    .await?;
    state_of(&state).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_the_administrator_is_found_in_the_own_home() {
        let home = Path::new("/home/ayse");
        let own = |path: &str| in_own_home(path, home).map(|p| p.display().to_string());
        assert_eq!(
            own(r"C:\Users\ahmet\Firma\IT - Belgeler\RustRemote").as_deref(),
            Some("/home/ayse/Firma/IT - Belgeler/RustRemote")
        );
        assert_eq!(own("/home/ahmet/x").as_deref(), Some("/home/ayse/x"));
        assert_eq!(own(r"\\server\share\list"), None);
        assert_eq!(own(r"C:\Users"), None);
    }
}
