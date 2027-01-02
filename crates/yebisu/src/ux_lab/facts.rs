//! The facts form of the questions, its answers and the alerts, against
//! hosts whose agents ask as the real programs do.
use super::{
    cards::{at_work, middle, names, press, reached, says, work},
    face::EDGE,
    fleet::{AgentSpec, FleetSpec, Happened, HostSpec, Phase, Question, SpaceSpec, Step},
    screen::{Device, Screen},
    whole::read_on,
};
use crate::shell::design::{Alert, Design, Inbox, Labels, QuestionForm, choose};
use std::time::Duration;

const AUTO: &str = "Yes, and switch to auto mode · auto mode handles these prompts for you";

/// What Claude Code asks before it runs `command`, of one row or of many.
pub(super) fn run(command: &str, always: Option<&str>) -> Question {
    let mut screen = vec!["Bash command", "What the agent says of it", "", EDGE];
    screen.extend(command.lines());
    screen.extend([EDGE, "", "Do you want to proceed?"]);
    let always = always.map(|what| format!("Yes, and don’t ask again for: {what} *"));
    let mut options = vec!["Yes".to_owned()];
    options.extend(always);
    options.extend([AUTO.into(), "No".into()]);
    Question {
        kind: "permission".into(),
        msg: "Claude needs your permission to use Bash".into(),
        screen: screen.into_iter().map(str::to_owned).collect(),
        no: Some(options.len()),
        want: Some(1),
        options,
        ..Question::default()
    }
}

pub(super) fn dock() -> Design {
    Design {
        inbox: Inbox::Dock,
        answer_on_card: true,
        oldest_first: true,
        question_form: QuestionForm::Facts,
        labels: Labels::Verb,
        risk_mark: true,
        ..Design::default()
    }
}

#[test]
#[ignore = "UX lab"]
fn a_question_is_shown_by_what_decides_it() {
    for inbox in [Inbox::Dock, Inbox::Sidebar, Inbox::Main] {
        let design = Design { inbox, ..dock() };
        let ask = run("rm -rf dist && npm ci", Some("rm -rf dist"));
        let mut screen = at_work(design, vec![vec![ask]]);
        for words in [
            "rm -rf dist",
            "DELETES",
            "Run",
            "What the agent says",
            "Allow",
            "Deny",
        ] {
            assert!(says(&mut screen, words), "{inbox:?}: {words}");
        }
        assert!(says(&mut screen, "rm -rf dist *"), "what always is for");
        assert!(!says(&mut screen, "Do you want to proceed?"));
        press(&mut screen, "attention-answer-studio-t2-4", 1.5);
        assert_eq!(reached(&screen), ["t2 4"], "{inbox:?}");
    }
}

#[test]
#[ignore = "UX lab"]
fn a_question_of_another_shape_is_shown_whole() {
    let ask = Question {
        screen: vec![
            "Bash command".into(),
            "  rm -rf dist".into(),
            "Do you want to proceed?".into(),
        ],
        ..run("", None)
    };
    let mut screen = at_work(dock(), vec![vec![ask]]);
    assert!(says(&mut screen, "Bash command"));
    assert!(!says(&mut screen, "Allow"));
}

#[test]
#[ignore = "UX lab"]
fn a_long_command_is_shown_whole_or_not_answered() {
    for times in [2, 6, 12] {
        let test = |n: usize| {
            format!(
                "docker run --rm -v /srv/www:/work -w /work node:22 sh -c 'npm ci && npm test {n}' && "
            )
        };
        let tests: String = (0..times).map(test).collect();
        let ask = run(&format!("{tests}npm publish"), None);
        let mut screen = at_work(dock(), vec![vec![ask]]);
        // The terminal and the card may both break it anywhere.
        let seen = read_on(&mut screen, "PUBLISHES");
        for n in 0..times {
            assert!(seen.contains(&format!("npmtest{n}'&&")), "{times}: {n}");
        }
        assert!(seen.contains("&&npmpublish"), "{times}: {seen}");
        press(&mut screen, "attention-answer-studio-t2-1", 1.5);
        assert_eq!(reached(&screen), ["t2 1"]);
    }
}

