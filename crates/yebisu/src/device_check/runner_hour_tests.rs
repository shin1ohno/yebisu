//! An hour of gestures: the ways on when nothing decides one, back to a failed
//! one, a pause that gives the terminal back, and the end before the end.
use super::{tests::*, *};
use crate::device_check::{
    bench_tests::*,
    store::STATE,
    view_model::{Rest, State, Step, Turn},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::time::Duration;
use yebisu_check::{
    event::{KeyPhase, Origin, Outcome, Phase as Lifecycle},
    session::{Standing, Unsettled},
};

pub(super) fn catalog_of(gestures: Value) -> Catalog {
    let text = json!({"id": "hour", "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": gestures});
    Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

pub(super) fn gesture_of(id: &str, more: Value) -> Value {
    let mut gesture = json!({"id": id, "stage": "s", "title": id, "steps": ["."],
        "seconds": 60, "free_input": true});
    if let (Value::Object(gesture), Value::Object(more)) = (&mut gesture, more) {
        gesture.extend(more);
    }
    gesture
}

/// Types its own name.
pub(super) fn word(id: &str) -> Value {
    json!({"id": id, "stage": "s", "title": format!("{id} と打つ"), "steps": ["."],
        "seconds": 60, "claims": [{"items": [format!("i/{id}")], "say": format!("{id} が届く"),
        "source": "hand", "checks": [{"check": "receives", "stream": id}]}]})
}

pub(super) fn words() -> Catalog {
    catalog_of(json!([word("a"), word("b"), word("c")]))
}

pub(super) fn step(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Step {
    poll_ahead(view, cx, Duration::ZERO);
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Step(step)) => step.clone(),
        other => panic!("no step: {other:?}"),
    })
}

pub(super) fn rest(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Rest {
    wait(
        view,
        cx,
        "the start page",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
    );
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Start(start)) => start.unfinished.clone(),
        _ => None,
    })
    .unwrap_or_else(|| panic!("nothing is unfinished"))
}

pub(super) fn summary_of(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Summary {
    wait(
        view,
        cx,
        "the summary",
        |this| matches!(&this.device_check.card, Some(Card::Summary(summary)) if summary.ready),
    );
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Summary(summary)) => summary.clone(),
        other => panic!("no summary: {other:?}"),
    })
}

/// Types `text` in the running gesture, and keeps what comes of it.
pub(super) fn types(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    received(text);
    poll_ahead(view, cx, Duration::ZERO);
    if standing(view, cx) == Standing::Failed {
        press(view, cx, Press::Keep);
        return;
    }
    // Each look is later than all before it, in this gesture and the last ones.
    let now = drawn_of(view, cx);
    for later in 1..200 {
        poll_ahead(view, cx, QUIET * later);
        if drawn_of(view, cx) != now {
            return;
        }
    }
    panic!("{now:?} does not close");
}

