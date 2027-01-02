//! A picture is pasted, a word is typed behind it, and before the picture is
//! ready the terminal is left: for another host, pane, tab or space, for the
//! Hosts sheet, or because the link ends (docs/device-check.md, P8 step 6 and
//! SH1-154 step 4). Neither the picture, its path nor the word may reach any
//! terminal, and the next paste works. Every switch is the app's own control,
//! and what arrived is read at the hosts.
pub(crate) mod rig;

use gpui::{EntityInputHandler, TestAppContext};
use rig::{OLD, OLD_PATH, Rig, image, large, path, png};
use serde_json::json;
use sheprd_commands::Command;
use std::sync::atomic::Ordering;

const WORD: &str = "held-abc";
/// The connections of a row: the other host's and the one it starts on.
const B: usize = 0;
const A: usize = 1;

#[derive(Clone, Copy)]
enum Act {
    Click(&'static str),
    /// A row of the ... menu.
    Menu(&'static str),
    /// A command of the palette and the keyboard.
    Run(Command),
}

/// An action and the terminal it shows: the connection and its address. A
/// sheet shows none.
type Step = (Act, Option<(usize, &'static str)>);

/// A way to leave the terminal during the paste, and the terminals that are
/// looked at afterwards: each gets a fresh paste of its own.
struct Way {
    name: &'static str,
    /// The items about the paste, and about the word typed behind it.
    paste: &'static [&'static str],
    typing: &'static [&'static str],
    go: &'static [Step],
    after: &'static [Step],
}

const SPACE_A: &str = "sidebar-core-space-a-default\0sp00000000000000000000000000000015";
const SPACE_A2: &str = "sidebar-core-space-a-default\0sp00000000000000000000000000000016";
const SPACE_B: &str = "sidebar-core-space-b-default\0sp00000000000000000000000000000015";

const HOSTS: Step = (Act::Click("shell-footer-hosts"), None);

const HERDR1: &[Way] = {
    const P1: Option<(usize, &str)> = Some((A, "w1:p1"));
    const TO_B: Step = (Act::Click("sidebar-space-b-w1"), Some((B, "w1:p1")));
    const TO_A: Step = (Act::Click("sidebar-space-a-w1"), P1);
    const TO_P3: Step = (Act::Run(Command::NextPane), Some((A, "w1:p3")));
    const FROM_P3: Step = (Act::Run(Command::NextPane), P1);
    const TO_P2: Step = (Act::Click("sidebar-agent-a-w2:p2"), Some((A, "w2:p2")));
    const TO_P1: Step = (Act::Click("sidebar-agent-a-w1:p1"), P1);
    const CLOSE: Step = (Act::Click("hosts-close"), P1);
    const HOST: [&[&str]; 2] = [&["dc-log-p8/p8-6.1"], &["dc-log-p8/p8-6.2"]];
    const PANE: [&[&str]; 2] = [&["dc-log-p8/p8-6.3"], &["dc-log-p8/p8-6.4"]];
    const SHEET: [&[&str]; 2] = [&["dc-log-p8/p8-6.5"], &["dc-log-p8/p8-6.6"]];
    &[
        way("another host", HOST, &[TO_B], &[TO_A]),
        way("another host and back", HOST, &[TO_B, TO_A], &[TO_B]),
        way("the other pane of the tab", PANE, &[TO_P3], &[FROM_P3]),
        way("the other pane and back", PANE, &[TO_P3, FROM_P3], &[TO_P3]),
        way("a pane of another space", PANE, &[TO_P2], &[TO_P1]),
        way("that pane and back", PANE, &[TO_P2, TO_P1], &[TO_P2]),
        way("Hosts stays open", SHEET, &[HOSTS], &[CLOSE]),
        way("Hosts opened and closed", SHEET, &[HOSTS, CLOSE], &[]),
        way(
            "Hosts, then another host",
            SHEET,
            &[HOSTS, CLOSE, TO_B],
            &[TO_A],
        ),
    ]
};

const HERDR2: &[Way] = {
    const T1: Option<(usize, &str)> = Some((A, "t1"));
    const TO_B: Step = (Act::Click(SPACE_B), Some((B, "t1")));
    const TO_A: Step = (Act::Click(SPACE_A), T1);
    const PANE_2: Step = (Act::Menu("shell-overflow-item-Pane 2"), Some((A, "t2")));
    const NEXT: Step = (Act::Run(Command::NextPane), Some((A, "t2")));
    const PANE_1: Step = (Act::Menu("shell-overflow-item-Pane 1"), T1);
    const TAB_2: Step = (Act::Click("shell-tab-body-1"), Some((A, "t3")));
    const TAB_1: Step = (Act::Click("shell-tab-body-0"), T1);
    const SPACE_2: Step = (Act::Click(SPACE_A2), Some((A, "t30")));
    const CLOSE: Step = (Act::Click("hosts-close"), T1);
    const HOST: [&[&str]; 2] = [
        &["dc-log-p8/p8-6.1", "dc-p11-154/154-4.3"],
        &["dc-log-p8/p8-6.2"],
    ];
    const PANE: [&[&str]; 2] = [
        &["dc-log-p8/p8-6.3", "dc-p11-154/154-4.2"],
        &["dc-log-p8/p8-6.4"],
    ];
    const TERMINAL: [&[&str]; 2] = [&["dc-p11-154/154-4.1"], &["dc-p11-154/154-4.1"]];
    const SHEET: [&[&str]; 2] = [&["dc-log-p8/p8-6.5"], &["dc-log-p8/p8-6.6"]];
    &[
        way("another host", HOST, &[TO_B], &[TO_A]),
        way("another host and back", HOST, &[TO_B, TO_A], &[TO_B]),
        way("Pane 2 of the menu", PANE, &[PANE_2], &[PANE_1]),
        way("Pane 2 and back", PANE, &[PANE_2, PANE_1], &[PANE_2]),
        way("the next pane", PANE, &[NEXT], &[PANE_1]),
        way("another tab", TERMINAL, &[TAB_2], &[TAB_1]),
        way("another tab and back", TERMINAL, &[TAB_2, TAB_1], &[TAB_2]),
        way("another space", TERMINAL, &[SPACE_2], &[TO_A]),
        way(
            "another space and back",
            TERMINAL,
            &[SPACE_2, TO_A],
            &[SPACE_2],
        ),
        way("Hosts stays open", SHEET, &[HOSTS], &[CLOSE]),
        way("Hosts opened and closed", SHEET, &[HOSTS, CLOSE], &[]),
        way(
            "Hosts, then another host",
            SHEET,
            &[HOSTS, CLOSE, TO_B],
            &[TO_A],
        ),
    ]
};

/// From a Herdr 1 host to one that is a Herdr 2, and the other way round.
const TO_HERDR2: &[Way] = {
    const TO_B: Step = (Act::Click(SPACE_B), Some((B, "t1")));
    const TO_A: Step = (Act::Click("sidebar-space-a-w1"), Some((A, "w1:p1")));
    const HOST: [&[&str]; 2] = [&["dc-log-p8/p8-6.1"], &["dc-log-p8/p8-6.2"]];
    &[
        way("a Herdr 2 host", HOST, &[TO_B], &[TO_A]),
        way("a Herdr 2 host and back", HOST, &[TO_B, TO_A], &[TO_B]),
    ]
};

const TO_HERDR1: &[Way] = {
    const TO_B: Step = (Act::Click("sidebar-space-b-w1"), Some((B, "w1:p1")));
    const TO_A: Step = (Act::Click(SPACE_A), Some((A, "t1")));
    const HOST: [&[&str]; 2] = [
        &["dc-log-p8/p8-6.1", "dc-p11-154/154-4.3"],
        &["dc-log-p8/p8-6.2"],
    ];
    &[
        way("a Herdr 1 host", HOST, &[TO_B], &[TO_A]),
        way("a Herdr 1 host and back", HOST, &[TO_B, TO_A], &[TO_B]),
    ]
};

const fn way(
    name: &'static str,
    [paste, typing]: [&'static [&'static str]; 2],
    go: &'static [Step],
    after: &'static [Step],
) -> Way {
    Way {
        name,
        paste,
        typing,
        go,
        after,
    }
}

/// What is wrong, by item, over a whole table.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    fn check(&mut self, items: &[&str], row: &str, holds: bool, wrong: &str) {
        if !holds {
            self.0
                .push(format!("{} [{row}]: {wrong}", items.join(", ")));
        }
    }

    #[track_caller]
    fn done(self) {
        assert!(self.0.is_empty(), "\n{}", self.0.join("\n"));
    }
}

