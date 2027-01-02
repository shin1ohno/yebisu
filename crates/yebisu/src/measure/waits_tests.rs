//! Since when an agent waits, from events and from lists, and how well that
//! is known.
use super::*;
use crate::measure::line::Head;
use sheprd_core_client::event::Event;
use std::path::PathBuf;

/// The number of an agent and whether it waits.
fn number(recorder: &Recorder, host: &str, address: &str) -> Option<(u32, bool)> {
    let known = recorder.agent(host, "default", address);
    known.map(|(number, wait)| (number, wait.is_some()))
}

/// A recorder whose file nobody reads: the lines are read where they begin.
fn recorder(name: &str) -> (Recorder, PathBuf) {
    let root = crate::measure::reading::directory(name);
    let recorder = Recorder::default();
    recorder.write_to(root.clone());
    begin(&recorder);
    (recorder, root)
}

fn begin(recorder: &Recorder) {
    let head = Head {
        begin: now(),
        pressed: true,
        new: false,
        device: None,
        front: true,
    };
    recorder.begin(head).unwrap_or_else(|e| panic!("{e}"));
}

fn terminal(address: &str, state: &str) -> Terminal {
    serde_json::from_value(serde_json::json!({
        "address": address, "state": "live", "status": {"state": state},
    }))
    .unwrap_or_else(|e| panic!("{e}"))
}

fn event(address: &str, state: &str) -> Notice {
    let status = terminal(address, state).status;
    let change = TerminalChange::Status {
        reported: true,
        status,
    };
    Notice::Event(Event {
        change,
        seq: 1,
        terminal: address.to_owned(),
    })
}

/// The lines so far, without what does not matter here.
fn told(recorder: &Recorder, root: &std::path::Path) -> Vec<serde_json::Value> {
    recorder.end();
    let lines = crate::measure::reading::lines(root);
    let of = |line: &serde_json::Value| line["e"] == "asks" || line["e"] == "stops";
    lines.into_iter().filter(of).collect()
}

fn words(lines: &[serde_json::Value]) -> Vec<String> {
    let word = |line: &serde_json::Value| {
        let after = line.get("after").map_or("at", |after| match after {
            serde_json::Value::Null => "before",
            _ => "after",
        });
        let after = if line["back"] == true { "back" } else { after };
        let after = if line["away"] == true { "away" } else { after };
        format!(
            "{} {} {after}",
            line["e"].as_str().unwrap_or("?"),
            line["a"]
        )
    };
    lines.iter().map(word).collect()
}

#[test]
fn an_event_tells_the_moment_and_the_list_after_it_nothing_new() {
    let (recorder, root) = recorder("waits-event");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    watch.connected("one");
    watch.listed(watch.asks(), &[terminal("t1", "working")]);
    watch.heard(&[event("t1", "blocked")]);
    watch.listed(watch.asks(), &[terminal("t1", "blocked")]);
    watch.heard(&[event("t1", "blocked")]);
    watch.heard(&[event("t1", "working")]);
    watch.listed(watch.asks(), &[terminal("t1", "working")]);
    assert_eq!(words(&told(&recorder, &root)), ["asks 1 at", "stops 1 at"]);
}

/// The answer to a list that was asked for before an event says what was true
/// before it. Believed, the agent would stop and ask again a second later.
#[test]
fn a_list_from_before_an_event_is_not_believed() {
    let (recorder, root) = recorder("waits-stale");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    watch.listed(watch.asks(), &[terminal("t1", "working")]);
    let asked = watch.asks();
    watch.heard(&[event("t1", "blocked")]);
    watch.listed(asked, &[terminal("t1", "working")]);
    let asked = watch.asks();
    watch.heard(&[event("t1", "working")]);
    watch.listed(asked, &[terminal("t1", "blocked")]);
    assert_eq!(words(&told(&recorder, &root)), ["asks 1 at", "stops 1 at"]);
}

#[test]
fn a_list_alone_says_since_when_it_may_be_so() {
    let (recorder, root) = recorder("waits-list");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    let wait = || std::thread::sleep(std::time::Duration::from_millis(40));
    watch.listed(
        watch.asks(),
        &[terminal("t1", "blocked"), terminal("t2", "idle")],
    );
    wait();
    let second = watch.asks();
    watch.listed(second, &[terminal("t1", "blocked"), terminal("t2", "idle")]);
    wait();
    watch.listed(
        watch.asks(),
        &[terminal("t1", "idle"), terminal("t2", "blocked")],
    );
    let told = told(&recorder, &root);
    let expected = ["asks 1 before", "stops 1 after", "asks 2 after"];
    assert_eq!(words(&told), expected);
    for line in &told[1..] {
        let number = |name: &str| line[name].as_i64().unwrap_or_else(|| panic!("{line}"));
        // The list before it was asked for 40 ms earlier and said otherwise.
        assert!(number("t") - number("after") >= 39, "{line}");
        assert!(number("t") - number("after") < 2_000, "{line}");
    }
}

