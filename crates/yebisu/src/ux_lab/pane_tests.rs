//! The parts around the shown terminal, in the complete app: the answer pad,
//! the title, going on to the next agent and back, and their keys. What
//! reached which agent is read from the simulated hosts' own log.
use super::{
    fleet::{AgentSpec, FleetSpec, Happened, HostSpec, Phase, Question, SpaceSpec, Step},
    screen::{Device, Look, Screen},
};
use std::time::Duration;

fn work(secs: f64) -> Step {
    let lines = (1..=30).map(|i| format!("● Edited src/part_{i}.rs (+{i} -2)"));
    Step::Work {
        secs,
        lines: lines.collect(),
    }
}

fn ask(command: &str, options: &[&str]) -> Step {
    Step::Ask(Question {
        kind: "permission".into(),
        msg: format!("Run {command}?"),
        screen: vec![
            format!("● Bash({command})"),
            "  ⎿ Waiting…".into(),
            String::new(),
            " Bash command".into(),
            format!("   {command}"),
            " Do you want to proceed?".into(),
        ],
        options: options.iter().map(ToString::to_string).collect(),
        want: Some(1),
        ..Default::default()
    })
}

fn ask_text(question: &str) -> Step {
    Step::Ask(Question {
        kind: "question".into(),
        msg: question.into(),
        screen: vec![format!("● {question}")],
        text: Some("続けて".into()),
        ..Default::default()
    })
}

const YES_NO: [&str; 3] = [
    "Yes",
    "Yes, and don't ask again for cargo commands in /home/owner/src/api",
    "No, and tell Claude what to do differently (esc)",
];

fn agent(title: &str, plan: Vec<Step>) -> Vec<AgentSpec> {
    vec![AgentSpec {
        app: "claude".into(),
        title: title.into(),
        plan,
        ..Default::default()
    }]
}

fn host(name: &str, tabs: Vec<Vec<AgentSpec>>) -> HostSpec {
    HostSpec {
        name: name.into(),
        rtt_ms: 40,
        spaces: vec![SpaceSpec {
            name: "api".into(),
            folder: "/home/owner/src/api".into(),
            tabs,
        }],
        ..Default::default()
    }
}

/// Three agents wait: `studio` t2 and t3 and, asking for text, `mini` t2.
fn fleet() -> FleetSpec {
    let studio = vec![
        agent("Write the changelog", vec![work(900.)]),
        agent(
            "Fix the login test",
            vec![
                work(1.0),
                ask("cargo test --workspace", &YES_NO),
                work(900.),
            ],
        ),
        agent(
            "Migrate the database",
            vec![
                work(2.5),
                ask("sqlx migrate run", &["Yes", "No"]),
                work(900.),
            ],
        ),
    ];
    let mini = vec![
        agent("Tidy the imports", vec![work(900.)]),
        agent(
            "リリースノートを書く",
            vec![
                work(4.0),
                ask_text("リリースノートの下書きができました。続けますか？"),
                work(900.),
            ],
        ),
    ];
    FleetSpec {
        hosts: vec![host("studio", studio), host("mini", mini)],
    }
}

struct Run {
    screen: Screen,
    name: &'static str,
    shots: usize,
}

impl Run {
    fn new(name: &'static str, design: serde_json::Value, device: Device) -> Self {
        Self::on(name, &fleet(), design, device)
    }

    fn on(
        name: &'static str,
        fleet: &FleetSpec,
        design: serde_json::Value,
        device: Device,
    ) -> Self {
        super::choose(&design).unwrap_or_else(|e| panic!("design: {e}"));
        let screen = Screen::boot(fleet, device).unwrap_or_else(|e| panic!("{e}"));
        let mut run = Self {
            screen,
            name,
            shots: 0,
        };
        run.wait(7000);
        run
    }

    fn wait(&mut self, ms: u64) {
        self.screen.hands.wait(Duration::from_millis(ms));
    }

    fn look(&mut self) -> Look {
        self.screen.look().unwrap_or_else(|e| panic!("{e}"))
    }

