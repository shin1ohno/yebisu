//! Issue 310: a text expander or dictation types a snippet as a fast run of
//! single characters; every one of them must arrive.
use super::*;
use crate::{
    discard_recovery_tests as adapter,
    palette::tests::support::{Wire, connected},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

const SNIPPET: &str = "Interview me one question at a time for clarifications and decisions";

fn waiting_for_resize() -> TerminalInput {
    let mut input = ready();
    let options = ConnectOptions {
        surface_size: ClientSurfaceSize { cols: 60, rows: 15 },
        ..Default::default()
    };
    input.sync(&live(), 1, Some(options));
    assert!(!input.ready);
    input
}

fn drain(input: &mut TerminalInput) -> Vec<ClientPaneInputEvent> {
    input.sync(&live(), 1, None);
    std::iter::from_fn(|| input.next()).collect()
}

fn press(input: &mut TerminalInput, name: &'static str) {
    let event = input
        .key_down(&key(name, false), false)
        .unwrap_or_else(|| panic!("{name}"));
    assert!(input.queue(event), "{name} was refused");
}

#[test]
fn issue_310_a_snippet_typed_during_a_resize_arrives_whole() {
    let mut input = waiting_for_resize();
    for ch in SNIPPET.chars() {
        assert!(
            queue_text(&mut input, &ch.to_string()),
            "{ch:?} was refused"
        );
    }
    assert_eq!(
        drain(&mut input),
        [ClientPaneInputEvent::TextCommit(SNIPPET.into())]
    );
}

/// Keys keep their place in the text, and a control character stays its own
/// event: programs take a Return inside a run of text for a pasted one.
#[test]
fn issue_310_held_text_never_moves_past_a_key_or_a_control_character() {
    let text = |text: &str| ClientPaneInputEvent::TextCommit(text.into());
    let mut input = waiting_for_resize();
    for part in ["l", "s", "\r", "p"] {
        assert!(queue_text(&mut input, part));
    }
    press(&mut input, "backspace");
    for part in ["w", "d"] {
        assert!(queue_text(&mut input, part));
    }
    let backspace = expected_key(ClientKeyCode::Backspace, 0, ClientKeyKind::Press, false);
    assert_eq!(
        drain(&mut input),
        [text("ls"), text("\r"), text("p"), backspace, text("wd")]
    );
}

/// More text than the terminal keeps: what is kept is a prefix. A Return or
/// a shorter piece after the refused one would run a command with a hole.
#[test]
fn issue_310_nothing_follows_text_that_was_refused() {
    let long = "x".repeat(crate::link::HELD_TEXT);
    let mut input = waiting_for_resize();
    assert!(queue_text(&mut input, &long[1..]));
    assert!(!queue_text(&mut input, "日本"), "over the bound");
    assert!(!queue_text(&mut input, "y"), "a shorter piece");
    let enter = input
        .key_down(&key("enter", false), false)
        .unwrap_or_else(|| panic!("enter"));
    assert!(!input.queue(enter), "Return");
    assert_eq!(
        drain(&mut input),
        [ClientPaneInputEvent::TextCommit(long[1..].into())]
    );
    assert!(queue_text(&mut input, "y"), "typing works again");
    assert_eq!(
        drain(&mut input),
        [ClientPaneInputEvent::TextCommit("y".into())]
    );
}

/// The Herdr 2 worker is busy while more characters arrive than its command
/// queue holds. The rest waits its turn, and the Return stays last.
#[gpui::test]
fn issue_310_a_run_longer_than_the_command_queue_arrives_whole_and_in_order(
    cx: &mut TestAppContext,
) {
    let run = SNIPPET.repeat(9);
    assert!(run.len() > 2 * 256, "longer than the queue");
    let (view, cx, wire) = connected(cx, true);
    let (entered, arrived) = mpsc::sync_channel(1);
    let (release, resume) = mpsc::sync_channel(1);
    view.update(cx, |this, _| {
        let gate = crate::handoff::PublicationGate {
            entered,
            release: resume,
        };
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .send(crate::core::Command::PauseInput(gate))
            .unwrap_or_else(|e| panic!("gate: {e}"));
    });
    arrived
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|e| panic!("the worker did not pause: {e}"));
    view.update_in(cx, |this, window, cx| {
        adapter::prepare_ready(this, window, cx);
        for ch in run.chars() {
            this.replace_text_in_range(None, &ch.to_string(), window, cx);
        }
        adapter::key(this, "enter", false, window, cx);
        assert!(!this.terminal.input.ready, "the queue was never full");
        assert!(this.terminal.input.destination.is_some());
    });
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    let expected = format!("{run}\r");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut got = String::new();
    while got.len() < expected.len() && Instant::now() < deadline {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        wire.drain_text(&mut got);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(got, expected);
    view.update(cx, |this, _| {
        this.refresh_terminal_input();
        assert!(!this.terminal.input.stalled(), "the wait never ended");
    });
}

/// The same run on Herdr 1, whose writer takes commands as they come.
#[gpui::test]
fn issue_310_a_long_run_arrives_whole_on_herdr_1(cx: &mut TestAppContext) {
    let run = SNIPPET.repeat(30);
    let (view, cx, wire) = connected(cx, false);
    let Wire::Legacy(_) = &wire else {
        panic!("not a Herdr 1 peer")
    };
    view.update_in(cx, |this, window, cx| {
        adapter::prepare_ready(this, window, cx);
        for ch in run.chars() {
            this.replace_text_in_range(None, &ch.to_string(), window, cx);
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut got = String::new();
    while got.len() < run.len() && Instant::now() < deadline {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            this.flush_terminal();
        });
        wire.drain_text(&mut got);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(got, run);
}
