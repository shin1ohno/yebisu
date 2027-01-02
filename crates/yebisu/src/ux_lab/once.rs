//! One card for agents that ask the very same thing: whom its tap answers,
//! whom it never does, and what it says of both. The design is the proposed
//! one with `same_once`.
use super::{
    cards::{agent, middle, names, press, reached, says, work},
    facts::run,
    fleet::{FleetSpec, HostSpec, Question, SpaceSpec, Step},
    screen::Screen,
    whole::boot,
};
use crate::shell::design::{Card, Design, Inbox, Labels, QuestionForm};
use std::time::Duration;

const TEST: &str = "cargo nextest run";

fn once() -> Design {
    Design {
        same_once: true,
        ..super::docked::shipped()
    }
}

/// One agent for each of `asks`, in a folder of its own; `t1` waits for a
/// prompt. Each begins to ask at its second.
fn trees(asks: Vec<(f64, Vec<Question>)>) -> FleetSpec {
    let tab = |title: &str, plan| {
        let mut agent = agent(title, plan);
        agent.size = Some((100, 40));
        vec![agent]
    };
    let space = |name: &str, tabs| SpaceSpec {
        name: name.into(),
        folder: format!("/home/owner/src/{name}"),
        tabs,
    };
    let mut spaces = vec![space("notes", vec![tab("notes", vec![Step::Idle])])];
    let asks = asks.into_iter().enumerate();
    spaces.extend(asks.map(|(index, (at, asks))| {
        let mut plan = vec![work(at)];
        for ask in asks {
            plan.extend([Step::Ask(ask), work(0.3)]);
        }
        plan.push(work(900.));
        let name = ["shop", "shop-fix", "shop-login", "infra"][index % 4];
        space(name, vec![tab(&format!("task {index}"), plan)])
    }));
    FleetSpec {
        hosts: vec![HostSpec {
            name: "studio".into(),
            rtt_ms: 40,
            down: Vec::new(),
            spaces,
        }],
    }
}

fn same(count: usize) -> FleetSpec {
    let ask = || run(TEST, Some(TEST));
    trees(vec![(1.0, vec![ask()]); count])
}

fn shot(screen: &mut Screen, name: &str) {
    if let Ok(folder) = std::env::var("YEBISU_UX_OUT") {
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let saved = picture.save(format!("{folder}/{name}.png"));
        saved.unwrap_or_else(|e| panic!("{e}"));
    }
}

fn members(screen: &mut Screen) -> Vec<String> {
    names(screen, "attention-member-")
}

const YES: &str = "attention-answer-studio-t2-1";
const NO: &str = "attention-answer-studio-t2-4";

#[test]
#[ignore = "UX lab"]
fn several_ask_once_and_one_tap_answers_each_of_them() {
    for device in ["pro13", "pro11", "mini", "mini-portrait"] {
        let mut screen = boot(once(), &same(3), device);
        shot(&mut screen, &format!("once-{device}"));
        for words in [
            "3 agents ask this",
            TEST,
            "under /home/owner/src",
            "3 waiting",
        ] {
            assert!(says(&mut screen, words), "{device}: {words}");
        }
        for words in ["task 0", "shop-fix", "shop-login", "for all 3"] {
            assert!(says(&mut screen, words), "{device}: {words}");
        }
        assert_eq!(names(&mut screen, "attention-card").len(), 1);
        assert_eq!(members(&mut screen).len(), 3);
        // Yes and no, and nothing that lasts.
        assert_eq!(names(&mut screen, "attention-answer"), [YES, NO]);
        press(&mut screen, YES, 2.5);
        let mut all = reached(&screen);
        all.sort();
        assert_eq!(all, ["t2 1", "t3 1", "t4 1"], "{device}");
        assert!(names(&mut screen, "attention-").is_empty(), "{device}");
    }
}