    fn has(&mut self, name: &str) -> bool {
        self.look().controls.iter().any(|c| c.name == name)
    }

    /// Touches a control that is on the screen, for 60 ms.
    fn tap(&mut self, name: &str) {
        let look = self.look();
        let Some(control) = look.controls.iter().find(|c| c.name == name) else {
            let names: Vec<_> = look.controls.iter().map(|c| &c.name).collect();
            panic!("{name} is not on the screen: {names:?}");
        };
        let at = control.at.center();
        self.screen.hands.tap(at, Duration::from_millis(60));
    }

    fn says(&mut self, words: &str) -> bool {
        let look = self.look();
        look.texts.iter().any(|text| text.text.contains(words))
    }

    /// What was typed to agents, and what it did: `host/address: …`.
    fn heard(&self) -> Vec<String> {
        let entries = self.screen.world.log().into_iter();
        let said = entries.filter_map(|entry| {
            let what = match entry.what {
                Happened::Answered { answer, .. } => format!("answer {answer}"),
                Happened::Stray { keys } => format!("stray {keys}"),
                Happened::Prompted { text, .. } => format!("prompt {text}"),
                _ => return None,
            };
            Some(format!("{}/{}: {what}", entry.host, entry.agent))
        });
        said.collect()
    }

    fn shown(&mut self) -> String {
        let at = self
            .screen
            .hands
            .app
            .read_with(&self.screen.hands.cx, |this, _| this.shown_agent());
        at.map_or_else(String::new, |id| format!("{}/{}", id.host, id.pane))
    }

    /// A picture for a person to judge, when `YEBISU_UX_OUT` names a folder.
    fn shot(&mut self) {
        self.shots += 1;
        let Some(folder) = std::env::var_os("YEBISU_UX_OUT") else {
            return;
        };
        let file = format!("{}-{}.png", self.name, self.shots);
        let picture = self.screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let path = std::path::Path::new(&folder).join(file);
        picture.save(path).unwrap_or_else(|e| panic!("{e}"));
    }

    fn open(&mut self, host: &str, address: &str) {
        self.tap(&format!("sidebar-core-agent-{host}-{address}"));
        self.wait(600);
    }
}

fn pad() -> serde_json::Value {
    serde_json::json!({
        "agents_first": true, "answer_pad": true, "quiet_keyboard": true, "pane_title": true,
        "agent_back": true,
    })
}

#[test]
fn a_pad_answer_reaches_the_shown_agent() {
    let mut run = Run::new("pad", pad(), Device::default());
    run.shot();
    run.open("studio", "t2");
    run.shot();
    assert_eq!(run.shown(), "studio/t2");
    assert!(!run.screen.hands.keyboard.is_up(), "quiet keyboard");
    assert!(run.says("Do you want to proceed?"));
    run.tap("pad-answer-1");
    run.wait(150);
    run.shot();
    run.wait(1500);
    run.shot();
    assert_eq!(run.heard(), ["studio/t2: answer 1"]);
    assert!(!run.has("pad-answer-1"));
}

#[test]
fn a_reply_is_sent_with_return() {
    let mut run = Run::new("reply", pad(), Device::default());
    run.open("mini", "t2");
    run.shot();
    run.tap("pad-reply-1");
    run.wait(1500);
    run.shot();
    assert_eq!(run.heard(), ["mini/t2: answer 続けて"]);
    let phase = run.screen.world.agent("mini", "t2", |agent| agent.phase());
    assert_eq!(phase, Some(Phase::Working));
}

fn advancing() -> serde_json::Value {
    serde_json::json!({
        "answer_pad": true, "quiet_keyboard": true, "auto_advance": true, "agent_back": true,
        "agent_keys": true,
    })
}

