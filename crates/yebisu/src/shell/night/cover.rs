//! The frame of the night screens: the part of the window that nothing
//! covers, the header with the way back, and the keys they share.
use super::{
    Above, Screen,
    parts::{self, Glyph},
};
use crate::{
    app::Smoke,
    layout::Size,
    qa_ax::ids,
    shell::{
        fit::{docked_keyboard_height, ime_keyboard},
        style::{color, metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Bounds, Context, Div, KeyDownEvent, KeyUpEvent, MouseDownEvent, Pixels, Role,
    ScrollEvent, ScrollHandle, SharedString, TouchDragEvent, Window, canvas, div, point,
    prelude::*, px, rgb, size,
};
use std::{cell::Cell, rc::Rc};

const TERMINAL: &str = "Terminal";
/// From this width on a screen has a second column.
const TWO_COLUMNS: f32 = 1000.;
/// Below this width words give way to icons, and what stood side by side
/// stands one below the other. The terminal's own compact layout begins much
/// narrower, for it needs no room for words (`layout::compact_window`).
const COMPACT: f32 = 600.;

/// How far a key scrolls what a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Home,
    End,
    PageUp,
    PageDown,
    /// By so many points.
    By(i16),
}

impl Way {
    pub(super) fn of(key: &str) -> Option<Self> {
        Some(match key {
            "home" => Self::Home,
            "end" => Self::End,
            "pageup" => Self::PageUp,
            "pagedown" | "space" => Self::PageDown,
            _ => return None,
        })
    }
}

/// Scrolls a column. False when it was at that end already.
pub(super) fn scroll_by(handle: &ScrollHandle, way: Way) -> bool {
    let (offset, most) = (handle.offset(), handle.max_offset().y.abs());
    // What was at the edge stays in sight.
    let page = handle.bounds().size.height * 0.85;
    let y = match way {
        Way::Home => px(0.),
        Way::End => -most,
        Way::PageUp => offset.y + page,
        Way::PageDown => offset.y - page,
        Way::By(points) => offset.y - px(f32::from(points)),
    };
    let y = y.clamp(-most, px(0.));
    handle.set_offset(point(offset.x, y));
    y != offset.y
}

/// Lies in a row that was chosen with a key, and brings it into view once.
pub(super) fn in_view(handle: ScrollHandle, reveal: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if !reveal.take() {
                return;
            }
            let (view, offset) = (handle.bounds(), handle.offset());
            let edge = px(metric::TOUCH);
            let above = view.top() + edge - bounds.top();
            let below = bounds.bottom() + edge - view.bottom();
            let y = if above > px(0.) {
                offset.y + above
            } else if below > px(0.) {
                offset.y - below
            } else {
                return;
            };
            let most = handle.max_offset().y.abs();
            handle.set_offset(point(offset.x, y.clamp(-most, px(0.))));
            window.request_animation_frame();
        },
        |_, (), _, _| (),
    )
    .absolute()
    .size_full()
}

/// Where a screen draws in this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    /// The window without its safe area and the docked keyboard.
    pub(super) bounds: Bounds<Pixels>,
    pub(super) compact: bool,
}

impl Area {
    pub(super) fn wide(self) -> bool {
        f32::from(self.bounds.size.width) >= TWO_COLUMNS
    }

    /// The space between a screen's content and the window's side.
    pub(super) fn side(self) -> f32 {
        if self.compact {
            metric::INSET
        } else {
            metric::SIDE
        }
    }

    pub(super) fn header(self) -> f32 {
        if self.compact {
            // Its buttons and the line below them.
            metric::TOUCH + metric::LINE
        } else {
            metric::SHEET_HEADER
        }
    }
}

impl Smoke {
    /// A keyboard that floats covers a part of the screen and moves nothing.
    pub(super) fn night_area(&self, window: &Window) -> Area {
        let insets = self.platform_insets(window);
        let viewport = window.viewport_size();
        let whole = Size::new(viewport.width.into(), viewport.height.into());
        let keyboard = docked_keyboard_height(whole, ime_keyboard(whole, &insets.ime));
        let safe = insets.safe_area;
        let left = safe.left.max(px(0.));
        let top = safe.top.max(px(0.));
        let width = (viewport.width - left - safe.right.max(px(0.))).max(px(0.));
        let bottom = safe.bottom.max(px(keyboard));
        let height = (viewport.height - top - bottom).max(px(0.));
        Area {
            bounds: Bounds::new(point(left, top), size(width, height)),
            compact: width < px(COMPACT),
        }
    }

