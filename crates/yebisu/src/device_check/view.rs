//! The session's card over the app (docs/device-session.md).
//!
//! It must not disturb what it judges. It is an overlay, so the terminal
//! keeps its size; it has no focus handle and asks for no keyboard, so text
//! focus, the keyboard and an open composition stay as they are; its hitbox
//! hides what lies under it and it is a front layer, so no touch on it
//! reaches the terminal (`view_tests.rs` proves each).
#[path = "view_drawing.rs"]
mod drawing;
#[path = "view_pages.rs"]
mod pages;
#[path = "view_place.rs"]
mod place;
#[path = "view_qa.rs"]
mod qa;
#[path = "view_read.rs"]
mod read;
#[path = "view_step.rs"]
mod step;

use super::{
    runner::{Drawn, Press},
    view_model::{Card, Place, Round, Setup, State, Step, Turn},
};
use crate::{
    app::Smoke,
    front_layer::front_layer,
    layout::Size,
    qa_ax::{self, ids},
    shell::{
        fit::{docked_keyboard_height, ime_keyboard},
        style::{color, metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, HitboxBehavior, MouseButton, Rgba, Role,
    ScrollHandle, SharedString, Stateful, Window, canvas, div, prelude::*, px, relative, rgb,
};
use pages::{start_page, summary_page};
use place::{Area, Clear, Edge, Placed, Span, Widths, Wish, place};
#[cfg(test)]
pub(super) use qa::rows;
use read::{Read, on_tap};
use step::{setup_card, step_card};

/// The card's width, or the window's less a margin on each side.
const WIDTH: f32 = 560.;
const MARGIN: f32 = 8.;
/// The text to type, large enough to read at arm's length.
const PROMPT: f32 = 24.;
const PILL_WIDTH: f32 = 208.;
/// The strip that stands for the card where that has no room.
const STRIP_WIDTH: f32 = 448.;
/// The lines of text that it holds.
const STRIP_LINES: usize = 3;
/// From this width on the card has room for answers side by side.
const WIDE: f32 = 480.;

/// How the owner left the card.
#[derive(Default)]
pub(crate) struct Look {
    wish: Wish,
    /// The list of reasons is open.
    pub(super) reasons: bool,
    /// What the owner has to confirm, because it cannot be taken back.
    confirm: Option<Press>,
    /// The owner opened the card although it has no room beside the row and the
    /// parts of the gesture.
    opened: bool,
    /// The card has room for two columns.
    wide: bool,
    scroll: ScrollHandle,
    read: Read,
}

impl Look {
    /// Whether a tap on the card counts by now.
    #[cfg(test)]
    pub(super) fn is_read(&self, now: std::time::Instant) -> bool {
        self.read.is_over(now)
    }

    /// The owner has to see what the card says now.
    pub(super) fn open(&mut self) {
        self.wish.pill = false;
    }

    /// A new gesture shows its card from the top.
    pub(super) fn reset(&mut self) {
        self.wish = Wish {
            edge: self.wish.edge,
            ..Wish::default()
        };
        self.reasons = false;
        self.confirm = None;
        self.opened = false;
        self.scroll.set_offset(Default::default());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Weight {
    Primary,
    Plain,
    Off,
}

fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    look: Weight,
) -> Stateful<gpui::Div> {
    let label: SharedString = label.into();
    let id: ElementId = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(label.clone())
        .relative()
        .min_h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .px(px(metric::INSET))
        .py(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .bg(rgb(match look {
            Weight::Primary => color::ACCENT,
            Weight::Plain | Weight::Off => color::RAISED,
        }))
        .text_color(rgb(match look {
            Weight::Primary => color::BACKGROUND,
            Weight::Plain => color::TEXT,
            Weight::Off => color::DISABLED,
        }))
        .child(label)
}

fn pressed(
    drawn: &Drawn,
    press: Press,
    cx: &mut Context<Smoke>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let drawn = drawn.clone();
    on_tap(cx, move |this, cx| {
        this.press_device_check(drawn.clone(), press.clone(), cx);
    })
}

fn muted(line: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_points(text::SECONDARY)
        .text_color(rgb(color::MUTED))
        .child(line.into())
}

fn title(line: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_points(text::PAGE_TITLE)
        .font_weight(weight::SEMIBOLD)
        .child(line.into())
}

/// Draws the card over `screen`; `screen` itself while there is none.
pub(crate) fn over(
    app: &mut Smoke,
    screen: AnyElement,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let Some(card) = app.device_check.card.clone() else {
        qa::gone();
        return screen;
    };
    let warning = app.device_check.warning();
    let area = free_area(app, window);
    app.device_check.look.wide = area.right - area.left >= WIDE;
    let mut beside: Vec<AnyElement> = Vec::new();
    let overlay = match card {
        Card::Start(start) => {
            read::drawn(app, None, cx);
            sheet(app, start_page(app, &start, cx), warning, window)
        }
        Card::Summary(summary) => {
            read::drawn(app, None, cx);
            sheet(app, summary_page(&summary, cx), warning, window)
        }
        Card::Paused(line) => {
            let back = on_tap(cx, |this, cx| {
                this.press_device_check(None, Press::Page, cx);
            });
            let wish = Wish {
                pill: true,
                ..app.device_check.look.wish
            };
            let placed = placed(app, wish, false, None, window);
            read::drawn(app, Some(placed), cx);
            let content = pill(line, false).on_click(back).into_any_element();
            layer(app, placed, content, window)
        }
        Card::Setup(setup) => {
            let small = Small {
                line: small_line(setup.place, "準備".to_owned()),
                calls: false,
                next: None,
            };
            let (body, actions) = setup_card(app, &setup, cx);
            let (drawn, place) = (&setup.drawn, setup.place);
            card_layer(app, drawn, place, small, body, actions, warning, window, cx)
        }
        Card::Step(step) => {
            let small = Small {
                line: small_line(step.place, short_state(&step)),
                calls: asks_now(&step),
                next: next(&step),
            };
            let marks = step.round.as_ref().and_then(|round| round.marks);
            beside.extend(
                marks
                    .into_iter()
                    .flat_map(|marks| drawing::marks(app, marks)),
            );
            beside.extend(step.rings.iter().map(|place| drawing::ring(app, *place)));
            let (body, actions) = step_card(app, &step, cx);
            let (drawn, place) = (&step.drawn, step.place);
            card_layer(app, drawn, place, small, body, actions, warning, window, cx)
        }
    };
    div()
        .relative()
        .size_full()
        .child(screen)
        .children(beside)
        .child(overlay)
        .into_any_element()
}

/// The part of the window that no system bar and no docked keyboard covers.
fn free_area(app: &Smoke, window: &Window) -> Area {
    let viewport = window.viewport_size();
    let size = Size::new(viewport.width.into(), viewport.height.into());
    let insets = app.platform_insets(window);
    let keyboard = ime_keyboard(size, &insets.ime);
    let docked = docked_keyboard_height(size, keyboard);
    let mut area = Span {
        top: f32::from(insets.safe_area.top) + MARGIN,
        bottom: size.height - f32::from(insets.safe_area.bottom).max(docked) - MARGIN,
    };
    // A floating keyboard lies over the app; the card stays above one that
    // leaves room for it.
    if let Some(keyboard) = keyboard.filter(|_| docked == 0.)
        && keyboard.y - area.top >= place::LEAST
    {
        area.bottom = area.bottom.min(keyboard.y - MARGIN);
    }
    // The window's own buttons sit in the top corner.
    if app.platform_window_controls(window).left > 0. {
        area.top += metric::TOUCH;
    }
    Area {
        left: f32::from(insets.safe_area.left) + MARGIN,
        right: size.width - f32::from(insets.safe_area.right) - MARGIN,
        span: area,
    }
}

/// The row where text goes: the terminal's cursor row, or the last place
/// UIKit asked for in another field. UIKit may not ask again after a rotation,
/// so its place never stands for the terminal's own marked text.
fn composed_row(app: &Smoke) -> Option<Span> {
    let terminal = app
        .terminal
        .live
        .surface
        .as_deref()
        .filter(|_| app.terminal_owns_text_input() && !app.settings_modal)
        .map(|surface| {
            let row = app.terminal.geometry.cursor(Some(surface));
            Span {
                top: row.top().into(),
                bottom: row.bottom().into(),
            }
        });
    if terminal.is_some() && !app.terminal.input.composition.text.is_empty() {
        return terminal;
    }
    // The record counts in the iPad's points, this view in the app's.
    let scale = app.text_scale.in_force;
    let field = app.device_check.composing().map(|rect| Span {
        top: rect.y / scale,
        bottom: rect.bottom() / scale,
    });
    match (terminal, field) {
        // A field over the terminal, such as the palette's, has the caret.
        (Some(_), Some(field)) | (None, Some(field)) => Some(field),
        (terminal, None) => terminal,
    }
}

fn small_line(place: Place, state: String) -> String {
    if place.back {
        return format!("やり直し · {state}");
    }
    format!("{}/{} · {state}", place.done + 1, place.all)
}

fn short_state(step: &Step) -> String {
    match &step.turn {
        Turn::Preparing => "準備中".to_owned(),
        Turn::Settled => "確認できた".to_owned(),
        Turn::Failed => "違う".to_owned(),
        Turn::Unsettled(_) => "決まらない".to_owned(),
        Turn::Broken(_) => "準備できない".to_owned(),
        Turn::Open if asks_now(step) => "質問があります".to_owned(),
        Turn::Open => {
            let waiting = step
                .claims
                .iter()
                .filter(|claim| claim.state == State::Waiting)
                .count();
            format!("まだ{waiting}")
        }
    }
}

/// The card in few words, for where it has no room.
struct Small {
    line: String,
    /// Something on the card waits and will not wait for long.
    calls: bool,
    next: Option<Next>,
}

/// What the owner has to do next.
#[derive(Clone)]
enum Next {
    Say(String),
    Round(Round),
}

/// The next step where the record tells it, or all of them. While nobody has to do
/// anything there is none.
fn next(step: &Step) -> Option<Next> {
    if step.turn != Turn::Open && !step.goes_on_failed() || step.alone {
        return None;
    }
    if let Some(round) = &step.round {
        return Some(Next::Round(round.clone()));
    }
    if let Some(hint) = step.hints.first() {
        return Some(Next::Say(hint.clone()));
    }
    let mut asked = step.questions.iter();
    let asked = asked.find(|question| question.passes && !question.answered);
    if let Some(question) = asked {
        return Some(Next::Say(question.ask.clone()));
    }
    let says = match step.at.and_then(|at| step.steps.get(at)) {
        Some(next) => next.clone(),
        None => step.steps.concat(),
    };
    Some(Next::Say(says))
}

/// How high the strip is: what comes next, under the line that the pill has.
fn strip_height(next: &Next) -> f32 {
    const LINE: f32 = 23.;
    const ROUND: f32 = 48.;
    let inside = match next {
        Next::Round(_) => ROUND,
        Next::Say(says) => {
            // Each of these characters is as wide as it is high.
            let fit = ((STRIP_WIDTH - 2. * metric::SIDE) / text::BASE).max(1.);
            let lines = (says.chars().count() as f32 / fit).ceil().max(1.);
            lines.min(STRIP_LINES as f32) * LINE
        }
    };
    inside + LINE + 2. * metric::SMALL_INSET
}

/// A question about a moment waits for its answer, and that moment passes.
fn asks_now(step: &Step) -> bool {
    step.turn == Turn::Open
        && step
            .questions
            .iter()
            .any(|question| question.passes && !question.answered)
}

/// The place for the card, or for its pill. `opened`: also where there is no room.
fn placed(app: &Smoke, wish: Wish, opened: bool, next: Option<&Next>, window: &Window) -> Placed {
    let area = free_area(app, window);
    let room = area.right - area.left;
    let widths = Widths {
        card: WIDTH.min(room),
        pill: PILL_WIDTH.min(room),
        // An owner who made the card small wants to see what lies under it, but the
        // key of a cycle changes all the time.
        strip: next
            .filter(|next| !wish.pill || matches!(next, Next::Round(_)))
            .filter(|_| room >= STRIP_WIDTH)
            .map(|next| (STRIP_WIDTH, strip_height(next))),
    };
    // The record counts in the iPad's points, this view in the app's.
    let scale = app.text_scale.in_force;
    let area_of = |rect: yebisu_check::event::Rect| Area {
        left: rect.x / scale,
        right: (rect.x + rect.w) / scale,
        span: Span {
            top: rect.y / scale,
            bottom: rect.bottom() / scale,
        },
    };
    let parts = app.device_check.looked_at().into_iter();
    let clear = Clear {
        row: composed_row(app),
        parts: parts.map(area_of).collect(),
        keyboard: app.device_check.floating().map(area_of),
    };
    if opened && !wish.pill {
        return place::open(area, &clear, wish, widths);
    }
    let placed = place(area, &clear, wish, widths);
    if placed.pill && placed.width <= PILL_WIDTH && matches!(next, Some(Next::Round(_))) {
        // A sheet may be full of what the cycle is about. Without the word nobody knows
        // where to go, so the strip leaves free only what that is.
        let now = app.device_check.asked_now().into_iter();
        let clear = Clear {
            parts: now.map(area_of).collect(),
            ..clear
        };
        let strip = place(area, &clear, Wish { pill: true, ..wish }, widths);
        if strip.width > PILL_WIDTH {
            return strip;
        }
    }
    placed
}

/// The card or its pill where it covers no composed row and no part that the
/// gesture is about.
#[allow(clippy::too_many_arguments, reason = "the parts of one card")]
fn card_layer(
    app: &mut Smoke,
    drawn: &Drawn,
    progress: Place,
    small: Small,
    body: AnyElement,
    actions: AnyElement,
    warning: Option<String>,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let Look { wish, opened, .. } = app.device_check.look;
    let placed = placed(app, wish, opened, small.next.as_ref(), window);
    // Where it had to go it stays: a card that jumps back is in the way.
    app.device_check.look.wish = Wish {
        edge: placed.edge,
        side: placed.side,
        ..wish
    };
    read::drawn(app, Some(placed), cx);
    let content = if placed.pill {
        // Where it has no room beside them, it opens over the parts or the row.
        let open = Wish {
            pill: false,
            ..wish
        };
        let no_room = self::placed(app, open, false, None, window).pill;
        let open = cx.listener(move |this, _: &ClickEvent, _, cx| {
            let look = &mut this.device_check.look;
            look.opened = no_room;
            look.wish.pill = false;
            cx.notify();
        });
        let strip = (placed.width > PILL_WIDTH).then_some(small.next).flatten();
        match strip {
            Some(next) => strip_of(small.line, small.calls, &next, placed.max_height),
            None => pill(small.line, small.calls),
        }
        .on_click(open)
        .into_any_element()
    } else {
        full_card(app, drawn, progress, body, actions, warning, placed, cx)
    };
    layer(app, placed, content, window)
}

fn layer(app: &Smoke, placed: Placed, content: AnyElement, window: &Window) -> AnyElement {
    let layer = div()
        .absolute()
        .w(px(placed.width))
        .left(px(placed.left))
        .text_points(text::BASE)
        .text_color(rgb(color::TEXT));
    let layer = match placed.edge {
        Edge::Top => layer.top(px(placed.span.top)),
        Edge::Bottom => layer.bottom(window.viewport_size().height - px(placed.span.bottom)),
    };
    layer
        .child(front_layer(content, app.front_layers.clone()))
        .child(no_touch_of_the_app(qa::shown(app, Some(placed))))
        .into_any_element()
}

/// Tells the recorder where the card is: what touches it is not the app's. A
/// UI test hears of it too (`view_qa.rs`).
fn no_touch_of_the_app(shown: Option<qa::Shown>) -> impl IntoElement {
    canvas(
        |bounds, _, _| {
            super::recorder::card(bounds);
            if let Some(shown) = shown {
                shown.at(bounds);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

fn panel(id: &'static str) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .bg(rgb(color::SURFACE))
        .border_1()
        .border_color(rgb(color::SEPARATOR))
        .overflow_hidden()
}

/// `calls`: something on the card waits and will not wait for long.
fn pill(line: String, calls: bool) -> Stateful<gpui::Div> {
    let pill = panel("device-check-pill");
    let pill = if calls {
        pill.bg(rgb(color::ACCENT))
            .text_color(rgb(color::BACKGROUND))
    } else {
        pill
    };
    pill.relative()
        .role(Role::Button)
        .aria_label(format!("確認カードを開く、{line}"))
        .h(px(place::PILL))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .child(line.clone())
        .children(qa_ax::mark(ids::CHECK_PILL, line))
}

/// The pill with what comes next under its line.
fn strip_of(line: String, calls: bool, next: &Next, height: f32) -> Stateful<gpui::Div> {
    let strip = panel("device-check-pill");
    let strip = if calls {
        strip
            .bg(rgb(color::ACCENT))
            .text_color(rgb(color::BACKGROUND))
    } else {
        strip
    };
    strip
        .relative()
        .role(Role::Button)
        .aria_label(format!("確認カードを開く、{line}"))
        .h(px(height))
        .px(px(metric::SIDE))
        .py(px(metric::SMALL_INSET))
        .flex()
        .flex_col()
        .justify_center()
        .rounded(px(radius::POPOVER))
        .child(
            div()
                .flex_none()
                .text_points(text::SECONDARY)
                .child(line.clone()),
        )
        .child(match next {
            Next::Round(round) => drawing::round_in_a_row(round),
            Next::Say(says) => div()
                .debug_selector(|| "device-check-next".into())
                .line_clamp(STRIP_LINES)
                .child(says.clone()),
        })
        .children(qa_ax::mark(ids::CHECK_PILL, line))
}

/// The part of the planned time that is done.
fn progress_bar(percent: u32) -> AnyElement {
    div()
        .flex_none()
        .debug_selector(|| "device-check-progress".into())
        .h(px(3.))
        .w_full()
        .bg(rgb(color::RAISED))
        .child(
            div()
                .debug_selector(|| "device-check-progress-done".into())
                .h_full()
                .w(relative(percent as f32 / 100.))
                .bg(rgb(color::ACCENT)),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments, reason = "the parts of one card")]
fn full_card(
    app: &Smoke,
    drawn: &Drawn,
    progress: Place,
    body: AnyElement,
    actions: AnyElement,
    warning: Option<String>,
    placed: Placed,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    const PAUSE: &str = "中断";
    const SHRINK: &str = "カードを小さくする";
    const MOVE: &str = "カードを反対の端へ動かす";
    let arrow = match placed.edge {
        Edge::Top => "↓",
        Edge::Bottom => "↑",
    };
    let header = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(metric::INLINE_GAP))
        .pl(px(metric::SIDE))
        .child(div().flex_1().min_w_0().child(muted(if progress.back {
            format!("やり直し · 残り約{}分", progress.minutes)
        } else {
            format!(
                "{} / {} · 残り約{}分",
                progress.done + 1,
                progress.all,
                progress.minutes
            )
        })))
        .child(
            button("device-check-pause", PAUSE, Weight::Plain)
                .bg(rgb(color::SURFACE))
                .on_click(pressed(drawn, Press::Pause, cx))
                .children(qa_ax::mark(ids::CHECK_PAUSE, PAUSE)),
        )
        .child(
            button("device-check-move", arrow, Weight::Plain)
                .aria_label(MOVE)
                .bg(rgb(color::SURFACE))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.device_check.look.wish.edge = placed.edge.other();
                    cx.notify();
                }))
                .children(qa_ax::mark(ids::CHECK_MOVE, MOVE)),
        )
        .child(
            button("device-check-shrink", "－", Weight::Plain)
                .aria_label(SHRINK)
                .bg(rgb(color::SURFACE))
                .on_click(cx.listener(|this, _, _, cx| {
                    let look = &mut this.device_check.look;
                    look.wish.pill = true;
                    look.opened = false;
                    cx.notify();
                }))
                .children(qa_ax::mark(ids::CHECK_SHRINK, SHRINK)),
        );
    panel("device-check-card")
        .max_h(px(placed.max_height))
        .flex()
        .flex_col()
        .rounded(px(radius::POPOVER))
        .shadow(vec![shadow::POPOVER.box_shadow()])
        .child(header)
        .child(progress_bar(progress.percent))
        .children(warning.map(warning_line))
        .child(
            div()
                .id("device-check-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&app.device_check.look.scroll)
                .px(px(metric::SIDE))
                .pb(px(metric::SMALL_INSET))
                .child(body),
        )
        .child(
            div()
                .flex_none()
                .border_t_1()
                .border_color(rgb(color::RAISED))
                .px(px(metric::SMALL_INSET))
                .py(px(metric::SMALL_INSET))
                .child(actions),
        )
        .into_any_element()
}

fn warning_line(line: String) -> AnyElement {
    div()
        .flex_none()
        .px(px(metric::SIDE))
        .pb(px(metric::SMALL_INSET))
        .text_color(rgb(color::RED))
        .child(line)
        .into_any_element()
}

/// A page over the whole app: before and after the session.
fn sheet(app: &Smoke, page: AnyElement, warning: Option<String>, window: &Window) -> AnyElement {
    let area = free_area(app, window);
    let viewport = window.viewport_size();
    let width = (area.right - area.left).min(WIDTH);
    let area = area.span;
    div()
        .id("device-check-scrim")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .bg::<Rgba>(tint::SHEET_SCRIM.into())
        .text_points(text::BASE)
        .text_color(rgb(color::TEXT))
        // The whole page is in front, not only its panel.
        .child(
            canvas(
                {
                    let front = app.front_layers.clone();
                    move |bounds, window, _| {
                        front.push(window.insert_hitbox(bounds, HitboxBehavior::Normal));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .pt(px(area.top))
        .pb(viewport.height - px(area.bottom))
        .flex()
        .items_center()
        .justify_center()
        .child(no_touch_of_the_app(qa::shown(app, None)))
        .child(
            panel("device-check-sheet")
                .w(px(width))
                .max_h(px(area.bottom - area.top))
                .overflow_y_scroll()
                .rounded(px(radius::SHEET))
                .shadow(vec![shadow::SHEET.box_shadow()])
                .p(px(metric::SIDE))
                .children(warning.map(warning_line))
                .child(page),
        )
        .into_any_element()
}

fn column() -> gpui::Div {
    div().flex().flex_col().gap(px(metric::GAP))
}

fn row() -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(metric::INLINE_GAP))
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
