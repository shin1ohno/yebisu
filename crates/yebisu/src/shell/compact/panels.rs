use super::{HEADER_SPACING, TOP_BAR};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    board::snapshot,
    layout::{RULE, SIDEBAR_HEADER_HEIGHT, SIDEBAR_WIDTH, SidebarSide},
    shell::{
        list_window::ListView,
        pane_map::mini::mini,
        sidebar::icons::Icon,
        style::{color, metric, radius, shadow, text, tint, weight},
        tab_row::menu::TabMenu,
    },
};
use gpui::{AnyElement, BoxShadow, Context, Role, div, prelude::*, px, rgb, rgba};

// CompactMenu.dc.html:64, box-shadow: 8px 0 24px rgba(0,0,0,0.4).
const SIDEBAR_SHADOW_OFFSET: f32 = 8.0;
const SIDEBAR_SHADOW_BLUR: f32 = 24.0;
const SIDEBAR_SHADOW_COLOR: u32 = 0x00000066;

impl Smoke {
    pub(super) fn render_compact_sidebar(
        &mut self,
        (width, height): (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = ListView::new(self.shell.indicators.compact_sidebar.handle(), height);
        let list = self.render_sidebar_list(list, cx);
        let side = self.look.sidebar_side;
        let selection = self.board.selection;
        let navigation = self
            .terminal
            .navigating
            .as_ref()
            .map(|nav| nav.request.clone());
        div()
            .absolute()
            .inset_0()
            .top(px(TOP_BAR + RULE))
            .child(self.compact_backdrop(true, cx))
            .child(
                div()
                    .id("shell-compact-sidebar")
                    .debug_selector(|| "shell-compact-sidebar".into())
                    .occlude()
                    .relative()
                    .flex()
                    .flex_col()
                    .h_full()
                    .w(px(width.min(SIDEBAR_WIDTH)))
                    .map(|panel| match side {
                        SidebarSide::Left => panel.border_r_1(),
                        SidebarSide::Right => panel.ml_auto().border_l_1(),
                    })
                    .border_color(rgb(color::RAISED))
                    .bg(rgb(color::SURFACE))
                    .shadow(vec![
                        BoxShadow::new(
                            px(match side {
                                SidebarSide::Left => SIDEBAR_SHADOW_OFFSET,
                                SidebarSide::Right => -SIDEBAR_SHADOW_OFFSET,
                            }),
                            px(0.0),
                            rgba(SIDEBAR_SHADOW_COLOR).into(),
                        )
                        .blur_radius(px(SIDEBAR_SHADOW_BLUR)),
                    ])
                    .child(self.compact_sidebar_header(cx))
                    .child(self.render_sidebar_switch(cx))
                    .child(
                        div()
                            .id("shell-compact-sidebar-list")
                            .flex_1()
                            .min_h_0()
                            // A sideways swipe on a row must not scroll the list.
                            .restrict_scroll_to_axis()
                            .overflow_y_scroll()
                            .track_scroll(self.shell.indicators.compact_sidebar.handle())
                            // A sideways swipe on a row is the row's own.
                            .restrict_scroll_to_axis()
                            .on_scroll(cx.listener(|this, event, window, cx| {
                                this.pull_sidebar(event, true, window, cx);
                            }))
                            .children(self.render_pull_hint())
                            .child(list)
                            .child(self.shell.indicators.compact_sidebar.thumb())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let request =
                                    this.terminal.navigating.as_ref().map(|nav| &nav.request);
                                if this.board.selection != selection
                                    || request != navigation.as_ref()
                                {
                                    this.shell.single_pane.compact.panel = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .children(self.render_sidebar_footer(cx)),
            )
            .into_any_element()
    }

    fn compact_sidebar_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_none()
            .h(px(SIDEBAR_HEADER_HEIGHT))
            .flex()
            .items_center()
            .gap(px(HEADER_SPACING))
            .px(px(metric::INLINE_GAP))
            .child(
                Icon::Collapse
                    .button("shell-compact-close-menu", "Close menu", true)
                    .relative()
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::COMPACT_DRAWER_CLOSE,
                        "Close compact menu",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.single_pane.compact.panel = None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::NAME)
                    .font_weight(weight::SEMIBOLD)
                    .child("yebisu"),
            )
            .child(self.render_filter_field(cx))
            .child(self.render_new_space_button(cx))
            .into_any_element()
    }

    pub(super) fn render_compact_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        self.shell
            .single_pane
            .compact
            .reveal
            .apply(self.shell.indicators.compact_tabs.handle(), cx);
        let host = self.terminal.reconnect.target.clone();
        let generation = self.terminal.link.generation;
        let core = self.terminal.core_mode;
        let boot = snapshot(&self.terminal.live).map(|s| s.boot_id.clone());
        let mut maps = self.tab_maps().into_iter();
        let rows = self
            .row_tabs()
            .into_iter()
            .enumerate()
            .map(|(index, (id, name, active))| {
                let host = host.clone();
                let boot = boot.clone();
                let press = TabMenu {
                    host: host.clone(),
                    id: id.clone(),
                    boot: boot.clone().unwrap_or_default(),
                    generation,
                    core,
                    at: Default::default(),
                };
                let map = maps.next();
                let label = map.as_ref().map_or_else(
                    || name.clone(),
                    |map| format!("{name}, {}", yebisu_parity::map::spoken(map)),
                );
                div()
                    .id(("shell-compact-tab", index))
                    .debug_selector(move || format!("shell-compact-tab-{index}"))
                    .role(Role::Tab)
                    .aria_label(label)
                    .aria_selected(active)
                    .h(px(metric::TOUCH))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(metric::INLINE_GAP))
                    // Inside the card's padding, so the tint never paints
                    // over a rounded corner, scrolled or not.
                    .px(px(metric::INSET - metric::MENU_PADDING))
                    .rounded(radius::of(radius::CONTROL))
                    .when(active, |row| row.bg(gpui::Rgba::from(tint::SELECTED)))
                    .relative()
                    .children(map.map(|map| mini(&map, active)))
                    .child(div().truncate().child(name))
                    // Close Tab, as on the wide tab row.
                    .child(self.tab_press_layer(press, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.terminal.core_mode != core || this.input_modal() {
                            return;
                        }
                        let result = if core {
                            this.core_tab_action(&host, generation, &id, false)
                        } else if let Some(boot) = &boot {
                            this.focus_tab(&host, &id, boot, generation)
                        } else {
                            return;
                        };
                        if let Err(error) = result {
                            this.terminal.live.status = error.to_string();
                        }
                        this.shell.single_pane.compact.panel = None;
                        window.dismiss_virtual_keyboard();
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .absolute()
            .inset_0()
            .top(px(TOP_BAR + RULE))
            .child(self.compact_backdrop(false, cx))
            .child(
                div()
                    .id("shell-compact-tabs")
                    .debug_selector(|| "shell-compact-tabs".into())
                    .absolute()
                    .left_2()
                    .right_2()
                    .top_0()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .p(px(metric::MENU_PADDING))
                    .rounded(radius::of(radius::POPOVER))
                    .shadow(vec![shadow::POPOVER.box_shadow()])
                    .bg(rgb(color::RAISED))
                    .occlude()
                    .child(
                        div()
                            .id("shell-compact-tabs-list")
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(self.shell.indicators.compact_tabs.handle())
                            .children(rows)
                            .child(self.shell.indicators.compact_tabs.thumb()),
                    ),
            )
            .into_any_element()
    }
}
