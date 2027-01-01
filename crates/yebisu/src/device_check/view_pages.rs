//! The pages over the whole app: before a session, while it is paused, and after
//! it. What failed is listed there, and can be done again.
use super::*;
use crate::device_check::view_model::{Failures, Rest, Start, Summary};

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
        .child(div().child(start.about.clone()))
        .children(
            start
                .unfinished
                .as_ref()
                .map(|rest| go_on(rest, start.ready, cx)),
        )
        .children(start.unfinished.is_none().then(|| begin(start.ready, cx)))
        .child(
            button("device-check-normal", leave, Weight::Plain)
                .on_click(pressed(&None, Press::Normal, cx))
                .children(qa_ax::mark(ids::CHECK_NORMAL, leave)),
        )
        .children(paused.then(|| muted("画面の端に出る「確認を続ける」で、ここに戻れます。")))
        .children(failures.and_then(|failures| failure_list(failures, start.ready, cx)))
        .children(start.unfinished.is_some().then(|| ends(start.ready, cx)))
        // Nothing handles a touch on it, so a UI test touches it first.
        .child(
            muted(BORROWS)
                .relative()
                .children(qa_ax::mark(ids::CHECK_ABOUT, BORROWS)),
        )
        .into_any_element()
}

fn begin(ready: bool, cx: &mut Context<Smoke>) -> AnyElement {
    const BEGIN: &str = "実機確認を始める";
    button("device-check-begin", BEGIN, look(ready, true))
        .on_click(pressed(&None, Press::Begin, cx))
        .children(qa_ax::mark(ids::CHECK_BEGIN, BEGIN))
        .into_any_element()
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
    let yes = if *press == Press::Begin {
        "終えて、最初から始める"
    } else {
        "終える"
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
                .child(count(
                    "今はできなかった",
                    summary.not_possible,
                    color::MUTED,
                )),
        )
        .children(failure_list(&summary.failures, summary.ready, cx))
        .child("結果はこのiPadに保存しました。Macで just ipad-session-results を実行すると取り込めます。")
        .child(
            button("device-check-close", CLOSE, Weight::Primary)
                .on_click(pressed(&None, Press::Close, cx))
                .children(qa_ax::mark(ids::CHECK_CLOSE, CLOSE)),
        )
        .into_any_element()
}

/// What failed, with the recorded reasons, and a way back to each gesture.
fn failure_list(failures: &Failures, ready: bool, cx: &mut Context<Smoke>) -> Option<AnyElement> {
    if failures.all.is_empty() {
        return None;
    }
    let rows = failures.all.iter().enumerate().map(|(index, failure)| {
        let redo = failures.redo.then(|| {
            let press = Press::Redo(failure.gesture.clone());
            button(("device-check-redo", index), REDO, look(ready, false))
                .flex_none()
                .on_click(pressed(&None, press, cx))
                .children(if index == 0 {
                    qa_ax::mark(ids::CHECK_REDO_1, REDO)
                } else {
                    None
                })
        });
        div()
            .flex()
            .items_start()
            .gap(px(metric::INLINE_GAP))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(weight::SEMIBOLD)
                            .child(failure.title.clone()),
                    )
                    .children(failure.lines.iter().cloned().map(muted)),
            )
            .children(redo)
    });
    let list = column()
        .gap(px(metric::INLINE_GAP))
        .child(div().child(format!("違った操作（{}個）", failures.all.len())))
        .children(rows);
    Some(list.into_any_element())
}
