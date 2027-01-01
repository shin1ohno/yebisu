//! The session's card over the app (docs/device-session.md).
//!
//! It must not disturb what it judges. It is an overlay, so the terminal
//! keeps its size; it has no focus handle and asks for no keyboard, so text
//! focus, the keyboard and an open composition stay as they are; its hitbox
//! hides what lies under it and it is a front layer, so no touch on it
//! reaches the terminal (`view_tests.rs` proves each).
#[path = "view_place.rs"]
mod place;
#[path = "view_qa.rs"]
mod qa;

use super::{
    runner::{Drawn, Press},
    view_model::{
        BROKEN, Card, Claim, Place, Question, REASONS, Setup, Start, State, Step, Summary, Turn,
    },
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
    AnyElement, ClickEvent, Context, ElementId, HitboxBehavior, MouseButton, Rgba, Role,
    ScrollHandle, SharedString, Stateful, Window, canvas, div, prelude::*, px, rgb,
};
pub(crate) use place::Edge;
use place::{Placed, Span, place};
#[cfg(test)]
pub(super) use qa::rows;

/// The card's width, or the window's less a margin on each side.
const WIDTH: f32 = 560.;
const MARGIN: f32 = 8.;
/// The text to type, large enough to read at arm's length.
const PROMPT: f32 = 24.;
const PILL_WIDTH: f32 = 176.;

/// How the owner left the card.
#[derive(Default)]
pub(crate) struct Look {
    pub(super) edge: Edge,
    pub(super) pill: bool,
    /// The list of reasons is open.
    pub(super) reasons: bool,
    scroll: ScrollHandle,
}

