//! What a session does when it stops in the middle: a pause, a relaunch the
//! gesture asks for, and every other end of the process.
use super::{tests::*, *};
use crate::device_check::{
    bench_tests::*,
    runner_step::Phase,
    store::{OWNER, STATE},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use yebisu_check::{catalog::Act, session::Standing};

/// The process ends without a word: the state is older than the log. `phase`
/// is the last the app heard before that; a crash has none.
fn quit(view: &Entity<Smoke>, cx: &mut VisualTestContext, phase: Option<AppLifecyclePhase>) {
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

fn on_the_start_page(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.update(cx, |this, _| {
        assert!(this.device_check.run().is_none());
        let Some(Card::Start(start)) = &this.device_check.card else {
            panic!("no start page: {:?}", this.device_check.card);
        };
        start.unfinished.clone().unwrap_or_default()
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
    let (view, cx) = second.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        let root = bench.root.join("sessions");
        this.start_device_check_in(root, Some(catalog_from("restart")), Some(hosts), cx);
        this.device_check.pid = pid;
    });
    wait(&view, cx, "the session", |this| {
        this.device_check.run().is_some()
    });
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
