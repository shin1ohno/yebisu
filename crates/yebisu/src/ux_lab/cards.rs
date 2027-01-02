//! The waiting agents' cards against simulated hosts: that an answer reaches
//! the agent it was meant for, once, or nobody. Run with the virtual clock:
//! `lab ux_lab::cards --test-threads=1`.
use super::{
    fleet::{AgentSpec, FleetSpec, Happened, HostSpec, Question, SpaceSpec, Step},
    screen::{Device, Screen},
    world::Entry,
};
use crate::shell::design::{Card, Design, Inbox, Labels, OnScreen, choose};
use std::time::Duration;

pub(super) fn question(screen: &[&str], options: &[&str], want: Option<usize>) -> Question {
    Question {
        kind: "permission".into(),
        msg: "Waiting for your answer".into(),
        screen: screen.iter().map(|line| (*line).to_owned()).collect(),
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        want,
        text: want.is_none().then(|| "y".to_owned()),
        ..Default::default()
    }
}

pub(super) fn agent(title: &str, plan: Vec<Step>) -> AgentSpec {
    AgentSpec {
        app: "claude".into(),
        title: title.into(),
        plan,
        ..Default::default()
    }
}

pub(super) fn work(secs: f64) -> Step {
    let lines = (0..9)
        .map(|n| format!("● Edited src/part_{n}.rs"))
        .collect();
    Step::Work { secs, lines }
}

const PERMISSION: [&str; 3] = [
    "Yes",
    "Yes, and don't ask again for cargo test commands in /home/owner/src/yebisu",
    "No, and tell Claude what to do differently (esc)",
];

/// Questions of every shape an agent asks, over five hosts.
fn varied() -> FleetSpec {
    let bash = |lines: &[&str]| {
        let mut screen = vec!["● Bash command"];
        screen.extend(lines);
        screen.extend(["", "  Do you want to proceed?"]);
        question(&screen, &PERMISSION, Some(1))
    };
    let asks = [
        (
            "tests before the merge",
            bash(&["  cargo test --workspace", "  in /home/owner/src/yebisu"]),
        ),
        (
            "clean the build folder",
            bash(&[
                "  rm -r target/debug target/ux-lab/old && find . -name '*.orig' -newer Cargo.lock -print -delete",
                "  Remove old build output and merge leftovers",
                "  in /home/owner/src/yebisu/crates/yebisu/tests/fixtures/layout",
            ]),
        ),
        (
            "pick a store",
            Question {
                kind: "question".into(),
                ..question(
                    &["● The history needs a store. Which one should I use?"],
                    &[
                        "SQLite, one file and no server",
                        "Postgres",
                        "Plain JSON lines",
                        "Let me explain",
                    ],
                    Some(1),
                )
            },
        ),
        (
            "config of the preview",
            question(&["● Overwrite config/preview.toml? [y/N]"], &[], None),
        ),
        (
            "release notes",
            question(
                &["● 0.9 の変更点を書きました。公開日はいつにしますか?"],
                &[],
                None,
            ),
        ),
        (
            "敷居の値を直す",
            question(
                &[
                    "● Edit file",
                    "  crates/yebisu/src/layout.rs",
                    "",
                    "  Do you want to make this edit to layout.rs?",
                ],
                &[
                    "Yes",
                    "Yes, allow all edits during this session (shift+tab)",
                    "No (esc)",
                ],
                Some(1),
            ),
        ),
        ("dependency audit", bash(&["  cargo deny check"])),
    ];
    let mut asks = asks.into_iter();
    let mut n = 0;
    let host = |name: &str| HostSpec {
        name: name.into(),
        rtt_ms: 40,
        down: Vec::new(),
        spaces: ["yebisu", "infra"]
            .map(|space| SpaceSpec {
                name: space.into(),
                folder: format!("/home/owner/src/{space}"),
                tabs: (0..5)
                    .map(|_| {
                        n += 1;
                        vec![match n % 5 {
                            0 => match asks.next() {
                                Some((title, ask)) => {
                                    let start = work(f64::from(n) / 25.);
                                    agent(title, vec![start, Step::Ask(ask), work(900.)])
                                }
                                None => agent("index the notes", vec![Step::Idle]),
                            },
                            1 => agent(
                                &format!("docs {n}"),
                                vec![Step::Done {
                                    msg: "All links work".into(),
                                }],
                            ),
                            2 if n < 20 => agent(
                                &format!("port {n}"),
                                vec![Step::Fail {
                                    msg: "Build failed: E0308".into(),
                                }],
                            ),
                            _ => agent(&format!("refactor {n}"), vec![work(900.)]),
                        }]
                    })
                    .collect(),
            })
            .into(),
    };
    FleetSpec {
        hosts: ["studio", "mini", "work-pro", "build-01", "gpu-box"]
            .map(host)
            .into(),
    }
}

