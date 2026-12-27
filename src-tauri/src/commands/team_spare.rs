//! The spare key of a team list: a file with a key of its own, for the day the
//! computer of the only administrator is lost. See `docs/team-list.md`.

use std::io::{ErrorKind, Write as _};
use std::path::Path;

use rustremote_crypto::SecretString;
use rustremote_proto_ssh::ProtoSshError;
use rustremote_storage::Vault;
use rustremote_team::sync::Location;
use rustremote_team::{Place, Spare, Store, TeamError, TeamList};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::commands::team::{
    keep, leads_to, now, parse_list, place, read_coded, state_of, InviteDto, PlaceDto, TeamStateDto,
};
use crate::commands::team_edit::change;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::team::store::AnyStore;
use crate::team::{identity, list_ids, load_list, need_identity, sftp_login, Identity};

/// A new spare key.
#[derive(Serialize)]
pub struct SpareDto {
    /// Opens the file; shown once.
    code: String,
    state: TeamStateDto,
}

/// Write the file and check that it opens; returns its code. A file that is
/// there already may be the only copy of another key and is never replaced.
fn write_spare(path: &Path, spare: &Spare) -> AppResult<SecretString> {
    let io = |err: std::io::Error| AppError::Io(err.to_string());
    let (content, code) = spare.seal()?;
    let file = crate::private_files::options()
        .write(true)
        .create_new(true)
        .open(path);
    let mut file = file.map_err(|err| match err.kind() {
        ErrorKind::AlreadyExists => ProtoSshError::AlreadyExists.into(),
        _ => io(err),
    })?;
    let written = file.write_all(&content).and_then(|()| file.sync_all());
    drop(file);
    let checked = written.map_err(io).and_then(|()| {
        let there = Spare::open(&std::fs::read(path).map_err(io)?, &code)?;
        if there.keys != spare.keys {
            return Err(TeamError::NotAFile.into());
        }
        Ok(())
    });
    if checked.is_err() {
        discard(path);
    }
    checked.map(|()| code)
}

/// Delete a file that was just written and is of no use.
fn discard(path: &Path) {
    if let Err(err) = std::fs::remove_file(path) {
        tracing::warn!("an unused spare key file could not be deleted: {err}");
    }
}

/// Make a spare key for a list, write it to `path` and add it to the list as an
/// administrator called `name`. The file is there before the key counts: a key
/// nobody has would only be in the way.
#[tauri::command]
pub async fn team_spare_make(
    list: String,
    path: String,
    name: String,
    state: State<'_, AppState>,
) -> AppResult<SpareDto> {
    let list = parse_list(&list)?;
    let spare = with_vault(state.vault_slot(), move |vault| {
        let known = load_list(vault, list)?;
        let me = identity(vault)?.ok_or(TeamError::NotAdmin)?;
        if !known.is_admin(me.public()) {
            return Err(TeamError::NotAdmin.into());
        }
        Ok(Spare::of(&known, &name)?)
    })
    .await?;
    let (spare, path, code) = tokio::task::spawn_blocking(move || {
        let code = write_spare(Path::new(&path), &spare)?;
        Ok::<_, AppError>((spare, path, code))
    })
    .await??;
    let added = change(&state, list, |list, me| {
        list.add_spare(&me.keys, &spare, now())
    });
    if let Err(err) = added.await {
        tokio::task::spawn_blocking(move || discard(Path::new(&path))).await?;
        return Err(err);
    }
    Ok(SpareDto {
        code: code.expose().to_owned(),
        state: state_of(&state).await?,
    })
}

