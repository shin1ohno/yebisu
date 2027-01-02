//! What the hand did to one clause of the marked text.
use super::{Clause, Step, TAP_MS, is_middle, slice, steps, utf16};
use crate::{
    checks::{Change, Seen, Verdict},
    event::{Event, Field, base, chord},
};

/// What the check asks for.
pub(in crate::checks) struct Wanted {
    pub(in crate::checks) change: Change,
    pub(in crate::checks) emoji: bool,
    pub(in crate::checks) caret: bool,
    pub(in crate::checks) then_edited: bool,
}

/// How far the hand and the clause got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::checks) enum Progress {
    /// No such clause was selected.
    Nothing,
    /// It is selected, and nothing came of it yet.
    Selected,
    /// The input method did something else to the text.
    Changed,
    /// It was deleted or replaced.
    Done,
}

/// An emoji, which UTF-16 splits in two.
fn is_emoji(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|char| {
            char.len_utf16() == 2
                || matches!(char, '\u{200d}' | '\u{fe0f}' | '\u{2600}'..='\u{27bf}')
        })
}

/// A selected clause with the text around it.
#[derive(Clone, Debug)]
struct Target {
    head: String,
    clause: String,
    tail: String,
    start: usize,
}

impl Target {
    fn of(text: &str, clause: Clause, emoji: bool) -> Option<Self> {
        let (start, end) = clause.filter(|(start, end)| start < end)?;
        if emoji && !is_middle(text, clause) {
            return None;
        }
        let inside = slice(text, start, end)?;
        let target = Self {
            head: slice(text, 0, start)?.to_owned(),
            clause: inside.to_owned(),
            tail: slice(text, end, utf16(text))?.to_owned(),
            start,
        };
        // Alone it has no rest that could stay marked.
        let alone = target.head.is_empty() && target.tail.is_empty();
        (!alone && (!emoji || is_emoji(inside))).then_some(target)
    }

    fn rest(&self) -> String {
        format!("{}{}", self.head, self.tail)
    }

    /// Whether only a piece of the text around the clause is left. The input
    /// method may turn the text back into its reading, but that is no piece.
    fn lost_more(&self, text: &str) -> bool {
        let pieces = [self.head.as_str(), self.tail.as_str()];
        pieces.iter().any(|piece| piece.contains(text))
    }

    /// What stands in the place of the clause, when the text around it is the
    /// same.
    fn instead<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.strip_prefix(&self.head)?.strip_suffix(&self.tail)
    }
}

/// The edit as far as the record shows it, or what is wrong with it.
struct Edit {
    progress: Progress,
    edited: bool,
}

/// A selected clause was deleted or replaced: the rest is still marked, with
/// the caret where the clause was. The input method may first turn the clause
/// back into its reading, so what is in its place may change more than once;
/// what stands around it may not.
fn follow(seen: &Seen<'_>, field: Field, wanted: &Wanted) -> Result<Edit, Verdict> {
    let mut target: Option<Target> = None;
    // The text right after the edit.
    let mut after: Option<&str> = None;
    let mut found = Edit {
        progress: Progress::Nothing,
        edited: false,
    };
    // Marked text is open.
    let mut open = false;
    // The clause is still selected: what happens next is what the key did.
    let mut selected = false;
    for (event, step) in steps(seen, field) {
        let done = found.progress == Progress::Done;
        let wrong = match step {
            Step::Shown { text, .. } if text.contains('\u{fffd}') => {
                format!("half an emoji is left in {text:?}")
            }
            Step::Shown { text, clause } => {
                open = true;
                let was_selected = std::mem::take(&mut selected);
                let changed = target.as_ref().filter(|_| !done).map(|target| {
                    let now = target.instead(text);
                    let deleted = target.rest() == text;
                    let replaced = now.is_some_and(|now| !now.is_empty() && now != target.clause);
                    (deleted, replaced, now.is_some())
                });
                let hit = changed.is_some_and(|(deleted, replaced, _)| match wanted.change {
                    Change::Deleted => deleted,
                    Change::Replaced => replaced,
                });
                if done {
                    found.edited |= after.is_some_and(|after| after != text);
                    continue;
                }
                if let (Some(target), true) = (&target, hit) {
                    let start = target.start;
                    if wanted.caret && clause != Some((start, start)) {
                        return Err(Verdict::fail(
                            format!("the caret is at {clause:?}, the clause was at {start}"),
                            [event.seq],
                        ));
                    }
                    found.progress = Progress::Done;
                    after = Some(text);
                    continue;
                }
                if was_selected
                    && wanted.change == Change::Replaced
                    && changed.is_some_and(|(.., around)| !around)
                    && !starts_over(seen, event.ms)
                {
                    format!("the edit of one clause also changed what is around it: {text:?}")
                } else if was_selected
                    && wanted.change == Change::Deleted
                    && target.as_ref().is_some_and(|target| target.lost_more(text))
                {
                    format!("more than the clause was deleted: {text:?} is left")
                } else {
                    // A text put at the caret instead would be right at the end too.
                    let counts = |target: &Target| {
                        wanted.change != Change::Replaced || !target.tail.is_empty()
                    };
                    if let Some(next) = Target::of(text, clause, wanted.emoji).filter(counts) {
                        target = Some(next);
                        selected = true;
                        found.progress = Progress::Selected;
                    } else if target.is_some() {
                        found.progress = Progress::Changed;
                    }
                    continue;
                }
            }
            Step::Confirmed(text) | Step::Plain(text)
                if !done
                    && wanted.change == Change::Deleted
                    && target.as_ref().is_some_and(|target| target.rest() == text) =>
            {
                "the rest was confirmed instead of staying marked".to_owned()
            }
            Step::Discarded(_) | Step::Refused if open && target.is_some() => {
                "the whole composition was lost".to_owned()
            }
            Step::Cancelled if selected => "the whole composition was lost".to_owned(),
            _ => {
                open = false;
                selected = false;
                if !done {
                    target = None;
                    found.progress = Progress::Nothing;
                }
                continue;
            }
        };
        return Err(Verdict::fail(wrong, [event.seq]));
    }
    Ok(found)
}

/// Escape and Backspace may turn the whole text back into its reading: that is
/// the hand's.
fn starts_over(seen: &Seen<'_>, ms: u64) -> bool {
    seen.events.iter().any(|event| {
        event.ms.abs_diff(ms) <= TAP_MS
            && matches!(&event.event, Event::Key { chord: name, .. } if matches!(base(&chord(name)), "escape" | "backspace"))
    })
}

pub(in crate::checks) fn edited(seen: &Seen<'_>, field: Field, wanted: &Wanted) -> Verdict {
    match follow(seen, field, wanted) {
        Err(wrong) => wrong,
        Ok(edit) if edit.progress == Progress::Done && (edit.edited || !wanted.then_edited) => {
            Verdict::Pass
        }
        Ok(_) => Verdict::Pending,
    }
}

pub(in crate::checks) fn progress(
    seen: &Seen<'_>,
    field: Field,
    change: Change,
    emoji: bool,
) -> Progress {
    let wanted = Wanted {
        change,
        emoji,
        caret: false,
        then_edited: false,
    };
    follow(seen, field, &wanted).map_or(Progress::Nothing, |edit| edit.progress)
}