/// `YEBISU_UX_JOB` as the lab's own entry takes it: pictures of `varied`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Job {
    design: serde_json::Value,
    device: Device,
    seconds: f64,
    taps: Vec<String>,
    out: String,
}

#[test]
#[ignore = "pictures of the card designs"]
fn pictures() {
    let job = std::env::var("YEBISU_UX_JOB").unwrap_or_default();
    let job: Job = serde_json::from_str(&job).unwrap_or_else(|e| panic!("job: {e}"));
    super::choose(&job.design).unwrap_or_else(|e| panic!("design: {e}"));
    let mut screen = Screen::boot(&varied(), job.device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs_f64(job.seconds));
    for shot in 0..=job.taps.len() {
        if shot > 0 {
            let tap = &job.taps[shot - 1];
            match tap.strip_prefix("wait:").map(str::parse) {
                Some(Ok(seconds)) => screen.hands.wait(Duration::from_secs_f64(seconds)),
                _ => press(&mut screen, tap, 1.0),
            }
        }
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let path = format!("{}/lab{shot}.png", job.out);
        picture.save(path).unwrap_or_else(|e| panic!("{e}"));
    }
    for control in screen.look().unwrap_or_default().controls {
        println!("{} {:?}", control.name, control.at);
    }
    for entry in screen.world.log() {
        println!("{}", serde_json::to_string(&entry).unwrap_or_default());
    }
}

/// Taps the first control whose name begins with `name`, then waits.
pub(super) fn press(screen: &mut Screen, name: &str, after: f64) {
    let controls = screen.look().unwrap_or_else(|e| panic!("{e}")).controls;
    let found = controls.iter().find(|c| c.name.starts_with(name));
    let Some(control) = found else {
        let names: Vec<_> = controls.iter().map(|c| &c.name).collect();
        panic!("{name} is not on the screen: {names:?}");
    };
    screen
        .hands
        .tap(control.at.center(), Duration::from_millis(80));
    screen.hands.wait(Duration::from_secs_f64(after));
}

/// One host whose first agents ask `asks` after a second and then work.
pub(super) fn asking(asks: Vec<Vec<Question>>) -> FleetSpec {
    let mut tabs = vec![vec![agent("notes", vec![Step::Idle])]];
    tabs.extend(asks.into_iter().enumerate().map(|(index, asks)| {
        let mut plan = vec![work(1.0 + 0.2 * index as f64)];
        for ask in asks {
            plan.extend([Step::Ask(ask), work(0.3)]);
        }
        plan.push(work(900.));
        let mut agent = agent(&format!("task {index}"), plan);
        let line = |step: &Step| matches!(step, Step::Ask(ask) if ask.options.is_empty());
        if agent.plan.iter().any(line) {
            agent.app = "cli".into();
        }
        vec![agent]
    }));
    FleetSpec {
        hosts: vec![HostSpec {
            name: "studio".into(),
            rtt_ms: 40,
            down: Vec::new(),
            spaces: vec![SpaceSpec {
                name: "yebisu".into(),
                folder: "/home/owner/src/yebisu".into(),
                tabs,
            }],
        }],
    }
}

fn run(command: &str) -> Question {
    let screen = ["● Bash command", command, "", "  Do you want to proceed?"];
    question(&screen, &PERMISSION, Some(1))
}

fn cards() -> Design {
    Design {
        inbox: Inbox::Sidebar,
        answer_on_card: true,
        labels: Labels::Clause,
        question_lines: 0,
        ..Design::default()
    }
}

/// Boots `fleet` with `design`, 3 s in: everyone asked and was read.
pub(super) fn at_work(design: Design, asks: Vec<Vec<Question>>) -> Screen {
    choose(design);
    let device = Device {
        hardware_keyboard: true,
        ..Device::default()
    };
    let screen = Screen::boot(&asking(asks), device);
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    screen
}

/// What reached the agents: `address answer` and `address stray`.
pub(super) fn reached(screen: &Screen) -> Vec<String> {
    let of = |entry: Entry| match entry.what {
        Happened::Answered { answer, .. } => Some(format!("{} {answer}", entry.agent)),
        Happened::Stray { .. } | Happened::Prompted { .. } => {
            Some(format!("{} stray", entry.agent))
        }
        _ => None,
    };
    screen.world.log().into_iter().filter_map(of).collect()
}

pub(super) fn names(screen: &mut Screen, prefix: &str) -> Vec<String> {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let names = look.controls.into_iter().map(|control| control.name);
    names.filter(|name| name.starts_with(prefix)).collect()
}

