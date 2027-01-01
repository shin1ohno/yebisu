//! Herdr 2: another client takes the pane away under a key that is held here
//! (dc-r1r2/r2-4.2, r2-4.3). On Herdr 2 each client has a focus of its own, so
//! a second controller moves it by ending a pane or by changing the document.
//! discard_recovery_tests.rs has the same for Herdr 1.
use crate::{
    actions::availability_tests::rig::{PATIENCE, Peer, Rig},
    find::closing_press::TEST_OLDEST_HOLD,
};
use gpui::{EntityInputHandler, KeyDownEvent, Keystroke, TestAppContext};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A space with these tabs, each a row of terminals.
fn document(tabs: &[&[&str]]) -> Value {
    let pane = |terminal: &&str| {
        json!({"id": format!("p{:0>32}", &terminal[1..]), "type": "block",
            "content": {"terminal": terminal}})
    };
    let tabs = tabs.iter().enumerate().map(|(index, terminals)| {
        let first = &terminals[terminals.len() - 1][1..];
        let id = format!("tb{first:0>32}");
        json!({"id": id, "name": format!("tab {index}"), "root": {"id": id, "type": "row",
            "children": terminals.iter().map(pane).collect::<Vec<_>>()}})
    });
    json!({"spaces": [{"id": format!("sp{:032}", 1), "name": "Build", "folder": "/src",
        "tabs": tabs.collect::<Vec<_>>()}]})
}

struct Case {
    name: &'static str,
    before: &'static [&'static [&'static str]],
    /// What the other client does; the pane in use is t1 before, t2 after.
    after: &'static [&'static [&'static str]],
    kills: bool,
}

const CASES: &[Case] = &[
    Case {
        name: "the other client ends the pane",
        before: &[&["t1", "t2"]],
        after: &[&["t1", "t2"]],
        kills: true,
    },
    Case {
        name: "the other client moves the pane to a tab behind",
        before: &[&["t1", "t2"]],
        after: &[&["t2"], &["t3", "t1"]],
        kills: false,
    },
    Case {
        name: "the other client closes the tab",
        before: &[&["t1"], &["t2"]],
        after: &[&["t2"]],
        kills: true,
    },
];

/// What t2 got but these words, up to a word typed now. One that is typed
/// while the tab is drawn anew is for the frame before and dropped, so it is
/// typed again.
fn inputs(rig: &mut Rig) -> Vec<Vec<u8>> {
    const WORD: &[u8] = b"word";
    let Peer::Herdr2(_, probe) = &rig.peer else {
        panic!("not a Herdr 2");
    };
    let probe = probe.clone();
    let deadline = Instant::now() + PATIENCE;
    let words = || {
        let inputs = &probe.lock().inputs;
        inputs.iter().filter(|(_, bytes)| bytes == WORD).count()
    };
    let epoch = |rig: &mut Rig| {
        rig.view
            .update(rig.cx, |this, _| this.terminal.live.input_epoch)
    };
    let before = words();
    while words() == before {
        assert!(Instant::now() < deadline, "t2 never got the word");
        rig.ready();
        let typed = epoch(rig);
        rig.view.update_in(rig.cx, |this, window, cx| {
            this.replace_text_in_range(None, "word", window, cx);
        });
        while words() == before && epoch(rig) == typed && Instant::now() < deadline {
            rig.pump("", |_| true);
        }
    }
    let inputs = probe.lock().inputs.clone();
    let inputs = inputs.into_iter().filter(|(at, _)| at == "t2");
    inputs
        .map(|(_, bytes)| bytes)
        .filter(|bytes| bytes != WORD)
        .collect()
}

/// UIKit repeats a letter as text and tells the app no more of its key; the
/// SDK's timer repeats a chord with the modifiers it was pressed with.
fn held(rig: &mut Rig, key: &'static str, is_held: bool) {
    TEST_OLDEST_HOLD.with(|hold| hold.set(Some(Duration::from_secs(1))));
    let letter = key.len() == 1;
    if !(is_held && letter) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        rig.cx.simulate_event(KeyDownEvent {
            // With the character it types, as UIKit reports it.
            keystroke: keystroke.with_simulated_ime(),
            is_held,
            prefer_character_input: false,
        });
        rig.cx.run_until_parked();
    }
    if letter {
        rig.view.update_in(rig.cx, |this, window, cx| {
            this.replace_text_in_range(None, key, window, cx);
        });
    }
    TEST_OLDEST_HOLD.with(|hold| hold.set(None));
}

#[gpui::test]
fn a_held_key_stays_out_of_the_pane_another_client_uncovers(cx: &mut TestAppContext) {
    for case in CASES {
        for report in [false, true] {
            // The hand can let Control go before the letter.
            for (key, up) in [
                ("ctrl-c", "ctrl-c"),
                ("ctrl-d", "d"),
                ("left", "left"),
                ("j", "j"),
            ] {
                let what = format!("{}, {key}, report={report}", case.name);
                let text = document(case.before).to_string();
                let live: &[&str] = &["t1", "t2", "t3"];
                let mut rig = Rig::herdr2_asking(cx, Some((&text, live)), 1200., report);
                rig.pump("t1 takes input", |this| {
                    this.refresh_terminal_input();
                    this.shown_terminal().as_deref() == Some("t1")
                        && this.terminal.input.report_all == report
                });
                held(&mut rig, key, false);
                held(&mut rig, key, true);

                let Peer::Herdr2(host, _) = &rig.peer else {
                    panic!("not a Herdr 2");
                };
                let host = host.clone();
                if case.kills {
                    host.kill("t1");
                }
                if case.after != case.before {
                    host.doc().set_external(document(case.after));
                }
                rig.pump("t2 is not shown", |this| {
                    this.refresh_terminal_input();
                    this.shown_terminal().as_deref() == Some("t2")
                        && this.terminal.input.ready
                        && this.terminal.input.report_all == report
                });
                for _ in 0..3 {
                    held(&mut rig, key, true);
                }
                assert_eq!(inputs(&mut rig), Vec::<Vec<u8>>::new(), "{what}");
                // The release comes late, with another key in between.
                rig.key_down("right", false);
                rig.key_up("right");
                held(&mut rig, key, true);
                rig.key_up(up);
                let got = inputs(&mut rig);
                // The arrow alone, with its release where the program asks.
                let arrow = if report { 2 } else { 1 };
                assert_eq!(got.len(), arrow, "{what}: {got:?}");
                // A press made now is meant for the pane that is seen.
                held(&mut rig, key, false);
                rig.key_up(up);
                let fresh = inputs(&mut rig);
                assert!(fresh.len() > got.len(), "{what}: a fresh press is lost");
                rig.view
                    .update(rig.cx, |this, _| this.terminal = Default::default());
            }
        }
    }
}
