//! What a session does when it stops in the middle: a pause, a relaunch the
//! gesture asks for, and every other end of the process.
use super::{tests::*, *};
use crate::device_check::{
    bench_tests::*,
    runner_step::Phase,
    store::{OWNER, STATE},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;
use yebisu_check::{catalog::Act, session::Standing};

/// The process ends without a word: the state is older than the log. `phase`
/// is the last the app heard before that; a crash has none.
pub(super) fn quit(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    phase: Option<AppLifecyclePhase>,
) {
    view.update(cx, |this, _| {
        if let Some(phase) = phase {
            this.device_check.lifecycle(phase);
        }
    });
    files_written(view, cx);
    view.update(cx, |this, _| this.device_check = DeviceCheck::default());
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
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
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
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
    }
    let (view, cx) = bench.launch(catalog_from("restart"), &mut second);
    on_the_start_page(&view, cx);
}

pub(super) fn on_the_start_page(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.update(cx, |this, _| {
        assert!(this.device_check.run().is_none());
        let Some(Card::Start(start)) = &this.device_check.card else {
            panic!("no start page: {:?}", this.device_check.card);
        };
        let rest = start.unfinished.as_ref();
        rest.map(|rest| rest.line.clone()).unwrap_or_default()
    })
}

#[gpui::test]
fn a_crash_is_no_relaunch_and_stays_a_failure(cx: &mut TestAppContext) {
    let bench = Bench::new("crash");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog_from("restart"), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        received("before");
        poll_ahead(&view, cx, Duration::ZERO);
        // The app was away once and is in front again when it ends.
        view.update(cx, |this, _| {
            this.device_check.lifecycle(AppLifecyclePhase::Inactive);
        });
        quit(&view, cx, Some(AppLifecyclePhase::Active));
    }
    let (view, cx) = bench.launch(catalog_from("restart"), &mut second);
    let line = on_the_start_page(&view, cx);
    assert!(line.contains("自分で終了しました"), "{line}");
    let _wire = answer_dials(&view, cx);
    wait(
        &view,
        cx,
        "the settings",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
    );
    press(&view, cx, Press::GoOn);
    assert_eq!(gesture(&view, cx), ("restart".into(), 2));
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(results["claims"][0]["status"], "fail", "not the relaunch");
    assert_eq!(results["claims"][1]["status"], "pass");
    assert!(bench.log().iter().any(|event| matches!(&event.event,
        Event::Auto { name, ok: false, .. } if name == "stayed open")));
}

#[gpui::test]
fn after_a_pause_a_relaunch_is_the_owners_own(cx: &mut TestAppContext) {
    let bench = Bench::new("pause-relaunch");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog_from("restart"), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        press(&view, cx, Press::Pause);
        wait(
            &view,
            cx,
            "the start page",
            |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
        );
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
    }
    let (view, cx) = bench.launch(catalog_from("restart"), &mut second);
    let line = on_the_start_page(&view, cx);
    assert!(!line.contains("自分で終了しました"), "{line}");
}

#[gpui::test]
fn a_window_opened_again_in_the_same_process_is_no_relaunch(cx: &mut TestAppContext) {
    let bench = Bench::new("window");
    let mut second = cx.clone();
    let pid;
    {
        let (view, cx) = bench.launch(catalog_from("restart"), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        pid = view.update(cx, |this, _| this.device_check.pid);
        quit(&view, cx, Some(AppLifecyclePhase::Disconnected));
    }
    assert!(!host_acts().is_empty(), "they took their part once");
    let (view, cx) = second.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        let root = bench.root.join("sessions");
        this.start_device_check_in(root, Some(catalog_from("restart")), Some(kept_hosts), cx);
        this.device_check.pid = pid;
    });
    wait(&view, cx, "the session", |this| {
        this.device_check.run().is_some()
    });
    // The hosts are the same, with what was typed into them.
    assert_eq!(host_acts(), []);
    received("now");
    poll_ahead(&view, cx, Duration::ZERO);
    assert_eq!(
        standing(&view, cx),
        Standing::Open,
        "it still asks for the relaunch"
    );
}

