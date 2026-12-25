//! An agent that said "finished" and works again. An automatic compaction
//! ends a turn in the middle of a task, so the news of it was false: it is
//! not shown, or taken back.
use super::{Posted, State, TargetContext};
use crate::{app::Smoke, notifications::Topic};
use sheprd_client::protocol::AgentStatus;
use std::collections::BTreeSet;

/// The agent of `target`, as joined notifications count it.
pub(super) fn who(target: &TargetContext) -> String {
    format!("{}\0{:?}", target.host, target.pane)
}

impl Posted {
    /// A joined notification whose own agent's pane closed goes on for the
    /// newest of the others, and a tap opens that one.
    pub(super) fn pass_on(&mut self, gone: &[(TargetContext, bool)]) {
        let closed = |target: &TargetContext| gone.contains(&(target.clone(), false));
        if closed(&self.target) {
            self.with.retain(|other| !closed(other));
            if let Some(next) = self.with.pop() {
                self.target = next;
            }
        }
    }
}

impl State {
    /// The agents besides `target` that the joined notification of `topic`
    /// tells of, by the notifications they had before.
    pub(super) fn told_with(&self, topic: Topic, target: &TargetContext) -> Vec<TargetContext> {
        let all = self.joined(topic, target.herdr);
        let mut with = Vec::<TargetContext>::new();
        for posted in &self.posted {
            let other = &posted.target;
            let told = other.herdr == target.herdr && all.contains(&who(other));
            if told && other != target && !with.contains(other) {
                with.push(other.clone());
            }
        }
        with
    }

    /// The agents of `working` did not finish: takes back the notifications
    /// that tell of nobody else. True when there was one.
    fn withdraw(&mut self, working: &[TargetContext]) -> bool {
        for target in working {
            let who = who(target);
            self.leave_join(Topic::Finished, target.herdr, &who);
            for told in self.finished.values_mut() {
                told.retain(|known| *known != who);
            }
            for posted in &mut self.posted {
                posted.with.retain(|other| other != target);
            }
        }
        let empty = self.finished.iter().filter(|(_, told)| told.is_empty());
        let tags = empty.map(|(tag, _)| tag.clone()).collect::<Vec<_>>();
        if tags.is_empty() {
            return false;
        }
        #[cfg(target_os = "ios")]
        herdr_uikit::remove_notifications(&tags);
        self.unsend(&tags);
        self.finished.retain(|_, told| !told.is_empty());
        self.posted.retain(|posted| !tags.contains(&posted.tag));
        self.away.kept.retain(|kept| !tags.contains(&kept.tag));
        self.toast.take_if(|toast| tags.contains(&toast.tag));
        true
    }

    /// The posted "finished" and those kept for a lost link.
    fn finishes(&self) -> impl Iterator<Item = &Posted> {
        let all = self.posted.iter().chain(&self.away.kept);
        all.filter(|posted| self.finished.contains_key(&posted.tag))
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
        if state.finished.is_empty() {
            return false;
        }
        let known = state.finishes().map(|posted| posted.tag.clone());
        let known = known.collect::<BTreeSet<_>>();
        let working = state
            .finishes()
            .map(|posted| &posted.target)
            .filter(|target| self.works_again(target))
            .cloned()
            .collect::<Vec<_>>();
        // Those that were tapped, closed or pushed out are over.
        let state = &mut self.notifications;
        state.finished.retain(|tag, _| known.contains(tag));
        state.withdraw(&working)
    }
}
