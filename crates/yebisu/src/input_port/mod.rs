//! The one way from the keyboard to what the person types into. The rules
//! are in docs/input-core.md; `yebisu_input::Core` decides, and this module
//! is what the contract calls the app's side:
//!
//! - `world`: what is open, told to the core;
//! - `root`: one focus handle, one set of key listeners and one text input
//!   handler, at the root of the window; `keys` and `handler` behind them;
//! - `keymap`: the app's shortcuts; `effects`: what the core asks for;
//! - `paste`: the terminal's clipboard; `field`: every text field, drawn;
//!   `field_menu`: UIKit's edit menu over one.
mod drain;
mod effects;
pub(crate) mod field;
mod field_menu;
mod field_paint;
mod handler;
mod keyboard;
pub(crate) mod keymap;
mod keys;
pub(crate) mod native;
mod notice;
pub(crate) mod paste;
pub(crate) mod report;
pub(crate) mod root;
mod source;
pub(crate) mod wire;
pub(crate) mod world;

pub(crate) use field::InputField;
pub(crate) use world::Surface;

use crate::{app::Smoke, input_target::Target};
use gpui::{AnyWindowHandle, Context, FocusHandle, Window};
use std::{collections::BTreeMap, ops::Range};
use yebisu_input::{FieldId, Native, Place, Recorder};

pub(crate) struct InputPort {
    /// The core, with a record of the calls that has nothing of what was typed.
    pub(crate) core: Recorder<Target>,
    /// The window's one focus for typing, on its root element.
    pub(crate) focus: FocusHandle,
    pub(crate) pastes: paste::Pastes,
    pub(crate) releases: effects::Releases,
    /// Each field as last drawn, for the candidate window and for taps.
    painted: BTreeMap<FieldId, field_paint::FieldPaint>,
    /// Where the press in a field began, for a drag that selects.
    drag_from: usize,
    /// Counts key events and texts, to see whether one came since.
    events: u64,
    /// What the core asked for while no window was at hand, and the window.
    later: effects::Effects,
    window: Option<AnyWindowHandle>,
    keyboard: keyboard::Keyboard,
    /// What the core heard last of UIKit's text view.
    seen: Option<Native>,
    /// What typed when the app looked last.
    source: source::Source,
    #[cfg(any(target_os = "ios", test))]
    keys_down: native::KeysDown,
    /// Draws begun; Simulator QA tells a painted frame by it.
    pub(crate) frames: u64,
    pub(crate) refused: report::Refused,
    /// A host test that answers `Effect::AskQuiet` itself, and wants to see
    /// every effect.
    #[cfg(test)]
    pub(crate) log: Option<effects::Effects>,
    /// Host tests stand in for UIKit's text view.
    #[cfg(test)]
    pub(crate) view: Option<native::View>,
    /// And for the system that knows the input source.
    #[cfg(test)]
    pub(crate) language: usize,
    /// GPUI draws a host test's window at the end of every update, where an
    /// iPad draws 8 or 16 ms later. With this the core hears nothing from it.
    #[cfg(test)]
    pub(crate) no_frame: bool,
    /// The command of UIKit's menu that a host test's next presses are.
    #[cfg(test)]
    pub(crate) command: Option<crate::edit_menu::EditAction>,
}

impl InputPort {
    pub(crate) fn new(cx: &mut Context<Smoke>) -> Self {
        Self {
            core: Recorder::default(),
            focus: cx.focus_handle(),
            pastes: paste::Pastes::default(),
            releases: effects::Releases::default(),
            painted: BTreeMap::new(),
            drag_from: 0,
            events: 0,
            later: effects::Effects::new(),
            window: None,
            keyboard: keyboard::Keyboard::default(),
            seen: None,
            source: source::Source::default(),
            #[cfg(any(target_os = "ios", test))]
            keys_down: native::KeysDown::default(),
            frames: 0,
            refused: report::Refused::default(),
            #[cfg(test)]
            log: None,
            #[cfg(test)]
            view: None,
            #[cfg(test)]
            language: 0,
            #[cfg(test)]
            no_frame: false,
            #[cfg(test)]
            command: None,
        }
    }
}

impl Smoke {
    /// Tells the core what is open now.
    pub(crate) fn sync_input(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(window) = window.as_deref_mut() {
            self.input_port.window = Some(window.window_handle());
            // In order: what waited comes before what is new.
            self.carry_out(effects::Effects::new(), Some(window), cx);
        }
        // A host switch must not encode keys with the new view's defaults.
        self.sync_input_settings();
        let took = self.takes_text();
        let world = self.input_world();
        let core = &self.input_port.core;
        let opened: Vec<FieldId> = world
            .layers
            .iter()
            .flat_map(|layer| &layer.fields)
            .map(|field| field.id)
            .filter(|id| core.field(*id).is_none())
            .collect();
        let mut effects = self.with_core(|core, keys| core.sync(world, keys));
        for view in self.board.terminals_mut(&mut self.terminal) {
            view.switch.forget_answers();
        }
        for id in opened {
            let text = self.field_opens_with(id).to_owned();
            if !text.is_empty() {
                self.input_port.core.set_text(id, &text);
                if Self::field_opens_selected(id) && self.field_has_cursor(id) {
                    effects.extend(self.input_port.core.select_in(id, 0..usize::MAX));
                }
            }
        }
        if self.takes_text() != took {
            // UIKit asks with the next frame, and there may be no other
            // reason for one (F21, cf3a6d9).
            cx.notify();
        }
        self.carry_out(effects, window, cx);
    }

