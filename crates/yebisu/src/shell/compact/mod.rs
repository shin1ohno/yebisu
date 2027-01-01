//! Artboards 14 and 15: one terminal column with a slide-over sidebar.

mod pager;
mod panels;

pub(in crate::shell) use pager::Pager;

use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    layout::{
        self, FIND_BAR_HEIGHT, RULE, Rect, STATUS_BAR_HEIGHT, Size, TERMINAL_MIN_HEIGHT,
        TERMINAL_MIN_WIDTH, TerminalFit, TooSmall,
    },
    shell::{
        ChromeState,
        fit::{docked_keyboard_height, ime_keyboard},
        key_band::ROW_HEIGHT,
        sidebar::icons::Icon,
        status_bar::{compact_quick_room, status_line},
        style::{color, metric, radius, text, weight},
        tab_row::icons::Icon as TabIcon,
    },
};
use gpui::{AnyElement, Context, MouseButton, Role, Window, div, prelude::*, px, rgb};
use yebisu_parity::key_rows;

// Compact.dc.html:23, :25 and :53. The rule is drawn separately.
const TOP_BAR: f32 = 52.0;
const HEADER_SPACING: f32 = 4.0;
const SWITCHER_GAP: f32 = metric::TIGHT_GAP;
// Compact.dc.html:37.
const TERMINAL_LINE_HEIGHT: f32 = 18.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Panel {
    Sidebar,
    Tabs,
}

#[derive(Debug, Default)]
pub(super) struct CompactState {
    waiting: Option<pager::Waiting>,
    panel: Option<Panel>,
    active: bool,
    pager: Option<Pager>,
    /// The selected tab, asked for when the tab list opens.
    reveal: crate::shell::tab_row::reveal::Reveal,
}

#[derive(Clone, Copy, Debug)]
struct Geometry {
    width: f32,
    height: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Geometry {
    /// `None` unless a window of `size` with these `insets` is compact.
    fn new(size: Size, insets: &gpui::WindowInsets) -> Option<Self> {
        let safe = insets.safe_area;
        let width = layout::usable_width(size.width, safe.left.into(), safe.right.into());
        if !layout::compact_window(width) {
            return None;
        }
        let left = f32::from(safe.left).max(0.0);
        let right = f32::from(safe.right).max(0.0);
        let top = f32::from(safe.top).max(0.0);
        let keyboard = docked_keyboard_height(size, ime_keyboard(size, &insets.ime));
        let bottom = keyboard.max(safe.bottom.into());
        Some(Geometry {
            width,
            height: (size.height - top - bottom).max(0.0),
            left,
            right,
            top,
            bottom,
        })
    }

    fn fit(self, shows_pager: bool, find: bool, keys: bool) -> TerminalFit {
        let y = self.top
            + TOP_BAR
            + RULE
            + if shows_pager { metric::TOUCH } else { 0.0 }
            + if find { FIND_BAR_HEIGHT } else { 0.0 };
        let below = STATUS_BAR_HEIGHT + RULE + if keys { ROW_HEIGHT } else { 0.0 };
        let height = (self.height - (y - self.top) - below).max(0.0);
        if self.width >= TERMINAL_MIN_WIDTH && height >= TERMINAL_MIN_HEIGHT {
            TerminalFit::Fits(Rect::new(self.left, y, self.width, height))
        } else {
            TerminalFit::TooSmall(TooSmall {
                available: Size::new(self.width, height),
                minimum: Size::new(TERMINAL_MIN_WIDTH, TERMINAL_MIN_HEIGHT),
            })
        }
    }
}

impl Smoke {
    pub(crate) fn compact_window_at(&self, window: &Window) -> bool {
        let safe = self.platform_insets(window).safe_area;
        layout::compact_window(layout::usable_width(
            window.viewport_size().width.into(),
            safe.left.into(),
            safe.right.into(),
        ))
    }

    pub(super) fn sync_compact_panels(&mut self, window: &Window) {
        let active = self.compact_window_at(window);
        let compact = &mut self.shell.single_pane.compact;
        if compact.active != active {
            *compact = CompactState {
                active,
                ..CompactState::default()
            };
            self.shell.frame.overflow_open = false;
            self.shell.frame.key_band.clear();
        }
    }

