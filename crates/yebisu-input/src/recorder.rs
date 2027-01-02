//! The core with a trace of what the app calls.
//!
//! It is a type around `Core` and not a call beside each call of the app:
//! the app can read the core through it and change it only here. A method of
//! the core that is missing here is one the app cannot call, so none can be
//! forgotten at the place where it is called.
use std::{fmt, ops::Deref, ops::Range};

use crate::{
    core::{Core, Native},
    effect::{Answer, Effect, Keymap},
    key::{Mods, Stroke},
    trace::{
        Counts, Trace,
        tape::{self, Keep, Listener, Tape},
        word::{Count, Routes, Word},
    },
    world::{FieldId, World},
};

type Out<T, C> = Vec<Effect<T, C>>;

/// `Core` with the same methods. `K` is what it records with: a `Tape`, or
/// `Off`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Recorder<T, K = Tape<T>> {
    core: Core<T>,
    keep: K,
}

impl<T, K: Keep<T>> Default for Recorder<T, K> {
    fn default() -> Self {
        Self {
            core: Core::default(),
            keep: K::default(),
        }
    }
}

impl<T, K> Deref for Recorder<T, K> {
    type Target = Core<T>;
    fn deref(&self) -> &Core<T> {
        &self.core
    }
}

/// The core holds what was typed, so it is left out.
impl<T, K: fmt::Debug> fmt::Debug for Recorder<T, K> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_tuple("Recorder").field(&self.keep).finish()
    }
}

impl<T: Clone + PartialEq> Recorder<T> {
    /// What to copy from a device: `trace().record()` is its text.
    pub fn trace(&self) -> &Trace {
        self.keep.trace()
    }
    pub fn counts(&self) -> &Counts {
        self.trace().counts()
    }
}

impl<T: Clone + PartialEq, K: Keep<T>> Recorder<T, K> {
    /// Does `call` and records it as `word`.
    fn call<C>(
        &mut self,
        word: impl FnOnce(&Core<T>, &mut Tape<T>) -> Word,
        call: impl FnOnce(&mut Core<T>) -> (Option<bool>, Out<T, C>),
    ) -> Out<T, C> {
        let begun = self.keep.tape().map(|tape| {
            let word = word(&self.core, tape);
            tape.begin(&self.core, word)
        });
        let (answer, out) = call(&mut self.core);
        if let (Some(begun), Some(tape)) = (begun, self.keep.tape()) {
            tape.end(&self.core, begun, Routes::default(), answer, &out);
        }
        out
    }

    /// The same for a call that can ask the app's shortcuts.
    fn keyed<M: Keymap>(
        &mut self,
        keys: &mut M,
        word: impl FnOnce(&Core<T>, &mut Tape<T>) -> Word,
        call: impl FnOnce(&mut Core<T>, &mut Listener<M>) -> (Option<bool>, Out<T, M::Command>),
    ) -> Out<T, M::Command> {
        let begun = self.keep.tape().map(|tape| {
            let word = word(&self.core, tape);
            tape.begin(&self.core, word)
        });
        let mut keys = Listener::new(keys);
        let (answer, out) = call(&mut self.core, &mut keys);
        if let (Some(begun), Some(tape)) = (begun, self.keep.tape()) {
            tape.end(&self.core, begun, keys.routes, answer, &out);
        }
        out
    }

    pub fn sync<M: Keymap>(&mut self, world: World<T>, keys: &mut M) -> Out<T, M::Command> {
        if world == *self.core.world() && !self.core.is_due() {
            // One with every frame would fill the trace.
            return Vec::new();
        }
        let begun = self
            .keep
            .tape()
            .map(|tape| tape.begin_sync(&self.core, &world));
        let mut keys = Listener::new(keys);
        let out = self.core.sync(world, &mut keys);
        if let (Some(begun), Some(tape)) = (begun, self.keep.tape()) {
            tape.end(&self.core, begun, keys.routes, None, &out);
        }
        out
    }

    pub fn observe<C>(&mut self, native: Native) -> Out<T, C> {
        let worth = self
            .keep
            .tape()
            .is_some_and(|tape| tape.sees(&self.core, native));
        if !worth {
            return self.core.observe(native);
        }
        self.call(
            |_, _| tape::seen(native),
            |core| (None, core.observe(native)),
        )
    }
    /// Recorded only if a dead key waits: nothing is said of the sources.
    pub fn source_changes<C>(&mut self) -> Out<T, C> {
        if self.core.accent.is_none() {
            return self.core.source_changes();
        }
        self.call(|_, _| Word::Source, |core| (None, core.source_changes()))
    }
    pub fn inactive<C>(&mut self) -> Out<T, C> {
        self.call(|_, _| Word::Inactive, |core| (None, core.inactive()))
    }