fn drawn_of(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Drawn {
    view.update(cx, |this, _| this.device_check.run().and_then(Run::drawn))
}

pub(super) fn whys(results: &Value) -> Vec<(String, String)> {
    let claims = results["claims"].as_array().into_iter().flatten();
    let field = |claim: &Value, name: &str| claim[name].as_str().unwrap_or_default().to_owned();
    claims
        .map(|claim| (field(claim, "gesture"), field(claim, "why")))
        .collect()
}

pub(super) fn answer(question: &str, choice: &str) -> Press {
    Press::Answer {
        question: question.into(),
        choice: choice.into(),
    }
}

#[gpui::test]
fn nothing_happened_fails_at_once_what_the_hand_had_done(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-nothing");
    let dead = gesture_of(
        "dead",
        json!({"claims": [{"items": ["i/1"], "say": "タブが開く", "source": "hand",
            "only_if": [{"check": "seen", "times": {"at_least": 1},
                "what": {"is": "key", "chord": "cmd-t", "origin": "hardware"}}],
            "checks": [{"check": "seen", "times": {"exactly": 1},
                "what": {"is": "request", "method": "tab.create"}}]}]}),
    );
    let (view, cx) = bench.launch(catalog_of(json!([dead, word("a")])), cx);
    first_turn(&view, cx);
    // Nothing of the hand is in the record: that is said, and nothing fails.
    press(&view, cx, Press::Nothing);
    let card = step(&view, cx);
    assert_eq!(card.turn, Turn::Unsettled(Unsettled::Nothing));
    tap::record(|| Event::Key {
        phase: KeyPhase::Down,
        chord: "cmd-t".into(),
        origin: Origin::Hardware,
        outcome: Outcome::Swallowed,
        usage: None,
        characters: None,
    });
    assert_eq!(step(&view, cx).turn, Turn::Open, "another try");
    press(&view, cx, Press::Nothing);
    let card = step(&view, cx);
    assert_eq!(card.turn, Turn::Failed);
    assert!(matches!(&card.claims[0].state, State::Wrong(why) if why.contains("tab.create")));
    press(&view, cx, Press::Keep);
    assert_eq!(gesture(&view, cx).0, "a");
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results()), [pair("i/1", "fail")]);
    let log = bench.log();
    let said = log.iter().filter(|e| e.event == Event::NothingHappened);
    assert_eq!(said.count(), 2);
}

pub(super) fn moments() -> Catalog {
    let choices = json!([{"id": "yes", "label": "はい"}, {"id": "no", "label": "いいえ"},
        {"id": "unseen", "label": "見ていなかった"}]);
    let claim = |question: &str| {
        json!({"items": [format!("i/{question}")], "say": format!("{question} は正しい"),
            "source": "eye", "checks": [
                {"check": "seen", "what": {"is": "any_input"}, "times": {"at_least": 1}},
                {"check": "answer", "question": question, "is": ["yes"], "unsure": ["unseen"]}]})
    };
    catalog_of(json!([
        gesture_of(
            "moment",
            json!({"claims": [claim("away"), claim("plain")], "questions": [
                {"id": "away", "ask": "隠れましたか", "choices": choices,
                 "when": {"is": "lifecycle", "phase": "inactive"},
                 "holds_until": {"is": "lifecycle", "phase": "active"}},
                {"id": "plain", "ask": "見えましたか", "choices": choices}]})
        ),
        word("a")
    ]))
}

/// Questions as the card shows them: id, and the choice that was made.
fn asked(card: &Step) -> Vec<(String, Option<String>)> {
    let questions = card.questions.iter();
    questions
        .map(|question| {
            let chosen = question.choices.iter().find(|choice| choice.chosen);
            (question.id.clone(), chosen.map(|choice| choice.id.clone()))
        })
        .collect()
}

#[gpui::test]
fn a_question_about_a_moment_is_on_the_card_while_that_lasts(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-moment");
    let (view, cx) = bench.launch(moments(), cx);
    first_turn(&view, cx);
    received("x");
    let turns = |phase| tap::record(move || Event::Lifecycle { phase, utc: None });
    let plain = |choice: Option<&str>| ("plain".to_owned(), choice.map(str::to_owned));
    let away = |choice: Option<&str>| ("away".to_owned(), choice.map(str::to_owned));
    let card = step(&view, cx);
    assert_eq!(asked(&card), [plain(None)]);
    // Nor does its claim say what would be right.
    assert!(
        card.claims
            .iter()
            .all(|claim| !claim.say.contains("正しい"))
    );
    press(&view, cx, answer("plain", "yes"));
    turns(Lifecycle::Inactive);
    let card = step(&view, cx);
    assert_eq!(asked(&card), [away(None), plain(Some("yes"))]);
    assert!(card.questions[0].passes);
    turns(Lifecycle::Active);
    let card = step(&view, cx);
    assert_eq!(asked(&card), [plain(Some("yes"))]);
    assert_eq!(card.turn, Turn::Unsettled(Unsettled::Missed));
    // A tap that was on its way is no answer, and no error either.
    press(&view, cx, answer("away", "no"));
    assert_eq!(standing(&view, cx), Standing::Open);
    assert!(view.update(cx, |this, _| this.device_check.warning().is_none()));
    // The next moment asks anew, and its first answer counts.
    turns(Lifecycle::Inactive);
    assert_eq!(step(&view, cx).turn, Turn::Open);
    press(&view, cx, answer("away", "yes"));
    press(&view, cx, answer("away", "no"));
    assert_eq!(asked(&step(&view, cx))[0], away(Some("yes")));
    assert_eq!(standing(&view, cx), Standing::Settled);
}