/// A paste that is not finished: held once the picture is prepared, or, on
/// Herdr 2, with the picture sent and the host's answer held back.
struct Pending {
    gate: Option<crate::handoff::PublicationControl>,
    serial: u64,
}

fn first(core: bool) -> &'static str {
    if core { "t1" } else { "w1:p1" }
}

/// Starts the paste on host a and types the word behind it. `expected` gets
/// what the host has by then.
fn start(rig: &mut Rig, upload: bool, expected: &mut [Vec<String>]) -> Pending {
    let gate = (!upload).then(|| rig.hold_preparation());
    if upload {
        let mut state = rig.connections[A].probe().lock();
        state.replies.push_back(None);
    }
    rig.copy(vec![image(png(OLD))]);
    rig.menu("shell-overflow-item-Paste image");
    rig.commit(WORD);
    let held = rig.view.read_with(rig.cx, |this, _| {
        (this.handoff.preparing, this.handoff.held.len())
    });
    assert_eq!(
        held,
        (true, 1),
        "{}: the word waits behind the paste",
        rig.row
    );
    if let Some(gate) = &gate {
        assert!(gate.entered(), "{}: the picture is not prepared", rig.row);
    } else {
        let probe = rig.connections[A].probe().clone();
        rig.wait("the picture is not sent", |_| probe.lock().puts.len() == 1);
        expected[A].push(format!("t1 picture Ok(Png) {}x{}", OLD.0, OLD.1));
    }
    assert_eq!(rig.connections[A].received(), expected[A], "{}", rig.row);
    Pending {
        gate,
        serial: rig.serial(),
    }
}

