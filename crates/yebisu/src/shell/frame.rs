//! L2a: the two-column frame. Owner: L2a (docs/layout-contracts.md).
//!
//! Left: the sidebar column (header with the toggle, L3's list or the legacy
//! board, L2b's footer; L4's rail when L0 collapses it). Right: the terminal
//! column (tab row, find bar, terminal, L5 edit bar, L2b QA strip, status
//! bar). L0 `layout::compute` decides every size; the frame only places the
//! slots in that order. The legacy toolbar and bands stay inside the
//! terminal body until L2b retires them (plan v2 5.1 rule 1).
use super::list_window::ListView;
use super::{ChromeState, HerdrKind, fit, key_band, rail::SidebarMode, style::color};
use crate::{
    app::Smoke,
    layout::{self, ControlsReach, Insets, Layout, RULE, Rect, SidebarSide, Size},
};
use gpui::{AnyElement, Context, Window, div, prelude::*, px, rgb};

/// L2a's view state.
#[derive(Debug, Default)]
pub(crate) struct FrameState {
    /// The tab row's ... menu is open.
    pub(crate) overflow_open: bool,
    pub(crate) key_band: key_band::State,
    /// The keys on each surface, and the custom keys; the settings store
    /// has the file (`settings::key_rows`).
    pub(crate) key_rows: std::sync::Arc<yebisu_parity::key_rows::KeyRows>,
    /// The keyboard bar's last buttons and its press reader (#229).
    pub(crate) key_bar: key_band::sync::BarSync,
    /// A finger on the status bar's arrow key (issue 2082).
    pub(crate) quick: key_band::quick::QuickState,
    /// A finger's swipe on the terminal is an arrow key (`swipe.rs`).
    pub(crate) swipe_arrows: bool,
    /// L0 collapsed the sidebar in the last frame. `board_in_band` reads it
    /// before the body is built, so the board moves in the same frame as the
    /// body; only a resize across the collapse width takes one more frame.
    pub(crate) sidebar_collapsed: bool,
    /// The window-bounds observer that keeps `sidebar_collapsed` current
    /// before each resize redraw is registered.
    pub(crate) observing_bounds: bool,
    /// Withdrawn mod regions in the last layout (L9's Mods item).
    pub(crate) withdrawn: usize,
}

/// Where the frame puts each slot, from L0's layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameGeometry {
    /// `None` while the sidebar column draws nothing.
    pub(crate) sidebar: Option<Rect>,
    pub(crate) tab_row: Rect,
    pub(crate) find_bar: Rect,
    /// The rect the terminal receives; `None` when L0 says too small.
    pub(crate) terminal: Option<Rect>,
    pub(crate) qa_strip: Rect,
    pub(crate) status_bar: Rect,
}

/// L0's input for the frame: the window, its safe area and keyboard, and the
/// find bar. Mod regions are empty until the mod runtime lands.
pub(crate) fn frame_input(window: Size, insets: Insets, find_bar_open: bool) -> layout::Input {
    layout::Input {
        window,
        insets,
        find_bar_open,
        pane_count: 1,
        ..layout::Input::default()
    }
}

/// The frame's rects. With the sidebar column empty (hidden by the user, or
/// collapsed with no rail yet) the terminal column takes its width too.
pub(crate) fn frame_geometry(layout: &Layout, sidebar_drawn: bool) -> FrameGeometry {
    let (before, after) = if sidebar_drawn {
        (0.0, 0.0)
    } else {
        (
            (layout.tab_row.x - layout.sidebar.x).max(0.0),
            (layout.sidebar.right() - layout.tab_row.right()).max(0.0),
        )
    };
    let widen = |rect: Rect| {
        let width = rect.width + before + after;
        Rect::new(rect.x - before, rect.y, width, rect.height)
    };
    FrameGeometry {
        sidebar: sidebar_drawn.then_some(layout.sidebar),
        tab_row: widen(layout.tab_row),
        find_bar: widen(layout.find_bar),
        terminal: layout.terminal.rect().map(widen),
        qa_strip: widen(layout.qa_strip),
        status_bar: widen(layout.status_bar),
    }
}

/// The terminal column's slots, top to bottom (find bar at the top, q8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColumnSlot {
    TabRow,
    FindBar,
    Terminal,
    EditBar,
    QaStrip,
    StatusBar,
}

pub(crate) const COLUMN_ORDER: [ColumnSlot; 6] = [
    ColumnSlot::TabRow,
    ColumnSlot::FindBar,
    ColumnSlot::Terminal,
    ColumnSlot::EditBar,
    ColumnSlot::QaStrip,
    ColumnSlot::StatusBar,
];