/// Whatever was held up while the app slept comes at once when it wakes.
#[test]
fn an_event_after_a_silence_is_told_with_the_silence() {
    let (recorder, root) = recorder("waits-silent");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    watch.says(now() - 10_000, BTreeMap::from([("t1", false)]));
    watch.heard(&[event("t1", "blocked")]);
    let told = told(&recorder, &root);
    assert_eq!(words(&told), ["asks 1 after"]);
}

#[test]
fn a_terminal_that_ends_waits_no_more_and_another_run_has_other_agents() {
    let (recorder, root) = recorder("waits-gone");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    watch.connected("one");
    let both = [terminal("t1", "blocked"), terminal("t2", "blocked")];
    watch.listed(watch.asks(), &both);
    watch.heard(&[Notice::Event(Event {
        change: TerminalChange::Removed,
        seq: 2,
        terminal: "t1".into(),
    })]);
    std::thread::sleep(std::time::Duration::from_millis(5));
    watch.listed(watch.asks(), &[]);
    assert_eq!(number(&recorder, "studio", "t2"), None);
    // The host started again: its t1 is another agent.
    watch.listed(watch.asks(), &[terminal("t1", "idle")]);
    watch.connected("two");
    watch.listed(watch.asks(), &[terminal("t1", "blocked")]);
    let told = told(&recorder, &root);
    let gone: Vec<_> = told.iter().filter(|line| line["gone"] == true).collect();
    assert_eq!(gone.len(), 2, "{told:?}");
    assert_eq!(told.last().map(|line| line["a"].clone()), Some(4.into()));
}

/// Nobody can answer an agent of a host that is not connected: it stops to
/// wait with the last list, and asks again when the host is back.
#[test]
fn a_connection_that_ends_takes_the_waiting_with_it() {
    let (recorder, root) = recorder("waits-lost");
    let wait = || std::thread::sleep(std::time::Duration::from_millis(30));
    let watch = Watch::new(recorder.clone(), "studio", "default");
    watch.connected("one");
    let before = ["blocked", "blocked", "idle"];
    let after = ["blocked", "idle", "blocked"];
    let list = |states: [&str; 3]| {
        let states = ["t1", "t2", "t3"].into_iter().zip(states);
        states
            .map(|(address, state)| terminal(address, state))
            .collect::<Vec<_>>()
    };
    watch.listed(watch.asks(), &list(["idle", "idle", "idle"]));
    wait();
    let last = watch.asks();
    watch.listed(last, &list(before));
    wait();
    // Later than the last list, so it is known to have waited until then.
    watch.heard(&[event("t1", "working"), event("t1", "blocked")]);
    let begun = now();
    wait();
    // A list was under way, and it comes too late.
    let late = watch.asks();
    watch.lost();
    watch.lost();
    watch.listed(late, &list(before));
    watch.heard(&[event("t3", "blocked")]);
    assert_eq!(number(&recorder, "studio", "t1"), Some((1, false)));
    assert!(recorder.waiting().is_empty());
    wait();
    let again = Watch::new(recorder.clone(), "studio", "default");
    again.connected("one");
    again.listed(again.asks(), &list(after));
    let last = last.unwrap_or_else(|| panic!("nobody measures"));
    let begin = recorder.state().begin;
    let told = told(&recorder, &root);
    let expected = [
        "asks 1 after",
        "asks 2 after",
        "stops 1 at",
        "asks 1 at",
        "stops 1 away",
        "stops 2 away",
        "asks 1 back",
        "asks 3 back",
    ];
    assert_eq!(words(&told), expected);
    let until = |line: &serde_json::Value| line["after"].as_i64().map(|after| begin + after);
    assert!(
        until(&told[4]).is_some_and(|until| (begun - 2..=begun).contains(&until)),
        "{told:?}"
    );
    // Since the last list it was a wait that no list told the end of.
    assert!(
        until(&told[5]).is_some_and(|until| until >= last),
        "{told:?}"
    );
}

/// Another connection of the same host can stand before the old one ends, and
/// then nothing was lost; another run of the host has other agents.
#[test]
fn a_connection_that_was_replaced_loses_nothing() {
    let (recorder, root) = recorder("waits-replaced");
    let old = Watch::new(recorder.clone(), "studio", "default");
    old.connected("one");
    old.listed(old.asks(), &[terminal("t1", "blocked")]);
    let new = Watch::new(recorder.clone(), "studio", "default");
    new.connected("one");
    old.lost();
    new.listed(new.asks(), &[terminal("t1", "blocked")]);
    let third = Watch::new(recorder.clone(), "studio", "default");
    third.connected("two");
    third.listed(third.asks(), &[terminal("t1", "blocked")]);
    let expected = ["asks 1 before", "stops 1 away", "asks 2 back"];
    assert_eq!(words(&told(&recorder, &root)), expected);
}

