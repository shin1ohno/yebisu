//! Events applied to a snapshot are the list the core would answer; the
//! opt-in test asks a real core for both.
use super::super::fake_core::{FakeCore, NEVER, SOON, terminal};
use super::{Follow, Records};
use crate::core::space_fleet::Fleet;
use serde_json::{Value, json};
use sheprd_core_client::{
    Method,
    event::{self, Notice},
    frame::Kind,
    wire::{Run, Terminal},
};
use std::time::{Duration, Instant};

fn record(value: Value) -> Terminal {
    serde_json::from_value(value).unwrap_or_else(|e| panic!("record: {e}"))
}

fn notice(seq: u64, address: &str, kind: &str, data: Value) -> Notice {
    let line = json!({"method": "event", "params":
        {"seq": seq, "terminal": address, "type": kind, "data": data}});
    event::parse(line.to_string().as_bytes())
        .unwrap_or_else(|e| panic!("{kind}: {e}"))
        .unwrap_or_else(|| panic!("{kind}: no notice"))
}

fn addresses(records: &Records) -> Vec<&str> {
    let terminals = records.terminals().iter();
    terminals
        .map(|terminal| terminal.address.as_str())
        .collect()
}

fn finished(address: &str) -> Value {
    json!({"address": address, "state": "finished"})
}

#[test]
fn each_event_changes_its_record_and_keeps_the_order() {
    let snapshot = ["t9", "t10", "t11"].map(|address| record(terminal(address)));
    let mut records = Records::new(snapshot.to_vec(), 4);
    let mut seq = 4;
    let mut take = |records: &mut Records, address: &str, kind: &str, data: Value| {
        seq += 1;
        records.take(notice(seq, address, kind, data));
    };
    let vim = json!({"argv": ["vim"], "cwd": "/", "name": "vim", "pid": 7});
    take(&mut records, "t10", "foreground", vim);
    take(&mut records, "t10", "title", json!({"title": "notes"}));
    take(&mut records, "t10", "size", json!({"cols": 7, "rows": 3}));
    take(&mut records, "t10", "keep", json!({"keep": true}));
    take(&mut records, "t10", "labels", json!({"labels": {"a": "b"}}));
    let status = json!({"reported": true, "status": {"app": "claude", "state": "working"}});
    take(&mut records, "t10", "status", status);
    take(&mut records, "t12", "created", terminal("t12"));
    assert_eq!(addresses(&records), ["t9", "t10", "t11", "t12"]);
    let changed = &records.terminals()[1];
    assert_eq!(
        changed.foreground.as_ref().map(|f| f.name.as_str()),
        Some("vim")
    );
    assert_eq!(changed.title.as_deref(), Some("notes"));
    assert_eq!((changed.cols, changed.rows, changed.keep), (7, 3, true));
    assert_eq!(changed.labels.get("a").map(String::as_str), Some("b"));
    assert_eq!(
        changed.status.as_ref().map(|s| s.app.as_str()),
        Some("claude")
    );

    // A kept terminal outlives its program, and may be started again.
    take(&mut records, "t10", "lost", json!({"reason": "killed"}));
    let lost = &records.terminals()[1];
    assert_eq!((lost.pid, &lost.foreground), (None, &None));
    assert_eq!(lost.reason.as_deref(), Some("killed"));
    take(&mut records, "t10", "restarted", terminal("t10"));
    assert_eq!(records.terminals()[1], record(terminal("t10")));

    take(&mut records, "t9", "finished", json!({"exit_code": 0}));
    take(&mut records, "t9", "removed", json!({}));
    take(&mut records, "t9", "title", json!({"title": "late"}));
    take(&mut records, "t11", "a kind of the future", json!({}));
    assert_eq!(addresses(&records), ["t10", "t11", "t12"]);
}

