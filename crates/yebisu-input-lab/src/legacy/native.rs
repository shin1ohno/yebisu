//! The two fields UIKit draws itself: the sidebar's search panel
//! (shell/search.rs) and the rename field (shell/rename.rs). While one is up
//! the SDK's modal gate keeps every press and every text callback from GPUI
//! (herdr-uikit window/native_modal), from the moment the app asks for it
//! until the app's text view has first responder back.
use std::ops::Range;

use yebisu_input::{Mods, Stroke};

use super::{Legacy, World, retirement::Task, text::Input};
use crate::{
    app::{Link, Surface},
    machine::Out,
};

/// search.rs and rename.rs `Phase`. Rename's `Measuring` lasts two or three
/// frames and is over when the step is (README.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Phase {
    /// UIKit brings the field up; the gate is shut.
    Presenting,
    Open,
    /// It went away and the text view is not first responder yet.
    Restoring,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Native {
    pub surface: Surface,
    pub phase: Phase,
    pub text: Input,
    /// The fence's revision when it opened.
    pub revision_at_open: u16,
    /// The person changed the text. The rename field opens with the old name
    /// selected; the lab shows only what was typed.
    edited: bool,
    /// Rename: the app closed it or its commit could not be sent, so typing
    /// waits for a tap (#270).
    held: Option<&'static str>,
}

impl Native {
    pub fn open(&self) -> bool {
        self.phase == Phase::Open
    }
    pub fn closing(&self) -> bool {
        self.phase == Phase::Restoring
    }
    pub fn insert(&mut self, range: Option<Range<usize>>, text: &str) {
        if self.open() {
            self.edited = true;
            self.text.replace(range, text, false, None);
        }
    }
    pub fn mark(&mut self, range: Option<Range<usize>>, text: &str) {
        if self.open() {
            self.edited = true;
            self.text.replace(range, text, true, None);
        }
    }
}

impl Legacy {
    /// `open_sidebar_search` (search.rs:292-383), or `begin_rename` and
    /// `present_rename` (rename.rs:494-623).
    pub(super) fn open_native(&mut self, surface: Surface, w: &mut World<'_>) {
        if self.input_modal() || self.find.is_some() || self.native_field_open() {
            w.status("another field is open");
            return;
        }
        // rename.rs:433-479 `rename_unavailable`: only on a live connection.
        if surface == Surface::Rename && w.app.link == Link::Down {
            w.status("rename: not connected");
            return;
        }
        self.retire_palette();
        self.consumed.clear();
        self.input_mut().detach();
        self.native = Some(Native {
            surface,
            phase: Phase::Presenting,
            text: Input::default(),
            revision_at_open: self.input().retirement_revision(),
            edited: false,
            held: None,
        });
        self.handoff.sync(None);
        self.handoff.cancel();
        // The gate shuts first, so what the resigning text view commits is
        // dropped (herdr-uikit window/native_modal.rs:278-290).
        w.out.push(Out::EndComposition);
        self.tasks.push_back(Task::FieldOpened);
        w.out.push(Out::AskQuiet);
    }

    /// The field goes. `commit`: Return.
    pub(super) fn close_native(&mut self, commit: bool, w: &mut World<'_>) {
        // rename.rs:643-684: a name that cannot be sent holds the terminal.
        let refused = (w.app.link == Link::Down).then_some("Not connected");
        let Some(native) = &mut self.native else {
            return;
        };
        if commit && native.surface == Surface::Rename && refused.is_some() {
            native.held = refused;
        }
        if native.text.marked.is_some() {
            w.out.push(Out::EndComposition);
        }
        native.phase = Phase::Restoring;
        native.text = Input::default();
        self.tasks.push_back(Task::InputRestored);
        w.out.push(Out::AskQuiet);
    }

    /// `InputRestored` (search.rs:437-450, rename.rs:694-713).
    pub(super) fn input_restored(&mut self, w: &mut World<'_>) {
        let Some(native) = self.native.take() else {
            return;
        };
        // `Restored::Text`: the app's text view took first responder, which
        // it does while the last draw's gate takes text.
        if self.gate_takes_text(w.app) {
            self.input_mut()
                .acknowledge_retirement(native.revision_at_open);
        }
        if let Some(reason) = native.held {
            self.input_mut().hold_until_tap(reason);
        }
        self.refresh_terminal_input(w.app);
    }

    /// A press while the field is up. GPUI never hears of it; UIKit's field
    /// gets it once it is first responder. `true` here means that the app's
    /// text view does not type it.
    pub(super) fn native_key(&mut self, stroke: &Stroke, repeat: bool, w: &mut World<'_>) -> bool {
        let Some(native) = &mut self.native else {
            return false;
        };
        if !native.open() {
            return true;
        }
        if !stroke.mods.without(Mods::SHIFT).is_empty() {
            return true;
        }
        let surface = native.surface;
        match stroke.key.as_str() {
            "enter" | "escape" if !repeat => {
                // herdr-uikit native_inline_field/policy.rs:23-37: an
                // unchanged name closes and sends nothing, an empty one is
                // refused with a hint.
                let enter = stroke.key == "enter";
                let commit = enter && native.edited;
                if commit && surface == Surface::Rename && native.text.text.trim().is_empty() {
                    return true;
                }
                self.close_native(commit, w);
                w.out.push(Out::Gone(surface));
                true
            }
            "backspace" => {
                native.edited = true;
                let range = native.text.before_caret();
                native.text.replace(Some(range), "", false, None);
                true
            }
            // Letters go on to the field through `insert`.
            _ => stroke.text.is_none(),
        }
    }
}
