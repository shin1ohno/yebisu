//! Settings › Display: interface text size and corners. Settings › Sidebar:
//! which side the sidebar is on.
use super::{button, choice_row, segment, segments};
use crate::{
    app::Smoke,
    layout::SidebarSide,
    settings::{
        Values,
        look::{Corners, Key, Look},
    },
    shell::style::metric,
};
use gpui::{Context, Div, Role, div, prelude::*, px};

const INTERFACE_TEXT: &str = "Interface text";

impl Smoke {
    pub(super) fn settings_interface_look(
        &self,
        values: &Values,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let size = values.look.interface_text;
        let mut steps = div()
            .id("settings-interface-text")
            .role(Role::Group)
            .aria_label(INTERFACE_TEXT)
            .flex()
            .flex_shrink_0()
            .gap(px(metric::INLINE_GAP));
        // The page has other Smaller and Larger buttons, so these say of what.
        for (id, label, spoken, delta) in [
            (
                "settings-interface-smaller",
                "Smaller",
                "Smaller interface text",
                -1.,
            ),
            (
                "settings-interface-larger",
                "Larger",
                "Larger interface text",
                1.,
            ),
        ] {
            let next = size.step(delta);
            steps = steps.child(
                button(id, label, enabled && next.is_some())
                    .aria_label(spoken)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let current = this.look.interface_text;
                        if let Some(next) = current.step(delta) {
                            this.choose_look(Key::InterfaceText, cx, |look| {
                                look.interface_text = next;
                            });
                        }
                    })),
            );
        }
        let title = format!("{INTERFACE_TEXT}: {} pt", size.points());
        let mut corners = segments("Corners");
        for (id, label, choice) in [
            ("settings-corners-round", "Round", Corners::ROUND),
            ("settings-corners-slight", "Slight", Corners::SLIGHT),
            ("settings-corners-square", "Square", Corners::SQUARE),
        ] {
            corners = corners.child(
                segment(id.into(), label, values.look.corners == choice, enabled).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.choose_look(Key::Corners, cx, |look| look.corners = choice);
                    }),
                ),
            );
        }
        div()
            .child(choice_row(title, None, steps))
            .child(choice_row("Corners", None, corners))
    }

    pub(super) fn settings_sidebar_side(
        &self,
        values: &Values,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut options = segments("Side");
        for (id, label, side) in [
            ("settings-sidebar-left", "Left", SidebarSide::Left),
            ("settings-sidebar-right", "Right", SidebarSide::Right),
        ] {
            options = options.child(
                segment(id.into(), label, values.look.sidebar_side == side, enabled).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.choose_look(Key::SidebarSide, cx, |look| look.sidebar_side = side);
                    }),
                ),
            );
        }
        choice_row("Side", None, options)
    }

    fn choose_look(&mut self, key: Key, cx: &mut Context<Self>, change: impl FnOnce(&mut Look)) {
        let mut values = self.settings_values();
        change(&mut values.look);
        if let Some(host) = &mut self.settings {
            host.edit_look(values.clone(), key);
        }
        self.apply_settings(values, cx);
    }
}
