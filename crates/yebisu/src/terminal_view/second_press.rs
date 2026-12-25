//! A double or triple press in a pane that did not have the focus (#1732).
//! The first press asks the host for the focus (`handoff_view/pane_tap.rs`),
//! and the answer comes after the second one: a selection belongs to one
//! destination, so the word would be dropped, and Herdr 1 has no destination
//! to select in until then. The word is selected again once the pane has the
//! focus, if the pane still shows it there.
use super::selection_shape::Shape;
use crate::{
    app::Smoke,
    handoff::Selection,
    terminal::{InputTarget, in_rect},
};
use gpui::{Context, MouseDownEvent};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the press waits for its pane's focus, as a menu's Paste does.
const WAIT: Duration = Duration::from_secs(5);

/// The last press, while the pane it is in may be about to get the focus.
/// Typing forgets it (`Handoff::resume_typing`).
#[derive(Default)]
pub(crate) struct SecondPress {
    /// The pane the first press asked the focus for.
    pub(crate) tapped: Option<String>,
    waiting: Option<Waiting>,
}

struct Waiting {
    pane: String,
    cell: (u16, u16),
    clicks: usize,
    text: String,
    place: (u64, u64, String),
    until: Instant,
    /// The button is still down.
    held: bool,
    /// The release found a selection, so Copy on selection ran.
    released: bool,
}

impl SecondPress {
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }
}

impl Smoke {
    /// The board, the connection and the start of Herdr a press belongs to.
    fn press_place(&self) -> Option<(u64, u64, String)> {
        let surface = self.terminal.live.surface.as_ref()?;
        Some((
            self.board.selection,
            self.terminal.link.generation,
            surface.boot_id.clone(),
        ))
    }

    /// The word or line at `cell` and its text, on the screen shown now.
    fn pressed_unit(&self, cell: (u16, u16), clicks: usize) -> Option<(Shape, Selection, String)> {
        let surface = self.terminal.live.surface.as_ref()?;
        let (shape, anchor, end) = Shape::pressed(surface, cell, clicks, self.terminal.core_mode)?;
        let frame = surface
            .popup
            .as_ref()
            .map_or(&surface.frame, |popup| &popup.frame);
        let selection = Selection {
            frame: Arc::new(frame.clone()),
            anchor,
            end,
            dragging: false,
        };
        let text = selection.surface_text(surface, false)?;
        Some((shape, selection, text))
    }

    /// After every left press on the terminal.
    pub(super) fn note_second_press(&mut self, event: &MouseDownEvent) {
        let state = &mut self.handoff.second_press;
        state.waiting = None;
        if event.click_count < 2 || event.modifiers.modified() || self.handoff.select_mode {
            return;
        }
        let Some(pane) = state.tapped.clone() else {
            return;
        };
        let has_focus = self
            .handoff
            .stamp
            .as_ref()
            .is_some_and(|stamp| stamp.destination.target == InputTarget::Pane(pane.clone()));
        let surface = self.terminal.live.surface.as_ref();
        let cell = surface.and_then(|surface| {
            let cell = self
                .terminal
                .geometry
                .cell_at(surface, event.position, None)?;
            let mut panes = surface.panes.iter();
            panes
                .any(|shown| shown.pane_id == pane && in_rect(shown.inner_rect, cell.0, cell.1))
                .then_some(cell)
        });
        let Some((cell, place)) = cell.zip(self.press_place()).filter(|_| !has_focus) else {
            return;
        };
        let Some((_, _, text)) = self.pressed_unit(cell, event.click_count) else {
            return;
        };
        self.handoff.second_press.waiting = Some(Waiting {
            pane,
            cell,
            clicks: event.click_count,
            text,
            place,
            until: Instant::now() + WAIT,
            held: true,
            released: false,
        });
    }

    /// The left button went up, after `selection_up`.
    pub(super) fn second_press_released(&mut self) {
        let selected = self.handoff.selection.is_some();
        if let Some(waiting) = &mut self.handoff.second_press.waiting {
            waiting.released |= waiting.held && selected;
            waiting.held = false;
        }
    }

    /// Every poll of the open terminal: selects once the pane has the focus.
    pub(super) fn poll_second_press(&mut self, cx: &mut Context<Self>) {
        if self.handoff.second_press.waiting.is_none() {
            return;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        let place = self.press_place();
        let Some(waiting) = self.handoff.second_press.waiting.take() else {
            return;
        };
        if Instant::now() >= waiting.until
            || place.as_ref() != Some(&waiting.place)
            || self.handoff.select_mode
        {
            return;
        }
        let arrived = self.handoff.stamp.as_ref().is_some_and(|stamp| {
            stamp.destination.target == InputTarget::Pane(waiting.pane.clone())
        });
        if !arrived {
            self.handoff.second_press.waiting = Some(waiting);
            return;
        }
        let Some((shape, mut selection, text)) = self.pressed_unit(waiting.cell, waiting.clicks)
        else {
            return;
        };
        if self.handoff.selection.is_some() || text != waiting.text {
            return;
        }
        selection.dragging = waiting.held;
        self.input_transition(|this| {
            this.handoff.yield_to_touch();
            this.terminal.input.detach();
            this.handoff.passive_highlight = false;
            this.terminal.shape = shape;
            this.handoff.selection = Some(selection);
        });
        if self.handoff.copy_on_select && !waiting.held && !waiting.released {
            self.copy_late_selection(cx);
        }
        cx.notify();
    }
}