    /// The terminal's text size and line height as drawn.
    pub(crate) fn terminal_font_metrics(&self, window: &Window) -> (f32, f32) {
        self.text_scale
            .shown()
            .terminal_font(self.terminal_font_setting(window))
    }

    /// The same at 100%, the size Settings shows and saves.
    pub(crate) fn terminal_font_setting(&self, window: &Window) -> (f32, f32) {
        let font = &self.terminal.font;
        if font.size.is_none() && self.compact_window_at(window) {
            (text::BASE, TERMINAL_LINE_HEIGHT * font.line_height)
        } else {
            font.metrics(self.terminal.compact)
        }
    }

    fn compact_geometry(&self, window: &Window) -> Option<Geometry> {
        let viewport = window.viewport_size();
        let size = Size::new(viewport.width.into(), viewport.height.into());
        Geometry::new(size, &self.platform_insets(window))
    }

    /// Where the status bar starts in a compact window, measured from the
    /// window's top; the key row is under it.
    pub(in crate::shell) fn compact_status_top(&self, window: &Window) -> Option<f32> {
        let geometry = self.compact_geometry(window)?;
        Some(geometry.top + geometry.height - ROW_HEIGHT - STATUS_BAR_HEIGHT)
    }

    /// The terminal's fit in a compact window of `size`; `None` for a wider
    /// one. Counts the pager's row and the keys whether or not they show, so
    /// the app zoom this decides does not change with the number of panes or
    /// a hardware keyboard.
    pub(crate) fn compact_fit_for(
        &self,
        size: Size,
        insets: &gpui::WindowInsets,
    ) -> Option<TerminalFit> {
        Geometry::new(size, insets).map(|geometry| geometry.fit(true, self.find.is_some(), true))
    }

    pub(crate) fn compact_terminal_fit(&mut self, window: &Window) -> Option<TerminalFit> {
        let geometry = self.compact_geometry(window)?;
        let pager = self.pager();
        let fit = geometry.fit(
            pager.is_some(),
            self.find.is_some(),
            self.compact_keys_shown(),
        );
        // A Core catalog can change on its worker while this frame is drawn.
        self.shell.single_pane.compact.pager = pager;
        Some(fit)
    }