/// 「見ていなかった」 used to leave the gesture open for good.
#[gpui::test]
fn what_nobody_saw_goes_on_as_not_observed(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-unseen");
    let (view, cx) = bench.launch(moments(), cx);
    first_turn(&view, cx);
    received("x");
    press(&view, cx, answer("plain", "unseen"));
    assert_eq!(step(&view, cx).turn, Turn::Unsettled(Unsettled::Unseen));
    press(&view, cx, Press::Keep);
    assert_eq!(gesture(&view, cx).0, "a");
    files_written(&view, cx);
    assert_eq!(
        statuses(&bench.results()),
        [
            pair("i/away", "not_observed"),
            pair("i/plain", "not_observed")
        ]
    );
}

#[gpui::test]
fn what_was_only_written_down_is_shown_as_a_value(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-notes");
    let inactive = json!({"is": "lifecycle", "phase": "inactive"});
    let noted = |name: &str, what: Value| json!({"check": "noted", "name": name, "what": what, "given": inactive});
    let claim = |say: &str, checks: Value| json!({"items": [format!("i/{say}")], "say": say, "source": "hand", "checks": checks});
    let input = json!({"pattern": {"is": "any_input"}});
    let (view, cx) = bench.launch(
        catalog_of(json!([gesture_of("n", json!({"claims": [
            claim("一つ", json!([noted("keys", input.clone())])),
            claim("二つ", json!([noted("text", json!("received")), noted("keys", input)])),
            claim("判定", json!([{"check": "receives", "stream": "xy"}, noted("lost", json!("lost_press"))])),
            claim("まだ", json!([{"check": "seen", "what": {"is": "image_pasted"}, "times": {"at_least": 1}}])),
        ]}))])),
        cx,
    );
    first_turn(&view, cx);
    let notes = |card: &Step| -> Vec<_> {
        let claims = card.claims.iter();
        claims
            .map(|claim| (claim.state.clone(), claim.notes.clone()))
            .collect()
    };
    let open = notes(&step(&view, cx));
    assert!(
        open.iter().all(|one| *one == (State::Waiting, None)),
        "{open:?}"
    );
    tap::record(|| Event::Lifecycle {
        phase: Lifecycle::Inactive,
        utc: None,
    });
    received("x");
    received("y");
    poll_ahead(&view, cx, Duration::ZERO);
    // A value is complete after the quiet time.
    poll_ahead(&view, cx, QUIET);
    let value = |text: &str| Some(format!("記録した値：{text}"));
    let shown = view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Step(step)) => notes(step),
        other => panic!("no step: {other:?}"),
    });
    assert_eq!(
        shown,
        [
            (State::Recorded, value("2回")),
            (State::Recorded, value("text：xy、keys：2回")),
            (State::Seen, value("なし")),
            (State::Waiting, None),
        ]
    );
    // Nor is a value a bare pass at the end.
    press(&view, cx, Press::Keep);
    let summary = summary_of(&view, cx);
    assert_eq!(
        (summary.passed, summary.recorded, summary.not_observed),
        (1, 2, 1)
    );
}

