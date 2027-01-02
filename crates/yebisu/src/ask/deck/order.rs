//! The order of the cards, fixed when the deck opens: first what is decided
//! quickly, which frees the most agents if the owner stops midway, then long
//! diffs and plans, then what needs a terminal. What is new or comes back
//! never moves the card on the screen.
use super::{Content, Item, Key};
use crate::ask::model::{Card, QuestionKind};
use std::collections::BTreeMap;

/// Changed lines a diff has at most to be read at a glance.
const SHORT_DIFF: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pass {
    Quick,
    Long,
    Terminal,
}

/// Whether the card takes a while to read.
pub(super) fn is_long(card: &Card) -> bool {
    card.question.kind == QuestionKind::Plan || card.changed_lines() > SHORT_DIFF
}

fn pass(item: &Item) -> Pass {
    match &item.content {
        Content::Question { card, .. } if is_long(card) => Pass::Long,
        Content::Question { .. } | Content::Undelivered { .. } => Pass::Quick,
        Content::Unreadable { .. } | Content::Notice(_) => Pass::Terminal,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Order(Vec<(Key, Pass)>);

/// One card while the order is made.
struct Placed<'a> {
    item: &'a Item,
    pass: Pass,
    /// The run of the agent that asks; its cards keep their order.
    session: Option<(&'a str, &'a str)>,
    /// When the oldest question of its project came, and that project.
    project: (u64, &'a str),
}

impl Order {
    pub(super) fn keys(&self) -> impl Iterator<Item = &Key> {
        self.0.iter().map(|(key, _)| key)
    }

    pub(super) fn contains(&self, key: &Key) -> bool {
        self.keys().any(|kept| kept == key)
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&Key) -> bool) {
        self.0.retain(|(key, _)| keep(key));
    }

    /// Makes the order anew.
    pub(super) fn arrange(&mut self, items: &[&Item]) {
        let mut oldest = items.to_vec();
        oldest.sort_by(|a, b| (a.since_ms, &a.key).cmp(&(b.since_ms, &b.key)));
        // What a session's first card says of its project and what its
        // cards so far took holds for the later ones too.
        let mut sessions = BTreeMap::<(&str, &str), (Pass, &str)>::new();
        let mut projects = BTreeMap::<&str, u64>::new();
        let mut placed = Vec::new();
        for item in oldest {
            let card = item.card().map(AsRef::as_ref);
            let session = card.map(|card: &Card| (item.host(), card.agent_session.as_str()));
            let mut own = (pass(item), card.map_or("", |card| card.project.as_str()));
            if let Some(session) = session {
                let before = sessions.entry(session).or_insert(own);
                before.0 = before.0.max(own.0);
                own = *before;
            }
            let since = *projects.entry(own.1).or_insert(item.since_ms);
            placed.push(Placed {
                item,
                pass: own.0,
                session,
                project: (since, own.1),
            });
        }
        // Stable: inside a project the oldest stays first.
        placed.sort_by(|a, b| (a.pass, a.project).cmp(&(b.pass, b.project)));
        self.0 = same_commands_together(placed)
            .into_iter()
            .map(|placed| (placed.item.key.clone(), placed.pass))
            .collect();
    }

    /// A new card joins the end of its pass; one that came back follows the
    /// card on the screen.
    pub(super) fn add(&mut self, item: &Item, back: bool, front: Option<&Key>) {
        let pass = pass(item);
        let after_front = self.place(front).map_or(0, |at| at + 1);
        let at = if back {
            after_front
        } else {
            let end = self.0.iter().rposition(|(_, other)| *other <= pass);
            end.map_or(0, |at| at + 1).max(after_front)
        };
        self.0.insert(at, (item.key.clone(), pass));
    }

    /// Moves a card to the end of its pass.
    pub(super) fn put_last(&mut self, key: &Key) {
        let Some(at) = self.place(Some(key)) else {
            return;
        };
        let card = self.0.remove(at);
        let end = self.0.iter().rposition(|(_, pass)| *pass <= card.1);
        self.0.insert(end.map_or(0, |end| end + 1), card);
    }

    /// Puts a card right before the one on the screen.
    pub(super) fn put_before(&mut self, item: &Item, front: Option<&Key>) {
        self.retain(|key| *key != item.key);
        let at = self.place(front).unwrap_or(self.0.len());
        self.0.insert(at, (item.key.clone(), pass(item)));
    }

    fn place(&self, key: Option<&Key>) -> Option<usize> {
        self.keys().position(|kept| Some(kept) == key)
    }

    pub(super) fn first(&self, items: &BTreeMap<Key, Item>) -> Option<Key> {
        self.after(None, items)
    }

    /// The next card that waits after `from`, around the end.
    pub(super) fn after(&self, from: Option<&Key>, items: &BTreeMap<Key, Item>) -> Option<Key> {
        let start = self.place(from).map_or(0, |at| at + 1);
        let (head, tail) = self.0.split_at(start);
        tail.iter()
            .chain(head)
            .map(|(key, _)| key)
            .find(|key| items.contains_key(key))
            .cloned()
    }

    pub(super) fn before(&self, from: Option<&Key>, items: &BTreeMap<Key, Item>) -> Option<Key> {
        let start = self.place(from).unwrap_or(self.0.len());
        let (head, tail) = self.0.split_at(start);
        head.iter()
            .rev()
            .chain(tail.iter().rev())
            .map(|(key, _)| key)
            .find(|key| items.contains_key(key))
            .cloned()
    }
}

/// Moves a card up to an earlier one of the same pass with the same command,
/// unless an earlier card of its own session still waits before it.
fn same_commands_together(mut placed: Vec<Placed<'_>>) -> Vec<Placed<'_>> {
    let command = |placed: &Placed<'_>| {
        let card = placed.item.card()?;
        Some(card.question.command.clone()).filter(|command| !command.is_empty())
    };
    let mut at = 0;
    while at < placed.len() {
        let mut end = at + 1;
        if let Some(wanted) = command(&placed[at]) {
            let mut look = end;
            while look < placed.len() && placed[look].pass == placed[at].pass {
                let same = command(&placed[look]).as_ref() == Some(&wanted);
                let session = placed[look].session;
                let free = placed[end..look]
                    .iter()
                    .all(|other| other.session != session);
                if same && free {
                    let moved = placed.remove(look);
                    placed.insert(end, moved);
                    end += 1;
                }
                look += 1;
            }
        }
        at = end;
    }
    placed
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