impl Look {
    /// A new gesture shows its card from the top.
    pub(super) fn reset(&mut self) {
        self.pill = false;
        self.reasons = false;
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
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let drawn = drawn.clone();
    cx.listener(move |this, _, _, cx| {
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
    let overlay = match card {
        Card::Start(start) => sheet(app, start_page(&start, cx), warning, window),
        Card::Summary(summary) => sheet(app, summary_page(&summary, cx), warning, window),
        Card::Setup(setup) => {
            let small = small_line(setup.place, "準備".to_owned());
            let (body, actions) = setup_card(app, &setup, cx);
            card_layer(app, setup.place, small, body, actions, warning, window, cx)
        }
        Card::Step(step) => {
            let small = small_line(step.place, short_state(&step));
            let (body, actions) = step_card(app, &step, cx);
            card_layer(app, step.place, small, body, actions, warning, window, cx)
        }
    };
    div()
        .relative()
        .size_full()
        .child(screen)
        .child(overlay)
        .into_any_element()
}

/// The part of the window that no system bar and no docked keyboard covers,
/// and its left and right insets.
fn free_area(app: &Smoke, window: &Window) -> (Span, f32, f32) {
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
    (
        area,
        f32::from(insets.safe_area.left),
        f32::from(insets.safe_area.right),
    )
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
    format!("{}/{} · {state}", place.done + 1, place.all)
}

fn short_state(step: &Step) -> String {
    match &step.turn {
        Turn::Preparing => "準備中".to_owned(),
        Turn::Settled => "確認できた".to_owned(),
        Turn::Failed => "違う".to_owned(),
        Turn::Broken(_) => "準備できない".to_owned(),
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

/// The card or its pill at the edge where it covers no composed row.
#[allow(clippy::too_many_arguments, reason = "the parts of one card")]
fn card_layer(
    app: &mut Smoke,
    progress: Place,
    small: String,
    body: AnyElement,
    actions: AnyElement,
    warning: Option<String>,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let (area, left, right) = free_area(app, window);
    let viewport = window.viewport_size();
    let look = &app.device_check.look;
    let placed = place(area, composed_row(app), look.edge, look.pill);
    // Where it had to go it stays: a card that jumps back is in the way.
    app.device_check.look.edge = placed.edge;
    let room = f32::from(viewport.width) - left - right - 2. * MARGIN;
    let content = if placed.pill {
        pill(small, cx)
    } else {
        full_card(app, progress, body, actions, warning, placed, cx)
    };
    let width = if placed.pill { PILL_WIDTH } else { WIDTH }.min(room);
    let layer = div()
        .absolute()
        .w(px(width))
        .left(px(left + MARGIN + (room - width) / 2.))
        .text_points(text::BASE)
        .text_color(rgb(color::TEXT));
    let layer = match placed.edge {
        Edge::Top => layer.top(px(area.top)),
        Edge::Bottom => layer.bottom(viewport.height - px(area.bottom)),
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

fn pill(line: String, cx: &mut Context<Smoke>) -> AnyElement {
    panel("device-check-pill")
        .relative()
        .role(Role::Button)
        .aria_label(format!("確認カードを開く、{line}"))
        .h(px(place::PILL))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .on_click(cx.listener(|this, _, _, cx| {
            this.device_check.look.pill = false;
            cx.notify();
        }))
        .child(line.clone())
        .children(qa_ax::mark(ids::CHECK_PILL, line))
        .into_any_element()
}

fn full_card(
    app: &Smoke,
    progress: Place,
    body: AnyElement,
    actions: AnyElement,
    warning: Option<String>,
    placed: Placed,
    cx: &mut Context<Smoke>,
) -> AnyElement {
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
        .child(div().flex_1().min_w_0().child(muted(format!(
            "{} / {} · 残り約{}分",
            progress.done + 1,
            progress.all,
            progress.minutes
        ))))
        .child(
            button("device-check-move", arrow, Weight::Plain)
                .aria_label(MOVE)
                .bg(rgb(color::SURFACE))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.device_check.look.edge = placed.edge.other();
                    cx.notify();
                }))
                .children(qa_ax::mark(ids::CHECK_MOVE, MOVE)),
        )
        .child(
            button("device-check-shrink", "－", Weight::Plain)
                .aria_label(SHRINK)
                .bg(rgb(color::SURFACE))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.device_check.look.pill = true;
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
    let (area, left, right) = free_area(app, window);
    let viewport = window.viewport_size();
    let width = (f32::from(viewport.width) - left - right - 2. * MARGIN).min(WIDTH);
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

fn start_page(start: &Start, cx: &mut Context<Smoke>) -> AnyElement {
    const BEGIN: &str = "実機確認を始める";
    const GO_ON: &str = "続きから";
    const NORMAL: &str = "普通に使う";
    const BORROWS: &str = "確認中は練習用のホストだけを使い、その中で起きたことを記録します。保存済みのホストと設定は、終わると元に戻ります。";
    // The unfinished session is what the owner most likely came for.
    let resumes = start.unfinished.is_some();
    let look = |primary: bool| match (start.ready, primary) {
        (false, _) => Weight::Off,
        (true, true) => Weight::Primary,
        (true, false) => Weight::Plain,
    };
    column()
        .child(title("yebisu 実機確認"))
        .child(div().child(start.about.clone()))
        .children(start.unfinished.clone().map(|line| {
            column()
                .gap(px(metric::TIGHT_GAP))
                .child(
                    button("device-check-continue", GO_ON, look(true))
                        .on_click(pressed(&None, Press::GoOn, cx))
                        .children(qa_ax::mark(ids::CHECK_CONTINUE, GO_ON)),
                )
                .child(muted(line))
        }))
        .child(
            button("device-check-begin", BEGIN, look(!resumes))
                .on_click(pressed(&None, Press::Begin, cx))
                .children(qa_ax::mark(ids::CHECK_BEGIN, BEGIN)),
        )
        .child(
            button("device-check-normal", NORMAL, Weight::Plain)
                .on_click(pressed(&None, Press::Normal, cx))
                .children(qa_ax::mark(ids::CHECK_NORMAL, NORMAL)),
        )
        // Nothing handles a touch on it, so a UI test touches it first.
        .child(
            muted(BORROWS)
                .relative()
                .children(qa_ax::mark(ids::CHECK_ABOUT, BORROWS)),
        )
        .into_any_element()
}

fn summary_page(summary: &Summary, cx: &mut Context<Smoke>) -> AnyElement {
    const CLOSE: &str = "閉じる";
    let count = |label: &'static str, count: usize, ink: u32| {
        div()
            .flex()
            .justify_between()
            .child(label)
            .child(div().text_color(rgb(ink)).child(format!("{count}項目")))
    };
    column()
        .child(title("実機確認が終わりました"))
        .child(
            column()
                .gap(px(metric::TIGHT_GAP))
                .child(count("確認できた", summary.passed, color::GREEN))
                .child(count("違う", summary.failed, color::RED))
                .child(count("見られなかった", summary.not_observed, color::YELLOW))
                .child(count(
                    "今はできなかった",
                    summary.not_possible,
                    color::MUTED,
                )),
        )
        .children(summary.failures.iter().map(|(gesture, claim)| {
            div()
                .child(
                    div()
                        .font_weight(weight::SEMIBOLD)
                        .child(gesture.clone()),
                )
                .child(muted(claim.clone()))
        }))
        .child("結果はこのiPadに保存しました。Macで just ipad-session-results を実行すると取り込めます。")
        .child(
            button("device-check-close", CLOSE, Weight::Primary)
                .on_click(pressed(&None, Press::Close, cx))
                .children(qa_ax::mark(ids::CHECK_CLOSE, CLOSE)),
        )
        .into_any_element()
}

fn bullet(mark: impl Into<SharedString>, line: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .gap(px(metric::INLINE_GAP))
        .child(
            div()
                .flex_none()
                .w(px(20.))
                .text_color(rgb(color::ACCENT))
                .child(mark.into()),
        )
        .child(div().flex_1().min_w_0().child(line))
}

fn needs_line(needs: &[&'static str]) -> Option<gpui::Div> {
    (!needs.is_empty()).then(|| muted(format!("必要なもの：{}", needs.join("、"))))
}

fn row() -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(metric::INLINE_GAP))
}

fn setup_card(app: &Smoke, setup: &Setup, cx: &mut Context<Smoke>) -> (AnyElement, AnyElement) {
    const READY: &str = "準備できた";
    const SKIP: &str = "この段はできない";
    let body = column()
        .gap(px(metric::INLINE_GAP))
        .child(title(setup.title.clone()))
        .child(muted(format!(
            "操作{}個、約{}分。始める前に用意してください。",
            setup.gestures, setup.minutes
        )))
        .children(needs_line(&setup.needs))
        .children(setup.lines.iter().map(|line| bullet("・", line.clone())))
        .into_any_element();
    if app.device_check.look.reasons {
        return (body, reasons(&setup.drawn, true, cx));
    }
    let actions = row()
        .child(
            button("device-check-skip-stage", SKIP, Weight::Plain)
                .on_click(open_reasons(cx))
                .children(qa_ax::mark(ids::CHECK_SKIP_STAGE, SKIP)),
        )
        .child(
            button("device-check-ready", READY, Weight::Primary)
                .on_click(pressed(&setup.drawn, Press::Ready, cx))
                .children(qa_ax::mark(ids::CHECK_READY, READY)),
        )
        .into_any_element();
    (body, actions)
}

fn open_reasons(
    cx: &mut Context<Smoke>,
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(|this, _, _, cx| {
        this.device_check.look.reasons = true;
        cx.notify();
    })
}

/// The short list of reasons, the way out for today, and the way back.
fn reasons(drawn: &Drawn, stage: bool, cx: &mut Context<Smoke>) -> AnyElement {
    const PAUSE: &str = "ここで中断する";
    const BACK: &str = "戻る";
    let mut list = row().child(muted(
        "理由を選ぶと、できなかったこととして記録して次へ進みます。",
    ));
    for (index, reason) in REASONS.into_iter().enumerate() {
        let press = if stage {
            Press::SkipStage(reason)
        } else {
            Press::Cannot(reason)
        };
        list = list.child(
            button(("device-check-reason", index), reason, Weight::Plain)
                .on_click(pressed(drawn, press, cx))
                .children(reason_mark(index, reason)),
        );
    }
    list.child(
        button("device-check-pause", PAUSE, Weight::Plain)
            .on_click(pressed(drawn, Press::Pause, cx))
            .children(qa_ax::mark(ids::CHECK_PAUSE, PAUSE)),
    )
    .child(
        button("device-check-back", BACK, Weight::Primary)
            .on_click(cx.listener(|this, _, _, cx| {
                this.device_check.look.reasons = false;
                cx.notify();
            }))
            .children(qa_ax::mark(ids::CHECK_BACK, BACK)),
    )
    .into_any_element()
}

/// One constant per mark, as `qa-ax-ids-check.py` reads them.
fn reason_mark(index: usize, label: &'static str) -> Option<AnyElement> {
    match index {
        0 => qa_ax::mark(ids::CHECK_REASON_1, label),
        1 => qa_ax::mark(ids::CHECK_REASON_2, label),
        2 => qa_ax::mark(ids::CHECK_REASON_3, label),
        3 => qa_ax::mark(ids::CHECK_REASON_4, label),
        _ => None,
    }
}

/// The choices of a gesture's questions, counted through; later ones are
/// reached by touch only.
fn choice_mark(index: usize, label: String) -> Option<AnyElement> {
    match index {
        0 => qa_ax::mark(ids::CHECK_CHOICE_1, label),
        1 => qa_ax::mark(ids::CHECK_CHOICE_2, label),
        2 => qa_ax::mark(ids::CHECK_CHOICE_3, label),
        3 => qa_ax::mark(ids::CHECK_CHOICE_4, label),
        4 => qa_ax::mark(ids::CHECK_CHOICE_5, label),
        5 => qa_ax::mark(ids::CHECK_CHOICE_6, label),
        6 => qa_ax::mark(ids::CHECK_CHOICE_7, label),
        7 => qa_ax::mark(ids::CHECK_CHOICE_8, label),
        8 => qa_ax::mark(ids::CHECK_CHOICE_9, label),
        9 => qa_ax::mark(ids::CHECK_CHOICE_10, label),
        _ => None,
    }
}

fn step_card(app: &Smoke, step: &Step, cx: &mut Context<Smoke>) -> (AnyElement, AnyElement) {
    let attempt = (step.attempt > 1).then(|| muted(format!("{}回目", step.attempt)));
    let notice = match &step.turn {
        Turn::Preparing => Some(muted("アプリが準備しています。少し待ってください。")),
        Turn::Broken(why) => Some(muted(format!("{BROKEN}：{why}")).text_color(rgb(color::RED))),
        Turn::Open | Turn::Settled | Turn::Failed => None,
    };
    let mut choice = 0;
    let body = column()
        .gap(px(metric::INLINE_GAP))
        .child(
            div()
                .child(muted(step.stage.clone()))
                .child(title(step.title.clone()))
                .children(attempt),
        )
        .children(notice)
        .children(needs_line(&step.needs))
        .children(
            step.steps
                .iter()
                .enumerate()
                .map(|(index, line)| bullet(format!("{}.", index + 1), line.clone())),
        )
        .children(step.text.clone().map(prompt))
        .children(step.questions.iter().map(|question| {
            let first = choice;
            choice += question.choices.len();
            ask(step, question, first, cx)
        }))
        .children(step.claims.iter().map(claim_line))
        .into_any_element();
    let actions = if app.device_check.look.reasons {
        reasons(&step.drawn, false, cx)
    } else {
        step_actions(step, cx)
    };
    (body, actions)
}

fn step_actions(step: &Step, cx: &mut Context<Smoke>) -> AnyElement {
    const AGAIN: &str = "もう一度";
    const CANNOT: &str = "今はできない";
    const KEEP: &str = "失敗として記録して次へ";
    const NEXT: &str = "記録して次へ";
    let mut actions = row().child(
        button("device-check-cannot", CANNOT, Weight::Plain)
            .on_click(open_reasons(cx))
            .children(qa_ax::mark(ids::CHECK_CANNOT, CANNOT)),
    );
    if step.turn != Turn::Preparing {
        let look = match step.turn {
            Turn::Failed | Turn::Broken(_) => Weight::Primary,
            _ => Weight::Plain,
        };
        actions = actions.child(
            button("device-check-again", AGAIN, look)
                .on_click(pressed(&step.drawn, Press::Again, cx))
                .children(qa_ax::mark(ids::CHECK_AGAIN, AGAIN)),
        );
    }
    let onward = match step.turn {
        Turn::Failed => Some((KEEP, Press::Keep)),
        Turn::Broken(_) => Some((NEXT, Press::Cannot(BROKEN))),
        _ => None,
    };
    actions
        .children(onward.map(|(label, press)| {
            button("device-check-keep", label, Weight::Plain)
                .on_click(pressed(&step.drawn, press, cx))
                .children(qa_ax::mark(ids::CHECK_KEEP, label))
        }))
        .into_any_element()
}

fn prompt(line: String) -> AnyElement {
    div()
        .id("device-check-prompt")
        .debug_selector(|| "device-check-prompt".into())
        .p(px(metric::INSET))
        .rounded(px(radius::CARD))
        .bg(rgb(color::BACKGROUND))
        .text_points(PROMPT)
        .child(line)
        .into_any_element()
}

fn ask(step: &Step, question: &Question, first: usize, cx: &mut Context<Smoke>) -> AnyElement {
    // Only the owner's turn takes answers.
    let open = !question.answered && !matches!(step.turn, Turn::Preparing | Turn::Broken(_));
    column()
        .gap(px(metric::TIGHT_GAP))
        .child(
            div()
                .font_weight(weight::MEDIUM)
                .child(question.ask.clone()),
        )
        .children(question.choices.iter().enumerate().map(|(index, choice)| {
            let look = match (open, choice.chosen) {
                (true, _) => Weight::Plain,
                (false, true) => Weight::Primary,
                (false, false) => Weight::Off,
            };
            let press = Press::Answer {
                question: question.id.clone(),
                choice: choice.id.clone(),
            };
            button(
                ("device-check-choice", first + index),
                choice.label.clone(),
                look,
            )
            .when(open, |button| {
                button.on_click(pressed(&step.drawn, press, cx))
            })
            .children(choice_mark(first + index, choice.label.clone()))
        }))
        .into_any_element()
}

fn claim_line(claim: &Claim) -> AnyElement {
    let (word, ink, why) = match &claim.state {
        State::Waiting => ("まだ", color::MUTED, None),
        State::Seen => ("確認できた", color::GREEN, None),
        State::Wrong(why) => ("違う", color::RED, Some(why.clone())),
    };
    div()
        .flex()
        .gap(px(metric::INLINE_GAP))
        .child(
            div()
                .flex_none()
                .w(px(76.))
                .font_weight(weight::MEDIUM)
                .text_color(rgb(ink))
                .child(word),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(claim.say.clone())
                .children(why.map(muted)),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