/// The three agents of a dock, each with other answers to give.
fn three() -> Vec<Vec<Question>> {
    vec![
        vec![run("cargo test", Some("cargo test"))],
        vec![run("git push --force origin main", None)],
        vec![run("cargo doc --workspace", Some("cargo doc"))],
    ]
}

#[test]
#[ignore = "UX lab"]
fn allow_and_deny_keep_their_places() {
    let mut screen = at_work(dock(), three());
    let mut places = Vec::new();
    for (agent, deny) in [("t2", 4), ("t3", 3), ("t4", 4)] {
        let name = |key: usize| format!("attention-answer-studio-{agent}-{key}");
        let pair = (
            middle(&mut screen, &name(1)),
            middle(&mut screen, &name(deny)),
        );
        places.push(pair);
        press(&mut screen, &name(1), 1.0);
    }
    assert_eq!(places[0], places[1]);
    assert_eq!(places[0], places[2]);
    assert_eq!(reached(&screen), ["t2 1", "t3 1", "t4 1"]);
}

/// Where a control is now.
fn place(screen: &mut Screen, name: &str) -> gpui::Bounds<gpui::Pixels> {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let mut found = look.controls.iter().filter(|c| c.name == name);
    found.next().unwrap_or_else(|| panic!("no {name}")).at
}

