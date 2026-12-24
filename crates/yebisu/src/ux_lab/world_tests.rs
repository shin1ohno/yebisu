//! What a machine answers, as the app's client depends on it.
use super::*;
use crate::ux_lab::fleet::{Question, SpaceSpec, Step};
use base64::Engine as _;

fn fleet() -> FleetSpec {
    let agent = |title: &str| AgentSpec {
        app: "claude".into(),
        title: title.into(),
        plan: vec![
            Step::Work {
                secs: 0.2,
                lines: vec!["● one".into(), "● two".into()],
            },
            Step::Ask(Question {
                options: vec!["Yes".into(), "No".into()],
                want: Some(1),
                ..Question::default()
            }),
        ],
        size: Some((90, 30)),
        ..AgentSpec::default()
    };
    let space = SpaceSpec {
        name: "api".into(),
        folder: "/home/owner/src/api".into(),
        tabs: vec![vec![agent("first"), agent("second")], vec![agent("third")]],
    };
    let host = HostSpec {
        name: "mini".into(),
        spaces: vec![space],
        ..HostSpec::default()
    };
    FleetSpec { hosts: vec![host] }
}

fn call(world: &World, method: &str, params: &Value) -> Result<Value, Value> {
    world
        .with("mini", |machine, now| machine.call(method, params, now))
        .unwrap_or_else(|| panic!("no host"))
}

fn attach(world: &World, params: &Value) -> Result<(u64, Value, String), Value> {
    world.attach("mini", params)
}

#[test]
fn an_address_is_never_given_twice() {
    let world = World::new(&fleet());
    let run = |world: &World| {
        let made = call(world, "terminal.run", &json!({"cwd": "/tmp"}));
        made.map(|terminal| terminal["address"].clone())
    };
    assert_eq!(run(&world), Ok("t4".into()));
    let killed = call(&world, "terminal.kill", &json!({"terminal": "t2"}));
    assert_eq!(killed.map(|t| t["state"].clone()), Ok("finished".into()));
    assert_eq!(run(&world), Ok("t5".into()));
    let list = world.with("mini", |machine, _| machine.list());
    let addresses = list.into_iter().flatten().map(|t| t["address"].clone());
    assert_eq!(addresses.collect::<Vec<_>>(), ["t1", "t3", "t4", "t5"]);
}

#[test]
fn an_ended_terminal_is_finished_and_an_unknown_one_is_not_found() {
    let world = World::new(&fleet());
    let kind = |address: &str| {
        let refused = attach(
            &world,
            &json!({"terminal": address, "cols": 80, "rows": 24}),
        );
        refused.err().map(|error| error["data"]["kind"].clone())
    };
    assert_eq!(kind("t2"), None);
    let viewer = attach(&world, &json!({"terminal": "t2", "cols": 80, "rows": 24}));
    let viewer = viewer.map_or(0, |(viewer, _, _)| viewer);
    let _ = call(&world, "terminal.kill", &json!({"terminal": "t2"}));
    assert_eq!(kind("t2"), Some("finished".into()));
    assert_eq!(kind("t77"), Some("not_found".into()));
    // Its viewer is told as well.
    let output = world.with("mini", |machine, _| machine.output(viewer));
    assert_eq!(output, Some(None));
}

#[test]
fn only_the_active_viewer_sizes_a_terminal() {
    let world = World::new(&fleet());
    let size = |params: Value| {
        let terminal = attach(&world, &params).map(|(_, terminal, _)| terminal);
        terminal.map(|t| (t["cols"].as_u64(), t["rows"].as_u64()))
    };
    let observed = size(json!({"terminal": "t1", "cols": 40, "rows": 10, "observe": true}));
    assert_eq!(observed, Ok((Some(90), Some(30))));
    let active = attach(&world, &json!({"terminal": "t1", "cols": 124, "rows": 46}));
    let viewer = active.map_or(0, |(viewer, _, _)| viewer);
    let drawn = world.with("mini", |machine, _| {
        machine.resize("t1", (100, 20));
        machine.output(viewer)
    });
    // The program draws again for its new size.
    assert!(drawn.flatten().is_some_and(|text| text.contains("\x1b[2J")));
    let now = world.agent("mini", "t1", Agent::size);
    assert_eq!(now, Some((100, 20)));
}

#[test]
fn a_picture_has_as_many_bytes_as_were_sent() {
    let world = World::new(&fleet());
    for count in [300, 301, 302] {
        let data = base64::engine::general_purpose::STANDARD.encode(vec![7_u8; count]);
        let params = json!({"terminal": "t1", "name": "paste.png", "data": data});
        let put = call(&world, "terminal.put", &params);
        assert_eq!(put.map(|p| p["bytes"].as_u64()), Ok(Some(count as u64)));
    }
}

#[test]
fn the_log_is_in_the_order_of_the_plan_however_late_it_is_read() {
    let world = World::new(&fleet());
    std::thread::sleep(Duration::from_millis(300));
    let log = world.log();
    assert!(log.windows(2).all(|two| two[0].at <= two[1].at));
    let waits = |entry: &&Entry| {
        entry.what
            == Happened::Phase {
                phase: Phase::Waiting,
            }
    };
    let times: Vec<f64> = log.iter().filter(waits).map(|entry| entry.at).collect();
    assert_eq!(times, [0.2, 0.2, 0.2]);
}
