//! The entries kept on a device, and what they are kept with.
//!
//! A replay has to begin where the core holds nothing. So at such moments
//! the state is kept too, in the same words, and the oldest entries go only
//! up to the next one of them. If there is none, typing is stuck since the
//! oldest entry: then the entries that follow it stay, and the ones in the
//! middle go.
use std::{collections::VecDeque, fmt, ops::Range, time::Instant};

use super::{
    counts::{Counted, Counts},
    held::{Old, describe, describe_key, describe_release},
    places::Places,
    text::Record,
    word::{
        Count, ENTRIES, Entry, Gap, Held, Id, Key, Outcome, Piece, Routed, Routes, Said, Which,
        Word,
    },
};
use crate::{
    core::{Core, Native},
    effect::{Answer, Effect, Keymap, Route},
    key::Stroke,
    world::{FieldId, Quiet, Where, World},
};

/// Entries between two states that are kept.
const APART: u64 = 32;
/// The entries that stay after a beginning that cannot go.
const HEAD: usize = ENTRIES / 2;

/// A state a replay can begin with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Start {
    /// The number of the entry it comes before.
    at: u64,
    words: Vec<Word>,
}

/// The last calls of the app, each without what was typed. Only types of
/// `word` are in it, so it cannot hold a character.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Trace {
    entries: VecDeque<Entry>,
    /// The number of the oldest entry.
    oldest: u64,
    /// The first one comes before the oldest entry.
    starts: VecDeque<Start>,
    /// Entries that went from the middle, behind the first `HEAD`.
    lost: usize,
    counts: Counts,
}

impl Trace {
    pub fn counts(&self) -> &Counts {
        &self.counts
    }

    /// The trace as it is copied from a device.
    pub fn record(&self) -> Record {
        let mut entries: Vec<Entry> = self.entries.iter().copied().collect();
        if self.lost > 0 {
            entries.insert(HEAD, Word::Lost(Count::new(self.lost)).into());
        }
        let start = self.starts.front();
        Record {
            counts: self.counts,
            start: start.map_or_else(Vec::new, |start| start.words.clone()),
            entries,
        }
    }

    /// Whether the entry before is the same look at the text view.
    fn ends_with(&self, word: Word) -> bool {
        self.entries.back().is_some_and(|entry| entry.word == word)
    }

    fn next(&self) -> u64 {
        self.oldest + (self.entries.len() + self.lost) as u64
    }

    fn push(&mut self, entry: Entry) {
        if self.entries.len() >= ENTRIES {
            self.make_room();
        }
        self.entries.push_back(entry);
    }

    fn make_room(&mut self) {
        // The state the oldest entry follows is of no use without it.
        let next = self.starts.iter().find(|start| start.at > self.oldest);
        let Some(next) = next.map(|start| start.at) else {
            self.entries.remove(HEAD);
            self.lost += 1;
            return;
        };
        let gone = (next - self.oldest) as usize;
        // What is lost lies behind the first `HEAD`, and before this state:
        // there was none since.
        let gone = gone - std::mem::take(&mut self.lost);
        self.entries.drain(..gone.min(self.entries.len()));
        self.oldest = next;
        self.starts.retain(|start| start.at >= next);
    }
}

/// Whether and how a `Recorder` records.
pub trait Keep<T>: Default {
    fn tape(&mut self) -> Option<&mut Tape<T>>;
}

/// Records nothing. The lab searches with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Off;

impl<T> Keep<T> for Off {
    fn tape(&mut self) -> Option<&mut Tape<T>> {
        None
    }
}

/// A trace with what is needed to go on with it. The names of terminals are
/// here and not in the trace.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Tape<T> {
    places: Places<T>,
    trace: Trace,
    old: Old,
    last: Option<Instant>,
    /// UIKit was told, and a press it was given brought nothing.
    unanswered: bool,
}

/// Only the trace: the names of terminals are the app's.
impl<T> fmt::Debug for Tape<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_tuple("Tape").field(&self.trace).finish()
    }
}

impl<T> Default for Tape<T> {
    fn default() -> Self {
        Self {
            places: Places::default(),
            trace: Trace::default(),
            old: Old::default(),
            last: None,
            unanswered: false,
        }
    }
}

impl<T> Keep<T> for Tape<T> {
    fn tape(&mut self) -> Option<&mut Self> {
        Some(self)
    }
}

/// A call that is under way.
pub(crate) struct Call {
    entry: Entry,
    said: bool,
    late: usize,
}

impl<T: Clone + PartialEq> Tape<T> {
    pub(crate) fn trace(&self) -> &Trace {
        &self.trace
    }

    fn gap(&mut self) -> Gap {
        let now = Instant::now();
        let last = self.last.replace(now);
        last.map_or(Gap::None, |last| {
            Gap::of(now.saturating_duration_since(last).as_millis())
        })
    }