fn rule() -> gpui::Div {
    div()
        .flex_none()
        .w_full()
        .h(px(RULE))
        .bg(rgb(color::RAISED))
}

impl Smoke {
    /// The chrome state the entry-point model and the status bar read.
    pub(crate) fn chrome_state(&self) -> ChromeState {
        let core = self.terminal.core_mode;
        let connected = self.terminal.live.connected;
        // A started Herdr 2 worker is not a connection: it may still be
        // dialing, or it may have failed and left its reason in `live`.
        let connecting = core
            && !connected
            && self
                .terminal
                .core
                .as_ref()
                .is_some_and(|session| !session.finished());
        // A Herdr 1 link dialed again after Background, under the frame it
        // last showed, until its reader ends (a failed dial ends it too).
        let connecting = connecting
            || (!core
                && !connected
                && self.terminal.retains_frame()
                && !self.terminal.reconnect.suspended
                && !self
                    .terminal
                    .link
                    .drained
                    .load(std::sync::atomic::Ordering::Acquire));
        ChromeState {
            kind: if core {
                HerdrKind::Herdr2
            } else {
                HerdrKind::Herdr1
            },
            connected,
            connecting,
            herdr2_document: core && self.doc_names().is_some(),
            selecting: self.handoff.select_mode || self.handoff.selection.is_some(),
            quotes: self.offers_quote(),
            sheet_open: self.settings_modal,
            find_available: crate::find_view::available(&self.terminal),
            // The rail is on screen when the user chose it or the width forces it.
            sidebar_hidden: self.actions.board_hidden || self.shell.frame.sidebar_collapsed,
            // A compact window has its drawer instead of a rail.
            sidebar_forced: self.sidebar_forced_rail() && !self.compact_active(),
            host_selected: !self.terminal.reconnect.target.is_empty(),
        }
    }

    pub(super) fn frame_layout(&self, window: &Window) -> Layout {
        let viewport = window.viewport_size();
        let size = Size::new(f32::from(viewport.width), f32::from(viewport.height));
        self.layout_for(
            size,
            &self.platform_insets(window),
            self.platform_window_controls(window),
            self.platform_window_fills_screen(window),
        )
    }

    /// The in-app band's height now: the thin pager-only band above a
    /// docked software keyboard (owner, 2026-11-26). The keys are on the
    /// keyboard's accessory row or its bar (#276 layout D), which take the
    /// keyboard's bottom inset; no keyboard gets an in-app key band. None
    /// while a native field (the search panel's or the rename field) owns
    /// the keyboard.
    pub(in crate::shell) fn key_band_now(
        &self,
        size: Size,
        ime: &gpui::Edges<gpui::Pixels>,
    ) -> f32 {
        match self.key_surface(size, ime) {
            key_band::bar::Surface::Bar => self.pager_band_now(size, ime),
            key_band::bar::Surface::None => 0.0,
        }
    }

    /// Whether a docked software keyboard limits space so that one pane
    /// shows at a time: it is docked and its own bar has the keys.
    pub(in crate::shell) fn pager_keyboard_now(
        &self,
        size: Size,
        ime: &gpui::Edges<gpui::Pixels>,
    ) -> bool {
        fit::software_keyboard_docked(size, ime, self.text_scale.in_force)
            && self.key_surface(size, ime) == key_band::bar::Surface::Bar
    }

    /// The pager-only band's height: above such a keyboard
    /// (`pager_keyboard_now`), and only with two or more panes to page
    /// through; with one the terminal keeps the band's 52 pt (owner
    /// decision 2026-11-29).
    pub(in crate::shell) fn pager_band_now(
        &self,
        size: Size,
        ime: &gpui::Edges<gpui::Pixels>,
    ) -> f32 {
        if self.pager_keyboard_now(size, ime) && self.pager_has_pages() {
            key_band::PAGER_HEIGHT
        } else {
            0.0
        }
    }

    /// A latch applies while its keys show, on the keyboard's bar or the band.
    pub(crate) fn key_band_can_apply(&self, window: &Window) -> bool {
        self.shell.frame.key_band.is_armed()
            && self.key_surface_now(window) != key_band::bar::Surface::None
    }

    /// `frame_layout` for a window `size` with the platform's `platform`
    /// insets (safe area and keyboard), the reach of its window `controls`
    /// past the safe area (all zero without controls), and whether it
    /// `fills_screen` (herdr-uikit `window_fills_screen`).
    pub(crate) fn layout_for(
        &self,
        size: Size,
        platform: &gpui::WindowInsets,
        controls: ControlsReach,
        fills_screen: bool,
    ) -> Layout {
        let scale = self.text_scale.in_force;
        self.layout_at(size, platform, controls, fills_screen, scale)
    }