#[gpui::test]
fn a_session_that_cannot_go_on_gives_the_settings_back(cx: &mut TestAppContext) {
    let bench = Bench::new("no-hosts");
    let mut second = cx.clone();
    let mut relaunch = catalog_from("restart");
    let option = Act::Set {
        option: "option_key".into(),
        value: "alt".into(),
    };
    for gesture in &mut relaunch.gestures {
        gesture.prepare = vec![option.clone()];
    }
    {
        let (view, cx) = bench.launch(relaunch.clone(), cx);
        first_turn(&view, cx);
        wait(&view, cx, "the settings file", |this| {
            this.settings.as_ref().is_some_and(|host| host.ready())
        });
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
    }
    assert_eq!(bench.settings()["option_key"], "alt");
    let none: StartHosts = || Err(crate::Error::DeviceCheck("no practice hosts".into()));
    let (view, cx) = bench.launch_with(relaunch, none, &mut second);
    wait(
        &view,
        cx,
        "the start page",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
    );
    assert!(!option_key(&view, cx));
    assert!(view.update(cx, |this, _| this.device_check.warning().is_some()));
}

#[gpui::test]
fn after_another_end_the_owner_chooses_and_has_the_settings_back(cx: &mut TestAppContext) {
    let bench = Bench::new("killed");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog(), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        wait(&view, cx, "the settings file", |this| {
            this.settings.as_ref().is_some_and(|host| host.ready())
        });
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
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
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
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
    // The old record ends under the build that made it, and says what it did not
    // come to.
    let old = json(&renamed.join("results.json"));
    assert_eq!(
        (&old["build"]["commit"], &old["finished"]),
        (&"another".into(), &true.into())
    );
    let claims = old["claims"].as_array().into_iter().flatten();
    let why = claims.map(|claim| {
        let text = |field: &str| claim[field].as_str().unwrap_or_default().to_owned();
        (text("gesture"), text("why"))
    });
    assert_eq!(
        why.collect::<Vec<_>>(),
        [
            pair("type", "今日は時間がない"),
            pair("look", "not reached"),
            pair("restart", "not reached"),
            pair("restart", "not reached"),
            pair("alone", "not reached"),
        ]
    );
    assert!(!renamed.join(STATE).exists(), "nobody goes on with it");
    let log = read(&renamed.join(crate::device_check::store::EVENTS));
    assert!(yebisu_check::event::parse_record(&log).is_ok());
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
    // Other facts, such as the end of a save, may be recorded meanwhile.
    let log = bench.log();
    let typed = log
        .iter()
        .find(|event| matches!(event.event, Event::Received { .. }))
        .map(|event| event.seq);
    assert!(typed.is_some() && before <= typed, "{log:?}");
    assert!(json(&state)["next_seq"].as_u64() > typed, "{log:?}");
}

/// Goes on with the session on the start page, to the owner's turn.
pub(super) fn go_on(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(
        view,
        cx,
        "the start page",
        |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready && start.unfinished.is_some()),
    );
    press(view, cx, Press::GoOn);
    press(view, cx, Press::Ready);
    owners_turn(view, cx);
}

