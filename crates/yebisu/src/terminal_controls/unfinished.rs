//! What a person still holds as the scene leaves the front (the app switcher,
//! Control Center, a call): a finger on the terminal or on an arrow key, a
//! pointer's button, a key. iPadOS may never deliver the end of it, and the
//! Background grace keeps the link and the frame, so without this a range
//! stays drawn behind the text (issue 2155) and a key repeats into the
//! terminal for good (issue 2156). It ends as the scene leaves; what the
//! person does after the return starts anew.
use crate::{app::Smoke, terminal_view::TerminalView};
use gpui::Context;
use std::time::Instant;

/// The key pressed last in the terminal, until its release. herdr-uikit
/// repeats a held key on its own until it hears of the release.
#[derive(Debug, Default)]
pub(crate) struct HeldKey {
    key: Option<String>,
    /// The scene left with the key down: its repeats are nobody's.
    left: bool,
}

impl HeldKey {
    /// A key-down of `key`; false for a repeat that must go nowhere.
    pub(crate) fn down(&mut self, key: &str, is_held: bool) -> bool {
        if is_held {
            return !self.left || self.key.as_deref() != Some(key);
        }
        *self = Self {
            key: Some(key.to_owned()),
            left: false,
        };
        true
    }

    pub(crate) fn up(&mut self, key: &str) {
        if self.key.as_deref() == Some(key) {
            *self = Self::default();
        }
    }

    fn leave(&mut self) {
        self.left = self.key.is_some();
    }
}

impl Smoke {
    /// Ends every touch, drag and key press that is still under way.
    pub(crate) fn end_unfinished_presses(&mut self, cx: &mut Context<Self>) {
        self.abort_touch_selection(cx);
        self.hold_selection_cancelled(cx);
        if self.handoff.selection.as_ref().is_some_and(|s| s.dragging) {
            self.handoff.selection = None;
            self.handoff.tap_to_type = false;
            cx.notify();
        }
        self.end_unfinished_mod_selections();
        self.release_arrow_key(cx);
        self.actions.held_key.leave();
        // Or the first Return after the way back would count as the line
        // break of a Control-J that is still down.
        self.terminal.input.ime_press_ended("j");
    }

    /// Whether the app was away after `began`: a press from then is over
    /// although nobody saw its end (the narrow window's arrows,
    /// `shell/key_band/hold.rs`).
    pub(crate) fn left_since(&self, began: Instant) -> bool {
        self.actions.away_at.is_some_and(|away| away > began)
    }
}

impl TerminalView {
    /// The person looks at this view again: the app is in front again, or its
    /// host is. Another screen may have sized the drawn tab meanwhile
    /// (`core/keep.rs`). A full queue is no loss: the next key tells the
    /// worker too.
    pub(crate) fn session_returned(&self) {
        if let Some(core) = &self.core {
            core.send(crate::core::Command::Returned).ok();
        }
    }
}
