//! One machine can be saved under several names: one for the house, one for the
//! way over a VPN. One of them is synced, and it is one that works: whichever
//! answers takes over from one that does not. What the owner asks of a terminal
//! belongs to the machine and goes by the name that answers.
use super::plan::{MAX_CONTROLS, Plan, Tracked};
use crate::recordings::state::{Control, Step, Sync, Why};
use std::{collections::BTreeMap, time::Instant};
use yebisu_recall::{
    model::{HostId, TerminalUid},
    sync::{Action, Health},
};

impl Tracked {
    /// The saved host that is synced in place of this one.
    pub(super) fn twin(&self) -> Option<&str> {
        match &self.sync {
            Sync::Waiting {
                why: Why::SameAs(other),
                ..
            } => Some(other),
            _ => None,
        }
    }
}

impl Plan {
    /// Which machine each saved host was when it last answered.
    pub(crate) fn know(&mut self, ids: BTreeMap<String, HostId>) {
        for (target, id) in ids {
            self.ids.entry(target).or_insert(id);
        }
    }

    /// The saved hosts that are known to be the machine that `target` is, with
    /// `target` itself.
    fn names_of(&self, target: &str) -> Vec<String> {
        let id = self.ids.get(target);
        let hosts = self.hosts.iter().map(|one| &one.host.target);
        let same = |one: &&String| *one == target || (id.is_some() && self.ids.get(*one) == id);
        hosts.filter(same).cloned().collect()
    }

    /// The name by which the machine of `target` is reached now, or `target`.
    fn way_to(&self, target: &str) -> String {
        let names = self.names_of(target);
        let answers = |one: &&Tracked| one.answers && names.contains(&one.host.target);
        if let Some(one) = self.hosts.iter().find(answers) {
            return one.host.target.clone();
        }
        let own = self.hosts.iter().find(|one| one.host.target == target);
        let twin = own.and_then(Tracked::twin);
        let twin = twin.filter(|twin| self.hosts.iter().any(|one| one.host.target == **twin));
        twin.unwrap_or(target).to_owned()
    }

    /// `target` answered as the recorder `id`. When another name of that machine
    /// answers as well, returns that one: `target` is not synced then.
    pub(crate) fn claim(&mut self, target: &str, id: HostId) -> Option<String> {
        self.ids.insert(target.to_owned(), id);
        let names = self.names_of(target);
        let others = names.iter().filter(|name| *name != target);
        let mut works = None;
        let mut idle = Vec::new();
        for name in others {
            match self.host(name) {
                Some(one) if one.answers => works = Some(name.clone()),
                Some(_) => idle.push(name.clone()),
                None => {}
            }
        }
        if let Some(works) = works {
            self.hand_over(target, &works);
            self.rests_for(target, &works);
            return Some(works);
        }
        if let Some(one) = self.host(target) {
            one.answers = true;
        }
        for name in idle {
            self.hand_over(&name, target);
            // One that nobody tried since the start may be another machine by
            // now, and says so when it answers.
            if self.host(&name).is_some_and(|one| one.turn.is_some()) {
                self.rests_for(&name, target);
            }
        }
        None
    }

    /// What was asked of the machine under `from` is asked under `to`.
    fn hand_over(&mut self, from: &str, to: &str) {
        let Some(one) = self.host(from) else {
            return;
        };
        let (wishes, reporting) = (std::mem::take(&mut one.wishes), one.reporting);
        if let Some(one) = self.host(to) {
            one.reporting.join(&reporting);
            for (uid, action) in wishes {
                if one.wishes.iter().all(|(of, _)| *of != uid) {
                    one.wishes.push_back((uid, action));
                }
            }
        }
    }

    /// `target` is not synced as long as `works` does.
    fn rests_for(&mut self, target: &str, works: &str) {
        let same = Sync::Waiting {
            why: Why::SameAs(works.to_owned()),
            until: None,
        };
        for one in &mut self.hosts {
            if one.host.target == target || one.twin() == Some(target) {
                one.answers = false;
                one.due = None;
                one.sync = same.clone();
            }
        }
    }

    /// `target` cannot be reached any more, by that name. Returns whether its
    /// machine is synced under another one.
    pub(super) fn fails(&mut self, target: &str, is_away: bool) -> bool {
        let now = Instant::now();
        if let Some(one) = self.host(target) {
            one.answers = false;
        }
        let works = self.way_to(target);
        if is_away && self.host(&works).is_some_and(|one| one.answers) {
            self.hand_over(target, &works);
            self.rests_for(target, &works);
            return true;
        }
        for one in &mut self.hosts {
            if one.twin() == Some(target) {
                one.due = Some(now);
            }
        }
        false
    }

    /// The owner asks something of a terminal.
    pub(crate) fn wish(&mut self, target: &str, uid: TerminalUid, action: Action) {
        let names = self.names_of(target);
        let way = self.way_to(target);
        let count = |one: &Tracked| one.wishes.iter().filter(|(of, _)| *of != uid).count();
        if self.host(&way).is_none_or(|one| count(one) >= MAX_CONTROLS) {
            return;
        }
        let step = Step::Asking;
        for one in &mut self.hosts {
            if !names.contains(&one.host.target) {
                continue;
            }
            // The last word on a terminal counts.
            one.wishes.retain(|(of, _)| *of != uid);
            one.controls.insert(uid, Control { action, step });
            if one.host.target != way {
                continue;
            }
            one.wishes.push_back((uid, action));
            if matches!(
                one.sync,
                Sync::Waiting { until: Some(_), .. } | Sync::UpToDate
            ) {
                one.due = Some(Instant::now());
            }
        }
    }

    /// The host answered what the owner asked: it is not asked again.
    pub(crate) fn granted(&mut self, target: &str, uid: TerminalUid, action: Action) {
        let names = self.names_of(target);
        for one in &mut self.hosts {
            if names.contains(&one.host.target) {
                one.wishes.retain(|wish| *wish != (uid, action));
            }
        }
    }

    /// How that went.
    pub(crate) fn tell(&mut self, target: &str, uid: TerminalUid, control: Control) {
        let names = self.names_of(target);
        let named = |one: &&mut Tracked| names.contains(&one.host.target);
        // Unless the owner asked for something else meanwhile.
        let waits = |one: &Tracked| one.wishes.iter().any(|(of, _)| *of == uid);
        if self
            .hosts
            .iter()
            .any(|one| names.contains(&one.host.target) && waits(one))
        {
            return;
        }
        for one in self.hosts.iter_mut().filter(named) {
            one.controls.insert(uid, control);
            if control.step != Step::Done {
                continue;
            }
            // The host says so itself a moment later.
            if let Some(health) = &mut one.health
                && health.paused_terminals.len() == health.paused as usize
            {
                health.paused_terminals.retain(|of| *of != uid);
                if control.action == Action::Pause {
                    health.paused_terminals.push(uid);
                }
                health.paused = u32::try_from(health.paused_terminals.len()).unwrap_or(u32::MAX);
            }
        }
        self.news = true;
    }

    /// How the recorder is, whatever its name.
    pub(crate) fn set_health(&mut self, target: &str, health: &Health) {
        let names = self.names_of(target);
        for one in &mut self.hosts {
            if names.contains(&one.host.target) {
                one.health = Some(health.clone());
            }
        }
        self.news = true;
    }
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