#[test]
fn the_next_agent_opens_after_an_answer() {
    let mut run = Run::new("advance", advancing(), Device::default());
    run.open("studio", "t2");
    run.tap("pad-answer-1");
    // The host's list is up to a second old; then the pause, with the name.
    let mut leaving = false;
    for _ in 0..40 {
        run.wait(50);
        if !leaving && run.has("advance-stay") {
            leaving = true;
            run.shot();
            assert_eq!(run.shown(), "studio/t2");
            assert!(run.says("Next: Migrate the database"));
        }
        if run.shown() == "studio/t3" {
            break;
        }
    }
    assert!(leaving);
    assert_eq!(run.shown(), "studio/t3");
    run.wait(100);
    run.shot();
    assert!(run.says("Shown now"));
    // A second touch where the first button was answers nobody unread.
    run.tap("pad-answer-1");
    run.wait(1200);
    assert_eq!(run.heard(), ["studio/t2: answer 1"]);
    run.shot();
    run.tap("pad-answer-1");
    run.wait(3000);
    assert_eq!(run.shown(), "mini/t2");
    run.shot();
    run.tap("agent-back");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t3");
    run.tap("agent-back");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t2");
}

#[test]
fn keys_typed_during_the_change_reach_nobody_else() {
    let device = Device {
        hardware_keyboard: true,
        ..Device::default()
    };
    let mut run = Run::new("drops", advancing(), device);
    run.open("studio", "t2");
    assert!(run.screen.hands.insert("1"));
    // Return in every frame of the change: here it would take the first
    // choice of the next agent, unread.
    let (mut typed, mut in_view) = (0, 0);
    for _ in 0..400 {
        run.screen.hands.frame();
        let app = &run.screen.hands.app;
        let changing = app.read_with(&run.screen.hands.cx, |this, _| this.shell.advance.holds());
        if changing {
            run.screen.hands.return_key();
            typed += 1;
            in_view += usize::from(run.shown() == "studio/t3");
        } else if typed > 0 {
            break;
        }
    }
    assert!(
        typed > 25 && in_view > 25,
        "{typed} keys, {in_view} in view"
    );
    assert_eq!(run.shown(), "studio/t3");
    assert_eq!(run.heard(), ["studio/t2: answer 1"]);
    assert!(run.says("dropped"));
    run.shot();
    // After the hold, keys go to the agent in view.
    assert!(run.screen.hands.insert("2"));
    run.wait(300);
    assert!(run.heard().contains(&"studio/t3: answer 2".to_owned()));
}

#[test]
fn text_begun_after_the_answer_keeps_the_agent() {
    let device = Device {
        hardware_keyboard: true,
        ..Device::default()
    };
    let mut run = Run::new("writes", advancing(), device);
    run.open("studio", "t2");
    assert!(run.screen.hands.insert("1"));
    run.wait(200);
    assert!(run.screen.hands.insert("and"));
    run.wait(4000);
    assert_eq!(run.shown(), "studio/t2");
}

#[test]
fn stay_keeps_the_agent() {
    let mut run = Run::new("stay", advancing(), Device::default());
    run.open("studio", "t2");
    run.tap("pad-answer-1");
    for _ in 0..40 {
        run.wait(50);
        if run.has("advance-stay") {
            break;
        }
    }
    run.tap("advance-stay");
    run.wait(3000);
    assert_eq!(run.shown(), "studio/t2");
}

#[test]
fn a_press_on_a_question_that_changed_types_nothing() {
    // The second question takes the place of the first one by itself.
    let studio = vec![agent(
        "Two questions",
        vec![
            work(1.0),
            ask("cargo test", &["Yes", "No"]),
            work(0.05),
            ask("git push --force", &["Yes", "No"]),
            work(900.),
        ],
    )];
    let fleet = FleetSpec {
        hosts: vec![host("studio", studio)],
    };
    let mut run = Run::on("changed", &fleet, pad(), Device::default());
    assert!(run.says("cargo test"));
    // Somebody answers on the Mac; the finger is already down on the pad.
    let look = run.look();
    let button = look.controls.iter().find(|c| c.name == "pad-answer-1");
    let at = button.unwrap_or_else(|| panic!("no pad")).at.center();
    let finger = run.screen.hands.finger_down(at);
    run.screen.world.type_to("studio", "t1", b"1");
    run.wait(150);
    run.screen.hands.finger_up(finger, at);
    run.wait(1500);
    assert_eq!(run.heard(), ["studio/t1: answer 1"]);
    assert!(run.says("git push --force"));
    run.shot();
}