    /// Before every key and every text callback: the core gets the state of
    /// UIKit's text view and of the app. herdr-uikit asks about a press
    /// before it offers it (`input_ime_press`), and the core tells a press
    /// from a key UIKit made by the count it hears first: the same state is
    /// not told twice before the key is handled (`press_over`).
    fn before_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The place first: the press is judged by the text that is there.
        self.sync_input(Some(window), cx);
        self.hear_source(window, cx);
        let native = self.native_state(window);
        self.asked_by_uikit(window);
        if native != self.input_port.seen {
            self.observe_native(native, window, cx);
        }
    }

    /// The key that just went down is dealt with.
    fn press_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.observe_native(self.input_port.seen, window, cx);
    }

    fn observe_native(
        &mut self,
        native: Option<Native>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input_port.seen = native;
        if let Some(native) = native {
            let effects = self.input_port.core.observe(native);
            self.carry_out(effects, Some(window), cx);
        }
    }

    /// As a frame begins: the core is told what it is going to show.
    pub(crate) fn sync_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.input_port.no_frame {
            return;
        }
        self.sync_input(Some(window), cx);
    }

    /// Once per frame, when what is drawn is known: the core is told, the
    /// window's focus is where typing goes, and the keyboard is there.
    pub(crate) fn settle_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.input_port.no_frame {
            return;
        }
        self.sync_input(Some(window), cx);
        if self.input_port.core.accent_waits() {
            self.hear_source(window, cx);
        }
        // GPUI draws before it hands on a key event, if it has to, and then
        // the press is in the ledger already. The core hears of that with
        // the key, and herdr-uikit is still to ask where it goes.
        let seen = self.input_port.seen.map_or(0, |seen| seen.keys_down);
        let native = self.native_state(window).map(|native| Native {
            keys_down: native.keys_down.min(seen),
            ..native
        });
        self.observe_native(native, window, cx);
        let focus = self.input_port.focus.clone();
        if !focus.is_focused(window) {
            focus.focus(window, cx);
        }
        self.settle_keyboard(window);
    }

    /// The person tapped where typing goes: the focus and the keyboard are
    /// asked for at once, not with the next frame.
    pub(crate) fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_port.focus.focus(window, cx);
        window.request_virtual_keyboard();
    }

    /// Whether the terminal's cursor shows text its program does not have: a
    /// composition, or a Korean syllable or the accent of a dead key, which
    /// UIKit does not mark.
    pub(crate) fn composing_at_terminal(&self) -> bool {
        !self.input_port.core.waiting().0.is_empty() || self.accent_at_terminal().is_some()
    }

    fn accent_at_terminal(&self) -> Option<&str> {
        let core = &self.input_port.core;
        let here = matches!(core.place(), Place::Terminal(_));
        core.accent().filter(|_| here)
    }

    /// The text to draw at the terminal's cursor, and what is selected of it.
    pub(crate) fn composition_shown(&self) -> (String, Range<usize>) {
        let core = &self.input_port.core;
        let (text, offset) = core.waiting();
        let selected = core.composition().selected();
        let shown = |at: usize| at.saturating_sub(offset);
        let mut text = text.to_owned();
        if let Some(accent) = self.accent_at_terminal() {
            text.push_str(accent);
            let end = text.encode_utf16().count();
            return (text, end..end);
        }
        (text, shown(selected.start)..shown(selected.end))
    }

    /// Whether `id` shows the cursor.
    pub(crate) fn field_has_cursor(&self, id: FieldId) -> bool {
        *self.input_port.core.place() == Place::Field(id)
    }

    /// Whether `id` shows the cursor and takes what is typed: no job reads
    /// it now.
    pub(crate) fn field_takes_text(&self, id: FieldId) -> bool {
        self.field_has_cursor(id)
            && self
                .input_port
                .core
                .world()
                .field(id)
                .is_some_and(|field| field.enabled)
    }

    /// Whether a composition is open in `id`.
    pub(crate) fn field_is_composing(&self, id: FieldId) -> bool {
        self.input_port
            .core
            .field(id)
            .is_some_and(|field| field.marked().is_some())
    }

    /// Puts `text` in an open field for the person, as a picked chip or a
    /// job's reply does. It is no edit, so no `Changed` follows.
    pub(crate) fn set_field_text(&mut self, id: FieldId, text: &str, cx: &mut Context<Self>) {
        if self.field_text(id).is_some_and(|shown| shown != text) {
            self.input_port.core.set_text(id, text);
            // UIKit is told at once: what it types until then is for the old
            // text and is dropped.
            self.sync_input(None, cx);
        }
    }

    /// Puts the caret or a selection in a field for the person.
    pub(crate) fn select_in_field(
        &mut self,
        id: FieldId,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let effects = self.input_port.core.select_in(id, range);
        self.carry_out(effects, None, cx);
    }

    /// The text of a field of an open surface, marked text included.
    pub(crate) fn field_text(&self, id: FieldId) -> Option<&str> {
        self.input_port.core.field(id).map(|field| field.text())
    }
}

#[cfg(test)]
pub(crate) mod tests;