#[test]
#[ignore = "UX lab"]
fn every_place_and_form_of_the_cards_shares() {
    for inbox in [Inbox::Sidebar, Inbox::Main, Inbox::Dock] {
        for form in [QuestionForm::Whole, QuestionForm::Facts] {
            for labels in [Labels::Whole, Labels::Verb] {
                let design = Design {
                    inbox,
                    question_form: form,
                    labels,
                    ..once()
                };
                let what = format!("{inbox:?} {form:?} {labels:?}");
                let mut screen = boot(design, &same(2), "pro11");
                shot(&mut screen, &format!("form-{}", what.replace(' ', "-")));
                assert!(says(&mut screen, "2 agents ask this"), "{what}");
                assert!(says(&mut screen, "shop-fix"), "{what}");
                press(&mut screen, NO, 2.0);
                let mut all = reached(&screen);
                all.sort();
                assert_eq!(all, ["t2 4", "t3 4"], "{what}");
            }
        }
    }
    // A card of one line has no room for a list.
    let design = Design {
        inbox: Inbox::Sidebar,
        card: Card::OneLine,
        ..once()
    };
    let mut screen = boot(design, &same(2), "pro11");
    assert_eq!(names(&mut screen, "attention-card").len(), 2);
}

#[test]
#[ignore = "UX lab"]
fn without_the_switch_each_asks_for_itself() {
    let mut screen = boot(super::docked::shipped(), &same(3), "pro13");
    assert!(!says(&mut screen, "agents ask this"));
    press(&mut screen, YES, 2.0);
    assert_eq!(reached(&screen), ["t2 1"]);
}

#[test]
#[ignore = "UX lab"]
fn a_row_that_is_tapped_is_left_out_and_asks_alone() {
    let mut screen = boot(once(), &same(3), "pro13");
    press(&mut screen, "attention-member-studio-t3", 0.3);
    assert!(says(&mut screen, "for 2 of 3") && says(&mut screen, "asked alone"));
    // The card has just changed: this tap was aimed at the one before.
    press(&mut screen, YES, 0.8);
    assert!(reached(&screen).is_empty(), "{:?}", reached(&screen));
    shot(&mut screen, "left-out");
    press(&mut screen, YES, 2.0);
    let mut all = reached(&screen);
    all.sort();
    assert_eq!(all, ["t2 1", "t4 1"]);
    // Now it is a question like any other, with its lasting answer.
    assert!(!says(&mut screen, "agents ask this"));
    assert_eq!(names(&mut screen, "attention-answer").len(), 4);
    press(&mut screen, "attention-answer-studio-t3-4", 2.0);
    assert_eq!(reached(&screen).len(), 3);
    assert_eq!(reached(&screen)[2], "t3 4");
}

#[test]
#[ignore = "UX lab"]
fn a_row_tapped_twice_is_in_again_and_the_last_one_out_ends_the_card() {
    let mut screen = boot(once(), &same(2), "pro13");
    press(&mut screen, "attention-member-studio-t3", 0.3);
    press(&mut screen, "attention-member-studio-t3", 1.0);
    assert!(says(&mut screen, "for all 2"));
    press(&mut screen, "attention-member-studio-t3", 0.3);
    press(&mut screen, "attention-member-studio-t2", 1.0);
    assert!(!says(&mut screen, "agents ask this"));
    assert_eq!(names(&mut screen, "attention-answer").len(), 4);
    assert!(reached(&screen).is_empty());
}

#[test]
#[ignore = "UX lab"]
fn one_by_one_gives_each_its_own_card_with_every_answer() {
    let mut screen = boot(once(), &same(3), "pro13");
    press(&mut screen, "attention-apart-studio-t2", 1.0);
    assert!(!says(&mut screen, "agents ask this") && members(&mut screen).is_empty());
    for (agent, key) in [("t2", 1), ("t3", 2), ("t4", 4)] {
        press(
            &mut screen,
            &format!("attention-answer-studio-{agent}-{key}"),
            1.8,
        );
    }
    assert_eq!(reached(&screen), ["t2 1", "t3 2", "t4 4"]);
}