#[test]
fn the_keys_go_through_the_agents() {
    let device = Device {
        hardware_keyboard: true,
        ..Device::default()
    };
    let mut design = advancing();
    design["auto_advance"] = false.into();
    let mut run = Run::new("keys", design, device);
    run.screen.hands.chord("cmd-j");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t2");
    run.screen.hands.chord("cmd-j");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t3");
    run.screen.hands.chord("cmd-shift-j");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t2");
    run.screen.hands.chord("cmd-[");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t3");
    run.screen.hands.chord("cmd-alt-2");
    run.wait(800);
    assert_eq!(run.heard(), ["studio/t3: answer 2"]);
    run.wait(700);
    // First in the palette, so that Return takes the next one.
    run.screen.hands.chord("cmd-shift-p");
    run.wait(500);
    run.shot();
    assert!(run.says("Next Waiting Agent") && run.says("⌘J"));
    run.screen.hands.chord("enter");
    run.wait(1000);
    assert_eq!(run.shown(), "studio/t2");
    let sheet = run
        .screen
        .hands
        .app
        .read_with(&run.screen.hands.cx, |this, _| {
            crate::settings_pages::keyboard::shortcut_rows_in_context(
                &this.terminal,
                &this.actions,
                false,
            )
        });
    for (label, keys) in [
        ("Next Waiting Agent", "⌘J"),
        ("Previous Waiting Agent", "⌘⇧J"),
        ("Back to Previous Agent", "⌘["),
        ("Answer 1 to 9 of the question shown", "⌥⌘1 … ⌥⌘9"),
    ] {
        let listed = |row: &&_| -> bool {
            let row: &crate::settings_pages::keyboard::ShortcutRow = row;
            row.label == label && row.shortcuts == [keys]
        };
        assert!(sheet.iter().any(|row| listed(&row)), "{label}");
    }
}

fn slide() -> Device {
    Device {
        name: "11-inch portrait".into(),
        width: 605.0,
        height: 834.0,
        keyboard: 312.0,
        ..Device::default()
    }
}

fn narrow() -> Device {
    Device {
        name: "Slide Over".into(),
        width: 320.0,
        height: 1032.0,
        keyboard: 300.0,
        ..Device::default()
    }
}

/// Opens an agent from the title's list at a narrow window, with the
/// keyboard down and then up, and answers.
fn narrow_window(name: &'static str, device: Device) {
    let mut design = pad();
    design["title_next"] = true.into();
    let mut run = Run::new(name, design, device);
    run.shot();
    run.tap("waiting-count");
    run.wait(300);
    run.shot();
    run.tap("waiting-row-studio-t2");
    run.wait(800);
    run.shot();
    assert_eq!(run.shown(), "studio/t2");
    run.tap("pad-keyboard");
    run.wait(800);
    run.shot();
    assert!(run.screen.hands.keyboard.is_up());
    run.tap("pad-answer-3");
    run.wait(1500);
    assert_eq!(run.heard(), ["studio/t2: answer 3"]);
    run.tap("pane-next");
    run.wait(800);
    assert_eq!(run.shown(), "studio/t3");
    run.tap("pane-next");
    run.wait(800);
    run.shot();
    assert_eq!(run.shown(), "mini/t2");
    run.tap("pad-reply-2");
    run.wait(1500);
    assert!(run.heard().contains(&"mini/t2: answer はい".to_owned()));
}

#[test]
fn the_pad_and_the_list_work_at_605_points() {
    narrow_window("slide", slide());
}

#[test]
fn the_pad_and_the_list_work_at_320_points() {
    narrow_window("narrow", narrow());
}

/// Simulated milliseconds until `address` of `studio` is on the terminal.
fn until_shown(run: &mut Run, name: &str) -> f64 {
    let start = run.screen.world.now();
    for _ in 0..600 {
        if run.shown() == name {
            return (run.screen.world.now() - start) * 1000.;
        }
        run.screen.hands.frame();
    }
    panic!("{name} never came; {} is shown", run.shown());
}

