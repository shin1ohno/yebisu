//! One press opens one page. A quick double click or double tap is one press
//! to the person, and GPUI sends it as two, which say so in their count.
//!
//! The first press of a run may open an address, show the link card or ask
//! for a port forward. The rest of the run then lands on whatever is there
//! by now: the same link, the card, the sheet, or the terminal behind a card
//! that closed. So it is taken here, before any element sees it. A single
//! press is never held back to wait for a second one.
use crate::app::Smoke;
use gpui::{
    AnyElement, Context, DispatchPhase, MouseButton, MouseDownEvent, MouseUpEvent, canvas,
    prelude::*,
};

#[derive(Debug, Default)]
pub(crate) struct Repeat {
    /// A press of the run under way was a link's.
    taken: bool,
    /// A press was taken: its release is too.
    swallow_up: bool,
}

impl Repeat {
    /// The press under way did what it was for: the rest of its run does
    /// nothing.
    pub(crate) fn take(&mut self) {
        self.taken = true;
    }

    /// Another gesture came between: the next press starts a run.
    pub(crate) fn end(&mut self) {
        self.taken = false;
    }
}

impl Smoke {
    /// Whether this press is the rest of a run that a link has used up.
    fn link_run_goes_on(&mut self, click_count: usize) -> bool {
        let repeat = &mut self.terminal.url_actions.repeat;
        if click_count < 2 {
            repeat.taken = false;
        }
        repeat.swallow_up = repeat.taken;
        repeat.swallow_up
    }

    /// Sees every press before the rest of the window: put it first, so that
    /// its listeners run first. A sheet hides what is behind it from the
    /// pointer, so it asks for no hover.
    pub(crate) fn link_repeats(&self, cx: &mut Context<Self>) -> AnyElement {
        let (down, up) = (cx.entity().downgrade(), cx.entity().downgrade());
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let count = event.click_count;
                    let swallow = down.update(cx, |this, _| this.link_run_goes_on(count));
                    if swallow.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let swallow = up.update(cx, |this, _| {
                        std::mem::take(&mut this.terminal.url_actions.repeat.swallow_up)
                    });
                    if swallow.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }
}
