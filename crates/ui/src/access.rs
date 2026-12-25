// SPDX-License-Identifier: GPL-3.0-only
//! What a screen reader needs beyond the tree of controls itself.
use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate};
use std::collections::HashMap;

/// The latest complete description of a screen.
#[derive(Default)]
pub struct Snapshot {
    nodes: HashMap<NodeId, Node>,
}

impl Snapshot {
    /// egui sends the whole tree every time.
    pub fn new(update: &TreeUpdate) -> Self {
        Self {
            nodes: update.nodes.iter().cloned().collect(),
        }
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|(_, n)| n.children().contains(&id))
            .map(|(p, _)| *p)
    }

    /// The reader moved to `id`. If that is outside the visible part of its list, this is the
    /// request that brings it into view; Android leaves that to the app.
    pub fn reveal(&self, id: NodeId) -> Option<ActionRequest> {
        let bounds = self.nodes.get(&id)?.bounds()?;
        let mut at = id;
        while let Some(parent) = self.parent(at) {
            let node = self.nodes.get(&parent)?;
            if node.role() == Role::ScrollView {
                let view = node.bounds()?;
                let inside = bounds.y0 >= view.y0 - 1.0 && bounds.y1 <= view.y1 + 1.0;
                return (!inside).then_some(ActionRequest {
                    action: Action::ScrollIntoView,
                    target_tree: TreeId::ROOT,
                    target_node: id,
                    data: None,
                });
            }
            at = parent;
        }
        None
    }
}
