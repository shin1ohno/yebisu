//! Marked text, commits and discards, and what yebisu puts on the pasteboard.
//!
//! Taps sit on both sides of the callback UIKit makes, so `accepted` is what
//! the field or the terminal's queue really kept, not what the callback asked.
use super::{State, privacy::Whose, with};
use crate::{
    input::Input,
    terminal::InputTarget,
    terminal_input::{Destination, TerminalInput},
};
use std::ops::Range;
use yebisu_check::event::{Event, Field};

/// A callback of UIKit's text input in progress.
pub(super) struct Edit {
    field: Field,
    text: String,
    /// The clause the callback asked for, when it sets marked text.
    marking: Option<Option<Range<usize>>>,
    before: (String, Option<Range<usize>>, Range<usize>),
    /// Recorded already, or no text after all.
    done: bool,
}

fn state_of(input: &Input) -> (String, Option<Range<usize>>, Range<usize>) {
    (
        input.text.clone(),
        input.marked.clone(),
        input.selected.clone(),
    )
}

/// The marked part of a field and the clause in it, both counted from its
/// start in UTF-16.
fn marked_part(input: &Input) -> Option<(String, (usize, usize))> {
    let marked = input.marked.clone()?;
    let text = input
        .text
        .get(input.byte(marked.start)..input.byte(marked.end))?
        .to_owned();
    let length = marked.end.saturating_sub(marked.start);
    let within = |at: usize| at.saturating_sub(marked.start).min(length);
    Some((
        text,
        (within(input.selected.start), within(input.selected.end)),
    ))
}

impl State {
    /// Whether a UIKit text callback is running.
    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// The running commit is a key: it is recorded as one, not as text.
    pub(super) fn edit_became_key(&mut self) {
        if let Some(edit) = &mut self.edit {
            edit.done = true;
        }
    }

    fn mark(&mut self, field: Field, content: &str, event: Event) {
        self.forget_place(field);
        if self.may(field, content) {
            self.emit(event);
        }
    }

    fn commit(&mut self, field: Field, content: &str, text: String, composing: bool, kept: bool) {
        if text.is_empty() {
            return;
        }
        self.mark(
            field,
            content,
            Event::Commit {
                field,
                text,
                composing,
                accepted: kept,
                client: None,
                retired: false,
                via: None,
            },
        );
    }

    /// The terminal's queue took (`kept`) or refused the running commit.
    pub(super) fn commit_sent(&mut self, kept: bool) {
        let Some(edit) = self.edit.as_mut().filter(|edit| !edit.done) else {
            return;
        };
        edit.done = true;
        let (field, text) = (edit.field, edit.text.clone());
        let composing = edit.before.1.is_some();
        self.commit(field, &text.clone(), text, composing, kept);
    }
}

fn begin(whose: &Whose<'_>, text: &str, marking: Option<Option<Range<usize>>>, input: &Input) {
    with(|state| {
        state.aim(whose);
        state.edit = Some(Edit {
            field: whose.field,
            text: text.to_owned(),
            marking,
            before: state_of(input),
            done: false,
        });
    });
}

/// UIKit is about to commit `text` into a field, which holds `input`.
pub(crate) fn typing<'a>(whose: impl Into<Whose<'a>>, text: &str, input: &Input) {
    begin(&whose.into(), text, None, input);
}

/// UIKit is about to set marked text with `clause` selected.
pub(crate) fn marking<'a>(
    whose: impl Into<Whose<'a>>,
    text: &str,
    clause: Option<&Range<usize>>,
    input: &Input,
) {
    begin(&whose.into(), text, Some(clause.cloned()), input);
}