    pub fn key_down<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        repeat: bool,
        keys: &mut M,
    ) -> (Answer, Out<T, M::Command>) {
        let mut answer = Answer::Pass;
        let out = self.keyed(
            keys,
            |core, _| {
                let key = tape::key(core, stroke, repeat);
                if repeat {
                    Word::Again(key)
                } else {
                    Word::Down(key)
                }
            },
            |core, keys| {
                let (given, out) = core.key_down(stroke, repeat, keys);
                answer = given;
                (tape::taken(given), out)
            },
        );
        (answer, out)
    }
    pub fn key_up<C>(&mut self, key: &str) -> Out<T, C> {
        self.call(
            |core, _| Word::Release(tape::release(core, key)),
            |core| (None, core.key_up(key)),
        )
    }
    pub fn tap<M: Keymap>(&mut self, stroke: &Stroke, keys: &mut M) -> Out<T, M::Command> {
        self.keyed(
            keys,
            |core, _| Word::Tap(tape::key(core, stroke, false)),
            |core, keys| (None, core.tap(stroke, keys)),
        )
    }
    pub fn toggle_latch<C>(&mut self, mods: Mods) -> (Mods, Out<T, C>) {
        let out = self.call(
            |_, _| Word::Latch(mods),
            |core| (None, core.toggle_latch(mods).1),
        );
        (self.core.latch(), out)
    }
    pub fn keep_syllables(&mut self, word: usize) {
        self.call::<()>(
            |_, _| Word::Keeps(Count::new(word)),
            |core| {
                core.keep_syllables(word);
                (None, Vec::new())
            },
        );
    }
    pub fn clear_latch(&mut self) {
        self.call::<()>(
            |_, _| Word::ClearLatch,
            |core| {
                core.clear_latch();
                (None, Vec::new())
            },
        );
    }
    pub fn ime_press<M: Keymap>(&mut self, alt: bool, keys: &mut M) -> (bool, Out<T, M::Command>) {
        let mut first = false;
        let out = self.keyed(
            keys,
            |_, _| Word::ImePress(alt),
            |core, keys| {
                let (given, out) = core.ime_press(alt, keys);
                first = given;
                (Some(given), out)
            },
        );
        (first, out)
    }

    pub fn insert<M: Keymap>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        keys: &mut M,
    ) -> Out<T, M::Command> {
        self.keyed(
            keys,
            |core, tape| {
                Word::Insert(
                    tape::span(core, range.as_ref()),
                    tape.hear(core, range.as_ref(), text, false),
                )
            },
            |core, keys| (None, core.insert(range.clone(), text, keys)),
        )
    }
    pub fn mark<M: Keymap>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        keys: &mut M,
    ) -> Out<T, M::Command> {
        self.keyed(
            keys,
            |core, tape| {
                Word::Mark(
                    tape::span(core, range.as_ref()),
                    tape.hear(core, range.as_ref(), text, true),
                    selected.as_ref().map(|selected| {
                        let len = selected.end.saturating_sub(selected.start);
                        (Count::new(selected.start), Count::new(len))
                    }),
                )
            },
            |core, keys| {
                let out = core.mark(range.clone(), text, selected.clone(), keys);
                (None, out)
            },
        )
    }
    pub fn unmark<M: Keymap>(&mut self, keys: &mut M) -> Out<T, M::Command> {
        self.keyed(
            keys,
            |_, _| Word::Unmark,
            |core, keys| (None, core.unmark(keys)),
        )
    }
    pub fn select(&mut self, range: Range<usize>) {
        self.call::<()>(
            |core, _| Word::Select(tape::span(core, Some(&range))),
            |core| {
                core.select(range.clone());
                (None, Vec::new())
            },
        );
    }
    pub fn select_in<C>(&mut self, id: FieldId, range: Range<usize>) -> Out<T, C> {
        self.call(
            |_, tape| {
                let len = Count::new(range.end.saturating_sub(range.start));
                Word::SelectIn(tape.field(id), Count::new(range.start), len)
            },
            |core| (None, core.select_in(id, range.clone())),
        )
    }

    pub fn drains(&mut self) -> bool {
        let mut drains = false;
        self.call::<()>(
            |_, _| Word::Drains,
            |core| {
                drains = core.drains();
                (Some(drains), Vec::new())
            },
        );
        drains
    }
    pub fn quiet<M: Keymap>(&mut self, keys: &mut M) -> Out<T, M::Command> {
        self.keyed(
            keys,
            |_, _| Word::Quiet,
            |core, keys| (None, core.quiet(keys)),
        )
    }
    pub fn tells(&mut self) -> bool {
        let mut tells = false;
        self.call::<()>(
            |_, _| Word::Tells,
            |core| {
                tells = core.tells();
                (Some(tells), Vec::new())
            },
        );
        tells
    }

    pub fn focus<M: Keymap>(&mut self, field: FieldId, keys: &mut M) -> Out<T, M::Command> {
        self.keyed(
            keys,
            |_, tape| Word::Focus(tape.field(field)),
            |core, keys| (None, core.focus(field, keys)),
        )
    }
    pub fn set_text(&mut self, id: FieldId, text: &str) {
        self.call::<()>(
            |_, tape| Word::Fill(tape.field(id), tape::new_text(text)),
            |core| {
                core.set_text(id, text);
                (None, Vec::new())
            },
        );
    }

    pub fn paste<C>(&mut self, id: u64, ready: bool) -> (bool, Out<T, C>) {
        let mut taken = false;
        let out = self.call(
            |_, tape| Word::Paste(tape.paste(id), ready),
            |core| {
                let (given, out) = core.paste(id, ready);
                taken = given;
                (Some(given), out)
            },
        );
        (taken, out)
    }
    pub fn paste_ready<C>(&mut self, id: u64) -> Out<T, C> {
        self.call(
            |_, tape| Word::PasteReady(tape.paste(id)),
            |core| (None, core.paste_ready(id)),
        )
    }
    pub fn paste_failed<C>(&mut self, id: u64) -> Out<T, C> {
        self.call(
            |_, tape| Word::PasteFailed(tape.paste(id)),
            |core| (None, core.paste_failed(id)),
        )
    }
    pub fn paste_text<C>(&mut self, id: FieldId, text: &str) -> Out<T, C> {
        self.call(
            |_, tape| Word::PasteText(tape.field(id), tape::new_text(text)),
            |core| (None, core.paste_text(id, text)),
        )
    }
}