#[gpui::test]
fn the_owner_ends_the_session_and_the_rest_is_not_reached(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-end");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    types(&view, cx, "a");
    received("z");
    poll_ahead(&view, cx, Duration::ZERO);
    press(&view, cx, Press::Pause);
    let rest = rest(&view, cx);
    assert_eq!((rest.done, rest.ahead, rest.paused), (1, 2, true));
    press(&view, cx, Press::End);
    let summary = summary_of(&view, cx);
    assert_eq!(
        (summary.passed, summary.failed, summary.not_observed),
        (1, 1, 0)
    );
    assert_eq!(summary.not_reached, 1, "as the page before said it");
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(results["finished"], true);
    let whys = whys(&results);
    // `b` failed before the pause, and its next attempt was none yet.
    assert_eq!(whys.len(), 3, "{whys:?}");
    assert_eq!(whys[2], pair("c", "not reached"));
    assert!(!bench.session().join(STATE).exists());
    bench.log();
    press(&view, cx, Press::Close);
    assert!(view.update(cx, |this, _| this.device_check.card.is_none()));
}

#[gpui::test]
fn a_new_record_ends_the_unfinished_one(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-afresh");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    types(&view, cx, "a");
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    // A name of its own needs another second.
    files_written(&view, cx);
    let old = bench.session();
    let before = old.file_name().map(std::ffi::OsStr::to_owned);
    wait(&view, cx, "another second", |_| {
        let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        before.as_deref() != Some(now.as_ref())
    });
    press(&view, cx, Press::Begin);
    assert_eq!(gesture(&view, cx), ("a".into(), 1));
    files_written(&view, cx);
    assert_eq!(bench.sessions().len(), 2);
    let ended = json(&old.join(crate::device_check::store::RESULTS));
    assert_eq!(ended["finished"], true);
    assert_eq!(
        whys(&ended)[1..],
        [pair("b", "not reached"), pair("c", "not reached")]
    );
    assert!(!old.join(STATE).exists());
}

/// Skipping the last stage on purpose ends the session too, and what a session
/// that began in the middle never came to is written down.
#[gpui::test]
fn the_last_stage_is_skipped_and_every_gesture_has_a_result(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-skip");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    types(&view, cx, "a");
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    press(&view, cx, Press::GoOn);
    press(&view, cx, Press::SkipStage("今日は時間がない"));
    summary_of(&view, cx);
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(results["finished"], true);
    assert_eq!(
        whys(&results),
        [
            pair("a", ""),
            pair("b", "今日は時間がない"),
            pair("c", "今日は時間がない")
        ]
    );
}

#[gpui::test]
fn a_pause_gives_the_terminal_back_and_a_pill_leads_on(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-rest");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    types(&view, cx, "a");
    press(&view, cx, Press::Pause);
    assert!(rest(&view, cx).paused);
    assert!(view.update(cx, |this, _| this.device_check.covers()));
    press(&view, cx, Press::Normal);
    view.update(cx, |this, _| {
        let Some(Card::Paused(line)) = &this.device_check.card else {
            panic!("no pill: {:?}", this.device_check.card);
        };
        assert!(line.contains("1/3"), "{line}");
        assert!(!this.device_check.covers(), "the app is the owner's");
    });
    // Nothing is recorded meanwhile.
    files_written(&view, cx);
    let before = bench.log().len();
    received("of the owner");
    poll_ahead(&view, cx, Duration::from_secs(60));
    files_written(&view, cx);
    assert_eq!(bench.log().len(), before);
    press(&view, cx, Press::Page);
    assert_eq!(rest(&view, cx).done, 1);
    press(&view, cx, Press::GoOn);
    assert_eq!(gesture(&view, cx), ("b".into(), 1));
    assert_eq!(bench.sessions().len(), 1);
}