pub(super) fn says(screen: &mut Screen, words: &str) -> bool {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    look.texts.iter().any(|text| text.text.contains(words))
}

#[test]
#[ignore = "UX lab"]
fn an_answer_reaches_its_agent_once_and_its_card_goes() {
    let mut screen = at_work(
        cards(),
        vec![vec![run("  cargo test")], vec![run("  cargo doc")]],
    );
    assert_eq!(names(&mut screen, "attention-card").len(), 2);
    let look = screen.look().unwrap_or_default();
    let yes = |control: &&super::screen::Control| control.name == "attention-answer-studio-t2-1";
    let at = look
        .controls
        .iter()
        .find(yes)
        .map(|control| control.at.center());
    let at = at.unwrap_or_else(|| panic!("no answer"));
    // Three taps at the same place, as fast as a finger can: the next card
    // slides under them.
    for _ in 0..3 {
        screen.hands.tap(at, Duration::from_millis(60));
        screen.hands.wait(Duration::from_millis(90));
    }
    screen.hands.wait(Duration::from_secs(3));
    assert_eq!(reached(&screen), ["t2 1"]);
    assert_eq!(
        names(&mut screen, "attention-card"),
        ["attention-card-studio-t3"]
    );
}

#[test]
#[ignore = "UX lab"]
fn a_question_that_changed_after_it_was_read_gets_nothing() {
    let asks = vec![vec![run("  cargo test"), run("  cargo publish")]];
    let mut screen = at_work(cards(), asks);
    // Answered on another device; this one learns of it a moment later.
    screen.world.type_at("studio", "t2", "1");
    screen.hands.wait(Duration::from_millis(400));
    press(&mut screen, "attention-answer-studio-t2-1", 0.8);
    assert_eq!(reached(&screen), ["t2 1"], "only the other device's");
    assert!(says(&mut screen, "The question changed"));
    assert!(says(&mut screen, "cargo publish"));
    press(&mut screen, "attention-answer-studio-t2-1", 1.0);
    assert_eq!(reached(&screen), ["t2 1", "t2 1"]);
}

#[test]
#[ignore = "UX lab"]
fn the_next_question_of_the_same_agent_gets_its_own_card() {
    let asks = vec![vec![
        run("  cargo test"),
        run("  cargo test"),
        run("  cargo doc"),
    ]];
    let mut screen = at_work(cards(), asks);
    for _ in 0..3 {
        press(&mut screen, "attention-answer-studio-t2-1", 4.0);
    }
    assert_eq!(reached(&screen), ["t2 1", "t2 1", "t2 1"]);
    assert!(names(&mut screen, "attention-card").is_empty());
}

#[test]
#[ignore = "UX lab"]
fn a_line_prompt_gets_its_letter_and_one_return() {
    let ask = question(&["● Overwrite preview.toml? [y/N]"], &[], None);
    let mut screen = at_work(cards(), vec![vec![ask]]);
    press(&mut screen, "attention-answer-studio-t2-y", 2.0);
    assert_eq!(reached(&screen), ["t2 y"]);
    assert!(names(&mut screen, "attention-card").is_empty());
}

#[test]
#[ignore = "UX lab"]
fn a_lost_host_takes_no_answer_and_says_so() {
    let mut screen = at_work(cards(), vec![vec![run("  cargo test")]]);
    screen.world.set_down("studio", true);
    press(&mut screen, "attention-answer-studio-t2-1", 0.2);
    screen.world.set_down("studio", false);
    screen.hands.wait(Duration::from_secs(12));
    // Nothing went out late, and the agent waits on its card again.
    assert!(reached(&screen).is_empty(), "{:?}", reached(&screen));
    assert_eq!(names(&mut screen, "attention-card").len(), 1);
}

#[test]
#[ignore = "UX lab"]
fn an_undone_answer_is_never_typed() {
    let design = Design {
        undo_ms: 1500,
        ..cards()
    };
    let mut screen = at_work(design, vec![vec![run("  cargo test")]]);
    press(&mut screen, "attention-answer-studio-t2-1", 0.5);
    assert!(reached(&screen).is_empty(), "it waits");
    press(&mut screen, "attention-undo-studio-t2", 3.0);
    assert!(reached(&screen).is_empty(), "taken back");
    press(&mut screen, "attention-answer-studio-t2-1", 1.2);
    assert!(reached(&screen).is_empty());
    screen.hands.wait(Duration::from_secs(1));
    assert_eq!(reached(&screen), ["t2 1"]);
}