#[test]
#[ignore = "UX lab"]
fn an_ordinary_question_moves_neither_the_dock_nor_its_answers() {
    let access = || {
        let mut ask = run("rm -rf node_modules", Some("rm"));
        ask.options[1] = "Yes, and always allow access to \
                          /home/owner/src/auth-service/node_modules from this project"
            .into();
        ask
    };
    for labels in [Labels::Whole, Labels::Verb] {
        for device in ["pro13", "mini", "mini-portrait"] {
            choose(Design { labels, ..dock() });
            let asks = three().into_iter().chain([vec![access()]]).collect();
            let device = Device {
                hardware_keyboard: true,
                ..Device::named(device).unwrap_or_default()
            };
            let screen = Screen::boot(&super::cards::asking(asks), device);
            let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
            screen.hands.wait(Duration::from_secs(4));
            let mut places = Vec::new();
            for (agent, last) in [("t2", 4), ("t3", 3), ("t4", 4), ("t5", 4)] {
                let name = |key: usize| format!("attention-answer-studio-{agent}-{key}");
                let card = format!("attention-card-studio-{agent}");
                let all = [&card, &name(1), &name(last)];
                places.push(all.map(|name| place(&mut screen, name)));
                press(&mut screen, &name(1), 1.0);
            }
            assert!(places.iter().all(|now| *now == places[0]), "{places:#?}");
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn the_dock_covers_no_line_that_somebody_writes_in() {
    choose(dock());
    // Nobody is asked yet; then a question comes that is longer than the dock.
    let long = (1..=10)
        .map(|n| format!("echo step {n}"))
        .collect::<Vec<_>>();
    let fleet = later(vec![
        (900., run("cargo test", None)),
        (5., run(&long.join("\n"), None)),
    ]);
    let device = Device {
        hardware_keyboard: true,
        ..Device::default()
    };
    let mut screen = Screen::boot(&fleet, device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    for _ in 0..8 {
        screen.hands.chord("x");
        screen.hands.wait(Duration::from_millis(500));
    }
    let bottom = |screen: &mut Screen| place(screen, "terminal-input").bottom();
    let top = |screen: &mut Screen| place(screen, "attention-card-mini-t1").top();
    assert!(
        bottom(&mut screen) <= top(&mut screen),
        "its line is in sight"
    );
    let low = top(&mut screen);
    screen.hands.wait(Duration::from_secs(2));
    assert!(top(&mut screen) < low, "then the question has its room");
}

#[test]
#[ignore = "UX lab"]
fn the_dock_gives_its_room_to_a_terminal_that_asks_much() {
    let rows = |count: usize| {
        (1..=count)
            .map(|n| format!("echo step {n}"))
            .collect::<Vec<_>>()
    };
    for (count, docked) in [(1, true), (4, true), (12, false), (40, false)] {
        choose(dock());
        let ask = run(&rows(count).join("\n"), None);
        let others = vec![(1., ask), (1., run("cargo test", None))];
        let device = Device {
            hardware_keyboard: true,
            ..Device::named("mini").unwrap_or_default()
        };
        let mut screen = Screen::boot(&later(others), device).unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(4));
        // Every three seconds its question is read anew, and nothing changes.
        for _ in 0..12 {
            let cards = names(&mut screen, "attention-card");
            let here = vec!["attention-card-studio-t1".to_owned()];
            assert_eq!(cards, if docked { here } else { Vec::new() }, "{count}");
            screen.hands.wait(Duration::from_secs(1));
        }
        if docked {
            press(&mut screen, "attention-answer-studio-t1-1", 1.5);
        } else {
            screen.hands.chord("1");
            screen.hands.wait(Duration::from_millis(1500));
        }
        assert_eq!(reached(&screen), ["t1 1"], "{count}");
        let next = vec!["attention-card-mini-t1".to_owned()];
        assert_eq!(names(&mut screen, "attention-card"), next, "{count}");
    }
}

#[test]
#[ignore = "UX lab"]
fn the_software_keyboard_comes_only_with_a_question_that_takes_words() {
    choose(Design {
        quiet_keyboard: true,
        ..dock()
    });
    let words = Question {
        options: Vec::new(),
        screen: vec![String::new(), "● Which Node version should CI use?".into()],
        text: Some("22".into()),
        ..run("", None)
    };
    let asks = vec![vec![run("cargo test", Some("cargo test"))], vec![words]];
    let device = Device::named("mini").unwrap_or_default();
    let screen = Screen::boot(&super::cards::asking(asks), device);
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    assert!(screen.hands.keyboard.is_up());
    press(&mut screen, "sidebar-core-agent-studio-t2", 1.5);
    assert!(!screen.hands.keyboard.is_up());
    assert!(says(&mut screen, "Do you want to proceed?"), "its terminal");
    press(&mut screen, "sidebar-core-agent-studio-t3", 1.5);
    assert!(screen.hands.keyboard.is_up());
}

#[test]
#[ignore = "UX lab"]
fn the_dock_steps_aside_while_its_owner_writes() {
    choose(dock());
    let words = Question {
        kind: "question".into(),
        msg: "Claude is waiting for your input".into(),
        screen: vec![String::new(), "● Which Node version should CI use?".into()],
        text: Some("22".into()),
        ..Question::default()
    };
    let ask = run("cargo test", Some("cargo test"));
    let screen = Screen::boot(&later(vec![(1.0, words), (1.5, ask)]), Device::default());
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    // The first agent is on the screen and the keyboard is up.
    assert!(screen.hands.keyboard.is_up());
    assert!(names(&mut screen, "attention-card").is_empty());
    screen.hands.insert("22");
    screen.hands.wait(Duration::from_millis(300));
    screen.hands.return_key();
    screen.hands.wait(Duration::from_millis(1500));
    assert_eq!(reached(&screen), ["t1 22"]);
    assert!(!screen.hands.keyboard.is_up());
    press(&mut screen, "attention-answer-mini-t1-1", 1.0);
    assert_eq!(reached(&screen), ["t1 22", "t1 1"]);
}

/// The dock stands where the keyboard was: a finger that still types there
/// answers nothing, though the dock asks what it asked before it went.
#[test]
#[ignore = "UX lab"]
fn a_dock_that_comes_back_takes_no_tap_at_once() {
    let words = Question {
        kind: "question".into(),
        msg: "Claude is waiting for your input".into(),
        screen: vec![String::new(), "● Which Node version should CI use?".into()],
        text: Some("22".into()),
        ..Question::default()
    };
    let answer = "attention-answer-mini-t1-1";
    for writes in [true, false] {
        choose(Design {
            guard_ms: 600,
            ..dock()
        });
        let ask = run("cargo test", Some("cargo test"));
        let asks = vec![(1.0, words.clone()), (1.5, ask)];
        let screen = Screen::boot(&later(asks), Device::default());
        let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(4));
        assert!(screen.hands.hide_key());
        screen.hands.wait(Duration::from_secs(2));
        assert!(!names(&mut screen, answer).is_empty(), "the other one asks");
        press(&mut screen, "terminal-input", 2.0);
        assert!(screen.hands.keyboard.is_up());
        assert!(names(&mut screen, answer).is_empty(), "its owner writes");
        let sent: &[&str] = match writes {
            true => {
                screen.hands.insert("22");
                screen.hands.wait(Duration::from_millis(300));
                screen.hands.return_key();
                &["t1 22"]
            }
            false => {
                assert!(screen.hands.hide_key());
                &[]
            }
        };
        until(&mut screen, |screen| !names(screen, answer).is_empty());
        // It comes down with the keyboard, and then it stands.
        screen.hands.wait(Duration::from_millis(200));
        let at = middle(&mut screen, answer);
        screen.hands.tap(at, Duration::from_millis(60));
        screen.hands.wait(Duration::from_secs(1));
        assert_eq!(reached(&screen), sent, "writes {writes}");
        press(&mut screen, answer, 1.0);
        assert_eq!(reached(&screen), [sent, &["t1 1"]].concat());
    }
}

#[test]
#[ignore = "UX lab"]
fn what_takes_a_tap_comes_before_what_takes_words() {
    let words = Question {
        kind: "question".into(),
        options: Vec::new(),
        screen: vec![String::new(), "● Which Node version should CI use?".into()],
        text: Some("22".into()),
        ..run("", None)
    };
    let tap = || vec![run("cargo test", Some("cargo test"))];
    let mut screen = at_work(dock(), vec![vec![words], tap(), tap()]);
    for agent in ["t3", "t4"] {
        press(
            &mut screen,
            &format!("attention-answer-studio-{agent}-1"),
            1.0,
        );
    }
    assert!(says(&mut screen, "Which Node version"));
    assert!(!names(&mut screen, "attention-reply-studio-t2").is_empty());
}

#[test]
#[ignore = "UX lab"]
fn the_dock_asks_what_the_terminal_above_it_asks() {
    let mut screen = at_work(dock(), three());
    press(&mut screen, "sidebar-core-agent-studio-t4", 1.0);
    assert!(says(&mut screen, "1. Yes"), "its terminal");
    press(&mut screen, "attention-answer-studio-t4-1", 1.0);
    // Then the others go on from the one that has waited longest.
    press(&mut screen, "attention-answer-studio-t2-1", 1.0);
    assert_eq!(reached(&screen), ["t4 1", "t2 1"]);
}

/// Simulated milliseconds until `done`, frame by frame.
fn until(screen: &mut Screen, done: impl Fn(&mut Screen) -> bool) -> u128 {
    let start = std::time::Instant::now();
    while !done(screen) {
        assert!(start.elapsed() < Duration::from_secs(5), "it never comes");
        screen.hands.frame();
    }
    start.elapsed().as_millis()
}

#[test]
#[ignore = "UX lab"]
fn the_next_question_stands_there_at_the_tap() {
    for inbox in [Inbox::Dock, Inbox::Sidebar] {
        let mut screen = at_work(Design { inbox, ..dock() }, three());
        let at = middle(&mut screen, "attention-answer-studio-t2-1");
        screen.hands.tap(at, Duration::from_millis(60));
        let gone = |s: &mut Screen| names(s, "attention-card-studio-t2").is_empty();
        let next = |s: &mut Screen| {
            !names(s, "attention-answer-studio-t3-1").is_empty()
                && (inbox == Inbox::Sidebar || gone(s))
        };
        let shown = until(&mut screen, next);
        println!("GAP {inbox:?}: the next question after {shown} ms");
        assert!(shown <= 34, "{inbox:?}: {shown} ms");
        // A second tap of the same finger is not an answer to it.
        screen.hands.tap(at, Duration::from_millis(60));
        screen.hands.wait(Duration::from_secs(2));
        assert_eq!(reached(&screen), ["t2 1"]);
    }
}

#[test]
#[ignore = "UX lab"]
fn a_finger_beside_an_answer_opens_nothing() {
    let mut screen = at_work(dock(), three());
    let allow = middle(&mut screen, "attention-answer-studio-t2-1");
    let deny = middle(&mut screen, "attention-answer-studio-t2-4");
    let shown = screen
        .world
        .shown()
        .last()
        .map(|shown| shown.terminals.clone());
    // Under the answers, at the card's edge.
    for at in [allow, deny] {
        let below = at + gpui::point(gpui::px(0.), gpui::px(31.));
        screen.hands.tap(below, Duration::from_millis(60));
        screen.hands.wait(Duration::from_millis(700));
    }
    assert!(reached(&screen).is_empty());
    let now = screen
        .world
        .shown()
        .last()
        .map(|shown| shown.terminals.clone());
    assert_eq!(now, shown);
}

#[test]
#[ignore = "UX lab"]
fn the_dock_leaves_the_keyboard_room_for_a_terminal() {
    choose(dock());
    let ask = || run("cargo test", Some("cargo test"));
    let device = Device::named("mini").unwrap_or_default();
    let screen = Screen::boot(&later(vec![(900., ask()), (2., ask())]), device);
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(5));
    assert!(screen.hands.keyboard.is_up());
    assert!(says(&mut screen, "1 waiting") && says(&mut screen, "cargo test"));
    let terminal = screen.look().unwrap_or_default().controls.into_iter();
    let mut terminal = terminal.filter(|control| control.name == "terminal-input");
    let height = terminal
        .next()
        .map(|control| f32::from(control.at.size.height));
    assert!(height.is_some_and(|height| height > 160.), "{height:?}");
    // One line has the first and the last answer, and the way to the others.
    press(&mut screen, "attention-more", 1.0);
    assert!(!screen.hands.keyboard.is_up());
    press(&mut screen, "attention-answer-mini-t1-1", 1.5);
    assert_eq!(reached(&screen), ["t1 1"]);
}

#[test]
#[ignore = "UX lab"]
fn a_question_that_changed_types_nothing() {
    let asks = vec![vec![
        run("cargo test", Some("cargo test")),
        run("cargo publish", Some("cargo publish")),
    ]];
    let mut screen = at_work(dock(), asks);
    screen.world.type_at("studio", "t2", "1");
    screen.hands.wait(Duration::from_millis(400));
    press(&mut screen, "attention-answer-studio-t2-1", 0.8);
    assert_eq!(reached(&screen), ["t2 1"], "only the other device's");
    assert!(says(&mut screen, "The question changed"));
    assert!(says(&mut screen, "cargo publish") && says(&mut screen, "PUBLISHES"));
}

/// Two hosts; `asks` begin to wait some seconds after the launch, the first
/// one in the terminal that is shown.
fn later(asks: Vec<(f64, Question)>) -> FleetSpec {
    let agent = |(at, ask): (f64, Question)| AgentSpec {
        app: "claude".into(),
        title: format!("agent of {at}"),
        plan: vec![work(at), Step::Ask(ask), work(900.)],
        ..AgentSpec::default()
    };
    let mut hosts = Vec::new();
    for (index, (at, ask)) in asks.into_iter().enumerate() {
        hosts.push(HostSpec {
            name: ["studio", "mini", "work-pro"][index].into(),
            rtt_ms: 40,
            down: Vec::new(),
            spaces: vec![SpaceSpec {
                name: "yebisu".into(),
                folder: "/home/owner/src/yebisu".into(),
                tabs: vec![vec![agent((at, ask))]],
            }],
        });
    }
    FleetSpec { hosts }
}

#[test]
#[ignore = "UX lab"]
fn a_new_question_is_soon_on_its_card() {
    for status_events in [false, true] {
        choose(Design {
            status_events,
            inbox: Inbox::Sidebar,
            ..dock()
        });
        // At other places of the second in which the list is read.
        let ask = |at: f64| (at, run("cargo test", Some("cargo test")));
        let fleet = later(vec![ask(6.1), ask(9.4), ask(12.8)]);
        let device = Device {
            hardware_keyboard: true,
            ..Device::default()
        };
        let screen = Screen::boot(&fleet, device);
        let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(3));
        let mut late = Vec::new();
        for host in ["studio", "mini", "work-pro"] {
            let answer = format!("attention-answer-{host}-t1-1");
            while names(&mut screen, &answer).is_empty() {
                assert!(screen.world.now() < 30., "{host} never asked");
                screen.hands.wait(Duration::from_millis(16));
            }
            let log = screen.world.log().into_iter();
            let mut asked = log.filter(|e| {
                e.host == host
                    && matches!(
                        e.what,
                        Happened::Phase {
                            phase: Phase::Waiting
                        }
                    )
            });
            let asked = asked
                .next()
                .unwrap_or_else(|| panic!("{host} asked nothing"));
            late.push(((screen.world.now() - asked.at) * 1000.) as u64);
        }
        println!("GAP status_events {status_events}: on its card after {late:?} ms");
        assert!(
            late.iter()
                .all(|late| *late < if status_events { 500 } else { 1600 })
        );
    }
}

