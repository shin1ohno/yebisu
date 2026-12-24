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

#[test]
#[ignore = "UX lab"]
fn spike() {
    let out = std::env::var("YEBISU_UX_OUT").unwrap_or_else(|_| "/tmp".into());
    if let Ok(design) = std::env::var("YEBISU_UX_DESIGN") {
        let design = serde_json::from_str(&design).unwrap_or_else(|e| panic!("design: {e}"));
        crate::shell::design::choose(design);
    }
    let mut screen = Screen::boot(&sample(), Device::pro13()).unwrap_or_else(|e| panic!("{e}"));
    for i in 0..4 {
        screen.run_for(Duration::from_secs(2));
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        picture
            .save(format!("{out}/fleet{i}.png"))
            .unwrap_or_else(|e| panic!("{e}"));
        eprintln!(
            "t={:.2} events={}",
            screen.world.now(),
            screen.world.log().len()
        );
    }
}
