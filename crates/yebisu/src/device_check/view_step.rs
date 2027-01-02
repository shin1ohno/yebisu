//! What the card says in a session: the setup of a stage, and a gesture with its
//! questions, its claims and the ways on.
use super::*;
use crate::device_check::{
    view_model::{ANSWERED, BROKEN, Claim, Question, REASONS},
    view_words::{plainly, record_says},
};
use yebisu_check::session::Unsettled;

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

pub(super) fn setup_card(
    app: &Smoke,
    setup: &Setup,
    cx: &mut Context<Smoke>,
) -> (AnyElement, AnyElement) {
    const READY: &str = "準備できた";
    const SKIP: &str = "今は準備できない";
    let body = column()
        .gap(px(metric::INLINE_GAP))
        .child(title(setup.title.clone()))
        .child(muted(format!(
            "操作{}個、約{}分。始める前に用意してください。",
            setup.gestures, setup.minutes
        )))
        .children(needs_line(&setup.needs))
        .children(setup.lines.iter().map(|line| bullet("・", line.clone())))
        .children(setup.copy.as_ref().map(|text| {
            let label = format!("「{text}」をコピーする");
            button("device-check-copy", label, Weight::Plain).on_click(pressed(
                &setup.drawn,
                Press::Copy(text.clone()),
                cx,
            ))
        }))
        .into_any_element();
    if app.device_check.look.reasons {
        return (body, reasons(&setup.drawn, Some(setup.gestures), cx));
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

fn open_reasons(cx: &mut Context<Smoke>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    on_tap(cx, |this, cx| {
        this.device_check.look.reasons = true;
        cx.notify();
    })
}

/// The short list of reasons, and the way back. `stage` is how many gestures it
/// is about when it is not about one.
fn reasons(drawn: &Drawn, stage: Option<usize>, cx: &mut Context<Smoke>) -> AnyElement {
    const BACK: &str = "戻る";
    let what = stage.map_or_else(String::new, |count| {
        format!("この準備が要る操作{count}個を")
    });
    let mut list = row().child(muted(format!(
        "理由を選ぶと、{what}できなかったこととして記録して次へ進みます。あとで「中断」からやり直せます。",
    )));
    for (index, reason) in REASONS.into_iter().enumerate() {
        let press = if stage.is_some() {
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
        button("device-check-back", BACK, Weight::Primary)
            .on_click(on_tap(cx, |this, cx| {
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

pub(super) fn step_card(
    app: &Smoke,
    step: &Step,
    cx: &mut Context<Smoke>,
) -> (AnyElement, AnyElement) {
    let attempt = (step.attempt > 1).then(|| muted(format!("{}回目", step.attempt)));
    let notice = match &step.turn {
        Turn::Preparing => Some(muted("アプリが準備しています。少し待ってください。")),
        Turn::Broken(why) => Some(muted(format!("{BROKEN}：{why}")).text_color(rgb(color::RED))),
        Turn::Unsettled(why) => Some(muted(match why {
            Unsettled::Left => {
                "途中でほかの画面に移り、変換中の文が消えました。もう一度やってください。"
            }
            Unsettled::Unseen => {
                "見ていなかったので、まだ決まりません。もう一度やると答えられます。"
            }
            Unsettled::Missed => "質問に答える前に画面が変わりました。もう一度やると答えられます。",
            Unsettled::Unanswered => "操作は記録できています。あとは下の質問に答えてください。",
            Unsettled::Nothing => {
                "この操作はまだ記録にありません。手順を見て、もう一度操作してください。"
            }
            Unsettled::Rounds => {
                "反応がないと答えたものは、記録にも残っていません。ほかは記録できました。"
            }
        })),
        Turn::Failed if step.goes_on_failed() => Some(muted(
            "違う結果がありました。残りも、下に出るとおりに続けてください。",
        )),
        Turn::Failed => Some(muted(
            "操作や入力を間違えただけなら、「もう一度」を押します。そうでなければ記録して次へ進みます。あとで「中断」からもやり直せます。",
        )),
        Turn::Open | Turn::Settled => None,
    };
    let claims = step.claims.iter();
    let (wrong, other): (Vec<&Claim>, Vec<&Claim>) =
        claims.partition(|claim| matches!(claim.state, State::Wrong(_)));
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
        // What is wrong comes before what to do: that is done.
        .children(wrong.into_iter().map(claim_line))
        .children(needs_line(&step.needs))
        .children(step.round.as_ref().map(drawing::round))
        .children(step.hints.iter().map(|line| {
            div()
                .font_weight(weight::MEDIUM)
                .text_color(rgb(color::ACCENT))
                .child(line.clone())
        }))
        .child(
            column()
                .gap(px(metric::INLINE_GAP))
                .debug_selector(|| "device-check-steps".into())
                .children(step.steps.iter().enumerate().map(|(index, line)| {
                    let (mark, ink) = match step.at {
                        Some(at) if index < at => ("✓".to_owned(), color::MUTED),
                        Some(at) if index > at => (format!("{}.", index + 1), color::MUTED),
                        _ => (format!("{}.", index + 1), color::TEXT),
                    };
                    bullet(mark, line.clone()).text_color(rgb(ink))
                })),
        )
        .children(step.text.clone().map(|text| prompt(app, text)))
        .children(step.questions.iter().map(|question| {
            let first = choice;
            choice += question.choices.len();
            ask(app, step, question, first, cx)
        }))
        .children(other.into_iter().map(claim_line))
        .into_any_element();
    let actions = if app.device_check.look.reasons {
        reasons(&step.drawn, None, cx)
    } else {
        step_actions(step, cx)
    };
    (body, actions)
}

fn step_actions(step: &Step, cx: &mut Context<Smoke>) -> AnyElement {
    const AGAIN: &str = "もう一度";
    const CANNOT: &str = "今はできない";
    // It begins with what the owner did, which neither of the others does, and
    // stands apart from them.
    const NOTHING: &str = "操作したのに反応がない";
    const KEEP: &str = "失敗として記録して次へ";
    const UNSEEN: &str = "見られなかったと記録して次へ";
    const NEXT: &str = "記録して次へ";
    let mut ways = row().child(
        button("device-check-cannot", CANNOT, Weight::Plain)
            .on_click(open_reasons(cx))
            .children(qa_ax::mark(ids::CHECK_CANNOT, CANNOT)),
    );
    if step.turn != Turn::Preparing {
        let look = match step.turn {
            Turn::Failed if step.goes_on_failed() => Weight::Plain,
            Turn::Failed | Turn::Unsettled(_) | Turn::Broken(_) => Weight::Primary,
            _ => Weight::Plain,
        };
        ways = ways.child(
            button("device-check-again", AGAIN, look)
                .on_click(pressed(&step.drawn, Press::Again, cx))
                .children(qa_ax::mark(ids::CHECK_AGAIN, AGAIN)),
        );
    }
    let onward = match step.turn {
        // The rest would be lost with it.
        Turn::Failed if step.goes_on_failed() => None,
        Turn::Failed => Some((KEEP, Press::Keep)),
        Turn::Unsettled(_) => Some((UNSEEN, Press::Keep)),
        Turn::Broken(_) => Some((NEXT, Press::Cannot(BROKEN))),
        _ => None,
    };
    let ways = ways.children(onward.map(|(label, press)| {
        button("device-check-keep", label, Weight::Plain)
            .on_click(pressed(&step.drawn, press, cx))
            .children(qa_ax::mark(ids::CHECK_KEEP, label))
    }));
    let open = step.turn == Turn::Open || step.goes_on_failed();
    let nothing = (open && step.hand).then(|| {
        button("device-check-nothing", NOTHING, Weight::Plain)
            .on_click(pressed(&step.drawn, Press::Nothing, cx))
            .children(qa_ax::mark(ids::CHECK_NOTHING, NOTHING))
    });
    div()
        .flex()
        .flex_wrap()
        .gap(px(metric::INLINE_GAP))
        .children(nothing)
        // To the other side, also alone on a row of its own.
        .child(ways.flex_1())
        .into_any_element()
}

/// In the terminal's own font: what has to be typed looks as it will there.
fn prompt(app: &Smoke, line: String) -> AnyElement {
    div()
        .font_family(app.terminal.font.family.clone())
        .id("device-check-prompt")
        .debug_selector(|| "device-check-prompt".into())
        .p(px(metric::INSET))
        .rounded(px(radius::CARD))
        .bg(rgb(color::BACKGROUND))
        .text_points(PROMPT)
        .child(line)
        .into_any_element()
}

/// From so many choices on they stand in two columns where the card is wide enough.
const IN_COLUMNS: usize = 4;

fn ask(
    app: &Smoke,
    step: &Step,
    question: &Question,
    first: usize,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    // Only the owner's turn takes answers.
    let open = !question.answered && !matches!(step.turn, Turn::Preparing | Turn::Broken(_));
    let columns = question.choices.len() >= IN_COLUMNS && app.device_check.look.wide;
    let choices = question.choices.iter().enumerate().map(|(index, choice)| {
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
        .when(columns, |button| button.w(relative(0.49)))
        .when(open, |button| {
            button.on_click(pressed(&step.drawn, press, cx))
        })
        .children(choice_mark(first + index, choice.label.clone()))
    });
    let choices: Vec<_> = choices.collect();
    column()
        .gap(px(metric::TIGHT_GAP))
        .child(
            div()
                .font_weight(weight::MEDIUM)
                .child(question.ask.clone()),
        )
        .children(
            question
                .drawing
                .as_ref()
                .map(|one| drawing::drawing(app, one)),
        )
        .child(if columns {
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_y(px(metric::TIGHT_GAP))
                .children(choices)
        } else {
            column().gap(px(metric::TIGHT_GAP)).children(choices)
        })
        .into_any_element()
}

fn claim_line(claim: &Claim) -> AnyElement {
    let (word, ink, why) = match &claim.state {
        State::Waiting => ("まだ", color::MUTED, None),
        State::Seen => ("確認できた", color::GREEN, None),
        State::Recorded => ("記録した", color::ACCENT, None),
        // An answer of the owner's is in the owner's words already.
        State::Wrong(why) if why.starts_with(ANSWERED) => {
            ("違う", color::RED, Some(vec![why.clone()]))
        }
        State::Wrong(why) => {
            let why = vec![plainly(why).to_owned(), record_says(why)];
            ("違う", color::RED, Some(why))
        }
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
                .children(claim.notes.clone().map(muted))
                .children(why.into_iter().flatten().map(muted)),
        )
        .into_any_element()
}
