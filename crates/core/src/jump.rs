//! Jump servers: SSH hosts through which other hosts are reached.
//!
//! A host or folder names a saved host ([`Settings::jump`]). A folder may hold
//! its jump server too: that one takes the setting from the folder like all the
//! others, and connects directly. The jump server may need one itself.

use crate::error::{CoreError, Result};
use crate::id::NodeId;
use crate::inherit::Inheritable;
use crate::settings::Settings;
use crate::tree::{ConnectionTree, NodeKind};

/// Jump servers one after the other; more is a mistake.
pub const MAX_JUMPS: usize = 5;

/// Lead `settings` to the new id of its jump server, if `new` knows one.
pub fn remap_jump(settings: &mut Settings, new: impl Fn(NodeId) -> Option<NodeId>) {
    if let Inheritable::Value(Some(jump)) = &mut settings.jump {
        if let Some(id) = new(*jump) {
            *jump = id;
        }
    }
}

impl ConnectionTree {
    /// The jump server of the connection `id`, own or from a folder above.
    /// A host is never its own.
    pub fn jump_of(&self, id: NodeId) -> Result<Option<NodeId>> {
        let resolved = self.resolve_settings(id)?;
        Ok(resolved
            .jump
            .filter(|jump| *jump != id && resolved.protocol.on_network()))
    }

    /// The jump servers on the way to `id`, in the order they are connected
    /// to; empty = directly. A jump server that is gone is an error: who set
    /// one does not expect a direct connection.
    pub fn jump_route(&self, id: NodeId) -> Result<Vec<NodeId>> {
        let mut route = Vec::new();
        let mut at = id;
        while let Some(jump) = self.jump_of(at)? {
            let host = self
                .get(jump)
                .filter(|node| matches!(node.kind, NodeKind::Connection(_)))
                .ok_or(CoreError::JumpMissing)?;
            if !self.resolve_settings(jump)?.protocol.supports_sftp() {
                return Err(CoreError::JumpNotSsh(host.name.clone()));
            }
            if jump == id || route.contains(&jump) || route.len() == MAX_JUMPS {
                return Err(CoreError::JumpLoop(host.name.clone()));
            }
            route.push(jump);
            at = jump;
        }
        route.reverse();
        Ok(route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Protocol;
    use crate::tree::Connection;

    fn host(protocol: Protocol) -> Connection {
        Connection {
            host: "192.0.2.1".into(),
            settings: Settings {
                protocol: Inheritable::Value(protocol),
                ..Settings::default()
            },
            ..Connection::default()
        }
    }

    fn via(tree: &mut ConnectionTree, id: NodeId, jump: Option<NodeId>) {
        tree.get_mut(id).unwrap().settings_mut().jump = Inheritable::Value(jump);
    }

    #[test]
    fn a_folder_leads_its_hosts_through_a_jump_server_in_it() {
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "Site").unwrap();
        let rack = tree.add_folder(Some(site), "Rack").unwrap();
        let gate = tree
            .add_connection(Some(site), "gate", host(Protocol::Ssh))
            .unwrap();
        let pc = tree
            .add_connection(Some(rack), "pc", host(Protocol::Rdp))
            .unwrap();
        let near = tree
            .add_connection(Some(rack), "near", host(Protocol::Rdp))
            .unwrap();
        let cable = tree
            .add_connection(Some(rack), "cable", host(Protocol::Serial))
            .unwrap();
        via(&mut tree, site, Some(gate));
        via(&mut tree, near, None);
        assert_eq!(tree.jump_route(pc), Ok(vec![gate]));
        for direct in [gate, near, cable] {
            assert_eq!(tree.jump_route(direct), Ok(vec![]));
        }

        // A copy of the folder uses the copied jump server.
        let (copy, pairs) = tree.duplicate_node(site).unwrap();
        let of = |id| pairs.iter().find(|pair| pair.0 == id).unwrap().1;
        assert_eq!(tree.jump_route(of(pc)), Ok(vec![of(gate)]));
        assert_eq!(tree.jump_route(of(gate)), Ok(vec![]));
        // A copied host keeps the one it had.
        let (pc2, _) = tree.duplicate_node(pc).unwrap();
        assert_eq!(tree.jump_route(pc2), Ok(vec![gate]));

        // So does a branch that comes back under new ids.
        let branch = tree.clone().branch(copy).unwrap();
        let back = tree.graft(branch, None, 0).unwrap()[0];
        let gate = tree.children(Some(back)).unwrap()[1];
        assert_eq!(tree.get(back).unwrap().settings().jump, Some(gate).into());
    }

    #[test]
    fn jump_servers_can_need_one_themselves_but_not_in_a_circle() {
        let mut tree = ConnectionTree::new();
        let mut add = |name: &str, protocol| tree.add_connection(None, name, host(protocol));
        let ids: Vec<NodeId> = (0..7)
            .map(|n| add(&n.to_string(), Protocol::Ssh).unwrap())
            .collect();
        let web = add("web", Protocol::Web).unwrap();
        for pair in ids.windows(2).take(MAX_JUMPS) {
            via(&mut tree, pair[0], Some(pair[1]));
        }
        assert_eq!(
            tree.jump_route(ids[0]),
            Ok(vec![ids[5], ids[4], ids[3], ids[2], ids[1]])
        );
        via(&mut tree, ids[5], Some(ids[6]));
        assert_eq!(
            tree.jump_route(ids[0]),
            Err(CoreError::JumpLoop("6".into()))
        );
        via(&mut tree, ids[1], Some(ids[0]));
        assert_eq!(
            tree.jump_route(ids[0]),
            Err(CoreError::JumpLoop("0".into()))
        );
        via(&mut tree, ids[0], Some(web));
        assert_eq!(
            tree.jump_route(ids[0]),
            Err(CoreError::JumpNotSsh("web".into()))
        );
        let folder = tree.add_folder(None, "f").unwrap();
        for gone in [NodeId::new(), folder] {
            via(&mut tree, ids[0], Some(gone));
            assert_eq!(tree.jump_route(ids[0]), Err(CoreError::JumpMissing));
        }
    }
}