    /// `layout_for` at the content scale `scale`, whose GPUI pixels every
    /// length is in (`text_scale.rs` asks for sizes not yet in force).
    pub(crate) fn layout_at(
        &self,
        size: Size,
        platform: &gpui::WindowInsets,
        controls: ControlsReach,
        fills_screen: bool,
        scale: f32,
    ) -> Layout {
        let safe = platform.safe_area;
        // An iPad window showing its window controls; never full screen
        // (no controls) or a Mac (traffic lights, whose own rules apply).
        // A window filling its screen is not one either, even with its
        // controls (#221, owner decision 2026-11-26): herdr-uikit hides the
        // status bar there, and the top row keeps to the safe area UIKit
        // reports, below the status bar if UIKit still shows it.
        let windowed = !fills_screen
            && !self.platform_traffic_lights_over_content()
            && controls.clearance().shows_controls();
        let reported_top = f32::from(safe.top);
        let top = layout::top_band(reported_top, windowed, scale);
        let in_band = self.layout_in_band(size, platform, controls, windowed, top);
        if top.status_icons <= 0.0 {
            return in_band;
        }
        // Issue #209 (owner decision A, 2026-11-26): a row too short beside
        // the status icons for the switcher's full width, a tab, + and the
        // pinned buttons stays below the band, as the compact bar does
        // (#208), when that gives it more room.
        let switcher =
            !self.terminal.core_mode && (self.actions.board_hidden || in_band.sidebar_collapsed);
        let content = |layout: &Layout| {
            let leading = layout.right_sidebar.tab_row_leading;
            layout.tab_row.width - layout.controls.tab_row_trailing - leading
        };
        if content(&in_band) >= super::tab_row::tab_row_min_content(switcher) {
            return in_band;
        }
        let below = self.layout_in_band(
            size,
            platform,
            controls,
            windowed,
            layout::top_band(reported_top, false, scale),
        );
        if content(&below) > content(&in_band) {
            below
        } else {
            in_band
        }
    }

    /// `layout_for` with the top row at `top`: in the band (`top_band`) or
    /// below it.
    fn layout_in_band(
        &self,
        size: Size,
        platform: &gpui::WindowInsets,
        controls: ControlsReach,
        windowed: bool,
        top: layout::TopBand,
    ) -> Layout {
        let safe = platform.safe_area;
        let insets = Insets {
            safe_top: top.safe_top,
            safe_left: f32::from(safe.left),
            safe_right: f32::from(safe.right),
            safe_bottom: layout::bottom_band(f32::from(safe.bottom), windowed),
            // L9: only a keyboard docked along the bottom edge is an inset; a
            // floating one (or a smaller visual viewport) never resizes the
            // terminal.
            keyboard: fit::docked_keyboard_height(size, fit::ime_keyboard(size, &platform.ime)),
            window_controls: controls,
            status_icons: top.status_icons,
        };
        let input = layout::Input {
            // Command-B and the rail's button collapse to 72 at any width (L4).
            sidebar_rail: self.sidebar_user_mode() == SidebarMode::Rail,
            sidebar_side: self.look.sidebar_side,
            // L9: the requested mod regions, size 0 once the line has been
            // down for 30 s.
            regions: self.requested_mod_regions(self.fit_now()),
            ..frame_input(size, insets, self.find.is_some())
        };
        let band = self.key_band_now(size, &platform.ime);
        if band <= 0.0 {
            layout::compute(&input)
        } else {
            // The pager band above a docked keyboard gives way to the
            // terminal's minimum (#265).
            layout::compute_with_pager_band(&input, band)
        }
    }

