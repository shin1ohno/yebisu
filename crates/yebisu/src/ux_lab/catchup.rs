//! Checks of catching up, finding and trusting on the complete app: what is
//! drawn, what a tap opens, and that no key reaches an agent by mistake.
//!
//! Each runs in a process of its own under the virtual clock:
//! `lab ux_lab::catchup::finder --exact --ignored`. `YEBISU_UX_OUT` names a
//! folder for pictures, `YEBISU_UX_STATE` one for the app's settings.
use super::{
    fleet::{AgentSpec, FleetSpec, HostSpec, Question, SpaceSpec, Step},
    screen::{Device, Look, Screen},
};
use gpui::{AppLifecyclePhase, EntityInputHandler as _};
use serde_json::json;
use std::time::Duration;

fn ask(msg: &str) -> Step {
    Step::Ask(Question {
        kind: "permission".into(),
        msg: msg.into(),
        screen: vec![format!("● {msg}"), "  Do you want to proceed?".into()],
        options: vec!["Yes".into(), "No, tell it what to do".into()],
        want: Some(1),
        ..Question::default()
    })
}

fn work(secs: f64, lines: &[&str]) -> Step {
    Step::Work {
        secs,
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

fn done(msg: &str) -> Step {
    Step::Done { msg: msg.into() }
}

fn agent(app: &str, title: &str, plan: Vec<Step>) -> Vec<AgentSpec> {
    vec![AgentSpec {
        app: app.into(),
        title: title.into(),
        plan,
        ..AgentSpec::default()
    }]
}

fn space(name: &str, folder: &str, tabs: Vec<Vec<AgentSpec>>) -> SpaceSpec {
    SpaceSpec {
        name: name.into(),
        folder: folder.into(),
        tabs,
        ..SpaceSpec::default()
    }
}

/// Three hosts with invented agents, some of which report no words.
fn fleet() -> FleetSpec {
    let host = |name: &str, spaces| HostSpec {
        name: name.into(),
        rtt_ms: 40,
        spaces,
        ..HostSpec::default()
    };
    let steps: Vec<String> = (1..40).map(|n| format!("● Step {n} of 40")).collect();
    let mut reading: Vec<&str> = steps.iter().map(String::as_str).collect();
    reading.push("● Reading src/api.rs");
    let reading = work(0.1, &reading);
    let quiet = work(0.1, &["● Ran 214 tests", "All 214 tests pass, 3 skipped"]);
    FleetSpec {
        hosts: vec![
            host(
                "studio",
                vec![
                    space(
                        "yebisu",
                        "/home/owner/src/yebisu",
                        vec![
                            agent("claude", "api tests", vec![reading, work(900., &[])]),
                            agent("codex", "sidebar density", vec![quiet, done("")]),
                            agent(
                                "claude",
                                "テスト整理",
                                vec![ask("Delete 12 old snapshots?")],
                            ),
                        ],
                    ),
                    space(
                        "webapp",
                        "/srv/webapp",
                        vec![
                            agent(
                                "claude",
                                "fix login redirect",
                                vec![ask("Run npm publish --dry-run?"), done("Published")],
                            ),
                            agent(
                                "gemini",
                                "release notes for the autumn update of the web app",
                                vec![done(
                                    "Wrote CHANGELOG.md with 31 entries, 4 of them breaking",
                                )],
                            ),
                        ],
                    ),
                ],
            ),
            host(
                "mini",
                vec![space(
                    "infra",
                    "/etc/infra",
                    vec![
                        agent("claude", "renew certificates", vec![ask("Restart nginx?")]),
                        agent(
                            "codex",
                            "terraform plan",
                            vec![Step::Fail {
                                msg: "Error: state lock held by another run".into(),
                            }],
                        ),
                        agent("claude", "log rotation", vec![work(900., &["● Editing"])]),
                    ],
                )],
            ),
            host(
                "gpu-box",
                vec![space(
                    "train",
                    "/data/train",
                    vec![
                        agent(
                            "claude",
                            "夜間バッチの再実行",
                            vec![done("全ステップ完了 (loss 0.41)")],
                        ),
                        agent(
                            "claude",
                            "profile loader",
                            vec![work(900., &["● Profiling"])],
                        ),
                    ],
                )],
            ),
        ],
    }
}

fn device(name: &str, width: f32, height: f32, keyboard: f32) -> Device {
    Device {
        name: name.into(),
        width,
        height,
        keyboard,
        hardware_keyboard: keyboard == 0.,
        ..Device::default()
    }
}

struct Lab {
    screen: Screen,
    shots: usize,
    name: &'static str,
}

impl Lab {
    fn boot(name: &'static str, design: serde_json::Value, device: Device) -> Self {
        super::choose(&design).unwrap_or_else(|e| panic!("design: {e}"));
        let screen = Screen::boot(&fleet(), device).unwrap_or_else(|e| panic!("{e}"));
        let mut lab = Self {
            screen,
            shots: 0,
            name,
        };
        lab.wait(2500);
        lab
    }

    fn wait(&mut self, millis: u64) {
        self.screen.hands.wait(Duration::from_millis(millis));
    }

    fn look(&mut self) -> Look {
        self.screen.look().unwrap_or_else(|e| panic!("{e}"))
    }

    fn picture(&mut self) {
        let Some(folder) = std::env::var_os("YEBISU_UX_OUT") else {
            return;
        };
        let picture = self.screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let file = format!(
            "{}-{}-{}.png",
            self.name, self.screen.device.width, self.shots
        );
        self.shots += 1;
        let path = std::path::Path::new(&folder).join(file);
        picture.save(path).unwrap_or_else(|e| panic!("{e}"));
    }

    fn controls(&mut self) -> Vec<String> {
        self.look().controls.into_iter().map(|c| c.name).collect()
    }

    fn offers(&mut self, name: &str) -> bool {
        self.controls().iter().any(|control| control == name)
    }

    fn tap(&mut self, name: &str) {
        let look = self.look();
        let Some(control) = look.controls.iter().find(|c| c.name == name) else {
            let all: Vec<_> = look.controls.iter().map(|c| &c.name).collect();
            panic!("{name} is not on the screen: {all:?}");
        };
        let hit = self
            .screen
            .hands
            .tap(control.at.center(), Duration::from_millis(80));
        assert!(hit, "{name} is under the keyboard");
        self.wait(600);
    }

    fn reads(&mut self, words: &str) -> bool {
        self.look()
            .texts
            .iter()
            .any(|text| text.text.contains(words))
    }

    /// The input method draws its candidates at the bounds the field answers;
    /// they are those of the letters drawn.
    fn candidates_stand_under(&mut self, words: &str) {
        let end = words.encode_utf16().count();
        let answered = self.screen.app(|this, window, cx| {
            let field = this.actions.palette.session.as_ref()?.field.clone();
            field.update(cx, |field, cx| {
                field.bounds_for_range(0..end, gpui::Bounds::default(), window, cx)
            })
        });
        let answered = answered.unwrap_or_else(|e| panic!("{e}"));
        let look = self.look();
        let drawn = look.texts.iter().find(|text| text.text == words);
        let (Some(at), Some(drawn)) = (answered, drawn) else {
            panic!("{answered:?} for {:?}", look.texts);
        };
        let near = |a: gpui::Pixels, b: gpui::Pixels| f32::from(a - b).abs() < 4.;
        assert!(near(at.left(), drawn.bounds.left()), "{at:?} {drawn:?}");
        assert!(near(at.right(), drawn.bounds.right()), "{at:?} {drawn:?}");
        assert!(at.top() <= drawn.bounds.top() && at.bottom() >= drawn.bounds.bottom());
    }

    /// What reached the agents: (host, terminal, what), without their phases.
    fn received(&self) -> Vec<(String, String, String)> {
        let entries = self.screen.world.log().into_iter();
        entries
            .map(|entry| (serde_json::to_value(&entry.what), entry))
            .filter_map(|(what, entry)| {
                let what = what.ok()?;
                (what["event"] != "phase").then(|| (entry.host, entry.agent, what.to_string()))
            })
            .collect()
    }
}

fn all_on() -> serde_json::Value {
    json!({"digest": "on_return", "digest_walk": true, "finder": true, "keep_lost": true,
           "stale_notice": true, "new_marks": true, "agents_first": true})
}

/// The summary opens by itself, tells each agent's last words, takes the
/// keys, and one tap opens an agent that then gets the answer.
#[test]
#[ignore = "UX lab"]
fn digest() {
    let mut lab = Lab::boot("digest", all_on(), Device::default());
    lab.picture();
    for words in [
        "WAITING FOR YOU · 3",
        "FAILED · 1",
        "FINISHED · 3",
        "Error: state lock held by another run",
        // No words in its report: read from its terminal.
        "All 214 tests pass, 3 skipped",
        "全ステップ完了",
        "3 agents still working",
    ] {
        assert!(lab.reads(words), "{words}");
    }
    // Keys pressed on the summary reach no agent.
    assert!(!lab.screen.hands.insert("1"));
    lab.screen.hands.chord("1");
    lab.screen.hands.chord("enter");
    lab.wait(500);
    // Return opened the first row; it answers nothing by itself.
    assert_eq!(lab.received(), []);
    lab.tap("digest-show");
    lab.tap("digest-open-studio-t4");
    lab.wait(600);
    assert!(lab.reads("npm publish"));
    lab.picture();
    lab.screen.hands.chord("1");
    lab.wait(1500);
    let received = lab.received();
    assert_eq!(received.len(), 1, "{received:?}");
    assert_eq!(
        (received[0].0.as_str(), received[0].1.as_str()),
        ("studio", "t4")
    );
    // Everything else is still unseen: the next one is a tap away.
    lab.tap("digest-next");
    lab.picture();
    lab.tap("digest-show");
    assert!(!lab.reads("fix login redirect") || lab.reads("Published"));
    lab.tap("digest-seen");
    assert!(!lab.offers("digest-close"));
    lab.tap("digest-show");
    assert!(!lab.reads("FAILED") && !lab.reads("FINISHED"));
    lab.picture();
}

/// Seen means shown: an agent behind the summary stays new, one that was on
/// the screen does not.
#[test]
#[ignore = "UX lab"]
fn seen() {
    let mut lab = Lab::boot(
        "seen",
        all_on(),
        device("13-inch landscape", 1376., 1032., 0.),
    );
    lab.wait(3000);
    assert!(lab.reads("FINISHED · 3"));
    lab.tap("digest-open-gpu-box-t1");
    lab.tap("digest-show");
    // On the screen for less than a glance.
    lab.wait(100);
    lab.tap("digest-open-gpu-box-t1");
    lab.wait(1200);
    lab.tap("digest-show");
    assert!(lab.reads("FINISHED · 2"));
    assert!(!lab.reads("夜間バッチの再実行"));
    lab.tap("digest-close");
    assert!(lab.reads("New"));
    lab.picture();
}

/// The search finds in both languages while a composition is under way,
/// opens the first row on Return, and leaves no filter.
#[test]
#[ignore = "UX lab"]
fn finder() {
    let sizes = [
        device("13-inch landscape", 1376., 1032., 403.),
        device("half", 605., 834., 320.),
        device("rail", 500., 1032., 320.),
        device("compact", 320., 1032., 320.),
    ];
    for size in sizes {
        let mut design = all_on();
        design["digest"] = json!("asked");
        let mut lab = Lab::boot("finder", design, size);
        lab.tap("finder-open");
        // Waiting agents first.
        let rows = |lab: &mut Lab| -> Vec<String> {
            let mut names = lab.controls();
            names.retain(|name| name.starts_with("finder-row") || name.starts_with("finder-space"));
            names
        };
        let first = rows(&mut lab);
        assert!(first[0] == "finder-row-studio-t3" || first[0] == "finder-row-studio-t4");
        lab.picture();
        assert!(lab.screen.hands.mark("てすと"));
        lab.wait(200);
        assert_eq!(rows(&mut lab), ["finder-row-studio-t3"]);
        lab.candidates_stand_under("てすと");
        lab.picture();
        assert!(lab.screen.hands.mark("テスト"));
        // Return ends the composition; the next one opens.
        lab.screen.hands.return_key();
        lab.wait(200);
        assert!(lab.offers("finder-close"));
        assert_eq!(rows(&mut lab), ["finder-row-studio-t3"]);
        lab.screen.hands.return_key();
        lab.wait(1500);
        assert!(!lab.offers("finder-close"));
        assert!(lab.reads("Delete 12 old snapshots?"));
        assert_eq!(lab.received(), []);
        // The keyboard is the terminal's again.
        assert!(lab.screen.hands.insert("1"));
        lab.wait(800);
        let received = lab.received();
        assert_eq!(received.len(), 1, "{received:?}");
        assert_eq!(received[0].1, "t3");
        // Another host, by a slip of the finger and its space.
        lab.tap("finder-open");
        // Those that wait, then the one shown before; it is shown now.
        assert_eq!(
            rows(&mut lab)[..3],
            [
                "finder-row-studio-t4",
                "finder-row-mini-t1",
                "finder-row-mini-t2"
            ]
        );
        for letter in [
            "i", "n", "f", "r", "a", " ", "t", "e", "r", "a", "f", "o", "r", "m",
        ] {
            assert!(lab.screen.hands.insert(letter));
            lab.wait(60);
        }
        assert_eq!(rows(&mut lab), ["finder-row-mini-t2"]);
        lab.picture();
        lab.tap("finder-row-mini-t2");
        lab.wait(1200);
        assert!(lab.reads("state lock held"));
        assert!(!lab.offers("filter-clear"));
        lab.picture();
        // Going back: right after the waiting agents.
        lab.tap("finder-open");
        assert_eq!(rows(&mut lab)[2], "finder-row-studio-t3");
        lab.tap("finder-close");
    }
}

/// Agents of a lost host stay, greyed and in the past tense, and the old
/// picture says since when it is old.
#[test]
#[ignore = "UX lab"]
fn lost() {
    let sizes = [
        device("13-inch landscape", 1376., 1032., 0.),
        // Under the software keyboard the screen is full to its last row.
        device("half", 605., 834., 320.),
        device("rail", 500., 1032., 0.),
        device("compact", 320., 1032., 0.),
    ];
    for size in sizes {
        let compact = size.width < 352.;
        let rail = size.width == 500.;
        let mut design = all_on();
        design["digest"] = json!("asked");
        let mut lab = Lab::boot("lost", design, size);
        for host in ["studio", "mini"] {
            lab.screen.world.set_down(host, true);
        }
        lab.wait(700);
        assert!(lab.reads("Not live since"));
        lab.picture();
        // Through every redial the picture and its notice stay.
        for _ in 0..12 {
            lab.wait(500);
            assert!(lab.offers("stale-reconnect"));
            assert!(lab.reads("Reading"));
        }
        if compact {
            lab.tap("shell-compact-menu");
        }
        let prefix = if rail {
            "rail-lost-mini"
        } else {
            "sidebar-lost-mini"
        };
        let lost = lab.controls().into_iter().find(|n| n.starts_with(prefix));
        let live = |lab: &mut Lab| {
            let names = lab.controls();
            names
                .iter()
                .any(|n| n.starts_with("sidebar-core-agent-mini"))
        };
        assert!(!live(&mut lab));
        lab.picture();
        if compact {
            lab.tap("shell-compact-menu");
        }
        lab.tap("digest-show");
        assert!(lab.reads("NOT REACHABLE · 2"));
        assert!(lab.reads("last live"));
        lab.picture();
        lab.tap("digest-close");
        for host in ["studio", "mini"] {
            lab.screen.world.set_down(host, false);
        }
        lab.tap("stale-reconnect");
        lab.wait(2500);
        assert!(!lab.offers("stale-reconnect"));
        assert!(lab.reads("Reading"));
        if !compact && !rail && lab.screen.device.hardware_keyboard {
            assert!(live(&mut lab) && lost.is_some());
        }
        lab.picture();
    }
}

/// What was seen stays seen over a restart; the rest is still news.
#[test]
#[ignore = "UX lab"]
fn restart() {
    let folder = std::env::var_os("YEBISU_UX_STATE");
    assert!(folder.is_some(), "YEBISU_UX_STATE names a new folder");
    let mut lab = Lab::boot("restart", all_on(), Device::default());
    lab.tap("digest-open-gpu-box-t1");
    lab.wait(1500);
    drop(lab);
    let mut lab = Lab::boot("restart", all_on(), Device::default());
    // The owner looked a moment ago: nothing opens by itself.
    assert!(!lab.offers("digest-close"));
    lab.tap("digest-show");
    assert!(lab.reads("FINISHED · 2") && lab.reads("FAILED · 1"));
    assert!(!lab.reads("夜間バッチの再実行"));
    lab.picture();
}

/// The summary comes back after an absence, never into somebody's typing.
#[test]
#[ignore = "UX lab"]
fn away() {
    let mut design = all_on();
    design["digest_after_min"] = json!(1);
    let mut lab = Lab::boot("away", design, Device::default());
    lab.tap("digest-close");
    lab.tap("sidebar-core-space-studio-default\0sp000000000000000000000000000001");
    // Reading and typing for longer than the absence takes.
    for _ in 0..4 {
        lab.wait(20_000);
        assert!(lab.screen.hands.insert("a"));
        assert!(!lab.offers("digest-close"));
    }
    // The iPad lies there with the app on the screen.
    lab.wait(62_000);
    assert!(lab.offers("digest-close"));
    assert!(lab.reads("1 min ago"));
    lab.picture();
    lab.tap("digest-close");
    let phase = |lab: &mut Lab, phase| {
        let set = lab.screen.app(|this, _, cx| this.lifecycle(phase, cx));
        set.unwrap_or_else(|e| panic!("{e}"));
    };
    // Away for a moment: the links come back, the summary does not.
    phase(&mut lab, AppLifecyclePhase::Background);
    lab.wait(5000);
    phase(&mut lab, AppLifecyclePhase::Active);
    lab.wait(3000);
    assert!(!lab.offers("digest-close") && !lab.offers("stale-reconnect"));
    // Another app for longer than a minute.
    phase(&mut lab, AppLifecyclePhase::Background);
    lab.wait(65_000);
    phase(&mut lab, AppLifecyclePhase::Active);
    lab.wait(3000);
    assert!(lab.offers("digest-close"));
    assert!(lab.reads("WAITING FOR YOU · 3"));
    lab.picture();
}

/// A lost agent's row dials its host and opens that agent; a space and a
/// host are found by name like an agent; Escape closes both surfaces.
#[test]
#[ignore = "UX lab"]
fn reopen() {
    let mut design = all_on();
    design["digest"] = json!("asked");
    let size = device("13-inch landscape", 1376., 1032., 0.);
    let mut lab = Lab::boot("reopen", design, size);
    lab.screen.world.set_down("mini", true);
    lab.wait(4000);
    lab.tap("finder-open");
    assert!(lab.reads("Not live since"));
    lab.screen.hands.chord("escape");
    lab.wait(300);
    assert!(!lab.offers("finder-close"));
    lab.screen.world.set_down("mini", false);
    lab.tap("sidebar-lost-mini-t2");
    lab.wait(2500);
    assert!(lab.reads("state lock held"));
    assert!(!lab.offers("sidebar-lost-mini-t2"));
    let find = |lab: &mut Lab, words: &str| {
        lab.tap("finder-open");
        for letter in words.chars() {
            let key = gpui::Keystroke {
                key: letter.to_string(),
                key_char: Some(letter.to_string()),
                ..gpui::Keystroke::default()
            };
            lab.screen.hands.press(key, true);
            lab.wait(60);
        }
    };
    // The whole name of a space comes before the agents in it.
    find(&mut lab, "train");
    lab.picture();
    lab.screen.hands.chord("enter");
    lab.wait(2000);
    lab.picture();
    assert!(lab.reads("gpu-box · Herdr 2 · Connected"));
    assert!(lab.reads("loss 0.41"));
    find(&mut lab, "studio");
    lab.screen.hands.chord("enter");
    lab.wait(1500);
    assert!(lab.reads("studio · Herdr 2 · Connected"));
    lab.tap("digest-show");
    lab.screen.hands.chord("down");
    lab.screen.hands.chord("down");
    lab.wait(200);
    lab.picture();
    lab.screen.hands.chord("escape");
    lab.wait(500);
    assert!(!lab.offers("digest-close"));
    assert_eq!(lab.received(), []);
}
