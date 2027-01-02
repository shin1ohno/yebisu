use super::*;
use crate::device_check::{
    bench_tests::*,
    runner_step::Phase,
    store::{OWNER, STATE},
    tap,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;
use yebisu_check::{catalog::Act, event::Field, result::Environment, session::Standing};

pub(super) const QUIET: Duration = Duration::from_secs(5);

pub(super) fn gesture(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, u32) {
    view.update(cx, |this, _| {
        this.device_check
            .run()
            .and_then(Run::drawn)
            .unwrap_or_else(|| panic!("no gesture"))
    })
}

pub(super) fn phase(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Phase {
    view.update(cx, |this, _| {
        this.device_check
            .run()
            .map(|run| run.phase.clone())
            .unwrap_or_else(|| panic!("no session"))
    })
}

pub(super) fn standing(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Standing {
    view.update(cx, |this, _| {
        this.device_check
            .run()
            .map(|run| run.standing().clone())
            .unwrap_or_else(|| panic!("no session"))
    })
}

pub(super) fn option_key(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |this, _| this.settings_values().option_alt)
}

pub(super) fn statuses(results: &serde_json::Value) -> Vec<(String, String)> {
    results["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let field = |name: &str| item[name].as_str().unwrap_or_default().to_owned();
            (field("item"), field("status"))
        })
        .collect()
}

pub(super) fn pair(item: &str, status: &str) -> (String, String) {
    (item.to_owned(), status.to_owned())
}

pub(super) fn files_written(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(view, cx, "the files", |this| {
        this.device_check.files_written()
    });
}

#[gpui::test]
fn a_normal_launch_has_no_session_and_no_card(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.poll_device_check(cx);
        assert!(this.device_check.card.is_none());
        assert!(!this.device_check.deciding());
        assert!(!this.device_check.active());
    });
}

#[gpui::test]
fn the_start_page_offers_the_normal_app_and_a_session(cx: &mut TestAppContext) {
    let bench = Bench::new("start-page");
    let (view, cx) = bench.launch(catalog(), cx);
    view.update(cx, |this, _| {
        let Some(Card::Start(start)) = &this.device_check.card else {
            panic!("no start page: {:?}", this.device_check.card);
        };
        assert!(start.ready);
        assert_eq!(start.unfinished, None);
    });
    press(&view, cx, Press::Normal);
    view.update(cx, |this, _| assert!(this.device_check.card.is_none()));
    assert!(bench.sessions().is_empty(), "no session was begun");
}

#[gpui::test]
fn only_what_happens_in_the_owners_turn_is_evidence(cx: &mut TestAppContext) {
    let bench = Bench::new("turn");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    press(&view, cx, Press::Begin);
    assert_eq!(
        phase(&view, cx),
        Phase::Setup,
        "a stage begins with its page"
    );
    // Typed while the owner still connects the keyboard.
    received("abc");
    poll_ahead(&view, cx, QUIET);
    assert_eq!(phase(&view, cx), Phase::Setup);

    press(&view, cx, Press::Ready);
    assert_eq!(phase(&view, cx), Phase::Preparing);
    owners_turn(&view, cx);
    assert_eq!(standing(&view, cx), Standing::Open, "nothing was typed yet");
    assert!(option_key(&view, cx), "the gesture's option is set");
    assert_eq!(
        host_acts(),
        [Act::Shell {
            pane: None,
            host: "h1".into(),
            line: "clear".into()
        }]
    );
    view.update(cx, |this, _| {
        assert_eq!(
            this.terminal.reconnect.target,
            practice::address("h1"),
            "the practice host is on the screen"
        );
        assert!(this.setup.hosts.contains(&practice::address("h1")));
    });

    received("a");
    received("bc");
    wait(&view, cx, "the claim", |this| {
        this.device_check
            .run()
            .is_some_and(|run| *run.standing() == Standing::Settled)
    });
    assert_eq!(gesture(&view, cx).0, "type", "the quiet time is not over");
    poll_ahead(&view, cx, QUIET);
    assert_eq!(gesture(&view, cx).0, "look");
    assert_eq!(phase(&view, cx), Phase::Preparing, "the option goes back");
    owners_turn(&view, cx);
    assert!(!option_key(&view, cx), "it was set for one gesture");

    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(statuses(&results), [pair("t/1", "pass")]);
    assert_eq!(results["build"]["environment"], "host_test");
    assert_eq!(results["finished"], false);
    // One unbroken record, the setup's input in it, and a gesture that starts
    // after the arranging.
    let log = bench.log();
    let typed: Vec<u64> = log
        .iter()
        .filter(|event| matches!(event.event, Event::Received { .. }))
        .map(|event| event.seq)
        .collect();
    assert_eq!(typed.len(), 3);
    let range = &results["claims"][0]["events"];
    assert!(range[0].as_u64() > Some(typed[0]) && range[0].as_u64() < Some(typed[1]));
}

