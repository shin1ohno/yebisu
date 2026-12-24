use super::*;
use crate::device_check::{
    bench_tests::*,
    runner_step::Phase,
    store::{EVENTS, OWNER, STATE},
    tap,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use yebisu_check::{
    catalog::Act,
    event::{Field, LinkState},
    result::Environment,
    session::Standing,
};

const QUIET: Duration = Duration::from_secs(5);

fn gesture(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, u32) {
    view.update(cx, |this, _| {
        this.device_check
            .run()
            .and_then(Run::drawn)
            .unwrap_or_else(|| panic!("no gesture"))
    })
}

fn phase(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Phase {
    view.update(cx, |this, _| {
        this.device_check
            .run()
            .map(|run| run.phase.clone())
            .unwrap_or_else(|| panic!("no session"))
    })
}

fn standing(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Standing {
    view.update(cx, |this, _| {
        this.device_check
            .run()
            .map(|run| run.standing().clone())
            .unwrap_or_else(|| panic!("no session"))
    })
}

fn option_key(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |this, _| this.settings_values().option_alt)
}

fn statuses(results: &serde_json::Value) -> Vec<(String, String)> {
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

fn pair(item: &str, status: &str) -> (String, String) {
    (item.to_owned(), status.to_owned())
}

fn files_written(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(view, cx, "the files", |this| {
        this.device_check.store.as_ref().is_none_or(Store::idle)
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
        tap::record(|| Event::Mark {
            field: Field::Terminal,
            text: text.into(),
            selected: None,
            accepted: true,
        });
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
fn a_pause_gives_everything_back_and_goes_on_from_the_gesture(cx: &mut TestAppContext) {
    let bench = Bench::new("pause");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    received("ab");
    poll_ahead(&view, cx, Duration::ZERO);
    assert!(option_key(&view, cx));
    press(&view, cx, Press::Pause);
    wait(&view, cx, "the start page", |this| {
        matches!(&this.device_check.card, Some(Card::Start(start))
            if start.ready && start.unfinished.is_some())
    });
    assert!(!option_key(&view, cx), "the owner's option is back");
    assert_eq!(bench.settings().get("option_key"), None);
    files_written(&view, cx);
    assert!(!bench.session().join(OWNER).exists());
    view.update(cx, |this, _| {
        assert_eq!(this.setup.hosts, ["owner@own-host"]);
        assert!(!this.terminal.open);
    });
    let before = bench.log().len();

    let _wire = answer_dials(&view, cx);
    press(&view, cx, Press::GoOn);
    assert_eq!(gesture(&view, cx), ("type".into(), 1));
    assert_eq!(
        phase(&view, cx),
        Phase::Setup,
        "the hardware may differ now"
    );
    press(&view, cx, Press::Ready);
    owners_turn(&view, cx);
    assert_eq!(standing(&view, cx), Standing::Open, "it begins again");
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    assert_eq!(standing(&view, cx), Standing::Settled);
    files_written(&view, cx);
    assert_eq!(bench.sessions().len(), 1);
    assert!(bench.log().len() > before, "the same unbroken record");
}

#[gpui::test]
fn a_relaunch_the_gesture_asks_for_is_part_of_it(cx: &mut TestAppContext) {
    let bench = Bench::new("relaunch");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog_from("restart"), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        received("before");
        poll_ahead(&view, cx, Duration::ZERO);
        assert!(matches!(host_acts().as_slice(), [.., Act::Print { .. }]));
        // The process ends without a word: the state is older than the log.
        files_written(&view, cx);
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    host_acts();
    let (view, cx) = bench.launch(catalog_from("restart"), &mut second);
    assert_eq!(gesture(&view, cx), ("restart".into(), 1));
    assert_eq!(phase(&view, cx), Phase::Doing, "without the start page");
    assert_eq!(standing(&view, cx), Standing::Settled);
    view.update(cx, |this, _| {
        assert!(this.setup.hosts.contains(&practice::address("h1")));
        assert!(!this.terminal.open, "opening it again is the app's part");
    });
    assert_eq!(
        host_acts(),
        [Act::Delay {
            host: "h1".into(),
            ms: 5
        }],
        "the new hosts take their part again"
    );
    poll_ahead(&view, cx, QUIET);
    assert!(host_acts().is_empty(), "the cue was followed before");
    assert_eq!(gesture(&view, cx).0, "alone");
    files_written(&view, cx);
    let log = bench.log();
    let launches = log
        .iter()
        .filter(|event| matches!(event.event, Event::Launch { .. }))
        .count();
    assert_eq!(launches, 2);
    assert_eq!(
        statuses(&bench.results()),
        [pair("t/3", "pass"), pair("t/4", "pass")]
    );
}

#[gpui::test]
fn a_relaunch_before_the_owners_turn_is_no_evidence(cx: &mut TestAppContext) {
    let bench = Bench::new("early-relaunch");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog_from("restart"), cx);
        press(&view, cx, Press::Begin);
        assert_eq!(phase(&view, cx), Phase::Setup);
        files_written(&view, cx);
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    let (view, cx) = bench.launch(catalog_from("restart"), &mut second);
    view.update(cx, |this, _| {
        assert!(this.device_check.run().is_none());
        assert!(matches!(this.device_check.card, Some(Card::Start(_))));
    });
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
fn after_another_end_the_owner_chooses_and_has_the_settings_back(cx: &mut TestAppContext) {
    let bench = Bench::new("killed");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog(), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        files_written(&view, cx);
        wait(&view, cx, "the settings file", |this| {
            this.settings.as_ref().is_some_and(|host| host.ready())
        });
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    assert_eq!(bench.settings()["option_key"], "alt");
    let (view, cx) = bench.launch(catalog(), &mut second);
    wait(
        &view,
        cx,
        "the start page",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
    );
    assert!(!option_key(&view, cx));
    assert_eq!(bench.settings().get("option_key"), None);
    view.update(cx, |this, _| {
        assert_eq!(this.setup.hosts, ["owner@own-host"]);
        let Some(Card::Start(start)) = &this.device_check.card else {
            panic!("no start page");
        };
        assert!(start.unfinished.is_some());
    });
}

#[gpui::test]
fn another_build_begins_its_own_record_at_the_same_gesture(cx: &mut TestAppContext) {
    let bench = Bench::new("other-build");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog(), cx);
        press(&view, cx, Press::Begin);
        press(&view, cx, Press::Cannot("今日は時間がない"));
        files_written(&view, cx);
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    let first = bench.session();
    let mut results = json(&first.join("results.json"));
    results["build"]["commit"] = "another".into();
    std::fs::write(first.join("results.json"), results.to_string())
        .unwrap_or_else(|error| panic!("{error}"));
    // A name of its own needs another second.
    let renamed = first.with_file_name("20200101T000000Z");
    std::fs::rename(&first, &renamed).unwrap_or_else(|error| panic!("{error}"));

    let (view, cx) = bench.launch(catalog(), &mut second);
    wait(
        &view,
        cx,
        "the start page",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
    );
    press(&view, cx, Press::GoOn);
    assert_eq!(gesture(&view, cx).0, "look");
    files_written(&view, cx);
    assert_eq!(bench.sessions().len(), 2);
    assert!(
        statuses(&bench.results()).is_empty(),
        "no result of the old build"
    );
    assert_eq!(bench.log().first().map(|event| event.seq), Some(1));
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
fn leaving_the_screen_writes_the_state(cx: &mut TestAppContext) {
    let bench = Bench::new("inactive");
    let (view, cx) = bench.launch(catalog(), cx);
    let _wire = answer_dials(&view, cx);
    first_turn(&view, cx);
    files_written(&view, cx);
    let state = bench.session().join(STATE);
    let before = json(&state)["next_seq"].as_u64();
    received("a");
    view.update(cx, |this, cx| {
        this.poll_device_check(cx);
        this.device_check.lifecycle(AppLifecyclePhase::Foreground);
    });
    files_written(&view, cx);
    assert_eq!(json(&state)["next_seq"].as_u64(), before);
    view.update(cx, |this, _| {
        this.device_check.lifecycle(AppLifecyclePhase::Inactive);
    });
    files_written(&view, cx);
    assert_eq!(json(&state)["next_seq"].as_u64(), before.map(|seq| seq + 1));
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
    // Something of it arrives a little later.
    received("abc");
    poll_ahead(&view, cx, Duration::from_millis(100));
    assert_eq!(phase(&view, cx), Phase::Preparing);
    poll_ahead(&view, cx, QUIET);
    assert_eq!(phase(&view, cx), Phase::Doing);
    assert_eq!(standing(&view, cx), Standing::Open);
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
fn a_screen_fact_is_recorded_when_it_changes(cx: &mut TestAppContext) {
    let bench = Bench::new("facts");
    let (view, cx) = bench.launch(catalog_from("look"), cx);
    first_turn(&view, cx);
    let screen = |key: &str, value: u32| Event::Screen {
        key: key.into(),
        value: value.into(),
    };
    let link = |host: &str| Event::Link {
        host: host.into(),
        state: LinkState::Connected,
        generation: 1,
    };
    let before = bench.sessions().len();
    view.update(cx, |this, _| {
        for _ in 0..3 {
            this.device_check.note_facts(vec![
                screen("tab", 1),
                screen("pane", 1),
                link("h1"),
                link("h2"),
            ]);
        }
        this.device_check.note_facts(vec![screen("tab", 2)]);
    });
    poll_ahead(&view, cx, Duration::ZERO);
    files_written(&view, cx);
    assert_eq!(bench.sessions().len(), before);
    let recorded = bench
        .log()
        .iter()
        .filter(|event| matches!(event.event, Event::Screen { .. } | Event::Link { .. }))
        .count();
    assert_eq!(recorded, 5);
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

#[test]
fn a_host_test_can_never_claim_a_device() {
    assert_eq!(auto::build().environment, Environment::HostTest);
    assert_eq!(auto::environment(), Environment::HostTest);
}

#[test]
fn only_a_gesture_about_a_relaunch_goes_on_by_itself() {
    let expected = [false, false, true, false];
    let found: Vec<bool> = catalog().gestures.iter().map(expects_relaunch).collect();
    assert_eq!(found, expected);
    let _ = EVENTS;
}
