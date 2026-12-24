//! Changes to several hosts at once: preview, save, undo.

use rustremote_core::bulk::{self, BulkChange, BulkField, BulkOutcome};
use rustremote_core::colors::clean_color;
use rustremote_core::device_kind::clean_device_kind;
use rustremote_core::icons::normalize_icon;
use rustremote_core::{Inheritable, NodeId};
use rustremote_storage::Vault;
use serde::Serialize;
use tauri::State;

use crate::commands::node::check_management;
use crate::commands::tree::parse_id;
use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// What a change does, or would do.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkSummary {
    /// Hosts in the selection, those in selected folders included.
    pub hosts: usize,
    /// Hosts that get a new value, in the order of the tree.
    pub changed: Vec<String>,
    /// Nodes that move.
    pub moved: usize,
    /// How many hosts each setting changes on.
    pub fields: Vec<(BulkField, usize)>,
    /// How many hosts get a new icon.
    pub icons: usize,
    /// How many hosts get a new port.
    pub ports: usize,
    /// How many hosts get or lose a tag.
    pub tags: usize,
    /// Hosts that get a new user name but keep a password of their own.
    pub own_passwords: usize,
}

impl From<&BulkOutcome> for BulkSummary {
    fn from(out: &BulkOutcome) -> Self {
        Self {
            hosts: out.hosts.len(),
            changed: out.changed.iter().map(ToString::to_string).collect(),
            moved: out.moved,
            fields: out.fields.clone(),
            icons: out.icons,
            ports: out.ports,
            tags: out.tags,
            own_passwords: out.own_passwords,
        }
    }
}

/// Result of [`bulk_edit`].
#[derive(Debug, Clone, Serialize)]
pub struct BulkSaved {
    /// Updated tree.
    pub tree: TreeDto,
    /// What was done.
    pub summary: BulkSummary,
}

/// Result of [`bulk_undo`].
#[derive(Debug, Clone, Serialize)]
pub struct BulkUndone {
    /// Updated tree.
    pub tree: TreeDto,
    /// Nodes that got their old values or place back.
    pub restored: usize,
}

fn parse_ids(ids: &[String]) -> AppResult<Vec<NodeId>> {
    ids.iter().map(|id| parse_id(id)).collect()
}

/// Same rules as for a single host: no spaces around names, empty = none.
fn clean(mut change: BulkChange) -> AppResult<BulkChange> {
    let settings = &mut change.settings;
    for text in [
        &mut settings.username,
        &mut settings.domain,
        &mut settings.panel,
    ] {
        if let Inheritable::Value(value) = text {
            *value = value
                .take()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty());
        }
    }
    clean_color(&mut settings.color);
    check_management(settings)?;
    clean_device_kind(&mut settings.device_kind);
    if change.port.is_some_and(|port| port.port == Some(0)) {
        return Err(AppError::Invalid("port 0 is not a port".into()));
    }
    if let Some(icon) = &mut change.icon {
        icon.name = icon.name.as_deref().and_then(normalize_icon);
    }
    Ok(change)
}

/// Count what a change would do. Nothing is saved.
#[tauri::command]
pub async fn bulk_preview(
    ids: Vec<String>,
    change: BulkChange,
    state: State<'_, AppState>,
) -> AppResult<BulkSummary> {
    let (ids, change) = (parse_ids(&ids)?, clean(change)?);
    with_vault(state.vault_slot(), move |vault| {
        let out = bulk::apply(&mut vault.load_tree()?, &ids, &change)?;
        Ok(BulkSummary::from(&out))
    })
    .await
}

/// Make a change to every selected host and remember how to take it back.
#[tauri::command]
pub async fn bulk_edit(
    ids: Vec<String>,
    change: BulkChange,
    state: State<'_, AppState>,
) -> AppResult<BulkSaved> {
    let (ids, change) = (parse_ids(&ids)?, clean(change)?);
    let (saved, undo) = with_vault(state.vault_slot(), move |vault| {
        let (tree, out) = edit(vault, &ids, &change)?;
        let saved = BulkSaved {
            tree,
            summary: BulkSummary::from(&out),
        };
        Ok((saved, out.undo))
    })
    .await?;
    state.set_bulk_undo(Some(undo));
    Ok(saved)
}

fn edit(
    vault: &mut Vault,
    ids: &[NodeId],
    change: &BulkChange,
) -> AppResult<(TreeDto, BulkOutcome)> {
    let mut tree = vault.load_tree()?;
    let out = bulk::apply(&mut tree, ids, change)?;
    vault.save_tree(&tree)?;
    tracing::info!(
        changed = out.changed.len(),
        moved = out.moved,
        "several hosts changed at once"
    );
    Ok((TreeDto::from_tree(&tree), out))
}

/// Take the last change to several hosts back.
#[tauri::command]
pub async fn bulk_undo(state: State<'_, AppState>) -> AppResult<BulkUndone> {
    let Some(undo) = state.bulk_undo() else {
        return Err(AppError::Invalid("there is nothing to take back".into()));
    };
    let undone = with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let restored = undo.apply(&mut tree);
        vault.save_tree(&tree)?;
        Ok(BulkUndone {
            tree: TreeDto::from_tree(&tree),
            restored,
        })
    })
    .await?;
    state.set_bulk_undo(None);
    Ok(undone)
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection, ConnectionTree, Settings};
    use rustremote_crypto::SecretString;

    use super::*;

    #[test]
    fn a_change_is_saved_as_a_whole_or_not_at_all() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "site").unwrap();
        let host = tree
            .add_connection(Some(folder), "host", Connection::default())
            .unwrap();
        vault.save_tree(&tree).unwrap();

        // Two values, and a folder that would go into itself.
        let request = |parent: Option<NodeId>| {
            clean(
                serde_json::from_value(serde_json::json!({
                    "fields": ["username", "panel", "color"],
                    "settings": { "username": { "value": " ops " }, "panel": { "value": "  " }, "color": { "value": "mauve" } },
                    "icon": { "name": "no-such-icon" },
                    "move_to": { "parent": parent },
                }))
                .unwrap(),
            )
            .unwrap()
        };
        assert!(edit(&mut vault, &[folder], &request(Some(folder))).is_err());
        assert_eq!(vault.load_tree().unwrap(), tree);

        let (_, out) = edit(&mut vault, &[folder], &request(None)).unwrap();
        let saved = vault.load_tree().unwrap();
        assert_eq!(
            saved.get(host).unwrap().settings(),
            &Settings {
                username: Inheritable::Value(Some("ops".into())),
                panel: Inheritable::Value(None),
                color: Inheritable::Value(None),
                ..Settings::default()
            }
        );
        assert_eq!((out.changed, out.moved, out.icons), (vec![host], 0, 0));
        let zero = serde_json::json!({ "port": { "port": 0 } });
        assert!(clean(serde_json::from_value(zero).unwrap()).is_err());
    }
}
