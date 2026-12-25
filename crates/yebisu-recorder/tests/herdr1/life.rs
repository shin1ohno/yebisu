//! Servers that restart or hand over, panes that move and end, and a recorder
//! that starts again.

use crate::{
    HOST,
    replay::{Memory, Player, gaps, record},
    server::{Server, sleep, text},
    settle, stop, watch,
};
use serde_json::json;
use std::path::Path;
use yebisu_recall::model::{Event, GapCause, Moment};
use yebisu_recorder::capture::Known;

fn numbers(memory: &Memory, name: &str, from: u32, to: u32) -> usize {
    let lines = Player::play(&memory.of(name)).everything();
    let numbers = lines.iter().filter_map(|line| line.parse::<u32>().ok());
    numbers.filter(|n| (from..=to).contains(n)).count()
}

fn shell(server: &Server, pane: &str) -> u64 {
    let info = server.call("pane.process_info", json!({"pane_id": pane}));
    info["process_info"]["shell_pid"].as_u64().unwrap_or(0)
}

#[test]
fn a_restarted_server_has_other_terminals() {
    let Some(mut server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("again");
    server.type_line(&pane, "seq 5000 5100");
    settle(&server, &memory, "again", &pane);
    server.end();
    sleep(800);
    server.boot();
    // Herdr restores its layout: the same pane id, another terminal.
    server.wait_for("the pane to come back", |server| {
        server
            .try_call("pane.list", &json!({}))
            .is_some_and(|list| list.to_string().contains(&pane))
    });
    server.wait_for("a prompt", |server| !server.screen(&pane).trim().is_empty());
    server.type_line(&pane, "seq 6000 6100");
    sleep(2500);
    let both = memory.all("again");
    assert_eq!(both.len(), 2, "one recording for each terminal");
    let [old, new] = &both[..] else { panic!("two") };
    let (last, before) = (&old[old.len() - 1].1, &old[old.len() - 2].1);
    assert!(matches!(last, Event::Ended { code: None, .. }), "{last:?}");
    assert!(
        matches!(before, Event::Gap(gap) if gap.lines.is_none()),
        "the end was not seen: {before:?}"
    );
    let text = Player::play(new).everything().join("\n");
    assert!(text.contains("6050") && !text.contains("5050"));
    assert_eq!(memory.lock().ended.len(), 1);
    stop(watch);
}

#[test]
fn a_handoff_goes_on_in_the_same_recording() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("over");
    let out = server.path("over.txt");
    server.type_line(&pane, "seq 100 400");
    settle(&server, &memory, "over", &pane);
    let before = shell(&server, &pane);
    let binary = std::env::var("YEBISU_HERDR1_TEST_BINARY").unwrap_or_default();
    let answer = server.try_call("server.live_handoff", &json!({"import_exe": binary}));
    eprintln!("handoff: {answer:?}");
    sleep(3000);
    if shell(&server, &pane) != before {
        eprintln!("skipped: this server did not hand over");
        return stop(watch);
    }
    server.run(&pane, &format!("stream over 3 {} 200", out.display()));
    server.wait_for("the end of the program", |server| {
        server.screen(&pane).contains("DONE ")
    });
    settle(&server, &memory, "over", &pane);
    assert_eq!(memory.all("over").len(), 1, "the program went on");
    let entries = memory.of("over");
    let judged = crate::oracle::Shown::read(&out).judge(&entries);
    eprintln!("{judged:?} {:?}", gaps(&entries));
    assert_eq!((judged.lost, judged.undeclared), (0, 0));
    let gaps = gaps(&entries);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].cause, GapCause::CoreRestarted);
    assert_eq!(
        gaps[0].lines,
        Some(0),
        "the end of the history was handed over too"
    );
    stop(watch);
}