    /// Notes the state before a call if a replay can begin with it.
    fn note_state(&mut self, core: &Core<T>) {
        let at = self.trace.next();
        let due = self
            .trace
            .starts
            .back()
            .is_none_or(|start| at >= start.at + APART);
        if due && core.at_rest() {
            let mut words = self.places.state(core);
            let old = self.old.describe();
            if !old.is_empty() {
                words.push(Word::Before(old));
            }
            self.trace.starts.push_back(Start { at, words });
        }
    }

    pub(crate) fn begin(&mut self, core: &Core<T>, word: Word) -> Call {
        self.note_state(core);
        self.open(core, word)
    }

    fn open(&mut self, core: &Core<T>, word: Word) -> Call {
        self.count_before(core, &word);
        let said = match word {
            Word::Insert(_, said) | Word::Mark(_, said, _) => !said.is_empty(),
            _ => false,
        };
        Call {
            entry: Entry {
                gap: self.gap(),
                ..word.into()
            },
            said,
            late: core.late.len(),
        }
    }

    /// Whether a look at the text view is worth an entry. The app looks with
    /// every frame, and mostly nothing comes of it.
    pub(crate) fn sees(&self, core: &Core<T>, native: Native) -> bool {
        // What follows the same look at once changes nothing either.
        let again = native == core.native && !core.pressed;
        !(core.knows(native) || (again && self.trace.ends_with(seen(native))))
    }

    /// The app shows something else.
    pub(crate) fn begin_sync(&mut self, core: &Core<T>, world: &World<T>) -> Call {
        self.note_state(core);
        let mut gap = self.gap();
        for word in self.places.change(&core.world, world) {
            let gap = std::mem::take(&mut gap);
            self.trace.push(Entry { gap, ..word.into() });
        }
        let mut call = self.open(core, Word::Sync);
        call.entry.gap = gap;
        call
    }

    pub(crate) fn end<C>(
        &mut self,
        core: &Core<T>,
        mut call: Call,
        routes: Routes,
        answer: Option<bool>,
        out: &[Effect<T, C>],
    ) {
        let entry = &mut call.entry;
        entry.answer = answer;
        if !routes.is_plain() {
            entry.routes = routes;
        }
        for effect in out {
            if let Effect::Refused(why) = effect {
                self.trace.counts.add(Counted::Refused(*why), 1);
            }
        }
        let outcome = Outcome::of(out, |effect| self.places.spot(effect));
        entry.outcome = outcome;
        let quiet = outcome.went.is_none() && outcome.refused.is_none();
        let quiet = quiet && routes.answers[0].is_none();
        let kept = core.composing() || core.leaving.is_some() || core.late.len() != call.late;
        if call.said && quiet && !kept {
            self.trace.counts.add(Counted::Dropped, 1);
        }
        match entry.word {
            Word::ImePress(_) | Word::Forwarded(_) if answer != Some(false) => {
                self.unanswered = false;
            }
            Word::Down(_) if answer == Some(false) => self.unanswered = false,
            _ => {}
        }
        self.trace.push(call.entry);
    }

    fn count_before(&mut self, core: &Core<T>, word: &Word) {
        let counts = &mut self.trace.counts;
        match word {
            // UIKit sends a Delete of its own at times, without a press.
            Word::Down(_) | Word::ImePress(_) if core.marker && core.pressed => {
                counts.add(Counted::KeyBeforeBlock, 1);
            }
            Word::Quiet(Quiet::Told | Quiet::Delivered) => {
                self.unanswered = core.marker && !core.awaited.is_empty();
            }
            Word::See(responder, _) => {
                if core.native.responder && !responder && core.place.is_text() {
                    counts.add(Counted::AskedBack, 1);
                }
            }
            Word::Insert(_, said) | Word::Mark(_, said, _) if !said.is_empty() => {
                let first = match said.pieces[0] {
                    // One letter can be typed twice.
                    Some(Piece::Same(Held::Old, count)) if count.get() < 2 => None,
                    Some(Piece::Same(held, _)) => Some(held),
                    _ => None,
                };
                if std::mem::take(&mut self.unanswered) || first == Some(Held::Old) {
                    counts.add(Counted::TextAfterTold, 1);
                }
                let marks = matches!(word, Word::Mark(..));
                let open = core.composing();
                let echo = core.settled.as_ref().is_some_and(|settled| settled.echo);
                let old = match first {
                    Some(Held::Leaving | Held::Old) => true,
                    Some(Held::Settled | Held::Front) => !echo,
                    _ => false,
                };
                if marks && !open && old {
                    counts.add(Counted::CameBack, 1);
                }
                if !open && first.is_none() && core.awaited.is_empty() && core.leaving.is_none() {
                    counts.add(Counted::Unasked, 1);
                }
            }
            _ => {}
        }
    }

    /// The structure of what UIKit says.
    pub(crate) fn hear(
        &mut self,
        core: &Core<T>,
        range: Option<&Range<usize>>,
        text: &str,
        marks: bool,
    ) -> Said {
        let said = describe(core, &self.old, range, text);
        self.old.hears(text, marks || core.composing());
        said
    }