    /// The way to the recordings from the screen without a terminal.
    pub(crate) fn night_button(&self, screen: Screen, cx: &mut Context<Self>) -> AnyElement {
        let (id, mark) = match screen {
            Screen::Report => (
                "first-run-night-report",
                crate::qa_ax::mark(ids::FIRST_RUN_NIGHT_REPORT, screen.label()),
            ),
            Screen::Search => (
                "first-run-search-everything",
                crate::qa_ax::mark(ids::FIRST_RUN_SEARCH_EVERYTHING, screen.label()),
            ),
        };
        parts::button(id, screen.label(), color::TEXT)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_night(screen, window, cx);
            }))
            .children(mark)
            .into_any_element()
    }

    /// A layer without a size that sees every touch in the window before it is
    /// handled, for "Last night" ([`super::period::Use`]).
    pub(crate) fn watch_use(&self) -> impl IntoElement + use<> {
        let used = Rc::clone(&self.shell.night.used);
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let pressed = Rc::clone(&used);
                window.on_mouse_event(move |_: &MouseDownEvent, _, _, _| pressed.set(true));
                let dragged = Rc::clone(&used);
                window.on_mouse_event(move |_: &TouchDragEvent, _, _, _| dragged.set(true));
                window.on_mouse_event(move |_: &ScrollEvent, _, _, _| used.set(true));
            },
        )
        .absolute()
        .size_0()
    }

    /// The open night screen, or `None` while the terminal is shown.
    pub(crate) fn render_night(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let screen = self.shell.night.open?;
        self.keep_night_focus(window, cx);
        let focus = self
            .shell
            .night
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        // A press beside the search field leaves it the keys: what is typed
        // next goes on in the field.
        let typing = self.shell.night.typing();
        let area = self.night_area(window);
        let header = self.night_header(screen, area, window, cx);
        let body = match (&self.shell.night.above, screen) {
            (Some(Above::Player(_)), _) => self.render_player(area, window, cx),
            (Some(Above::Text(_)), _) => self.render_text(area, cx),
            (None, Screen::Report) => self.render_report(area, cx),
            (None, Screen::Search) => self.render_search(area, cx),
        };
        Some(
            div()
                .id("night")
                .debug_selector(|| "night".into())
                .relative()
                .size_full()
                .bg(rgb(color::BACKGROUND))
                .text_color(rgb(color::TEXT))
                .when(!typing, |night| night.track_focus(&focus))
                .on_key_down(cx.listener(Self::night_key_down))
                .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                    this.actions.consumed.remove(&event.keystroke.key);
                }))
                .child(
                    div()
                        .absolute()
                        .left(area.bounds.left())
                        .top(area.bounds.top())
                        .w(area.bounds.size.width)
                        .h(area.bounds.size.height)
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(div().flex_1().min_h_0().flex().flex_col().child(body)),
                )
                .into_any_element(),
        )
    }

    fn night_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        // ⌘ keys are the app's and the system's, and the search field reads
        // its own: a key taken here would never become text.
        if modifiers.platform || self.shell.night.typing() {
            return;
        }
        self.actions.consumed.insert(event.keystroke.key.clone());
        cx.stop_propagation();
        window.prevent_default();
        if key == "escape" {
            if !event.is_held && !self.close_player_card(cx) {
                self.night_back(window, cx);
            }
        } else if !modifiers.control && !modifiers.alt {
            match (&self.shell.night.above, self.shell.night.open) {
                (Some(Above::Player(_)), _) => self.player_key(key, event.is_held, cx),
                (Some(Above::Text(_)), _) => self.text_key(key, cx),
                (None, Some(Screen::Report)) => self.report_key(key, window, cx),
                (None, _) => {}
            }
        }
    }

    fn night_header(
        &mut self,
        screen: Screen,
        area: Area,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let clearance = self.platform_window_controls(window).clearance();
        let leading = if clearance.rail_top > 0. {
            clearance.header_leading.max(metric::SMALL_INSET)
        } else {
            metric::SMALL_INSET
        };
        let trailing = clearance.tab_row_trailing.max(metric::SMALL_INSET);
        let back_to = match (&self.shell.night.above, screen) {
            (None, _) => TERMINAL,
            (Some(_), screen) => screen.label(),
        };
        let above = self.shell.night.above.is_some();
        let back = parts::control("night-back", format!("Back to {back_to}"))
            .debug_selector(|| "night-back".into())
            .text_color(rgb(color::ACCENT))
            .child(Glyph::Back.draw(color::ACCENT))
            .when(!area.compact, |back| {
                back.pr(px(metric::SMALL_INSET))
                    .child(div().whitespace_nowrap().child(back_to))
            })
            .on_click(cx.listener(|this, _, window, cx| this.night_back(window, cx)))
            .children(crate::qa_ax::mark(ids::NIGHT_BACK, "Back"));
        let (middle, right) = match &self.shell.night.above {
            Some(Above::Player(_)) => self.player_title(area, cx),
            Some(Above::Text(text)) => (title(text.title(), text.detail()), None),
            None => (
                night_segments(screen, area.compact, cx).into_any_element(),
                (screen == Screen::Report).then(|| self.report_refresh(cx)),
            ),
        };
        div()
            .id("night-header")
            .debug_selector(|| "night-header".into())
            .h(px(area.header()))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .pl(px(leading))
            .pr(px(trailing))
            .bg(rgb(color::SURFACE))
            .border_b_1()
            .border_color(rgb(color::RAISED))
            .child(back)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(!above, |middle| middle.justify_center())
                    .child(middle),
            )
            .child(
                // As wide as the way back, so the middle is in the middle.
                div()
                    .min_w(px(metric::TOUCH))
                    .when(!area.compact && !above, |end| {
                        end.w(px(crate::shell::forward_sheet::CLOSE_WIDTH))
                    })
                    .flex()
                    .justify_end()
                    .children(right),
            )
            .into_any_element()
    }
}