#[test]
fn a_moved_pane_goes_on_and_a_closed_one_ends() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("from");
    let other = server.pane("to");
    server.type_line(&pane, "seq 7000 7100");
    settle(&server, &memory, "from", &pane);
    let tab = server.call("pane.get", json!({"pane_id": other}))["pane"]["tab_id"].clone();
    let moved = server.call(
        "pane.move",
        json!({"pane_id": pane, "focus": false,
               "destination": {"type": "tab", "tab_id": tab, "split": "right"}}),
    );
    let place = text(&moved["move_result"]["pane"]["pane_id"]);
    assert_ne!(place, pane);
    server.type_line(&place, "seq 8000 8100");
    sleep(2500);
    let both = memory.all("to");
    assert_eq!(both.len(), 2, "two panes, and no third recording");
    let entries = both
        .iter()
        .find(|entries| {
            Player::play(entries)
                .everything()
                .contains(&"7050".to_owned())
        })
        .unwrap_or_else(|| panic!("the moved pane"));
    assert_eq!(
        record(entries).map(|record| record.address.clone()),
        Some(place.clone())
    );
    let lines = Player::play(entries).everything();
    assert!(lines.contains(&"8050".to_owned()));
    assert_eq!(gaps(entries), []);

    server.type_line(&place, "exit");
    sleep(2000);
    assert_eq!(memory.lock().ended.len(), 1);
    let ended = memory.all("to").into_iter().find(|entries| {
        entries
            .iter()
            .any(|(_, event)| matches!(event, Event::Ended { .. }))
    });
    let ended = ended.unwrap_or_else(|| panic!("an end"));
    let tail = gaps(&ended);
    assert_eq!(tail.len(), 1, "what it said last was never read");
    assert_eq!(tail[0].lines, None);
    stop(watch);
}

/// What a store would know of a terminal after the recorder stopped.
fn known(memory: &Memory, name: &str) -> Memory {
    let next = Memory::default();
    let store = memory.lock();
    for (uid, entries) in &store.terminals {
        if record(entries).is_none_or(|record| record.session != name) {
            continue;
        }
        let player = Player::play(entries);
        let mut tail = player.lines();
        let from = tail.len().saturating_sub(140);
        next.lock().known.insert(
            *uid,
            Known {
                at: entries.last().map_or(Moment(0), |(at, _)| *at),
                tail: tail.split_off(from),
                cols: player.size().0,
                rows: player.size().1,
                ..Known::default()
            },
        );
    }
    drop(store);
    next
}

#[test]
fn a_recorder_that_starts_again_proves_what_it_missed() {
    let Some(server) = Server::start() else {
        return;
    };
    let first = Memory::default();
    let running = watch(&server, &first);
    let pane = server.pane("down");
    server.type_line(&pane, "seq 100 300");
    settle(&server, &first, "down", &pane);
    stop(running);

    // Written while nobody watched, and little enough to be there still.
    server.type_line(&pane, "seq 1000 1500");
    sleep(500);
    let second = known(&first, "down");
    let running = watch(&server, &second);
    settle(&server, &second, "down", &pane);
    let entries = second.of("down");
    let covered = gaps(&entries);
    assert_eq!(covered.len(), 1);
    assert_eq!(
        (covered[0].cause, covered[0].lines),
        (GapCause::RecorderDown, Some(0))
    );
    assert_eq!(numbers(&second, "down", 1000, 1500), 501);
    assert_eq!(
        numbers(&second, "down", 100, 300),
        0,
        "nothing is recorded twice"
    );
    stop(running);

    // More than the history holds: a gap whose size nobody knows.
    server.type_line(&pane, "seq 100000 160000");
    sleep(1500);
    let third = known(&second, "down");
    let running = watch(&server, &third);
    settle(&server, &third, "down", &pane);
    let lost = gaps(&third.of("down"));
    assert_eq!(
        (lost[0].cause, lost[0].lines),
        (GapCause::RecorderDown, None)
    );
    assert!(lost[0].from < lost[0].to);
    stop(running);
}

#[test]
fn events_that_are_not_kept_come_back_with_a_gap() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("full");
    server.type_line(&pane, "seq 100 200");
    settle(&server, &memory, "full", &pane);
    memory.lock().refuse = 1;
    server.type_line(&pane, "seq 1000 1400");
    sleep(1500);
    server.type_line(&pane, "seq 2000 2400");
    sleep(6500);
    settle(&server, &memory, "full", &pane);
    let entries = memory.of("full");
    let told = gaps(&entries);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (told[0].cause, told[0].lines),
        (GapCause::StorageFull, Some(0))
    );
    assert_eq!(numbers(&memory, "full", 1000, 2400), 802);
    stop(watch);
}

#[test]
fn the_recorder_starts_no_server_and_waits_for_one() {
    let Some(mut server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    server.kill();
    let watch = watch(&server, &memory);
    sleep(2500);
    assert!(
        !Path::new(&server.path("herdr/session.json")).exists()
            || memory.lock().terminals.is_empty()
    );
    assert!(
        server.try_call("ping", &json!({})).is_none(),
        "nobody started it"
    );
    server.boot();
    let pane = server.pane("late");
    server.type_line(&pane, "seq 1 50");
    settle(&server, &memory, "late", &pane);
    let uid = memory.lock().terminals.keys().next().copied();
    assert!(uid.is_some(), "{HOST}");
    stop(watch);
}