fn alerting(alert: Alert, asks: Vec<(f64, Question)>) -> Screen {
    choose(Design { alert, ..dock() });
    super::take_sounds();
    let screen = Screen::boot(&later(asks), Device::default());
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    screen
}

#[test]
#[ignore = "UX lab"]
fn whoever_begins_to_wait_is_heard_once() {
    let ask = || run("cargo test", Some("cargo test"));
    // The first agent is on the screen; two others ask half a second apart.
    let asks = || vec![(6.0, ask()), (12.0, ask()), (12.5, ask())];
    let mut screen = alerting(Alert::SoundAndFlash, asks());
    screen.hands.wait(Duration::from_secs(5));
    assert!(says(&mut screen, "cargo test"), "it asked");
    assert!(super::take_sounds().is_empty(), "its owner looks at it");
    screen.hands.wait(Duration::from_secs(12));
    assert_eq!(super::take_sounds(), ["request"], "two at once are one");
    screen.hands.wait(Duration::from_secs(20));
    assert!(super::take_sounds().is_empty(), "never twice");
}

#[test]
#[ignore = "UX lab"]
fn a_sound_obeys_the_settings_for_sounds() {
    let ask = || run("cargo test", Some("cargo test"));
    let asks = || vec![(900.0, ask()), (8.0, ask())];
    for (alert, sound, volume, heard) in [
        (Alert::None, true, 50, 0),
        (Alert::Sound, true, 50, 1),
        (Alert::Sound, false, 50, 0),
        (Alert::Sound, true, 0, 0),
    ] {
        let mut screen = alerting(alert, asks());
        screen
            .app(|app, _, _| {
                app.notifications.policy.sound = sound;
                app.notifications.policy.volume = volume;
            })
            .unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(8));
        assert!(!names(&mut screen, "attention-card").is_empty());
        assert_eq!(
            super::take_sounds().len(),
            heard,
            "{alert:?} {sound} {volume}"
        );
    }
}

