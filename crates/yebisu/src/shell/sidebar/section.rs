//! The HOSTS section as a whole: its heading folds it, and the current space
//! stays in view when it changes or the list gets shorter.
use super::{icons::Icon, view::HOSTS_HEADING};
use crate::{
    app::Smoke,
    shell::{
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Bounds, Context, Pixels, Role, canvas, div, prelude::*, px, rgb};

/// What the keyboard's row is called here, before its own name.
pub(super) const CURSOR: &str = "cursor-";

/// The current space's row and the height of the list it was shown in.
pub(super) type Shown = (String, Pixels);

impl Smoke {
    /// HOSTS with its chevron: a tap folds the hosts and spaces away, so
    /// AGENTS is at the top, and brings them back.
    pub(super) fn hosts_heading(&self, folded: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("sidebar-section-hosts")
            .debug_selector(|| "sidebar-section-hosts".into())
            .role(Role::Button)
            .aria_label("Hosts and spaces")
            .aria_expanded(!folded)
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(metric::HEADING_ROW))
            .px(px(metric::SIDE))
            .text_points(text::SMALL)
            .font_weight(weight::SEMIBOLD)
            .text_color(rgb(color::MUTED))
            .child(HOSTS_HEADING)
            .child(if folded { Icon::Right } else { Icon::Down }.draw(color::MUTED))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.hosts_folded ^= true;
                this.shell.sidebar.close_menus();
                cx.notify();
            }))
            .into_any_element()
    }

    /// Placed over the row to keep in view: tells where it was painted.
    pub(super) fn row_probe(row: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let view = window.content_mask().bounds;
                let _ = entity.update(cx, |this, cx| {
                    this.keep_space_in_view(row, bounds, view, cx);
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Scrolls the list just enough to show the current space, once for each
    /// space and each height of the list: a person who scrolls away stays
    /// there.
    fn keep_space_in_view(
        &mut self,
        row: String,
        bounds: Bounds<Pixels>,
        view: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.shell.sidebar.cursor.is_some() && !row.starts_with(CURSOR) {
            return;
        }
        let shown = Some((row, view.size.height));
        // The keyboard's row and the current space are each followed.
        let state = &mut self.shell.sidebar;
        let last = if state.cursor.is_some() {
            &mut state.followed
        } else {
            &mut state.revealed
        };
        if *last == shown || view.size.height < bounds.size.height {
            return;
        }
        *last = shown;
        let shift = if bounds.bottom() > view.bottom() {
            view.bottom() - bounds.bottom()
        } else if bounds.top() < view.top() {
            view.top() - bounds.top()
        } else {
            return;
        };
        let handle = if self.inbox_drawer_open() {
            self.shell.indicators.inbox_drawer.handle().clone()
        } else if self.compact_panel_open() {
            self.shell.indicators.compact_sidebar.handle().clone()
        } else {
            self.shell.rename.sidebar_scroll.clone()
        };
        let mut offset = handle.offset();
        offset.y += shift;
        handle.set_offset(offset);
        cx.notify();
    }
}