/// The guard: whoever joined the card after the eyes were on it is not
/// answered by a tap that was on its way.
#[test]
#[ignore = "UX lab"]
fn a_tap_never_answers_who_joined_a_moment_ago() {
    let ask = || run(TEST, Some(TEST));
    let late = trees(vec![
        (1.0, vec![ask()]),
        (1.0, vec![ask()]),
        (6.0, vec![ask()]),
    ]);
    for after in [0.0, 0.15, 0.3, 0.45] {
        let mut screen = boot(once(), &late, "pro13");
        assert!(says(&mut screen, "2 agents ask this"));
        let yes = middle(&mut screen, YES);
        while members(&mut screen).len() < 3 {
            screen.hands.wait(Duration::from_millis(16));
            assert!(screen.world.now() < 20.0, "it never joined");
        }
        screen.hands.wait(Duration::from_secs_f64(after));
        screen.hands.tap(yes, Duration::from_millis(80));
        screen.hands.wait(Duration::from_secs(2));
        let all = reached(&screen);
        assert!(all.is_empty(), "{after}: {all:?}");
        press(&mut screen, YES, 2.0);
        assert_eq!(reached(&screen).len(), 3, "{after}");
    }
}

/// The finger is down when the third one begins to ask: what it aimed at is
/// what it answers, and the third comes after it.
#[test]
#[ignore = "UX lab"]
fn who_joins_under_a_finger_is_not_answered() {
    let ask = || run(TEST, Some(TEST));
    let late = trees(vec![
        (1.0, vec![ask()]),
        (1.0, vec![ask()]),
        (6.0, vec![ask()]),
    ]);
    let mut joined = boot(once(), &late, "pro13");
    while members(&mut joined).len() < 3 {
        joined.hands.wait(Duration::from_millis(16));
    }
    let came = joined.world.now();
    drop(joined);
    let mut met = 0;
    for early in [0.35, 0.25, 0.15, 0.05] {
        let mut screen = boot(once(), &late, "pro13");
        let yes = middle(&mut screen, YES);
        let left = came - early - screen.world.now();
        screen.hands.wait(Duration::from_secs_f64(left.max(0.0)));
        if members(&mut screen).len() != 2 {
            continue;
        }
        met += 1;
        screen.hands.tap(yes, Duration::from_millis(420));
        screen.hands.wait(Duration::from_secs(3));
        let all = reached(&screen);
        assert!(
            !all.iter().any(|to| to.starts_with("t4")),
            "{early}: {all:?}"
        );
        assert_eq!(all.len(), 2, "{early}: {all:?}");
    }
    assert!(met > 1, "no finger was down in time");
}

/// One of them was answered on another device and asks something else: it gets
/// nothing, the others do, and the card says both.
#[test]
#[ignore = "UX lab"]
fn who_asks_something_else_by_now_gets_nothing_and_the_card_says_so() {
    let ask = || run(TEST, Some(TEST));
    let next = run("cargo doc --open", Some("cargo doc"));
    let fleet = trees(vec![
        (1.0, vec![ask()]),
        (1.0, vec![ask(), next]),
        (1.0, vec![ask()]),
    ]);
    // The host tells once a second who waits: t3 is listed all the time.
    let design = Design {
        status_events: false,
        ..once()
    };
    let mut screen = boot(design, &fleet, "pro13");
    assert!(says(&mut screen, "3 agents ask this"));
    // The app learns of the other device's answer a moment later.
    screen.world.type_at("studio", "t3", "1");
    assert_eq!(members(&mut screen).len(), 3);
    press(&mut screen, YES, 1.5);
    shot(&mut screen, "refused");
    let mut all = reached(&screen);
    all.sort();
    assert_eq!(
        all,
        ["t2 1", "t3 1", "t4 1"],
        "t3 only from the other device"
    );
    let told = "2 others were answered, this one was not";
    assert!(says(&mut screen, told));
    // It is read again until its next question is there.
    screen.hands.wait(Duration::from_secs(3));
    assert!(says(&mut screen, "cargo doc --open"));
    press(&mut screen, "attention-answer-studio-t3-4", 2.0);
    assert_eq!(reached(&screen).len(), 4);
}