#[gpui::test]
fn a_failure_waits_for_the_owner_and_counts_in_the_results(cx: &mut TestAppContext) {
    let bench = Bench::new("failure");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    received("abcabc");
    poll_ahead(&view, cx, QUIET);
    poll_ahead(&view, cx, QUIET * 2);
    assert_eq!(standing(&view, cx), Standing::Failed);
    assert_eq!(gesture(&view, cx), ("type".into(), 1), "it stays");
    view.update(cx, |this, _| {
        let Some(Card::Step(step)) = &this.device_check.card else {
            panic!("no step card");
        };
        assert_eq!(step.turn, crate::device_check::view_model::Turn::Failed);
    });

    press(&view, cx, Press::Again);
    owners_turn(&view, cx);
    assert_eq!(gesture(&view, cx), ("type".into(), 2));
    assert_eq!(standing(&view, cx), Standing::Open, "a new attempt");
    received("x");
    poll_ahead(&view, cx, Duration::ZERO);
    press(&view, cx, Press::Keep);
    assert_eq!(gesture(&view, cx).0, "look");
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(statuses(&results), [pair("t/1", "fail")]);
    assert_eq!(results["items"][0]["earlier_failures"], 1);
    assert!(
        results["claims"][1]["why"]
            .as_str()
            .is_some_and(|why| why.contains('x'))
    );
}

#[gpui::test]
fn an_answer_counts_once_and_a_cue_is_followed_once(cx: &mut TestAppContext) {
    let bench = Bench::new("answer");
    let (view, cx) = bench.launch(catalog_from("look"), cx);
    first_turn(&view, cx);
    host_acts();
    for text in ["に", "にほん"] {
        marked(text);
        poll_ahead(&view, cx, Duration::ZERO);
    }
    assert_eq!(
        host_acts(),
        [Act::FocusPane {
            host: "h1".into(),
            pane: "p2".into()
        }]
    );
    let answer = |choice: &str| Press::Answer {
        question: "where".into(),
        choice: choice.into(),
    };
    press(&view, cx, answer("corner"));
    assert_eq!(standing(&view, cx), Standing::Failed);
    // The card now says what the answer meant; a second one is no evidence.
    press(&view, cx, answer("below"));
    assert_eq!(standing(&view, cx), Standing::Failed);
    press(&view, cx, Press::Again);
    looked();
    press(&view, cx, answer("below"));
    assert_eq!(standing(&view, cx), Standing::Settled);
}

#[gpui::test]
fn a_reason_ends_a_gesture_or_the_whole_stage(cx: &mut TestAppContext) {
    let bench = Bench::new("reason");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    press(&view, cx, Press::Cannot("今日は時間がない"));
    assert_eq!(gesture(&view, cx).0, "look");
    press(&view, cx, Press::Cannot("必要な機器が手元にない"));
    assert_eq!(gesture(&view, cx).0, "restart");
    assert_eq!(phase(&view, cx), Phase::Setup);
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(
        statuses(&results),
        [pair("t/1", "not_possible"), pair("t/2", "not_possible")]
    );
    assert_eq!(results["claims"][0]["why"], "今日は時間がない");
    bench.log();
}

