//! Workspaces: tabs that are opened together under one name.
//!
//! Only references to saved hosts are stored, no address and no login. Hosts
//! deleted later stay in the list and are passed over when it is opened.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::NodeId;

/// Most tabs a layout can hold.
pub const MAX_TABS: usize = 32;
const MAX_NAME_CHARS: usize = 80;
/// Smallest share of a split pane, as in the UI.
const MIN_RATIO: f64 = 0.15;

/// One tab of a layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutTab {
    /// The saved host.
    pub node: NodeId,
    /// The host's management page instead of its own connection.
    #[serde(default)]
    pub management: bool,
    /// The SFTP panel is open.
    #[serde(default)]
    pub sftp: bool,
}

/// How two terminals share the tab area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitDirection {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// Two tabs shown together, as positions in [`Layout::tabs`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutSplit {
    /// Tab on the left or at the top.
    pub first: usize,
    /// The other tab.
    pub second: usize,
    /// Arrangement of the two.
    pub direction: SplitDirection,
    /// Share of the first pane, 0 to 1.
    pub ratio: f64,
}

/// Tabs in their order, with the split screens among them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// The tabs from left to right.
    pub tabs: Vec<LayoutTab>,
    /// Pairs shown together.
    #[serde(default)]
    pub splits: Vec<LayoutSplit>,
    /// Position of the tab in front.
    #[serde(default)]
    pub active: Option<usize>,
}

impl Layout {
    /// The layout with at most [`MAX_TABS`] tabs and only splits that make sense.
    pub fn cleaned(mut self) -> Self {
        self.tabs.truncate(MAX_TABS);
        let count = self.tabs.len();
        let mut used = vec![false; count];
        self.splits.retain_mut(|split| {
            let (a, b) = (split.first, split.second);
            if a == b || a >= count || b >= count || used[a] || used[b] || !split.ratio.is_finite()
            {
                return false;
            }
            used[a] = true;
            used[b] = true;
            split.ratio = split.ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            true
        });
        self.active = self.active.filter(|at| *at < count);
        self
    }

    /// The same layout with other hosts; tabs without a new host are left out.
    pub fn with_hosts(&self, new_host: impl Fn(NodeId) -> Option<NodeId>) -> Self {
        let mut tabs = Vec::new();
        let places: Vec<Option<usize>> = self
            .tabs
            .iter()
            .map(|tab| {
                let node = new_host(tab.node)?;
                tabs.push(LayoutTab {
                    node,
                    ..tab.clone()
                });
                Some(tabs.len() - 1)
            })
            .collect();
        let place = |at: usize| places.get(at).copied().flatten();
        let splits = self
            .splits
            .iter()
            .filter_map(|split| {
                Some(LayoutSplit {
                    first: place(split.first)?,
                    second: place(split.second)?,
                    ..split.clone()
                })
            })
            .collect();
        Self {
            tabs,
            splits,
            active: self.active.and_then(place),
        }
    }
}

/// A named layout such as "Morning check".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    /// Unique identifier.
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// What it opens.
    pub layout: Layout,
}

impl Workspace {
    /// The workspace with a tidy name and layout.
    pub fn checked(self) -> Result<Self> {
        let name = self.name.trim();
        let layout = self.layout.cleaned();
        if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || layout.tabs.is_empty() {
            return Err(CoreError::InvalidWorkspace);
        }
        Ok(Self {
            id: self.id,
            name: name.to_owned(),
            layout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(count: usize, splits: &[(usize, usize, f64)], active: Option<usize>) -> Layout {
        Layout {
            tabs: (0..count)
                .map(|_| LayoutTab {
                    node: NodeId::new(),
                    management: false,
                    sftp: false,
                })
                .collect(),
            splits: splits
                .iter()
                .map(|&(first, second, ratio)| LayoutSplit {
                    first,
                    second,
                    direction: SplitDirection::Row,
                    ratio,
                })
                .collect(),
            active,
        }
    }

    #[test]
    fn a_name_and_a_tab_are_needed() {
        let workspace = |name: &str, count| Workspace {
            id: Uuid::nil(),
            name: name.into(),
            layout: layout(count, &[], None),
        };
        assert_eq!(workspace(" Sabah ", 1).checked().unwrap().name, "Sabah");
        for bad in [
            workspace(" ", 1),
            workspace("a", 0),
            workspace(&"a".repeat(81), 1),
        ] {
            assert_eq!(bad.checked(), Err(CoreError::InvalidWorkspace));
        }
    }

    #[test]
    fn impossible_splits_are_dropped() {
        let clean = layout(
            4,
            &[
                (0, 1, 0.01),
                (1, 2, 0.5),
                (2, 2, 0.5),
                (2, 9, 0.5),
                (2, 3, f64::NAN),
                (3, 2, 0.4),
            ],
            Some(4),
        )
        .cleaned();
        let kept: Vec<_> = clean
            .splits
            .iter()
            .map(|s| (s.first, s.second, s.ratio))
            .collect();
        assert_eq!(kept, [(0, 1, 0.15), (3, 2, 0.4)]);
        assert_eq!(clean.active, None);

        let long = layout(MAX_TABS + 2, &[(0, MAX_TABS, 0.5)], None).cleaned();
        assert_eq!((long.tabs.len(), long.splits.len()), (MAX_TABS, 0));
    }

    #[test]
    fn a_missing_host_takes_its_split_along() {
        let old = layout(4, &[(0, 1, 0.5), (3, 2, 0.4)], Some(3));
        let gone = old.tabs[0].node;
        let new = old.with_hosts(|id| (id != gone).then_some(id));
        assert_eq!(new.tabs, old.tabs[1..]);
        assert_eq!((new.splits[0].first, new.splits[0].second), (2, 1));
        assert_eq!((new.splits.len(), new.active), (1, Some(2)));
    }

    #[test]
    fn stored_text_stays_readable() {
        let json = r#"{"tabs":[{"node":"00000000-0000-0000-0000-000000000000"},{"node":"00000000-0000-0000-0000-000000000001","sftp":true}],"splits":[{"first":0,"second":1,"direction":"column","ratio":0.5}]}"#;
        let layout: Layout = serde_json::from_str(json).unwrap();
        assert!(layout.tabs[1].sftp && !layout.tabs[0].management);
        assert_eq!(layout.splits[0].direction, SplitDirection::Column);
    }
}