/// Lets the picture go on: it is prepared, or the host answers with its path.
fn finish(rig: &mut Rig, pending: Pending, answer: bool) {
    if let Some(gate) = pending.gate {
        gate.release();
    } else if answer {
        let probe = rig.connections[A].probe().clone();
        let bytes = png(OLD).len();
        let reply = json!({"path": OLD_PATH, "bytes": bytes});
        probe.lock().releases.push((0, reply));
        rig.wait("the host does not answer", |_| {
            probe.replies_written.load(Ordering::Acquire) == 1
        });
    }
    rig.worker_ends();
}

fn act(rig: &mut Rig, act: Act) {
    match act {
        Act::Click(selector) => rig.click(selector),
        Act::Menu(item) => rig.menu(item),
        Act::Run(command) => {
            rig.view.update(rig.cx, |this, _| {
                this.run_action(command)
                    .unwrap_or_else(|e| panic!("{command:?}: {e}"));
            });
            rig.cx.run_until_parked();
        }
    }
}

fn arrive(rig: &mut Rig, step: &Step) {
    act(rig, step.0);
    if let Some((connection, terminal)) = step.1 {
        let host = rig.connections[connection].host;
        rig.shows(host, terminal);
    }
}

/// The paste is given up and the word is gone, and no text field took it.
fn given_up(rig: &mut Rig, way: &Way, serial: u64, report: &mut Report) {
    let (now, preparing, held, fields) = rig.view.read_with(rig.cx, |this, _| {
        let fields = [&this.setup_input.text, &this.input.text];
        (
            this.handoff.serial,
            this.handoff.preparing,
            this.handoff.held.len(),
            fields.map(Clone::clone).concat(),
        )
    });
    report.check(
        way.paste,
        &rig.row,
        now != serial && !preparing,
        "the paste is not given up at the switch",
    );
    report.check(way.typing, &rig.row, held == 0, "the word is kept");
    report.check(
        way.typing,
        &rig.row,
        !fields.contains(WORD),
        &format!("a text field got {fields:?}"),
    );
}

/// Compares what each host received with what was pasted afresh.
fn compare(rig: &mut Rig, way: &Way, expected: &[Vec<String>], report: &mut Report) {
    let row = rig.row.clone();
    for (connection, expected) in rig.connections.iter_mut().zip(expected) {
        let got = connection.received();
        let mut stale = got.clone();
        for line in expected {
            if let Some(at) = stale.iter().position(|got| got == line) {
                stale.remove(at);
            }
        }
        let (words, pasted): (Vec<_>, Vec<_>) =
            stale.into_iter().partition(|line| line.contains(WORD));
        let host = connection.host;
        let told = |stale: &[String]| format!("host {host} got {stale:?}");
        report.check(way.paste, &row, pasted.is_empty(), &told(&pasted));
        report.check(way.typing, &row, words.is_empty(), &told(&words));
        let complete = !pasted.is_empty() || !words.is_empty() || got == *expected;
        let all = [way.paste, way.typing].concat();
        let wrong = format!("host {host} got {got:?} for {expected:?}");
        report.check(&all, &row, complete, &wrong);
    }
}