#[gpui::test]
fn a_stage_that_is_skipped_passes_nothing_typed_on_its_page(cx: &mut TestAppContext) {
    let bench = Bench::new("skip");
    let (view, cx) = bench.launch(catalog(), cx);
    press(&view, cx, Press::Begin);
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    press(&view, cx, Press::SkipStage("必要な機器が手元にない"));
    assert_eq!(gesture(&view, cx).0, "restart");
    files_written(&view, cx);
    assert_eq!(
        statuses(&bench.results()),
        [pair("t/1", "not_possible"), pair("t/2", "not_possible")]
    );
    bench.log();
}

#[gpui::test]
fn a_tap_for_a_gesture_that_just_closed_does_nothing(cx: &mut TestAppContext) {
    let bench = Bench::new("late-tap");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    let drawn = Some(gesture(&view, cx));
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    poll_ahead(&view, cx, QUIET);
    assert_eq!(gesture(&view, cx).0, "look");
    view.update(cx, |this, cx| {
        this.press_device_check(drawn, Press::Cannot("今はできない"), cx);
    });
    assert_eq!(
        gesture(&view, cx).0,
        "look",
        "it was not meant for this one"
    );
}

#[gpui::test]
fn a_host_that_does_not_open_proves_nothing(cx: &mut TestAppContext) {
    let bench = Bench::new("broken");
    let (view, cx) = bench.launch(catalog(), cx);
    // No dial succeeds.
    press(&view, cx, Press::Begin);
    press(&view, cx, Press::Ready);
    poll_ahead(&view, cx, Duration::from_secs(1));
    assert_eq!(phase(&view, cx), Phase::Preparing);
    poll_ahead(&view, cx, Duration::from_secs(60));
    assert!(matches!(phase(&view, cx), Phase::Broken(_)));
    received("abc");
    poll_ahead(&view, cx, Duration::from_secs(120));
    assert_eq!(gesture(&view, cx).0, "type", "it cannot pass by itself");
    press(
        &view,
        cx,
        Press::Cannot(crate::device_check::view_model::BROKEN),
    );
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results()), [pair("t/1", "not_possible")]);
    let log = bench.log();
    assert!(log.iter().any(|event| matches!(&event.event,
        Event::Auto { name, ok: false, .. } if name == "act open")));
}

#[gpui::test]
fn a_check_of_the_app_alone_closes_its_gesture(cx: &mut TestAppContext) {
    let bench = Bench::new("alone");
    let text = r#"{"id": "auto", "stages": [{"id": "s", "title": "アプリだけ", "setup": []}], "gestures": [
      {"id": "files", "stage": "s", "title": "設定の保存", "steps": ["待つ"], "seconds": 5,
       "prepare": [{"do": "auto", "name": "settings_round_trip"}, {"do": "auto", "name": "build"}],
       "claims": [{"items": ["a/1"], "say": "設定が戻る", "source": "auto",
                   "checks": [{"check": "auto", "name": "settings_round_trip"}]}]},
      {"id": "build", "stage": "s", "title": "ビルド", "steps": ["待つ"], "seconds": 5,
       "prepare": [{"do": "auto", "name": "build"}],
       "claims": [{"items": ["a/2"], "say": "コミットがわかる", "source": "auto",
                   "checks": [{"check": "auto", "name": "build"}]}]}]}"#;
    let own = Catalog::parse(text).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = bench.launch(own, cx);
    first_turn(&view, cx);
    wait(&view, cx, "the check", |this| {
        this.device_check
            .run()
            .is_some_and(|run| *run.standing() == Standing::Settled)
    });
    poll_ahead(&view, cx, QUIET);
    assert_eq!(gesture(&view, cx).0, "build");
    wait(&view, cx, "the second check", |this| {
        this.device_check
            .run()
            .is_some_and(|run| *run.standing() == Standing::Failed)
    });
    view.update(cx, |this, _| {
        let Some(Card::Step(step)) = &this.device_check.card else {
            panic!("no step card");
        };
        // A test build names no commit; the card says so.
        assert!(matches!(&step.claims[0].state,
            crate::device_check::view_model::State::Wrong(why) if why.contains("commit")));
    });
}

