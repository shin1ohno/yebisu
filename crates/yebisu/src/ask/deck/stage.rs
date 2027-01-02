//! The one rule for every press (docs/answer-deck-screen.md, section 6).
//!
//! What a press means and where its button stands is a scene. Every scene
//! that is painted, and that nothing covers, is a generation: it begins with
//! the first frame that shows it and ends with the first change of anything
//! in it, whoever made the change. A press counts only in the generation it
//! went down in, and not before that one is `GUARD` old. There is no list of
//! events that need a pause: what is not the same scene is a new one.
//!
//! What a generation has shown in full is kept with it, so one press never
//! sends words that were cut, on another page or below the edge.
use super::{Content, Deck, Drawn, Edges, Item, Key, Note, Standing, Target, press::GUARD};
use crate::ask::model::{Recommendation, Reply};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// Words that one press sends only after all of them were painted.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// The button of the choice with this key.
    Choice(String),
    /// What that choice allows from now on, on its button.
    Grants(String),
    /// The button of an option, by the places of its ask and of itself.
    Option(usize, usize),
    /// The suggested answer in its box.
    Suggestion,
    /// The suggestion's own words in its box, as they are sent.
    Words,
    /// These ticks of a set on the button that sends them.
    Ticks(String),
}

/// What one frame showed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sight {
    /// Where the buttons stand: left, top, width and height.
    pub(crate) area: [i32; 4],
    pub(crate) parts: BTreeSet<Part>,
    /// The rows in the pane, each with whether its top and its bottom edge
    /// were in sight.
    pub(crate) rows: Vec<(usize, bool, bool)>,
}

/// Everything that decides what a press does and which button it finds. The
/// owner's own ticks are not in it: the next tick means the same.
#[derive(Clone, Debug, PartialEq)]
struct Scene {
    card: Option<(Key, Option<Drawn>, Standing)>,
    /// What a card that is no question says: its key names only the place.
    other: Option<(Content, u64)>,
    made: Option<Arc<Recommendation>>,
    /// The ask whose options are on the screen, and which page of them.
    active: (usize, usize),
    typing: Option<Target>,
    armed: Option<Reply>,
    note: Option<Note>,
    /// Cards wait behind the end.
    more: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Stage {
    scene: Scene,
    area: [i32; 4],
    generation: u64,
    since: Instant,
    parts: BTreeSet<Part>,
}

impl Deck {
    fn scene(&self, now: Instant) -> Scene {
        let front = self.front.as_ref();
        Scene {
            card: front.map(|front| {
                let drawn = front.item.drawn().cloned();
                (front.item.key.clone(), drawn, front.standing)
            }),
            other: self
                .current()
                .filter(|item| item.drawn().is_none())
                .map(|item| (item.content.clone(), item.since_ms)),
            made: self.current().and_then(Item::recommendation).cloned(),
            active: (self.draft.active, self.page),
            typing: self.draft.typing.clone(),
            armed: self.armed(now).map(|armed| armed.reply().clone()),
            note: self.record.notes().first().cloned(),
            more: front.is_none() && !self.items.is_empty(),
        }
    }

    /// The deck was painted at `now` with nothing above it. True when that
    /// changes what a press needs.
    pub(crate) fn painted(&mut self, now: Instant, sight: Sight) -> bool {
        let scene = self.scene(now);
        let same = |stage: &Stage| stage.scene == scene && stage.area == sight.area;
        if !self.stage.as_ref().is_some_and(same) {
            self.generation += 1;
            self.stage = Some(Stage {
                scene,
                area: sight.area,
                generation: self.generation,
                since: now,
                parts: BTreeSet::new(),
            });
        }
        let mut changed = false;
        if let Some(stage) = &mut self.stage {
            let before = stage.parts.len();
            stage.parts.extend(sight.parts);
            changed = stage.parts.len() != before;
        }
        self.saw_rows(now, &sight.rows) || changed
    }

    /// The rows are those of the second step while it shows its own, and
    /// else the card's.
    fn saw_rows(&mut self, now: Instant, rows: &[(usize, bool, bool)]) -> bool {
        if self.armed(now).is_some()
            && let Some(armed) = &mut self.armed
            && !armed.rows().is_empty()
        {
            return armed.saw(now, rows);
        }
        let Some(front) = &mut self.front else {
            return false;
        };
        front.since.get_or_insert(now);
        let Some(card) = front.item.card() else {
            return false;
        };
        let count = card.evidence.rows.len();
        let viewed = self.viewed.entry(front.item.key.clone()).or_default();
        viewed.seen.resize(count, Edges::default());
        Edges::note(&mut viewed.seen, rows)
    }

    /// Something stands above the deck, or the app is not on the screen:
    /// what is painted now nobody sees.
    pub(crate) fn covered(&mut self, now: Instant) {
        self.stage = None;
        self.pause(now);
    }

    /// The time the card was on the screen counts to what it had before.
    pub(super) fn pause(&mut self, now: Instant) {
        if let Some(front) = &mut self.front
            && let Some(since) = front.since.take()
        {
            let viewed = self.viewed.entry(front.item.key.clone()).or_default();
            viewed.before += now.saturating_duration_since(since);
        }
    }

    /// The generation a press belongs to now; none while what is on the
    /// screen is not what was painted, or was not there for long enough.
    pub(crate) fn ready(&self, now: Instant) -> Option<u64> {
        let stage = self.stage.as_ref()?;
        let old = now.saturating_duration_since(stage.since) >= GUARD;
        (old && stage.scene == self.scene(now)).then_some(stage.generation)
    }

    /// Whether `part` was painted in full in this generation.
    pub(crate) fn said(&self, part: &Part) -> bool {
        let stage = self.stage.as_ref();
        stage.is_some_and(|stage| stage.parts.contains(part))
    }

    /// Lines of the card on the screen that an approval is about and that
    /// were never in sight, of how many.
    pub(crate) fn unseen(&self) -> (usize, usize) {
        let Some(card) = self.current().and_then(Item::card) else {
            return (0, 0);
        };
        let seen = self
            .current()
            .and_then(|item| self.viewed.get(&item.key))
            .map(|viewed| viewed.seen.iter().map(Edges::whole).collect::<Vec<_>>())
            .unwrap_or_default();
        (card.evidence.unseen(&seen), card.evidence.unseen(&[]))
    }

    /// How long the card on the screen has been looked at, in all.
    pub(super) fn looked_at(&self, now: Instant) -> Duration {
        let Some(front) = &self.front else {
            return Duration::ZERO;
        };
        let before = self.viewed.get(&front.item.key).map(|viewed| viewed.before);
        let since = front
            .since
            .map(|since| now.saturating_duration_since(since));
        before.unwrap_or_default() + since.unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