/// Look at a spare key without using it.
#[tauri::command]
pub async fn team_spare_open(
    path: String,
    code: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<InviteDto> {
    let spare = read_coded(path, code, Spare::open).await?;
    // Said now and not after everything has been typed.
    with_vault(state.vault_slot(), |vault| {
        if identity(vault)?.is_none() && vault.is_passwordless()? {
            return Err(AppError::TeamMasterPassword);
        }
        Ok(())
    })
    .await?;
    leads_to(spare.invite, &app, &state).await
}

/// Take over the key of the server from the file, so that this person is warned
/// if it is another one today.
fn know_server(vault: &Vault, named: Location) -> AppResult<()> {
    if let Location::Sftp {
        host,
        port,
        fingerprint,
        ..
    } = named
    {
        if vault.known_host(&host, port)?.is_none() {
            vault.trust_host(&host, port, &fingerprint)?;
        }
    }
    Ok(())
}

/// Read the list and make `me` its administrator with the spare key, unless
/// they are one already.
async fn take<S: Store>(
    list: &mut TeamList,
    store: &S,
    spare: &Spare,
    me: &Identity,
) -> AppResult<()> {
    list.refresh(store, now()).await?;
    if !list.is_admin(me.public()) {
        let made = list.take_over(&spare.keys, &me.keys, &me.name, now())?;
        let (name, file, next, ()) = made;
        store.add(&Place::List, &name, &file).await?;
        *list = next;
    }
    // From here on the person is administrator, whatever else goes wrong.
    if let Err(err) = list.read_requests(store, now()).await {
        tracing::warn!("requests to the list were not read: {err}");
    }
    Ok(())
}

/// Use a spare key: this person becomes administrator of its list. The key
/// itself is not stored on this computer.
///
/// `to` is where the list is now: the file can be years old, and the server may
/// have moved or have a new key since then. Without it the list has to be on
/// this computer already.
#[tauri::command]
pub async fn team_spare_use(
    path: String,
    code: String,
    to: Option<PlaceDto>,
    my_name: String,
    state: State<'_, AppState>,
) -> AppResult<TeamStateDto> {
    let spare = read_coded(path, code, Spare::open).await?;
    let _one = state.team_guard().lock().await;
    let invite = spare.invite.clone();
    let placed = match to {
        Some(to) => {
            let named = invite.location.clone();
            with_vault(state.vault_slot(), move |vault| know_server(vault, named)).await?;
            Some(place(to, None, &state).await?)
        }
        None => None,
    };
    let (mut list, login, me) = with_vault(state.vault_slot(), move |vault| {
        // What this computer knows about the list counts for more than what
        // was true when the key was made.
        let known = list_ids(vault)?.contains(&invite.team);
        let (list, login) = match placed {
            None => (
                load_list(vault, invite.team)?,
                sftp_login(vault, invite.team)?,
            ),
            Some((location, login)) if known => {
                let mut list = load_list(vault, invite.team)?;
                list.location = location;
                (list, login)
            }
            Some((location, login)) => (TeamList::invited(invite, location), login),
        };
        Ok((list, login, need_identity(vault, &my_name)?))
    })
    .await?;
    let store = AnyStore::open(&list.location, login.clone()).await?;
    let taken = take(&mut list, &store, &spare, &me).await;
    store.close().await;
    taken?;
    keep(list, login, &state).await?;
    state_of(&state).await
}

#[cfg(test)]
mod tests {
    use rustremote_team::Keys;
    use uuid::Uuid;

    use super::*;

    fn person(name: &str) -> Identity {
        Identity {
            name: name.into(),
            keys: Keys::generate(),
        }
    }

    /// A list in a folder of its own, with its administrator.
    async fn founded() -> (std::path::PathBuf, AnyStore, Identity, TeamList) {
        let dir = std::env::temp_dir().join(format!("rr-spare-{}", Uuid::new_v4()));
        let admin = person("A");
        let at = Location::Folder {
            path: dir.display().to_string(),
        };
        let store = AnyStore::open(&at, None).await.unwrap();
        let made = TeamList::found("Net", "A", &admin.keys, at, now(), |_| Ok(()));
        let (list, name, file) = made.unwrap();
        store.prepare(&Place::List).await.unwrap();
        store.add(&Place::List, &name, &file).await.unwrap();
        (dir, store, admin, list)
    }

    #[tokio::test]
    async fn the_file_opens_with_its_code_and_replaces_no_other() {
        let (dir, _, _, list) = founded().await;
        let path = dir.join("spare.rrkey");
        let spare = Spare::of(&list, "Spare key").unwrap();
        let code = write_spare(&path, &spare).unwrap();
        let file = std::fs::read(&path).unwrap();
        assert_eq!(Spare::open(&file, &code).unwrap().keys, spare.keys);

        let other = Spare::of(&list, "Spare key").unwrap();
        let err = write_spare(&path, &other).unwrap_err();
        assert_eq!(err.code(), "sftp_exists");
        assert_eq!(std::fs::read(&path).unwrap(), file);
        let nowhere = dir.join("missing").join("spare.rrkey");
        assert_eq!(write_spare(&nowhere, &other).unwrap_err().code(), "io");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_with_another_key_is_noticed() {
        let vault = Vault::open_in_memory().unwrap();
        let named = |fingerprint: &str| Location::Sftp {
            host: "store".into(),
            port: 22,
            path: "/x".into(),
            fingerprint: fingerprint.into(),
        };
        know_server(&vault, named("SHA256:old")).unwrap();
        let known = || vault.known_host("store", 22).unwrap();
        assert_eq!(known().as_deref(), Some("SHA256:old"));
        // What the person has agreed to since then stays.
        vault.trust_host("store", 22, "SHA256:new").unwrap();
        know_server(&vault, named("SHA256:old")).unwrap();
        assert_eq!(known().as_deref(), Some("SHA256:new"));
    }

    #[tokio::test]
    async fn a_new_computer_becomes_administrator_once() {
        let (dir, store, admin, list) = founded().await;
        let spare = Spare::of(&list, "Spare key").unwrap();
        let fresh = || TeamList::invited(spare.invite.clone(), list.location.clone());
        let me = person("B");
        // The file was written, but the key never reached the list.
        let err = take(&mut fresh(), &store, &spare, &me).await.unwrap_err();
        assert_eq!(err.code(), "team_spare_gone");

        let (name, file, ..) = list.add_spare(&admin.keys, &spare, now()).unwrap();
        store.add(&Place::List, &name, &file).await.unwrap();
        // Requests nobody can read do not get in the way.
        std::fs::write(dir.join("istekler"), b"").unwrap();
        let mut first = fresh();
        take(&mut first, &store, &spare, &me).await.unwrap();
        assert!(first.is_admin(me.public()));
        let mut again = fresh();
        take(&mut again, &store, &spare, &me).await.unwrap();
        assert_eq!((again.rev(), again.admins().len()), (first.rev(), 3));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