#[gpui::test]
fn the_end_gives_everything_back_and_leaves_the_results(cx: &mut TestAppContext) {
    let bench = Bench::new("end");
    let (view, cx) = bench.launch(catalog(), cx);
    // The owner had a host of their own on the screen.
    view.update(cx, |this, _| {
        this.select_host_kind("owner@own-host", HerdrKind::Herdr1);
    });
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    press(&view, cx, Press::SkipStage("今の環境ではできない"));
    press(&view, cx, Press::SkipStage("今の環境ではできない"));
    view.update(cx, |this, _| {
        let Some(Card::Summary(summary)) = &this.device_check.card else {
            panic!("no summary: {:?}", this.device_check.card);
        };
        assert_eq!((summary.passed, summary.not_possible), (0, 5));
        assert_eq!(this.setup.hosts, ["owner@own-host"]);
        assert_eq!(this.terminal.reconnect.target, "owner@own-host");
        assert!(this.terminal.open);
        assert!(this.board.hidden.is_empty());
    });
    assert!(!option_key(&view, cx));
    press(&view, cx, Press::Close);
    wait(&view, cx, "the last file", |this| {
        !this.device_check.active() && this.device_check.store.is_none()
    });
    let session = bench.session();
    assert_eq!(bench.results()["finished"], true);
    assert!(!session.join(STATE).exists());
    assert!(!session.join(OWNER).exists());
    assert_eq!(bench.settings().get("option_key"), None);
}

#[gpui::test]
fn a_refused_file_is_said_and_never_a_silent_gap(cx: &mut TestAppContext) {
    let bench = Bench::new("refused");
    // A file where the directory should be.
    std::fs::create_dir_all(&bench.root).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = bench.launch(option_catalog(), cx);
    std::fs::write(bench.root.join("sessions"), "").unwrap_or_else(|error| panic!("{error}"));
    press(&view, cx, Press::Begin);
    files_written(&view, cx);
    poll_ahead(&view, cx, Duration::ZERO);
    view.update(cx, |this, _| {
        assert!(this.device_check.warning().is_some());
        // The settings are not on the disk, so none may be changed.
        assert!(matches!(
            this.device_check.owner,
            Owner::Kept { safe: false, .. }
        ));
    });
    press(&view, cx, Press::Ready);
    poll_ahead(&view, cx, QUIET);
    poll_ahead(&view, cx, QUIET * 2);
    assert!(!option_key(&view, cx));
    assert_eq!(phase(&view, cx), Phase::Preparing, "it waits for the disk");
    poll_ahead(&view, cx, Duration::from_secs(60));
    assert!(
        matches!(phase(&view, cx), Phase::Broken(_)),
        "and not for ever"
    );
}

#[gpui::test]
fn what_the_arranging_causes_is_not_taken_for_the_hand(cx: &mut TestAppContext) {
    let bench = Bench::new("settle");
    let (view, cx) = bench.launch(option_catalog(), cx);
    press(&view, cx, Press::Begin);
    files_written(&view, cx);
    press(&view, cx, Press::Ready);
    poll_ahead(&view, cx, Duration::ZERO);
    assert!(option_key(&view, cx), "the option is set");
    // Input nobody asked for: the end of the gesture before, sent twice.
    received("abc");
    poll_ahead(&view, cx, Duration::from_millis(100));
    assert_eq!(phase(&view, cx), Phase::Preparing);
    poll_ahead(&view, cx, QUIET);
    assert_eq!(phase(&view, cx), Phase::Doing);
    assert_eq!(standing(&view, cx), Standing::Failed, "said at once");
    received("abc");
    poll_ahead(&view, cx, QUIET);
    assert_eq!(standing(&view, cx), Standing::Failed);
    press(&view, cx, Press::Again);
    owners_turn(&view, cx);
    assert_eq!(standing(&view, cx), Standing::Open);
}

