//! The terminals a connection can be sent to.
use super::Target;
use crate::{live::Live, terminal::InputTarget};
use sheprd_client::protocol::ClientShellSnapshot;
use std::sync::Arc;

/// What the newest state of one connection can be sent to. Cheap to make
/// for every event: it shares the snapshot and copies one name.
#[derive(Clone, Default)]
pub(crate) struct Reach {
    /// `None` while the connection takes no input.
    snapshot: Option<Arc<ClientShellSnapshot>>,
    popup: Option<String>,
    /// Herdr 2: the terminals the worker is attached to. Its snapshot lists
    /// the drawn tab only, and a pane whose program ended with it.
    attached: Option<Arc<Vec<String>>>,
}

impl Reach {
    pub(crate) fn of(live: &Live) -> Self {
        if !live.link_up() {
            return Self::default();
        }
        Self {
            snapshot: live
                .pending_snapshot
                .as_ref()
                .or(live.snapshot.as_ref())
                .cloned(),
            popup: live.popup().map(str::to_owned),
            attached: live.core.attached.clone(),
        }
    }

    /// Whether the connection still has `target`. The caller compares the
    /// generation: a state does not know which connection it is of.
    pub(crate) fn holds(&self, target: &Target) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        snapshot.boot_id == target.boot
            && match &target.target {
                InputTarget::Popup(id) => self.popup.as_ref() == Some(id),
                InputTarget::Pane(id) => match &self.attached {
                    Some(attached) => attached.contains(id),
                    None => {
                        snapshot.focused_pane_id.as_ref() == Some(id)
                            || snapshot.panes.iter().any(|pane| &pane.pane_id == id)
                    }
                },
            }
    }

    /// Every terminal `holds` answers yes for.
    pub(crate) fn targets(&self, generation: u64) -> Vec<Target> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let named = |target| Target {
            generation,
            boot: snapshot.boot_id.clone(),
            target,
        };
        let popup = self.popup.iter().cloned().map(InputTarget::Popup);
        let mut panes = match &self.attached {
            Some(attached) => attached.to_vec(),
            None => snapshot
                .panes
                .iter()
                .map(|pane| pane.pane_id.clone())
                .collect(),
        };
        if self.attached.is_none()
            && let Some(focused) = &snapshot.focused_pane_id
            && !panes.contains(focused)
        {
            panes.push(focused.clone());
        }
        popup
            .chain(panes.into_iter().map(InputTarget::Pane))
            .map(named)
            .collect()
    }
}