/// The lab's twins, and every command that cannot be taken back: the folder
/// decides, and each is read for itself as before.
#[test]
#[ignore = "UX lab"]
fn what_is_marked_for_its_risk_is_never_shared() {
    for command in [
        "rm -rf dist",
        "git clean -fdx",
        "git push --force origin main",
    ] {
        let asks = vec![(1.0, vec![run(command, Some(command))]); 2];
        let mut screen = boot(once(), &trees(asks), "pro13");
        assert!(!says(&mut screen, "agents ask this"), "{command}");
        assert!(says(&mut screen, "2 waiting"), "{command}");
        press(&mut screen, YES, 2.0);
        assert_eq!(reached(&screen), ["t2 1"], "{command}");
    }
}

/// While the answers wait for an Undo it takes all of them back, and "Later"
/// puts all of them behind the others.
#[test]
#[ignore = "UX lab"]
fn undo_and_later_are_for_everybody_on_the_card() {
    let design = Design {
        undo_ms: 1500,
        ..once()
    };
    let mut screen = boot(design, &same(2), "pro13");
    press(&mut screen, YES, 0.5);
    press(&mut screen, "attention-undo", 2.5);
    assert!(reached(&screen).is_empty());
    press(&mut screen, YES, 3.5);
    assert_eq!(reached(&screen).len(), 2);

    let other = run("cargo doc", Some("cargo doc"));
    let ask = || run(TEST, Some(TEST));
    let asks = vec![(1.0, vec![ask()]), (1.0, vec![ask()]), (2.0, vec![other])];
    let mut screen = boot(once(), &trees(asks), "pro13");
    assert!(says(&mut screen, "2 agents ask this"));
    press(&mut screen, "attention-later", 1.0);
    assert!(says(&mut screen, "cargo doc") && !says(&mut screen, "agents ask this"));
    press(&mut screen, "attention-answer-studio-t4-1", 1.5);
    assert!(says(&mut screen, "2 agents ask this"));
}

/// More than the dock has room for: the answers come when all rows were seen.
#[test]
#[ignore = "UX lab"]
fn a_long_list_is_read_to_its_end_before_it_is_answered() {
    let mut screen = boot(once(), &same(16), "mini");
    shot(&mut screen, "many");
    assert!(says(&mut screen, "16 agents ask this"));
    assert!(names(&mut screen, "attention-answer").is_empty());
    press(&mut screen, "attention-more", 0.7);
    let mut pages = 0;
    while names(&mut screen, "attention-answer").is_empty() {
        press(&mut screen, "attention-turn", 0.5);
        pages += 1;
        assert!(pages < 20, "the answers never came");
    }
    assert!(pages > 0 && says(&mut screen, "task 15"));
    screen.hands.wait(Duration::from_millis(700));
    press(&mut screen, YES, 4.0);
    assert_eq!(reached(&screen).len(), 16);
}

/// Over the software keyboard the dock has one line or its usual height, and
/// no room for a list: everybody asks alone there, with answers at hand.
#[test]
#[ignore = "UX lab"]
fn over_the_software_keyboard_nobody_shares() {
    use super::screen::Device;
    for device in ["pro13", "mini"] {
        crate::shell::design::choose(once());
        let device = Device::named(device).unwrap_or_else(|| panic!("no {device}"));
        let screen = Screen::boot(&same(3), device);
        let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(4));
        assert!(screen.hands.keyboard.is_up());
        assert!(!says(&mut screen, "agents ask this") && members(&mut screen).is_empty());
        press(&mut screen, YES, 1.5);
        assert_eq!(reached(&screen), ["t2 1"]);
    }
}

/// An agent in a terminal and a folder of its own, for what `trees` is too
/// even for.
struct One {
    host: &'static str,
    folder: &'static str,
    columns: u16,
    asks: Vec<Question>,
}

impl One {
    fn asks(asks: Vec<Question>) -> Self {
        Self {
            host: "studio",
            folder: "/home/owner/src/shop",
            columns: 100,
            asks,
        }
    }
}