    pub(crate) fn field(&mut self, id: FieldId) -> Id {
        self.places.field(id)
    }
    pub(crate) fn paste(&mut self, id: u64) -> Id {
        self.places.paste(id)
    }
}

/// Passes a keymap on and keeps what it says, never what it was asked.
pub(crate) struct Listener<'k, M> {
    keys: &'k mut M,
    pub(crate) routes: Routes,
}

impl<'k, M: Keymap> Listener<'k, M> {
    pub(crate) fn new(keys: &'k mut M) -> Self {
        let routes = Routes {
            armed: keys.armed(),
            ..Routes::default()
        };
        Self { keys, routes }
    }
}

impl<M: Keymap> Keymap for Listener<'_, M> {
    type Command = M::Command;
    fn route(&mut self, at: Where, stroke: &Stroke) -> Route<M::Command> {
        let route = self.keys.route(at, stroke);
        let routed = match &route {
            Route::Type => Routed::Type,
            Route::Run(_) if self.keys.repeats(stroke) => Routed::RunAgain,
            Route::Run(_) => Routed::Run,
            Route::Swallow => Routed::Swallow,
        };
        let free = self.routes.answers.iter_mut().find(|one| one.is_none());
        if let Some(free) = free {
            *free = Some((routed, self.keys.armed()));
        }
        route
    }
    fn armed(&self) -> bool {
        self.keys.armed()
    }
    fn repeats(&self, stroke: &Stroke) -> bool {
        self.keys.repeats(stroke)
    }
    fn disarm(&mut self) {
        self.keys.disarm();
    }
}

pub(crate) fn key<T: Clone + PartialEq>(core: &Core<T>, stroke: &Stroke, repeat: bool) -> Key {
    describe_key(core, stroke, repeat)
}
pub(crate) fn release<T: Clone + PartialEq>(core: &Core<T>, key: &str) -> Which {
    describe_release(core, key)
}
pub(crate) use super::held::{describe_range as span, new_text};

pub(crate) fn seen(native: Native) -> Word {
    Word::See(native.responder, Count::new(native.keys_down))
}
pub(crate) fn taken(answer: Answer) -> Option<bool> {
    Some(answer == Answer::Taken)
}

impl<T: Clone + PartialEq> Core<T> {
    /// Nothing typed is held or on its way, and nothing said about UIKit is
    /// left to remember: the core is what its world and its fields say.
    pub(crate) fn at_rest(&self) -> bool {
        let Self {
            world: _,
            place: _,
            focus: _,
            fields,
            terminal,
            prefix,
            held,
            awaited,
            leaving,
            settled,
            late,
            ending,
            // Cleared by `drains`, which comes before it is read.
            said: _,
            busy,
            left,
            given,
            word: _,
            took,
            syllable,
            retell,
            outbox,
            latch,
            marked_over,
            accent,
            dead,
            native: _,
            hidden,
            owed,
            pressed,
            typing,
            repeats,
            rest,
            muted,
            muted_up,
            marker,
        } = self;
        fields
            .iter()
            .all(|(_, document)| document.marked().is_none())
            && terminal.is_empty()
            && prefix.is_empty()
            && held.is_empty()
            && awaited.is_empty()
            && leaving.is_none()
            && settled.is_none()
            && late.is_empty()
            && ending.is_none()
            && left.is_none()
            && given.is_empty()
            && took.is_empty()
            && accent.is_none()
            && owed.is_none()
            && outbox.len() == 0
            && latch.is_empty()
            && typing.is_none()
            && rest.is_empty()
            && muted.is_none()
            && muted_up.is_none()
            && ![
                *busy,
                *syllable,
                *retell,
                *marked_over,
                *dead,
                *hidden,
                *pressed,
                *repeats,
                *marker,
            ]
            .contains(&true)
    }

    /// `observe` would change nothing and ask for nothing. It can say no
    /// where that is so all the same.
    pub(crate) fn knows(&self, native: Native) -> bool {
        let steady = native == self.native && !self.pressed;
        let ended = native.responder
            || (self.settled.is_none()
                && self.prefix.is_empty()
                && !self.syllable
                && !self.dead
                && !self.has_open_word());
        let typed =
            self.has_own_key() || (self.typing.is_none() && !self.repeats && self.muted.is_none());
        let lifted = native.keys_down > 0 || (self.held.is_empty() && self.outbox.len() == 0);
        let asked = self.marker
            || (self.awaited.is_empty()
                && self.leaving.is_none()
                && self.late.is_empty()
                && self.ending.is_none()
                && self.left.is_none()
                && !self.retell
                && !self.marked_over
                && self.given.is_empty()
                && self.muted_up.is_none()
                && self.settled.is_none());
        steady && ended && typed && lifted && asked
    }
}