/// `look`, whose cue follows `when` after `after_ms`.
fn cued(when: &str, after_ms: u64) -> Catalog {
    let mut catalog = catalog_from("look");
    for cue in catalog.gestures.iter_mut().flat_map(|g| &mut g.cues) {
        cue.when = serde_json::from_value(serde_json::json!({"is": when}))
            .unwrap_or_else(|error| panic!("{error}"));
        cue.after_ms = after_ms;
    }
    catalog
}

pub(super) fn marked(text: &str) {
    tap::record(|| Event::Mark {
        field: Field::Terminal,
        text: text.into(),
        selected: None,
        accepted: true,
        at: None,
        client: None,
        retired: false,
    });
}

#[gpui::test]
fn a_cue_is_followed_however_late_the_poll_is(cx: &mut TestAppContext) {
    let bench = Bench::new("late-cue");
    let (view, cx) = bench.launch(cued("marked", 300), cx);
    first_turn(&view, cx);
    marked("に");
    poll_ahead(&view, cx, Duration::from_millis(50));
    assert!(host_acts().is_empty(), "not yet");
    // The app stood still over the moment the cue was due.
    poll_ahead(&view, cx, Duration::from_secs(4));
    assert_eq!(host_acts().len(), 1);
    poll_ahead(&view, cx, Duration::from_secs(5));
    assert!(host_acts().is_empty(), "once");
}

#[gpui::test]
fn a_cue_counts_from_the_gestures_beginning(cx: &mut TestAppContext) {
    let bench = Bench::new("start-cue");
    let mut both = option_catalog();
    both.gestures[0].prepare.clear();
    both.gestures.extend(cued("start", 2000).gestures);
    let (view, cx) = bench.launch(both, cx);
    first_turn(&view, cx);
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    // The gesture before closes long after the last event, and nothing is
    // recorded after that either: the owner reads the card.
    poll_ahead(&view, cx, QUIET);
    assert_eq!(gesture(&view, cx).0, "look");
    for (ahead, acts) in [(1000, 0), (1900, 0), (2500, 1), (3000, 0)] {
        poll_ahead(&view, cx, QUIET + Duration::from_millis(ahead));
        assert_eq!(host_acts().len(), acts, "after {ahead} ms");
    }
}

#[gpui::test]
fn a_part_the_app_could_not_do_leaves_no_pass_behind(cx: &mut TestAppContext) {
    let bench = Bench::new("broken-cue");
    let mut catalog = catalog_from("look");
    for gesture in &mut catalog.gestures {
        gesture.cues.iter_mut().for_each(|cue| {
            cue.act = Act::Refuse { host: "h1".into() };
        });
    }
    let (view, cx) = bench.launch(catalog, cx);
    first_turn(&view, cx);
    let answer = |choice: &str| Press::Answer {
        question: "where".into(),
        choice: choice.into(),
    };
    looked();
    press(&view, cx, answer("below"));
    assert_eq!(standing(&view, cx), Standing::Settled);
    marked("に");
    poll_ahead(&view, cx, Duration::ZERO);
    assert!(matches!(phase(&view, cx), Phase::Broken(_)));
    press(&view, cx, Press::Again);
    // Seen before the app failed, a wrong answer stays wrong.
    press(&view, cx, answer("corner"));
    marked("に");
    poll_ahead(&view, cx, Duration::ZERO);
    assert!(matches!(phase(&view, cx), Phase::Broken(_)));
    press(&view, cx, Press::Again);
    files_written(&view, cx);
    let claims = bench.results()["claims"].clone();
    assert_eq!(claims[0]["status"], "not_observed");
    assert_eq!(claims[1]["status"], "fail");
    bench.log();
}

