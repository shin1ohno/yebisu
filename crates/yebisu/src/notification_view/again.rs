//! An agent that said "finished" and works again. An automatic compaction
//! ends a turn in the middle of a task, so the news of it was false: it is
//! not shown, or taken back.
use super::{State, TargetContext};
use crate::{app::Smoke, notifications::Topic};
use sheprd_client::protocol::AgentStatus;

impl State {
    /// Takes back the notifications `tags`.
    fn withdraw(&mut self, tags: &[String]) {
        #[cfg(target_os = "ios")]
        herdr_uikit::remove_notifications(tags);
        self.unsend(tags);
        self.posted.retain(|posted| !tags.contains(&posted.tag));
        self.finished.retain(|tag| !tags.contains(tag));
        self.toast.take_if(|toast| tags.contains(&toast.tag));
    }
}

impl Smoke {
    /// Whether the agent of `target` works now. A reader that is busy says
    /// nothing; the next tick asks again.
    pub(super) fn works_again(&self, target: &TargetContext) -> bool {
        let Some(terminal) = self.notification_terminal(target) else {
            return false;
        };
        let Ok(live) = terminal.link.inbox.try_lock() else {
            return false;
        };
        let newest = live
            .pending_snapshot
            .as_deref()
            .or(live.snapshot.as_deref());
        newest.is_some_and(|snapshot| {
            snapshot.boot_id == target.boot
                && snapshot.agents.iter().any(|agent| {
                    Some(&agent.pane_id) == target.pane.as_ref()
                        && agent.agent_status == AgentStatus::Working
                })
        })
    }

    /// Takes back every "finished" whose agent works again; true when one was.
    pub(super) fn withdraw_unfinished(&mut self) -> bool {
        let state = &self.notifications;
        let tags = state
            .posted
            .iter()
            .filter(|posted| state.finished.contains(&posted.tag))
            // One that counts several agents stays for the others.
            .filter(|posted| {
                !state.tells_of_others(&posted.tag, Topic::Finished, posted.target.herdr)
            })
            .filter(|posted| self.works_again(&posted.target))
            .map(|posted| posted.tag.clone())
            .collect::<Vec<_>>();
        if tags.is_empty() {
            return false;
        }
        self.notifications.withdraw(&tags);
        true
    }
}
