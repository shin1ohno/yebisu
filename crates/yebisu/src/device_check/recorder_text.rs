//! Marked text, commits and discards, and what yebisu puts on the pasteboard.
//!
//! Taps sit on both sides of the callback UIKit makes, so `accepted` is what
//! the field or the terminal's queue really kept, not what the callback asked.
use super::{State, keys::by_the_app_now, privacy::Whose, trace::Caller, with};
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
    caller: Caller,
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
/// start in UTF-16, and where it begins in the field.
fn marked_part(input: &Input) -> Option<(String, (usize, usize), usize)> {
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
        marked.start,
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

    fn commit(&mut self, edit: &Edit, content: &str, kept: bool) {
        let (field, text) = (edit.field, edit.text.clone());
        if text.is_empty() {
            return;
        }
        let (client, retired, via) = edit.caller;
        self.mark(
            field,
            content,
            Event::Commit {
                field,
                text,
                composing: edit.before.1.is_some(),
                accepted: kept,
                client,
                retired,
                via,
            },
        );
    }

    /// The terminal's queue took (`kept`) or refused the running commit.
    pub(super) fn commit_sent(&mut self, kept: bool) {
        let Some(mut edit) = self.edit.take() else {
            return;
        };
        if !edit.done {
            edit.done = true;
            self.commit(&edit, &edit.text, kept);
        }
        self.edit = Some(edit);
    }
}

fn begin(whose: &Whose<'_>, text: &str, marking: Option<Option<Range<usize>>>, input: &Input) {
    with(|state| {
        state.aim(whose);
        let caller = state.caller();
        state.edit = Some(Edit {
            field: whose.field,
            text: text.to_owned(),
            marking,
            before: state_of(input),
            caller,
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
        // A text that the app itself put there is told by its act.
        if by_the_app_now() {
            return;
        }
        state.forget_latch();
        if edit.done {
            return;
        }
        let composing = edit.before.1.is_some();
        let (client, retired, _) = edit.caller;
        let changed = state_of(input) != edit.before;
        match marked_part(input) {
            // UIKit edits inside the marked text with a plain replacement.
            Some((text, clause, at)) if changed => state.mark(
                edit.field,
                &input.text,
                Event::Mark {
                    field: edit.field,
                    text,
                    selected: Some(clause),
                    accepted: true,
                    at: Some(at),
                    client,
                    retired,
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
                    client,
                    retired,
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
                state.commit(&edit, content, kept);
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
        let kept = marked_part(input).filter(|(text, ..)| *text == edit.text);
        let content = if kept.is_some() {
            &input.text
        } else {
            &edit.text
        };
        // yebisu kept what UIKit set only if it kept the clause too: another
        // one would send the candidate window and the conversion elsewhere.
        let accepted = kept
            .as_ref()
            .is_some_and(|(_, clause, _)| asked.is_none_or(|asked| asked == *clause));
        let at = kept.as_ref().map(|(.., at)| *at);
        let selected = kept.map(|(_, clause, _)| clause).or(asked);
        let (client, retired, _) = edit.caller;
        state.mark(
            edit.field,
            content,
            Event::Mark {
                field: edit.field,
                text: edit.text.clone(),
                selected,
                accepted,
                at,
                client,
                retired,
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
        let practised = matches!(field, Field::Terminal | Field::Find | Field::Palette);
        let kept = own || (practised && state.may(field, text));
        state.copying = Some(kept.then(|| text.to_owned()));
    });
    #[cfg(test)]
    super::rig::wrote_pasteboard();
}

/// yebisu asked UIKit to replace its text client `client`, whose composition it threw
/// away, for the `serial`-th time. Until that is done its input is paused.
pub(crate) fn client_asked(serial: u64, client: u64) {
    client_fact("requested", serial);
    client_fact("old", client);
}

/// The replacement `serial` is done, and the pause ends with it. `newest` is the last
/// one that was asked for: an older one would let a text of its time through.
pub(crate) fn client_replaced(serial: u64, newest: u64) {
    client_fact("completed", serial);
    client_fact("behind", newest.saturating_sub(serial));
}

/// The replacement `serial` was refused, or belongs to what is not there any more.
pub(crate) fn client_kept(serial: u64) {
    client_fact("refused", serial);
}

/// Every one counts, also one with the same number as before.
fn client_fact(name: &str, value: u64) {
    with(|state| {
        state.emit(Event::Screen {
            key: format!("text_client.{name}"),
            value: value.into(),
        });
    });
}
