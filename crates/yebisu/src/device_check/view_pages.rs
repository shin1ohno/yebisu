//! The pages over the whole app: before a session, while it is paused, and after
//! it. What failed or was left open is listed there, and can be done again.
use super::*;
use crate::device_check::view_model::{Failure, Failures, Rest, Start, Summary};

const REDO: &str = "やり直す";

fn look(ready: bool, primary: bool) -> Weight {
    match (ready, primary) {
        (false, _) => Weight::Off,
        (true, true) => Weight::Primary,
        (true, false) => Weight::Plain,
    }
}

pub(super) fn start_page(app: &Smoke, start: &Start, cx: &mut Context<Smoke>) -> AnyElement {
    const NORMAL: &str = "普通に使う";
    const TERMINAL: &str = "いったん端末を使う";
    const BORROWS: &str = "確認中は練習用のホストだけを使い、その中で起きたことを記録します。保存済みのホストと設定は、終わると元に戻ります。";
    if let (Some(rest), Some(press)) = (&start.unfinished, &app.device_check.look.confirm) {
        return confirm_page(rest, press, cx);
    }
    let paused = start.is_paused();
    let leave = if paused { TERMINAL } else { NORMAL };
    let failures = start.unfinished.as_ref().map(|rest| &rest.failures);
    column()
        .child(title("yebisu 実機確認"))
        // Nothing handles a touch on it, so a UI test touches it first. It stays in
        // sight, however long the lists below get.
        .child(
            div()
                .relative()
                .child(start.about.clone())
                .children(qa_ax::mark(ids::CHECK_ABOUT, start.about.clone())),
        )
        .children(
            start
                .unfinished
                .as_ref()
                .map(|rest| go_on(rest, start.ready, cx)),
        )
        .children(start.unfinished.is_none().then(|| begin(start.ready, cx)))
        .children(others(start, cx))
        .child(
            button("device-check-normal", leave, Weight::Plain)
                .on_click(pressed(&None, Press::Normal, cx))
                .children(qa_ax::mark(ids::CHECK_NORMAL, leave)),
        )
        .children(paused.then(|| muted("画面の端に出る「確認を続ける」で、ここに戻れます。")))
        .children(failures.map(|failures| redo_lists(failures, start.ready, cx)))
        .children(start.unfinished.is_some().then(|| ends(start.ready, cx)))
        .child(muted(BORROWS))
        .into_any_element()
}

fn begin(ready: bool, cx: &mut Context<Smoke>) -> AnyElement {
    const BEGIN: &str = "実機確認を始める";
    button("device-check-begin", BEGIN, look(ready, true))
        .on_click(pressed(&None, Press::Begin, cx))
        .children(qa_ax::mark(ids::CHECK_BEGIN, BEGIN))
        .into_any_element()
}

/// Each further session for this device, with how long it takes.
fn others(start: &Start, cx: &mut Context<Smoke>) -> Vec<AnyElement> {
    let (ready, unfinished) = (start.ready, start.unfinished.is_some());
    let offers = start.others.iter().enumerate();
    offers
        .map(|(index, offer)| {
            let press = Press::BeginOther(offer.id.clone());
            let button = button(
                ("device-check-begin-other", index),
                offer.title.clone(),
                look(ready, false),
            );
            let button = if unfinished {
                button.on_click(asks_first(press, ready, cx))
            } else {
                button.on_click(pressed(&None, press, cx))
            };
            column()
                .gap(px(metric::TIGHT_GAP))
                .child(button)
                .child(muted(offer.about.clone()))
                .into_any_element()
        })
        .collect()
}

/// The unfinished session is what the owner most likely came for.
fn go_on(rest: &Rest, ready: bool, cx: &mut Context<Smoke>) -> AnyElement {
    const GO_ON: &str = "続きから";
    column()
        .gap(px(metric::TIGHT_GAP))
        .child(
            button("device-check-continue", GO_ON, look(ready, true))
                .on_click(pressed(&None, Press::GoOn, cx))
                .children(qa_ax::mark(ids::CHECK_CONTINUE, GO_ON)),
        )
        .child(muted(rest.line.clone()))
        .into_any_element()
}

/// Both end the record, so both ask once more.
fn ends(ready: bool, cx: &mut Context<Smoke>) -> AnyElement {
    const END: &str = "ここで終える";
    const AFRESH: &str = "最初から始める";
    row()
        .child(
            button("device-check-begin", AFRESH, look(ready, false))
                .on_click(asks_first(Press::Begin, ready, cx))
                .children(qa_ax::mark(ids::CHECK_BEGIN, AFRESH)),
        )
        .child(
            button("device-check-end", END, look(ready, false))
                .on_click(asks_first(Press::End, ready, cx))
                .children(qa_ax::mark(ids::CHECK_END, END)),
        )
        .into_any_element()
}

fn asks_first(
    press: Press,
    ready: bool,
    cx: &mut Context<Smoke>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    on_tap(cx, move |this, cx| {
        this.device_check.look.confirm = ready.then(|| press.clone());
        cx.notify();
    })
}

