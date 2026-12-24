//! Search and rules over the newest stored configuration of every device.
//! Nothing connects: the answer is as old as the backup.

use rustremote_core::config_search::{
    audit_config, built_in_rules, search_config, AuditRule, AuditRules, Found, Verdict,
};
use rustremote_core::device_config::ConfigKind;
use rustremote_core::NodeId;
use rustremote_storage::Vault;
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

use super::config_backup::text_of;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::team::full_tree;

/// Run `look` over the newest configuration of every device in the tree.
async fn in_every_config<T, F>(state: &AppState, look: F) -> AppResult<Vec<T>>
where
    T: Send + 'static,
    F: Fn(NodeId, Uuid, ConfigKind, &str) -> T + Clone + Send + 'static,
{
    let versions = with_vault(state.vault_slot(), |vault| {
        Ok(vault.newest_device_configs(&*full_tree(vault)?)?)
    })
    .await?;
    let mut all = Vec::with_capacity(versions.len());
    for version in versions {
        let id = version.id;
        // One at a time: the vault is free for others in between.
        let text = match with_vault(state.vault_slot(), move |vault| text_of(vault, id)).await {
            // Deleted meanwhile.
            Err(AppError::Invalid(_)) => continue,
            other => other?,
        };
        let look = look.clone();
        let found = tokio::task::spawn_blocking(move || {
            look(version.node_id, version.id, version.meta.kind, &text)
        });
        all.push(found.await?);
    }
    Ok(all)
}

/// What a search found in the configuration of one device.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceFound {
    /// Tree node id.
    node_id: NodeId,
    /// The configuration that was searched.
    version: Uuid,
    #[serde(flatten)]
    found: Found,
}

/// Look for `text` in the newest configuration of every device.
#[tauri::command]
pub async fn config_search(
    text: String,
    state: State<'_, AppState>,
) -> AppResult<Vec<DeviceFound>> {
    if text.trim().is_empty() {
        return Err(AppError::Invalid("nothing to look for".into()));
    }
    in_every_config(&state, move |node_id, version, kind, config| DeviceFound {
        node_id,
        version,
        found: search_config(kind, config, &text).unwrap_or_default(),
    })
    .await
}

/// What the rules say about one device.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAudit {
    /// Tree node id.
    node_id: NodeId,
    /// The configuration that was checked.
    version: Uuid,
    /// In the order of the rules; `None` if a rule is not for this maker.
    verdicts: Vec<Option<Verdict>>,
}

/// The rules and what they say about every device.
#[derive(Debug, Serialize)]
pub struct Audit {
    rules: Vec<AuditRule>,
    devices: Vec<DeviceAudit>,
}

/// Check the newest configuration of every device against the active rules.
#[tauri::command]
pub async fn config_audit(state: State<'_, AppState>) -> AppResult<Audit> {
    let rules = with_vault(state.vault_slot(), |vault| {
        Ok(vault.audit_rules()?.active())
    })
    .await?;
    let mine = rules.clone();
    let devices = in_every_config(&state, move |node_id, version, kind, config| DeviceAudit {
        node_id,
        version,
        verdicts: mine
            .iter()
            .map(|rule| audit_config(kind, config, rule))
            .collect(),
    })
    .await?;
    Ok(Audit { rules, devices })
}

/// The rules for the editor.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleList {
    built_in: Vec<AuditRule>,
    rules: AuditRules,
}

/// The rules that come with the app and the person's own.
#[tauri::command]
pub async fn audit_rules_get(state: State<'_, AppState>) -> AppResult<RuleList> {
    let rules = with_vault(state.vault_slot(), |vault| Ok(vault.audit_rules()?)).await?;
    Ok(RuleList {
        built_in: built_in_rules(),
        rules,
    })
}

/// Store the person's rules and which of the others are off.
#[tauri::command]
pub async fn audit_rules_save(rules: AuditRules, state: State<'_, AppState>) -> AppResult<()> {
    let rules = rules.checked()?;
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.set_audit_rules(&rules)?)
    })
    .await
}

/// Add the rules of a backup. What exists here is kept.
pub fn restore(vault: &Vault, saved: &AuditRules) -> AppResult<()> {
    let here = vault.audit_rules()?;
    let mut rules = here.clone();
    if here == AuditRules::default() {
        rules.off.clone_from(&saved.off);
    }
    for rule in &saved.own {
        let same = |known: &AuditRule| known.name == rule.name && known.parts == rule.parts;
        if rules.own.iter().any(same) {
            continue;
        }
        let mut new = rule.clone();
        if rules.own.iter().any(|known| known.id == new.id) {
            new.id = Uuid::new_v4().to_string();
        }
        rules.own.push(new);
    }
    // A rule that this version does not accept must not stop a restore.
    match rules.checked() {
        Ok(rules) if rules != here => Ok(vault.set_audit_rules(&rules)?),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use rustremote_core::config_search::RulePart;
    use rustremote_crypto::SecretString;

    use super::*;

    #[test]
    fn a_restore_adds_rules_once_and_keeps_what_is_here() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let rule = |id: &str, line: &str| AuditRule {
            id: id.into(),
            name: "Saat".into(),
            parts: [(
                ConfigKind::Cisco,
                RulePart {
                    must: vec![line.into()],
                    must_not: Vec::new(),
                },
            )]
            .into(),
        };
        let saved = AuditRules {
            off: vec!["http".into()],
            own: vec![rule("a", "ntp server *")],
        };
        restore(&vault, &saved).unwrap();
        restore(&vault, &saved).unwrap();
        assert_eq!(vault.audit_rules().unwrap(), saved);

        let other = AuditRules {
            off: vec!["ntp".into()],
            own: vec![rule("a", "sntp server *")],
        };
        restore(&vault, &other).unwrap();
        let rules = vault.audit_rules().unwrap();
        assert_eq!((rules.off, rules.own.len()), (saved.off, 2));
        assert_ne!(rules.own[1].id, "a");
    }
}