    /// Wraps the terminal screen built by `render_terminal` in the frame:
    /// sidebar column (L3 list or the board, L2b footer, L4 rail), tab row,
    /// find bar, terminal column, L5 edit bar, L2b QA strip, status bar.
    pub(crate) fn shell_frame(
        &mut self,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Before any element: the rename field follows its anchor (B-5).
        self.rename_frame_tick(window, cx);
        // #238 E-1 spike: the QA fixture for M2, read once.
        self.mod_view_tick(cx);
        if self.compact_window_at(window) {
            self.shell.inbox.close_drawer();
            return self.render_compact_frame(body, window, cx);
        }
        let layout = self.frame_layout(window);
        self.shell.frame.withdrawn = layout.withdrawn.len();
        self.record_window_controls(self.platform_window_controls(window), layout.controls);
        self.record_window_fill(
            self.platform_window_fills_screen(window),
            f32::from(self.platform_insets(window).safe_area.top),
        );
        self.observe_frame_bounds(window, cx);
        if self.shell.frame.sidebar_collapsed != layout.sidebar_collapsed {
            self.shell.frame.sidebar_collapsed = layout.sidebar_collapsed;
            // A notify inside render does not draw again by itself; defer it
            // so the corrected frame follows in the same effect cycle.
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
        let sidebar = self.render_sidebar_column(&layout, cx);
        let geometry = frame_geometry(&layout, sidebar.is_some());
        let sidebar_side = self.look.sidebar_side;
        let tab_row_leading = match sidebar_side {
            SidebarSide::Left => layout.controls.tab_row_leading(
                self.platform_traffic_lights_over_content(),
                layout.sidebar.x,
                geometry.tab_row.x,
            ),
            SidebarSide::Right => layout.right_sidebar.tab_row_leading,
        };
        let mut body = Some(body);
        // The tab row and the status bar span the mod dock too; everything
        // between them stops at its edge, so the terminal measures, draws and
        // hit-tests only what the dock leaves (issue 1809).
        let beside_dock = geometry.find_bar.width;
        // The bar fits the terminal column it floats over (L5 N-3).
        self.set_edit_bar_width(Some(beside_dock), window);
        let mut column = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(px(geometry.tab_row.width))
            .min_w_0();
        for slot in COLUMN_ORDER {
            column = match slot {
                ColumnSlot::TabRow => column
                    .children(self.render_tab_row(
                        tab_row_leading,
                        layout.controls.tab_row_trailing,
                        geometry.tab_row.width,
                        window,
                        cx,
                    ))
                    .child(rule()),
                ColumnSlot::FindBar => column.children(
                    self.render_find_bar(false, cx)
                        .map(|bar| div().flex_none().w(px(beside_dock)).child(bar)),
                ),
                // The edit bar is absolute (edit_bar.rs): placed inside the
                // relative terminal slot it floats over the terminal's top
                // edge, never over the tab row above it (review SF-1).
                ColumnSlot::Terminal => column.child(
                    div()
                        .id("shell-terminal")
                        .debug_selector(|| "shell-terminal".into())
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w(px(beside_dock))
                        .children(body.take())
                        .children(self.render_edit_bar(cx))
                        .children(self.render_pane_controls(window, cx))
                        .children(self.render_size_chip(cx))
                        .children(self.render_url_card(window, cx)),
                ),
                ColumnSlot::EditBar => column,
                ColumnSlot::QaStrip => column.children(
                    self.render_qa_strip(cx)
                        .map(|strip| div().flex_none().w(px(beside_dock)).child(strip)),
                ),
                ColumnSlot::StatusBar => column
                    .child(rule())
                    .children(self.render_status_bar(window, cx)),
            };
        }
        let column = column
            .children(self.render_overflow_backdrop(cx))
            .children(self.render_overflow_menu(cx));
        let columns = div()
            .flex()
            .when(sidebar_side == SidebarSide::Right, |row| {
                row.flex_row_reverse()
            })
            .flex_1()
            .min_h_0()
            .pt(px(layout.tab_row.y))
            .pl(px(layout.sidebar.x.min(layout.tab_row.x)))
            .pr(px((f32::from(window.viewport_size().width)
                - layout.tab_row.right().max(layout.sidebar.right()))
            .max(0.0)))
            .when_some(sidebar, |view, sidebar| {
                view.child(sidebar).child(
                    div()
                        .flex_none()
                        .h_full()
                        .w(px(RULE))
                        .bg(rgb(color::RAISED)),
                )
            })
            .child(column);
        if self.key_surface_now(window) == key_band::bar::Surface::None {
            self.shell.frame.key_band.clear();
        }
        // #238 E-1 spike: the mod scene at L0's M2 rectangle.
        let dock = self.render_mod_dock(layout.m2, cx);
        let inbox = self.render_inbox_drawer(&layout, window, cx);
        let mod_windows = self.render_mod_windows(window, cx);
        let drawer = self.render_sidebar_drawer(&layout, window, cx);
        div()
            .id("shell-frame")
            .size_full()
            .flex()
            .flex_col()
            .pb(px(window_bottom_inset(&layout, window)))
            .bg(rgb(color::BACKGROUND))
            .text_color(rgb(color::TEXT))
            .relative()
            .child(columns)
            .children(dock)
            .children(inbox)
            .when_some(layout.key_band, |frame, band| {
                let pager = self.render_pane_pager(cx);
                frame.child(key_band::render_pager_band(band.height, pager))
            })
            .children(mod_windows)
            .children(drawer)
            .into_any_element()
    }

    /// Keeps `sidebar_collapsed` current when the window resizes, before the
    /// redraw, so `board_in_band` is right in the first frame at a new size.
    fn observe_frame_bounds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell.frame.observing_bounds {
            return;
        }
        self.shell.frame.observing_bounds = true;
        cx.observe_window_bounds(window, |this, window, cx| {
            this.read_content_scale(window);
            let collapsed = this.frame_layout(window).sidebar_collapsed;
            if this.shell.frame.sidebar_collapsed != collapsed {
                this.shell.frame.sidebar_collapsed = collapsed;
                cx.notify();
            }
        })
        .detach();
    }

