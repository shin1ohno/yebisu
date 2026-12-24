//! Entry points of the lab. Ignored in ordinary runs: they need the virtual
//! clock (scripts/ux-lab/lab.py loads it).
use super::{
    fleet::{AgentSpec, FleetSpec, HostSpec, Question, SpaceSpec, Step},
    screen::{Device, Screen},
};
use std::time::Duration;

fn sample() -> FleetSpec {
    let hosts = ["studio", "mini", "work-pro", "build-01", "gpu-box"];
    let mut n = 0;
    let host = |name: &&str| HostSpec {
        name: (*name).into(),
        rtt_ms: 40,
        spaces: ["yebisu", "infra"]
            .iter()
            .map(|space| SpaceSpec {
                name: format!("{space}"),
                folder: format!("/home/owner/src/{space}"),
                tabs: (0..5)
                    .map(|_| {
                        n += 1;
                        let ask = Question {
                            kind: "permission".into(),
                            msg: "Run cargo test --workspace?".into(),
                            screen: vec![
                                "● Bash(cargo test --workspace)".into(),
                                "  Do you want to proceed?".into(),
                            ],
                            options: vec![
                                "Yes".into(),
                                "Yes, and don't ask again".into(),
                                "No, tell it what to do".into(),
                            ],
                            want: Some(1),
                            text: None,
                        };
                        let work = |secs| Step::Work {
                            secs,
                            lines: (0..20)
                                .map(|i| format!("● Edited src/part_{i}.rs"))
                                .collect(),
                        };
                        let plan = match n % 5 {
                            0 => vec![work(3.0), Step::Ask(ask), work(900.0)],
                            1 => vec![Step::Done {
                                msg: "All tests pass".into(),
                            }],
                            2 => vec![Step::Fail {
                                msg: "Build failed: E0308".into(),
                            }],
                            _ => vec![work(900.0)],
                        };
                        vec![AgentSpec {
                            app: "claude".into(),
                            title: format!("task {n}"),
                            plan,
                        }]
                    })
                    .collect(),
            })
            .collect(),
    };
    FleetSpec {
        hosts: hosts.iter().map(host).collect(),
    }
}

/// `YEBISU_UX_JOB`: which design, for how long, and where pictures go.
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
#[ignore = "UX lab"]
fn lab() {
    let job: Job = std::env::var("YEBISU_UX_JOB")
        .map(|text| serde_json::from_str(&text).unwrap_or_else(|e| panic!("job: {e}")))
        .unwrap_or_default();
    super::choose(&job.design).unwrap_or_else(|e| panic!("design: {e}"));
    let mut screen = Screen::boot(&sample(), job.device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs_f64(job.seconds));
    let mut shot = 0;
    let mut picture = |screen: &mut Screen| {
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let path = format!("{}/lab{shot}.png", job.out);
        picture.save(path).unwrap_or_else(|e| panic!("{e}"));
        shot += 1;
    };
    picture(&mut screen);
    for name in &job.taps {
        let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
        let Some(control) = look
            .controls
            .iter()
            .find(|c| c.name.starts_with(name.as_str()))
        else {
            let names: Vec<_> = look.controls.iter().map(|c| &c.name).collect();
            panic!("{name} is not on the screen: {names:?}");
        };
        screen
            .hands
            .tap(control.at.center(), Duration::from_millis(80));
        screen.hands.wait(Duration::from_millis(1500));
        picture(&mut screen);
    }
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    for text in &look.texts {
        println!(
            "{:?} {:.0}pt contrast {:.1} {:?}",
            text.text, text.font_size, text.contrast, text.bounds
        );
    }
    for control in &look.controls {
        println!("{} {:?}", control.name, control.at);
    }
    for entry in screen.world.log() {
        println!("{}", serde_json::to_string(&entry).unwrap_or_default());
    }
}
