//! A tap, or a click, on a program that reads the mouse presses what is drawn
//! there: an agent's answer or its confirm mark (App Store review 14733968688).
//! It still focuses the terminal for typing. A drag selects, a hold opens the
//! menu and Command opens a link, as on any other cell; Shift keeps a click
//! from the program, as terminals do. The click that brings the window or
//! another pane forward only does that: it must not answer a prompt nobody was
//! looking at (herdr-app #1412).
use crate::{
    app::Smoke, terminal::InputTarget, terminal_input::Destination, terminal_wheel::pointed_target,
    upstream::wheel::WheelTarget,
};
use gpui::{
    Context, Modifiers, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};
use sheprd_client::protocol::{ClientMouseButton, ClientMouseKind};

/// Where a press that may become a tap went down.
#[derive(PartialEq)]
struct Press {
    target: InputTarget,
    cell: (u16, u16),
    generation: u64,
    tab: Option<String>,
}

/// A press that is a click if it is released where it went down, with the
/// modifiers held then. Every `Handoff::cancel` drops it.
pub(crate) struct Click {
    press: Press,
    modifiers: Modifiers,
}

impl Smoke {
    /// A press on the terminal that nothing in front of its cells took.
    pub(crate) fn terminal_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Before `pointer_down`, which ends what was selected or composed,
        // and drops clicks.
        let click = self.tap_down(event);
        self.pointer_down(event, window, cx);
        self.handoff.click = click;
    }

    /// The click a press may become. Called before `pointer_down`: a press
    /// that ends a selection or a composition does only that. With "Start a
    /// selection: Double tap" the second press selects; else a quick second
    /// click is the program's too.
    fn tap_down(&self, event: &MouseDownEvent) -> Option<Click> {
        let selects = event.click_count >= 2 && !self.handoff.drag_select;
        let kept = event.modifiers.shift || event.first_mouse;
        if selects || kept || self.handoff.blocks_input() {
            return None;
        }
        self.tap_target(event.position)
            .map(|(press, _)| press)
            .filter(|press| self.has_the_keys(&press.target))
            .map(|press| Click {
                press,
                modifiers: event.modifiers,
            })
    }

    /// A press that left its cell is a drag, also when it comes back.
    pub(crate) fn tap_move(&mut self, event: &MouseMoveEvent) {
        if let Some(click) = &self.handoff.click
            && self
                .tap_target(event.position)
                .is_none_or(|(press, _)| press != click.press)
        {
            self.handoff.click = None;
        }
    }

    /// The release: on the pressed cell of the same pane it is a tap. Returns
    /// whether it took the release; the terminal then types as after any tap,
    /// with nothing highlighted and nothing copied.
    pub(crate) fn tap_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(click) = self.handoff.click.take() else {
            return false;
        };
        // A hold or a drag turned the press into a selection.
        let selected = self
            .handoff
            .selection
            .as_ref()
            .is_some_and(|selection| selection.anchor != selection.end);
        if self.handoff.touch_owner.is_some() || selected {
            return false;
        }
        let Some((_, target)) = self
            .tap_target(event.position)
            .filter(|(released, _)| *released == click.press)
        else {
            return false;
        };
        // With "Start a selection: Drag" the press asked for no keyboard yet.
        let selecting = self.handoff.selection.is_some();
        self.input_transition(|this| {
            this.handoff.selection = None;
            this.handoff.tap_to_type = false;
            this.terminal.input.fresh_gesture();
        });
        self.program_tap_keyboard(selecting, event, window);
        self.refresh_terminal_input();
        self.sync_handoff();
        if self.terminal.input.ready
            && !self.terminal.input.holds_size()
            && let Some(destination) = self.terminal.input.destination.clone()
            && let Err(error) = self.send_tap(&destination, &target, click.modifiers)
        {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
        true
    }

    /// Whether what is typed goes to `target` already.
    fn has_the_keys(&self, target: &InputTarget) -> bool {
        let InputTarget::Pane(pane) = target else {
            return true;
        };
        self.terminal
            .coherent_frame()
            .is_some_and(|(snapshot, _)| snapshot.focused_pane_id.as_ref() == Some(pane))
    }

    fn send_tap(
        &self,
        destination: &Destination,
        target: &WheelTarget,
        modifiers: Modifiers,
    ) -> crate::Result<()> {
        let events = [ClientMouseKind::Down, ClientMouseKind::Up]
            .map(|kind| target.mouse_event(kind(ClientMouseButton::Left), modifiers));
        self.send_wheel(destination, &target.target, events.into())
    }

    /// The pane or popup at `position`, if its program reads the mouse and
    /// what is drawn there is its screen, not its history.
    fn tap_target(&self, position: Point<Pixels>) -> Option<(Press, WheelTarget)> {
        if self.handoff.select_mode
            || self.find.is_some()
            || self.find_handoff.paused
            || self.input_modal()
            || self.terminal.navigating.is_some()
            || self.terminal.input.composition.marked.is_some()
        {
            return None;
        }
        let (snapshot, surface) = self.terminal.coherent_frame()?;
        let target = pointed_target(&self.terminal.geometry, &surface, position)
            .filter(|target| target.mouse_reporting)?;
        let scrolled_back = surface.panes.iter().any(|pane| {
            target.target == InputTarget::Pane(pane.pane_id.clone())
                && pane
                    .scroll
                    .is_some_and(|scroll| scroll.offset_from_bottom > 0)
        });
        let press = Press {
            target: target.target.clone(),
            cell: target.cell(),
            generation: self.terminal.link.generation,
            tab: snapshot.focused_tab_id.clone(),
        };
        (!scrolled_back).then_some((press, target))
    }
}
