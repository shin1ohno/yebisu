//! Everything a program shows is recorded once and in order, or its absence is.

use crate::{
    assert_same_screen,
    oracle::{Judgement, Shown},
    replay::{Memory, Player, gaps},
    server::{Server, sleep},
    settle, stop, watch,
};
use serde_json::json;
use yebisu_recall::model::{Event, GapCause, PaintReason};

#[test]
fn twenty_panes_with_bursts_are_recorded_whole() {
    let Some(server) = Server::start() else {
        return;
    };
    let panes: Vec<(String, String)> = (0..20)
        .map(|at| {
            let name = format!("w{at}");
            let pane = server.pane(&name);
            (name, pane)
        })
        .collect();
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    sleep(1500);
    for (name, pane) in &panes {
        let out = server.path(&format!("{name}.txt"));
        server.run(pane, &format!("bursts {name} 12 {} 2", out.display()));
    }
    for (_, pane) in &panes {
        server.wait_for("the end of the bursts", |server| {
            server.screen(pane).contains("DONE")
        });
    }
    for (name, pane) in &panes {
        settle(&server, &memory, name, pane);
    }
    let mut all = Judgement::default();
    for (name, pane) in &panes {
        let entries = memory.of(name);
        let shown = Shown::read(&server.path(&format!("{name}.txt")));
        let judged = shown.judge(&entries);
        assert_eq!(judged.undeclared, 0, "{name}: {judged:?}");
        assert_eq!(judged.lost, 0, "{name}: {judged:?}");
        assert!(judged.in_order, "{name}");
        // They ran before the recorder: that is said, and nothing else.
        let causes: Vec<GapCause> = gaps(&entries).iter().map(|gap| gap.cause).collect();
        assert_eq!(causes, [GapCause::BeforeRecording], "{name}");
        assert_same_screen(&server, &memory, name, pane);
        all.add(&judged);
    }
    eprintln!("20 panes: {all:?}");
    stop(watch);
}

/// Waits for the end of a program that says DONE.
fn done(server: &Server, pane: &str) {
    server.wait_for("the end of the program", |server| {
        server.screen(pane).contains("DONE ")
    });
}

#[test]
fn a_flood_is_recorded_or_its_gap_is() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    for rate in [100, 1_000, 10_000, 30_000, 100_000] {
        let name = format!("r{rate}");
        let pane = server.pane(&name);
        sleep(700);
        let out = server.path(&format!("{name}.txt"));
        server.run(&pane, &format!("stream {name} 4 {} {rate}", out.display()));
        done(&server, &pane);
        settle(&server, &memory, &name, &pane);
        let entries = memory.of(&name);
        let judged = Shown::read(&out).judge(&entries);
        eprintln!("{rate} lines/s: {judged:?}");
        assert_eq!(judged.undeclared, 0, "{rate} lines/s");
        assert!(judged.in_order, "{rate} lines/s");
        assert_eq!(judged.twice, 0, "{rate} lines/s");
        // Faster ones outrun the history when the host is busy with other work.
        if rate <= 1_000 {
            assert_eq!(judged.lost, 0, "{rate} lines/s");
            // A pane that was born while it was watched has no gap at all.
            assert_eq!(gaps(&entries), [], "{rate} lines/s");
        }
        assert_same_screen(&server, &memory, &name, &pane);
        server.call(
            "workspace.close",
            json!({"workspace_id": pane.split(':').next()}),
        );
    }
    stop(watch);
}

#[test]
fn another_client_that_resizes_a_pane_costs_no_line() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("resize");
    let out = server.path("resize.txt");
    server.run(&pane, &format!("stream resize 8 {} 1000", out.display()));
    sleep(1500);
    for (cols, rows) in [(77, 20), (180, 55), (40, 40)] {
        let mut other = server.control(&pane, cols, rows);
        sleep(1200);
        drop(other.stdin.take());
        let _ = other.wait();
        sleep(400);
    }
    done(&server, &pane);
    settle(&server, &memory, "resize", &pane);
    let entries = memory.of("resize");
    let judged = Shown::read(&out).judge(&entries);
    let sizes: Vec<(u16, u16)> = entries
        .iter()
        .filter_map(|(_, event)| match event {
            Event::Size { cols, rows } => Some((*cols, *rows)),
            _ => None,
        })
        .collect();
    eprintln!("{judged:?} {sizes:?} {:?}", gaps(&entries));
    for size in [(77, 20), (180, 55), (40, 40)] {
        assert!(sizes.contains(&size), "{size:?} in {sizes:?}");
    }
    assert_eq!((judged.lost, judged.undeclared), (0, 0));
    assert_eq!(gaps(&entries), []);
    assert!(judged.in_order && judged.twice == 0);
    assert_same_screen(&server, &memory, "resize", &pane);
    stop(watch);
}