#[test]
#[ignore = "UX lab"]
fn a_whole_tab_opens_with_its_pane_focused() {
    let idle = |title: &str| AgentSpec {
        app: "claude".into(),
        title: title.into(),
        plan: vec![Step::Idle],
        ..AgentSpec::default()
    };
    for whole_tab in [false, true] {
        choose(Design {
            whole_tab,
            ..Design::default()
        });
        let space = |name: &str, tab: Vec<AgentSpec>| SpaceSpec {
            name: name.into(),
            folder: format!("/home/owner/src/{name}"),
            tabs: vec![tab],
        };
        let fleet = FleetSpec {
            hosts: vec![HostSpec {
                name: "studio".into(),
                rtt_ms: 40,
                down: Vec::new(),
                spaces: vec![
                    space("yebisu", vec![idle("notes")]),
                    space("infra", vec![idle("left one"), idle("right one")]),
                ],
            }],
        };
        // Over the software keyboard the focused pane has the room alone.
        let device = Device {
            hardware_keyboard: true,
            ..Device::default()
        };
        let screen = Screen::boot(&fleet, device);
        let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(4));
        press(&mut screen, "sidebar-core-agent-studio-t3", 2.0);
        let shown = screen.world.shown();
        let shown = shown.last().unwrap_or_else(|| panic!("nothing is shown"));
        println!("whole_tab {whole_tab}: {shown:?}");
        assert_eq!(shown.terminals.len(), if whole_tab { 2 } else { 1 });
        let focused = screen.app(|app, _, _| {
            crate::board::snapshot(&app.terminal.live).and_then(|s| s.focused_pane_id.clone())
        });
        let focused = focused.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(focused.as_deref(), Some("t3"));
    }
}
