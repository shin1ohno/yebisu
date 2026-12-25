//! The engine's part for agents' input boxes: what a key does there, when a
//! submit was taken, and how far a box is trusted.

use super::{Engine, Lock, Pending, typed_style};
use crate::{
    Key, Named, Style,
    apply::State,
    boxed::{self, Edge, Shape},
    boxfind::{self, Sight, field},
    boxkeys::{self, press},
    field::{Field, Found, Wrap},
    grid::Caret,
    learn::{Edit, Prompt, leaves_line},
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

/// How long an agent that has a key may take to show it: 180 ms were seen on
/// a busy host. A box that shows what is typed by nature is worth waiting
/// for; a key taken for swallowed that comes after all costs the line.
const BOX_REDRAW: Duration = Duration::from_millis(600);
/// How long a shell at the other end of a connection may take.
const FAR_REDRAW: Duration = Duration::from_millis(1500);

fn shape(field: &Field) -> Option<Shape> {
    match field.wrap {
        Wrap::Box(shape) => Some(shape),
        _ => None,
    }
}

/// A box is one place to type, whatever it holds and wherever it stands.
pub(super) fn prompt(field: &Field) -> Option<Prompt> {
    let shape = shape(field)?;
    let mut hasher = DefaultHasher::new();
    let kind = match shape.edge {
        Edge::Rule => "box between rules",
        Edge::Band => "box in a band",
        Edge::Frame => "box in a frame",
    };
    kind.hash(&mut hasher);
    Some(Prompt {
        id: hasher.finish(),
        trusted: true,
        trust: None,
    })
}

/// Rules and bands are drawn by agents that always show what is typed. A
/// frame could be any program's, one that asks for a password too: there
/// an echo has to be seen first.
fn shows_by_nature(field: &Field) -> bool {
    shape(field).is_some_and(|shape| shape.edge != Edge::Frame)
}

impl Engine {
    /// The locked box, if the confirmed screen still shows it and it takes
    /// text (not in vim's normal mode).
    pub(super) fn box_in_sight(&self) -> Option<u64> {
        let lock = self.lock.as_ref()?;
        let prompt = prompt(&lock.field)?;
        let open = |caret| matches!(boxfind::find(&self.grid, caret), Sight::Open(_));
        let seen = lock.missed.is_none() || self.grid.caret.is_some_and(open);
        seen.then_some(prompt.id)
    }

    /// How long after its receipt a key's result may take to come. Behind a
    /// lost packet it comes a whole retransmission later than the receipt.
    pub(super) fn redraw(&self, pending: &Pending) -> Duration {
        let boxed = |lock: &Lock| shape(&lock.field).is_some();
        if !self.lock.as_ref().is_some_and(boxed) && self.front.remote() {
            // Nobody tells how far away the other end is.
            FAR_REDRAW
        } else if !self.lock.as_ref().is_some_and(boxed) {
            super::REDRAW
        } else if pending.state.is_some() {
            BOX_REDRAW + self.rtt.overdue()
        } else {
            // Nothing is drawn meanwhile; most such keys change the text and
            // are recognised by that.
            super::REDRAW + self.rtt.overdue() / 2
        }
    }

    /// A text read off the screen that is one of those known here is that
    /// one: its row ends are certain, and it is not from the history.
    pub(super) fn recognise(&self, caret: Caret, found: &mut Found) {
        let (Some(lock), Some(shape)) = (&self.lock, shape(&found.field)) else {
            return;
        };
        if prompt(&lock.field) != prompt(&found.field) {
            return;
        }
        let at = (
            caret.x.saturating_sub(shape.left),
            caret.y.saturating_sub(shape.top),
        );
        let states = self
            .pending
            .iter()
            .filter_map(|pending| pending.state.as_ref());
        let known = states
            .chain(std::iter::once(&lock.base))
            .find_map(|state| shape.holds(&self.grid, &state.line, at));
        if let Some(mut line) = known {
            for glyph in &mut line.glyphs {
                glyph.guess = false;
            }
            found.line = line;
        }
    }

    /// Enter sends a plain text and leaves the box empty. Not known: what it
    /// does with a command, in a list, after a backslash, to a text that was
    /// not typed here, and in Codex right after keys in a burst, where it
    /// may type a newline. `before`: how many pending keys come before it.
    fn sends(&self, now: Duration, before: usize, shape: &Shape, state: &State) -> bool {
        const BURST: Duration = Duration::from_millis(40);
        let line = &state.line;
        let first = line.glyphs.first().map_or("", |glyph| glyph.sym.as_str());
        let last = line.glyphs.last().map_or("", |glyph| glyph.sym.as_str());
        let lists = |glyph: &crate::line::Glyph| matches!(glyph.sym.as_str(), "@" | "$");
        let burst = shape.edge == Edge::Band
            && before
                .checked_sub(2)
                .and_then(|second| self.pending.get(second))
                .is_some_and(|second| second.at + BURST > now);
        !line.glyphs.is_empty()
            && line.mode.is_none()
            && !line.foreign
            && !self.grid.outside.modal
            && first != "/"
            && last != "\\"
            && !line.glyphs.iter().any(lists)
            && !burst
    }

    /// The oldest key did something only the program knows (a completion, a
    /// message from the history), the box shows another text since, and no
    /// later key can have come back yet: this text is what that key made.
    pub(super) fn recalled(&self, found: &Found, now: Duration) -> bool {
        let Some(lock) = &self.lock else {
            return false;
        };
        let trip = self.rtt.least() * 9 / 10;
        let back = |pending: &&Pending| pending.at + trip <= now;
        let base = &lock.base.line;
        shape(&found.field).is_some()
            && prompt(&lock.field) == prompt(&found.field)
            && self
                .pending
                .front()
                .is_some_and(|front| front.state.is_none())
            && self.pending.iter().take_while(back).count() == 1
            && !(same_text(&base.glyphs, &found.line.glyphs) && base.caret == found.line.caret)
    }

    /// The key as the box takes it: some keys that leave a shell's line
    /// type a newline or delete a letter here.
    pub(super) fn meant(&self, key: &Key) -> Option<Key> {
        let lock = self.lock.as_ref()?;
        let shape = shape(&lock.field)?;
        let state = match self.pending.back() {
            Some(pending) => pending.state.as_ref(),
            None => Some(&lock.base),
        };
        boxkeys::newline(key, shape.manner).or_else(|| boxkeys::deletes(key, &state?.line))
    }

    /// What `key` does to `state` in the locked field.
    pub(super) fn pressed(
        &self,
        (now, before): (Duration, usize),
        field: &Field,
        state: &State,
        key: &Key,
    ) -> (Option<Edit>, Option<State>) {
        let style = typed_style(state);
        let Some(shape) = shape(field) else {
            return self.pressed_in_line(state, key, style);
        };
        // Esc closes a menu at most, unless the box knows vim's modes; a
        // second one would clear the text.
        if let Key::Named(Named::Esc, mods) = key {
            let once = mods.is_none() && !self.grid.outside.modal && !state.line.escaped;
            let mut next = state.clone();
            next.line.escaped = true;
            return (Some(Edit::Escape), once.then_some(next));
        }
        if matches!(key, Key::Named(Named::Enter, mods) if mods.is_none()) {
            let sends = self.sends(now, before, &shape, state);
            let mut empty = State::default();
            empty.line.sent = true;
            return (Some(Edit::Submit), sends.then_some(empty));
        }
        // While a command is being chosen these keys go through the list.
        let name = |glyph: &crate::line::Glyph| !glyph.sym.blank();
        let glyphs = &state.line.glyphs;
        if matches!(key, Key::Named(Named::Up | Named::Down, mods) if mods.is_none())
            && glyphs
                .first()
                .is_some_and(|glyph| glyph.sym.as_str() == "/")
            && glyphs.iter().all(name)
            && boxfind::lists_commands(&self.grid, &shape)
        {
            return (Some(Edit::Choose), Some(state.clone()));
        }
        let style = match self.grid.outside.letters {
            Some(letters) if style == Style::default() => letters,
            _ => style,
        };
        let (edit, next) = press(state, key, shape.manner, style);
        // Another number of rows moves the box: a kind of its own, so that
        // a version that breaks rows otherwise loses only these.
        let count = |state: &State| Some(field.lay(&state.line, self.grid.rows)?.end.1);
        let moves = next
            .as_ref()
            .is_some_and(|next| count(next) != count(state));
        match edit {
            Some(edit) if moves && edit != Edit::Newline => (Some(Edit::Wrap), next),
            edit => (edit, next),
        }
    }

    /// The box on a screen that was found to show `state`.
    pub(super) fn settle(&mut self, caret: Caret, state: &State) -> Option<Field> {
        let shape = shape(&self.lock.as_ref()?.field)?;
        Some(field(shape.settled(&self.grid, caret, &state.line)?))
    }

    /// How many of the first `count` keys, all overdue, the screen shows
    /// although it never changed for them: Home at a row's start, a blank
    /// the box swallows.
    pub(super) fn shown_already(&self, count: usize) -> Option<usize> {
        let (lock, caret) = (self.lock.as_ref()?, self.grid.caret?);
        let shape = shape(&lock.field)?;
        (1..=count).rev().find(|count| {
            self.pending
                .get(count - 1)
                .and_then(|pending| pending.state.as_ref())
                .is_some_and(|state| boxed::fit(shape, &self.grid, caret, &[state]).is_some())
        })
    }

    /// Whether typing into the box just found shows without a proof.
    pub(super) fn shows(&self, field: &Field) -> bool {
        shows_by_nature(field)
            && prompt(field).is_some_and(|prompt| !self.learned.is_mute(prompt.id))
    }

    /// After a submit the box is empty but for what was typed since: the
    /// pending keys this screen contains.
    pub(super) fn emptied(&self, found: &Found, newest: usize) -> Option<usize> {
        let lock = self.lock.as_ref()?;
        shape(&lock.field)?;
        let manner = shape(&found.field)?.manner;
        let mut submits = (0..self.pending.len())
            .filter(|&at| self.pending.get(at).is_some_and(|p| submits(&p.key)));
        let at = submits.next()?;
        if submits.next().is_some() || at >= newest {
            return None;
        }
        let sent = match at.checked_sub(1) {
            None => Some(&lock.base),
            Some(before) => self.pending.get(before)?.state.as_ref(),
        };
        let gone = sent.is_some_and(|sent| {
            !sent.line.glyphs.is_empty() && !same_text(&sent.line.glyphs, &found.line.glyphs)
        });
        if !gone && !self.submitted() {
            return None;
        }
        let mut state = State::default();
        for count in at + 1..=newest {
            if same_text(&state.line.glyphs, &found.line.glyphs)
                && state.line.caret == found.line.caret
            {
                return Some(count);
            }
            let key = &self.pending.get(count)?.key;
            state = press(&state, key, manner, Style::default()).1?;
        }
        None
    }

    /// Keeps what the locked box tells about later screens.
    pub(super) fn remember_box(&mut self, before: Option<Field>) {
        if let Some(lock) = &self.lock {
            if let Some(before) = before.as_ref().and_then(shape)
                && let Some(now) = shape(&lock.field)
            {
                boxfind::watch(&mut self.grid, &before, &now);
            }
            boxfind::remember(&mut self.grid, &lock.field, &lock.base.line);
        }
    }
}

fn submits(key: &Key) -> bool {
    leaves_line(key) && !matches!(key, Key::Named(Named::Esc, _))
}

/// A key whose missing echo means that typing does not show.
pub(super) fn typed(field: &Field, pending: &Pending) -> bool {
    let known = shape(field).is_none() || pending.state.is_some();
    known && matches!(pending.key, Key::Text(_))
}

fn same_text(one: &[crate::line::Glyph], other: &[crate::line::Glyph]) -> bool {
    one.len() == other.len() && one.iter().zip(other).all(|(a, b)| a.sym == b.sym)
}

/// How often the text of `line` stands above its box, as agents show a
/// message that was sent: its start behind the same mark.
pub(crate) fn sent_copies(
    grid: &crate::grid::Grid,
    shape: Shape,
    line: &crate::line::Line,
) -> usize {
    const START: usize = 24;
    let text: String = line
        .glyphs
        .iter()
        .take_while(|glyph| !crate::wrap::is_newline(glyph) && !crate::wrap::is_doubtful(glyph))
        .take(START)
        .map(|glyph| glyph.sym.as_str())
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return 0;
    }
    (0..shape.top.saturating_sub(1))
        .filter(|&y| {
            boxed::marks(grid, 0, y)
                && grid
                    .row_text(y)
                    .chars()
                    .skip(1)
                    .collect::<String>()
                    .trim_start()
                    .starts_with(text)
        })
        .count()
}

#[cfg(test)]
#[path = "engine_box_tests.rs"]
mod tests;