#[test]
fn a_full_screen_program_is_recorded_or_its_gap_is() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    for rate in [20, 100, 500, 2_000] {
        let name = format!("f{rate}");
        let pane = server.pane(&name);
        // Lines above it, so that entering and leaving the full screen has a
        // history to go away and come back.
        server.type_line(&pane, "seq 1000 1200");
        sleep(700);
        let out = server.path(&format!("{name}.txt"));
        server.run(&pane, &format!("full {name} 5 {} {rate}", out.display()));
        done(&server, &pane);
        settle(&server, &memory, &name, &pane);
        let entries = memory.of(&name);
        let judged = Shown::read(&out).judge(&entries);
        eprintln!("full screen, {rate} lines/s: {judged:?}");
        assert_eq!(judged.undeclared, 0, "{rate} lines/s");
        assert!(judged.in_order && judged.twice == 0, "{rate} lines/s");
        if rate == 20 {
            assert_eq!(judged.lost, 0);
            // On a busy host the first look finds the screen half full, and
            // cannot know that it was not full before.
            assert!(judged.gaps <= 1, "{:?}", gaps(&entries));
        }
        // The shell's own lines are on both sides of the program, once.
        let lines = Player::play(&entries).everything();
        let numbers: Vec<&String> = lines
            .iter()
            .filter(|line| line.len() == 4 && line.parse::<u32>().is_ok())
            .collect();
        assert_eq!(numbers.len(), 201, "{rate} lines/s");
        assert_same_screen(&server, &memory, &name, &pane);
    }
    stop(watch);
}

#[test]
fn a_cleared_history_is_a_gap_and_a_scrolled_window_is_not() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let watch = watch(&server, &memory);
    let pane = server.pane("clear");
    server.type_line(&pane, "seq 2000 2300");
    settle(&server, &memory, "clear", &pane);
    // The owner looks at older rows while the program goes on.
    server.call(
        "pane.scroll",
        json!({"pane_id": pane, "offset_from_bottom": 50}),
    );
    server.type_line(
        &pane,
        "for i in $(seq 3000 3100); do echo $i; sleep .01; done",
    );
    sleep(2500);
    let entries = memory.of("clear");
    assert_eq!(gaps(&entries), []);
    let lines = Player::play(&entries).everything();
    let count = |from: u32, to: u32| {
        let numbers = lines.iter().filter_map(|line| line.parse::<u32>().ok());
        numbers.filter(|n| (from..=to).contains(n)).count()
    };
    assert_eq!((count(2000, 2300), count(3000, 3100)), (301, 101));
    let shown = Player::play(&entries).screen();
    assert!(
        shown.contains(&"3100".to_owned()),
        "the end, not the window: {shown:?}"
    );
    server.call(
        "pane.scroll",
        json!({"pane_id": pane, "offset_from_bottom": 0}),
    );
    settle(&server, &memory, "clear", &pane);
    assert_eq!(gaps(&memory.of("clear")), []);

    // Somebody clears screen and history; what came before cannot be proven.
    server.type_line(&pane, "printf '\\033[H\\033[2J\\033[3J'; seq 4000 4200");
    sleep(1500);
    settle(&server, &memory, "clear", &pane);
    let causes: Vec<GapCause> = gaps(&memory.of("clear"))
        .iter()
        .map(|gap| gap.cause)
        .collect();
    assert_eq!(causes, [GapCause::FellBehind]);
    assert_same_screen(&server, &memory, "clear", &pane);
    stop(watch);
}

#[test]
fn a_changed_row_costs_a_row_and_a_new_screen_a_paint() {
    let Some(server) = Server::start() else {
        return;
    };
    let memory = Memory::default();
    let pane = server.pane("small");
    let watch = watch(&server, &memory);
    server.type_line(&pane, "clear; seq 1 35");
    settle(&server, &memory, "small", &pane);
    let before = memory.of("small").len();
    server.type_line(
        &pane,
        "for i in $(seq 1 30); do printf '\\r%s working' $i; sleep .1; done",
    );
    sleep(4000);
    let entries = memory.of("small").split_off(before);
    let sizes: Vec<usize> = entries
        .iter()
        .filter_map(|(_, event)| match event {
            Event::Output(bytes) => Some(bytes.len()),
            _ => None,
        })
        .collect();
    let paints = entries.iter().filter(|(_, event)| {
        matches!(
            event,
            Event::Paint {
                reason: PaintReason::Redrawn,
                ..
            }
        )
    });
    assert_eq!(paints.count(), 0);
    assert!(sizes.len() > 5, "{sizes:?}");
    let median = {
        let mut sizes = sizes.clone();
        sizes.sort_unstable();
        sizes[sizes.len() / 2]
    };
    assert!(median < 40, "a spinner costs its row: {sizes:?}");
    server.type_line(&pane, "clear; seq 101 135");
    settle(&server, &memory, "small", &pane);
    assert_same_screen(&server, &memory, "small", &pane);
    stop(watch);
}
