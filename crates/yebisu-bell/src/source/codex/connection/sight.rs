//! Whether a terminal shows the questions of a [`Connection`], from one look at
//! the programs to the next: a question ends for the devices when one of them
//! leaves, and is told again when it is surely shown, or at least waits
//! somewhere.

use super::{
    super::{
        question::{self, About, Question, Stage},
        seats::{self, Seat},
        shown::{Before, Shown},
        wire::Id,
    },
    Connection, Done,
};
use crate::source::{AgentKey, Episode, SourceEvent, herdr::Claim};
use std::{collections::HashSet, path::Path, sync::Arc, time::Duration};
use tokio::time::Instant;
use yebisu_bell_core::desk::Closed;

/// Between two looks at which terminals are still there. Another one comes right
/// before an answer leaves.
const LOOK: Duration = Duration::from_secs(5);
/// From a terminal's end to the look for who else shows its question. By then
/// Herdr has noticed the end as well, and the device sees one change and not two.
const SETTLED: Duration = Duration::from_millis(3_200);

impl Connection {
    /// Looks into a question, which is told when that is done.
    pub(super) fn study(&mut self, id: &Id, again: Option<Before>) {
        let Some(question) = self.questions.get(id) else {
            return;
        };
        let request = Arc::clone(&question.request);
        let thread = self.threads.get(&request.thread);
        let about = About {
            home: thread.map(|thread| thread.home.clone()).unwrap_or_default(),
            changes: thread
                .and_then(|thread| thread.change(&request.item))
                .cloned(),
            began: self.turns.began(&request.thread),
            again,
        };
        let (context, id) = (self.context.clone(), id.clone());
        self.work.spawn(async move {
            let study = question::study(context, request, about).await;
            Done::Studied(id, study.map(Box::new))
        });
    }

    /// Looks at the programs when it is time to and a question depends on it.
    pub(super) fn look(&mut self) {
        let now = Instant::now();
        let depends = |question: &Question| match &question.stage {
            Stage::Open(open) => !open.seats.is_empty() || open.doubt.is_some(),
            Stage::Unseen { .. } => true,
            _ => false,
        };
        if now >= self.next_look && self.questions.values().any(depends) {
            self.next_look = now + LOOK;
            let look = self.context.seats.clone();
            self.work
                .spawn(async move { Done::Seats(look().await, now) });
        }
    }

    pub(super) fn look_after_leaving(&mut self) {
        self.next_look = Instant::now() + SETTLED;
    }

    /// The programs that were there after `asked`, when the system told.
    pub(super) async fn seen(&mut self, now: Option<Vec<Seat>>, asked: Instant) {
        let opened = self.threads.opened(asked);
        // Without a word from the system, the next look decides.
        let Some(now) = now else { return };
        self.withdraw_unseen(&now, asked).await;
        self.tell_again(&now, asked, &opened).await;
    }

    async fn withdraw_unseen(&mut self, now: &[Seat], asked: Instant) {
        let mut left = Vec::new();
        for (id, question) in &self.questions {
            let Stage::Open(open) = &question.stage else {
                continue;
            };
            if open.since <= asked && !open.seats.is_empty() && !seats::all_there(&open.seats, now)
            {
                left.push((id.clone(), Before::unproven(open.seats.clone())));
            }
        }
        for (id, before) in left {
            self.leave_unseen(&id, before).await;
            self.look_after_leaving();
        }
    }

    async fn tell_again(&mut self, now: &[Seat], asked: Instant, opened: &HashSet<String>) {
        let mut back = Vec::new();
        for (id, question) in &mut self.questions {
            let is_named = question::is_named(&self.context, &question.request.thread);
            let named = question.is_steadily_named(is_named, now, asked);
            let opened = opened.contains(&question.request.thread);
            if let Some((old, sure)) = question.is_back(named, opened, now, asked) {
                back.push((id.clone(), old, sure));
            }
        }
        for (id, old, sure) in back {
            self.leave_unseen(&id, old.clone()).await;
            if let Some(question) = self.questions.get_mut(&id) {
                // For the devices this is another question: an answer to the one
                // before must not count here.
                question.episode = self.context.episode();
                question.seen_mono_ms = self.context.clock.mono_ms();
                question.stage = Stage::Studied;
            }
            // What was seen counts only while all of them are still there.
            let before = if sure {
                Before::asking(now.to_vec())
            } else {
                old
            };
            self.study(&id, Some(before));
        }
    }