#[test]
fn the_screen_tells_sooner_than_the_host() {
    let mut design = advancing();
    let mut times = Vec::new();
    for on_screen in [false, true] {
        design["advance_on_screen"] = on_screen.into();
        let mut run = Run::new("sooner", design.clone(), Device::default());
        run.open("studio", "t2");
        run.tap("pad-answer-1");
        times.push(until_shown(&mut run, "studio/t3"));
        run.wait(1500);
        run.tap("pad-answer-2");
        until_shown(&mut run, "mini/t2");
        run.wait(1500);
        assert_eq!(run.heard(), ["studio/t2: answer 1", "studio/t3: answer 2"]);
    }
    println!("from the answer to the next agent, ms: {times:?}");
    assert!(times[1] < 1350. && times[1] < times[0], "{times:?}");
}

#[test]
fn y_and_return_go_on_with_the_keyboard_up() {
    let mut run = Run::new("typed", advancing(), Device::default());
    run.open("studio", "t2");
    assert!(!run.screen.hands.keyboard.is_up());
    // A tap on the terminal raises the keyboard.
    let at = run.screen.hands.cell(4, 4);
    run.screen.hands.tap(at, Duration::from_millis(60));
    run.wait(600);
    assert!(run.screen.hands.keyboard.is_up());
    run.shot();
    assert!(run.screen.hands.insert("2"));
    until_shown(&mut run, "studio/t3");
    // The next question comes with the keyboard as the user left it.
    for _ in 0..90 {
        run.screen.hands.frame();
        assert!(run.screen.hands.keyboard.is_up());
    }
    run.shot();
    assert!(run.screen.hands.insert("y"));
    run.wait(150);
    run.screen.hands.return_key();
    until_shown(&mut run, "mini/t2");
    run.wait(1000);
    // Return after `y` is the first agent's, whatever it does with it.
    let heard = run.heard();
    assert_eq!(heard[..2], ["studio/t2: answer 2", "studio/t3: answer 1"]);
    assert!(
        heard.iter().all(|line| !line.starts_with("mini")),
        "{heard:?}"
    );
}

#[test]
fn return_after_a_reply_never_reaches_the_agent_opened_next() {
    let mut run = Run::new("return", pad(), Device::default());
    run.open("mini", "t2");
    run.tap("pad-reply-1");
    run.tap("sidebar-core-agent-studio-t2");
    run.wait(2000);
    assert_eq!(run.shown(), "studio/t2");
    let heard = run.heard();
    assert!(
        heard.iter().all(|line| line.starts_with("mini/t2")),
        "{heard:?}"
    );
}

#[test]
fn a_press_while_scrolled_back_shows_the_question_first() {
    let mut run = Run::new("scrolled", pad(), Device::default());
    run.open("studio", "t2");
    // The keyboard makes the terminal short, so there are lines above.
    run.tap("pad-keyboard");
    run.wait(1000);
    let from = run.screen.hands.cell(20, 2);
    let to = run.screen.hands.cell(20, 10);
    let finger = run.screen.hands.finger_down(from);
    run.screen
        .hands
        .finger_to(finger, from, to, Duration::from_millis(300));
    run.wait(200);
    run.screen.hands.finger_up(finger, to);
    run.wait(1500);
    let back = |run: &mut Run| run.has("terminal-jump-bottom-0");
    assert!(back(&mut run), "scrolled back");
    run.shot();
    run.tap("pad-answer-1");
    run.wait(600);
    assert!(run.heard().is_empty());
    assert!(!back(&mut run));
    run.tap("pad-answer-1");
    run.wait(600);
    assert_eq!(run.heard(), ["studio/t2: answer 1"]);
}