    pub(in crate::shell) fn render_compact_frame(
        &mut self,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(geometry) = self.compact_geometry(window) else {
            return body;
        };
        if self.input_modal() {
            self.shell.single_pane.compact.panel = None;
            self.shell.frame.overflow_open = false;
        }
        // The top bar starts below the top safe area (`compact_geometry`),
        // clear of the status bar, so it keeps only the window controls'
        // clearance; the frame's layout adds the status icons' for a tab row
        // moved up into that band (`layout::top_band`, issue #208).
        let reach = self.platform_window_controls(window);
        let controls = reach.clearance();
        self.record_window_controls(reach, controls);
        self.set_edit_bar_width(Some(geometry.width), window);

        let pager = self.shell.single_pane.compact.pager.take();
        let bar = self.render_compact_header(
            if controls.rail_top > 0.0 {
                controls.header_leading
            } else {
                HEADER_SPACING
            },
            controls.tab_row_trailing.max(HEADER_SPACING),
            cx,
        );
        let withdrawn = self.withdrawn_mod_regions(window);
        let status = self.render_compact_status(geometry.width, &withdrawn, window, cx);
        let panel = match self.shell.single_pane.compact.panel {
            Some(Panel::Sidebar) => {
                Some(self.render_compact_sidebar((geometry.width, geometry.height), cx))
            }
            Some(Panel::Tabs) => {
                let menu = self.render_tab_menu(false, cx);
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .child(self.render_compact_tabs(cx))
                        .children(menu)
                        .into_any_element(),
                )
            }
            None => None,
        };
        let overflow = self.render_overflow_menu_at(Some(TOP_BAR + RULE), cx);
        let pane_controls = self.render_pane_controls(window, cx);
        let mod_windows = self.render_mod_windows(window, cx);
        div()
            .id("shell-compact-frame")
            .debug_selector(|| "shell-compact-frame".into())
            .size_full()
            .pt(px(geometry.top))
            .pl(px(geometry.left))
            .pr(px(geometry.right))
            .pb(px(geometry.bottom))
            .bg(rgb(color::BACKGROUND))
            .text_color(rgb(color::TEXT))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(rule())
                    .children(pager.map(|pager| pager.render(cx)))
                    .children(self.render_find_bar(true, cx))
                    .child(
                        div()
                            .id("shell-terminal")
                            .debug_selector(|| "shell-terminal".into())
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(body)
                            .children(self.render_edit_bar(cx))
                            .children(pane_controls)
                            .children(self.render_size_chip(cx))
                            .children(self.render_url_card(window, cx)),
                    )
                    .children(self.render_qa_strip(cx))
                    .child(rule())
                    .child(status)
                    .children(self.render_compact_keys(cx))
                    .children(panel)
                    .children(self.render_overflow_backdrop(cx))
                    .children(overflow),
            )
            .children(mod_windows)
            .into_any_element()
    }

    fn render_compact_header(
        &self,
        leading: f32,
        trailing: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = self.row_tabs();
        let selected = tabs.iter().position(|(_, _, active)| *active);
        let name = selected.map_or_else(|| "Tabs".to_owned(), |index| tabs[index].1.clone());
        let index = selected.map_or(0, |index| index + 1);
        let count = tabs.len();
        let map = selected.and_then(|index| self.tab_maps().into_iter().nth(index));
        let status = selected
            .and_then(|index| {
                crate::board::snapshot(&self.terminal.live)?
                    .tabs
                    .iter()
                    .find(|tab| tab.tab_id == tabs[index].0)
            })
            .map_or(color::SLATE, |tab| {
                crate::shell::sidebar_status::from_agent_status(tab.agent_status).dot_color()
            });
        let sidebar_open = self.shell.single_pane.compact.panel == Some(Panel::Sidebar);
        let tabs_open = self.shell.single_pane.compact.panel == Some(Panel::Tabs);
        div()
            .id("shell-compact-top-bar")
            .debug_selector(|| "shell-compact-top-bar".into())
            .relative()
            .w_full()
            .h(px(TOP_BAR))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(HEADER_SPACING))
            .pl(px(leading))
            .pr(px(trailing))
            .bg(rgb(color::SURFACE))
            .child(self.header_swipe_layer(None, cx))
            .child(
                Icon::Collapse
                    .button(
                        "shell-compact-menu",
                        if sidebar_open { "Close menu" } else { "Menu" },
                        true,
                    )
                    .aria_expanded(sidebar_open)
                    .relative()
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::COMPACT_MENU,
                        "Compact menu",
                    ))
                    .when(sidebar_open, |button| button.bg(rgb(color::RAISED)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_compact_panel(Panel::Sidebar);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("shell-compact-tab-switcher")
                    .debug_selector(|| "shell-compact-tab-switcher".into())
                    .role(Role::Button)
                    .aria_expanded(tabs_open)
                    .aria_label(format!("Switch tabs, {name}, tab {index} of {count}"))
                    .flex_1()
                    .min_w_0()
                    .h(px(metric::TOUCH))
                    .flex()
                    .items_center()
                    .gap(px(SWITCHER_GAP))
                    .px(px(HEADER_SPACING))
                    .rounded(radius::of(radius::CONTROL))
                    .child(dot(status))
                    .children(map.map(|map| self.compact_map_button(&map, cx)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(weight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(format!("{index}/{count}")),
                    )
                    .child(Icon::Down.draw(color::MUTED))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if count != 0 {
                            this.toggle_compact_panel(Panel::Tabs);
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id("shell-compact-more-actions")
                    .debug_selector(|| "shell-compact-more-actions".into())
                    .role(Role::Button)
                    .aria_label("More actions")
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(metric::TOUCH))
                    .rounded(radius::of(radius::CONTROL))
                    .child(TabIcon::More.muted())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.single_pane.compact.panel = None;
                        this.shell.frame.overflow_open ^= true;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_compact_status(
        &mut self,
        width: f32,
        withdrawn: &[layout::Region],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.chrome_state();
        self.observe_disconnect(state.connected, cx);
        let (line, accessibility_label) = self.compact_status_labels(&state);
        // Issue 1168: Enter and the arrows beside the key row, which has the
        // keys that a person put on it and may be scrolled away.
        let row = &self.shell.frame.key_rows;
        let row = row.entries(key_rows::Surface::Compact, key_rows::Zone::Keys);
        let room = compact_quick_room(width, state.connected) - self.swipe_chip_room(true);
        let quick_keys = self.quick_keys_now(room, &row, window);
        div()
            .id("shell-compact-status")
            .aria_label(accessibility_label)
            .h(px(STATUS_BAR_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(metric::GAP))
            .px(px(metric::INSET))
            .bg(rgb(color::SURFACE))
            .child(dot(if state.connected {
                color::GREEN
            } else {
                color::RED
            }))
            .child(div().min_w_0().flex_1().truncate().child(line))
            .children(self.render_prefix_chip())
            .children(self.render_swipe_chip(true, cx))
            .children(self.render_mods_status(withdrawn, cx))
            .children(state.connected.then(|| self.compose_button(true, cx)))
            .children(self.render_quick_keys(&quick_keys, cx))
            .into_any_element()
    }

    fn compact_status_labels(&self, state: &ChromeState) -> (String, String) {
        let model = self.current_status_bar_model(state);
        (status_line(&model), model.accessibility_label)
    }

    /// As in the regular layout, a hardware keyboard has the keys itself, and
    /// a short window needs the row for the terminal.
    fn compact_keys_shown(&self) -> bool {
        !self.hardware_keyboard_attached()
    }

    fn render_compact_keys(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.compact_keys_shown().then(|| self.compact_keys(cx))
    }

    fn compact_keys(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_none()
            .h(px(ROW_HEIGHT))
            .overflow_hidden()
            .border_t_1()
            .border_color(rgb(color::RAISED))
            .bg(rgb(color::SURFACE))
            .child(crate::shell::key_band::render_key_row(self, None, cx))
            .into_any_element()
    }

    pub(crate) fn compact_active(&self) -> bool {
        self.shell.single_pane.compact.active
    }

    /// Command-B in a compact window: the drawer, as its menu button; false
    /// in a wider one.
    pub(crate) fn toggle_compact_sidebar(&mut self) -> bool {
        let compact = self.shell.single_pane.compact.active;
        if compact {
            self.toggle_compact_panel(Panel::Sidebar);
        }
        compact
    }

    /// The drawer or the tab list covers the terminal.
    pub(crate) fn compact_panel_open(&self) -> bool {
        self.shell.single_pane.compact.panel.is_some()
    }

    /// Closes what lies over the terminal, a drawer, the tab list and every
    /// open menu, for a tap elsewhere that chose an agent.
    /// A panel in which a name is being typed stays, so the name is not lost.
    pub(crate) fn show_only_terminal(&mut self) {
        if !self.rename_open() {
            self.close_list_over_terminal();
        }
        self.shell.frame.overflow_open = false;
        self.shell.shortcuts.space_picker_open = false;
        self.shell.rename.tab_menu = None;
        self.dismiss_rail_menu();
        self.shell.sidebar.dismiss_menus();
    }

    fn toggle_compact_panel(&mut self, panel: Panel) {
        self.shell.frame.overflow_open = false;
        let state = &mut self.shell.single_pane.compact;
        state.panel = (state.panel != Some(panel)).then_some(panel);
        if state.panel == Some(Panel::Tabs)
            && let Some(row) = self.row_tabs().iter().position(|(_, _, active)| *active)
        {
            self.shell.single_pane.compact.reveal.ask(row);
        }
    }

    /// Closes the drawer or the tab list after a tap in it went elsewhere.
    pub(crate) fn close_compact_panel(&mut self) {
        self.shell.single_pane.compact.panel = None;
    }

    fn dismiss_compact_panel(
        &mut self,
        _: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shell.single_pane.compact.panel = None;
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn compact_backdrop(&self, scrim: bool, cx: &Context<Self>) -> AnyElement {
        div()
            .id("shell-compact-backdrop")
            .debug_selector(|| "shell-compact-backdrop".into())
            .absolute()
            .inset_0()
            .role(Role::Button)
            .aria_label("Close menu")
            .occlude()
            .when(scrim, |view| {
                view.bg(gpui::Rgba::from(crate::shell::style::tint::SHEET_SCRIM))
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::dismiss_compact_panel))
            .into_any_element()
    }
}

fn rule() -> gpui::Div {
    div()
        .flex_none()
        .w_full()
        .h(px(RULE))
        .bg(rgb(color::RAISED))
}

fn dot(ink: u32) -> gpui::Div {
    div()
        .flex_none()
        .size(px(metric::SMALL_DOT))
        .rounded_full()
        .bg(rgb(ink))
}

#[cfg(test)]
mod tests;