#[gpui::test]
fn a_gap_in_the_record_is_said_and_the_facts_are_recorded_again(cx: &mut TestAppContext) {
    let bench = Bench::new("gap");
    let (view, cx) = bench.launch(catalog_from("look"), cx);
    first_turn(&view, cx);
    let facts = |bench: &Bench| {
        let log = bench.log();
        log.iter()
            .filter(|event| matches!(&event.event, Event::Screen { key, .. } if key == "zoom"))
            .count()
    };
    poll_ahead(&view, cx, Duration::ZERO);
    files_written(&view, cx);
    assert_eq!(facts(&bench), 1, "a fact is recorded once while it stays");
    tap::record(|| Event::Lost { count: 3 });
    poll_ahead(&view, cx, Duration::ZERO);
    let warning = view.update(cx, |this, _| this.device_check.warning());
    assert!(warning.is_some_and(|line| line.contains("もう一度")));
    press(&view, cx, Press::Again);
    poll_ahead(&view, cx, Duration::ZERO);
    files_written(&view, cx);
    assert_eq!(
        facts(&bench),
        2,
        "after the gap every fact is recorded again"
    );
    assert!(view.update(cx, |this, _| this.device_check.warning().is_none()));
}

/// The disk refused for so long that events are gone. What the session saw then
/// cannot be judged again, so the attempt passes nothing.
#[gpui::test]
fn no_attempt_passes_over_what_the_disk_lost(cx: &mut TestAppContext) {
    let bench = Bench::new("lost");
    let (view, cx) = bench.launch(option_catalog(), cx);
    first_turn(&view, cx);
    view.update(cx, |this, _| {
        this.device_check.store = Some(crate::device_check::store::tests::saying(Reply::Lost));
    });
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    poll_ahead(&view, cx, QUIET);
    assert_eq!(gesture(&view, cx), ("type".into(), 1), "it does not close");
    assert_eq!(standing(&view, cx), Standing::Open);
    let warning = view.update(cx, |this, _| this.device_check.warning());
    assert!(warning.is_some_and(|line| line.contains("もう一度")));
}

#[gpui::test]
fn the_owners_turn_does_not_close_the_list_of_reasons(cx: &mut TestAppContext) {
    let bench = Bench::new("reasons");
    let (view, cx) = bench.launch(option_catalog(), cx);
    press(&view, cx, Press::Begin);
    press(&view, cx, Press::Ready);
    view.update(cx, |this, _| this.device_check.look.reasons = true);
    owners_turn(&view, cx);
    // A finger on its way to a reason must not land on an answer.
    view.update(cx, |this, _| assert!(this.device_check.look.reasons));
    press(&view, cx, Press::Again);
    view.update(cx, |this, _| assert!(!this.device_check.look.reasons));
}

#[gpui::test]
fn the_card_does_not_say_which_answer_is_right(cx: &mut TestAppContext) {
    use crate::device_check::view_model::State;
    let bench = Bench::new("neutral");
    let (view, cx) = bench.launch(catalog_from("look"), cx);
    first_turn(&view, cx);
    let claim = |cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let Some(Card::Step(step)) = &this.device_check.card else {
                panic!("no step card");
            };
            step.claims[0].clone()
        })
    };
    let open = claim(cx);
    assert_eq!(open.state, State::Waiting);
    assert!(!open.say.contains("候補の場所"), "{open:?}");
    press(
        &view,
        cx,
        Press::Answer {
            question: "where".into(),
            choice: "corner".into(),
        },
    );
    let judged = claim(cx);
    assert_eq!(judged.say, "候補の場所");
    assert_eq!(judged.state, State::Wrong("答え：画面の隅".into()));
}

