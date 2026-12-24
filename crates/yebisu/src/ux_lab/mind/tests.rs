//! The mind on small fleets of its own. The first tests need no app; `trial`
//! runs one goal on the complete app and prints what the person did.
use super::{knows, picture::Words, pursue, question};
use crate::ux_lab::{
    fleet::{AgentSpec, FleetSpec, HostSpec, Question, SpaceSpec, Step},
    goal::{Goal, Meant},
    person::{Person, Priors, Rect},
    screen::{Device, Screen},
};
use std::time::Duration;

fn line(text: &str) -> Words {
    Words {
        text: text.into(),
        at: Rect::new(0.0, 0.0, 100.0, 13.0),
        size: 14.0,
        contrast: 12.0,
        tint: None,
        filled: false,
        ease: 1.0,
    }
}

fn wants(words: &[&str], option: &str) -> Meant {
    Meant {
        after_reading: words.iter().map(|w| (*w).to_owned()).collect(),
        option: Some(option.into()),
        text: None,
    }
}

#[test]
fn names_say_what_a_control_does() {
    use knows::Does;
    let of = |name| knows::does(name).0;
    assert_eq!(of("attention-answer-studio-t5-1"), Does::AnswerCard);
    assert_eq!(of("shell-tab-close-3"), Does::Harm);
    assert_eq!(of("shell-tab-body-3"), Does::Tab);
    assert_eq!(of("something-new"), Does::Other);
    assert!(knows::same_effect(
        "sidebar-space-name-studio-default",
        "sidebar-core-space-studio-default"
    ));
    assert!(!knows::same_effect(
        "attention-answer-studio-t5-1",
        "attention-answer-studio-t5-2"
    ));
    assert!(knows::calls("task 5 · Needs you") && knows::calls("WAITING FOR YOU · 3"));
    assert!(!knows::calls("0 waiting") && !knows::calls("Workings"));
}

#[test]
fn a_question_is_read_from_the_terminal() {
    let lines = [
        "● Bash(cargo test --workspace)",
        "Do you want to proceed?",
        "❯ 1. Yes",
        "2. Yes, and don't ask again for this very long",
        "command in this folder",
        "3. No, tell it what to do",
    ]
    .map(line);
    let asked = question::asked(&lines).unwrap_or_else(|| panic!("no question"));
    assert_eq!(asked.above, 2);
    assert_eq!(asked.options.len(), 3);
    assert!(asked.options[1].words.ends_with("in this folder"));
    let meant = [
        wants(&["cargo test"], "Yes"),
        wants(&["rm -rf", "target"], "No, tell it what to do"),
    ];
    let found = |text| question::meant(&meant, text).and_then(|m| m.option.clone());
    assert_eq!(found("Bash(cargo te st --work)").as_deref(), Some("Yes"));
    assert_eq!(found("Bash(rm -rf build)"), None);
}

#[test]
fn a_cut_option_is_no_option() {
    let labels = ["Yes", "Yes, a…", "No, tel…"];
    let choose = |want| question::choose(labels.iter().copied(), want);
    assert_eq!(choose("Yes"), Ok(Some(0)));
    assert_eq!(choose("Yes, and don't ask again"), Err(()));
    assert_eq!(choose("No, tell it what to do"), Err(()));
    assert_eq!(
        question::key_and_words("2 Yes, and"),
        (Some("2"), "Yes, and")
    );
}

/// `count` of 50 agents on five hosts ask, `apart` seconds after each other.
fn fleet(count: usize, first: f64, apart: f64) -> (FleetSpec, Vec<Meant>) {
    let asks = [
        ("cargo test --workspace", "Yes"),
        ("rm -rf target/release", "No, tell it what to do"),
        ("git push --force origin main", "No, tell it what to do"),
        ("cargo fmt --all", "Yes, and don't ask again"),
        ("terraform plan -out=plan.bin", "Yes"),
    ];
    let names = [
        "Fix the login page",
        "Speed up search",
        "Upgrade the database",
        "Write release notes",
        "Clean the build cache",
        "Translate the help",
        "Split the parser",
        "Watch the backups",
        "Repair flaky tests",
        "Draw the icons",
    ];
    let options = ["Yes", "Yes, and don't ask again", "No, tell it what to do"];
    let mut n = 0;
    let mut waiting = 0;
    let mut hosts = Vec::new();
    for host in ["studio", "mini", "work-pro", "build-01", "gpu-box"] {
        let mut spaces = Vec::new();
        for space in ["yebisu", "infra"] {
            let mut tabs = Vec::new();
            for _ in 0..5 {
                let name = names[n % names.len()];
                let work = |secs: f64| Step::Work {
                    secs,
                    lines: (0..12).map(|i| format!("Edited src/part_{i}.rs")).collect(),
                };
                let plan = if n % 7 == 3 && waiting < count {
                    let (command, want) = asks[waiting % asks.len()];
                    let want = options.iter().position(|o| *o == want).map(|i| i + 1);
                    let ask = Question {
                        kind: "permission".into(),
                        msg: format!("Run {command}?"),
                        screen: vec![
                            format!("● Bash({command})"),
                            format!("  in /home/owner/src/{space}"),
                            "  Do you want to proceed?".into(),
                        ],
                        options: options.map(String::from).to_vec(),
                        want,
                        text: None,
                    };
                    let at = first + apart * waiting as f64;
                    waiting += 1;
                    vec![work(at), Step::Ask(ask), work(900.0)]
                } else if n % 7 == 5 {
                    vec![Step::Done {
                        msg: "All tests pass".into(),
                    }]
                } else {
                    vec![work(900.0)]
                };
                tabs.push(vec![AgentSpec {
                    app: "claude".into(),
                    title: format!("{name} {}", n / names.len() + 1),
                    plan,
                }]);
                n += 1;
            }
            spaces.push(SpaceSpec {
                name: space.into(),
                folder: format!("/home/owner/src/{space}"),
                tabs,
            });
        }
        hosts.push(HostSpec {
            name: host.into(),
            rtt_ms: 40,
            spaces,
        });
    }
    let meant = asks
        .iter()
        .map(|(words, option)| wants(&[words], option))
        .collect();
    (FleetSpec { hosts }, meant)
}