/// The agents of `all`, from `t2` on for the first host, each of which asks
/// its next question `gap` seconds after an answer.
fn fleet(all: Vec<One>, gap: f64) -> FleetSpec {
    let mut hosts: Vec<HostSpec> = Vec::new();
    let space = |name: String, folder: &str, who| SpaceSpec {
        name,
        folder: folder.into(),
        tabs: vec![vec![who]],
    };
    for (index, one) in all.into_iter().enumerate() {
        let mut plan = vec![work(1.0)];
        for ask in one.asks {
            plan.extend([Step::Ask(ask), work(gap)]);
        }
        plan.push(work(900.));
        let mut who = agent(&format!("task {index}"), plan);
        who.size = Some((one.columns, 40));
        let of = space(format!("space{index}"), one.folder, who);
        if let Some(host) = hosts.iter_mut().find(|host| host.name == one.host) {
            host.spaces.push(of);
            continue;
        }
        let mut notes = agent("notes", vec![Step::Idle]);
        notes.size = Some((100, 40));
        let notes = space("notes".into(), "/home/owner/src/notes", notes);
        hosts.push(HostSpec {
            name: one.host.into(),
            rtt_ms: 40,
            down: Vec::new(),
            spaces: vec![notes, of],
        });
    }
    FleetSpec { hosts }
}

/// The question of `command` with the row in which Claude Code says where.
fn runs_in(command: &str, folder: &str) -> Question {
    let mut ask = run(command, Some(command));
    let end = ask.screen.len() - 1;
    let says = [format!("Runs in {folder}"), String::new()];
    ask.screen.splice(end..end, says);
    ask
}

/// A terminal is as wide as its pane, and the rows of one are not broken as
/// those of another: a space more is another command in both.
#[test]
#[ignore = "UX lab"]
fn another_command_is_not_shared_between_two_widths_and_the_same_is() {
    let boots = |one: &str, two: &str, columns| {
        let of = |command: &str, columns| One {
            columns,
            ..One::asks(vec![run(command, None)])
        };
        let all = vec![of(one, 100), of(two, columns)];
        boot(once(), &fleet(all, 0.3), "pro13")
    };
    for (one, two) in [
        ("git add .env", "git add . env"),
        ("cp site/* /srv/www", "cp site/ * /srv/www"),
        ("npm test -- -u", "npm test ---u"),
    ] {
        let mut screen = boots(one, two, 120);
        assert!(!says(&mut screen, "agents ask this"), "{one} | {two}");
        assert!(says(&mut screen, "2 waiting"), "{one} | {two}");
        press(&mut screen, YES, 2.0);
        assert_eq!(reached(&screen), ["t2 1"], "{one} | {two}");
    }
    for columns in [80, 100, 120, 200] {
        let mut screen = boots("git add .env", "git add .env", columns);
        assert!(says(&mut screen, "2 agents ask this"), "{columns}");
    }
}

/// The second of two is answered on another device and asks the same for
/// another folder: a tap that was aimed at the old one answers nobody.
#[test]
#[ignore = "UX lab"]
fn a_tap_never_answers_for_a_folder_that_came_a_moment_ago() {
    for (status_events, gap) in [(true, 0.0), (true, 0.3), (false, 0.0), (false, 0.3)] {
        let what = format!("events {status_events}, gap {gap}");
        let design = Design {
            status_events,
            ..once()
        };
        let seed = |folder: &str| runs_in("make seed", folder);
        let all = vec![
            One::asks(vec![seed("/srv/staging")]),
            One::asks(vec![seed("/srv/testing"), seed("/srv/production")]),
        ];
        let mut screen = boot(design, &fleet(all, gap), "pro13");
        assert!(says(&mut screen, "2 agents ask this"), "{what}");
        assert!(says(&mut screen, "testing"), "{what}");
        let yes = middle(&mut screen, YES);
        screen.world.type_at("studio", "t3", "1");
        let start = screen.world.now();
        while !says(&mut screen, "production") {
            screen.hands.wait(Duration::from_millis(16));
            assert!(screen.world.now() < start + 15.0, "{what}: never drawn");
        }
        screen.hands.tap(yes, Duration::from_millis(60));
        screen.hands.wait(Duration::from_secs_f64(2.5));
        assert_eq!(reached(&screen), ["t3 1"], "{what}: the other device's");
        press(&mut screen, YES, 2.0);
        assert_eq!(reached(&screen).len(), 3, "{what}");
    }
}

