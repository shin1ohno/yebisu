//! Who was alerted for a question that was withdrawn and may be told again.
//!
//! A source can withdraw a question although its agent goes on waiting: closing
//! any Codex terminal ends all questions of Codex on that host until it is known
//! again who shows them. Each comes back as another question, up to twice, so
//! without this every closed terminal would ring for every one of them.

use std::collections::{HashMap, HashSet, VecDeque};
use yebisu_bell_core::{
    card::Card,
    id::{DeviceId, HostId, QuestionId},
};

/// Withdrawn questions remembered, the newest ones.
const MAX_PAST: usize = 1_024;

#[derive(Debug)]
struct Past {
    question: QuestionId,
    host: HostId,
    alerted: HashSet<DeviceId>,
}

#[derive(Debug, Default)]
pub(super) struct Alerted {
    /// Of open questions that repeat another one: who was alerted before.
    open: HashMap<QuestionId, HashSet<DeviceId>>,
    past: VecDeque<Past>,
}

impl Alerted {
    /// `card` opens in place of `earlier`. Returns who was alerted for that one or
    /// for those before it, and `None` when it is not known here.
    pub(super) fn opens(&mut self, card: &Card, earlier: &QuestionId) -> Option<HashSet<DeviceId>> {
        let mut past = self.past.iter();
        // Another host's word cannot silence this question.
        let past = past.find(|past| past.question == *earlier && past.host == card.host)?;
        let alerted = past.alerted.clone();
        self.open.insert(card.question, alerted.clone());
        Some(alerted)
    }

    /// `card` has ended. `reached` are the devices that may show its notice, and
    /// `None` stands for an end after which it cannot come back.
    pub(super) fn closes(&mut self, card: &Card, reached: Option<HashSet<DeviceId>>) {
        let before = self.open.remove(&card.question);
        let Some(mut alerted) = reached else { return };
        alerted.extend(before.into_iter().flatten());
        self.past.push_back(Past {
            question: card.question,
            host: card.host,
            alerted,
        });
        if self.past.len() > MAX_PAST {
            self.past.pop_front();
        }
    }
}