/// `other` and `core` are the kinds of the other host and of the one left.
fn leave(
    cx: &mut TestAppContext,
    [other, core]: [bool; 2],
    upload: bool,
    way: &Way,
    report: &mut Report,
) {
    let mut rig = Rig::with(cx, &[("b", other), ("a", core)]);
    rig.row = format!(
        "{}, Herdr {}, {}",
        way.name,
        if core { 2 } else { 1 },
        if upload { "picture sent" } else { "preparing" }
    );
    rig.items = [way.paste, way.typing].concat().join(", ");
    rig.shows("a", first(core));
    let mut expected = vec![Vec::new(), Vec::new()];
    let pending = start(&mut rig, upload, &mut expected);
    let mut shown = None;
    for (index, step) in way.go.iter().enumerate() {
        act(&mut rig, step.0);
        if index == 0 {
            given_up(&mut rig, way, pending.serial, report);
        }
        if let Some((connection, terminal)) = step.1 {
            let host = rig.connections[connection].host;
            rig.shows(host, terminal);
        }
        shown = step.1;
    }
    finish(&mut rig, pending, true);
    let mut names = ["one", "two"].into_iter();
    let mut fresh = |rig: &mut Rig, (connection, terminal): (usize, &str)| {
        let name = names.next().unwrap_or_else(|| panic!("a third leg"));
        let lines = rig.fresh(connection, terminal, name);
        expected[connection].extend(lines);
    };
    if let Some(shown) = shown {
        fresh(&mut rig, shown);
    }
    for step in way.after {
        arrive(&mut rig, step);
        fresh(&mut rig, step.1.unwrap_or_else(|| panic!("no terminal")));
    }
    compare(&mut rig, way, &expected, report);
    rig.end();
}

#[gpui::test]
fn an_overtaken_paste_and_the_typing_behind_it_arrive_nowhere(cx: &mut TestAppContext) {
    let mut report = Report::default();
    for (kinds, upload, ways) in [
        ([false, false], false, HERDR1),
        ([true, true], false, HERDR2),
        ([true, true], true, HERDR2),
        ([true, false], false, TO_HERDR2),
        ([false, true], false, TO_HERDR1),
        ([false, true], true, TO_HERDR1),
    ] {
        for way in ways {
            leave(cx, kinds, upload, way, &mut report);
        }
    }
    report.done();
}

/// The link ends during the paste. After Reconnect a newly copied text goes
/// into the new connection once, and nothing of the old paste before it.
#[gpui::test]
fn a_fresh_text_is_pasted_after_a_reconnect(cx: &mut TestAppContext) {
    let mut report = Report::default();
    let way = way(
        "the link ended",
        [&["dc-log-p8/p8-6.9"], &["dc-log-p8/p8-6.9"]],
        &[],
        &[],
    );
    for (core, upload) in [(false, false), (true, false), (true, true)] {
        let mut rig = Rig::new(cx, core, &["b", "a"]);
        rig.row = format!("dc-log-p8/p8-6.9, Herdr 2 {core}, picture sent {upload}");
        rig.shows("a", first(core));
        let mut expected = vec![Vec::new(), Vec::new()];
        let pending = start(&mut rig, upload, &mut expected);
        rig.lose_the_link();
        given_up(&mut rig, &way, pending.serial, &mut report);
        // The old picture is done only after the new link is up.
        let terminal = rig.reconnect(A);
        finish(&mut rig, pending, false);
        let new = rig.connections.len() - 1;
        let lines = rig.fresh(new, &terminal, "text");
        expected.push(lines);
        compare(&mut rig, &way, &expected, &mut report);
        rig.end();
    }
    report.done();
}

/// A PNG of more than 16 MiB, as the step asks for, and letters typed before
/// the app had any time to work on it.
#[gpui::test]
fn letters_typed_behind_a_large_image_follow_it_in_order(cx: &mut TestAppContext) {
    let large = large(2200, 2200, 200);
    assert!(large.len() > 16 * 1024 * 1024, "{} bytes", large.len());
    for core in [false, true] {
        let mut rig = Rig::new(cx, core, &["a"]);
        rig.row = format!("dc-log-p8/p8-5.4, Herdr 2 {core}");
        let terminal = first(core);
        rig.shows("a", terminal);
        rig.copy(vec![image(large.clone())]);
        let connection = &mut rig.connections[0];
        rig.view.update_in(rig.cx, |this, window, cx| {
            this.start_paste(true, cx);
            for letter in ["a", "b", "c"] {
                assert!(this.handoff.preparing, "dc-log-p8/p8-5.4: {letter}");
                this.replace_text_in_range(None, letter, window, cx);
                assert_eq!(connection.received(), [""; 0], "dc-log-p8/p8-5.4: {letter}");
            }
        });
        rig.worker_ends();
        let last = format!("{terminal} text c");
        rig.arrives(0, &last);
        // Herdr 2 takes at most 2 MiB.
        let picture = if core { "1100x1100" } else { "2200x2200" };
        let mut expected = vec![format!("{terminal} picture Ok(Png) {picture}")];
        expected.extend(core.then(|| format!("{terminal} paste {}", path(0))));
        expected.extend([
            format!("{terminal} text a"),
            format!("{terminal} text b"),
            last,
        ]);
        assert_eq!(rig.connections[0].received(), expected, "{}", rig.row);
        rig.end();
    }
}
