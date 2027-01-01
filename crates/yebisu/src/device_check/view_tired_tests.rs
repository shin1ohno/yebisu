//! A tired owner at the card: a second tap where the first one was, a card that
//! will not open, a keyboard over it. None of it may put a result into the record
//! that nobody meant, or keep the owner from going on.
use super::*;
use crate::device_check::view_model::Turn;
use serde_json::{Value, json};
use yebisu_check::catalog::Catalog;

fn catalog_of(gestures: Value) -> Catalog {
    let text = json!({"id": "tired", "stages": [{"id": "s", "title": "外付けキーボードで打つ",
        "setup": ["キーボードをつなぎます。", "入力を英字に切り替えます。"]}], "gestures": gestures});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

/// Typing, and two questions about it with a list of choices each.
fn questions(id: &str) -> Value {
    let question = |question: &str, ask: &str| {
        let choices = [
            "文の終わりのそば",
            "カーソルの元の位置",
            "画面の別の場所",
            "見ていなかった",
        ];
        let choices = choices.iter().enumerate();
        let choices: Vec<Value> = choices
            .map(|(at, label)| json!({"id": format!("c{at}"), "label": label}))
            .collect();
        json!({"id": question, "ask": ask, "choices": choices})
    };
    let claim = |question: &str| {
        json!({"items": [format!("i/{id}/{question}")], "say": "候補ウィンドウの場所", "source": "eye",
            "checks": [
                {"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}},
                {"check": "answer", "question": question, "is": ["c0"], "unsure": ["c3"]}]})
    };
    json!({"id": id, "stage": "s", "title": "文を変換し、途中の文節を選ぶ", "seconds": 30, "free_input": true,
        "steps": ["下の文を打ってスペースで変換し、右の矢印キーで「日本語を」を選びます。",
                  "スペースで候補を出し、場所を見てから Return で確定します。"],
        "text": "きょうはにほんごをにゅうりょくする",
        "questions": [question("one", "候補ウィンドウはどこに出ていましたか"),
                      question("two", "確定したあと、文はどこに出ていましたか")],
        "claims": [claim("one"), claim("two")]})
}

/// What a tap can change: the gesture and attempt, its turn, whether the reasons
/// are open, the answers so far, and the number of results.
#[derive(Clone, Debug, PartialEq)]
struct Stand {
    drawn: Drawn,
    page: &'static str,
    turn: Option<Turn>,
    reasons: bool,
    answers: Vec<Option<String>>,
    results: usize,
}

fn stand(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Stand {
    view.update(cx, |this, _| {
        let check = &this.device_check;
        let run = check.run();
        let (page, turn) = match &check.card {
            Some(Card::Start(_)) if check.look.confirm.is_some() => ("confirm", None),
            Some(Card::Start(_)) => ("start", None),
            Some(Card::Setup(_)) => ("setup", None),
            Some(Card::Step(step)) => ("step", Some(step.turn.clone())),
            Some(Card::Summary(_)) => ("summary", None),
            Some(Card::Paused(_)) => ("paused", None),
            None => ("none", None),
        };
        let answer = |question| {
            run.and_then(|run| run.session.answered(question))
                .map(str::to_owned)
        };
        Stand {
            drawn: run.and_then(Run::drawn),
            page,
            turn,
            reasons: check.look.reasons,
            answers: ["one", "two"].into_iter().map(answer).collect(),
            results: run.map_or(0, |run| run.session.results().len()),
        }
    })
}

const CHOICES: [&str; 8] = [
    "device-check-choice-0",
    "device-check-choice-1",
    "device-check-choice-2",
    "device-check-choice-3",
    "device-check-choice-4",
    "device-check-choice-5",
    "device-check-choice-6",
    "device-check-choice-7",
];

/// Two taps at one place. What the second one did that the first had not.
fn twice(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    button: &'static str,
) -> Option<(Stand, Stand)> {
    cx.executor().advance_clock(read::READING);
    let at = bounds(cx, button).center();
    let mut stands = Vec::new();
    for _ in 0..2 {
        touch(cx, TouchPhase::Started, at);
        touch(cx, TouchPhase::Ended, at);
        cx.run_until_parked();
        draw(view, cx);
        stands.push(stand(view, cx));
    }
    let second = stands.pop()?;
    let first = stands.pop()?;
    (first != second).then_some((first, second))
}

/// The start page with buttons that work.
fn page_ready(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(
        view,
        cx,
        "the start page",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
    );
    draw(view, cx);
}

/// The iPad upright and on its side, a third of the screen, and the window above
/// a docked keyboard.
const WINDOWS: [(f32, f32, f32); 5] = [
    (1032., 1376., 0.),
    (1376., 1032., 0.),
    (834., 1210., 0.),
    (375., 1000., 0.),
    (375., 700., 290.),
];

fn window(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    (width, height, keyboard): (f32, f32, f32),
) {
    cx.simulate_resize(size(px(width), px(height)));
    view.update(cx, |this, _| {
        this.shell.fit.insets = Some(WindowInsets {
            safe_area: Edges {
                top: px(24.),
                bottom: px(20.),
                ..Edges::default()
            },
            ime: Edges {
                bottom: px(keyboard),
                ..Edges::default()
            },
            ..WindowInsets::default()
        });
    });
    draw(view, cx);
}

/// A second tap follows the first by a few tenths of a second. By then another
/// button lies there, which nobody has read. On the setup page that one would give
/// a reason why the whole stage cannot be done.
#[gpui::test]
fn a_second_tap_on_the_setup_page_skips_no_stage(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for of in WINDOWS {
        let bench = Bench::new("tired-setup");
        let mut cx = cx.clone();
        let many = json!([questions("a"), questions("b")]);
        let (view, cx) = bench.launch(catalog_of(many), &mut cx);
        press(&view, cx, Press::Begin);
        window(&view, cx, of);
        for button in ["device-check-skip-stage", "device-check-ready"] {
            if let Some((first, second)) = twice(&view, cx, button) {
                wrong.push(format!("{of:?} {button}: {first:?}\n    then {second:?}"));
                break;
            }
            look(&view, cx, |look| look.reasons = false);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Sets what the card shows besides the gesture.
fn look(view: &Entity<Smoke>, cx: &mut VisualTestContext, set: impl FnOnce(&mut Look)) {
    view.update(cx, |this, cx| {
        set(&mut this.device_check.look);
        cx.notify();
    });
    draw(view, cx);
}

#[gpui::test]
fn a_second_tap_on_the_card_does_nothing_more(cx: &mut TestAppContext) {
    let bench = Bench::new("tired-twice");
    let many: Vec<Value> = (0..60).map(|at| questions(&format!("g{at}"))).collect();
    let (view, cx) = bench.launch(catalog_of(json!(many)), cx);
    let mut wrong = Vec::new();
    let mut tap = |cx: &mut VisualTestContext, of: (f32, f32, f32), button: &'static str| {
        if cx.debug_bounds(button).is_none() {
            wrong.push(format!("{of:?}: no {button}"));
        } else if let Some((first, second)) = twice(&view, cx, button) {
            wrong.push(format!("{of:?} {button}: {first:?}\n    then {second:?}"));
        }
    };
    first_turn(&view, cx);
    for of in WINDOWS {
        window(&view, cx, of);
        for button in [
            "device-check-cannot",
            "device-check-again",
            "device-check-nothing",
            "device-check-keep",
        ] {
            look(&view, cx, |look| look.reasons = false);
            tap(cx, of, button);
        }
        for choice in CHOICES {
            press(&view, cx, Press::Again);
            received("x");
            draw(&view, cx);
            // The others are reached by a pan.
            let end = bounds(cx, "device-check-cannot").top() - px(10.);
            if bounds(cx, choice).bottom() < end {
                tap(cx, of, choice);
            }
        }
        press(&view, cx, Press::Again);
        received("x");
        press(
            &view,
            cx,
            Press::Answer {
                question: "two".into(),
                choice: "c1".into(),
            },
        );
        draw(&view, cx);
        assert_eq!(stand(&view, cx).turn, Some(Turn::Failed));
        tap(cx, of, "device-check-keep");
        press(&view, cx, Press::Cannot("今日は時間がない"));
        draw(&view, cx);
        finger(cx, "device-check-cannot");
        draw(&view, cx);
        tap(cx, of, "device-check-reason-3");
        press(&view, cx, Press::Pause);
        page_ready(&view, cx);
        for button in ["device-check-end", "device-check-begin"] {
            tap(cx, of, button);
            look(&view, cx, |look| look.confirm = None);
        }
        if stand(&view, cx).page != "start" {
            break;
        }
        press(&view, cx, Press::GoOn);
        press(&view, cx, Press::Ready);
        owners_turn(&view, cx);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
