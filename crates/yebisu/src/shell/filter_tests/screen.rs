//! The magnifier on the real screen. Keys typed into an earlier filter field
//! reached the remote shell (owner decision 2026-11-19,
//! `pr77-filter-no-input-decision.json`): a tap on the magnifier opens the
//! search panel, which has the keys while it is up and gives all of them
//! back.
use crate::{app::Smoke, mock_peer};
use gpui::{
    Entity, EntityInputHandler, KeyUpEvent, Keystroke, Modifiers, PlatformInput, TestAppContext,
    VisualTestContext, px, size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

type Receipts = Receiver<ClientMessage>;

/// A Herdr 1 terminal on the private peer (one agent, "reviewer", in the
/// space "repo"), drawn at 1200×1000 with the sidebar list open; `hardware`
/// sets whether a hardware keyboard is known.
fn terminal(
    cx: &mut TestAppContext,
    hardware: bool,
) -> (Entity<Smoke>, Receipts, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, receipts) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("filter-screen");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some() && !this.row_tabs().is_empty()
    }) {
        assert!(
            Instant::now() < deadline,
            "private peer did not become ready"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, cx| {
        this.shell.fit.hardware_keyboard = hardware;
        cx.notify();
    });
    cx.run_until_parked();
    sent(&view, &receipts, cx);
    (view, receipts, cx)
}

/// The pane input events the terminal sent since the last call.
fn sent(view: &Entity<Smoke>, receipts: &Receipts, cx: &mut VisualTestContext) -> Vec<String> {
    for _ in 0..10 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
    }
    let mut events = Vec::new();
    while let Ok(message) = receipts.recv_timeout(Duration::from_millis(50)) {
        if let ClientMessage::ClientShellPaneInput { events: input, .. } = message {
            events.extend(
                input
                    .iter()
                    .map(|event: &ClientPaneInputEvent| format!("{event:?}")),
            );
        }
    }
    events
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn searching(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| {
        assert_ne!(this.search_open(), this.terminal_has_keys());
        this.search_open()
    })
}

/// One input: a hardware key press, or text from the software keyboard
/// through the platform text input.
#[derive(Clone)]
enum Input {
    Key(Keystroke),
    Text(&'static str),
}

fn with(modifiers: Modifiers, key: &str, key_char: Option<&str>) -> Input {
    Input::Key(Keystroke {
        modifiers,
        key: key.into(),
        key_char: key_char.map(Into::into),
    })
}

/// Every kind of input the earlier field routed: printable, Option-composed
/// and dead keys, Control, arrows, Tab, Return, Escape, Backspace, Fn,
/// Command shortcuts (Command-Return carries text), and software keyboard
/// text.
fn inputs() -> Vec<Input> {
    let key = |text: &'static str| {
        Input::Key(
            Keystroke::parse(text)
                .ok()
                .unwrap_or_else(|| panic!("{text}")),
        )
    };
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let command = Modifiers {
        platform: true,
        ..Modifiers::default()
    };
    vec![
        key("a"),
        key("shift-b"),
        key("space"),
        with(alt, "e", Some("é")),
        with(alt, "e", None),
        key("ctrl-c"),
        key("up"),
        key("tab"),
        key("backspace"),
        key("enter"),
        key("escape"),
        key("f5"),
        key("cmd-k"),
        with(command, "enter", Some("\n")),
        Input::Text("x"),
    ]
}

fn send(input: &Input, view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    match input.clone() {
        Input::Key(keystroke) => {
            cx.update(|window, cx| {
                window.dispatch_keystroke(keystroke.clone(), cx);
                window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            });
        }
        Input::Text(text) => {
            let view = view.clone();
            cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    this.replace_text_in_range(None, text, window, cx)
                });
            });
        }
    }
    cx.run_until_parked();
}

/// What the terminal receives for each input. With `search`, the panel gets
/// the same input first and is closed again.
fn run(cx: &mut TestAppContext, hardware: bool, search: bool) -> Vec<Vec<String>> {
    let (view, receipts, cx) = terminal(cx, hardware);
    let mut seen = Vec::new();
    for input in inputs() {
        if search {
            tap(cx, "sidebar-search");
            assert!(searching(&view, cx), "the magnifier opened no panel");
            send(&input, &view, cx);
            assert_eq!(
                sent(&view, &receipts, cx),
                [""; 0],
                "input for the panel reached the terminal"
            );
            if searching(&view, cx) {
                tap(cx, "search-cancel");
            }
        }
        send(&input, &view, cx);
        seen.push(sent(&view, &receipts, cx));
    }
    seen
}

/// In every state the earlier field changed with: no hardware keyboard, a
/// hardware keyboard, and Herdr 2.
#[gpui::test]
fn the_magnifier_opens_search_and_sends_nothing(cx: &mut TestAppContext) {
    for (hardware, core) in [(false, false), (true, false), (true, true)] {
        let (view, receipts, cx) = terminal(cx, hardware);
        view.update(cx, |this, cx| {
            this.terminal.core_mode = core;
            cx.notify();
        });
        cx.run_until_parked();
        tap(cx, "sidebar-search");
        assert!(
            searching(&view, cx) && cx.debug_bounds("search-field").is_some(),
            "hardware={hardware} core={core}: no panel"
        );
        assert!(
            sent(&view, &receipts, cx).is_empty(),
            "hardware={hardware} core={core}: the tap sent input"
        );
    }
}

#[gpui::test]
fn search_takes_its_own_input_and_changes_none_of_the_terminal(cx: &mut TestAppContext) {
    for hardware in [true, false] {
        let untouched = run(cx, hardware, false);
        assert!(
            untouched.iter().any(|events| !events.is_empty()),
            "fixture: the terminal received none of the inputs"
        );
        assert_eq!(run(cx, hardware, true), untouched, "hardware={hardware}");
    }
}
