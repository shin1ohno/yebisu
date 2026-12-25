//! Pulling the sidebar's list down past its top opens search. When a pull
//! counts is `yebisu_parity::jump::Pull`'s rule; this file feeds it the
//! list's scroll and says what letting go does.
use crate::{
    app::Smoke,
    shell::{
        sidebar::icons::Icon,
        style::{color, metric, text},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, ScrollEvent, TouchPhase, Window, div, prelude::*, px, rgb};

const PULLED: &str = "Pull to search";
const READY: &str = "Release to search";

impl Smoke {
    /// The list of the sidebar (of the narrow layout's when `compact`) got
    /// `event`. The list scrolls by itself; at its top it has nowhere to go.
    pub(in crate::shell) fn pull_sidebar(
        &mut self,
        event: &ScrollEvent,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = if compact {
            self.shell.indicators.compact_sidebar.handle().offset()
        } else {
            self.shell.rename.sidebar_scroll.offset()
        };
        let line = window.line_height();
        let pull = &mut self.shell.search.pull;
        if event.touch_phase == TouchPhase::Started {
            pull.begin(offset.y >= px(0.));
        }
        if pull.moved(f32::from(event.delta.pixel_delta(line).y)) {
            cx.notify();
        }
        match event.touch_phase {
            TouchPhase::Ended => {
                let shown = pull.shown();
                if pull.end() {
                    let anchor = self.search_anchor(event.position);
                    self.open_sidebar_search(anchor, window, cx);
                }
                if shown {
                    cx.notify();
                }
            }
            TouchPhase::Cancelled => {
                pull.cancel();
                cx.notify();
            }
            TouchPhase::Started | TouchPhase::Moved => {}
        }
    }

    /// The line above the list while it is pulled down.
    pub(in crate::shell) fn render_pull_hint(&self) -> Option<AnyElement> {
        let pull = &self.shell.search.pull;
        if !pull.shown() {
            return None;
        }
        let (words, ink) = if pull.ready() {
            (READY, color::ACCENT)
        } else {
            (PULLED, color::MUTED)
        };
        Some(
            div()
                .debug_selector(|| "sidebar-pull".into())
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(metric::TIGHT_GAP))
                .h(px(metric::TOUCH))
                .text_points(text::SECONDARY)
                .text_color(rgb(ink))
                .child(Icon::Search.draw(ink))
                .child(words)
                .into_any_element(),
        )
    }
}
