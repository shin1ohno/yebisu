//! A swipe on the terminal as an arrow key (issue 2082), for the choices of
//! an agent and the history of a shell. A finger's pan scrolls, so this is a
//! mode: off at every launch, turned on in the … menu, and shown in the status
//! bar, where a tap turns it off. Taps, a held finger and a trackpad do what
//! they always do.
//!
//! GPUI follows one finger, so two of them cannot tell a swipe from a scroll.
//! The rule is the arrow key's (`Flick`): the terminal is a key around the
//! place where the finger landed. A swipe sends its arrow at the lift, held it
//! repeats, and back at the start it sends nothing.
use crate::{
    app::Smoke,
    shell::{
        style::{color, metric, radius, text},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Bounds, Context, Pixels, Role, ScrollEvent, ScrollSource, Size, TouchDragEvent,
    TouchPhase, Window, div, prelude::*, px, rgb, size,
};

/// The key around the finger: `Flick` names no arrow within 24 pt of the
/// centre and repeats faster outside of the key.
const KEY: Size<Pixels> = size(px(120.), px(160.));
const CHIP: &str = "Swipe: arrows ✕";
const CHIP_NAME: &str = "Swipes send arrow keys. Tap to scroll again";

impl Smoke {
    pub(in crate::shell) fn toggle_swipe_arrows(&mut self, cx: &mut Context<Self>) {
        self.shell.frame.swipe_arrows ^= true;
        self.release_arrow_key(cx);
        cx.notify();
    }

    /// Takes a finger's pan on the terminal when it is an arrow key now.
    /// Returns whether it was taken: nothing scrolls then, not even the
    /// momentum after the lift.
    pub(crate) fn swipe_for_arrows(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.shell.frame.swipe_arrows || event.source != ScrollSource::Touch {
            return false;
        }
        let start = event.position;
        let (key, at) = match self.shell.frame.quick.swiped() {
            _ if event.touch_phase == TouchPhase::Started => {
                (Bounds::centered_at(start, KEY), start)
            }
            Some(at) => (Bounds::default(), at),
            // Momentum: the finger is gone.
            None => return true,
        };
        let touch = TouchDragEvent {
            phase: event.touch_phase,
            start_position: start,
            position: at + event.delta.pixel_delta(px(1.)),
        };
        self.flick_touch(&touch, key, true, window, cx);
        true
    }

    /// Says in the status bar that swipes are arrows; a tap ends that.
    pub(in crate::shell) fn render_swipe_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.shell.frame.swipe_arrows && self.terminal.open;
        shown.then(|| {
            div()
                .id("shell-swipe-arrows")
                .debug_selector(|| "shell-swipe-arrows".into())
                .role(Role::Button)
                .aria_label(CHIP_NAME)
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .cursor_pointer()
                .child(
                    div()
                        .px(px(metric::SMALL_INSET))
                        .rounded(radius::of(radius::CONTROL))
                        .bg(rgb(color::RAISED))
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::ACCENT))
                        .child(CHIP),
                )
                .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
                    // Not a focus change of the terminal.
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_swipe_arrows(cx);
                }))
                .into_any_element()
        })
    }
}
