//! The full name of a rail row under a resting pointer (herdr-app issue
//! 1947): the rail cuts long names. A finger never hovers and sees none.
use super::{RailItem, model::RailItemKind};
use crate::{
    app::Smoke,
    layout::{RAIL_WIDTH, SIDEBAR_WIDTH, SidebarSide},
    shell::{
        style::{color, metric, radius, shadow, text},
        text_size::TextPoints as _,
    },
};
use gpui::{
    Anchor, AnyElement, Context, Pixels, Point, Task, Window, anchored, deferred, div, point,
    prelude::*, px, rgb,
};
use std::time::Duration;

/// How long the pointer rests on a row first.
const DELAY: Duration = Duration::from_millis(150);

#[derive(Debug)]
pub(super) struct Hint {
    index: usize,
    text: String,
    /// Beside the rail, level with the pointer.
    at: Point<Pixels>,
    shown: bool,
    _delay: Task<()>,
}

/// The most lines of a name, which is the host's text.
const LINES: usize = 4;

/// The name, and where it is when the row does not say it.
fn text(item: &RailItem) -> String {
    match item.kind {
        RailItemKind::Host => item.name.clone(),
        _ => format!("{} · {}", item.name, item.host),
    }
}

impl Smoke {
    pub(super) fn rail_hover(
        &mut self,
        index: usize,
        item: &RailItem,
        over: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !over {
            // Another row may have the pointer already.
            if self
                .shell
                .rail
                .hint
                .as_ref()
                .is_some_and(|h| h.index == index)
            {
                self.drop_rail_hint(cx);
            }
            return;
        }
        let beside = px(RAIL_WIDTH + metric::INLINE_GAP);
        let x = match self.look.sidebar_side {
            SidebarSide::Left => beside,
            SidebarSide::Right => window.viewport_size().width - beside,
        };
        let at = point(x, window.mouse_position().y);
        let delay = cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(DELAY).await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(hint) = &mut this.shell.rail.hint {
                    hint.shown = true;
                    cx.notify();
                }
            });
        });
        self.shell.rail.hint = Some(Hint {
            index,
            text: text(item),
            at,
            shown: false,
            _delay: delay,
        });
    }

    pub(in crate::shell) fn drop_rail_hint(&mut self, cx: &mut Context<Self>) {
        if self.shell.rail.hint.take().is_some() {
            cx.notify();
        }
    }

    /// `items` are the rows drawn now: the row may be another one since.
    pub(super) fn render_rail_hint(&self, items: [&[RailItem]; 2]) -> Option<AnyElement> {
        let hint = self.shell.rail.hint.as_ref().filter(|hint| hint.shown)?;
        let row = items
            .into_iter()
            .flatten()
            .nth(hint.index.checked_sub(1)?)?;
        if text(row) != hint.text {
            return None;
        }
        let label = div()
            .debug_selector(|| "rail-tooltip".into())
            .px(px(metric::INSET))
            .py(px(metric::TIGHT_GAP))
            .rounded(radius::of(radius::CONTROL))
            .bg(rgb(color::RAISED))
            .max_w(px(SIDEBAR_WIDTH))
            .line_clamp(LINES)
            .text_color(rgb(color::TEXT))
            .text_points(text::SECONDARY)
            .shadow(vec![shadow::EDIT_BAR.box_shadow()])
            .child(hint.text.clone());
        let corner = match self.look.sidebar_side {
            SidebarSide::Left => Anchor::TopLeft,
            SidebarSide::Right => Anchor::TopRight,
        };
        let at = anchored().anchor(corner).position(hint.at);
        Some(
            deferred(at.snap_to_window().child(label))
                .with_priority(1)
                .into_any_element(),
        )
    }

    #[cfg(test)]
    pub(super) fn rail_hint_text(&self) -> Option<&str> {
        let hint = self.shell.rail.hint.as_ref().filter(|hint| hint.shown);
        hint.map(|hint| hint.text.as_str())
    }
}
