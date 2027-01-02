//! The maps a tap opens: before the current tab's name in the tab row and in
//! the narrow layout's header.
use super::mini::mini;
use crate::{
    app::Smoke,
    shell::{
        style::metric,
        tab_row::{TAB_PADDING, menu::TabMenu},
    },
};
use gpui::{AnyElement, ClickEvent, Context, Role, div, prelude::*, px};
use yebisu_parity::map::{TabMap, spoken};

/// A tab with one pane has nothing to choose from, so its map is a picture
/// and every tap on it belongs to what it is drawn on.
fn opens(map: &TabMap) -> bool {
    map.panes() > 1
}

impl Smoke {
    /// The map before a tab's name. On the tab already on the screen a tap
    /// opens the pane map, where a tap did nothing before, if there are two panes or
    /// more; every other tap is the tab's own: the first one selects it and a
    /// double tap renames.
    pub(in crate::shell) fn tab_map_button(
        &self,
        index: usize,
        map: TabMap,
        tab: TabMenu,
        current: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = div()
            .id(("shell-tab-map", index))
            .debug_selector(move || format!("shell-tab-map-{index}"))
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .child(mini(&map, current));
        if !current || !opens(&map) {
            return button.aria_label(spoken(&map)).into_any_element();
        }
        button
            // The tab's own padding is part of the target.
            .ml(px(-TAB_PADDING))
            .pl(px(TAB_PADDING))
            .role(Role::Button)
            .aria_label(format!("Show all panes, {}", spoken(&map)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 1 && this.open_pane_map(Some(tab.clone()), window, cx) {
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    /// The map in the narrow layout's header; a tap opens the pane map when
    /// there are two panes or more.
    pub(in crate::shell) fn compact_map_button(
        &self,
        map: &TabMap,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = div()
            .id("shell-compact-map")
            .debug_selector(|| "shell-compact-map".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(metric::TOUCH))
            .h(px(metric::TOUCH))
            .child(mini(map, true));
        if !opens(map) {
            return button.into_any_element();
        }
        button
            .role(Role::Button)
            .aria_label(format!("Show all panes, {}", spoken(map)))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.open_pane_map(None, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }
}