#[gpui::test]
fn the_owners_turn_waits_for_the_picture_on_the_pasteboard(cx: &mut TestAppContext) {
    let bench = Bench::new("picture");
    let mut catalog = catalog_from("look");
    for gesture in &mut catalog.gestures {
        gesture.prepare = vec![Act::CopyImage {
            width: 6,
            height: 4,
            noise: false,
            text: None,
        }];
    }
    let (view, cx) = bench.launch(catalog, cx);
    press(&view, cx, Press::Begin);
    view.update(cx, |this, cx| {
        let drawn = this.device_check.run().and_then(Run::drawn);
        this.press_device_check(drawn, Press::Ready, cx);
        // Nothing of the encoder ran yet.
        for ahead in [0, 5, 10] {
            this.poll_device_check_at(Instant::now() + Duration::from_secs(ahead), cx);
        }
        let phase = this.device_check.run().map(|run| run.phase.clone());
        assert_eq!(phase, Some(Phase::Preparing));
    });
    cx.run_until_parked();
    owners_turn(&view, cx);
    let copied = cx.update(|_, cx| cx.read_from_clipboard());
    assert!(copied.is_some_and(|item| !item.entries.is_empty()));
}

#[gpui::test]
fn the_launch_restore_waits_until_the_session_has_decided(cx: &mut TestAppContext) {
    let bench = Bench::new("restore");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.launch = crate::launch_restore::LaunchRestore::loaded(None);
        this.start_device_check_in(bench.root.join("sessions"), Some(catalog()), None, cx);
        assert!(this.device_check.deciding());
        // One poll restores, the next writes down what is open.
        this.poll_launch_restore(cx);
        this.poll_launch_restore(cx);
        assert!(this.launch.written().is_none(), "nothing was restored yet");
    });
    wait(&view, cx, "the restore", |this| {
        this.launch.written().is_some()
    });
}

#[gpui::test]
fn a_long_record_is_judged_less_often_and_still_closes(cx: &mut TestAppContext) {
    let bench = Bench::new("long");
    let (view, cx) = bench.launch(option_catalog(), cx);
    first_turn(&view, cx);
    let screen = |value: usize| {
        tap::record(|| Event::Screen {
            key: "tick".into(),
            value: value.into(),
        });
    };
    for value in 0..3500 {
        screen(value);
    }
    poll_ahead(&view, cx, Duration::ZERO);
    let revision = |cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.device_check.run().map(Run::revision))
    };
    let mut judged = 0;
    for value in 0..12 {
        let before = revision(cx);
        screen(value);
        poll_ahead(&view, cx, Duration::ZERO);
        judged += usize::from(revision(cx) != before);
    }
    assert_eq!(judged, 3, "every fourth poll");
    received("abc");
    for _ in 0..4 {
        poll_ahead(&view, cx, Duration::ZERO);
    }
    assert_eq!(standing(&view, cx), Standing::Settled);
    poll_ahead(&view, cx, QUIET);
    view.update(cx, |this, _| {
        assert!(matches!(this.device_check.card, Some(Card::Summary(_))));
    });
}