#[test]
fn a_pad_in_a_split_answers_the_focused_agent() {
    let mut pair = agent(
        "Left",
        vec![work(1.0), ask("make left", &["Yes", "No"]), work(900.)],
    );
    pair.extend(agent(
        "Right",
        vec![
            work(1.0),
            ask("make right", &["No", "Later", "Yes"]),
            work(900.),
        ],
    ));
    let fleet = FleetSpec {
        hosts: vec![host("studio", vec![pair])],
    };
    let mut run = Run::on("split", &fleet, pad(), Device::default());
    assert_eq!(run.shown(), "studio/t1");
    assert!(!run.has("pad-answer-3"));
    // Both panes show once the keyboard the launch raised is down.
    run.tap("pad-keyboard");
    run.wait(1000);
    run.shot();
    // Today's app moves the focus with keys and rows, not with a tap.
    run.open("studio", "t2");
    run.wait(400);
    run.shot();
    assert_eq!(run.shown(), "studio/t2");
    run.tap("pad-answer-3");
    run.wait(600);
    assert_eq!(run.heard(), ["studio/t2: answer 3"]);
}

#[test]
fn a_closed_agent_is_no_way_back() {
    let mut run = Run::new("closed", pad(), Device::default());
    run.open("studio", "t2");
    run.wait(600);
    run.open("studio", "t3");
    run.wait(600);
    // Its tab is closed on the Mac.
    run.screen.world.close("studio", "t2");
    run.wait(7000);
    run.tap("agent-back");
    run.wait(1000);
    assert_eq!(run.shown(), "studio/t1");
}

#[test]
fn the_default_design_draws_none_of_it() {
    let mut run = Run::new("plain", serde_json::json!({}), Device::default());
    run.open("studio", "t2");
    let look = run.look();
    let ours = [
        "pad-",
        "pane-title",
        "agent-back",
        "waiting-",
        "advance-",
        "answer-pad",
    ];
    let found = look
        .controls
        .iter()
        .find(|c| ours.iter().any(|name| c.name.starts_with(name)));
    assert!(found.is_none(), "{found:?}");
    assert!(
        run.screen.hands.keyboard.is_up(),
        "today a tap on a row raises it"
    );
    let rows = run
        .screen
        .hands
        .app
        .read_with(&run.screen.hands.cx, |this, _| this.palette_catalog());
    let agents = rows.iter().any(|row| row.info.name.contains("agent"));
    assert!(!agents, "no command for agents in the catalog");
}

/// Ten waiting agents on five hosts: one touch opens the first, one touch
/// answers each, and every answer is the right agent's.
#[test]
fn ten_waiting_agents_take_eleven_touches() {
    let names = ["studio", "mini", "work-pro", "build-01", "gpu-box"];
    let tabs = |host: &str| {
        let tab = |n: usize| {
            let plan = match n {
                2 | 5 => vec![
                    work(1.0),
                    ask(&format!("make {host}-{n}"), &YES_NO),
                    work(900.),
                ],
                _ => vec![work(900.)],
            };
            agent(&format!("{host} task {n}"), plan)
        };
        (1..=10).map(tab).collect::<Vec<_>>()
    };
    let fleet = FleetSpec {
        hosts: names.iter().map(|name| host(name, tabs(name))).collect(),
    };
    for on_screen in [false, true] {
        let mut design = advancing();
        design["title_next"] = true.into();
        design["advance_on_screen"] = on_screen.into();
        let mut run = Run::on("ten", &fleet, design, Device::default());
        let start = run.screen.world.now();
        run.tap("pane-next");
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..10 {
            let ready = run.screen.hands.wait_until(Duration::from_secs(5), |this| {
                let agent = this.shell.pad.shown().map(|shown| &shown.agent);
                let new =
                    agent.is_some_and(|id| !seen.contains(&format!("{}/{}", id.host, id.pane)));
                new && !this.shell.pad.moves() && !this.shell.advance.holds()
            });
            assert!(ready, "after {seen:?}");
            seen.push(run.shown());
            run.tap("pad-answer-1");
        }
        let took = run.screen.world.now() - start;
        run.wait(3000);
        let mut heard = run.heard();
        heard.sort();
        let mut expected: Vec<_> = seen.iter().map(|id| format!("{id}: answer 1")).collect();
        expected.sort();
        assert_eq!(heard, expected);
        assert_eq!(heard.len(), 10);
        println!("ten answers, on_screen {on_screen}: {took:.1} s without reading");
    }
}
