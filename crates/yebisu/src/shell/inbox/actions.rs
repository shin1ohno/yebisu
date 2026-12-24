//! What a row's swipe and its menu items do, in the Inbox and in AGENTS.
//! Every action names the row as it was drawn and is refused once the host,
//! its connection or its daemon is another.
use super::feed;
use crate::{
    Error, Result,
    app::Smoke,
    board::snapshot,
    shell::{
        HerdrKind,
        herdr2_frame::session::split_pane_identity,
        sidebar::{AgentIdentity, pins::Shelf},
    },
};
use gpui::Context;
use yebisu_parity::inbox::{Action, Row};

const STALE: &str = "The agent's row changed; try again";

/// An agent's row as it was drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentTarget {
    pub(crate) id: AgentIdentity,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    /// The daemon or core it was listed by (`Row::epoch`). Another core of
    /// the same session can have another agent at the same address.
    pub(crate) epoch: String,
}

impl Smoke {
    /// Whether the row's host still has this agent on the connection the
    /// row was drawn from.
    pub(crate) fn agent_target_current(&self, target: &AgentTarget) -> bool {
        let id = &target.id;
        let Some(terminal) = self.terminal_for(&id.host, id.kind).filter(|terminal| {
            terminal.core_mode == (id.kind == HerdrKind::Herdr2)
                && terminal.live.connected
                && !terminal.reconnect.suspended
                && terminal.link.generation == target.generation
        }) else {
            return false;
        };
        let snapshot = snapshot(&terminal.live);
        if snapshot.map_or("", |snapshot| snapshot.boot_id.as_str()) != target.boot {
            return false;
        }
        match id.kind {
            HerdrKind::Herdr1 => {
                target.epoch == target.boot
                    && snapshot.is_some_and(|s| s.panes.iter().any(|pane| pane.pane_id == id.pane))
            }
            HerdrKind::Herdr2 => {
                let (session, address) = split_pane_identity(&id.pane);
                feed::sessions(terminal)
                    .iter()
                    .any(|(name, epoch, statuses)| {
                        name == session
                            && *epoch == target.epoch
                            && statuses.iter().any(|status| status.address == address)
                    })
            }
        }
    }

    /// The daemon or core that lists an agent now; empty when none does.
    pub(crate) fn agent_epoch(&self, id: &AgentIdentity) -> String {
        let key = feed::key(id);
        let live = &self.shell.inbox.live;
        if let Some(epoch) = live.get(&(key.host, key.herdr)) {
            return epoch.clone();
        }
        // Not read yet: what the next read will say.
        let Some(terminal) = self.terminal_for(&id.host, id.kind) else {
            return String::new();
        };
        match id.kind {
            HerdrKind::Herdr1 => {
                snapshot(&terminal.live).map_or_else(String::new, |s| s.boot_id.clone())
            }
            HerdrKind::Herdr2 => {
                let (session, _) = split_pane_identity(&id.pane);
                let mut sessions = feed::sessions(terminal).into_iter();
                let found = sessions.find(|(name, ..)| name == session);
                found.map_or_else(String::new, |(_, epoch, _)| epoch)
            }
        }
    }

    /// The model's row for a drawn agent.
    pub(crate) fn inbox_row(&self, id: &AgentIdentity) -> Option<&Row> {
        let state = &self.shell.inbox;
        let (group, at) = state.index.get(&feed::key(id))?;
        state.drawn.get(*group)?.1.get(*at)
    }

    /// Whether the row's menu offers Mark Unread.
    pub(crate) fn can_mark_unread(&self, id: &AgentIdentity) -> bool {
        self.shell.inbox.model.can_mark_unread(&feed::key(id))
    }

    pub(crate) fn run_agent_action(
        &mut self,
        target: &AgentTarget,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.agent_target_current(target) {
            return Err(Error::Ssh(STALE.into()));
        }
        match action {
            Action::MarkRead => {
                let effects = self.shell.inbox.model.mark_read(&feed::key(&target.id));
                self.run_inbox_effects(effects, cx);
            }
            Action::Pin | Action::Unpin => {
                // The pin may have changed since the finger went down.
                let pinned = self.shell.sidebar.is_agent_pinned(&target.id, &target.boot);
                if pinned == (action == Action::Unpin) {
                    self.toggle_sidebar_agent_pin(
                        target.id.clone(),
                        &target.boot,
                        target.generation,
                        cx,
                    )?;
                }
            }
            Action::SendEsc => self.ask_escape(target, cx)?,
        }
        self.redraw_inbox(cx);
        cx.notify();
        Ok(())
    }

    /// Turns the alerts of one agent off or on (herdr-app #1601).
    pub(crate) fn mute_agent(
        &mut self,
        target: &AgentTarget,
        mute: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.agent_target_current(target) {
            return Err(Error::Ssh(STALE.into()));
        }
        // The label may have changed since the menu opened.
        if self.shell.sidebar.is_agent_muted(&target.id, &target.boot) != mute {
            let AgentTarget {
                id,
                boot,
                generation,
                ..
            } = target;
            self.toggle_agent_mark(Shelf::Mutes, id.clone(), boot, *generation, cx)?;
        }
        Ok(())
    }

    pub(crate) fn mark_agent_unread(
        &mut self,
        target: &AgentTarget,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.agent_target_current(target) {
            return Err(Error::Ssh(STALE.into()));
        }
        let effects = self.shell.inbox.model.mark_unread(&feed::key(&target.id));
        self.run_inbox_effects(effects, cx);
        self.redraw_inbox(cx);
        Ok(())
    }
}
