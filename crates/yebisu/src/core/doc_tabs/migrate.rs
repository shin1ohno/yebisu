//! The one move of the iPad's saved `default` tabs into the document
//! (issue #144, Design G).
use super::{
    super::{
        herdr_doc::{Intent, MigratedTab},
        herdr_doc_sync::DocWriter,
        herdr_doc_tree::MAX_DEPTH,
        pane_tree::Node,
        store::Workspace,
    },
    DocTabs, id,
};

impl DocTabs {
    /// Whether the iPad's saved `default` tabs should move into the document
    /// now: it is readable, the tabs are there, and no migration ran before
    /// or is running (Design G, AC12).
    pub(in crate::core) fn migration_due(&self, workspace: &Workspace) -> bool {
        workspace.migrated.is_none()
            && self.migrating.is_none()
            && !self.tried
            && self.view().is_some()
            && self.local_tabs(workspace) > 0
    }

    /// Queues the one intent that moves every iPad-only tab into a new
    /// space "iPad" (decision 4), after `backup` kept the iPad file. The
    /// terminals keep no labels (Design G). Tried once per connection.
    pub(in crate::core) fn migrate(
        &mut self,
        writer: Option<&DocWriter>,
        workspace: &Workspace,
        backup: impl FnOnce() -> crate::Result<()>,
    ) -> crate::Result<()> {
        self.tried = true;
        let writer = writer.ok_or(crate::Error::CoreQueue)?;
        backup()?;
        let tabs = self
            .local(workspace)
            .iter()
            .map(|tab| {
                let panes = tab.layout.ids.iter().map(|terminal| {
                    Ok::<_, crate::Error>((id("p")?, terminal.as_str().to_owned()))
                });
                let tab_id = id("tb")?;
                let panes = panes.collect::<crate::Result<Vec<_>>>()?;
                // A tree deeper than a document may nest moves in flat.
                let tree = match tab
                    .layout
                    .tree
                    .as_ref()
                    .filter(|tree| tab.layout.ids.len() > 1 && tree.depth() < MAX_DEPTH)
                {
                    Some(tree) => Some(migrated_tree(tree, &tab_id, &panes)?),
                    None => None,
                };
                Ok(MigratedTab {
                    tab_id,
                    panes,
                    vertical: tab.layout.vertical,
                    tree,
                })
            })
            .collect::<crate::Result<Vec<_>>>()?;
        let space = id("sp")?;
        writer.send(Intent::Migrate {
            space_id: space.clone(),
            tabs,
        })?;
        self.migrating = Some((space, self.stats.finished));
        Ok(())
    }

    /// Records the migration once the document shows it: its space, or no
    /// iPad-only tab left (a migration that landed before). A migration
    /// that ended otherwise stays undone until the next connection.
    pub(super) fn settle_migration(&mut self, workspace: &mut Workspace) {
        if workspace.migrated.is_some() || self.view().is_none() {
            return;
        }
        let none_left = self.local_tabs(workspace) == 0;
        match self.migrating.clone() {
            Some((space, _)) if self.space(&space).is_some() || none_left => {
                workspace.migrated = Some(self.version);
                self.pending = Some(space);
                self.migrating = None;
            }
            Some((_, before)) if self.stats.finished > before => {
                self.migrating = None;
                self.tried = true;
            }
            Some(_) => {}
            // Nothing saved to move: there is nothing to migrate later.
            None if none_left && !self.tried => workspace.migrated = Some(self.version),
            None => {}
        }
    }
}

/// A saved tab's tree with the document's new ids: the panes' ids for its
/// leaves, new container ids, and the tab's id for its root (Design G).
fn migrated_tree(tree: &Node, tab_id: &str, panes: &[(String, String)]) -> crate::Result<Node> {
    let mut tree = tree.clone();
    let mut pending = vec![&mut tree];
    while let Some(node) = pending.pop() {
        match node {
            Node::Terminal { id: leaf, terminal } => {
                if let Some((pane, _)) = panes.iter().find(|(_, t)| t == terminal) {
                    leaf.clone_from(pane);
                }
            }
            Node::Split {
                id: split,
                children,
                ..
            } => {
                *split = id("s")?;
                pending.extend(children.iter_mut().map(|child| &mut child.node));
            }
        }
    }
    if let Node::Split { id: root, .. } = &mut tree {
        *root = tab_id.to_owned();
    }
    Ok(tree)
}