/// A doubled letter is seen once in a while. The owner who then stops for today
/// has seen it all the same.
#[gpui::test]
fn a_failure_stays_when_the_owner_stops_at_it(cx: &mut TestAppContext) {
    let bench = Bench::new("failed-pause");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(option_catalog(), cx);
        first_turn(&view, cx);
        received("aabc");
        poll_ahead(&view, cx, Duration::ZERO);
        assert_eq!(standing(&view, cx), Standing::Failed);
        press(&view, cx, Press::Pause);
        go_on(&view, cx);
        assert_eq!(gesture(&view, cx), ("type".into(), 2));
        received("abbc");
        poll_ahead(&view, cx, Duration::ZERO);
        assert_eq!(standing(&view, cx), Standing::Failed);
        // Now the app is closed without a word to the session.
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
    }
    let (view, cx) = bench.launch(option_catalog(), &mut second);
    go_on(&view, cx);
    assert_eq!(gesture(&view, cx), ("type".into(), 3));
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    poll_ahead(&view, cx, QUIET);
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(statuses(&results), [pair("t/1", "pass")]);
    assert_eq!(results["items"][0]["earlier_failures"], 2, "{results}");
    bench.log();
}

/// Leaving the screen ends a composition. That is no failure of an attempt the
/// owner only broke off.
#[gpui::test]
fn what_leaving_does_to_an_attempt_is_no_failure(cx: &mut TestAppContext) {
    let bench = Bench::new("left-open");
    let mut second = cx.clone();
    let mut marking = option_catalog();
    for claim in marking.gestures.iter_mut().flat_map(|g| &mut g.claims) {
        claim.checks = serde_json::from_str(r#"[{"check": "stays_marked", "field": "terminal"}]"#)
            .unwrap_or_else(|error| panic!("{error}"));
    }
    {
        let (view, cx) = bench.launch(marking.clone(), cx);
        first_turn(&view, cx);
        tap::record(|| Event::Mark {
            field: yebisu_check::event::Field::Terminal,
            text: "に".into(),
            selected: None,
            accepted: true,
            at: None,
            client: None,
            retired: false,
        });
        poll_ahead(&view, cx, Duration::ZERO);
        // The app's own handler comes first.
        tap::record(|| Event::Discard {
            field: yebisu_check::event::Field::Terminal,
            why: "unmarked".into(),
        });
        for phase in [AppLifecyclePhase::Inactive, AppLifecyclePhase::Background] {
            view.update(cx, |this, cx| this.device_check_lifecycle(phase, cx));
        }
        quit(&view, cx, None);
    }
    assert!(statuses(&bench.results()).is_empty());
    let (view, cx) = bench.launch(marking, &mut second);
    go_on(&view, cx);
    assert_eq!(gesture(&view, cx), ("type".into(), 1));
    files_written(&view, cx);
    assert!(statuses(&bench.results()).is_empty());
}

/// The results can be copied at any time, and another build begins its own.
#[gpui::test]
fn a_failure_is_in_the_results_while_its_gesture_still_runs(cx: &mut TestAppContext) {
    let bench = Bench::new("failed-open");
    let (view, cx) = bench.launch(option_catalog(), cx);
    first_turn(&view, cx);
    let leave = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        for phase in [AppLifecyclePhase::Inactive, AppLifecyclePhase::Active] {
            view.update(cx, |this, _| this.device_check.lifecycle(phase));
        }
        files_written(view, cx);
        statuses(&bench.results())
    };
    assert!(leave(&view, cx).is_empty());
    received("x");
    poll_ahead(&view, cx, Duration::ZERO);
    for _ in 0..2 {
        assert_eq!(leave(&view, cx), [pair("t/1", "fail")]);
    }
    press(&view, cx, Press::Again);
    owners_turn(&view, cx);
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    poll_ahead(&view, cx, QUIET);
    files_written(&view, cx);
    let results = bench.results();
    assert_eq!(statuses(&results), [pair("t/1", "pass")]);
    assert_eq!(results["items"][0]["earlier_failures"], 1, "once");
}