fn confirm_page(rest: &Rest, press: &Press, cx: &mut Context<Smoke>) -> AnyElement {
    const BACK: &str = "戻る";
    let yes = match press {
        Press::Begin => "終えて、最初から始める",
        Press::BeginOther(_) => "終えて、別の確認を始める",
        _ => "終える",
    };
    let (press, done) = (press.clone(), rest.done);
    column()
        .child(title("今の記録を終えますか"))
        .child(div().child(if rest.ahead == 0 {
            format!("{done}個の結果は残ります。この記録の続きはできなくなります。")
        } else {
            format!(
                "{done}個までの結果は残ります。残りの{}個は「ここまで来なかった」と記録し、この記録の続きはできなくなります。",
                rest.ahead
            )
        }))
        .child(
            row()
                .child(
                    button("device-check-end-now", yes, Weight::Plain)
                        .on_click(on_tap(cx, move |this, cx| {
                            this.device_check.look.confirm = None;
                            this.press_device_check(None, press.clone(), cx);
                        }))
                        .children(qa_ax::mark(ids::CHECK_END_NOW, yes)),
                )
                .child(
                    button("device-check-back", BACK, Weight::Primary)
                        .on_click(on_tap(cx, |this, cx| {
                            this.device_check.look.confirm = None;
                            cx.notify();
                        }))
                        .children(qa_ax::mark(ids::CHECK_BACK, BACK)),
                ),
        )
        .into_any_element()
}

pub(super) fn summary_page(summary: &Summary, cx: &mut Context<Smoke>) -> AnyElement {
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
                .children(
                    (summary.recorded > 0)
                        .then(|| count("値を記録した", summary.recorded, color::ACCENT)),
                )
                .child(count("違う", summary.failed, color::RED))
                .child(count("見られなかった", summary.not_observed, color::YELLOW))
                .children((summary.not_reached > 0).then(|| {
                    count("ここまで来なかった", summary.not_reached, color::MUTED)
                }))
                .child(count(
                    "今はできなかった",
                    summary.not_possible,
                    color::MUTED,
                )),
        )
        .child("結果はこのiPadに保存しました。Macで just ipad-session-results を実行すると取り込めます。")
        // Above the lists, which can be longer than the window.
        .child(
            button("device-check-close", CLOSE, Weight::Primary)
                .on_click(pressed(&None, Press::Close, cx))
                .children(qa_ax::mark(ids::CHECK_CLOSE, CLOSE)),
        )
        .child(redo_lists(&summary.failures, summary.ready, cx))
        .into_any_element()
}

/// What failed or was left open, each with why, and the gesture before this page,
/// with a way back to each.
fn redo_lists(failures: &Failures, ready: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let mut listed = 0;
    let mut list = |heading: String, some: &[Failure]| {
        let first = listed;
        listed += some.len();
        (!some.is_empty()).then(|| {
            let rows = some.iter().enumerate().map(|(index, one)| {
                let redo = failures.redo && one.waits_for.is_none();
                let redo = redo.then(|| self::redo(one, first + index, ready, cx));
                redo_row(one, redo)
            });
            column()
                .gap(px(metric::INLINE_GAP))
                .child(div().child(heading))
                .children(rows.collect::<Vec<_>>())
        })
    };
    let (wrong, open) = (failures.all.len(), failures.open.len());
    column()
        .children(list(format!("違った操作（{wrong}個）"), &failures.all))
        .children(list(
            format!("できなかった操作、見られなかった操作（{open}個）"),
            &failures.open,
        ))
        .children(list(
            "直前の操作。答えを押し間違えたときは、やり直せます。".to_owned(),
            failures.last.as_slice(),
        ))
        .into_any_element()
}

fn redo(one: &Failure, index: usize, ready: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let press = Press::Redo(one.gesture.clone());
    button(("device-check-redo", index), REDO, look(ready, false))
        .flex_none()
        .on_click(pressed(&None, press, cx))
        .children(if index == 0 {
            qa_ax::mark(ids::CHECK_REDO_1, REDO)
        } else {
            None
        })
        .into_any_element()
}

/// How many of a gesture's reasons are listed. The results hold all of them, and one
/// that is left out alone would take the place of its own line.
pub(super) fn listed(reasons: usize) -> usize {
    const MOST: usize = 4;
    if reasons > MOST + 1 { MOST } else { reasons }
}

fn redo_row(one: &Failure, redo: Option<AnyElement>) -> gpui::Div {
    let shown = listed(one.lines.len());
    let more = one.lines.len() - shown;
    let title = div().font_weight(weight::SEMIBOLD).child(one.title.clone());
    let text = div().flex_1().min_w_0().child(title);
    div()
        .flex()
        .items_start()
        .gap(px(metric::INLINE_GAP))
        .child(
            text.children(one.lines.iter().take(shown).cloned().map(muted))
                .children((more > 0).then(|| muted(format!("ほか{more}件"))))
                .children(one.waits_for.as_ref().map(|first| {
                    muted(format!("先に「{first}」をやり直すと、これもやり直せます。"))
                })),
        )
        .children(redo)
}
