//! A tab or a pane moved beside another pane (herdr-app #1648). In the
//! shared layout it is one intent, drawn once the document has it; among
//! the iPad's own tabs the two trees change here. No terminal ends.
use super::{
    active::Active,
    panes::{Done, PROTECTED, Panes},
};
use crate::core::{
    herdr_doc::{Intent, new_id},
    herdr_doc_move::{Moved, Side, moved},
    pane_tree::Node,
    store::{Saved, Workspace},
};

const GONE: &str = "This pane or tab changed; try again";

impl Panes<'_> {
    pub(super) fn move_beside(
        &mut self,
        workspace: &mut Workspace,
        active: &mut Active,
        what: &Moved,
        (beside, side): (&str, Side),
    ) -> crate::Result<Done> {
        if self.doc.drawing_space() {
            let container = new_id("s").map_err(|error| crate::Error::Ssh(error.to_string()))?;
            let sent = self.doc.layout_written(
                self.writer,
                Intent::Move {
                    what: what.clone(),
                    beside: beside.to_owned(),
                    side,
                    new_container: container,
                },
            );
            return Ok(match sent {
                Ok(()) => Done::Nothing,
                Err(error) => Done::Refused(error.to_string()),
            });
        }
        let holds = |saved: &Saved, pane: &str| saved.ids.iter().any(|id| id.as_str() == pane);
        let tabs = &workspace.tabs;
        let from = tabs.iter().position(|tab| match what {
            Moved::Tab(id) => tab.id == *id,
            Moved::Pane(pane) => holds(&tab.layout, pane),
        });
        let to = tabs.iter().position(|tab| holds(&tab.layout, beside));
        let (Some(from), Some(to)) = (from, to) else {
            return Ok(Done::Refused(GONE.into()));
        };
        let itself = matches!(what, Moved::Pane(pane) if pane == beside);
        if itself || (from == to && matches!(what, Moved::Tab(_))) {
            return Ok(Done::Nothing);
        }
        let (source, target) = (&tabs[from].layout, &tabs[to].layout);
        if source.protected || target.protected {
            return Ok(Done::Refused(PROTECTED.into()));
        }
        let (Some(taken), Some(tree)) = (source.layout(), target.layout()) else {
            return Ok(Done::Refused(GONE.into()));
        };
        let (rest, tree) = match moved((from != to).then_some(&taken), &tree, what, (beside, side))
        {
            Ok(trees) => trees,
            Err(error) => return Ok(Done::Refused(error.to_string())),
        };
        let drawn = workspace
            .tabs
            .get(workspace.active)
            .map(|tab| tab.id.clone());
        let next = laid(target, tree)?;
        let left = rest.map(|rest| laid(source, rest)).transpose()?;
        workspace.tabs[to].layout = next;
        if let Some(left) = left {
            workspace.tabs[from].layout = left;
        } else if from != to {
            let gone = workspace.tabs.remove(from);
            match workspace
                .tabs
                .iter()
                .position(|tab| Some(&tab.id) == drawn.as_ref())
            {
                Some(active) => workspace.active = active,
                // The drawn tab moved: where it went is drawn now.
                None => workspace.active = to - usize::from(from < to),
            }
            tracing::info!(tab = %gone.id, "Herdr 2 tab moved into another");
        }
        *active = Active::attach(self.backend, workspace, self.size, self.column)?;
        Ok(Done::Changed)
    }
}

/// `saved` with the panes of `tree`; the pane in use stays in use.
fn laid(saved: &Saved, tree: Node) -> crate::Result<Saved> {
    let ids = tree
        .terminals()
        .into_iter()
        .map(|id| sheprd_backend::TerminalId::new(id.to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    let focused = saved.ids.get(saved.active);
    let active = ids.iter().position(|id| Some(id) == focused).unwrap_or(0);
    let vertical = match &tree {
        Node::Split { axis, .. } => axis.vertical(),
        Node::Terminal { .. } => saved.vertical,
    };
    Ok(Saved {
        active,
        vertical,
        zoomed: false,
        tree: (ids.len() > 1).then_some(tree),
        protected: false,
        ids,
        ..Saved::default()
    })
}
