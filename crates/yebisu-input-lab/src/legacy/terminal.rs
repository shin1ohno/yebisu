//! `TerminalInput` of 2c5fd08 (terminal_input.rs) with the FIFO of link.rs and
//! the held keys of upstream/terminal.rs. The rules are the original ones;
//! the changes are in types: a destination is the lab's `Term` with the input
//! epoch, a wire event is the lab's `Item`, and `sync` is given what it read
//! from `Live`.
use std::{collections::VecDeque, ops::Range};

use yebisu_input::{Item, Mods, Phase, Stroke};

use super::text::Input;
use crate::app::Term;

/// terminal_input.rs:13-18. Generation, boot and target are the `Term`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Destination {
    pub term: Term,
    pub epoch: u16,
}

/// terminal_input.rs:120-124.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct GeneratedInput {
    pub destination: Destination,
    pub event: Item,
}

/// link.rs:211-248: a FIFO of 64 tied to a boot and target, never replayed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HeldInput {
    target: Term,
    fifo: VecDeque<Item>,
}

/// upstream/terminal.rs:193-244: presses sent while the program asked for
/// releases, by key name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct HeldKeys(Vec<(String, Item)>);

impl HeldKeys {
    const LIMIT: usize = 16;

    fn press(&mut self, key: &str, input: Item, report_all: bool) -> Item {
        self.forget(key);
        if !report_all {
            return input;
        }
        let Item::Key(stroke, _) = &input else {
            return input;
        };
        let release = Item::Key(stroke.clone(), Phase::Release);
        if self.0.len() == Self::LIMIT {
            self.0.remove(0);
        }
        self.0.push((key.to_owned(), release));
        input
    }
    fn forget(&mut self, key: &str) {
        self.0.retain(|(held, _)| held != key);
    }
    fn release(&mut self, key: &str) -> Option<Item> {
        let index = self.0.iter().position(|(held, _)| held == key)?;
        Some(self.0.remove(index).1)
    }
}

/// upstream/terminal.rs:152-191 and 246-287 for the keys of the lab, with
/// Option as a way to type symbols (the default).
pub(super) fn key_input(stroke: &Stroke, repeat: bool) -> Option<Item> {
    if stroke.mods.has(Mods::COMMAND) {
        return None;
    }
    let function = stroke.key.strip_prefix('f');
    let named = matches!(
        stroke.key.as_str(),
        "enter" | "backspace" | "escape" | "tab" | "up" | "down" | "left" | "right" | "delete"
    ) || function
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number));
    let control = stroke.mods.has(Mods::CONTROL)
        && (stroke.key == "space" || stroke.key.chars().count() == 1);
    (named || control).then(|| {
        Item::Key(
            stroke.clone(),
            if repeat { Phase::Repeat } else { Phase::Press },
        )
    })
}

/// terminal_input.rs:109-117.
fn ends_composition(stroke: &Stroke) -> bool {
    stroke.mods.only(Mods::CONTROL) && matches!(stroke.key.as_str(), "c" | "d")
}

/// A committed scalar under the key band's latch: `apply_latch`
/// (shell/key_band/mod.rs:318-361).
pub(super) fn latched_input(
    input: GeneratedInput,
    report_all: bool,
) -> [Option<GeneratedInput>; 2] {
    let Item::Text(text) = &input.event else {
        return [Some(input), None];
    };
    let mut chars = text.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return [Some(input), None];
    };
    let key = if ch == ' ' { "space" } else { text.as_str() };
    let stroke = Stroke {
        text: Some(text.clone()),
        ..Stroke::new(key, Mods::CONTROL)
    };
    let mut held = HeldKeys::default();
    let press = held.press(key, Item::Key(stroke, Phase::Press), report_all);
    let release = held.release(key).map(|event| GeneratedInput {
        destination: input.destination,
        event,
    });
    [
        Some(GeneratedInput {
            event: press,
            ..input
        }),
        release,
    ]
}