#[test]
fn a_snapshot_is_never_undone_by_the_events_before_it() {
    let mut records = Records::new(vec![record(terminal("t1")), record(finished("t2"))], 9);
    assert_eq!(
        addresses(&records),
        ["t1"],
        "a finished terminal is not listed"
    );
    records.take(notice(9, "t1", "finished", json!({})));
    assert_eq!(addresses(&records), ["t1"]);
    let missed = json!({"method": "missed", "params":
        {"seq": 20, "terminals": [terminal("t3"), finished("t1")]}});
    let missed = event::parse(missed.to_string().as_bytes());
    records.take(missed.ok().flatten().unwrap_or_else(|| panic!("missed")));
    assert_eq!(addresses(&records), ["t3"]);
    records.take(notice(20, "t3", "removed", json!({})));
    assert_eq!(addresses(&records), ["t3"]);
    records.take(notice(21, "t3", "removed", json!({})));
    assert!(records.terminals().is_empty());
}

#[test]
fn following_sleeps_until_an_event_and_ends_with_the_link() {
    let (backend, core) = FakeCore::start(NEVER);
    let mut follow = Follow::start(&backend).unwrap_or_else(|e| panic!("{e}"));
    let _ = core.request(Method::EventsSubscribe);
    let channel = core.channel();
    std::thread::scope(|scope| {
        let wait = scope.spawn(|| {
            let waited = follow.wait().is_ok();
            (waited, Instant::now(), follow)
        });
        std::thread::sleep(Duration::from_millis(50));
        let sent = Instant::now();
        core.event(channel, 1, "t1", "title", json!({"title": "x"}));
        let (waited, at, mut follow) = wait.join().unwrap_or_else(|_| panic!("wait"));
        assert!(waited && at > sent && at.duration_since(sent) < Duration::from_secs(2));
        assert_eq!(follow.terminals()[0].title.as_deref(), Some("x"));
        core.send(channel, Kind::Close, b"");
        assert!(follow.wait().is_err());
    });
}

/// `terminal.list`, and what a subscription made before everything happened
/// says, on a real core: the same terminals, fields and order.
#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn a_real_cores_events_say_what_its_list_says() {
    const SPACE: &str = "test-records";
    let mut fleet = Fleet::start();
    fleet.add(SPACE);
    let (events, other) = (fleet.bridge(SPACE), fleet.bridge(SPACE));
    let mut follow = Follow::start(&events).unwrap_or_else(|e| panic!("{e}"));
    let run = |argv: &[&str], keep| {
        let argv = argv.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        let run = Run {
            argv: &argv,
            keep,
            ..Run::default()
        };
        other.run(&run).unwrap_or_else(|e| panic!("{e}")).address
    };
    let first = (0..12)
        .map(|_| run(&["sleep", "600"], false))
        .collect::<Vec<_>>();
    let shell = run(&["sh"], true);
    let _exits = run(&["true"], false);
    fleet.kill_elsewhere(SPACE, &first[2]);
    fleet.send_elsewhere(SPACE, &shell, "cd / && printf '\\033]0;named\\007'");
    let label = fleet
        .command(SPACE)
        .args(["label", &first[4], "k=v"])
        .output();
    assert!(label.is_ok_and(|output| output.status.success()));
    std::thread::sleep(Duration::from_millis(700));
    fleet.send_elsewhere(SPACE, &shell, "sleep 500");
    let _after = run(&["sleep", "600"], false);
    let deadline = Instant::now() + SOON;
    loop {
        follow.wait().unwrap_or_else(|e| panic!("{e}"));
        let listed = other
            .list(false)
            .unwrap_or_else(|e| panic!("{e}"))
            .terminals;
        let named = |terminal: &Terminal| {
            terminal.title.as_deref() == Some("named")
                && terminal
                    .foreground
                    .as_ref()
                    .is_some_and(|f| f.name == "sleep")
        };
        if follow.terminals() == listed && listed.iter().any(named) {
            assert_eq!(listed.len(), 13);
            return;
        }
        assert!(
            Instant::now() < deadline,
            "events: {:#?}\nlist: {listed:#?}",
            follow.terminals()
        );
    }
}