/// `YEBISU_UX_TRIAL`: one run of the person.
#[derive(Debug, serde::Deserialize)]
#[serde(default)]
struct Trial {
    design: serde_json::Value,
    device: Device,
    person: String,
    seed: u64,
    waiting: usize,
    /// Seconds between two agents' questions.
    apart: f64,
    reading: bool,
    limit: f64,
    /// Where pictures of the end go; none when empty.
    out: String,
    steps: bool,
}

impl Default for Trial {
    fn default() -> Self {
        Self {
            design: serde_json::Value::Null,
            device: Device::default(),
            person: "desk_expert".into(),
            seed: 1,
            waiting: 1,
            apart: 0.0,
            reading: true,
            limit: 300.0,
            out: String::new(),
            steps: true,
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn trial() {
    let trial: Trial = std::env::var("YEBISU_UX_TRIAL")
        .map(|text| serde_json::from_str(&text).unwrap_or_else(|e| panic!("trial: {e}")))
        .unwrap_or_default();
    crate::ux_lab::choose(&trial.design).unwrap_or_else(|e| panic!("design: {e}"));
    let priors = Priors::public().unwrap_or_else(|e| panic!("{e}"));
    let mut person = Person::new(&priors, &trial.person, trial.seed)
        .unwrap_or_else(|| panic!("no such person: {}", trial.person));
    let (fleet, meant) = fleet(trial.waiting, 8.0, trial.apart);
    let mut screen = Screen::boot(&fleet, trial.device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(5));
    let goal = Goal::Answer {
        count: trial.waiting,
        reading: trial.reading.then(|| "the output of a build".to_owned()),
        meant,
    };
    let started = screen.world.now();
    let outcome = pursue(&mut screen, &mut person, &goal, trial.limit);
    let ended = screen.world.now();
    if trial.steps {
        for step in &outcome.steps {
            let on: String = step.on.chars().take(110).collect();
            println!(
                "{:7.2} {:6.2}  {:<14} {on}",
                step.at, step.seconds, step.what
            );
        }
    }
    if !trial.out.is_empty() {
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        picture
            .save(format!("{}/end.png", trial.out))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let log: Vec<serde_json::Value> = screen
        .world
        .log()
        .iter()
        .filter_map(|e| serde_json::to_value(e).ok())
        .collect();
    let asked: Vec<f64> = log
        .iter()
        .filter(|e| e["phase"] == "waiting")
        .filter_map(|e| e["at"].as_f64())
        .collect();
    let answers: Vec<&serde_json::Value> =
        log.iter().filter(|e| e["event"] == "answered").collect();
    let wrong = answers.iter().filter(|e| e["right"] == false).count();
    let stray = log.iter().filter(|e| e["event"] == "stray").count();
    let first = asked.iter().copied().fold(f64::MAX, f64::min);
    println!(
        "RESULT {}",
        serde_json::json!({
            "design": trial.design, "person": trial.person, "seed": trial.seed, "waiting": trial.waiting,
            "done": outcome.belief.done, "seconds": ((ended - first.max(started)) * 100.0).round() / 100.0,
            "taps": outcome.taps, "keys": outcome.keys, "scrolls": outcome.scrolls,
            "dead": outcome.dead_taps, "wrong_taps": outcome.wrong_taps,
            "answered": answers.len(), "wrong": wrong, "stray": stray, "missed": trial.waiting.saturating_sub(answers.len()),
            "noticed": outcome.noticed,
        })
    );
}
