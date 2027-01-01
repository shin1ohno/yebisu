//! Gestures that go on without a break, a cycle that turns the settings of the app,
//! the sessions of this device, and the setup pages that need no tap.
use super::{hour_tests::*, tests::*, *};
use crate::device_check::{
    bench_tests::*,
    view_model::{Step, Summary, Turn},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::time::Duration;
use yebisu_check::{
    catalog::{Act, Device, Program},
    event::{At, KeyPhase, Origin, Outcome, Placement, Received, Rect},
    session::Standing,
};

/// A word that is typed with Option as Alt, one that goes on from there, and one that
/// is arranged for itself.
fn chain() -> Catalog {
    let prepare = |value: &str| {
        json!([{"do": "set", "option": "option_key", "value": value},
            {"do": "indent", "host": "h1", "left": 5}])
    };
    let with = |mut word: Value, more: &[(&str, Value)]| {
        for (name, value) in more {
            word[name] = value.clone();
        }
        word
    };
    catalog_of(json!([
        with(word("a"), &[("prepare", prepare("alt"))]),
        with(
            word("b"),
            &[("prepare", prepare("alt")), ("goes_on", json!(true))]
        ),
        with(word("c"), &[("prepare", json!([]))]),
    ]))
}

fn in_turn(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    phase(view, cx) == Phase::Doing
}

#[gpui::test]
fn a_gesture_goes_on_without_arranging_anything(cx: &mut TestAppContext) {
    let bench = Bench::new("chain");
    let (view, cx) = bench.launch(chain(), cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    assert_eq!(host_acts().len(), 1);
    assert!(option_key(&view, cx));
    types(&view, cx, "a");
    // At once the hand's turn, with the same settings.
    assert_eq!(gesture(&view, cx).0, "b");
    assert!(in_turn(&view, cx));
    assert_eq!(host_acts(), []);
    assert!(option_key(&view, cx));
    // Repeated alone it is arranged from the start.
    press(&view, cx, Press::Again);
    assert_eq!(phase(&view, cx), Phase::Preparing);
    owners_turn(&view, cx);
    assert_eq!(host_acts().len(), 1);
    assert!(option_key(&view, cx));
    types(&view, cx, "b");
    // The settings go back with the end of the chain.
    owners_turn(&view, cx);
    wait(&view, cx, "the owner's option", |this| {
        !this.settings_values().option_alt
    });
    types(&view, cx, "c");
    files_written(&view, cx);
    let passed = ["i/a", "i/b", "i/c"].map(|item| pair(item, "pass"));
    assert_eq!(statuses(&bench.results()), passed);
}

/// What a gesture kept yebisu from doing, and its call back, are over with it, also
/// when the next one goes on from there. That one has what its own preparation says, as
/// when it is repeated alone.
#[gpui::test]
fn a_chain_keeps_no_guard_of_the_gesture_before(cx: &mut TestAppContext) {
    use crate::device_check::guard;
    let bench = Bench::new("chain-guards");
    let (stays, calls) = (
        json!({"do": "stay_here"}),
        json!({"do": "call_back", "after_ms": 25000}),
    );
    let link = |id: &str, acts: Value| {
        let mut link = word(id);
        link["prepare"] = acts;
        link["goes_on"] = json!(id != "a");
        link
    };
    let chain = catalog_of(json!([
        link("a", json!([stays, calls])),
        link("b", json!([])),
        link("c", json!([stays])),
        link("d", json!([calls])),
    ]));
    let (view, cx) = bench.launch(chain, cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    let called = || {
        guard::tests::CALLED.take();
        guard::lifecycle(true);
        guard::tests::CALLED.take().len() == 1
    };
    for (id, stays, calls) in [
        ("a", true, true),
        ("b", false, false),
        ("c", true, false),
        ("d", false, true),
    ] {
        assert_eq!(gesture(&view, cx).0, id);
        assert_eq!((guard::stays_here(), called()), (stays, calls), "{id}");
        types(&view, cx, id);
    }
}

/// On a Mac the window can be closed in the middle of a gesture, and another one comes up
/// in the same process with the start page. Nobody is called back from there.
#[gpui::test]
fn another_window_keeps_no_call_of_the_gesture_in_the_first(cx: &mut TestAppContext) {
    use crate::device_check::guard;
    let bench = Bench::new("window-guards");
    let mut second = cx.clone();
    let mut away = word("a");
    away["prepare"] = json!([{"do": "call_back", "after_ms": 25000}, {"do": "stay_here"}]);
    let away = || catalog_of(json!([away.clone()]));
    let (first, cx) = bench.launch(away(), cx);
    press(&first, cx, Press::Begin);
    owners_turn(&first, cx);
    assert!(guard::stays_here());
    first.update(cx, |this, _| this.device_check = DeviceCheck::default());
    bench.launch(away(), &mut second);
    assert!(!guard::stays_here());
    guard::tests::CALLED.take();
    guard::lifecycle(true);
    assert_eq!(guard::tests::CALLED.take(), []);
}

/// What did not pass leaves the app in a state that nobody knows.
#[gpui::test]
fn behind_a_failure_a_chain_is_arranged_anew(cx: &mut TestAppContext) {
    let bench = Bench::new("chain-fails");
    let (view, cx) = bench.launch(chain(), cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    host_acts();
    types(&view, cx, "x");
    assert_eq!(gesture(&view, cx).0, "b");
    assert_eq!(phase(&view, cx), Phase::Preparing);
    owners_turn(&view, cx);
    assert_eq!(host_acts().len(), 1);
    // So is one that the session went back to.
    types(&view, cx, "b");
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    press(&view, cx, Press::Redo("a".into()));
    owners_turn(&view, cx);
    host_acts();
    types(&view, cx, "a");
    assert_eq!(gesture(&view, cx).0, "c", "it goes on where it stood");
}

/// Up and Option-X, with Option as the layout's own key and as Alt.
fn cycle() -> Catalog {
    catalog_of(
        json!([{"id": "g", "stage": "s", "title": "g", "steps": ["押す"], "seconds": 30,
        "cycle": {"host": "h1", "vary": [
                {"option": "key_reports", "values": [false, true]},
                {"option": "option_key", "values": ["native", "alt"]}],
            "keys": [{"press": "up", "gives": [
                {"when": {"key_reports": true}, "input": "<up><up:up>"}, {"input": "<up>"}]}]},
        "claims": [{"items": ["i/up"], "say": "x", "source": "hand",
            "checks": [{"check": "key_cycle"}]}]}, word("b")]),
    )
}

fn key(phase: KeyPhase) {
    tap::record(|| Event::Key {
        phase,
        chord: "up".into(),
        origin: Origin::Hardware,
        outcome: Outcome::Terminal,
        usage: None,
        characters: None,
    });
}

fn arrives(phase: KeyPhase) {
    tap::record(|| Event::Received {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        what: Received::Key {
            chord: "up".into(),
            phase,
        },
        bytes: None,
        link: None,
    });
}

/// What the host and the recorder say about the settings: the bench has neither.
fn tell(view: &Entity<Smoke>, cx: &mut VisualTestContext, acts: Vec<Act>) {
    for act in acts {
        if let Act::ReportKeys { host, on } = act {
            tap::record(|| Event::Host {
                host,
                did: if on { "report_keys" } else { "report_keys off" }.into(),
                spot: None,
            });
        }
    }
    let alt = option_key(view, cx);
    tap::record(|| Event::Screen {
        key: "mode.options.option_key".into(),
        value: json!(if alt { "alt" } else { "native" }),
    });
}

fn asks(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<(String, usize, bool)> {
    let step: Step = step(view, cx);
    step.round
        .map(|round| (round.sign, round.left, round.ready))
}

/// The round that the session is at, without a poll: how many are behind it, and whether
/// the card asks for it. Between two rounds there is none.
fn round(this: &Smoke) -> Option<(usize, bool)> {
    let session = &this.device_check.run()?.session;
    let over = session.saved()?.record;
    let over = over
        .iter()
        .filter(|event| matches!(event.event, Event::Round { over: true, .. }));
    let (behind, asked) = (over.count(), session.asked_round()?);
    // A round that was just decided is the last one still.
    (behind + asked.left == 4).then_some((behind, asked.ready))
}

#[gpui::test]
fn a_cycle_sets_the_app_and_the_host_between_two_presses(cx: &mut TestAppContext) {
    /// Between two presses of a quick hand.
    const HAND: Duration = Duration::from_millis(80);
    let bench = Bench::new("cycle");
    let (view, cx) = bench.launch(cycle(), cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    let (mut settings, mut pressed) = (Vec::new(), Instant::now());
    for left in (1..=4).rev() {
        wait(&view, cx, "the next round", |this| {
            round(this).is_some_and(|(behind, _)| behind + left == 4)
        });
        let acts = host_acts();
        settings.push((option_key(&view, cx), acts.len()));
        // The card does not ask before the settings are in the record. The app's own
        // are there with the next frame; the host's the bench has to tell. It does so
        // before the next poll: a setting that is late by then is waited for no longer.
        if !acts.is_empty() {
            assert_eq!(
                view.read_with(cx, |this, _| round(this)),
                Some((4 - left, false))
            );
        }
        tell(&view, cx, acts);
        // The settings of the owner are kept on the disk before the first change.
        wait(&view, cx, "the key on the card", |this| {
            round(this) == Some((4 - left, true))
        });
        assert_eq!(asks(&view, cx), Some(("↑".to_owned(), left, true)));
        // No hand presses the next key within the time that a receipt may be early or
        // late by, and the judge would take it for the first one's.
        std::thread::sleep(HAND.saturating_sub(pressed.elapsed()));
        pressed = Instant::now();
        key(KeyPhase::Down);
        arrives(KeyPhase::Down);
        key(KeyPhase::Up);
        if left <= 2 {
            arrives(KeyPhase::Up);
        }
    }
    wait(&view, cx, "the end of the cycle", |this| {
        let run = this.device_check.run();
        run.is_some_and(|run| run.session.asked_round().is_none())
    });
    assert_eq!(settings, [(false, 1), (true, 0), (false, 1), (true, 0)]);
    assert_eq!(asks(&view, cx), None);
    let claims = step(&view, cx).claims;
    assert_eq!(standing(&view, cx), Standing::Settled, "{claims:?}");
    poll_ahead(&view, cx, Duration::from_millis(1500));
    assert_eq!(gesture(&view, cx).0, "b");
    files_written(&view, cx);
    // Every round is in the file, in order and without a gap.
    let rounds = bench
        .log()
        .into_iter()
        .filter_map(|event| match event.event {
            Event::Round { step, over, .. } => Some((step, over)),
            _ => None,
        });
    let wanted: Vec<(usize, bool)> = (0..4).flat_map(|at| [(at, false), (at, true)]).collect();
    assert_eq!(rounds.collect::<Vec<_>>(), wanted);
    wait(&view, cx, "the owner's option", |this| {
        !this.settings_values().option_alt
    });
}

fn program(text: [(&str, &str, &[&str]); 3]) -> Program {
    let sessions: Vec<Value> = text
        .iter()
        .map(|(id, device, stages)| {
            json!({"id": id, "title": format!("{id} の確認"), "for": device, "stages": stages})
        })
        .collect();
    let stage = |id: &str| {
        let mut gesture = word(id);
        gesture["stage"] = json!(id);
        json!({"stage": {"id": id, "title": id, "setup": []}, "gestures": [gesture]}).to_string()
    };
    let files = ["a", "b"].map(|id| (id, stage(id)));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(id, text)| (*id, text.as_str()))
        .collect();
    Program::assemble(&json!({"sessions": sessions}).to_string(), &files)
        .unwrap_or_else(|error| panic!("{error}"))
}

/// The page of this device, as after a launch.
fn shows(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    device: Device,
) -> (String, Vec<(String, String)>) {
    view.update(cx, |this, _| {
        let program = program([
            ("hour", "ipad", &["a", "b"]),
            ("visit", "ipad", &["b"]),
            ("mini", "ipad_mini", &["a"]),
        ]);
        this.device_check.program = Some(Arc::new(program));
        this.device_check.device = device;
        this.device_check.mode = Mode::Loading { launch: false };
        if let Some(store) = &mut this.device_check.store {
            store.find();
        }
    });
    wait(view, cx, "the start page", |this| {
        matches!(this.device_check.mode, Mode::Start(_))
    });
    view.update(cx, |this, _| match &this.device_check.card {
        Some(Card::Start(start)) => {
            let others = start.others.iter();
            let others = others.map(|one| (one.id.clone(), one.title.clone()));
            (start.about.clone(), others.collect())
        }
        other => panic!("{other:?}"),
    })
}

#[gpui::test]
fn the_start_page_offers_what_is_for_this_device(cx: &mut TestAppContext) {
    let bench = Bench::new("sessions");
    let (view, cx) = bench.launch(words(), cx);
    let (about, others) = shows(&view, cx, Device::Mac);
    assert!(about.contains("入っていません"), "{about}");
    assert_eq!(others, []);
    press(&view, cx, Press::Begin);
    assert!(
        view.update(cx, |this, _| this.device_check.run().is_none()),
        "nothing to begin"
    );
    let (about, others) = shows(&view, cx, Device::IpadMini);
    assert!(about.contains("1個の操作"), "{about}");
    assert_eq!(others, []);
    let (about, others) = shows(&view, cx, Device::Ipad);
    assert!(
        about.contains("hour の確認") && about.contains("2個の操作"),
        "{about}"
    );
    assert_eq!(others, [("visit".to_owned(), "visit の確認".to_owned())]);
    press(&view, cx, Press::BeginOther("visit".into()));
    owners_turn(&view, cx);
    assert_eq!(gesture(&view, cx).0, "b");
    files_written(&view, cx);
    assert_eq!(bench.results()["catalog"], "visit");
    // The unfinished one goes on as what it is, also on the page of another device.
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    press(&view, cx, Press::GoOn);
    owners_turn(&view, cx);
    types(&view, cx, "b");
    summary_of(&view, cx);
    files_written(&view, cx);
    assert_eq!(statuses(&bench.results()), [pair("i/b", "pass")]);
}

fn keyboard(hardware: bool) {
    tap::record(|| Event::Keyboard {
        placement: Placement::Hidden,
        frame: Rect::default(),
        hardware,
        language: None,
    });
}

/// A page that asks only for the keyboard is over once that is attached.
#[gpui::test]
fn a_setup_page_closes_by_itself(cx: &mut TestAppContext) {
    let bench = Bench::new("ready");
    let text = json!({"id": "ready", "gestures": [word("a")], "stages": [{"id": "s", "title": "s",
        "setup": ["キーボードをつなぎます。"], "copy": "P8-text-かな",
        "ready_when": {"check": "is", "fact": "hardware_keyboard", "value": true,
            "given": {"is": "start"}}}]});
    let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = bench.launch(catalog, cx);
    press(&view, cx, Press::Begin);
    keyboard(false);
    poll_ahead(&view, cx, Duration::ZERO);
    assert_eq!(phase(&view, cx), Phase::Setup);
    press(&view, cx, Press::Copy("P8-text-かな".into()));
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("P8-text-かな"));
    assert_eq!(phase(&view, cx), Phase::Setup, "the page stays");
    keyboard(true);
    owners_turn(&view, cx);
    types(&view, cx, "a");
    summary_of(&view, cx);
}

/// What yebisu itself decides is nothing that the owner gets ready.
#[test]
fn a_page_waits_only_for_the_owner() {
    let text = json!({"id": "c", "gestures": [word("a")], "stages": [{"id": "s", "title": "s",
        "setup": ["."], "ready_when": {"check": "is", "fact": {"screen": "palette.open"},
            "value": true, "given": {"is": "start"}}}]});
    let refused = Catalog::parse(&text.to_string()).err();
    let why = refused.map(|error| error.to_string()).unwrap_or_default();
    assert!(why.contains("the owner does not do"), "{why}");
}

/// A Mac's window is closed and opened again: the same process, and the gesture that
/// asked for it goes on in the new one.
#[gpui::test]
fn a_gesture_goes_on_in_the_window_that_was_opened_again(cx: &mut TestAppContext) {
    let bench = Bench::new("reopened");
    let mut second = cx.clone();
    let reopens = || {
        catalog_of(json!([gesture_of(
            "w",
            json!({"claims": [
            {"items": ["i/1"], "say": "x", "source": "hand",
             "only_if": [{"check": "seen", "what": {"is": "reopened"}, "times": {"at_least": 1}}],
             "checks": [{"check": "seen", "what": {"is": "after", "first": {"is": "reopened"},
                "then": {"is": "received", "text": "back"}}, "times": {"exactly": 1}}]}]})
        )]))
    };
    let pid;
    {
        let (view, cx) = bench.launch(reopens(), cx);
        press(&view, cx, Press::Begin);
        owners_turn(&view, cx);
        received("before");
        poll_ahead(&view, cx, Duration::ZERO);
        pid = view.update(cx, |this, _| this.device_check.pid);
        view.update(cx, |this, cx| {
            this.device_check_lifecycle(AppLifecyclePhase::Disconnected, cx);
        });
        files_written(&view, cx);
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    let (view, cx) = second.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        let root = bench.root.join("sessions");
        this.start_device_check_in(root, Some(reopens()), Some(kept_hosts), cx);
        this.device_check.pid = pid;
    });
    wait(&view, cx, "the session", |this| {
        this.device_check.run().is_some()
    });
    assert!(in_turn(&view, cx), "nobody has to tap 「続きから」");
    assert_eq!(standing(&view, cx), Standing::Open);
    received("back");
    poll_ahead(&view, cx, Duration::ZERO);
    assert_eq!(standing(&view, cx), Standing::Settled);
    assert_eq!(step(&view, cx).turn, Turn::Settled);
    let log = bench.log();
    let count = |wanted: fn(&Event) -> bool| log.iter().filter(|e| wanted(&e.event)).count();
    assert_eq!(count(|event| matches!(event, Event::Launch { .. })), 1);
}

/// The keyboard was there when the owner paused, and is not when he goes on: what was
/// recorded before says nothing about now.
#[gpui::test]
fn a_page_does_not_close_by_what_was_so_before_a_break(cx: &mut TestAppContext) {
    let bench = Bench::new("ready-stale");
    let stage = |id: &str, more: Value| {
        let mut stage = json!({"id": id, "title": id, "setup": []});
        for (name, value) in more.as_object().into_iter().flatten() {
            stage[name] = value.clone();
        }
        stage
    };
    let mut second = word("b");
    second["stage"] = json!("keyboard");
    let text = json!({"id": "ready", "gestures": [word("a"), second], "stages": [
        stage("s", json!({})),
        stage("keyboard", json!({"setup": ["キーボードをつなぎます。"],
            "ready_when": {"check": "is", "fact": "hardware_keyboard", "value": true,
                "given": {"is": "start"}}}))]});
    let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = bench.launch(catalog, cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    keyboard(true);
    types(&view, cx, "a");
    // It is there already, so the page needs nobody.
    owners_turn(&view, cx);
    assert_eq!(gesture(&view, cx).0, "b");
    press(&view, cx, Press::Pause);
    rest(&view, cx);
    view.update(cx, |this, cx| {
        this.press_device_check(None, Press::GoOn, cx);
        // The poll comes before the first frame, which tells how things are now.
        this.poll_device_check_at(Instant::now(), cx);
    });
    assert_eq!(phase(&view, cx), Phase::Setup, "nobody knows yet");
    keyboard(false);
    poll_ahead(&view, cx, Duration::from_millis(1000));
    assert_eq!(phase(&view, cx), Phase::Setup);
    keyboard(true);
    owners_turn(&view, cx);
    types(&view, cx, "b");
    summary_of(&view, cx);
}

/// A gesture that has the hand change a setting leaves the owner's to the next one.
#[gpui::test]
fn a_setting_that_the_hand_changed_goes_back(cx: &mut TestAppContext) {
    let bench = Bench::new("hand-sets");
    let (view, cx) = bench.launch(words(), cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.update(cx, |this, cx| {
        let mut values = this.settings_values();
        values.option_alt = true;
        this.apply_settings(values, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(option_key(&view, cx));
    types(&view, cx, "a");
    owners_turn(&view, cx);
    assert_eq!(gesture(&view, cx).0, "b");
    wait(&view, cx, "the owner's option", |this| {
        !this.settings_values().option_alt
    });
}

/// The second word rests on the first one, which was skipped: it is passed over, and the
/// page leads to the first one before it offers the second.
#[gpui::test]
fn what_rests_on_another_gesture_comes_behind_it(cx: &mut TestAppContext) {
    let bench = Bench::new("rests-on");
    let mut first = word("a");
    first["keeps"] = json!([{"name": "typed", "what": {"item": "i/a"}}]);
    let mut second = word("b");
    second["claims"][0]["only_if"] = json!([{"check": "is", "fact": {"kept": "a/typed"}, "value": "pass",
        "given": {"is": "start"}}]);
    let (view, cx) = bench.launch(catalog_of(json!([first, second, word("c")])), cx);
    press(&view, cx, Press::Begin);
    owners_turn(&view, cx);
    press(&view, cx, Press::Cannot("今日は時間がない"));
    owners_turn(&view, cx);
    assert_eq!(gesture(&view, cx).0, "c");
    types(&view, cx, "c");
    let offers = |summary: &Summary| {
        let open = summary.failures.open.iter();
        open.map(|one| (one.gesture.clone(), one.waits_for.clone()))
            .collect::<Vec<_>>()
    };
    let skipped = ("a".to_owned(), None);
    let waits = ("b".to_owned(), Some("a と打つ".to_owned()));
    assert_eq!(offers(&summary_of(&view, cx)), [skipped, waits]);
    press(&view, cx, Press::Redo("a".into()));
    owners_turn(&view, cx);
    types(&view, cx, "a");
    assert_eq!(offers(&summary_of(&view, cx)), [("b".to_owned(), None)]);
    press(&view, cx, Press::Redo("b".into()));
    owners_turn(&view, cx);
    types(&view, cx, "b");
    assert_eq!(offers(&summary_of(&view, cx)), []);
    files_written(&view, cx);
    let passed = ["i/a", "i/b", "i/c"].map(|item| pair(item, "pass"));
    let mut found = statuses(&bench.results());
    found.sort();
    assert_eq!(found, passed);
}
