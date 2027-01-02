//! The terminal area while there is nothing to paint in it: no frame of this
//! connection and none kept from the last one (`retained.rs`). A launch whose
//! space cannot be reached, `Return: Tap reconnect` and a host without a tab
//! would otherwise be a black area whose only word is in the status bar.
use crate::{
    app::Smoke,
    link::CONNECTING,
    shell::{
        herdr2_frame::session::one_line,
        status_bar::RECONNECT,
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use std::sync::atomic::Ordering;

/// What the empty terminal area says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmptyState {
    pub(crate) host: String,
    pub(crate) state: &'static str,
    /// Why, when there is more to say than `state`.
    pub(crate) reason: Option<String>,
    pub(crate) reconnect: bool,
}

impl Smoke {
    /// `None` while the terminal has a frame to paint, or no host at all.
    pub(crate) fn terminal_empty_state(&self) -> Option<EmptyState> {
        let terminal = &self.terminal;
        if terminal.reconnect.target.is_empty()
            || terminal.reconnect.suspended
            || terminal.coherent_frame().is_some()
            || terminal.retains_frame()
        {
            return None;
        }
        let chrome = self.chrome_state();
        // The frames of a new Herdr 1 connection follow within moments, and a
        // pane whose frame is on its way has its own notice (`loading.rs`).
        if chrome.connected && (!terminal.core_mode || terminal.waiting_name().is_some()) {
            return None;
        }
        // A Herdr 1 link that waits for its first event is a dial. A Herdr 2
        // view without a session has the same status and dials nothing.
        let dialing = chrome.connecting
            || (!terminal.core_mode
                && terminal.live.status == CONNECTING
                && !terminal.link.drained.load(Ordering::Acquire));
        let state = if chrome.connected {
            "No tab is open"
        } else if dialing {
            CONNECTING
        } else {
            "Not connected"
        };
        // Host and daemon words: one bounded line without controls.
        let reason = one_line(&self.terminal_status());
        Some(EmptyState {
            host: one_line(self.setup.host_name(&terminal.reconnect.target).display()),
            state,
            reason: (!reason.is_empty() && reason != CONNECTING).then_some(reason),
            // An incompatible Herdr is not dialed again: its reason says why.
            reconnect: !chrome.connected
                && !dialing
                && terminal.live.version_mismatch.get().is_none(),
        })
    }

    pub(super) fn render_terminal_empty_state(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let empty = self.terminal_empty_state()?;
        let card = div()
            .id("terminal-empty-state")
            .debug_selector(|| "terminal-empty-state".into())
            .role(Role::Status)
            .max_w(px(metric::MENU_WIDTH))
            .max_h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(metric::ROW_GAP))
            .p(px(metric::SIDE))
            .rounded(radius::of(radius::CARD))
            .bg(rgb(color::SURFACE))
            .text_color(rgb(color::TEXT))
            .text_center()
            .child(
                div()
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(empty.host),
            )
            .child(empty.state)
            .children(empty.reason.map(|reason| {
                div()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(reason)
            }))
            .when(empty.reconnect, |card| {
                card.child(
                    div()
                        .id("terminal-empty-reconnect")
                        .debug_selector(|| "terminal-empty-reconnect".into())
                        .role(Role::Button)
                        .aria_label(RECONNECT)
                        .min_h(px(metric::TOUCH))
                        .px(px(metric::SIDE))
                        .flex()
                        .items_center()
                        .rounded(radius::of(radius::CONTROL))
                        .bg(rgb(color::RAISED))
                        .text_color(rgb(color::ACCENT))
                        .child(RECONNECT)
                        // The press is the button's, not the terminal's.
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reconnect_from_chrome(cx);
                            cx.notify();
                        }))
                        .children(crate::qa_ax::mark(
                            crate::qa_ax::ids::TERMINAL_EMPTY_RECONNECT,
                            RECONNECT,
                        )),
                )
            });
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(metric::SIDE))
                .child(card)
                .into_any_element(),
        )
    }
}