/// The short name of a host is its first label, and two can have the same.
#[test]
#[ignore = "UX lab"]
fn two_hosts_of_one_name_are_told_apart() {
    let of = |host| One {
        host,
        folder: "/srv/app",
        ..One::asks(vec![run("make seed", None)])
    };
    let hosts = ["owner@db.staging.lan", "owner@db.production.lan"];
    for device in ["pro13", "mini-portrait"] {
        let all = hosts.map(of).into();
        let mut screen = boot(once(), &fleet(all, 0.3), device);
        shot(&mut screen, &format!("hosts-{device}"));
        assert!(says(&mut screen, "2 agents ask this"), "{device}");
        assert!(says(&mut screen, "in /srv/app"), "{device}");
        for host in hosts {
            assert!(says(&mut screen, host), "{device}: {host}");
        }
    }
}

/// Claude Code cuts a long path in its middle: what it leaves out may be what
/// tells two folders apart.
#[test]
#[ignore = "UX lab"]
fn a_folder_that_was_cut_is_asked_about_alone() {
    let of = |folder| One {
        folder,
        ..One::asks(vec![runs_in("make seed", "/home/owner/…/services/shop")])
    };
    let all = vec![
        of("/home/owner/work/staging/eu/services/shop"),
        of("/home/owner/work/production/eu/services/shop"),
    ];
    let mut screen = boot(once(), &fleet(all, 0.3), "pro13");
    assert!(!says(&mut screen, "agents ask this"));
    assert!(says(&mut screen, "2 waiting"));
    press(&mut screen, YES, 2.0);
    assert_eq!(reached(&screen), ["t2 1"]);
}

/// Whoever has its answer and asks again is answered at once, also while the
/// answer to another of the same tap is still on a slow link.
#[test]
#[ignore = "UX lab"]
fn who_asks_again_does_not_wait_for_the_others_of_the_last_tap() {
    let ask = || run(TEST, Some(TEST));
    let next = run("cargo doc --open", Some("cargo doc"));
    let all = vec![
        One::asks(vec![ask(), next]),
        One {
            host: "mini",
            ..One::asks(vec![ask()])
        },
    ];
    let mut slow = fleet(all, 0.3);
    for host in &mut slow.hosts {
        if host.name == "mini" {
            host.rtt_ms = 2000;
        }
    }
    let mut screen = boot(once(), &slow, "pro13");
    while !says(&mut screen, "2 agents ask this") {
        screen.hands.wait(Duration::from_millis(500));
        assert!(screen.world.now() < 60.0, "they never shared");
    }
    screen.hands.wait(Duration::from_secs(2));
    press(&mut screen, YES, 0.0);
    while !says(&mut screen, "cargo doc --open") || names(&mut screen, YES).is_empty() {
        screen.hands.wait(Duration::from_millis(100));
        assert!(screen.world.now() < 90.0, "it never asked again");
    }
    screen.hands.wait(Duration::from_millis(900));
    assert_eq!(reached(&screen), ["t2 1"], "the other is still on its way");
    press(&mut screen, YES, 1.0);
    assert_eq!(reached(&screen), ["t2 1", "t2 1"], "the first tap counts");
    screen.hands.wait(Duration::from_secs(15));
    assert_eq!(reached(&screen).len(), 3);
}

/// Where the whole question is shown, its row with the folder is that of one
/// agent alone.
#[test]
#[ignore = "UX lab"]
fn no_form_of_the_card_gives_one_folder_for_all() {
    for form in [QuestionForm::Whole, QuestionForm::Facts] {
        let design = Design {
            question_form: form,
            ..once()
        };
        let all = ["/srv/staging", "/srv/testing"];
        let all = all.map(|folder| One::asks(vec![runs_in("make seed", folder)]));
        let mut screen = boot(design, &fleet(all.into(), 0.3), "pro13");
        shot(&mut screen, &format!("folder-{form:?}"));
        assert!(says(&mut screen, "2 agents ask this"), "{form:?}");
        assert!(says(&mut screen, "under /srv"), "{form:?}");
        assert!(!says(&mut screen, "Runs in"), "{form:?}");
    }
}
