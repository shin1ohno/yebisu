use super::*;
use std::collections::BTreeSet;

fn plan(text: &str) -> Result<Plan, Error> {
    let act = format!(r#"{{"do":"arrange","host":"h1",{text}}}"#);
    let act: Act = serde_json::from_str(&act).unwrap_or_else(|e| panic!("{act}: {e}"));
    Plan::of(&act).unwrap_or_else(|| panic!("{act:?} is an arrangement"))
}

#[test]
fn panes_are_numbered_from_the_front_to_the_last_space() {
    let plan = plan(r#""spaces":3,"tabs":2,"panes":2,"agents":5,"lines":7"#);
    let plan = plan.unwrap_or_else(|e| panic!("{e}"));
    let tabs: Vec<Vec<(&str, Vec<&str>)>> = plan
        .spaces
        .iter()
        .map(|space| {
            let tabs = space.tabs.iter();
            tabs.map(|tab| {
                (
                    tab.id.as_str(),
                    tab.panes.iter().map(String::as_str).collect(),
                )
            })
            .collect()
        })
        .collect();
    assert_eq!(
        tabs,
        [
            vec![("t1", vec!["p1", "p2"]), ("t2", vec!["p3"])],
            vec![("t3", vec!["p4"])],
            vec![("t4", vec!["p5"])],
        ]
    );
    let agents: Vec<&str> = plan
        .agents
        .iter()
        .map(|agent| agent.pane.as_str())
        .collect();
    assert_eq!(agents, ["p1", "p2", "p3", "p4", "p5"]);
    // Only what is in front at the start has the lines.
    let greetings = plan.greetings("h1b");
    let lines: Vec<(&str, u32)> = greetings
        .iter()
        .map(|(pane, g)| (pane.as_str(), g.lines))
        .collect();
    assert_eq!(
        lines,
        [("p1", 7), ("p2", 7), ("p3", 0), ("p4", 0), ("p5", 0)]
    );
    assert_eq!(greetings[1].1.marks, "【h1b/t1】 【h1b/p2】");
    assert_eq!(greetings[4].1.marks, "【h1b/t4】 【h1b/p5】");
}

#[test]
fn every_name_is_its_own() {
    let plan = plan(r#""spaces":6,"tabs":9,"agents":12"#).unwrap_or_else(|e| panic!("{e}"));
    let names: BTreeSet<&str> = (plan.spaces.iter().map(|space| space.name.as_str()))
        .chain(plan.agents.iter().map(|agent| agent.name.as_str()))
        .collect();
    assert_eq!(names.len(), 6 + 12);
}

#[test]
fn what_no_host_can_start_with_is_refused() {
    for (text, says) in [
        (r#""spaces":0"#, "1 to 6 spaces"),
        (r#""spaces":7"#, "1 to 6 spaces"),
        (r#""tabs":10"#, "1 to 9 tabs"),
        (r#""panes":5"#, "1 to 4 panes"),
        (r#""agents":2"#, "one in each pane"),
        (
            r#""spaces":6,"tabs":9,"panes":4,"agents":13"#,
            "at most 12 agents",
        ),
        (r#""lines":12001"#, "at most 12000 lines"),
    ] {
        let error = plan(text).err().map(|error| error.to_string());
        assert!(
            error.as_ref().is_some_and(|e| e.contains(says)),
            "{text}: {error:?}"
        );
    }
    assert!(plan(r#""spaces":6,"tabs":9,"panes":4,"agents":12,"lines":12000"#).is_ok());
}

#[test]
fn a_plan_gives_its_parts_the_names_of_the_gesture() {
    let act = |names: &str| {
        let text = format!(
            r#"{{"do":"arrange","host":"h1","spaces":2,"tabs":2,"panes":3,"names":{names}}}"#
        );
        let act = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        Plan::of(&act).unwrap_or_else(|| panic!("no plan"))
    };
    let plan = act(r#"{"s2":"プロ","t1":"mikan","p3":"mikan momo"}"#);
    let plan = plan.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plan.spaces[1].name, "プロ");
    assert_eq!(plan.spaces[0].name, "練習 1");
    assert_eq!(plan.spaces[0].tabs[0].name, "mikan");
    assert_eq!(plan.spaces[0].tabs[0].id, "t1");
    assert_eq!(
        plan.pane_names.get("p3").map(String::as_str),
        Some("mikan momo")
    );
    for unknown in [
        r#"{"s3":"x"}"#,
        r#"{"t9":"x"}"#,
        r#"{"p9":"x"}"#,
        r#"{"x":"x"}"#,
        r#"{"s0":"x"}"#,
    ] {
        assert!(act(unknown).is_err(), "{unknown}");
    }
}
