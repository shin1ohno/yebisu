//! Lines of satellites for the hub's record: when a question of theirs began,
//! how it ended, when its agent went on and who had allowed a started call. With
//! them the hub's record alone has the whole way of every question (docs/bell-contract.md, "Receipts and the
//! host record").
//!
//! A line that was sent twice is written once, also after a restart of either
//! side: the report would take a second one for a question that was used twice.

use super::wire::Copied;
use crate::{
    Error, Result,
    clock::SharedClock,
    hub::{
        SharedRecord,
        budget::{Budget, WRITTEN},
    },
    record::{self, recover::MAX_COPIED},
};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::sync::Mutex;
use yebisu_bell_core::{
    card::MAX_NAME,
    id::{HostId, QuestionId},
    record::Event,
    text,
};

/// Before a line is tried again that the disk did not take.
const PAUSE: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(super) struct Notes {
    record: SharedRecord,
    clock: SharedClock,
    /// Locked while lines are written, so two connections of one host do not
    /// write the same line side by side.
    known: Arc<Mutex<Known>>,
}

#[derive(Default)]
struct Known {
    questions: HashMap<QuestionId, record::Copied>,
    /// Oldest first.
    order: VecDeque<QuestionId>,
    /// How many questions each host may still have written down. The lines that
    /// follow a question are few and only written for one that has its `wait`.
    budgets: HashMap<HostId, Budget>,
}

impl Notes {
    pub(super) fn new(
        record: SharedRecord,
        clock: SharedClock,
        copied: Vec<record::Copied>,
    ) -> Self {
        let mut known = Known::default();
        copied.into_iter().for_each(|copied| known.add(copied));
        Self {
            record,
            clock,
            known: Arc::new(Mutex::new(known)),
        }
    }

    /// Writes the lines of `host` that are not there yet, and returns when they
    /// are on disk. `false` when they are more than a host may have; then none of
    /// them is written.
    pub(super) async fn take(&self, host: HostId, lines: Vec<Copied>) -> Result<bool> {
        let notes = self.clone();
        // A task of its own: a link that breaks must not leave lines between
        // written and remembered.
        tokio::spawn(async move {
            let mut known = notes.known.lock().await;
            let now_ms = notes.clock.wall_ms();
            let mut next = known.clone_for(&lines);
            let events: Vec<Event> = lines
                .into_iter()
                .filter_map(|line| next.fresh(host, line, now_ms))
                .collect();
            if events.is_empty() {
                return true;
            }
            let new = events
                .iter()
                .filter(|event| matches!(event, Event::Wait { .. }));
            let new = new.count();
            let budget = known.budgets.entry(host);
            let budget = budget.or_insert_with(|| Budget::new(WRITTEN, now_ms));
            if !budget.take(new, now_ms) {
                return false;
            }
            while notes.record.write(events.clone()).await.is_err() {
                tokio::time::sleep(PAUSE).await;
            }
            for copied in next.questions.into_values() {
                known.add(copied);
            }
            true
        })
        .await
        .map_err(|_| Error::Stopped("the record of linked hosts"))
    }
}

impl Known {
    fn add(&mut self, copied: record::Copied) {
        let question = copied.question;
        if self.questions.insert(question, copied).is_none() {
            self.order.push_back(question);
        }
        while self.order.len() > MAX_COPIED {
            if let Some(oldest) = self.order.pop_front() {
                self.questions.remove(&oldest);
            }
        }
    }

    /// What is known about the questions of `lines`, to be changed while the
    /// lines are not on disk yet.
    fn clone_for(&self, lines: &[Copied]) -> Self {
        let known = |line: &Copied| {
            let copied = self.questions.get(&question(&line.event)?)?;
            Some((copied.question, *copied))
        };
        Self {
            questions: lines.iter().filter_map(known).collect(),
            ..Self::default()
        }
    }

    /// The line as this record has it, unless it is there already or `host` has
    /// no right to it. A host speaks of its own questions only.
    fn fresh(&mut self, host: HostId, line: Copied, now_ms: u64) -> Option<Event> {
        let question = question(&line.event)?;
        let known = self.questions.get_mut(&question);
        match line.event {
            Event::Wait {
                host: asking,
                agent,
                source,
                kind,
                answerable,
                seen_ms,
                expires_ms,
                held_ms,
                ..
            } => {
                if known.is_some() || asking != host {
                    return None;
                }
                let copied = record::Copied {
                    question,
                    host,
                    resolved: false,
                    resumed: false,
                    proved: false,
                };
                self.questions.insert(question, copied);
                let short = |word: &str| text::cut(&text::clean_line(word), MAX_NAME).0;
                // When it was written there, on this host's clock.
                let written_ms = now_ms.saturating_sub(line.ago_ms);
                Some(Event::Wait {
                    question,
                    host,
                    agent: short(&agent),
                    source: short(&source),
                    kind: short(&kind),
                    answerable,
                    seen_ms: written_ms.saturating_sub(line.at_ms.saturating_sub(seen_ms)),
                    expires_ms: written_ms.saturating_add(expires_ms.saturating_sub(line.at_ms)),
                    held_ms,
                })
            }
            Event::Resolved { by, reason, .. } => {
                let known = known.filter(|known| known.host == host && !known.resolved)?;
                known.resolved = true;
                Some(Event::Resolved {
                    question,
                    by,
                    reason,
                })
            }
            Event::Resumed { seen_ms, .. } => {
                let known = known.filter(|known| known.host == host && !known.resumed)?;
                known.resumed = true;
                let written_ms = now_ms.saturating_sub(line.ago_ms);
                Some(Event::Resumed {
                    question,
                    seen_ms: written_ms.saturating_sub(line.at_ms.saturating_sub(seen_ms)),
                })
            }
            Event::Proved {
                request, result, ..
            } => {
                let known = known.filter(|known| known.host == host && !known.proved)?;
                known.proved = true;
                Some(Event::Proved {
                    question,
                    request,
                    result,
                })
            }
            _ => None,
        }
    }
}

fn question(event: &Event) -> Option<QuestionId> {
    record::recover::question_of(event)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