/// A host of Herdr 1 has no connection that tells of its end: it is looked at.
#[test]
fn a_host_that_is_only_looked_at_can_be_lost() {
    let (recorder, root) = recorder("waits-looked-at");
    let look = |waits: bool| {
        let watch = Watch::looking(recorder.clone(), "box", "first");
        watch.connected("boot");
        watch.says(now(), BTreeMap::from([("p1", waits)]));
        recorder.lost_but(&BTreeSet::from(["box"]), "first");
        std::thread::sleep(std::time::Duration::from_millis(3));
    };
    let other = Watch::new(recorder.clone(), "studio", "default");
    other.connected("one");
    other.listed(other.asks(), &[terminal("t1", "blocked")]);
    look(false);
    look(true);
    recorder.lost_but(&BTreeSet::new(), "first");
    recorder.lost_but(&BTreeSet::new(), "first");
    look(true);
    let expected = [
        "asks 1 before",
        "asks 2 after",
        "stops 2 away",
        "asks 2 back",
    ];
    assert_eq!(words(&told(&recorder, &root)), expected);
}

/// A viewer has the status of the agent it shows: one agent waits, not two.
#[test]
fn a_terminal_that_shows_another_is_not_counted() {
    let (recorder, root) = recorder("waits-viewer");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    let mut viewer = terminal("t2", "blocked");
    viewer.foreground = serde_json::from_value(serde_json::json!({
        "pid": 1, "argv": ["hc", "attach", "t1"], "name": "hc", "cwd": "/",
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    let list = [terminal("t1", "blocked"), viewer];
    assert_eq!(crate::core::attach::views(&list).len(), 1);
    watch.listed(watch.asks(), &list);
    watch.heard(&[event("t1", "working"), event("t2", "working")]);
    watch.heard(&[event("t2", "blocked"), event("t1", "blocked")]);
    let expected = ["asks 1 before", "stops 1 at", "asks 1 at"];
    assert_eq!(words(&told(&recorder, &root)), expected);
}

/// A host lists the agents of a machine it added, and that machine is a host
/// here as well.
#[test]
fn an_agent_that_two_hosts_list_waits_once() {
    let (recorder, root) = recorder("waits-twin");
    let box_ = Watch::new(recorder.clone(), "box", "default");
    let studio = Watch::new(recorder.clone(), "studio", "default");
    let with = |address: &str, pid: i32| {
        let mut terminal = terminal(address, "blocked");
        terminal.pid = Some(pid);
        terminal
    };
    box_.listed(box_.asks(), &[with("t7", 41)]);
    // Another agent with the same address on a machine nobody is connected to.
    studio.listed(studio.asks(), &[with("box/t7", 41), with("far/t7", 42)]);
    studio.heard(&[event("box/t7", "working"), event("far/t7", "working")]);
    box_.heard(&[event("t7", "working")]);
    let expected = ["asks 1 before", "asks 2 before", "stops 2 at", "stops 1 at"];
    assert_eq!(words(&told(&recorder, &root)), expected);
}

#[test]
fn nothing_is_kept_while_nobody_measures() {
    let recorder = Recorder::default();
    let watch = Watch::new(recorder.clone(), "studio", "default");
    assert_eq!(watch.asks(), None);
    watch.listed(watch.asks(), &[terminal("t1", "blocked")]);
    watch.heard(&[event("t1", "blocked")]);
    assert_eq!(number(&recorder, "studio", "t1"), None);
    assert!(recorder.waiting().is_empty());
    // And a connection that belongs to no recorder is none of its business.
    Watch::default().heard(&[event("t1", "blocked")]);
}

#[test]
fn the_numbers_of_the_agents_are_new_in_every_file() {
    let (recorder, _) = recorder("waits-numbers");
    let watch = Watch::new(recorder.clone(), "studio", "default");
    let other = Watch::new(recorder.clone(), "mini", "default");
    watch.listed(watch.asks(), &[terminal("t7", "idle")]);
    other.listed(other.asks(), &[terminal("t7", "idle")]);
    assert_eq!(number(&recorder, "studio", "t7"), Some((1, false)));
    assert_eq!(number(&recorder, "mini", "t7"), Some((2, false)));
    begin(&recorder);
    assert_eq!(number(&recorder, "studio", "t7"), None);
    other.listed(other.asks(), &[terminal("t7", "blocked")]);
    watch.listed(watch.asks(), &[terminal("t7", "idle")]);
    assert_eq!(number(&recorder, "mini", "t7"), Some((1, true)));
    assert_eq!(number(&recorder, "studio", "t7"), Some((2, false)));
}