/// The name of a recording and what is known about it.
pub(super) fn title(name: impl Into<SharedString>, detail: impl Into<SharedString>) -> AnyElement {
    let detail = detail.into();
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(
            div()
                .id("night-title")
                .role(Role::Heading)
                .truncate()
                .text_points(text::SHEET_TITLE)
                .font_weight(weight::SEMIBOLD)
                .child(name.into()),
        )
        .when(!detail.is_empty(), |title| {
            title.child(
                div()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(detail),
            )
        })
        .into_any_element()
}

/// Report or search, as a segmented control of the Settings sheet.
fn night_segments(screen: Screen, compact: bool, cx: &mut Context<Smoke>) -> Div {
    let mut row = div()
        .flex()
        .p(px(metric::SEGMENT_INSET))
        .rounded(px(radius::CONTROL))
        .bg(rgb(color::BACKGROUND));
    for (index, option) in Screen::ALL.into_iter().enumerate() {
        let chosen = option == screen;
        let label = match (option, compact) {
            (_, false) => option.label(),
            (Screen::Report, true) => "Report",
            (Screen::Search, true) => "Search",
        };
        let mark = match option {
            Screen::Report => crate::qa_ax::mark(ids::NIGHT_REPORT_TAB, option.label()),
            Screen::Search => crate::qa_ax::mark(ids::NIGHT_SEARCH_TAB, option.label()),
        };
        row = row.child(
            div()
                .id(("night-segment", index))
                .debug_selector(move || format!("night-segment-{index}"))
                .role(Role::Tab)
                .aria_label(option.label())
                .aria_selected(chosen)
                .relative()
                .h(px(metric::SEGMENT))
                .px(px(metric::SIDE))
                .flex()
                .items_center()
                .rounded(px(radius::RAIL_ITEM))
                .whitespace_nowrap()
                .when(chosen, |segment| {
                    segment.bg(rgb(color::RAISED)).font_weight(weight::SEMIBOLD)
                })
                .when(!chosen, |segment| segment.text_color(rgb(color::MUTED)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.shell.night.open != Some(option) {
                        this.open_night(option, window, cx);
                    }
                }))
                .children(mark),
        );
    }
    row
}

#[cfg(test)]
#[path = "cover_tests.rs"]
mod tests;