#[test]
#[ignore = "UX lab"]
fn a_covered_terminal_takes_no_keys_and_gets_them_back() {
    let design = Design {
        inbox: Inbox::Main,
        ..cards()
    };
    let mut screen = at_work(
        design,
        vec![vec![run("  cargo test")], vec![run("  cargo doc")]],
    );
    let key = |screen: &mut Screen, key: &'static str| {
        screen.hands.chord(key);
        screen.hands.wait(Duration::from_millis(300));
    };
    assert_eq!(names(&mut screen, "attention-inbox").len(), 0, "no control");
    assert_eq!(names(&mut screen, "attention-card").len(), 2);
    key(&mut screen, "x");
    key(&mut screen, "enter");
    assert!(reached(&screen).is_empty());
    // The card opens its agent; typing goes there, and the other agent's
    // question does not come between.
    press(&mut screen, "attention-card-studio-t3", 1.0);
    assert!(names(&mut screen, "attention-card").is_empty());
    key(&mut screen, "1");
    assert_eq!(reached(&screen), ["t3 1"]);
    screen.hands.wait(Duration::from_secs(4));
    assert_eq!(
        names(&mut screen, "attention-card"),
        ["attention-card-studio-t2"]
    );
    press(&mut screen, "attention-close", 0.5);
    assert!(names(&mut screen, "attention-card").is_empty());
    press(&mut screen, "waiting-count", 0.5);
    assert_eq!(names(&mut screen, "attention-card").len(), 1);
}

#[test]
#[ignore = "UX lab"]
fn a_question_cut_by_its_card_is_shown_before_it_is_answered() {
    let long = "  rm -r target/debug && find . -name '*.orig' -newer Cargo.lock -print -delete";
    for card in [Card::OneLine, Card::TwoLines] {
        let design = Design {
            card,
            on_screen: OnScreen::Slim,
            ..cards()
        };
        let mut screen = at_work(design, vec![vec![run(long)]]);
        assert!(names(&mut screen, "attention-answer").is_empty());
        press(&mut screen, "attention-more-studio-t2", 1.0);
        assert!(says(&mut screen, "-delete"), "{card:?}");
        press(&mut screen, "attention-answer-studio-t2-1", 1.5);
        assert_eq!(reached(&screen), ["t2 1"]);
    }
}

/// The middle of the control called `name`.
pub(super) fn middle(screen: &mut Screen, name: &str) -> gpui::Point<gpui::Pixels> {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let control = look
        .controls
        .into_iter()
        .find(|control| control.name == name);
    let control = control.unwrap_or_else(|| panic!("{name} is not on the screen"));
    control.at.center()
}

#[test]
#[ignore = "UX lab"]
fn nothing_moves_under_a_finger_that_is_down() {
    // The status list comes once a second: some of these fall into it.
    for early in [100, 350, 600, 850] {
        let asks = vec![vec![run("  cargo test")], vec![run("  cargo doc")]];
        let mut screen = at_work(cards(), asks);
        let at = middle(&mut screen, "attention-answer-studio-t3-1");
        screen.world.type_at("studio", "t2", "1");
        screen.hands.wait(Duration::from_millis(early));
        if names(&mut screen, "attention-card").len() < 2 {
            continue; // It moved before the finger came down.
        }
        screen.hands.tap(at, Duration::from_millis(420));
        screen.hands.wait(Duration::from_secs(3));
        assert_eq!(reached(&screen), ["t2 1", "t3 1"], "{early} ms");
        assert!(names(&mut screen, "attention-card").is_empty());
    }
}

#[test]
#[ignore = "UX lab"]
fn the_agent_on_the_screen_is_answered_from_its_card_too() {
    let mut screen = at_work(cards(), vec![vec![run("  cargo test")]]);
    press(&mut screen, "attention-card-studio-t2", 1.0);
    assert!(says(&mut screen, "1. Yes"), "its terminal");
    press(&mut screen, "attention-answer-studio-t2-1", 1.5);
    assert_eq!(reached(&screen), ["t2 1"]);
    assert!(!says(&mut screen, "1. Yes"), "the terminal went on");
}

#[test]
#[ignore = "UX lab"]
fn a_dock_keeps_the_answers_in_one_place() {
    let design = Design {
        inbox: Inbox::Dock,
        ..cards()
    };
    let asks = ["  cargo test", "  cargo doc", "  cargo fmt"];
    let mut screen = at_work(design, asks.map(|ask| vec![run(ask)]).into());
    let place = middle(&mut screen, "attention-answer-studio-t2-1");
    for agent in ["t2", "t3", "t4"] {
        let name = format!("attention-answer-studio-{agent}-1");
        assert_eq!(middle(&mut screen, &name), place);
        press(&mut screen, &name, 1.0);
    }
    assert_eq!(reached(&screen), ["t2 1", "t3 1", "t4 1"]);
    assert!(names(&mut screen, "attention-").is_empty());
}