#[gpui::test]
fn a_failed_gesture_is_done_again_from_the_pause(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-redo");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(words(), cx);
        first_turn(&view, cx);
        types(&view, cx, "x");
        types(&view, cx, "b");
        assert_eq!(gesture(&view, cx).0, "c");
        press(&view, cx, Press::Pause);
        let failures = rest(&view, cx).failures;
        assert!(failures.redo);
        assert_eq!(failures.all.len(), 1);
        assert_eq!(failures.all[0].title, "a と打つ");
        assert!(failures.all[0].lines[0].starts_with("a が届く："));
        assert!(failures.all[0].lines[0].contains(r#"received "x""#));
        press(&view, cx, Press::Redo("a".into()));
        assert_eq!(gesture(&view, cx), ("a".into(), 2));
        press(&view, cx, Press::Ready);
        owners_turn(&view, cx);
        assert!(step(&view, cx).place.back);
        // The owner closes the app in the middle of it.
        view.update(cx, |this, _| {
            this.device_check.lifecycle(AppLifecyclePhase::Inactive);
        });
        files_written(&view, cx);
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    let (view, cx) = bench.launch(words(), &mut second);
    rest(&view, cx);
    press(&view, cx, Press::GoOn);
    assert_eq!(gesture(&view, cx), ("a".into(), 2));
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    types(&view, cx, "a");
    assert_eq!(gesture(&view, cx), ("c".into(), 1), "where it stood");
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(
        statuses(&results),
        [pair("i/a", "pass"), pair("i/b", "pass")]
    );
    assert_eq!(results["items"][0]["earlier_failures"], 1);
    bench.log();
}

#[gpui::test]
fn the_last_page_leads_back_to_what_failed(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-last");
    let (view, cx) = bench.launch(words(), cx);
    first_turn(&view, cx);
    for text in ["x", "b", "y"] {
        types(&view, cx, text);
    }
    let failed = |summary: &Summary| -> Vec<String> {
        let all = summary.failures.all.iter();
        all.map(|failure| failure.gesture.clone()).collect()
    };
    let summary = summary_of(&view, cx);
    assert_eq!(failed(&summary), ["a", "c"]);
    files_written(&view, cx);
    assert_eq!(bench.results()["finished"], true, "it is safe already");
    press(&view, cx, Press::Redo("c".into()));
    assert_eq!(gesture(&view, cx), ("c".into(), 2));
    files_written(&view, cx);
    assert_eq!(bench.results()["finished"], false);
    assert!(bench.session().join(STATE).exists(), "it can go on");
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    types(&view, cx, "c");
    let summary = summary_of(&view, cx);
    assert_eq!(failed(&summary), ["a"]);
    // The same stage once more, and it cannot be done now: the failure stays.
    press(&view, cx, Press::Redo("a".into()));
    press(&view, cx, Press::SkipStage("今日は時間がない"));
    assert_eq!(failed(&summary_of(&view, cx)), ["a"]);
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(results["finished"], true);
    assert_eq!(
        statuses(&results),
        [
            pair("i/a", "fail"),
            pair("i/b", "pass"),
            pair("i/c", "pass")
        ]
    );
    assert_eq!(bench.sessions().len(), 1);
    bench.log();
}

#[gpui::test]
fn the_card_tells_how_much_of_the_hour_is_done(cx: &mut TestAppContext) {
    let bench = Bench::new("hour-place");
    let many: Vec<Value> = (0..120)
        .map(|at| {
            let mut gesture = word(&format!("g{at}"));
            gesture["seconds"] = 30.into();
            gesture
        })
        .collect();
    let (view, cx) = bench.launch(catalog_of(json!(many)), cx);
    first_turn(&view, cx);
    let place = |cx: &mut VisualTestContext| {
        let place = step(&view, cx).place;
        (place.done, place.all, place.percent, place.minutes)
    };
    assert_eq!(place(cx), (0, 120, 0, 60));
    // The owner is faster than the plan: a second for each.
    for at in 0..30 {
        types(&view, cx, &format!("g{at}"));
    }
    let (done, all, percent, minutes) = place(cx);
    assert_eq!((done, all, percent), (30, 120, 25));
    assert!(minutes < 30, "{minutes} minutes for 45 planned");
}