/// The commit of [`typing`] is over; `input` is what the field holds now.
pub(crate) fn typed(input: &Input) {
    with(|state| {
        let Some(edit) = state.edit.take() else {
            return;
        };
        state.forget_latch();
        if edit.done {
            return;
        }
        let composing = edit.before.1.is_some();
        let changed = state_of(input) != edit.before;
        match marked_part(input) {
            // UIKit edits inside the marked text with a plain replacement.
            Some((text, clause)) if changed => state.mark(
                edit.field,
                &input.text,
                Event::Mark {
                    field: edit.field,
                    text,
                    selected: Some(clause),
                    accepted: true,
                    at: None,
                    client: None,
                    retired: false,
                },
            ),
            // The input method took its marked text back.
            None if composing && edit.text.is_empty() => state.mark(
                edit.field,
                &edit.before.0,
                Event::Mark {
                    field: edit.field,
                    text: String::new(),
                    selected: None,
                    accepted: true,
                    at: None,
                    client: None,
                    retired: false,
                },
            ),
            marked => {
                // The terminal's queue says when it kept a commit
                // (`commit_sent`); every other field shows it, whole and
                // before the caret.
                let before = input.text.get(..input.byte(input.selected.end));
                let kept = changed
                    && marked.is_none()
                    && edit.field != Field::Terminal
                    && before.is_some_and(|before| before.ends_with(&edit.text));
                let content = if kept { &input.text } else { &edit.text };
                state.commit(edit.field, content, edit.text.clone(), composing, kept);
            }
        }
    });
}

/// The marked text of [`marking`] is set, or refused.
pub(crate) fn marked(input: &Input) {
    with(|state| {
        let Some(edit) = state.edit.take() else {
            return;
        };
        let Some(asked) = edit.marking else { return };
        let asked = asked.map(|clause| (clause.start, clause.end));
        let kept = marked_part(input).filter(|(text, _)| *text == edit.text);
        let content = if kept.is_some() {
            &input.text
        } else {
            &edit.text
        };
        // yebisu kept what UIKit set only if it kept the clause too: another
        // one would send the candidate window and the conversion elsewhere.
        let accepted = kept
            .as_ref()
            .is_some_and(|(_, clause)| asked.is_none_or(|asked| asked == *clause));
        let selected = kept.map(|(_, clause)| clause).or(asked);
        state.mark(
            edit.field,
            content,
            Event::Mark {
                field: edit.field,
                text: edit.text.clone(),
                selected,
                accepted,
                at: None,
                client: None,
                retired: false,
            },
        );
    });
}

/// Why the terminal's marked text goes, if it does: the next [`discarded`]
/// takes it.
pub(crate) fn because(why: &'static str) {
    with(|state| state.why = Some(why));
}

/// The terminal's input drops its composition, if it holds one.
pub(crate) fn discarded(input: &TerminalInput) {
    with(|state| {
        let why = state.why.take().unwrap_or("dropped");
        if !input.composition.text.is_empty() {
            state.discard(Field::Terminal, why);
        }
    });
}

/// One of yebisu's own fields drops its marked text.
pub(crate) fn dropped(field: Field, input: &Input, why: &'static str) {
    with(|state| {
        if input.marked.is_some() {
            state.discard(field, why);
        }
    });
}

impl State {
    fn discard(&mut self, field: Field, why: &str) {
        self.forget_place(field);
        self.emit(Event::Discard {
            field,
            why: why.into(),
        });
    }
}

/// How the terminal's destination changed, for [`because`].
pub(crate) fn destination_change(
    old: Option<&Destination>,
    new: Option<&Destination>,
) -> &'static str {
    let (Some(old), Some(new)) = (old, new) else {
        return "disconnected";
    };
    if old.generation != new.generation {
        return "reconnected";
    }
    if old.boot != new.boot {
        return "host restarted";
    }
    match (&old.target, &new.target) {
        (InputTarget::Pane(old), InputTarget::Pane(new)) if old != new => "pane changed",
        (InputTarget::Pane(_), InputTarget::Popup(_)) => "popup opened",
        (InputTarget::Popup(_), InputTarget::Pane(_)) => "popup closed",
        (InputTarget::Popup(old), InputTarget::Popup(new)) if old != new => "popup replaced",
        _ => "destination changed",
    }
}

/// yebisu is about to put `text`, taken from a field, on the pasteboard. The
/// next snapshot sees the pasteboard's count change and records both.
pub(crate) fn copying<'a>(whose: impl Into<Whose<'a>>, text: &str) {
    let whose = whose.into();
    with(|state| {
        state.aim(&whose);
        let field = whose.field;
        let own = state.shown.iter().any(|shown| shown == text);
        let kept = own || (field == Field::Terminal && state.may(field, text));
        state.copying = Some(kept.then(|| text.to_owned()));
    });
    #[cfg(test)]
    super::rig::wrote_pasteboard();
}