    /// The terminal servers list something else than before.
    pub(super) async fn follow_terminals(&mut self) {
        let mut open: Vec<(Episode, Id)> = self
            .questions
            .values()
            .filter(|question| matches!(question.stage, Stage::Open(_)))
            .map(|question| (question.episode, question.id.clone()))
            .collect();
        open.sort_unstable_by_key(|(episode, _)| *episode);
        let servers = self.context.directory.subscribe();
        self.panes.look(&servers.borrow(), Some(Instant::now()));
        for (episode, id) in open {
            if let Some(agent) = self.claim_pane(&id) {
                let source = question::SOURCE;
                self.tell(SourceEvent::Moved {
                    source,
                    episode,
                    agent,
                })
                .await;
            }
        }
    }

    /// Keeps the Herdr source from asking for the terminal of this question.
    /// Returns its new name when that has changed.
    pub(super) fn claim_pane(&mut self, id: &Id) -> Option<AgentKey> {
        let thread = self.questions.get(id)?.request.thread.clone();
        let others = self
            .questions
            .values()
            .filter(|question| question.request.thread != thread);
        let taken: HashSet<AgentKey> = others
            .flat_map(Question::claims)
            .map(|claim| claim.key().clone())
            .collect();
        let Stage::Open(open) = &mut self.questions.get_mut(id)?.stage else {
            return None;
        };
        let servers = self.context.directory.subscribe();
        self.panes.follow(&servers.borrow(), &thread, open, &taken)
    }

    /// Ends a question for the devices because nobody is known to show it.
    async fn leave_unseen(&mut self, id: &Id, before: Before) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        let event = question.give_up(Closed::Withdrawn);
        question.stage = Stage::Unseen {
            before,
            since: Instant::now(),
        };
        if let Some(event) = event {
            self.tell(event).await;
        }
    }
}

impl Question {
    fn claims(&self) -> &[Claim] {
        match &self.stage {
            Stage::Open(open) => &open.claims,
            Stage::Checked(taken) | Stage::Sent(taken) => &taken.claims,
            _ => &[],
        }
    }

    /// Whether to tell this question again, with who was there when it was not
    /// sure: it is surely shown now, or it was not told at all.
    fn is_back(
        &self,
        named: bool,
        opened: bool,
        now: &[Seat],
        asked: Instant,
    ) -> Option<(Before, bool)> {
        let (before, told) = match &self.stage {
            Stage::Unseen { before, .. } => (before, false),
            // Only the terminal could answer it anyway.
            Stage::Open(open) if !open.responder.is_answerable() => return None,
            Stage::Open(open) => (open.doubt.as_ref()?, true),
            _ => return None,
        };
        // No folder: that counts only for what was there from the beginning.
        let shown = before.shown(&self.request.thread, Path::new(""), now);
        let sure = shown == Shown::Surely
            || (named && !now.is_empty())
            // Whoever opened it is one that was not there before. One that was
            // cannot be told from one that has left again.
            || (opened && before.has_come(now));
        let waits = match &self.stage {
            Stage::Unseen { since, .. } => asked >= *since + SETTLED,
            _ => false,
        };
        let again = sure || (!told && waits && shown == Shown::Perhaps);
        again.then(|| (before.clone(), sure))
    }

    /// Whether Herdr has named a terminal for it for a while, during which no
    /// program has come or gone. Herdr hears of a closed terminal later than
    /// this program can, so its word alone could be about one that is gone.
    fn is_steadily_named(&mut self, is_named: bool, now: &[Seat], asked: Instant) -> bool {
        if !is_named {
            self.named = None;
            return false;
        }
        match &self.named {
            Some((seats, since)) if seats.len() == now.len() && seats::all_there(seats, now) => {
                asked >= *since + SETTLED
            }
            _ => {
                self.named = Some((now.to_vec(), asked));
                false
            }
        }
    }
}