    /// The sidebar column, or `None` when it draws nothing.
    pub(in crate::shell) fn render_sidebar_column(
        &mut self,
        layout: &Layout,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if layout.sidebar_collapsed {
            return self.render_rail(layout.controls.rail_top, cx).map(|rail| {
                div()
                    .flex_none()
                    .h_full()
                    .w(px(layout.sidebar.width))
                    .child(rail)
                    .into_any_element()
            });
        }
        // One handle for the list: a rename scrolls its row into view through
        // it (issue #143 B-5) and the thumb reads its offset (issue #137).
        self.shell
            .indicators
            .sidebar
            .share(&self.shell.rename.sidebar_scroll);
        let list = ListView::new(&self.shell.rename.sidebar_scroll, layout.sidebar.height);
        let list = self.render_sidebar_list(list, cx);
        Some(
            div()
                .id("shell-sidebar")
                .flex_none()
                .h_full()
                .w(px(layout.sidebar.width))
                .flex()
                .flex_col()
                .bg(rgb(color::SURFACE))
                .child(
                    div()
                        .flex_none()
                        .pr(px(layout.right_sidebar.header_trailing))
                        .child(self.render_sidebar_header(layout.controls.header_leading, cx)),
                )
                .child(self.render_sidebar_switch(cx))
                .child(
                    div()
                        .id("shell-sidebar-list")
                        .debug_selector(|| "shell-sidebar-list".into())
                        .flex_1()
                        .min_h_0()
                        // A rename's row scrolls into view (issue #143 B-5).
                        // A sideways swipe on a row must not scroll the list.
                        .restrict_scroll_to_axis()
                        .overflow_y_scroll()
                        .track_scroll(&self.shell.rename.sidebar_scroll)
                        // A sideways swipe on a row is the row's own.
                        .restrict_scroll_to_axis()
                        .on_scroll(cx.listener(|this, event, window, cx| {
                            this.pull_sidebar(event, false, window, cx);
                        }))
                        .children(self.render_pull_hint())
                        .child(list)
                        .child(self.shell.indicators.sidebar.thumb()),
                )
                .children(self.render_sidebar_footer(cx))
                .into_any_element(),
        )
    }

    /// Whether the legacy board stays in the terminal screen's band list.
    /// False: the sidebar column hosts it when expanded and the rail lists the
    /// same hosts and spaces when collapsed.
    pub(crate) fn board_in_band(&self) -> bool {
        false
    }
}

/// Space below the last rendered slot, excluding the key band's own height.
fn window_bottom_inset(layout: &Layout, window: &Window) -> f32 {
    let height = f32::from(window.viewport_size().height);
    let bottom = layout.key_band.unwrap_or(layout.status_bar).bottom();
    (height - bottom).max(0.0)
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "frame_overlay_tests.rs"]
mod overlay_tests;

#[cfg(test)]
#[path = "frame_controls_tests.rs"]
mod controls_tests;

#[cfg(test)]
#[path = "frame_traffic_lights_tests.rs"]
mod traffic_lights_tests;

#[cfg(test)]
#[path = "frame_top_band_tests.rs"]
mod top_band_tests;

#[cfg(test)]
#[path = "frame_bottom_band_tests.rs"]
mod bottom_band_tests;

#[cfg(test)]
#[path = "frame_hidden_sidebar_tests.rs"]
mod hidden_sidebar_tests;

#[cfg(test)]
#[path = "frame_trailing_clearance_tests.rs"]
mod trailing_clearance_tests;

#[cfg(test)]
#[path = "frame_fill_screen_tests.rs"]
mod fill_screen_tests;

#[cfg(test)]
#[path = "frame_reconnecting_tests.rs"]
mod reconnecting_tests;

#[cfg(test)]
#[path = "frame_right_sidebar_tests.rs"]
mod right_sidebar_tests;