/// The option gesture, whose claim is that a press arrives.
fn press_catalog() -> Catalog {
    let mut catalog = option_catalog();
    for claim in catalog.gestures.iter_mut().flat_map(|g| &mut g.claims) {
        claim.checks = serde_json::from_str(r#"[{"check": "each_press_once", "min": 1}]"#)
            .unwrap_or_else(|error| panic!("{error}"));
    }
    catalog
}

/// yebisu took the last key of a gesture and it never arrived: nothing more is
/// recorded, so only the time tells.
#[gpui::test]
fn a_last_key_that_never_arrives_is_a_failure(cx: &mut TestAppContext) {
    use yebisu_check::event::{KeyPhase, Origin, Outcome};
    let bench = Bench::new("lost-key");
    let (view, cx) = bench.launch(press_catalog(), cx);
    first_turn(&view, cx);
    let press_key = || {
        for phase in [KeyPhase::Down, KeyPhase::Up] {
            tap::record(|| Event::Key {
                phase,
                chord: "a".into(),
                origin: Origin::Hardware,
                outcome: Outcome::Terminal,
                characters: None,
                usage: None,
            });
        }
    };
    press_key();
    poll_ahead(&view, cx, Duration::ZERO);
    assert_eq!(standing(&view, cx), Standing::Open, "it may still come");
    for ahead in 1..=4 {
        poll_ahead(&view, cx, Duration::from_secs(ahead));
    }
    assert_eq!(standing(&view, cx), Standing::Failed, "the card says it");

    press(&view, cx, Press::Again);
    owners_turn(&view, cx);
    press_key();
    poll_ahead(&view, cx, Duration::ZERO);
    // The owner gives up before the card had the time to say it.
    view.update(cx, |this, cx| {
        let mut check = std::mem::take(&mut this.device_check);
        let drawn = check.run().and_then(Run::drawn);
        let press = Press::Cannot("やり方がわからない");
        check.press(this, (drawn, press), Instant::now() + QUIET * 2, cx);
        this.device_check = check;
    });
    files_written(&view, cx);
    let claims = bench.results()["claims"].clone();
    for attempt in [0, 1] {
        assert_eq!(claims[attempt]["status"], "fail", "{claims}");
    }
}

/// A text the session itself asks for may be recorded also where a gesture
/// needs nothing arranged: an address typed into a form is withheld otherwise.
#[gpui::test]
fn a_prompt_is_known_without_anything_to_arrange(cx: &mut TestAppContext) {
    let bench = Bench::new("prompt");
    let mut both = option_catalog();
    for gesture in &mut both.gestures {
        gesture.prepare.clear();
        gesture.text = Some("user@10.0.0.5".into());
    }
    let mut next = both.gestures[0].clone();
    next.id = "next".into();
    next.text = Some("user@10.0.0.6".into());
    both.gestures.push(next);
    let (view, cx) = bench.launch(both, cx);
    first_turn(&view, cx);
    let typed = |text: &str| {
        let mut input = crate::input::Input::default();
        recorder::typing(Field::HostForm, text, &input);
        input.replace(None, text, false, None);
        recorder::typed(&input);
    };
    let commits = |cx: &mut VisualTestContext| {
        poll_ahead(&view, cx, Duration::ZERO);
        files_written(&view, cx);
        let log = bench.log().into_iter();
        log.filter_map(|event| match event.event {
            Event::Commit { text, .. } => Some(text),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    typed("user@10.0.0.5");
    assert_eq!(commits(cx), ["user@10.0.0.5"]);
    press(&view, cx, Press::Keep);
    assert_eq!(gesture(&view, cx).0, "next");
    typed("user@10.0.0.6");
    assert_eq!(commits(cx), ["user@10.0.0.5", "user@10.0.0.6"]);
}

#[test]
fn a_host_test_can_never_claim_a_device() {
    assert_eq!(auto::build().environment, Environment::HostTest);
    assert_eq!(auto::environment(), Environment::HostTest);
}

#[test]
fn only_a_gesture_about_a_relaunch_goes_on_by_itself() {
    let expected = [false, false, true, false];
    let found: Vec<bool> = catalog()
        .gestures
        .iter()
        .map(crate::device_check::runner_catalog::expects_relaunch)
        .collect();
    assert_eq!(found, expected);
}

/// The recorder looks only for the marker lines that a gesture asks about.
#[test]
fn the_marker_lines_of_a_gesture_are_gathered_from_what_it_asks() {
    let mut asks = catalog().gestures.swap_remove(0);
    asks.claims = serde_json::from_value(serde_json::json!([{
        "items": ["m/1"], "say": "x", "source": "auto",
        "only_if": [{"check": "seen", "times": {"at_least": 1}, "what": {
            "is": "any_of", "of": [{"is": "frame", "mark": "TAB-TWO"}, {"is": "frame"}]}}],
        "checks": [{"check": "is", "given": {"is": "start"}, "fact": "frame",
                    "value": {"marks": ["TAB-SIX", "TAB-TWO"]}}]
    }]))
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        crate::device_check::runner_catalog::marks(&asks),
        ["TAB-SIX", "TAB-TWO"]
    );
}