/// terminal_input.rs:133-157. Left out: `options` (all off by default) and
/// what only diagnostics read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct TerminalInput {
    pub composition: Input,
    pub destination: Option<Destination>,
    held: HeldKeys,
    pending: Option<HeldInput>,
    cancelled: bool,
    /// The fence holds no discarded composition, so a fresh key press may
    /// release it; a discard fence never sets this.
    key_resumes: bool,
    retirement_revision: u16,
    pub ready: bool,
    pub report_all: bool,
    /// The window is too small for one pane: nothing is queued or sent.
    size_hold: bool,
    tap_hold: Option<&'static str>,
}

impl TerminalInput {
    /// terminal_input.rs:160-181.
    pub fn sync(&mut self, next: Option<Destination>, sized: bool, report_all: bool) {
        self.report_all = report_all;
        if self.destination != next {
            self.discard();
            self.held = HeldKeys::default();
            self.pending = None;
            self.destination = next;
        }
        self.ready = self.destination.is_some() && sized;
    }
    /// terminal_input.rs:182-184.
    pub fn accepts(&self, focused: bool) -> bool {
        focused && self.destination.is_some()
    }
    /// terminal_input.rs:185-202.
    pub fn detach(&mut self) {
        self.discard();
        let revision = self.retirement_revision.saturating_add(1);
        *self = Self {
            cancelled: self.cancelled,
            key_resumes: self.key_resumes,
            retirement_revision: revision,
            size_hold: self.size_hold,
            tap_hold: self.tap_hold,
            ..Self::default()
        };
    }
    /// terminal_input.rs:203-216.
    pub fn hold_for_size(&mut self, hold: bool) {
        if hold && !self.size_hold {
            self.pending = None;
            self.held = HeldKeys::default();
        }
        self.size_hold = hold;
    }
    /// terminal_input.rs:217-226.
    pub fn hold_until_tap(&mut self, reason: &'static str) {
        self.discard();
        self.pending = None;
        self.held = HeldKeys::default();
        self.tap_hold = Some(reason);
    }
    pub fn held_until_tap(&self) -> Option<&'static str> {
        self.tap_hold
    }
    /// terminal_input.rs:230-235.
    pub fn retain_discard(&mut self, cancelled: bool) {
        if cancelled && !self.cancelled {
            self.record_discard();
        }
    }
    /// terminal_input.rs:236-245.
    pub fn fence(&mut self) {
        if !self.cancelled {
            self.record_discard();
            self.key_resumes = true;
        }
    }
    /// terminal_input.rs:246-252.
    fn reject_mark(&mut self, text: &str) {
        self.discard();
        if !text.is_empty() {
            self.record_discard();
        }
    }
    /// terminal_input.rs:253-258.
    pub fn discard(&mut self) {
        if !self.composition.text.is_empty() {
            self.record_discard();
        }
        self.composition = Input::default();
    }
    pub fn retirement_revision(&self) -> u16 {
        self.retirement_revision
    }
    pub fn requires_gesture(&self) -> bool {
        self.cancelled
    }
    pub fn key_resumes(&self) -> bool {
        self.key_resumes
    }
    /// terminal_input.rs:322-326.
    fn record_discard(&mut self) {
        self.cancelled = true;
        self.key_resumes = false;
        self.retirement_revision = self.retirement_revision.saturating_add(1);
    }
    /// terminal_input.rs:327-343; also `release_after_native_search` (:347).
    pub fn acknowledge_retirement(&mut self, revision: u16) -> bool {
        if revision != self.retirement_revision {
            return false;
        }
        if self.cancelled {
            self.composition = Input::default();
            self.cancelled = false;
            self.key_resumes = false;
        }
        true
    }
    /// terminal_input.rs:350-358.
    pub fn fresh_gesture(&mut self) {
        self.cancelled = false;
        self.key_resumes = false;
        self.tap_hold = None;
    }
    /// terminal_input.rs:359-366.
    pub fn mark(&mut self, text: &str, selected: Option<Range<usize>>) {
        if self.destination.is_none() || self.cancelled || self.tap_hold.is_some() {
            self.reject_mark(text);
            return;
        }
        self.composition = Input::default();
        self.composition.replace(None, text, true, selected);
    }
    /// The mark that finds the terminal unfocused (input.rs:253-259).
    pub fn refuse_mark(&mut self, text: &str) {
        self.reject_mark(text);
    }
    /// terminal_input.rs:367-386.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> Option<GeneratedInput> {
        if let (Some(range), Some(marked)) = (&range, &self.composition.marked)
            && range.start <= range.end
            && marked.start <= range.start
            && range.end <= marked.end
            && range != marked
        {
            // UIKit selection deletion/replacement edits uncommitted text.
            self.composition
                .replace(Some(range.clone()), text, false, None);
            let end = self.composition.text.encode_utf16().count();
            self.composition.marked = (end > 0).then_some(0..end);
            return None;
        }
        self.commit(text)
    }
    /// terminal_input.rs:387-397.
    pub fn commit(&mut self, text: &str) -> Option<GeneratedInput> {
        self.composition = Input::default();
        if self.cancelled
            || self.tap_hold.is_some()
            || self.destination.is_none()
            || text.is_empty()
        {
            return None;
        }
        self.generated(Item::Text(text.into()))
    }
    /// terminal_input.rs:398-426.
    pub fn key_down(&mut self, stroke: &Stroke, repeat: bool) -> Option<GeneratedInput> {
        self.held.forget(&stroke.key);
        // A key press cannot acknowledge native composition cancellation; it
        // only ends a fence that holds none (`fence`).
        if self.key_resumes && !repeat {
            self.cancelled = false;
            self.key_resumes = false;
        }
        self.destination.as_ref()?;
        if self.tap_hold.is_some() {
            return None;
        }
        if !self.composition.text.is_empty() {
            if !ends_composition(stroke) {
                return None;
            }
            self.discard();
        }
        let event = key_input(stroke, repeat)?;
        let event = self.held.press(&stroke.key, event, self.report_all);
        self.generated(event)
    }
    /// terminal_input.rs:427-432.
    fn generated(&self, event: Item) -> Option<GeneratedInput> {
        Some(GeneratedInput {
            destination: self.destination?,
            event,
        })
    }
    /// terminal_input.rs:433-439.
    pub fn key_up(&mut self, key: &str) -> Option<GeneratedInput> {
        let event = self.held.release(key)?;
        if !self.report_all {
            return None;
        }
        self.generated(event)
    }
    /// terminal_input.rs:440-453.
    pub fn queue(&mut self, input: GeneratedInput) -> bool {
        const LIMIT: usize = 64;
        if self.size_hold {
            return false;
        }
        let Some(target) = &self.destination else {
            return false;
        };
        if target != &input.destination {
            return false;
        }
        let target = target.term;
        let pending = self.pending.get_or_insert_with(|| HeldInput {
            target,
            fifo: VecDeque::new(),
        });
        if pending.fifo.len() >= LIMIT {
            return false;
        }
        pending.fifo.push_back(input.event);
        true
    }
    /// terminal_input.rs:454-460.
    pub fn next(&mut self) -> Option<Item> {
        if !self.ready || self.size_hold {
            return None;
        }
        let target = self.destination.as_ref()?.term;
        let pending = self.pending.as_mut()?;
        if pending.target != target {
            pending.fifo.clear();
            return None;
        }
        pending.fifo.pop_front()
    }

    /// terminal_input.rs:461-470: ready, and nothing waits.
    pub fn flushed(&self) -> bool {
        let mut pending = self.pending.iter();
        self.ready && pending.all(|pending| pending.fifo.is_empty())
    }

    /// The text it keeps for the terminal.
    pub fn holds(&self, all: &mut String) {
        all.push_str(&self.composition.text);
        for item in self.pending.iter().flat_map(|pending| &pending.fifo) {
            hold(item, all);
        }
    }

    /// Epochs and revisions are only ever compared with the current ones, so
    /// a run stays finite when the current ones become 1 and all others 0.
    pub fn settle(&mut self, epoch: u16) {
        if let Some(destination) = &mut self.destination {
            destination.settle(epoch);
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|held| held.fifo.is_empty())
        {
            self.pending = None;
        }
        self.retirement_revision = 1;
    }
}

impl Destination {
    pub fn settle(&mut self, epoch: u16) {
        self.epoch = u16::from(self.epoch == epoch);
    }
}

pub(super) fn hold(item: &Item, all: &mut String) {
    match item {
        Item::Text(text) => all.push_str(text),
        Item::Key(stroke, _) => all.push_str(stroke.text.as_deref().unwrap_or_default()),
        Item::Paste(_) => {}
    }
}