/// A text comes twice, the second time when its gesture is over, and then the
/// app ends.
#[gpui::test]
fn a_late_double_is_known_after_a_crash(cx: &mut TestAppContext) {
    let bench = Bench::new("late-crash");
    let mut second = cx.clone();
    let mut both = option_catalog();
    let mut next = both.gestures[0].clone();
    next.id = "next".into();
    next.claims[0].items = vec!["t/2".into()];
    both.gestures.push(next);
    {
        let (view, cx) = bench.launch(both.clone(), cx);
        first_turn(&view, cx);
        received("abc");
        poll_ahead(&view, cx, Duration::ZERO);
        poll_ahead(&view, cx, QUIET);
        assert_eq!(gesture(&view, cx).0, "next");
        files_written(&view, cx);
        assert_eq!(statuses(&bench.results()), [pair("t/1", "pass")]);
        received("abc");
        poll_ahead(&view, cx, Duration::ZERO);
        assert_eq!(phase(&view, cx), Phase::Preparing, "its turn did not come");
        quit(&view, cx, None);
    }
    assert_eq!(statuses(&bench.results())[0], pair("t/1", "fail"));
    let (view, cx) = bench.launch(both, &mut second);
    go_on(&view, cx);
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results())[0], pair("t/1", "fail"));
    assert_eq!(gesture(&view, cx).0, "next");
}

/// What failed before an act of the app did is known, also when the owner closes
/// the app at the card that says so, and nothing of the attempt passes.
#[gpui::test]
fn a_failure_before_the_app_gave_up_outlives_the_process(cx: &mut TestAppContext) {
    let bench = Bench::new("broken-failed");
    let mut second = cx.clone();
    let mut refusing = catalog_from("look");
    refusing.gestures.truncate(1);
    for gesture in &mut refusing.gestures {
        for cue in &mut gesture.cues {
            cue.act = Act::Refuse { host: "h1".into() };
        }
        let mut seen = gesture.claims[0].clone();
        seen.items = vec!["t/seen".into()];
        seen.checks.truncate(1);
        seen.source = yebisu_check::catalog::Source::Hand;
        gesture.claims.push(seen);
    }
    let failed = [pair("t/2", "fail"), pair("t/seen", "not_observed")];
    {
        let (view, cx) = bench.launch(refusing.clone(), cx);
        first_turn(&view, cx);
        looked();
        press(
            &view,
            cx,
            Press::Answer {
                question: "where".into(),
                choice: "corner".into(),
            },
        );
        assert_eq!(standing(&view, cx), Standing::Failed);
        marked("に");
        poll_ahead(&view, cx, Duration::ZERO);
        assert!(matches!(phase(&view, cx), Phase::Broken(_)));
        files_written(&view, cx);
        assert_eq!(statuses(&bench.results()), failed, "while it is shown");
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
    }
    assert_eq!(statuses(&bench.results()), failed);
    let (view, cx) = bench.launch(refusing, &mut second);
    go_on(&view, cx);
    assert_eq!(gesture(&view, cx), ("look".into(), 2));
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results()), failed, "and once only");
    bench.log();
}

/// The app could not arrange the gesture, which is no fault of the hand, and
/// then ended while the card said so.
#[gpui::test]
fn an_end_after_the_app_gave_up_fails_nothing(cx: &mut TestAppContext) {
    let bench = Bench::new("broken-crash");
    let mut second = cx.clone();
    let mut refusing = catalog_from("look");
    for cue in refusing.gestures.iter_mut().flat_map(|g| &mut g.cues) {
        cue.act = Act::Refuse { host: "h1".into() };
    }
    {
        let (view, cx) = bench.launch(refusing.clone(), cx);
        first_turn(&view, cx);
        tap::record(|| Event::Mark {
            field: yebisu_check::event::Field::Terminal,
            text: "に".into(),
            selected: None,
            accepted: true,
            at: None,
            client: None,
            retired: false,
        });
        poll_ahead(&view, cx, Duration::ZERO);
        assert!(matches!(phase(&view, cx), Phase::Broken(_)));
        quit(&view, cx, None);
    }
    let (view, cx) = bench.launch(refusing, &mut second);
    let line = on_the_start_page(&view, cx);
    assert!(!line.contains("自分で終了しました"), "{line}");
}
